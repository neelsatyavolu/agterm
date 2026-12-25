//! What models cost, from the repo's prices.json: built in, and downloaded once a day as the Mac
//! app does (`RemotePrices.swift`). Estimates at list prices, not invoices.

use serde::Deserialize;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

const URL: &str = "https://raw.githubusercontent.com/neelsatyavolu/agterm/main/prices.json";
const DAY: Duration = Duration::from_secs(86_400);
const MAX_BYTES: u64 = 1024 * 1024;

/// USD per million tokens. `cache_write` is the whole charge for those tokens, not a surcharge.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rates {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    /// What a long prompt multiplies these by.
    #[serde(default)]
    pub long: Option<LongPrompt>,
}

/// Once a request's whole prompt is over `over` tokens, its input classes cost `input` times as
/// much and its output `output` times.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
pub struct LongPrompt {
    pub over: u64,
    pub input: f64,
    pub output: f64,
}

/// How a request was answered, when that changes its price.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Service {
    /// Fast mode (OpenAI: once "priority").
    pub fast: bool,
    /// Kept in the US, for Claude.
    pub us_only: bool,
    /// Claude's own web searches, billed per search.
    pub searches: u32,
    /// A speed without a known price.
    pub unknown: bool,
}

/// What fast mode multiplies every token class by; None without a published fast price.
fn fast_multiplier(key: &str) -> Option<f64> {
    const DOUBLE: [&str; 21] = [
        "claude-fable-5-2", "claude-mythos-5-2", "claude-opus-5-6", "claude-opus-5-5", "claude-opus-5", "gpt-6.3-astra", "gpt-6.2-astra",
        "gpt-6.2-sol", "gpt-6.1-sol", "gpt-6.1-terra", "gpt-6-astra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6", "gpt-5.6-sol", "gpt-5.6-terra",
        "gpt-5.6-luna", "gpt-5.4", "gpt-5.4-mini", "gpt-5.3-codex", "gpt-5.2",
    ];
    if DOUBLE.contains(&key) { Some(2.0) } else { (key == "gpt-5.5").then_some(2.5) }
}

#[derive(Deserialize)]
struct Row {
    ids: Vec<String>,
    #[serde(flatten)]
    rates: Rates,
}

#[derive(Deserialize)]
struct File {
    models: Vec<Row>,
}

type Table = HashMap<String, Rates>;

pub fn parse(json: &[u8]) -> Option<Table> {
    let file: File = serde_json::from_slice(json).ok()?;
    let sane = |r: &Rates| [r.input, r.output, r.cache_read, r.cache_write].iter().all(|v| v.is_finite() && (0.0..10_000.0).contains(v));
    let rows = file.models.into_iter().filter(|m| sane(&m.rates));
    Some(rows.flat_map(|m| m.ids.into_iter().map(move |id| (id, m.rates))).collect())
}

fn table() -> &'static RwLock<Arc<Table>> {
    static TABLE: OnceLock<RwLock<Arc<Table>>> = OnceLock::new();
    TABLE.get_or_init(|| RwLock::new(Arc::new(parse(include_bytes!("../../prices.json")).unwrap_or_default())))
}

/// A model's id without its vendor and, for Claude's, its date and dots (they cost the same).
fn key(model: &str) -> String {
    let lower = model.trim().to_lowercase();
    let bare = ["openai/", "anthropic/", "x-ai/", "xai/"].iter().find_map(|v| lower.strip_prefix(v)).unwrap_or(&lower);
    if !bare.starts_with("claude-") {
        return bare.into();
    }
    let dated = bare.rsplit_once('-').filter(|(_, date)| date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()));
    dated.map_or(bare, |(name, _)| name).replace('.', "-")
}

/// What one request cost, from its tokens: input (not counting the cache), output, cache reads,
/// and cache writes kept five minutes and an hour. None for a model or speed without a price.
pub fn cost(model: &str, [input, output, read, write, hour_write]: [u64; 5], service: Service) -> Option<f64> {
    let key = key(model);
    let rates = *table().read().unwrap().get(&key)?;
    let prompt = input + read + write + hour_write;
    let (more_in, more_out) = rates.long.filter(|l| prompt > l.over).map_or((1.0, 1.0), |l| (l.input, l.output));
    let into = input as f64 * rates.input + read as f64 * rates.cache_read + write as f64 * rates.cache_write + hour_write as f64 * rates.input * 2.0;
    let claude = key.starts_with("claude-");
    let mut multiplier = if claude && service.us_only { 1.1 } else { 1.0 };
    if service.unknown {
        return None;
    }
    if service.fast {
        multiplier *= fast_multiplier(&key)?;
    }
    let searches = if claude { service.searches as f64 * 0.01 } else { 0.0 };
    Some((into * more_in + output as f64 * rates.output * more_out) / 1e6 * multiplier + searches)
}

/// Uses the downloaded prices, and downloads them again once they're a day old.
pub fn keep_current() {
    let file: PathBuf = crate::paths::data_dir().join("prices.json");
    std::thread::spawn(move || loop {
        let use_file = || std::fs::read(&file).ok().and_then(|d| parse(&d)).filter(|t| !t.is_empty()).map(|new| {
            let mut all = (**table().read().unwrap()).clone();
            for (id, mut rates) in new {
                // A list from before it said what long prompts cost.
                rates.long = rates.long.or_else(|| all.get(&id).and_then(|r: &Rates| r.long));
                all.insert(id, rates);
            }
            *table().write().unwrap() = Arc::new(all);
        });
        use_file();
        let age = std::fs::metadata(&file).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok());
        if age.is_none_or(|a| a > DAY) {
            let mut data = Vec::new();
            let got = ureq::get(URL).timeout(Duration::from_secs(20)).call().ok().map(|r| std::io::Read::read_to_end(&mut std::io::Read::take(r.into_reader(), MAX_BYTES), &mut data));
            if matches!(got, Some(Ok(_))) && parse(&data).is_some_and(|t| !t.is_empty()) {
                let _ = std::fs::write(&file, &data);
                use_file();
            }
        }
        std::thread::sleep(DAY / 4);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices_known_models_only() {
        assert_eq!(key("anthropic/claude-opus-4.1-20250805"), "claude-opus-4-1");
        assert_eq!(cost("claude-opus-5", [1_000_000, 0, 0, 0, 0], Service::default()), Some(5.0));
        assert_eq!(cost("claude-opus-5", [0, 1_000_000, 1_000_000, 0, 1_000_000], Service::default()), Some(25.0 + 0.5 + 10.0));
        assert_eq!(cost("gpt-6-sol", [300_000, 0, 0, 0, 0], Service::default()), Some(1.2), "a long prompt costs twice as much");
        let fast = Service { fast: true, ..Service::default() };
        assert_eq!(cost("claude-opus-5-6", [1_000_000, 0, 0, 0, 0], fast), Some(8.0));
        assert_eq!(cost("claude-sonnet-5-6", [1, 0, 0, 0, 0], fast), None, "no fast price is published");
        assert_eq!(cost("claude-opus-5-6", [0; 5], Service { searches: 3, ..Service::default() }), Some(0.03));
        assert_eq!(cost("gpt-6.3-astra", [1_000_000, 0, 0, 0, 0], fast), Some(32.0), "fast and long prompts add up");
        assert_eq!(cost("somebody-elses-model", [1, 1, 0, 0, 0], Service::default()), None);
        assert!(parse(b"{\"models\":[{\"ids\":[\"x\"],\"input\":-1,\"output\":1,\"cacheRead\":1,\"cacheWrite\":1}]}").unwrap().is_empty());
    }
}
