//! A model's ID as people say it, the same as the Mac app's `ModelName`.

const CLAUDE_FAMILIES: [&str; 4] = ["opus", "sonnet", "haiku", "fable"];

/// "claude-opus-5-6-20261101" reads "Opus 5.6", "gpt-6.1-sol" "GPT-6.1 Sol"; an ID it doesn't
/// know stays as it is, minus a date. None for an empty ID or a placeholder like "<synthetic>".
pub fn short(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() || id.starts_with('<') {
        return None;
    }
    // Bedrock and Vertex wrap the ID: "us.anthropic.claude-…-v1:0", "claude-…@20250514".
    let lower = id.to_lowercase();
    let core = lower.find("claude-").map_or(lower.as_str(), |at| &lower[at..]);
    let core = core.split(['@', ':']).next().unwrap_or(core);
    let parts: Vec<&str> = core.split('-').filter(|p| !p.is_empty() && !is_date(p) && !is_revision(p)).collect();
    let words = |parts: &[&str]| parts.iter().map(|p| capital(p)).collect::<Vec<_>>().join(" ");
    Some(match parts.as_slice() {
        [] => id.to_string(),
        ["gpt", version] => format!("GPT-{version}"),
        ["gpt", version, rest @ ..] => format!("GPT-{version} {}", words(rest)),
        ["grok", rest @ ..] if !rest.is_empty() => grok(rest),
        ["gemini", _, ..] => words(&parts),
        ["claude", ..] => match parts.iter().find(|p| CLAUDE_FAMILIES.contains(p)) {
            Some(family) => {
                let version = parts.iter().filter(|p| is_number(p)).copied().collect::<Vec<_>>().join(".");
                format!("{} {version}", capital(family)).trim_end().to_string()
            }
            None => parts.join("-"),
        },
        _ => parts.join("-"),
    })
}

/// "4.7-build-fast" reads "Grok 4.7 Build Fast", "4-1-fast" "Grok 4.1 Fast"; a release tag like "0309" is dropped.
fn grok(parts: &[&str]) -> String {
    let count = parts.iter().take_while(|p| p.contains('.') || (p.len() <= 2 && p.starts_with(|c: char| c.is_ascii_digit()))).count();
    let version = parts[..count].join(".");
    let words = parts[count..].iter().filter(|p| !is_number(p)).map(|p| capital(p));
    let name: Vec<String> = ["Grok".to_string(), version].into_iter().chain(words).filter(|w| !w.is_empty()).collect();
    name.join(" ").replace("Non ", "Non-")
}

fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn is_number(part: &str) -> bool {
    !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())
}

fn is_date(part: &str) -> bool {
    part.len() == 8 && is_number(part)
}

fn is_revision(part: &str) -> bool {
    part.strip_prefix('v').is_some_and(is_number)
}

#[cfg(test)]
mod tests {
    use super::short;

    #[test]
    fn reads_the_way_people_say_it() {
        for (id, name) in [
            ("claude-opus-5-6", "Opus 5.6"),
            ("claude-haiku-5-5-20260901", "Haiku 5.5"),
            ("us.anthropic.claude-sonnet-5-6-v1:0", "Sonnet 5.6"),
            ("claude-opus-4@20250514", "Opus 4"),
            ("gpt-6.1-sol", "GPT-6.1 Sol"),
            ("gpt-5.1", "GPT-5.1"),
            ("grok-4.7-build-fast", "Grok 4.7 Build Fast"),
            ("grok-4-1-fast", "Grok 4.1 Fast"),
            ("grok-4.20-0309-non-reasoning", "Grok 4.20 Non-Reasoning"),
            ("gemini-4-neon", "Gemini 4 Neon"),
            ("o3", "o3"),
        ] {
            assert_eq!(short(id).as_deref(), Some(name), "{id}");
        }
        assert_eq!(short("<synthetic>"), None);
        assert_eq!(short(" "), None);
    }
}
