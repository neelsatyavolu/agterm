import Foundation

/// Model, tokens and cost of a conversation in an agent that keeps its own kind of record:
/// OpenCode and Kilo Code (a database), Pi, Gemini CLI and Kimi Code (a line per event) and
/// Droid (running totals). Formats were read off real conversations, Gemini's off its source.
public struct AgentTally: Equatable, Sendable {
    struct Call: Equatable, Sendable {
        var model: String
        var spec: TokenCostSpec
        /// What the agent says it cost. Zero can mean a subscription, so it's priced here instead.
        var usd: Double?
    }

    /// By the agent's own ID, so a call written again as it goes on replaces itself.
    private var calls: [String: Call] = [:]
    /// The latest call's model.
    public private(set) var model: String?

    /// What Pi or omp calls the conversation, and its first message for one without a name.
    private var name: String?
    private var firstPrompt: String?
    public var title: String? { name ?? firstPrompt }

    private var edits = RecordedEdits()
    /// OpenCode's and Kilo's edits are read apart from their replies, which can fail on its own.
    public var readEdits = false

    public init() {}

    /// Lines its edits changed, for agents that record them (not Gemini CLI and Kimi Code).
    public var lines: LineChange { edits.total }
    public func recordsLines(_ agent: String) -> Bool { readEdits || ["pi", "omp", "droid"].contains(agent) }

    public var tokens: Int { calls.values.reduce(0) { $0 + $1.spec.pureInput + $1.spec.pureOutput } }

    public func cost(_ prices: PriceCatalog) -> (usd: Double, incomplete: Bool) {
        calls.values.reduce((0, false)) { total, call in
            if let usd = call.usd, usd > 0 { return (total.0 + usd, total.1) }
            switch prices.cost(model: call.model, call.spec) {
            case .success(let usd): return (total.0 + usd, total.1)
            case .failure: return (total.0, true)
            }
        }
    }

    private mutating func add(_ id: String, _ model: String?, _ spec: TokenCostSpec, usd: Double? = nil) {
        guard spec.pureInput + spec.pureOutput + spec.cacheRead + spec.cacheWrite > 0 || usd ?? 0 > 0 else { return }
        let model = model ?? self.model ?? ""
        calls[id] = Call(model: model, spec: spec, usd: usd)
        if !model.isEmpty { self.model = model }
    }

    private static func spec(_ v: JSONValue?, input: String, output: [String], read: String, write: String) -> TokenCostSpec {
        func count(_ key: String) -> Int { max(v?[key]?.int ?? 0, 0) }
        return TokenCostSpec(pureInput: count(input), pureOutput: output.reduce(0) { $0 + count($1) },
                             cacheRead: count(read), cacheWrite: count(write))
    }

    // MARK: One agent's records

    /// One line of a Pi, omp, Gemini or Kimi conversation. `subagent` names the subagent of omp's that
    /// wrote it: its tokens and edits count, its model and first message aren't the conversation's.
    public mutating func feed(_ line: String, agent: String, subagent: String? = nil) {
        guard let v = JSONValue.parse(line) else { return }
        switch agent {
        case "pi", "omp":
            if subagent == nil { describe(pi: v) }
            guard let message = v["message"] else { return }
            edits.pi(message)
            guard message["role"]?.string == "assistant" else { return }
            let own = model
            defer { if subagent != nil { model = own } }
            let usage = message["usage"]
            let cost = usage?["cost"]
            let parts = ["input", "output", "cacheRead", "cacheWrite"].compactMap { cost?[$0]?.number }
            add((subagent.map { $0 + "/" } ?? "") + (v["id"]?.string ?? "\(calls.count)"), message["model"]?.string,
                Self.spec(usage, input: "input", output: ["output"], read: "cacheRead", write: "cacheWrite"),
                usd: cost?["total"]?.number ?? (parts.count == 4 ? parts.reduce(0, +) : nil))
        case "droid":
            if let message = v["message"] { edits.droid(message) }
        case "gemini":
            gemini(v)
            // Gemini writes the whole conversation again when it changes an earlier message.
            v.pointer("/$set/messages")?.array?.forEach { gemini($0) }
        case "kimi":
            guard v["type"]?.string == "usage.record" else { return }
            add("\(calls.count)", v["model"]?.string.map(PriceCatalog.slug),
                Self.spec(v["usage"], input: "inputOther", output: ["output"], read: "inputCacheRead", write: "inputCacheCreation"))
        default:
            return
        }
    }

    /// The model and title a line of Pi's or omp's names. omp keeps the title on its first line, and
    /// adds a line when it changes.
    private mutating func describe(pi v: JSONValue) {
        switch v["type"]?.string {
        case "model_change": model = PiTimeline.model(v) ?? model
        case "title", "title_change":
            if let title = v["title"]?.string, !title.isBlank { name = PiTitle.withoutLabel(title) }
        case "session_info": name = v["name"]?.string.flatMap { $0.isBlank ? nil : $0 }
        case "message":
            guard firstPrompt == nil, let message = v["message"], message["role"]?.string == "user" else { return }
            firstPrompt = ConversationParser.promptTitle(PiTimeline.content(message))
        default: break
        }
    }

    private mutating func gemini(_ message: JSONValue) {
        guard message["type"]?.string == "gemini", let id = message["id"]?.string, let tokens = message["tokens"] else { return }
        var spec = Self.spec(tokens, input: "input", output: ["output", "thoughts"], read: "cached", write: "")
        // Its input includes what came from the cache, but not what its tools sent.
        spec.pureInput = max(spec.pureInput - spec.cacheRead, 0) + max(tokens["tool"]?.int ?? 0, 0)
        add(id, message["model"]?.string, spec)
    }

    /// One of OpenCode's or Kilo's assistant messages.
    public mutating func add(openCode id: String, _ data: String) {
        // OpenCode 2 keeps the role beside the message.
        guard let v = JSONValue.parse(data), v["role"]?.string ?? "assistant" == "assistant", let tokens = v["tokens"] else { return }
        var spec = Self.spec(tokens, input: "input", output: ["output"], read: "", write: "")
        spec.cacheRead = max(tokens.pointer("/cache/read")?.int ?? 0, 0)
        spec.cacheWrite = max(tokens.pointer("/cache/write")?.int ?? 0, 0)
        // Older versions count the reasoning in the output, and then the total has no room for it.
        let counted = spec.pureInput + spec.pureOutput + spec.cacheRead + spec.cacheWrite
        if tokens["total"]?.int != counted { spec.pureOutput += max(tokens["reasoning"]?.int ?? 0, 0) }
        add(id, v["modelID"]?.string ?? v.pointer("/model/id")?.string, spec, usd: v["cost"]?.number)
    }

    /// One of its edits: what it says it added and removed, or a new file's text.
    public mutating func add(openCodeEdit id: String, added: Int, removed: Int, written: String?) {
        edits.set(id, written.map { LineChange(added: TeamsTools.lineCount($0)) } ?? LineChange(added: added, removed: removed))
    }

    /// Droid's `<session>.settings.json`: totals only. Priced in small pieces, as one request that
    /// size would get the higher price of a very long prompt.
    public mutating func set(droid settings: String) {
        calls = [:]
        guard let v = JSONValue.parse(settings) else { return }
        let all = Self.spec(v["tokenUsage"], input: "inputTokens", output: ["outputTokens", "thinkingTokens"],
                            read: "cacheReadTokens", write: "cacheCreationTokens")
        // One you set up yourself reads "custom:GLM-5.1-[My plan]-0".
        var model = v["model"]?.string ?? ""
        if model.hasPrefix("custom:") {
            model = String(model.dropFirst("custom:".count))
            if let label = model.range(of: "-[") { model = String(model[..<label.lowerBound]) }
        }
        let pieces = (all.pureInput + all.cacheRead + all.cacheWrite) / 50_000 + 1
        for piece in 0..<pieces {
            func part(_ count: Int) -> Int { count / pieces + (piece < count % pieces ? 1 : 0) }
            add("\(piece)", model, TokenCostSpec(pureInput: part(all.pureInput), pureOutput: part(all.pureOutput),
                                                             cacheRead: part(all.cacheRead), cacheWrite: part(all.cacheWrite)))
        }
    }
}
