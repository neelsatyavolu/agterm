import Foundation

/// Lines added and removed.
public struct LineChange: Equatable, Sendable {
    public var added: Int
    public var removed: Int

    public init(added: Int = 0, removed: Int = 0) {
        self.added = added
        self.removed = removed
    }

    public static func + (a: LineChange, b: LineChange) -> LineChange {
        LineChange(added: a.added + b.added, removed: a.removed + b.removed)
    }
}

/// Lines a Claude Code conversation really changed, from the diff Claude records with each result:
/// its edits' patches, and what its shell commands did to files. An edit that failed or was
/// refused counts for nothing, and neither do the unchanged lines an edit quotes.
///
/// Teams counts what edits asked for instead (`ToolTally`), the way agmux does.
public struct ClaudeEdits: Equatable, Sendable {
    /// By tool call, so a call copied into another file of the conversation counts once.
    public private(set) var changes: [String: LineChange] = [:]
    /// What calls without a result yet asked for: some subagents' results have no patch.
    private var asked: [String: LineChange] = [:]

    public init() {}

    mutating func feed(_ line: JSONValue) {
        for block in line.pointer("/message/content")?.array ?? [] {
            switch block["type"]?.string {
            case "tool_use":
                guard let id = block["id"]?.string, changes[id] == nil else { continue }
                asked[id] = Self.request(block["name"]?.string ?? "", block["input"])
            case "tool_result":
                guard let id = block["tool_use_id"]?.string else { continue }
                let request = asked.removeValue(forKey: id)
                guard block["is_error"]?.bool != true else { continue }
                if let change = Self.recorded(line["toolUseResult"]) ?? request { changes[id] = change }
            default:
                continue
            }
        }
    }

    /// The change in a result; nil when it says nothing about files.
    private static func recorded(_ result: JSONValue?) -> LineChange? {
        if let files = result?.pointer("/bashEditDiff/files")?.array {
            return files.map { hunks($0["hunks"]) }.reduce(LineChange(), +)
        }
        guard let patch = result?["structuredPatch"] else { return nil }
        // A new file has no patch, only its text.
        if patch.array?.isEmpty != false, result?["type"]?.string == "create" {
            return LineChange(added: TeamsTools.lineCount(result?["content"]?.string ?? ""))
        }
        return hunks(patch)
    }

    private static func hunks(_ hunks: JSONValue?) -> LineChange {
        var change = LineChange()
        for line in (hunks?.array ?? []).flatMap({ $0["lines"]?.array ?? [] }) {
            switch line.string?.utf8.first {
            case UInt8(ascii: "+"): change.added += 1
            case UInt8(ascii: "-"): change.removed += 1
            default: break
            }
        }
        return change
    }

    private static func request(_ tool: String, _ input: JSONValue?) -> LineChange? {
        switch tool {
        case "Edit": return replacement(input)
        case "MultiEdit": return (input?["edits"]?.array ?? []).map(replacement).reduce(LineChange(), +)
        case "Write": return LineChange(added: TeamsTools.lineCount(input?["content"]?.string ?? ""))
        default: return nil
        }
    }

    /// Without the lines the old and new text start and end with in common.
    private static func replacement(_ edit: JSONValue?) -> LineChange {
        var old = lines(edit?["old_string"])[...], new = lines(edit?["new_string"])[...]
        while let a = old.first, a == new.first { (old, new) = (old.dropFirst(), new.dropFirst()) }
        while let a = old.last, a == new.last { (old, new) = (old.dropLast(), new.dropLast()) }
        return LineChange(added: new.count, removed: old.count)
    }

    private static func lines(_ text: JSONValue?) -> [Substring] {
        let text = text?.string ?? ""
        return text.isEmpty ? [] : (text.hasSuffix("\n") ? text.dropLast() : text[...]).split(separator: "\n", omittingEmptySubsequences: false)
    }
}
