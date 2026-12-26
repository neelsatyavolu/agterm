import Foundation

/// Antigravity's usage for Teams, from what `AgyUsage` read of a conversation's database.
extension AgyUsage {
    /// When a step happened and what it did.
    struct StepFact: Equatable, Sendable {
        let at: Int?
        let isUser: Bool
        let tools: ToolTally

        init(_ step: AgyStep, entries: [MobileTimelineEntry]) {
            let times = ProtoFields(step.payload).message(5)
            at = AgyTimeline.time(times?.message(8)) ?? AgyTimeline.time(times?.message(1))
            isUser = step.type == AgyTimeline.StepType.user
            // A reply lists its calls too; the step that ran each one is what counts.
            let runs = step.type == AgyTimeline.StepType.reply ? [] : entries.filter { $0.kind == "tool" }
            tools = runs.reduce(ToolTally()) { total, run in
                let name = run.toolName ?? ""
                let (added, removed) = run.status == "ok" ? (run.additions ?? 0, run.deletions ?? 0) : (0, 0)
                return total.counting(name == "call_mcp_tool" ? .mcp : TeamsTools.classify(name))
                    .adding(ToolTally(errors: run.status == "error" ? 1 : 0, measured: ["ok", "error"].contains(run.status) ? 1 : 0,
                                      filesChanged: added + removed > 0 ? 1 : 0, linesAdded: added, linesRemoved: removed))
            }
        }
    }

    /// One event per model call. A call has no time of its own, so it gets its reply's; one that
    /// failed before replying gets the time of the call before it (or after, for the first).
    public func events(sessionID: String, cwd: String, prices: PriceCatalog) -> [UsageEvent] {
        let project = TeamsLabels.projectKey(workDir: cwd, private: false)
        let calls = generations.sorted { $0.key < $1.key }.map(\.value)
        let times = calls.map { call in call.steps.lazy.compactMap { facts[$0]?.at }.first }
        guard var last = times.compactMap({ $0 }).first else { return [] }
        var prompts = facts.filter(\.value.isUser).keys.sorted()[...]
        return zip(calls, times).map { call, time in
            last = time ?? last
            var event = UsageEvent(at: Date(timeIntervalSince1970: Double(last) / 1000), provider: "Antigravity", model: call.model,
                                   projectKey: project, sessionID: sessionID)
            (event.tokensIn, event.tokensOut, event.cacheRead) = (call.input, call.output, call.cacheRead)
            switch prices.cost(model: call.model, TokenCostSpec(pureInput: call.input, pureOutput: call.output, cacheRead: call.cacheRead)) {
            case .success(let usd): event.costUSD = usd
            case .failure: event.costIncomplete = true
            }
            event.tools = call.steps.compactMap { facts[$0]?.tools }.reduce(ToolTally()) { $0.adding($1) }
            event.toolCalls = event.tools.calls
            // The first call after a message of yours is that turn's.
            if let step = call.steps.first, let prompt = prompts.first, prompt < step {
                event.isTurn = true
                prompts = prompts.drop { $0 < step }
            }
            return event
        }
    }

    /// The folder a conversation works in, from its metadata's `file://` workspace.
    public static func workspace(_ metadata: Data) -> String? { workspace(ProtoFields(metadata), depth: 0) }

    private static func workspace(_ message: ProtoFields, depth: Int) -> String? {
        for case .bytes(let data) in message.fields.map(\.value) {
            if data.starts(with: Data("file://".utf8)), let url = String(data: data, encoding: .utf8) {
                let path = String(url.dropFirst("file://".count))
                return path.removingPercentEncoding ?? path
            }
            if depth < 4, let found = workspace(ProtoFields(data), depth: depth + 1) { return found }
        }
        return nil
    }
}
