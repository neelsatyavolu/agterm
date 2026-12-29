import Foundation

/// Pi appends a tree to one JSONL file. Extend the current branch in place and
/// replay its ancestors only when a new entry branches from an earlier one.
struct PiTimeline {
    private var nodes: [String: JSONValue] = [:]
    private var leaf: String?
    private(set) var missingBranch = false
    private var calls: [String: Int] = [:]
    private(set) var entries: [MobileTimelineEntry] = []
    private(set) var model: String?
    private(set) var effort: String?
    private(set) var context: Int?

    mutating func feed(_ line: String, start: Int) {
        guard let value = JSONValue.parse(line), let type = value["type"]?.string, !["session", "title"].contains(type) else { return }
        let node = line.utf8.count > 256 * 1024 ? value.cappingStrings(at: 256 * 1024) : value
        let id = node["id"]?.string ?? "line-\(start)"
        guard nodes[id] == nil else { return }
        if let parent = node["parentId"], parent.string != leaf {
            // The first row of a tail normally points outside it. Only a later
            // switch to an unknown parent needs a look further back.
            if let key = parent.string, leaf != nil, nodes[key] == nil { missingBranch = true }
            var branch: [String] = []
            var next = parent.string
            var seen = Set<String>()
            while let key = next, let row = nodes[key], seen.insert(key).inserted {
                branch.append(key)
                next = row["parentId"]?.string
            }
            entries = []
            calls = [:]
            model = nil
            effort = nil
            context = nil
            for key in branch.reversed() { add(nodes[key]!, id: key) }
        }
        nodes[id] = node
        leaf = id
        add(node, id: id)
    }

    private mutating func add(_ node: JSONValue, id: String) {
        let id = "pi-" + id
        let msg = node["message"] ?? node
        let ts = msg["timestamp"]?.int ?? parseLogTimestamp(node["timestamp"]?.string ?? "")
        switch node["type"]?.string {
        case "model_change": model = Self.model(node)
        case "thinking_level_change": effort = node["thinkingLevel"]?.string
        case "compaction": context = nil
        case "branch_summary": text(node["summary"]?.string, id, "assistant", ts)
        case "custom_message" where node["display"]?.bool == true: text(Self.content(node), id, "assistant", ts)
        case "message":
            switch msg["role"]?.string {
            case "user": text(Self.content(msg), id, "user", ts)
            case "assistant":
                model = msg["model"]?.string ?? model
                if let usage = msg["usage"] {
                    let total = usage["totalTokens"]?.int ?? 0
                    let used = total > 0 ? total : ["input", "output", "cacheRead", "cacheWrite"].reduce(0) { $0 + max(0, usage[$1]?.int ?? 0) }
                    if used > 0 { context = used }
                }
                text(msg["content"]?.string, id, "assistant", ts)
                for (i, block) in (msg["content"]?.array ?? []).enumerated() {
                    let key = "\(id)-\(i)"
                    switch block["type"]?.string {
                    case "text": text(block["text"]?.string, key, "assistant", ts)
                    case "thinking": text(block["thinking"]?.string, key, "thinking", ts)
                    case "toolCall":
                        guard let name = block["name"]?.string, let call = block["id"]?.string else { continue }
                        let input = block["arguments"] ?? .object([:])
                        let (subject, detail) = TimelineTools.subjectDetail(name, input)
                        let entry = MobileTimelineEntry(id: key, kind: "tool", lead: TimelineTools.lead(name), subject: subject,
                                                        detail: detail, status: "running", requestId: call, toolName: name, ts: ts)
                        calls[call] = entries.count
                        entries.append(TimelineTools.filled(entry, input: input))
                    default: break
                    }
                }
                if msg["stopReason"]?.string == "aborted" {
                    entries.append(MobileTimelineEntry(id: id + "-stop", kind: "interrupted", ts: ts))
                } else if msg["stopReason"]?.string == "error" {
                    text(msg["errorMessage"]?.string, id + "-error", "assistant", ts)
                }
            case "toolResult":
                guard let call = msg["toolCallId"]?.string, let index = calls.removeValue(forKey: call) else { return }
                let failed = msg["isError"]?.bool == true
                var entry = TimelineTools.applyingResult(entries[index], content: Self.content(msg), isError: failed)
                let diff = msg.pointer("/details/patch")?.string ?? msg.pointer("/details/diff")?.string
                if !failed, let patch = diff, !patch.isEmpty {
                    let counts = TimelineTools.countDiffPlusMinus(patch)
                    entry.body = timelineTruncate(patch, TimelineTools.diffBodyLimit)
                    (entry.additions, entry.deletions) = counts
                }
                // omp's edits name their file only in the result.
                if entry.subject == nil, let path = (msg.pointer("/details/path") ?? msg.pointer("/details/editedPaths")?.array?.first)?.string {
                    let more = (msg.pointer("/details/editedPaths")?.array?.count ?? 1) - 1
                    entry.subject = TimelineTools.shortPath(path) + (more > 0 ? " and \(more) more" : "")
                }
                entry.endTs = ts
                entries[index] = entry
            case "bashExecution":
                let failed = msg["cancelled"]?.bool == true || (msg["exitCode"]?.int ?? 0) != 0
                entries.append(MobileTimelineEntry(id: id, kind: "tool", lead: "Ran", subject: msg["command"]?.string,
                                                    status: failed ? "error" : "ok", body: timelineTruncate(msg["output"]?.string ?? "", TimelineTools.resultBodyLimit),
                                                    toolName: "bash", ts: ts))
            default: break
            }
        default: break
        }
    }

    /// Pi names the model, omp `provider/model`.
    static func model(_ change: JSONValue) -> String? {
        change["modelId"]?.string ?? change["model"]?.string.map { $0.split(separator: "/", maxSplits: 1).last.map(String.init) ?? $0 }
    }

    static func content(_ msg: JSONValue) -> String {
        guard let blocks = msg["content"]?.array else { return msg["content"]?.string ?? "" }
        return blocks.compactMap { block in
            block["type"]?.string == "image" ? "[Image]" : block["text"]?.string
        }.joined(separator: "\n")
    }

    private mutating func text(_ text: String?, _ id: String, _ kind: String, _ ts: Int) {
        guard let text, !text.isBlank else { return }
        entries.append(MobileTimelineEntry(id: id, kind: kind, text: text, ts: ts))
    }
}
