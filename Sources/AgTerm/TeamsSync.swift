import AgTermCore
import CryptoKit
import Foundation

/// Uploads hourly usage totals for agent sessions started in agterm, like agmux's Teams sync:
/// every 2 minutes while signed in, over agmux's 90-day window, sending only hours that changed.
@MainActor
final class TeamsSync {
    static let shared = TeamsSync()

    private static let interval: TimeInterval = 120
    private nonisolated static let windowDays = 90.0
    private static let maxBucketsPerUpload = 2000
    private var timer: Timer?
    private var running = false
    private let worker = DispatchQueue(label: "agterm.teams", qos: .utility)
    /// What the last sync read, so the next one reads only what agents added since.
    private var memory = Memory()
    /// Whether any of your teams shows Claude logins' emails, and when that was last asked.
    private var labelsWanted: (value: Bool, at: Date)?
    private static let labelsWantedFor: TimeInterval = 600

    func start() {
        let timer = Timer(timeInterval: Self.interval, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.sync() }
        }
        timer.tolerance = 20
        RunLoop.main.add(timer, forMode: .common)
        self.timer = timer
        syncSoon()
    }

    func syncSoon() {
        DispatchQueue.main.asyncAfter(deadline: .now() + 5) { [weak self] in self?.sync() }
    }

    func sync() {
        let account = TeamsAccount.shared
        guard !running, account.isSignedIn, let token = account.token else { return }
        running = true
        let claims = TeamsClaims.shared.sessions
        let spans = TeamsLoginSpans.shared.all
        let memory = memory
        worker.async { [weak self] in
            let result = Self.collectBuckets(claims: claims, spans: spans, memory: memory)
            let changes = Self.changes(buckets: result.buckets, accounts: result.accounts, ledger: Self.readLedger(), now: Date())
            Task { @MainActor in
                guard let self else { return }
                self.memory = result.memory
                let labels = await self.wantsLabels(token: token) ? AccountLabel.from(spans) : []
                await self.upload(changes, labels: labels, token: token)
                self.running = false
            }
        }
    }

    // MARK: Collecting

    /// What a sync keeps for the next one: each transcript's read position, parser state and
    /// events; where each Claude session's transcript is; which Codex rollouts agterm started, and
    /// for a subagent's or auto-review thread's rollout, the session it works for.
    struct Memory {
        struct Tail {
            var offset: UInt64
            var parser: any TranscriptLineParser
            var events: [UsageEvent]
            var priced: PricedModels
        }
        var tails: [String: Tail] = [:]
        var claudeFiles: [String: [URL]] = [:]
        var codexStarted: [String: Bool] = [:]
        var codexOwners: [String: String] = [:]
        var grokFolders: [String: URL] = [:]
        /// Antigravity databases: their size and date when read, and what was in them.
        var agy: [String: (stamp: String, folder: String, usage: AgyUsage)] = [:]
    }

    private nonisolated static func collectBuckets(claims: [TeamsClaims.Agent: [String: Date]], spans: [LoginSpan], memory: Memory)
        -> (buckets: [HourlyBucket], accounts: [AccountBucket], memory: Memory) {
        let cutoff = Date().addingTimeInterval(-windowDays * 86400)
        let claude = claims[.claude] ?? [:]
        // Costs are set per event when a line is first read, as agmux does.
        let prices = PriceList.current()
        var next = Memory(claudeFiles: memory.claudeFiles, codexStarted: memory.codexStarted, codexOwners: memory.codexOwners,
                          grokFolders: memory.grokFolders)
        var events: [UsageEvent] = []

        // Agents only append, so only the lines added since the last sync are read.
        func use(_ file: URL, parser makeParser: () -> any TranscriptLineParser) {
            // Per file, so URLs and strings made while reading are freed as it goes.
            autoreleasepool {
                // Not URL.resourceValues: it caches on the URL.
                guard let attributes = TranscriptFile.attributes(file.path),
                      let modified = attributes[.modificationDate] as? Date, modified >= cutoff,
                      let size = attributes[.size] as? UInt64 else { return }
                var tail = memory.tails[file.path]
                // A shorter file was replaced or rewritten, and a new price needs the requests again: start over.
                if tail.map({ size < $0.offset || $0.priced.isOutdated(by: prices) }) ?? true {
                    tail = Memory.Tail(offset: 0, parser: makeParser(), events: [], priced: PricedModels())
                }
                guard var tail else { return }
                if size > tail.offset {
                    guard let end = TranscriptFile.read(file.path, from: tail.offset, line: { tail.parser.feed($0) }) else { return }
                    tail.offset = end
                    tail.events = tail.parser.events
                    tail.priced = PricedModels(tail.events, prices: tail.parser.prices)
                }
                next.tails[file.path] = tail
                events += tail.events
            }
        }

        let home = URL(fileURLWithPath: NSHomeDirectory())
        // Claude: ~/.claude/projects/<encoded cwd>/<session id>.jsonl, only for sessions seen in agterm.
        let unfound = claude.keys.filter { next.claudeFiles[$0] == nil }
        if !unfound.isEmpty {
            let projects = home.appendingPathComponent(".claude/projects")
            for dir in (try? FileManager.default.contentsOfDirectory(at: projects, includingPropertiesForKeys: nil)) ?? [] {
                for id in unfound {
                    let file = dir.appendingPathComponent(id + ".jsonl")
                    if FileManager.default.fileExists(atPath: file.path) { next.claudeFiles[id, default: []].append(file) }
                }
            }
        }
        // Sorted, so an unchanged hour's costs add up in the same order, to the same last digit, every time.
        for (id, since) in claude.sorted(by: { $0.key < $1.key }) {
            let first = events.count
            for file in next.claudeFiles[id] ?? [] {
                let dir = file.deletingLastPathComponent().lastPathComponent
                use(file) { ClaudeTranscript.Parser(sessionID: id, fallbackDir: dir, prices: prices) }
                // Its subagents and workflow agents: their usage is the session's, not new sessions.
                for child in ClaudeTranscript.subagentFiles(of: file) {
                    use(child) { ClaudeTranscript.Parser(sessionID: id, fallbackDir: dir + "/" + id + "/subagents", prices: prices) }
                }
            }
            events.replaceSubrange(first..., with: events[first...].filter { $0.at >= since })
        }
        // Codex: rollouts whose header says they were started in agterm. A header never changes.
        let codexHome = ProcessInfo.processInfo.environment["CODEX_HOME"].map(URL.init(fileURLWithPath:))
            ?? home.appendingPathComponent(".codex")
        let sessions = codexHome.appendingPathComponent("sessions")
        if let walker = FileManager.default.enumerator(at: sessions, includingPropertiesForKeys: nil) {
            for case let file as URL in walker where file.pathExtension == "jsonl" {
                let started = next.codexStarted[file.path] ?? autoreleasepool {
                    firstLine(of: file).map { header in
                        let started = CodexTranscript.originator(header: header) == "agterm"
                        if started, let owner = CodexTranscript.owningSession(header: header) { next.codexOwners[file.path] = owner }
                        return started
                    }
                }
                // A header still being written (or unreadable) is asked again next time.
                if let started { next.codexStarted[file.path] = started }
                guard started == true else { continue }
                let first = events.count
                use(file) { CodexTranscript.Parser(sessionID: file.deletingPathExtension().lastPathComponent, prices: prices) }
                // A subagent's usage is its session's: not another session, and on that session's login.
                if let owner = next.codexOwners[file.path] {
                    for i in first..<events.count { events[i].sessionID = owner }
                }
            }
        }
        // Grok: what it writes when a turn ends, and its log for the tools in between.
        let grok = claims[.grok] ?? [:]
        if grok.keys.contains(where: { next.grokFolders[$0] == nil }) { next.grokFolders.merge(GrokFiles.folders(of: Set(grok.keys))) { old, _ in old } }
        var counted: Set<String> = []
        for (id, since) in grok.sorted(by: { $0.key < $1.key }) {
            guard let dir = next.grokFolders[id], let summary = GrokFiles.summary(dir) else { continue }
            let first = events.count
            use(dir.appendingPathComponent("updates.jsonl")) {
                GrokTranscript.Activity(sessionID: id, cwd: summary.cwd, model: summary.model, prices: prices)
            }
            events.replaceSubrange(first..., with: events[first...].filter { $0.at >= since })
            guard let usage = try? String(contentsOf: dir.appendingPathComponent("usage.json"), encoding: .utf8) else { continue }
            events += GrokTranscript.turns(usage: usage, sessionID: id, cwd: summary.cwd, since: since, counted: &counted)
        }
        for (id, since) in (claims[.agy] ?? [:]).sorted(by: { $0.key < $1.key }) {
            let file = AgyConversations.folder.appendingPathComponent(id + ".db")
            guard AgyConversations.changed(file) >= cutoff else { continue }
            var read = memory.agy[id] ?? ("", "", AgyUsage())
            let stamp = AgyConversations.stamp(file)
            if read.stamp != stamp {
                autoreleasepool {
                    guard let calls = AgyConversations.generations(file, from: read.usage.nextGeneration),
                          let steps = AgyConversations.steps(file, from: read.usage.nextStep) else { return }
                    calls.forEach { read.usage.add(generation: $0.index, $0.data) }
                    read.usage.add(steps: steps)
                    read.stamp = stamp
                }
            }
            if read.folder.isEmpty { read.folder = AgyConversations.metadata(file).flatMap(AgyUsage.workspace) ?? "" }
            next.agy[id] = read
            // Sent without its project, the same hour would count twice once the project is known.
            guard !read.folder.isEmpty else { continue }
            events += read.usage.events(sessionID: id, cwd: read.folder, prices: prices).filter { $0.at >= since }
        }
        // A request copied into both a session's transcript and a subagent's counts once.
        events = ClaudeTranscript.reconcile(events)
        let now = Date()
        let buckets = TeamsAggregator.buckets(events: events, now: now, timeZone: .current)
        let accounts = TeamsAggregator.accountBuckets(events: events, spans: LoginSpanIndex(spans), now: now)
        // An hour at the window's edge misses whatever was in transcripts now past it.
        let oldest = TeamsTime.hourKey(cutoff)
        return (buckets.filter { $0.hourUtc > oldest }, accounts.filter { $0.hourUtc > oldest }, next)
    }

    /// The first line, once it's complete (ends in a newline within the first 256 KB).
    private nonisolated static func firstLine(of url: URL) -> String? {
        guard let handle = try? FileHandle(forReadingFrom: url) else { return nil }
        defer { try? handle.close() }
        guard let data = try? handle.read(upToCount: 256 * 1024), let end = data.firstIndex(of: 0x0A) else { return nil }
        return String(decoding: data[..<end], as: UTF8.self)
    }

    /// The exact upload body for these sessions plus agterm's Codex sessions, without sending it
    /// (self-test and debugging).
    nonisolated static func previewPayload(claims: [TeamsClaims.Agent: [String: Date]]) -> [String: Any] {
        let collected = collectBuckets(claims: claims, spans: TeamsLoginSpans.shared.all, memory: Memory())
        return payload(buckets: collected.buckets, accounts: collected.accounts, labels: [])
    }

    /// One upload body: the service's `IncomingBucket`s plus the per-login split
    /// (docs/teams-usage-by-login.md in agmux). `accountsReported` tells the dashboard this app
    /// splits by login, so a member with nothing attributed isn't read as an old app.
    nonisolated static func payload(buckets: [HourlyBucket], accounts: [AccountBucket], labels: [AccountLabel]) -> [String: Any] {
        let encoder = JSONEncoder()
        func objects<T: Encodable>(_ values: [T]) -> [Any] { values.compactMap { try? JSONSerialization.jsonObject(with: encoder.encode($0)) } }
        var body: [String: Any] = ["batchId": UUID().uuidString.lowercased(), "timezone": TimeZone.current.identifier,
                                   "buckets": objects(buckets), "accountBuckets": objects(accounts), "accountsReported": true]
        if !labels.isEmpty { body["accountLabels"] = objects(labels) }
        return body
    }

    // MARK: Uploading

    private nonisolated static let stateURL = AgentIntegration.supportDir.appendingPathComponent("teams-sync-state.json")

    private nonisolated static func readLedger() -> UploadLedger {
        UploadLedger(entries: (try? JSONDecoder().decode([String: String].self, from: Data(contentsOf: stateURL))) ?? [:])
    }

    private static func save(_ ledger: UploadLedger) {
        do {
            try FileManager.default.createDirectory(at: stateURL.deletingLastPathComponent(), withIntermediateDirectories: true)
            try JSONEncoder().encode(ledger.entries).write(to: stateURL, options: .atomic)
        } catch {
            NSLog("agterm: couldn't save what Teams has: %@", error.localizedDescription)
        }
    }

    /// SHA-256 of the sorted JSON: stable across launches, unlike Swift's seeded hashValue.
    private nonisolated static func digest<T: Encodable>(_ value: T) -> String? {
        let encoder = JSONEncoder()
        encoder.outputFormatting = .sortedKeys
        return (try? encoder.encode(value)).map { SHA256.hash(data: $0).map { String(format: "%02x", $0) }.joined() }
    }

    /// One hour to send.
    struct Change<Value: Sendable>: Sendable {
        let key: String
        let hash: String
        let tokens: Int
        let value: Value
    }

    struct Changes: Sendable {
        var ledger: UploadLedger
        var buckets: [Change<HourlyBucket>]
        var accounts: [Change<AccountBucket>]
    }

    /// The hours whose totals differ from the last accepted upload.
    private nonisolated static func changes(buckets: [HourlyBucket], accounts: [AccountBucket], ledger: UploadLedger, now: Date) -> Changes {
        func change<T: Encodable & Sendable>(_ value: T, _ key: String, _ hour: String, _ tokens: Int) -> Change<T>? {
            guard let hash = digest(value), ledger.needs(key, hash: hash, tokens: tokens, hour: hour, now: now) else { return nil }
            return Change(key: key, hash: hash, tokens: tokens, value: value)
        }
        return Changes(ledger: ledger, buckets: buckets.compactMap { b in
            change(b, [b.hourUtc, b.provider, b.model, b.projectKey].joined(separator: "|"), b.hourUtc,
                   b.tokensIn + b.tokensOut + b.tokensCacheRead + b.tokensCacheWrite)
        }, accounts: accounts.compactMap { a in
            change(a, ["account", a.hourUtc, a.provider, a.identityHash].joined(separator: "|"), a.hourUtc,
                   a.tokensIn + a.tokensOut + a.tokensCacheRead + a.tokensCacheWrite)
        })
    }

    /// Uploads hours whose totals changed since the last accepted upload, with the per-login
    /// hours that changed and, when a team shows them, the Claude logins' emails.
    private func upload(_ changes: Changes, labels: [AccountLabel], token: String) async {
        var ledger = changes.ledger
        let labelsHash = labels.isEmpty ? nil : Self.digest(labels)
        let newLabels = labelsHash != nil && ledger[plain: "account-labels"] != labelsHash
        // The server deletes Claude emails when an owner turns sharing off, so forget what was
        // sent; turning it back on then sends them again.
        if labels.isEmpty, ledger[plain: "account-labels"] != nil {
            ledger[plain: "account-labels"] = nil
            Self.save(ledger)
        }
        guard !changes.buckets.isEmpty || !changes.accounts.isEmpty || newLabels else { return }
        let size = Self.maxBucketsPerUpload
        let chunks = max(1, (changes.buckets.count + size - 1) / size, (changes.accounts.count + size - 1) / size)
        do {
            for index in 0..<chunks {
                let part = Array(changes.buckets.dropFirst(index * size).prefix(size))
                let accountPart = Array(changes.accounts.dropFirst(index * size).prefix(size))
                let body = Self.payload(buckets: part.map(\.value), accounts: accountPart.map(\.value),
                                        labels: index == 0 && newLabels ? labels : [])
                let _: UploadReceipt = try await TeamsAccount.post("/api/metrics/upload", body: body, token: token)
                for item in part { ledger.accepted(item.key, hash: item.hash, tokens: item.tokens) }
                for item in accountPart { ledger.accepted(item.key, hash: item.hash, tokens: item.tokens) }
                if index == 0, newLabels { ledger[plain: "account-labels"] = labelsHash }
                // After each part, so a later one failing doesn't send this one again.
                ledger.forget(before: TeamsTime.hourKey(Date().addingTimeInterval(-Self.windowDays * 86400)))
                Self.save(ledger)
            }
            TeamsAccount.shared.lastUpload = Date()
        } catch TeamsAccount.TeamsError.unauthorized {
            TeamsAccount.shared.tokenRejected()
        } catch {
            NSLog("agterm: Teams upload failed: %@", error.localizedDescription)
        }
    }

    /// Whether any of your teams' owners turned on Shared Claude accounts, which is when Claude
    /// logins' emails go up with the usage. Asked at most every 10 minutes; unknown reads as no.
    private func wantsLabels(token: String) async -> Bool {
        if let cached = labelsWanted, Date().timeIntervalSince(cached.at) < Self.labelsWantedFor { return cached.value }
        var wanted = false
        do {
            let list: TeamList = try await TeamsAccount.send("GET", "/api/teams", token: token)
            for team in list.teams {
                let activity: Activity = try await TeamsAccount.send("GET", "/api/teams/\(team.id)/provider-accounts/activity", token: token)
                if activity.claudeActivity { wanted = true; break }
            }
        } catch {
            NSLog("agterm: couldn't read the teams' login settings: %@", error.localizedDescription)
            return labelsWanted?.value ?? false
        }
        labelsWanted = (wanted, Date())
        return wanted
    }

    private struct TeamList: Decodable { struct Team: Decodable { let id: String }; let teams: [Team] }
    private struct Activity: Decodable { let claudeActivity: Bool }
    private struct UploadReceipt: Decodable {}
}

/// Model prices: agterm's own list (`prices.json` in the repo, so a new model is priced without an
/// app update) over the built-in table, then OpenRouter's public list. Both lists are cached for a day.
enum PriceList {
    private static let sources: [(url: URL, cache: URL, valid: @Sendable (Data) -> Bool)] = [
        (URL(string: "https://openrouter.ai/api/v1/models")!, AgentIntegration.supportDir.appendingPathComponent("openrouter-models.json"),
         { (try? PriceCatalog(openRouterJSON: $0)) != nil }),
        (RemotePrices.url, AgentIntegration.supportDir.appendingPathComponent("prices.json"),
         { (try? PriceCatalog.builtIn.adding(priceList: $0)) != nil }),
    ]

    private static let lock = NSLock()
    /// The last catalog built, the files' dates it was built from, and when.
    nonisolated(unsafe) private static var built: (catalog: PriceCatalog, dates: [Date?], at: Date)?
    /// When each list was last asked for, so being offline doesn't ask on every call.
    nonisolated(unsafe) private static var asked: [URL: Date] = [:]

    /// The cached lists (each refreshed in the background when older than a day) over the
    /// built-in prices. Built again only when a list changes, or hourly.
    static func current() -> PriceCatalog {
        lock.lock()
        if let checked, Date().timeIntervalSince(checked.at) < 30 {
            defer { lock.unlock() }
            return checked.catalog
        }
        lock.unlock()
        let catalog = load()
        lock.lock()
        checked = (catalog, Date())
        lock.unlock()
        return catalog
    }

    /// The last answer, for the many transcripts one poll reads.
    nonisolated(unsafe) private static var checked: (catalog: PriceCatalog, at: Date)?

    private static func load() -> PriceCatalog {
        // Not URL.resourceValues: the static URL would keep its first date off the main thread,
        // and the list would be fetched on every sync once a day old.
        let dates = sources.map { (try? FileManager.default.attributesOfItem(atPath: $0.cache.path))?[.modificationDate] as? Date }
        for (source, date) in zip(sources, dates) where date.map({ Date().timeIntervalSince($0) > 86400 }) ?? true {
            refresh(source.url, to: source.cache, valid: source.valid)
        }
        lock.lock()
        defer { lock.unlock() }
        if let built, built.dates == dates, Date().timeIntervalSince(built.at) < 3600 { return built.catalog }
        var catalog = (try? Data(contentsOf: sources[0].cache)).flatMap { try? PriceCatalog(openRouterJSON: $0, fetchedAt: dates[0] ?? .distantPast) } ?? .builtIn
        if let data = try? Data(contentsOf: sources[1].cache), let withList = try? catalog.adding(priceList: data) { catalog = withList }
        built = (catalog, dates, Date())
        return catalog
    }

    private static func refresh(_ url: URL, to cache: URL, valid: @escaping @Sendable (Data) -> Bool) {
        lock.lock()
        let recent = asked[url].map { Date().timeIntervalSince($0) < 600 } ?? false
        if !recent { asked[url] = Date() }
        lock.unlock()
        guard !recent else { return }
        URLSession.shared.dataTask(with: url) { data, response, _ in
            guard let data, (response as? HTTPURLResponse)?.statusCode == 200, valid(data) else { return }
            try? FileManager.default.createDirectory(at: cache.deletingLastPathComponent(), withIntermediateDirectories: true)
            try? data.write(to: cache, options: .atomic)
        }.resume()
    }
}
