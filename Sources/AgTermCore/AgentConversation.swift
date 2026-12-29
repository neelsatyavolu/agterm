import Foundation

/// A conversation on disk of an agent that doesn't say which one a tab is in.
public struct AgentConversation: Equatable, Sendable {
    public var id: String
    public var created: Date
    public var changed: Date
    /// The files it's in; for OpenCode and Kilo the database they keep every conversation in.
    public var files: [URL]
    public var title: String

    public init(id: String, created: Date, changed: Date, files: [URL], title: String = "") {
        (self.id, self.created, self.changed, self.files, self.title) = (id, created, changed, files, title)
    }

    /// The run to find a conversation for.
    public struct Target: Sendable {
        public var agent: String
        public var cwd: String
        /// When the agent's process started.
        public var since: Date
        public var argv: [String]
        /// Pi's extension and omp's own notes (`OmpSessions`) name the actual session, including
        /// switches made inside the CLI.
        public var piSessionFile: String?
        /// The tab's title: OpenCode puts its conversation's there.
        public var title: String
        /// Conversations other tabs are in.
        public var taken: Set<String>
        /// When Return was last pressed here, oldest first, and in each other tab running the same
        /// agent in the same folder.
        public var returns: [Date] = []
        public var rivals: [[Date]] = []

        public init(agent: String, cwd: String, since: Date, argv: [String] = [], title: String = "", taken: Set<String> = []) {
            (self.agent, self.cwd, self.since, self.argv, self.title, self.taken) = (agent, cwd, since, argv, title, taken)
        }

        /// Whether a conversation started at `created` is this tab's: Return starts one, so it's the
        /// tab's where Return was pressed last before then. Some agents round the time to a millisecond.
        func started(_ created: Date) -> Bool {
            func last(_ returns: [Date]) -> Date { returns.last { $0 <= created.addingTimeInterval(0.01) } ?? .distantPast }
            let mine = last(returns)
            return rivals.allSatisfy { last($0) <= mine }
        }
    }

    private static let resumeFlags: Set<String> = ["--conversation", "-c", "--continue", "-r", "--resume", "resume", "-s", "-S", "--session", "--fork"]

    /// The one the tab's title names, the newest this run started, or, for a run that resumed one,
    /// that one. Nil when none fits: no figures are better than another conversation's.
    public static func pick(from all: [AgentConversation], for target: Target) -> AgentConversation? {
        let free = all.filter { !target.taken.contains($0.id) }.sorted { $0.changed > $1.changed }
        let flag = target.argv.dropFirst().firstIndex { resumeFlags.contains($0) }
        let start = target.since.addingTimeInterval(-2)
        if !target.title.isEmpty, let titled = free.first(where: { $0.changed >= start && matches($0.title, target.title) }) { return titled }
        // `/new` after a resume starts one of this run's own.
        if let own = free.filter({ $0.created >= start && target.started($0.created) }).max(by: { $0.created < $1.created }) { return own }
        guard let flag else { return nil }
        if flag + 1 < target.argv.count, !target.argv[flag + 1].hasPrefix("-") {
            let name = target.argv[flag + 1]
            if let named = free.first(where: { name.count >= 6 && ($0.id.contains(name) || name.contains($0.id)) }) { return named }
            // OpenCode's IDs can't be mistaken for anything else, so the newest one isn't it.
            if name.hasPrefix("ses_") { return nil }
        }
        return free.first { $0.changed >= start }
    }

    /// Titles are cut short with an ellipsis in the terminal's title.
    private static func matches(_ title: String, _ shown: String) -> Bool {
        let shown = shown.hasSuffix("...") ? String(shown.dropLast(3)) : shown.hasSuffix("…") ? String(shown.dropLast()) : shown
        return !shown.isEmpty && title.hasPrefix(shown)
    }
}
