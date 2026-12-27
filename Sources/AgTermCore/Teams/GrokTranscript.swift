import Foundation

/// Grok's usage for Teams. `usage.json` has each finished turn with its time, tokens per model and
/// Grok's own cost, its subagents' included; `updates.jsonl` has the tool calls between turns.
public enum GrokTranscript {
    static let provider = "Grok"

    /// One event per model of each turn. A forked or resumed conversation repeats the turns it
    /// came from, so `counted` holds the turns already taken, across every conversation read.
    /// Turns from before `since` are left for the conversation they came from.
    public static func turns(usage: String, sessionID: String, cwd: String, since: Date = .distantPast, counted: inout Set<String>) -> [UsageEvent] {
        let project = TeamsLabels.projectKey(workDir: cwd, private: false)
        var events: [UsageEvent] = []
        for turn in JSONValue.parse(usage)?["turns"]?.array ?? [] {
            guard let ended = turn["endedAt"]?.string, let at = GrokAuth.date(ended), at >= since else { continue }
            let key = ([ended] + ["inputTokens", "outputTokens", "costUsdTicks"].map { String(turn[$0]?.int ?? 0) }).joined(separator: "|")
            guard counted.insert(key).inserted else { continue }
            let models = (turn["modelUsage"]?.object ?? [:]).sorted { $0.key < $1.key }
            let parts = models.isEmpty ? [(turn["primaryModelId"]?.string ?? "", turn)] : models.map { ($0.key, $0.value) }
            for (index, (model, counts)) in parts.enumerated() {
                func count(_ name: String) -> Int { max(counts[name]?.int ?? 0, 0) }
                var event = UsageEvent(at: at, provider: provider, model: model, projectKey: project, sessionID: sessionID)
                (event.cacheRead, event.cacheWrite) = (count("cachedReadTokens"), count("cacheCreationTokens"))
                // Grok's input includes what came from the cache.
                event.tokensIn = max(count("inputTokens") - event.cacheRead - event.cacheWrite, 0)
                (event.tokensOut, event.reasoning) = (count("outputTokens"), count("reasoningTokens"))
                event.costUSD = Double(count("costUsdTicks")) / GrokUsage.ticksPerUSD
                event.costIncomplete = counts["costUsdTicks"]?.int == nil
                event.isTurn = index == 0
                events.append(event)
            }
        }
        return events
    }

    /// `updates.jsonl`: your messages (for active time) and tool calls. No tokens or cost.
    public struct Activity: TranscriptLineParser {
        private let sessionID: String
        private let project: String
        private var model: String
        private var seen: Set<String> = []
        /// Lines each running call will have changed if it succeeds.
        private var pending: [String: ToolTally] = [:]
        public let prices: PriceCatalog
        public private(set) var events: [UsageEvent] = []

        /// `model`: the conversation's, until a message names one.
        public init(sessionID: String, cwd: String, model: String, prices: PriceCatalog = .builtIn) {
            self.sessionID = sessionID
            self.model = model
            self.prices = prices
            project = TeamsLabels.projectKey(workDir: cwd, private: false)
        }

        public mutating func feed(_ line: String) {
            // Most lines are pieces of replies.
            guard line.contains("\"tool_call") || line.contains("\"user_message_chunk\""), let row = JSONValue.parse(line),
                  let update = row["params"]?["update"], let seconds = row["timestamp"]?.int else { return }
            var event = UsageEvent(at: Date(timeIntervalSince1970: Double(seconds)), provider: provider, model: model,
                                   projectKey: project, sessionID: sessionID)
            let id = update["toolCallId"]?.string ?? ""
            switch update["sessionUpdate"]?.string {
            case "user_message_chunk":
                if let named = update["_meta"]?["modelId"]?.string, !named.isEmpty { (model, event.model) = (named, named) }
            case "tool_call":
                guard seen.insert(id).inserted else { return }
                let name = update["_meta"]?["x.ai/tool"]?["name"]?.string
                    ?? update["title"]?.string.flatMap { $0.split(separator: " ").first.map(String.init) } ?? ""
                event.tools = ToolTally().counting(name == "use_tool" ? .mcp : TeamsTools.classify(name))
                event.toolCalls = 1
                pending[id] = Self.edit(update["rawInput"])
            case "tool_call_update":
                guard let status = update["status"]?.string, ["completed", "failed"].contains(status),
                      let edit = pending.removeValue(forKey: id) else { return }
                event.tools = status == "failed" ? ToolTally(errors: 1, measured: 1) : edit.adding(ToolTally(measured: 1))
            default:
                return
            }
            events.append(event)
        }

        private static func edit(_ input: JSONValue?) -> ToolTally {
            guard let input else { return ToolTally() }
            if let new = input["new_string"]?.string {
                let lines = TeamsTools.replacementLines(old: input["old_string"]?.string ?? "", new: new)
                return ToolTally(filesChanged: 1, linesAdded: lines.added, linesRemoved: lines.removed)
            }
            guard input["file_path"] != nil, let content = input["content"]?.string else { return ToolTally() }
            return ToolTally(filesChanged: 1, linesAdded: TeamsTools.lineCount(content))
        }
    }
}
