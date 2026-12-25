//! Spots an agent waiting for you to pick an answer, from the bottom of its screen, ported from
//! `Sources/AgTermCore/PermissionPrompt.swift` (`isVisible`). Claude Code doesn't ring the bell
//! for permission prompts, so the screen is the only sign.

/// How far up from the bottom to look, in non-blank lines.
const WINDOW: usize = 20;
/// Claude Code's, Codex's and Gemini CLI's marks for the highlighted answer.
const CURSORS: [char; 3] = ['❯', '›', '●'];

/// The end of OpenCode's keys for a choice: "⇆ select  enter confirm", "↑↓ select  enter submit". It
/// marks its answer by color alone.
const OPENCODE_HINT: &str = "select  enter ";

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
    // A list without numbers says how to answer it on its last line ("enter to confirm · esc to …").
    let confirms = |l: &&&str| l.to_lowercase().contains("enter to confirm") || l.to_lowercase().contains("enter to select");
    if tail.iter().rev().take(3).any(|l| confirms(&l)) {
        return true;
    }
    if opencode_box(lines).is_some() {
        return true;
    }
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

/// The lines above OpenCode's keys when its box is what the screen ends with. Its input box is gone
/// then, so the same words in an answer aren't taken for one.
fn opencode_box(lines: &[String]) -> Option<Vec<&str>> {
    let mut shown: Vec<&str> = lines.iter().map(|l| trim_borders(l)).collect();
    shown.truncate(shown.iter().rposition(|l| !l.is_empty())? + 1);
    let hint = shown.pop()?;
    // A long permission box can push its △ heading off the screen.
    let known = hint.ends_with("esc dismiss")
        || shown.iter().any(|l| l.starts_with("△ "))
        || shown.iter().rev().take(2).chain([&hint]).any(|l| l.starts_with("Allow once "));
    (hint.contains(OPENCODE_HINT) && known).then_some(shown)
}

/// OpenCode's command or action it wants to take, or its question.
fn opencode_asks(lines: &[String]) -> Option<String> {
    let above = opencode_box(lines)?;
    if let Some(title) = above.iter().rposition(|l| l.starts_with("△ ")) {
        let mut said = above[title + 1..].iter().filter(|l| !l.is_empty());
        let action = said.clone().next().map(|l| l.trim_start_matches(|c: char| !c.is_alphabetic()).to_string());
        return said.find_map(|l| l.strip_prefix("$ ")).map(|c| format!("Run {c}")).or(action);
    }
    let first = above.iter().rposition(|l| parsed(l).is_some_and(|c| c.key == "1"))?;
    let end = above[..first].iter().rposition(|l| !l.is_empty())?;
    let start = above[..end].iter().rposition(|l| l.is_empty()).map_or(0, |i| i + 1);
    Some(above[start].to_string())
}

/// What the agent asks, in one line for its tab: the command it wants to run, else the question.
pub fn summary(lines: &[String]) -> Option<String> {
    if let Some(asked) = opencode_asks(lines) {
        return Some(asked);
    }
    let question = read(lines)?.question?;
    let shown: Vec<&str> = lines.iter().map(|l| trim_borders(l)).collect();
    let asked = shown.iter().rposition(|l| l.starts_with("Would you like to run"));
    let command = asked.and_then(|at| shown[at..].iter().find_map(|l| l.strip_prefix("$ ")));
    Some(command.map_or(question, |c| format!("Run {c}")))
}

/// One numbered answer. `key` is what to type for it.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub key: String,
    pub label: String,
    pub selected: bool,
}

/// What the agent asks, its answers, and the lines around the question that say what it's about.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prompt {
    pub question: Option<String>,
    pub choices: Vec<Choice>,
    pub about: Vec<String>,
}

/// How many description lines may sit between one answer and the next.
const GAP: usize = 4;
const ABOUT: usize = 4;

fn parsed(line: &str) -> Option<Choice> {
    let selected = choice(line)?;
    let bare = line.trim_start_matches(|c: char| CURSORS.contains(&c) || c == ' ');
    let digits = leading_digits(bare)?;
    let label = bare[digits..].trim_start_matches([' ', '.', '(', ')', '●', '○']);
    Some(Choice { key: bare[..digits].into(), label: label.trim().into(), selected })
}

/// The next answer from `index` (`step` is 1 or -1) when its number follows on.
fn neighbour(rows: &[Option<Choice>], tail: &[&str], index: usize, step: isize) -> Option<usize> {
    let number = |c: &Choice| c.key.parse::<isize>().ok();
    let here = number(rows[index].as_ref()?)?;
    for distance in 1..=GAP + 1 {
        let next = index.checked_add_signed(step * distance as isize).filter(|n| *n < rows.len())?;
        if let Some(found) = &rows[next] {
            return (number(found)? == here + step).then_some(next);
        }
        if tail[next].contains('?') {
            return None;
        }
    }
    None
}

fn is_rule(line: &str) -> bool {
    line.chars().all(|c| "─━═╌┄-╭╮╰╯┌┐└┘ ".contains(c))
}

/// The question and its answers, for the chat to show as buttons. None without a prompt.
pub fn read(lines: &[String]) -> Option<Prompt> {
    // Which answer OpenCode has highlighted shows only in color, so it gets no buttons.
    if !is_visible(lines) || opencode_box(lines).is_some() {
        return None;
    }
    let all: Vec<&str> = lines.iter().map(|l| trim_borders(l)).filter(|l| !l.is_empty()).collect();
    let tail = &all[all.len().saturating_sub(WINDOW)..];
    let rows: Vec<Option<Choice>> = tail.iter().map(|l| parsed(l)).collect();
    let cursor = rows.iter().rposition(|r| r.as_ref().is_some_and(|c| c.selected))?;
    let (mut first, mut last) = (cursor, cursor);
    while let Some(above) = neighbour(&rows, tail, first, -1) {
        first = above;
    }
    while let Some(below) = neighbour(&rows, tail, last, 1) {
        last = below;
    }
    let grok = radio_choice(tail[cursor]).is_some();
    let asked = tail[..first].iter().rposition(|l| l.contains('?') && !l.contains("? for shortcuts"));
    let at = asked.or_else(|| tail[..first].iter().rposition(|l| if grok { l.starts_with('›') } else { !is_rule(l) }));
    let question = at.map(|i| match tail[i].find('?') {
        Some(end) if asked.is_some() => tail[i][..=end].to_string(),
        _ => tail[i].trim_start_matches(['›', ' ']).to_string(),
    });
    let about = at.map(|i| {
        let mut above: Vec<&str> = tail[..i].iter().rev().take_while(|l| !is_rule(l)).take(ABOUT).copied().collect();
        above.reverse();
        let below = tail[i + 1..first].iter().filter(|l| !is_rule(l)).take(ABOUT).copied();
        above.into_iter().chain(below).map(String::from).collect()
    });
    Some(Prompt { question, choices: rows[first..=last].iter().flatten().cloned().collect(), about: about.unwrap_or_default() })
}

/// Claude Code's and Codex's input mode from their hint line ("accept edits on"), if they show one.
pub fn mode(lines: &[String]) -> Option<String> {
    let tail: Vec<&str> = lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let hint = |l: &&&str| l.to_lowercase().contains("shift+tab") || l.starts_with("⏵⏵") || l.starts_with('⏸');
    let line = tail[tail.len().saturating_sub(6)..].iter().rev().find(hint)?;
    let text = line.split(" (").next()?.split(" · ").next()?.trim_matches(|c: char| "⏵⏸▶ ".contains(c));
    (!text.is_empty() && text.chars().count() <= 40 && !text.to_lowercase().contains("shift+tab")).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(String::from).collect()
    }

    #[test]
    fn summary_is_what_codex_wants_to_run() {
        let screen = "Would you like to run the following command?\nReason: Do you approve running touch a.txt?\n$ touch a.txt\n\n› 1. Yes, proceed (y)\n  2. No (esc)\n\nPress enter to confirm or esc to cancel";
        let lines: Vec<String> = screen.lines().map(String::from).collect();
        assert_eq!(summary(&lines).as_deref(), Some("Run touch a.txt"));
        assert_eq!(summary(&["$ ls".to_string(), "› ".to_string()]), None);
    }

    #[test]
    fn opencodes_boxes() {
        let read = |lines: &[&str]| { let lines: Vec<String> = lines.iter().map(|l| l.to_string()).collect(); is_visible(&lines).then(|| summary(&lines)).flatten() };
        let command = ["  ┃", "  ┃  make a file", "  ┃", "     $ touch notes", "     ▣  Build · Mock", "  ┃", "  ┃  △ Permission required", "  ┃    # Shell command", "  ┃", "  ┃  $ touch notes", "  ┃", "  ┃", "  ┃   Allow once   Allow always   Reject          ctrl+f fullscreen  ⇆ select  enter confirm", "  ┃"];
        assert_eq!(read(&command).as_deref(), Some("Run touch notes"));
        let folder = ["     $ touch /private/tmp/x", "     ▣  Build · Mock", "  ┃", "  ┃  △ Permission required", "  ┃    ← Access external directory /private/tmp", "  ┃", "  ┃  Patterns", "  ┃", "  ┃  - /private/tmp/*", "  ┃", "  ┃   Allow once   Allow always   Reject", "  ┃", "  ┃  ctrl+f fullscreen  ⇆ select  enter confirm", "  ┃"];
        assert_eq!(read(&folder).as_deref(), Some("Access external directory /private/tmp"));
        let question = ["     ▣  Build · Mock", "  ┃", "  ┃  Tea or coffee?", "  ┃", "  ┃  1. Tea", "  ┃     Green", "  ┃  2. Coffee", "  ┃     Black", "  ┃  3. Type your own answer", "  ┃", "  ┃  ↑↓ select  enter submit  esc dismiss", "  ┃"];
        assert_eq!(read(&question).as_deref(), Some("Tea or coffee?"));
        let idle = ["  ┃  △ Permission required", "  ┃  $ touch notes", "     ▣  Build · Mock", "  ┃", "  ┃", "  ┃  Build · Mock Mock", "  ╹▀▀▀▀▀▀▀▀", "   ~/shop                       tab agents  ctrl+p commands"];
        assert_eq!(read(&idle), None);
        assert!(!is_visible(&lines("  In the menu: ↑↓ select  enter open\n❯")), "an answer about keys");
        assert!(!is_visible(&lines("  Its keys are:\n  ↑↓ select  enter open")));
        let clipped = ["  ┃  - /private/tmp/*", "  ┃   Allow once   Allow always   Reject      ⇆ select  enter confirm", "  ┃"];
        assert!(is_visible(&clipped.map(String::from)), "its heading is off the screen");
        let older: Vec<String> = ["❯ 1. Yes", "  2. No"].iter().chain(&question).map(|l| l.to_string()).collect();
        assert!(super::read(&older).is_none(), "answers of an older question");
    }

    #[test]
    fn claude_permission_prompt() {
        let screen = lines("│ Do you want to proceed?\n│ ❯ 1. Yes\n│   2. No\n\n Esc to cancel · Tab to amend");
        assert!(is_visible(&screen));
    }

    #[test]
    fn a_list_without_numbers() {
        let screen = lines("  Claude in Chrome extension detected\n  ❯ No, keep browser tools off\n    Yes, use my browser\n  enter to confirm · esc to keep browser tools off");
        assert!(is_visible(&screen));
        assert_eq!(read(&screen), None);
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

    #[test]
    fn reads_the_question_and_its_answers() {
        let keys = |p: &Prompt| p.choices.iter().map(|c| format!("{} {}{}", c.key, c.label, if c.selected { "*" } else { "" })).collect::<Vec<_>>();
        let claude = read(&lines("❯ 1. do this\n────────\n Bash command\n   npm test\n│ Do you want to proceed?\n│ ❯ 1. Yes\n│   2. Yes, always\n      for npm test\n│   3. No\n Esc to cancel")).unwrap();
        assert_eq!(claude.question.as_deref(), Some("Do you want to proceed?"));
        assert_eq!(keys(&claude), ["1 Yes*", "2 Yes, always", "3 No"]);
        assert_eq!(claude.about, ["Bash command", "npm test"]);
        let codex = read(&lines("Would you like to run this?\n$ npm test\n› 1. Yes\n  2. No\nenter confirm · esc cancel")).unwrap();
        assert_eq!((codex.about.as_slice(), codex.choices.len()), (["$ npm test".to_string()].as_slice(), 2));
        let grok = read(&lines("┃  ›  Remove notes.txt\n┃  1 (●) Yes, proceed\n┃  2 (○) No, reject\n  1/2:select")).unwrap();
        assert_eq!((grok.question.as_deref(), keys(&grok)), (Some("Remove notes.txt"), vec!["1 Yes, proceed*".to_string(), "2 No, reject".into()]));
        assert_eq!(read(&lines("$ ls")), None);
    }

    #[test]
    fn reads_the_mode() {
        assert_eq!(mode(&lines("❯ \n  ⏵⏵ accept edits on (shift+tab to cycle)")).as_deref(), Some("accept edits on"));
        assert_eq!(mode(&lines("❯ hello")), None);
    }
}
