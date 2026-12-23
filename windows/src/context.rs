//! How big an agent's context window is, by model, for agents whose conversation file doesn't say.
//! As the Mac app's `ContextUse.swift`.

const FALLBACK: u64 = 200_000;
const SUFFIXES: [(&str, u64); 6] = [("[1m]", 1_000_000), ("[500k]", 500_000), ("[400k]", 400_000), ("[258k]", 258_000), ("[200k]", 200_000), ("[128k]", 128_000)];

/// The window of a Claude model; Codex and Grok report their own.
pub fn window(model: &str) -> u64 {
    if let Some((_, size)) = SUFFIXES.iter().find(|(suffix, _)| model.ends_with(suffix)) {
        return *size;
    }
    let old = model.contains("opus-4-5") || model.contains("haiku");
    match ["fable", "mythos", "opus", "sonnet"].iter().any(|family| model.contains(family)) {
        true if !old => 1_000_000,
        _ => FALLBACK,
    }
}

/// "940", "38k", "1M", "1.2M".
fn tokens(count: u64) -> String {
    match count {
        1_000_000.. => format!("{:.1}", count as f64 / 1e6).trim_end_matches(".0").to_string() + "M",
        1000.. => format!("{}k", (count as f64 / 1000.0).round()),
        _ => count.to_string(),
    }
}

/// "412k / 1M".
pub fn text(used: u64, window: u64) -> String {
    format!("{} / {}", tokens(used), tokens(window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_text() {
        assert_eq!(window("claude-opus-5-6"), 1_000_000);
        assert_eq!(window("claude-haiku-4-5-20251001"), 200_000);
        assert_eq!(window("claude-sonnet-5[200k]"), 200_000);
        assert_eq!(text(411_700, 1_000_000), "412k / 1M");
        assert_eq!(text(940, 1_250_000), "940 / 1.2M");
    }
}
