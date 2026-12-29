import AgTermCore
import Foundation

/// What a tab's agent has done so far, read from its transcript.
struct AgentUsage: Equatable {
    var added = 0
    var removed = 0
    /// The model of the latest turn, as the transcript names it.
    var model: String?
    var transcriptTitle: String?
    /// Input and output tokens, not counting cache reads and writes.
    var tokens = 0
    var costUSD = 0.0
    /// Some turns couldn't be priced, so `costUSD` is too low.
    var costIncomplete = false
    /// Whether `added` and `removed` were counted; when not, the tab shows its git diff.
    var countsLines = true
    /// Grok and Antigravity: the conversation, when it's certainly this tab's (`TeamsClaims`).
    var conversation: String?

    init(added: Int = 0, removed: Int = 0) {
        self.added = added
        self.removed = removed
    }

    init(_ events: [UsageEvent], own: [UsageEvent]) {
        model = own.last { ModelName.short($0.model) != nil }?.model
        for event in events {
            added += event.tools.linesAdded
            removed += event.tools.linesRemoved
            tokens += event.tokensIn + event.tokensOut
            costUSD += event.costUSD
            costIncomplete = costIncomplete || event.costIncomplete
        }
    }
}

/// Lines an agent changed, counted from its own transcript (the edits its tools made), the way
/// agmux counts them. Unlike a git snapshot this works in any folder, repo or not.
final class TranscriptDiff {
    private let queue = DispatchQueue(label: "agterm.transcript-diff", qos: .utility)
    private var inFlight = Set<String>()
    /// Per transcript: how far it has been read, the parser's state there, and its events.
    /// Agents only append, so each poll reads just the new lines.
    private struct Snapshot {
        let revision = UUID()
        var claudeTitle: ClaudeSessionTitle.Scanner?
        var codexTitle: CodexSessionTitle.Scanner?
        let events: [UsageEvent]
        let edits: [String: LineChange]
    }
    private var tails: [String: (offset: UInt64, modified: Date?, inode: UInt64?, parser: any TranscriptLineParser, snapshot: Snapshot, priced: PricedModels)] = [:]
    private var totals: [String: (revisions: [UUID], usage: AgentUsage)] = [:]

    /// Include every helper in the cache key. Repricing also gives a file a new revision.
    private func total(_ file: URL, _ own: Snapshot, _ helpers: [Snapshot], calculate: () -> AgentUsage) -> AgentUsage {
        let revisions = [own.revision] + helpers.map(\.revision)
        if let hit = totals[file.path], hit.revisions == revisions { return hit.usage }
        let usage = calculate()
        totals[file.path] = (revisions, usage)
        return usage
    }

    /// Where each Claude session's transcript was found, so polls don't list ~/.claude/projects.
    private var claudePaths: [String: URL] = [:]
    /// Per Antigravity conversation: what was read, and its files' stamp then. Used on `queue`.
    private var agyReads: [URL: (stamp: String, usage: AgyUsage)] = [:]
    /// Used on `queue`.
    private let records = AgentRecords()
    /// A rename can change the thread index without changing its length.
    private var threadNames: [String: (size: UInt64, modified: Date?, names: [String: String])] = [:]

    /// Claude Code: the session's transcript under ~/.claude/projects, plus its subagents' and
    /// workflow agents' transcripts, whose tokens and edits are the session's too.
    func claude(sessionID: String, completion: @escaping (AgentUsage?) -> Void) {
        run(key: "claude:" + sessionID, completion: completion) {
            guard let file = self.claudeFile(sessionID),
                  let own = self.read(file, claudeTitle: .init(), parser: { ClaudeTranscript.Parser(sessionID: sessionID, fallbackDir: "", prices: PriceList.current()) }) else { return nil }
            let helpers = ClaudeTranscript.subagentFiles(of: file).compactMap { child in
                self.read(child) { ClaudeTranscript.Parser(sessionID: sessionID, fallbackDir: "subagents", prices: PriceList.current()) }
            }
            return self.total(file, own, helpers) {
                let events = helpers.isEmpty ? own.events : ClaudeTranscript.reconcile(own.events + helpers.flatMap(\.events))
                var usage = AgentUsage(events, own: own.events)
                usage.transcriptTitle = own.claudeTitle?.title
                let edits = helpers.reduce(own.edits) { $0.merging($1.edits) { a, _ in a } }.values.reduce(LineChange(), +)
                (usage.added, usage.removed) = (edits.added, edits.removed)
                return usage
            }
        }
    }

    /// Grok: the totals Grok writes beside the conversation the tab shows, after each turn.
    func grok(_ target: TranscriptFollower.Target, completion: @escaping (AgentUsage?) -> Void) {
        run(key: "grok:" + target.cwd + (target.grokSession ?? ""), completion: completion) {
            guard let dir = TranscriptFollower.locate(target)?.deletingLastPathComponent(),
                  let usage = try? String(contentsOf: dir.appendingPathComponent("usage.json"), encoding: .utf8),
                  let grok = GrokUsage(usage: usage, signals: try? String(contentsOf: dir.appendingPathComponent("signals.json"), encoding: .utf8))
            else { return nil }
            var result = AgentUsage(added: grok.added, removed: grok.removed)
            result.model = grok.model
            result.tokens = grok.tokens
            result.costUSD = grok.costUSD
            result.costIncomplete = grok.costIncomplete
            // Only a run agterm named, and not a one-shot or subagent run made in the same folder.
            if target.grokSession != nil, GrokFiles.summary(dir)?.interactive == true { result.conversation = dir.lastPathComponent }
            return result
        }
    }

    /// Antigravity: the conversation the agent in `group` has open, read on from the last poll, and
    /// its first message.
    func agy(group: pid_t, completion: @escaping ((usage: AgentUsage, title: String?)?) -> Void) {
        run(key: "agy:\(group)", completion: completion) {
            guard let file = AgyConversations.open(group: group) else { return nil }
            let stamp = AgyConversations.stamp(file)
            var read = self.agyReads[file] ?? ("", AgyUsage())
            if read.stamp != stamp {
                guard let generations = AgyConversations.generations(file, from: read.usage.nextGeneration),
                      let steps = AgyConversations.steps(file, from: read.usage.nextStep) else { return nil }
                generations.forEach { read.usage.add(generation: $0.index, $0.data) }
                read.usage.add(steps: steps)
                read.stamp = stamp
                self.agyReads[file] = read
            }
            let cost = read.usage.cost(PriceList.current())
            var result = AgentUsage(added: read.usage.added, removed: read.usage.removed)
            result.model = read.usage.model
            result.tokens = read.usage.tokens
            (result.costUSD, result.costIncomplete) = (cost.usd, cost.incomplete)
            result.conversation = file.deletingPathExtension().lastPathComponent
            result.transcriptTitle = AgyConversations.title(file)
            return (result, read.usage.firstPrompt)
        }
    }

    /// OpenCode, Kilo, Pi, omp, Gemini, Kimi and Droid: the conversation this run is in, and its ID.
    func other(tabID: String, _ target: AgentConversation.Target, completion: @escaping ((id: String, file: URL?, usage: AgentUsage?)?) -> Void) {
        run(key: "other:" + tabID, completion: completion) {
            guard let (id, file, tally) = self.records.read(target) else { return nil }
            if AgentRecords.chatOnly.contains(target.agent) { return (id, file, nil) }
            let cost = tally.cost(PriceList.current())
            var result = AgentUsage(added: tally.lines.added, removed: tally.lines.removed)
            result.countsLines = tally.recordsLines(target.agent)
            result.model = tally.model
            result.tokens = tally.tokens
            result.transcriptTitle = tally.title
            (result.costUSD, result.costIncomplete) = (cost.usd, cost.incomplete)
            return (id, file, result)
        }
    }

    /// Codex: the rollout the tab has open, plus those of the subagents and auto-review threads
    /// it ran, whose tokens and edits are its own.
    func codex(rollout: String, needsTitle: Bool = true, completion: @escaping (AgentUsage?) -> Void) {
        run(key: "codex:" + rollout, completion: completion) {
            let file = URL(fileURLWithPath: rollout)
            // A resumed conversation's helpers can be older than this run.
            let start = TranscriptFile.attributes(rollout)?[.creationDate] as? Date ?? Date()
            let parser = { (url: URL) in { CodexTranscript.Parser(sessionID: url.deletingPathExtension().lastPathComponent, prices: PriceList.current()) } }
            guard let own = self.read(file, codexTitle: .init(), parser: parser(file)) else { return nil }
            let helpers = Self.codexHelpers(of: file, since: start).compactMap { self.read($0, parser: parser($0)) }
            var usage = self.total(file, own, helpers) {
                AgentUsage(own.events + helpers.flatMap(\.events), own: own.events)
            }
            if needsTitle, let scanner = own.codexTitle {
                usage.transcriptTitle = CodexSessionTitle.title(threadName: self.threadName(of: file), scanner: scanner)
            }
            return usage
        }
    }

    /// The rollout's name in session_index.jsonl of the Codex home it was written under.
    private func threadName(of rollout: URL) -> String? {
        guard let range = rollout.path.range(of: "/sessions/", options: .backwards) else { return nil }
        let index = String(rollout.path[..<range.lowerBound]) + "/session_index.jsonl"
        guard let attributes = TranscriptFile.attributes(index), let size = attributes[.size] as? UInt64 else { return nil }
        let modified = attributes[.modificationDate] as? Date
        var cached = threadNames[index]
        if cached?.size != size || cached?.modified != modified {
            guard let text = try? String(contentsOfFile: index, encoding: .utf8) else { return nil }
            cached = (size, modified, ConversationParser.codexThreadNames(text))
            threadNames[index] = cached
        }
        return cached?.names[CodexTranscript.sessionID(fromPath: rollout.path)]
    }

    private func run<T>(key: String, completion: @escaping (T) -> Void, work: @escaping () -> T) {
        guard !inFlight.contains(key) else { return }
        inFlight.insert(key)
        queue.async {
            let result = work()
            DispatchQueue.main.async {
                self.inFlight.remove(key)
                completion(result)
            }
        }
    }

    private func read(_ file: URL, claudeTitle: ClaudeSessionTitle.Scanner? = nil, codexTitle: CodexSessionTitle.Scanner? = nil,
                      parser makeParser: () -> any TranscriptLineParser) -> Snapshot? {
        // Not URL.resourceValues: it caches on the URL, and cached URLs are reused.
        guard let attributes = TranscriptFile.attributes(file.path),
              let size = attributes[.size] as? UInt64 else { return nil }
        let modified = attributes[.modificationDate] as? Date
        let inode = attributes[.systemFileNumber] as? UInt64
        var tail = tails[file.path]
        if let hit = tail {
            if hit.inode != inode || size < hit.offset || hit.priced.isOutdated(by: PriceList.current())
                || (codexTitle != nil && hit.snapshot.codexTitle == nil) || (claudeTitle != nil && hit.snapshot.claudeTitle == nil) {
                tail = nil
            } else if hit.offset == size {
                if hit.modified == modified { return hit.snapshot }
                tail = nil
            }
        }
        var parser = tail?.parser ?? makeParser()
        // The root transcript supplies the title in the same pass. A replacement resets both.
        var claude = tail?.snapshot.claudeTitle ?? claudeTitle
        var codex = tail?.snapshot.codexTitle ?? codexTitle
        guard let end = TranscriptFile.read(file.path, from: tail?.offset ?? 0, line: { line in
            parser.feed(line)
            claude?.feed(line)
            codex?.feed(line)
        }) else { return nil }
        let snapshot = Snapshot(claudeTitle: claude, codexTitle: codex, events: parser.events, edits: parser.edits)
        tails[file.path] = (end, modified, inode, parser, snapshot, PricedModels(snapshot.events, prices: parser.prices))
        return snapshot
    }

    private func claudeFile(_ sessionID: String) -> URL? {
        let known = claudePaths[sessionID]
        if let known, FileManager.default.fileExists(atPath: known.path) { return known }
        let found = Self.claudeTranscript(sessionID)
        claudePaths[sessionID] = found
        return found
    }

    static func claudeTranscript(_ sessionID: String) -> URL? {
        let projects = URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".claude/projects")
        let dirs = (try? FileManager.default.contentsOfDirectory(at: projects, includingPropertiesForKeys: nil)) ?? []
        return dirs.map { $0.appendingPathComponent(sessionID + ".jsonl") }
            .first { FileManager.default.fileExists(atPath: $0.path) }
    }

    /// The tab's own rollout: started by agterm in `cwd`, and not one of its subagents' threads,
    /// which carry the same originator and folder.
    static func codexRollout(cwd: String, since start: Date) -> URL? {
        // Only today's and yesterday's folders can be this run's.
        let candidates = codexRollouts(since: start, days: 2).filter { file, created in
            created >= start.addingTimeInterval(-10) && header(file, cwd: cwd).map { $0.inCwd && $0.owner == nil } == true
        }
        return candidates.max { $0.1 < $1.1 }?.0
    }

    /// Rollouts of the subagents and auto-review threads that `root` ran, in any folder,
    /// from the day the agent started through today.
    static func codexHelpers(of root: URL, since start: Date) -> [URL] {
        let id = CodexTranscript.sessionID(fromPath: root.path)
        // Whole days, so one that began last night reaches today; the latest month of a longer one.
        let calendar = Calendar.current, today = calendar.startOfDay(for: Date())
        let days = (calendar.dateComponents([.day], from: calendar.startOfDay(for: start), to: today).day ?? 0) + 1
        let from = days > 31 ? calendar.date(byAdding: .day, value: -30, to: today) ?? start : start
        return codexRollouts(since: from, days: min(max(days, 1), 31))
            .filter { file, _ in file != root && header(file, cwd: "").map { $0.agterm && $0.owner == id } == true }
            .map(\.0).sorted { $0.path < $1.path }
    }

    /// `jsonl` rollouts in `sessions/YYYY/MM/DD` for `days` days from `start`, with when each was made.
    private static func codexRollouts(since start: Date, days: Int) -> [(URL, Date)] {
        let home = ProcessInfo.processInfo.environment["CODEX_HOME"].map(URL.init(fileURLWithPath:))
            ?? URL(fileURLWithPath: NSHomeDirectory()).appendingPathComponent(".codex")
        let calendar = Calendar.current
        var found: [(URL, Date)] = []
        for offset in 0..<days {
            let day = calendar.date(byAdding: .day, value: offset, to: start) ?? start
            let parts = calendar.dateComponents([.year, .month, .day], from: day)
            let dir = home.appendingPathComponent(String(format: "sessions/%04d/%02d/%02d", parts.year ?? 0, parts.month ?? 0, parts.day ?? 0))
            found += rollouts(in: dir)
        }
        return found
    }

    /// A day's rollouts, listed again only when its folder has changed: they're asked for every
    /// few seconds, for up to a month of days.
    private static func rollouts(in dir: URL) -> [(URL, Date)] {
        guard let modified = TranscriptFile.attributes(dir.path)?[.modificationDate] as? Date else { return [] }
        listingLock.lock()
        defer { listingLock.unlock() }
        if let known = listings[dir.path], known.modified == modified { return known.files }
        let files = ((try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: [.creationDateKey])) ?? [])
            .filter { $0.pathExtension == "jsonl" }
            .compactMap { file in (try? file.resourceValues(forKeys: [.creationDateKey]))?.creationDate.map { (file, $0) } }
        listings[dir.path] = (modified, files)
        return files
    }

    nonisolated(unsafe) private static var listings: [String: (modified: Date, files: [(URL, Date)])] = [:]
    private static let listingLock = NSLock()

    /// What a rollout's header says: started by agterm, in the tab's folder, and the session it
    /// works for when it is a subagent's or auto-review thread.
    private struct RolloutHeader {
        let agterm: Bool
        let inCwd: Bool
        let owner: String?
    }

    /// Each rollout's header, so a folder listed every few seconds is read once.
    nonisolated(unsafe) private static var headers: [String: RolloutHeader] = [:]
    private static let headerLock = NSLock()

    /// The rollout's header (which never changes), judged against `cwd`; nil until it is written.
    private static func header(_ file: URL, cwd: String) -> RolloutHeader? {
        let key = file.path + "\0" + cwd
        headerLock.lock()
        let cached = headers[key]
        headerLock.unlock()
        if let cached { return cached }
        // A file Codex just made may not have its header yet: look again next time.
        guard let line = firstLine(file) else { return nil }
        let agterm = CodexTranscript.originator(header: line) == "agterm"
        let inCwd = agterm
            && (line.contains("\"cwd\":\"\(cwd.replacingOccurrences(of: "/", with: "\\/"))\"") || line.contains("\"cwd\":\"\(cwd)\""))
        guard agterm || line.hasSuffix("}") || line.utf8.count >= 128 * 1024 else { return nil }
        let verdict = RolloutHeader(agterm: agterm, inCwd: inCwd, owner: agterm ? CodexTranscript.owningSession(header: line) : nil)
        headerLock.lock()
        headers[key] = verdict
        headerLock.unlock()
        return verdict
    }

    private static func firstLine(_ url: URL) -> String? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: 256 * 1024) else { return nil }
        return String(decoding: data.prefix { $0 != 0x0A }, as: UTF8.self)
    }
}
