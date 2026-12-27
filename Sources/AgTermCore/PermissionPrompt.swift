import Foundation

/// Spots an agent waiting for you to pick an answer, from the bottom of its screen. Claude Code
/// doesn't ring the bell for permission prompts, so the screen is the only sign.
///
/// Recorded shapes (Claude Code 2.1.310, Codex 0.163, Grok 1.0.79):
///
///     Do you want to proceed?            Hooks need review               ┃  ›  Remove notes.txt
///     ❯ 1. Yes                           › 1. Review hooks               ┃  1 (●) Yes, proceed
///       2. No                              2. Trust all and continue     ┃  2 (○) No, reject
///     Esc to cancel · Tab to amend         enter confirm · esc skip        1/2:select  │  Tab:next option
///
/// OpenCode 1.19 marks its answer by color alone; the last line says how to pick one:
///
///     △ Permission required                                      Tea or coffee?
///       # Shell command                                          1. Tea
///     $ touch notes                                              2. Coffee
///      Allow once   Allow always   Reject  ⇆ select  enter confirm    ↑↓ select  enter submit  esc dismiss
public enum PermissionPrompt {
    /// How far up from the bottom to look, in non-blank lines.
    static let window = 20
    /// How many description lines may sit between one answer and the next.
    static let gap = 4
    /// Claude Code's, Codex's and Gemini CLI's marks for the highlighted answer.
    private static let cursors: Set<Character> = ["❯", "›", "●"]
    private static let borders = CharacterSet(charactersIn: "│┃║|").union(.whitespaces)

    /// True when a numbered choice sits under a selection cursor, next to a question or an Esc hint.
    public static func isVisible(_ lines: [String]) -> Bool {
        let tail = lines.map { $0.trimmingCharacters(in: borders) }.filter { !$0.isEmpty }.suffix(window)
        // A list without numbers says how to answer it on its last line ("enter to confirm · esc to …").
        if tail.suffix(3).contains(where: { ["enter to confirm", "enter to select"].contains(where: $0.lowercased().contains) }) { return true }
        if openCodeBox(lines) != nil { return true }
        // The highlighted answer is the last cursor line: Claude Code echoes a sent message with a ❯
        // ("❯ 1. do this"), and its empty input box (a bare ❯) sits below that echo, never below a prompt.
        let lastCursor = tail.last { $0.first.map(cursors.contains) ?? false }
        let choosing = tail.contains { radioChoice($0)?.selected == true }
            || lastCursor.map { choice($0)?.selected == true } ?? false
        guard choosing else { return false }
        return tail.contains { line in
            let lower = line.lowercased()
            // "esc to interrupt" is a working agent's hint, not a question.
            return line.hasSuffix("?") || (lower.contains("esc to") && !lower.contains("interrupt"))
                || lower.contains("esc skip") || lower.contains("esc cancel") || lower.contains("esc back")
                || lower.contains(":select")
        }
    }

    /// The end of OpenCode's keys for a choice: "⇆ select  enter confirm", "↑↓ select  enter submit".
    private static let openCodeHint = "select  enter "

    /// The lines above OpenCode's keys when its box is what the screen ends with. Its input box is gone
    /// then, so the same words in an answer aren't taken for one.
    private static func openCodeBox(_ lines: [String]) -> ArraySlice<String>? {
        let shown = lines.map { $0.trimmingCharacters(in: borders) }
        guard let hint = shown.lastIndex(where: { !$0.isEmpty }), shown[hint].contains(openCodeHint) else { return nil }
        let box = shown[..<hint]
        // A long permission box can push its △ heading off the screen.
        let known = shown[hint].hasSuffix("esc dismiss") || box.contains { $0.hasPrefix("△ ") }
            || shown[...hint].suffix(3).contains { $0.hasPrefix("Allow once ") }
        return known ? box : nil
    }

    /// OpenCode's command or action it wants to take, or its question.
    private static func openCodeAsks(_ lines: [String]) -> String? {
        guard let shown = openCodeBox(lines) else { return nil }
        if let title = shown.lastIndex(where: { $0.hasPrefix("△ ") }) {
            let box = shown[(title + 1)...]
            if let command = box.first(where: { $0.hasPrefix("$ ") }) { return "Run " + command.dropFirst(2) }
            // "← Access external directory /tmp", after its icon.
            return box.first { !$0.isEmpty }.map { String($0.drop { !$0.isLetter }) }
        }
        return shown.lastIndex { choice($0)?.key == "1" }.flatMap { heading(above: $0, in: Array(shown), from: 0) }
    }

    /// What the agent asks, in one line for its tab: the command it wants to run, else the question.
    public static func summary(_ lines: [String]) -> String? {
        if let asked = openCodeAsks(lines) { return asked }
        guard let prompt = read(lines) else { return nil }
        let shown = lines.map { $0.trimmingCharacters(in: borders) }
        if let asked = shown.lastIndex(where: { $0.hasPrefix("Would you like to run") }),
           let command = shown[asked...].first(where: { $0.hasPrefix("$ ") }) {
            return "Run " + command.dropFirst(2)
        }
        return prompt.question
    }

    /// The question and its numbered answers, for the phone to show as buttons. Nil without a prompt.
    public static func read(_ lines: [String]) -> PromptInfo? {
        // Which answer OpenCode has highlighted shows only in color, so it gets no buttons.
        guard isVisible(lines), openCodeBox(lines) == nil else { return nil }
        let trimmed = lines.map { $0.trimmingCharacters(in: borders) }
        // Where each tail line sits in `trimmed`, which keeps the blank lines between paragraphs.
        let rows = Array(trimmed.indices.filter { !trimmed[$0].isEmpty }.suffix(window))
        let tail = rows.map { trimmed[$0] }
        let parsed = tail.map(choice)
        guard let cursor = parsed.lastIndex(where: { $0?.selected == true }) else { return nil }
        // The answers are the run of consecutive numbers around the cursor; numbered output above is not.
        var first = cursor, last = cursor
        while let above = neighbour(of: first, step: -1, in: parsed, tail: tail) { first = above }
        while let below = neighbour(of: last, step: 1, in: parsed, tail: tail) { last = below }
        // The question is the nearest line above with a "?", up to it (Codex runs on after it),
        // or else the first line of the paragraph above the choices ("Hooks need review").
        let question = tail[..<first].last { $0.contains("?") && !$0.contains("? for shortcuts") }
            .map { String($0[...$0.firstIndex(of: "?")!]) }
            ?? grokAction(tail[..<first], radio: radioChoice(tail[cursor]) != nil)
            ?? heading(above: rows[first], in: trimmed, from: rows[0])
        return PromptInfo(question: question, choices: parsed[first...last].compactMap { $0 })
    }

    /// The next answer up (`step` -1) or down (+1) from `index` when its number follows on, past
    /// up to `gap` lines of description (Claude's question tool puts one under each answer).
    private static func neighbour(of index: Int, step: Int, in parsed: [PromptChoice?], tail: [String]) -> Int? {
        guard let key = parsed[index].flatMap({ Int($0.key) }) else { return nil }
        var next = index + step
        while parsed.indices.contains(next), abs(next - index) <= gap + 1 {
            if let choice = parsed[next] { return Int(choice.key) == key + step ? next : nil }
            if tail[next].contains("?") { return nil }
            next += step
        }
        return nil
    }

    /// The top line of the paragraph just above `row`, not looking above `top`.
    private static func heading(above row: Int, in lines: [String], from top: Int) -> String? {
        var end = row - 1
        while end >= top, lines[end].isEmpty { end -= 1 }
        guard end >= top else { return nil }
        var start = end
        while start > top, !lines[start - 1].isEmpty { start -= 1 }
        return lines[start]
    }

    /// Grok names what it wants to do on a `›  Remove notes.txt` line above its choices.
    private static func grokAction(_ above: ArraySlice<String>, radio: Bool) -> String? {
        guard radio, let line = above.last(where: { $0.hasPrefix("›") }) else { return nil }
        let action = line.dropFirst().trimmingCharacters(in: .whitespaces)
        return action.isEmpty ? nil : action
    }

    /// Grok's `3 (●) Yes, proceed` / `4 (○) No, reject`; nil for any other line.
    private static func radioChoice(_ line: String) -> PromptChoice? {
        let digits = line.prefix { $0.isNumber }
        guard (1...3).contains(digits.count), digits.allSatisfy(\.isASCII) else { return nil }
        let rest = line.dropFirst(digits.count)
        let selected = rest.hasPrefix(" (●) ")
        guard selected || rest.hasPrefix(" (○) ") else { return nil }
        return PromptChoice(key: String(digits), label: rest.dropFirst(5).trimmingCharacters(in: .whitespaces), selected: selected)
    }

    /// `❯ 2. No` or `2. No` (or Grok's radio shape) as a choice; nil for any other line.
    private static func choice(_ line: String) -> PromptChoice? {
        if let radio = radioChoice(line) { return radio }
        var rest = Substring(line)
        let selected = rest.first.map(cursors.contains) ?? false
        if selected { rest = rest.dropFirst().drop { $0 == " " } }
        let digits = rest.prefix { $0.isNumber }
        // Up to three ASCII digits keeps the force unwraps and ±1 in read() safe ("½" and Int.max aren't answers).
        guard (1...3).contains(digits.count), digits.allSatisfy(\.isASCII), rest.dropFirst(digits.count).hasPrefix(". ")
        else { return nil }
        let label = rest.dropFirst(digits.count + 2).trimmingCharacters(in: .whitespaces)
        return PromptChoice(key: String(digits), label: label, selected: selected)
    }
}
