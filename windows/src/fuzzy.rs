//! Matching a few typed letters against names, for the command palette and the chat's menus.

/// How well `query`'s letters, in order, match `text`: more for runs and word starts. None when
/// they aren't all there.
pub fn score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut at, mut total, mut last) = (0, 0, None);
    for c in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = at + text[at..].iter().position(|t| *t == c)?;
        let starts_word = found == 0 || !text[found - 1].is_alphanumeric();
        total += 1 + if last.is_some_and(|l| l + 1 == found) { 4 } else { 0 } + if starts_word { 3 } else { 0 };
        last = Some(found);
        at = found + 1;
    }
    Some(total * 100 - text.len() as i32)
}
