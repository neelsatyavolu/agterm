import AgTermCore
import AgTermSessionKit
import Foundation

/// Finds a tab's agent transcript and reads it as it grows: only the bytes appended since the
/// last read, and nothing at all while the file's size and date are unchanged. A different
/// file (Claude's `/clear`, Codex's `/new`, a new Grok conversation) or a shorter one starts
/// over. Shared by the phone remote and the Chat view. Use each instance from one queue at a time.
final class TranscriptFollower: @unchecked Sendable {
    /// What identifies the tab's conversation, captured on the main thread.
    struct Target: Equatable, Sendable {
        var agent: TimelineFeed.Agent
        var claudeSession: String?
        var cwd: String
        /// When the agent started: Codex and Grok files written before it aren't this run's.
        var since: Date?
        /// The agent's process group: Codex holds its rollout open, which finds a resumed one, and
        /// Antigravity its conversation's database; agl names its session in `~/.agl/run/<pid>.json`.
        var group: pid_t?
        /// The Grok conversation agterm started or resumed for this run (`--session-id`, `--resume`, `-c`).
        var grokSession: String?
        /// The Codex session this run resumed (`codex resume <id>`), whose rollout is older than the run.
        var codexSession: String?
        /// Grok: when typing in the tab stopped since the agent started, which tells this tab's
        /// `/new` from a conversation started elsewhere in the same folder.
        var typing: [Date] = []
        /// Pi's and omp's exact session file, which the sidebar also reads.
        var piFile: String?
        /// Agents found by `AgentRecords`: the conversation this tab is in, and its file.
        var recordID: String?
        var recordFile: URL?
        /// A file to read instead of looking (self-tests).
        var fixed: URL?

        /// The tab's agent, when agterm can read its transcript on this Mac.
        @MainActor init?(_ session: TerminalSession) {
            guard !session.isCloud, let name = session.agentName, let agent = TimelineFeed.Agent(rawValue: name) else { return nil }
            // When the agent's process started, not when agterm saw it: after agterm relaunches,
            // a running agent's launch record and files are older than this run of agterm.
            let since = session.agentRunningSince
            let launched = agent == .claude ? nil : TranscriptFollower.launchSession(tabID: session.tabID, agent: agent, since: since)
            self.init(agent: agent, claudeSession: session.claudeSessionID, cwd: session.cwd, since: since,
                      group: [.codex, .agl, .agy].contains(agent) ? session.foregroundGroup : nil,
                      grokSession: agent == .grok ? launched : nil, codexSession: agent == .codex ? launched : nil,
                      typing: agent == .grok ? session.typingStops.filter { stop in since.map { stop >= $0 } ?? false } : [])
            if agent == .pi || agent == .omp { piFile = session.piSessionFile ?? session.agentRecordID }
            if agent.isFoundByRecord { (recordID, recordFile) = (session.agentRecordID, session.agentRecordFile) }
        }

        init(agent: TimelineFeed.Agent, claudeSession: String? = nil, cwd: String, since: Date? = nil, group: pid_t? = nil,
             grokSession: String? = nil, codexSession: String? = nil, typing: [Date] = [], fixed: URL? = nil) {
            self.agent = agent
            self.claudeSession = claudeSession
            self.cwd = cwd
            self.since = since
            self.group = group
            self.grokSession = grokSession
            self.codexSession = codexSession
            self.typing = typing
            self.fixed = fixed
        }
    }

    /// Codex and Grok start a new file for a new conversation without telling agterm, so the
    /// folder is listed again this often.
    static let relocateInterval: TimeInterval = 3
    /// A transcript bigger than this is read from its last this-many bytes (the latest turns),
    /// so a session with hundreds of megabytes of history still opens at once.
    static let tailBytes = 8 * 1024 * 1024

    private(set) var path: URL?
    private(set) var feed: TimelineFeed?
    /// Antigravity: the steps read so far, and the database's size and date when they were read.
    private var agySteps: [AgyStep] = []
    private var agyStamp: String?
    /// OpenCode, Kilo, Cline and Auggie: their file's size and date when it was read.
    private var documentStamp: String?
    /// Bumped whenever `feed` changes, so readers can tell an update from a repeat.
    private(set) var version = 0
    private var size: UInt64 = 0
    private var modified: Date?
    private var target: Target?
    private var locatedAt = Date.distantPast

    var entries: [MobileTimelineEntry] { feed?.entries ?? [] }
    var model: String? { feed?.model }
    /// The reasoning effort of the latest request, when the transcript records it (Claude, Codex).
    var effort: String? { feed?.effort }

    /// How full the agent's context window is; nil until its transcript counts tokens.
    var context: ContextUse? {
        if target?.agent == .grok, let file = path?.deletingLastPathComponent().appendingPathComponent("signals.json"),
           let signals = try? String(contentsOf: file, encoding: .utf8) {
            return ContextUse(grokSignals: signals, model: model)
        }
        guard let used = feed?.contextUsed else { return nil }
        return ContextUse(used: used, window: feed?.contextWindow ?? ContextWindow.size(model: model))
    }

    /// Reads whatever is new; true when the entries may have changed.
    @discardableResult
    func refresh(_ target: Target, now: Date = Date()) -> Bool {
        let due = now.timeIntervalSince(locatedAt) >= Self.relocateInterval && (path == nil || target.agent != .claude)
        if target != self.target || due {
            let sameRun = self.target.map { $0.agent == target.agent && $0.since == target.since && $0.cwd == target.cwd } ?? false
            // OpenCode keeps every conversation in one file.
            let moved = target.recordID != nil && target.recordID != self.target?.recordID
            self.target = target
            locatedAt = now
            let found = Self.locate(target, following: sameRun ? path : nil)
            // A lookup that finds nothing for the same run (Codex closed its rollout) keeps the file.
            if moved || found != path, found != nil || !sameRun || target.agent == .pi || target.agent == .omp {
                path = found
                return restart()
            }
        }
        if target.agent == .agy { return refreshAgy() }
        if target.agent.keepsDocument { return refreshDocument(target) }
        guard let path, let attributes = TranscriptFile.attributes(path.path),
              let fileSize = attributes[.size] as? UInt64 else { return false }
        let fileDate = attributes[.modificationDate] as? Date
        if fileSize == size, fileDate == modified { return false }
        guard let handle = try? FileHandle(forReadingFrom: path) else { return false }
        defer { try? handle.close() }
        var changed = false
        if feed == nil || fileSize < UInt64(feed!.offset) || rewritten(handle) {
            feed = TimelineFeed(agent: target.agent, offset: Self.firstLineStart(handle, from: fileSize))
            changed = true
        }
        size = fileSize
        modified = fileDate
        guard var current = feed else { return changed }
        guard (try? handle.seek(toOffset: UInt64(current.offset))) != nil, let chunk = try? handle.readToEnd(), !chunk.isEmpty
        else { return bump(changed) }
        changed = current.feed(chunk: chunk) > 0 || changed
        current.recoverPiBranch(in: path)
        feed = current
        remember(handle, before: current.offset)
        return bump(changed)
    }

    /// Where reading starts: 0, or for a big file the first whole line in its last `tailBytes`.
    static func firstLineStart(_ handle: FileHandle, from size: UInt64, tail: Int = tailBytes) -> Int {
        guard size > UInt64(tail) else { return 0 }
        let start = size - UInt64(tail)
        guard (try? handle.seek(toOffset: start)) != nil,
              let window = try? handle.read(upToCount: 1 << 20), let newline = window.firstIndex(of: 0x0A) else { return 0 }
        return Int(start) + (newline - window.startIndex) + 1
    }

    // MARK: Rewrites

    /// The bytes just before where the next read starts, to notice a file rewritten in place.
    private var lastBytes: (offset: Int, bytes: Data)?
    static let checkBytes = 256

    private func remember(_ handle: FileHandle, before offset: Int) {
        let start = max(0, offset - Self.checkBytes)
        guard (try? handle.seek(toOffset: UInt64(start))) != nil, let bytes = try? handle.read(upToCount: offset - start) else {
            return lastBytes = nil
        }
        lastBytes = (offset, bytes)
    }

    /// Whether the text before where reading left off changed: an agent rewrote its file in place
    /// (Grok can), so reading on from the old offset would repeat or garble rows.
    private func rewritten(_ handle: FileHandle) -> Bool {
        guard let last = lastBytes, last.offset == feed?.offset else { return false }
        let start = max(0, last.offset - last.bytes.count)
        guard (try? handle.seek(toOffset: UInt64(start))) != nil, let now = try? handle.read(upToCount: last.bytes.count) else { return true }
        return now != last.bytes
    }

    /// Reads the steps that may have changed: from the first one still running (agy updates a
    /// step in place until it's done) or, when all are done, only the new ones.
    private func refreshAgy() -> Bool {
        guard let path else { return false }
        let stamp = AgyConversations.stamp(path)
        guard stamp != agyStamp else { return false }
        var from = agySteps.first { !$0.isSettled }?.index ?? (agySteps.last.map { $0.index + 1 } ?? 0)
        // With the settled step before it: when that one is gone or different, you rewound.
        let before = agySteps.last { $0.index < from }
        guard var fresh = AgyConversations.steps(path, from: before?.index ?? from) else { return false }
        if let before {
            if fresh.first == before {
                fresh.removeFirst()
            } else {
                guard let all = AgyConversations.steps(path) else { return false }
                (from, fresh) = (0, all)
            }
        }
        agyStamp = stamp
        let kept = agySteps.filter { $0.index < from }
        guard feed == nil || kept + fresh != agySteps else { return false }
        agySteps = kept + fresh
        var current = feed ?? TimelineFeed(agent: .agy)
        current.load(agySteps: agySteps)
        feed = current
        return bump(true)
    }

    /// Reads the whole conversation again when its file changed; another conversation in the same
    /// database also changes it, and then the rows stay as they are.
    private func refreshDocument(_ target: Target) -> Bool {
        guard let path else { return false }
        let stamp = AgyConversations.stamp(path)
        guard stamp != documentStamp else { return false }
        var current = feed ?? TimelineFeed(agent: target.agent)
        if [.opencode, .kilo].contains(target.agent) {
            guard let id = target.recordID, let parts = AgentRecords.parts(path, session: id) else { return false }
            current.load(openCode: parts)
        } else {
            guard let data = try? Data(contentsOf: path) else { return false }
            current.load(document: data)
        }
        documentStamp = stamp
        let changed = current.entries != feed?.entries || current.model != feed?.model
        feed = current
        return bump(changed)
    }

    private func restart() -> Bool {
        lastBytes = nil
        agySteps = []
        agyStamp = nil
        documentStamp = nil
        feed = nil
        size = 0
        modified = nil
        if let target, path != nil { _ = refresh(target, now: locatedAt) }
        version += 1
        return true
    }

    private func bump(_ changed: Bool) -> Bool {
        if changed { version += 1 }
        return changed
    }

    /// Where the target's conversation is written.
    static func locate(_ target: Target, following: URL? = nil) -> URL? {
        if let fixed = target.fixed { return fixed }
        switch target.agent {
        case .claude:
            return target.claudeSession.flatMap(TranscriptDiff.claudeTranscript)
        case .codex:
            // The rollout Codex holds open: also a resumed session's, which was created long before.
            if let group = target.group,
               let open = ProcInfo.codexRollout(group: group) {
                return URL(fileURLWithPath: open)
            }
            // A new rollout since the run started (a fresh session, `/new`), else the resumed one.
            return target.since.flatMap { TranscriptDiff.codexRollout(cwd: target.cwd, since: $0) }
                ?? target.codexSession.flatMap(codexRollout(sessionID:))
        case .pi, .omp:
            return target.piFile.map(URL.init(fileURLWithPath:))
        case .opencode, .kilo, .gemini, .kimi, .droid, .cline, .auggie, .aider, .cursor:
            return target.recordFile
        case .grok:
            return locateGrok(target, following: following)
        case .agl:
            // The shell makes agl its job's group leader, so the group id is agl's pid.
            return target.group.flatMap { AglSessions.running(pid: $0) }
        case .agy:
            // The database it has open; else the one it last had (between conversations), else the
            // newest started here since the run began.
            return target.group.flatMap(AgyConversations.open(group:)) ?? following
                ?? target.since.flatMap { AgyConversations.newest(cwd: target.cwd, since: $0.addingTimeInterval(-5)) }
        }
    }

    // MARK: Grok

    /// Every login shares your own sessions folder. A run agterm named follows that conversation
    /// (even a resumed one nothing has written to yet); `GrokSessions.follow` says when it moves on.
    private static func locateGrok(_ target: Target, following: URL?) -> URL? {
        let sessions = AccountStore.nativeGrokHome.appendingPathComponent("sessions")
        let own = target.grokSession.flatMap { GrokSessions.chatHistory(in: sessions, cwd: target.cwd, sessionID: $0) }
        guard let since = target.since?.addingTimeInterval(-5) else { return own }
        let id = GrokSessions.follow(in: sessions, cwd: target.cwd, own: target.grokSession, since: since,
                                     others: otherGrokSessions(than: target.grokSession), inputs: target.typing,
                                     following: following?.deletingLastPathComponent().lastPathComponent)
        return id.flatMap { GrokSessions.chatHistory(in: sessions, cwd: target.cwd, sessionID: $0) }
    }

    // MARK: Launch records

    private static let launchCache = NSCache<NSString, NSString>()
    private static let rolloutCache = NSCache<NSString, NSURL>()

    /// A resumed Codex session's rollout (found once: it doesn't move).
    private static func codexRollout(sessionID: String) -> URL? {
        if let hit = rolloutCache.object(forKey: sessionID as NSString) { return hit as URL }
        let home = ProcessInfo.processInfo.environment["CODEX_HOME"].map(URL.init(fileURLWithPath:))
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".codex")
        guard let found = CodexSessions.rollout(in: home.appendingPathComponent("sessions"), sessionID: sessionID) else { return nil }
        rolloutCache.setObject(found as NSURL, forKey: sessionID as NSString)
        return found
    }

    /// The conversation agterm's wrapper recorded for this tab's Grok or Codex run (cached per run).
    static func launchSession(tabID: String, agent: TimelineFeed.Agent, since: Date?) -> String? {
        guard let since, let provider = AccountProvider(rawValue: agent.rawValue) else { return nil }
        let key = "\(tabID)-\(agent.rawValue)@\(since.timeIntervalSince1970)" as NSString
        if let hit = launchCache.object(forKey: key) { return hit.length == 0 ? nil : hit as String }
        let launch = AccountStore.launch(tabID: tabID, provider: provider)
        let id = launch.flatMap { abs($0.startedAt.timeIntervalSince(since)) < 20 ? $0.sessionID : nil }
        launchCache.setObject((id ?? "") as NSString, forKey: key)
        return id
    }

    /// Conversations other agterm tabs' Grok runs were started in.
    private static func otherGrokSessions(than own: String?) -> Set<String> {
        let files = (try? FileManager.default.contentsOfDirectory(at: AccountStore.launchesDir, includingPropertiesForKeys: nil)) ?? []
        let ids = files.filter { $0.lastPathComponent.hasSuffix("-grok.json") }.compactMap { url -> String? in
            guard let data = try? Data(contentsOf: url) else { return nil }
            let decoder = JSONDecoder()
            decoder.dateDecodingStrategy = .iso8601
            return (try? decoder.decode(TabLaunch.self, from: data))?.sessionID
        }
        return Set(ids).subtracting([own].compactMap { $0 })
    }
}
