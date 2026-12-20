//! Spots an agent waiting for you to pick an answer, from the bottom of its screen, ported from
//! `Sources/AgTermCore/PermissionPrompt.swift` (`isVisible`). Claude Code doesn't ring the bell
//! for permission prompts, so the screen is the only sign.

/// How far up from the bottom to look, in non-blank lines.
const WINDOW: usize = 20;
/// Claude Code's, Codex's and Gemini CLI's marks for the highlighted answer.
const CURSORS: [char; 3] = ['❯', '›', '●'];

fn trim_borders(line: &str) -> &str {
    line.trim_matches(|c: char| c.is_whitespace() || "│┃║|".contains(c))
}

/// Up to three ASCII digits, as the Mac allows.
fn leading_digits(s: &str) -> Option<usize> {
    let n = s.chars().take_while(|c| c.is_ascii_digit()).count();
    (1..=3).contains(&n).then_some(n)
}

/// Grok's `3 (●) Yes, proceed` / `4 (○) No, reject`: Some(selected) for that shape.
fn radio_choice(line: &str) -> Option<bool> {
    let n = leading_digits(line)?;
    let rest = &line[n..];
    if rest.starts_with(" (●) ") {
        Some(true)
    } else if rest.starts_with(" (○) ") {
        Some(false)
    } else {
        None
    }
}

/// `❯ 2. No` or `2. No` (or Grok's radio shape): Some(selected) for a numbered answer.
fn choice(line: &str) -> Option<bool> {
    if let Some(selected) = radio_choice(line) {
        return Some(selected);
    }
    let mut rest = line;
    let selected = rest.chars().next().is_some_and(|c| CURSORS.contains(&c));
    if selected {
        let first = rest.chars().next().unwrap();
        rest = rest[first.len_utf8()..].trim_start_matches(' ');
    }
    let n = leading_digits(rest)?;
    rest[n..].starts_with(". ").then_some(selected)
}

/// True when a numbered choice sits under a selection cursor, next to a question or an Esc hint.
pub fn is_visible(lines: &[String]) -> bool {
    let all: Vec<&str> = lines.iter().map(|l| trim_borders(l)).filter(|l| !l.is_empty()).collect();
    let tail = &all[all.len().saturating_sub(WINDOW)..];
    // The highlighted answer is the last cursor line: Claude Code echoes a sent message with a ❯,
    // and its empty input box (a bare ❯) sits below that echo, never below a prompt.
    let last_cursor = tail.iter().rev().find(|l| l.chars().next().is_some_and(|c| CURSORS.contains(&c)));
    let choosing = tail.iter().any(|l| radio_choice(l) == Some(true))
        || last_cursor.is_some_and(|l| choice(l) == Some(true));
    if !choosing {
        return false;
    }
    tail.iter().any(|line| {
        let lower = line.to_lowercase();
        // "esc to interrupt" is a working agent's hint, not a question.
        line.ends_with('?')
            || (lower.contains("esc to") && !lower.contains("interrupt"))
            || lower.contains("esc skip")
            || lower.contains("esc cancel")
            || lower.contains("esc back")
            || lower.contains(":select")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(String::from).collect()
    }

    #[test]
    fn claude_permission_prompt() {
        let screen = lines("│ Do you want to proceed?\n│ ❯ 1. Yes\n│   2. No\n\n Esc to cancel · Tab to amend");
        assert!(is_visible(&screen));
    }

    #[test]
    fn codex_hooks_prompt() {
        assert!(is_visible(&lines("Hooks need review\n› 1. Review hooks\n  2. Trust all and continue\nenter confirm · esc skip")));
    }

    #[test]
    fn grok_radio_prompt() {
        assert!(is_visible(&lines("┃  ›  Remove notes.txt\n┃  1 (●) Yes, proceed\n┃  2 (○) No, reject\n1/2:select  │  Tab:next option")));
    }

    #[test]
    fn echoed_message_and_working_hint_are_not_prompts() {
        assert!(!is_visible(&lines("❯ 1. do this please?\n✻ Working… (esc to interrupt)\n❯ ")));
        assert!(!is_visible(&lines("1. first\n2. second\nAll done?")));
        assert!(!is_visible(&[]));
    }
}
