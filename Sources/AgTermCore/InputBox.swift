import Foundation

/// What is in an agent's input box, read off its screen, so a message from another agent never
/// goes out with something you were still writing.
///
/// Recorded shapes (Claude Code 2.1.357, Codex 0.179, Grok 1.0.119); the cursor is in the box and
/// placeholder text is dim:
///
///     ──────────────        › Ask Codex to do anything        ╭──────────────╮
///     ❯ draft one                                             │ ❯ draft one  │
///       draft two                                             │   draft two  │
///     ──────────────                                          ╰──────────────╯
///
/// Antigravity's (1.6) is Claude Code's with a `>`, which is also how text is quoted, so it only
/// counts right under the box's top line.
public enum InputBox: Equatable, Sendable {
    case empty
    case draft
    /// Something is there, but its first line isn't on screen or the box is in another mode (`!`).
    case cutOff
    /// No input box at the cursor.
    case unknown

    /// One screen row, a character per column.
    public struct Row {
        public let text: [Character]
        public let dim: [Bool]
        public init(text: [Character], dim: [Bool]) {
            self.text = text
            self.dim = dim
        }
    }

    private static let marks: Set<Character> = ["❯", "›"]
    private static let borders: Set<Character> = ["│", "┃", "║", "|"]
    private static let rules: Set<Character> = ["─", "━", "╭", "┌"]

    private static let bottoms: Set<Character> = ["╰", "└"]

    /// Has text past column `column` that isn't a placeholder.
    private static func isWritten(_ row: Row, after column: Int) -> Bool {
        row.text.indices.contains { $0 > column && !isBlank(row.text[$0]) && !row.dim[$0] }
    }

    private static func isBlank(_ c: Character) -> Bool { c.isWhitespace || c == "\0" || borders.contains(c) }

    private static func startsWithRule(_ row: Row) -> Bool {
        row.text.first { !isBlank($0) }.map(rules.contains) ?? false
    }

    /// `x` and `y` are the cursor's column and row.
    public static func read(_ rows: [Row], x: Int, y: Int, agent: String? = nil) -> InputBox {
        // Pi 0.70 has no prompt glyph. Only send into a blank editor bounded by its two rules.
        if agent == "pi" {
            guard y > 0, y + 1 < rows.count, x == 0 else { return .cutOff }
            func rule(_ row: Row) -> Bool { row.text.prefix(5).elementsEqual("─────") }
            guard rule(rows[y - 1]), rule(rows[y + 1]) else { return .cutOff }
            return rows[y].text.allSatisfy { $0 == " " || $0 == "\0" } ? .empty : .draft
        }
        guard rows.indices.contains(y) else { return .unknown }
        for index in stride(from: y, through: 0, by: -1) {
            let row = rows[index]
            guard let first = row.text.firstIndex(where: { !isBlank($0) }) else { continue }
            if rules.contains(row.text[first]) { return index == y ? .unknown : .cutOff }
            guard marks.contains(row.text[first]) || row.text[first] == ">" && index > 0 && startsWithRule(rows[index - 1]) else { continue }
            guard index == y, x <= first + 2 else { return .draft }
            if isWritten(row, after: first) { return .draft }
            // A draft can start with an empty line and have the cursor on it: look on, to the box's
            // bottom line, or in Codex's box, which has none, to the first empty line.
            let bordered = index > 0 && startsWithRule(rows[index - 1])
            for below in rows[(index + 1)...] {
                guard let start = below.text.firstIndex(where: { !isBlank($0) }) else { if bordered { continue } else { break } }
                if rules.contains(below.text[start]) || bottoms.contains(below.text[start]) { break }
                if isWritten(below, after: start - 1) { return .draft }
            }
            return .empty
        }
        return .unknown
    }

    /// The agent already holds a draft you put away yourself; putting another away could replace it.
    public static func hasStash(_ rows: [Row]) -> Bool {
        rows.contains { row in
            let text = String(row.text).trimmingCharacters(in: .whitespaces.union(["\0"]))
            return text.hasSuffix("· draft stashed") || text == "draft stashed" || text.contains("─ Stashed ─")
        }
    }
}

/// The keys that put a whole draft away and bring it back once a message has been sent.
public struct DraftKeys: Equatable, Sendable {
    public let putAway: String
    /// Sent after the message. Empty when the agent brings the draft back by itself.
    public let bringBack: [String]

    public init(putAway: String, bringBack: [String]) {
        self.putAway = putAway
        self.bringBack = bringBack
    }

    /// Claude Code and Grok stash with ⌃S. Codex keeps what ⌃C clears in its history, where it is
    /// second to the message just sent. On an empty box ⌃C would interrupt Codex, so check first.
    public static func of(_ agent: String) -> DraftKeys? {
        switch agent {
        case "claude", "grok": return DraftKeys(putAway: "\u{13}", bringBack: [])
        case "codex": return DraftKeys(putAway: "\u{3}", bringBack: ["\u{1b}[A", "\u{1b}[A"])
        default: return nil
        }
    }
}
