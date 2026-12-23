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

/// What one request cost: tokens of input (not counting the cache), output, cache reads, and
/// cache writes kept five minutes and an hour. None for a model without a price.
pub fn cost(model: &str, input: u64, output: u64, read: u64, write: u64, hour_write: u64) -> Option<f64> {
    let key = key(model);
    let rates = *table().read().unwrap().get(&key)?;
    // Long prompts cost more: xAI from 200k tokens, OpenAI above 272k, Haiku 5.5 above 100k.
    let long = match key.as_str() {
        "claude-haiku-5-5" => Some((100_000, 5.0, 5.0)),
        k if k.starts_with("grok-") && k != "grok-4.7-build-fast" => Some((199_999, 2.0, 2.0)),
        k if ["gpt-5.4", "gpt-5.5", "gpt-5.6", "gpt-6", "gpt-daybreak"].iter().any(|p| k.starts_with(p)) && !k.ends_with("-mini") && !k.ends_with("-nano") => Some((272_000, 2.0, 1.5)),
        _ => None,
    };
    let prompt = input + read + write + hour_write;
    let (more_in, more_out) = long.filter(|(from, ..)| prompt > *from).map_or((1.0, 1.0), |(_, i, o)| (i, o));
    let into = input as f64 * rates.input + read as f64 * rates.cache_read + write as f64 * rates.cache_write + hour_write as f64 * rates.input * 2.0;
    Some((into * more_in + output as f64 * rates.output * more_out) / 1e6)
}

/// Uses the downloaded prices, and downloads them again once they're a day old.
pub fn keep_current() {
    let file: PathBuf = crate::paths::data_dir().join("prices.json");
    std::thread::spawn(move || loop {
        let use_file = || std::fs::read(&file).ok().and_then(|d| parse(&d)).filter(|t| !t.is_empty()).map(|new| {
            let mut all = (**table().read().unwrap()).clone();
            all.extend(new);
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
        assert_eq!(cost("claude-opus-5", 1_000_000, 0, 0, 0, 0), Some(5.0));
        assert_eq!(cost("claude-opus-5", 0, 1_000_000, 1_000_000, 0, 1_000_000), Some(25.0 + 0.5 + 10.0));
        assert_eq!(cost("gpt-6-sol", 300_000, 0, 0, 0, 0), Some(1.2), "a long prompt costs twice as much");
        assert_eq!(cost("somebody-elses-model", 1, 1, 0, 0, 0), None);
        assert!(parse(b"{\"models\":[{\"ids\":[\"x\"],\"input\":-1,\"output\":1,\"cacheRead\":1,\"cacheWrite\":1}]}").unwrap().is_empty());
    }
}
