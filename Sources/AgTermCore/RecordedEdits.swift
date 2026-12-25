/// Lines changed by an agent that records each edit in its own way: Pi a patch, Droid every line it
/// showed, OpenCode and Kilo Code two numbers. An edit that failed counts for nothing.
struct RecordedEdits: Equatable, Sendable {
    /// By tool call, so one written again as it goes on replaces itself.
    private var changes: [String: LineChange] = [:]
    /// New files whose result only says it went well.
    private var asked: [String: LineChange] = [:]

    var total: LineChange { changes.values.reduce(LineChange(), +) }

    mutating func set(_ id: String, _ change: LineChange) { changes[id] = change }

    mutating func pi(_ message: JSONValue) {
        for block in message["content"]?.array ?? [] where block["type"]?.string == "toolCall" && block["name"]?.string == "write" {
            ask(block["id"]?.string, block.pointer("/arguments/content"))
        }
        guard message["role"]?.string == "toolResult", let id = message["toolCallId"]?.string else { return }
        settle(id, failed: message["isError"]?.bool == true, message.pointer("/details/patch")?.string.map { patch in
            // The file's names come before its first hunk; after that `+++` is a line too.
            let lines = patch.split(separator: "\n").drop { !$0.hasPrefix("@@") }
            return LineChange(added: lines.filter { $0.hasPrefix("+") }.count, removed: lines.filter { $0.hasPrefix("-") }.count)
        })
    }

    mutating func droid(_ message: JSONValue) {
        for block in message["content"]?.array ?? [] {
            if block["type"]?.string == "tool_use", block["name"]?.string == "Create" {
                ask(block["id"]?.string, block.pointer("/input/content"))
            }
            guard block["type"]?.string == "tool_result", let id = block["tool_use_id"]?.string else { continue }
            let text = block["content"]?.string ?? ""
            let shown = text.contains("diffLines") ? JSONValue.parse(text)?["diffLines"]?.array?.map { $0["type"]?.string } : nil
            settle(id, failed: block["is_error"]?.bool == true, shown.map { lines in
                LineChange(added: lines.filter { $0 == "added" }.count, removed: lines.filter { $0 == "removed" }.count)
            })
        }
    }

    private mutating func ask(_ id: String?, _ content: JSONValue?) {
        if let id { asked[id] = LineChange(added: TeamsTools.lineCount(content?.string ?? "")) }
    }

    private mutating func settle(_ id: String, failed: Bool, _ change: LineChange?) {
        let request = asked.removeValue(forKey: id)
        if !failed, let change = change ?? request { changes[id] = change }
    }
}
