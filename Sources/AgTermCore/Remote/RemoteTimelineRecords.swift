import Foundation

/// Conversations of the agents agterm finds through `AgentRecords` → timeline. Droid, Gemini CLI,
/// Kimi Code, Cursor Agent and Aider append lines; OpenCode and Kilo Code keep a database, and Cline
/// and Auggie one JSON document, so those are loaded whole. Formats were read off real conversations;
/// Gemini's replies, and Kimi's and Auggie's tool records, off the CLIs' own code.
struct RecordTimeline {
    private(set) var entries: [MobileTimelineEntry] = []
    private(set) var model: String?
    private let agent: TimelineFeed.Agent
    private var calls: [String: Int] = [:]
    /// Gemini writes a message again as it goes on, so its rows are made from the latest of each.
    private var gemini: [(id: String, message: JSONValue)] = []
    /// Aider's kind of the paragraph being read, which the next line of the same kind extends.
    private var aiderKind: String?

    init(agent: TimelineFeed.Agent) {
        self.agent = agent
    }

    // MARK: Lines

    /// One line, which starts at byte `start` (its row's id, for agents that give it none).
    mutating func feed(_ line: String, start: Int) {
        if agent == .aider { return aider(line, start: start) }
        guard let record = JSONValue.parse(line.rustTrimmed) else { return }
        // A line can hold a whole file; rows show far less.
        let v = line.utf8.count > TimelineFeed.codexStringLimit ? record.cappingStrings(at: TimelineFeed.codexStringLimit) : record
        let id = v["id"]?.string ?? "\(start)"
        switch agent {
        case .droid:
            guard v["type"]?.string == "message", let message = v["message"] else { return }
            blocks(message, id: id, ts: Self.time(v["timestamp"]))
        case .cursor:
            guard let message = v["message"], let role = v["role"]?.string else { return }
            blocks(message, role: role, id: id, ts: 0)
        case .kimi: kimi(v, id: id)
        case .gemini: feedGemini(v)
        default: return
        }
    }

    /// Call after a batch of lines: makes the rows of agents that rewrite earlier ones.
    mutating func settle() {
        guard agent == .gemini else { return }
        (entries, calls) = ([], [:])
        gemini.forEach { add(gemini: $0.message, id: $0.id) }
    }

    /// Anthropic-style content: text, thinking, tool calls and their results.
    private mutating func blocks(_ message: JSONValue, role: String? = nil, id: String, ts: Int) {
        let isUser = (role ?? message["role"]?.string) == "user"
        let content = message["content"]
        for (index, block) in (content?.array ?? [.object(["type": .string("text"), "text": content ?? .null])]).enumerated() {
            let rowID = index == 0 ? id : "\(id)-\(index)"
            switch block["type"]?.string {
            case "text":
                let text = block["text"]?.string ?? ""
                say(isUser ? "user" : "assistant", isUser ? Self.typed(text) : text.replacingOccurrences(of: "[REDACTED]", with: ""), id: rowID, ts: ts)
            case "thinking":
                say("thinking", block["thinking"]?.string, id: rowID, ts: ts)
            case "tool_use":
                // Cursor's transcript never says how a call went.
                call(block["name"]?.string, block["input"], callID: block["id"]?.string, id: rowID, ts: ts, status: agent == .cursor ? "ok" : "running")
            case "tool_result":
                result(block["tool_use_id"]?.string, Self.text(block["content"]), isError: block["is_error"]?.bool == true, ts: ts)
            default: break
            }
        }
    }

    private mutating func kimi(_ v: JSONValue, id: String) {
        let ts = v["time"]?.int ?? 0
        switch v["type"]?.string {
        case "llm.request": model = v["model"]?.string ?? model
        case "context.append_message":
            // The rest is what Kimi adds by itself.
            guard let message = v["message"], message["role"]?.string == "user", message.pointer("/origin/kind")?.string == "user" else { return }
            say("user", Self.text(message["content"]), id: message["id"]?.string ?? id, ts: ts)
        case "context.undo":
            var turns = v["count"]?.int ?? 0
            while turns > 0, let last = entries.lastIndex(where: { $0.kind == "user" }) {
                entries.removeSubrange(last...)
                turns -= 1
            }
            calls = calls.filter { $0.value < entries.count }
        case "agent.turn.ended":
            if let error = v["errorMessage"]?.string { say("assistant", "Kimi stopped: " + error, id: id, ts: ts) }
        case "context.append_loop_event":
            guard let event = v["event"] else { return }
            let id = event["uuid"]?.string ?? id
            switch event["type"]?.string {
            case "content.part":
                say("thinking", event.pointer("/part/think")?.string, id: id, ts: ts)
                say("assistant", event.pointer("/part/text")?.string, id: id, ts: ts)
            case "tool.call": call(event["name"]?.string, event["args"], callID: event["toolCallId"]?.string, id: id, ts: ts)
            case "tool.result":
                result(event["toolCallId"]?.string, Self.text(event.pointer("/result/output")), isError: event.pointer("/result/isError")?.bool == true, ts: ts)
            default: break
            }
        default: break
        }
    }

    private mutating func feedGemini(_ v: JSONValue) {
        if let all = v.pointer("/$set/messages")?.array {
            gemini = all.compactMap { message in message["id"]?.string.map { ($0, message) } }
        } else if let first = v["$rewindTo"]?.string {
            gemini = Array(gemini.prefix { $0.id != first })
        } else if let id = v["id"]?.string, v["type"] != nil {
            if let index = gemini.lastIndex(where: { $0.id == id }) { gemini[index].message = v } else { gemini.append((id, v)) }
        }
    }

    private mutating func add(gemini v: JSONValue, id: String) {
        let ts = Self.time(v["timestamp"]), text = Self.text(v["content"])
        switch v["type"]?.string {
        case "user": say("user", Self.typed(text), id: id, ts: ts)
        case "error": say("assistant", "Gemini stopped: " + text, id: id, ts: ts)
        case "gemini":
            model = v["model"]?.string ?? model
            let thoughts = v["thoughts"]?.array ?? []
            say("thinking", thoughts.compactMap { $0["description"]?.string ?? $0["subject"]?.string }.joined(separator: "\n\n"), id: id + "-t", ts: ts)
            say("assistant", text, id: id, ts: ts)
            for (index, tool) in (v["toolCalls"]?.array ?? []).enumerated() {
                let callID = tool["id"]?.string ?? "\(id)-\(index)"
                call(tool["name"]?.string, tool["args"], callID: callID, id: "\(id)-\(index)", ts: ts)
                let status = tool["status"]?.string ?? ""
                guard ["success", "error", "cancelled"].contains(status) else { continue }
                let responses = (tool["result"]?.array ?? []).map { part in
                    Self.text(part.pointer("/functionResponse/response")?.firstPresent(["output", "error"]) ?? part)
                }
                result(callID, responses.joined(separator: "\n"), isError: status != "success", ts: Self.time(tool["timestamp"]))
            }
        default: break
        }
    }

    /// `.aider.chat.history.md`: `####` is what you said, `>` what Aider printed, the rest its reply.
    /// Every run in the folder adds to one file, under a heading.
    private mutating func aider(_ line: String, start: Int) {
        if line.hasPrefix("# aider chat started at") {
            (entries, aiderKind) = ([], nil)
        } else if line.hasPrefix(">") {
            aiderKind = nil
        } else {
            let isUser = line.hasPrefix("#### ")
            let kind = isUser ? "user" : "assistant", text = isUser ? String(line.dropFirst(5)) : line
            if kind == aiderKind || (aiderKind == "assistant" && line.isBlank) {
                entries[entries.count - 1].text! += "\n" + text
            } else if !text.isBlank {
                say(kind, text, id: "\(start)", ts: 0)
                aiderKind = kind
            } else {
                aiderKind = nil
            }
        }
    }

    // MARK: Documents

    /// The whole conversation, for an agent that writes it as one JSON document.
    mutating func load(document v: JSONValue) {
        self = RecordTimeline(agent: agent)
        if agent == .cline {
            for (index, message) in (v["messages"]?.array ?? []).enumerated() {
                model = message.pointer("/modelInfo/id")?.string ?? model
                blocks(message, id: message["id"]?.string ?? "\(index)", ts: message["ts"]?.int ?? 0)
            }
            return
        }
        for (index, turn) in (v["chatHistory"]?.array ?? []).enumerated() {
            guard let exchange = turn["exchange"] else { continue }
            let id = "\(index)", ts = Self.time(turn["finishedAt"])
            model = exchange["model_id"]?.string ?? model
            for node in exchange["request_nodes"]?.array ?? [] {
                guard let done = node["tool_result_node"] else { continue }
                result(done["tool_use_id"]?.string, Self.text(done["content"]), isError: done["is_error"]?.bool == true, ts: ts)
            }
            say("user", exchange["request_message"]?.string, id: id + "-u", ts: ts)
            say("assistant", exchange["response_text"]?.string, id: id, ts: ts)
            for (number, node) in (exchange["response_nodes"]?.array ?? []).enumerated() {
                guard let tool = node["tool_use"], tool.isObject else { continue }
                call(tool["tool_name"]?.string, tool["input_json"], callID: tool["tool_use_id"]?.string, id: "\(id)-\(number)", ts: ts)
            }
        }
    }

    /// OpenCode's and Kilo's parts, oldest first.
    mutating func load(openCode rows: [OpenCodePart]) {
        self = RecordTimeline(agent: agent)
        for (index, row) in rows.enumerated() {
            if !row.model.isEmpty { model = row.model }
            if let part = JSONValue.parse(row.data) { add(openCode: part, row) }
            if !row.error.isEmpty, index + 1 == rows.count || rows[index + 1].message != row.message {
                say("assistant", (AgentKind.named(agent.rawValue)?.title ?? "The agent") + " stopped: " + row.error, id: row.message + "-error", ts: row.created)
            }
        }
    }

    private mutating func add(openCode part: JSONValue, _ row: OpenCodePart) {
        let ts = part.pointer("/time/start")?.int ?? part.pointer("/time/created")?.int ?? row.created
        switch part["type"]?.string {
        case "text":
            guard part["synthetic"]?.bool != true else { return }
            say(row.role == "user" ? "user" : "assistant", part["text"]?.string, id: row.id, ts: ts)
        case "reasoning": say("thinking", part["text"]?.string, id: row.id, ts: ts)
        case "tool":
            guard let state = part["state"] else { return }
            // OpenCode 2 has other names for the same things, and runs its MCP tools from code it writes.
            let code = state.pointer("/input/code").map { JSONValue.object(["description": $0]) }
            call(code == nil ? (part["tool"] ?? part["name"])?.string : "Code", code ?? state["input"], callID: row.id, id: row.id,
                 ts: state.pointer("/time/start")?.int ?? ts)
            let end = state.pointer("/time/end")?.int ?? part.pointer("/time/completed")?.int ?? ts
            if state["status"]?.string == "completed" { result(row.id, Self.text(state["output"] ?? state["content"]), isError: false, ts: end) }
            if state["status"]?.string == "error" {
                result(row.id, Self.text(state.pointer("/error/message") ?? state["error"]), isError: true, ts: end)
            }
        default: break
        }
    }

    // MARK: Rows

    private var prefix: String { agent.rawValue + "-" }

    private mutating func say(_ kind: String, _ text: String?, id: String, ts: Int) {
        guard let text = text?.rustTrimmed, !text.isEmpty else { return }
        entries.append(MobileTimelineEntry(id: prefix + id, kind: kind, text: text, ts: ts))
    }

    private mutating func call(_ rawName: String?, _ rawInput: JSONValue?, callID: String?, id: String, ts: Int, status: String = "running") {
        // Some send the arguments as JSON text; a patch can be plain text.
        let parsed = rawInput?.string.map { JSONValue.parse($0) ?? .object(["patch": .string($0)]) } ?? rawInput ?? .object([:])
        let name = Self.name(rawName ?? "tool"), input = Self.input(parsed)
        let (subject, detail) = TimelineTools.subjectDetail(name, input)
        let entry = MobileTimelineEntry(id: prefix + id, kind: "tool", lead: TimelineTools.lead(name), subject: subject, detail: detail,
                                        status: status, requestId: callID, toolName: name, ts: ts)
        if let callID { calls[callID] = entries.count }
        entries.append(TimelineTools.filled(entry, input: input))
    }

    private mutating func result(_ callID: String?, _ output: String, isError: Bool, ts: Int) {
        guard let callID, let index = calls[callID] else { return }
        var entry = TimelineTools.applyingResult(entries[index], content: output, isError: isError)
        entry.endTs = ts
        entries[index] = entry
    }

    // MARK: Names and arguments

    /// The Claude Code tool each agent's own matches, so the shared rows work unchanged.
    private static let names: [String: String] = [
        "read": "Read", "read_file": "Read", "view": "Read", "read_files": "Read",
        "edit": "Edit", "replace": "Edit", "strreplace": "Edit", "str-replace-editor": "Edit", "editor": "Edit", "replace_in_file": "Edit",
        "write": "Write", "write_file": "Write", "create": "Write", "save-file": "Write", "write_to_file": "Write",
        "bash": "Bash", "shell": "Bash", "execute": "Bash", "run_shell_command": "Bash", "launch-process": "Bash",
        "execute_command": "Bash", "run_commands": "Bash",
        "ls": "list_dir", "list": "list_dir", "list_directory": "list_dir", "list_files": "list_dir",
        "grep": "Grep", "grep_search": "Grep", "search_file_content": "Grep", "search_files": "Grep", "codebase-retrieval": "Grep",
        "google_web_search": "WebSearch", "web-search": "WebSearch", "fetchurl": "WebFetch", "web-fetch": "WebFetch", "todolist": "TodoWrite",
    ]

    static func name(_ raw: String) -> String {
        if let server = raw.range(of: "___") { return "mcp__" + raw[..<server.lowerBound] + "__" + raw[server.upperBound...] }
        return names[asciiLowercased(raw)] ?? raw
    }

    private static let keys: [(String, String)] = [
        ("old_str", "old_string"), ("new_str", "new_string"), ("old_str_1", "old_string"), ("new_str_1", "new_string"),
        ("old_text", "old_string"), ("new_text", "new_string"), ("patchText", "patch"), ("file_content", "content"),
        ("glob_pattern", "pattern"), ("patterns", "pattern"), ("folder", "path"), ("directory_path", "path"), ("dir_path", "path"),
        ("target_directory", "path"), ("search_term", "query"), ("information_request", "query"), ("url", "query"),
        ("commands", "command"), ("skill", "description"),
    ]

    /// `raw` with Claude Code's argument names added.
    static func input(_ raw: JSONValue) -> JSONValue {
        guard var fields = raw.object else { return raw }
        for (from, to) in keys where fields[to] == nil {
            guard let value = fields[from] else { continue }
            fields[to] = value.array.map { .string($0.compactMap(\.string).joined(separator: " ")) } ?? value
        }
        return .object(fields)
    }

    // MARK: Text

    /// The text in a string, a list of text parts, or an object that holds one.
    static func text(_ value: JSONValue?) -> String {
        guard let value else { return "" }
        if let text = value.string { return text }
        if let parts = value.array { return parts.map { text($0) }.filter { !$0.isEmpty }.joined(separator: "\n") }
        return value.firstPresent(["text", "output"])?.string ?? ""
    }

    /// What you typed in a message, without what the agent put around it.
    static func typed(_ text: String) -> String {
        let trimmed = text.rustTrimmed
        for tag in ["user_query", "user_input"] {
            guard let open = trimmed.range(of: "<" + tag), let start = trimmed[open.upperBound...].firstIndex(of: ">"),
                  let close = trimmed.range(of: "</\(tag)>", options: .backwards), start < close.lowerBound else { continue }
            return String(trimmed[trimmed.index(after: start)..<close.lowerBound]).rustTrimmed
        }
        let added = ["<system-reminder>", "<system-notification>", "<session_context>"]
        return added.contains(where: trimmed.hasPrefix) ? "" : trimmed
    }

    private static func time(_ value: JSONValue?) -> Int { value?.string.map(parseLogTimestamp) ?? 0 }
}

/// One part of an OpenCode or Kilo message, with what its message says; `data` is empty for a
/// message without parts.
public struct OpenCodePart: Equatable, Sendable {
    public var message: String
    public var role: String
    public var created: Int
    public var model: String
    public var error: String
    public var id: String
    public var data: String

    public init(message: String, role: String, created: Int, model: String = "", error: String = "", id: String, data: String) {
        (self.message, self.role, self.created, self.model, self.error, self.id, self.data) = (message, role, created, model, error, id, data)
    }
}
