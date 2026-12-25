//! What a tab's agent has used: the tokens and cost in its conversation file, read as it grows.

use crate::prices::{self, Service};
use crate::codex_usage::{Added, Counter};
use crate::context;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Read at most this much at a time, so a huge conversation never holds a thread's memory.
const CHUNK: u64 = 8 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage {
    /// The model of the latest turn.
    pub model: Option<String>,
    /// Input and output tokens, not counting the cache.
    pub tokens: u64,
    pub cost: f64,
    /// Some turns couldn't be priced, so `cost` is too low.
    pub partial: bool,
    /// Codex's plan limits, as its last reply gave them.
    pub limits: Option<Value>,
    /// Tokens the latest request sent, and the size of the context window.
    pub context: Option<(u64, u64)>,
}

impl Usage {
    /// "412k / 1M context", and how much of Codex's plan limits is used.
    pub fn room_text(&self) -> Vec<String> {
        let context = self.context.map(|(used, window)| format!("{} context", context::text(used, window)));
        let windows = self.limits.as_ref().and_then(|l| l["windows"].as_array()).into_iter().flatten();
        let limits = windows.filter_map(|w| Some(format!("{} {}%", w["name"].as_str()?, w["used_percent"].as_f64()?)));
        context.into_iter().chain(limits).collect()
    }

    /// "$1.24", or None until something was spent.
    pub fn cost_text(&self) -> Option<String> {
        (self.cost.is_finite() && self.cost >= 0.005).then(|| format!("${:.2}{}", self.cost, if self.partial { "+" } else { "" }))
    }

    fn add(&mut self, turn: &Turn) {
        self.tokens += turn.counts[0] + turn.counts[1];
        match prices::cost(&turn.model, turn.counts, turn.service) {
            Some(cost) => self.cost += cost,
            None => self.partial = true,
        }
    }
}

/// One reply (Claude) or turn (Codex).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Turn {
    /// Names the reply wherever it's written: forks copy the conversation they came from.
    pub id: String,
    /// Unix seconds; 0 when the file doesn't say.
    pub at: i64,
    pub model: String,
    /// Tokens: input, output, cache read, cache write, cache write kept an hour.
    pub counts: [u64; 5],
    pub service: Service,
}

/// A conversation file's turns, for the Usage window.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Log {
    /// The folder the conversation is in.
    pub folder: Option<String>,
    pub turns: Vec<Turn>,
}

pub(crate) fn count(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// One conversation file, read from where it was left.
#[derive(Default)]
struct Reader {
    offset: u64,
    half: Vec<u8>,
    usage: Usage,
    /// Claude: a reply is written several times as it streams; its last usage counts.
    replies: HashMap<String, Turn>,
    /// Codex's requests; `counter` says which count.
    turns: Vec<Turn>,
    counter: Counter,
    folder: Option<String>,
    /// Codex: the speed it's set to.
    service: Service,
}

impl Reader {
    fn follow(&mut self, agent: &str, path: &Path) -> Option<()> {
        match agent {
            "codex" => self.read(path, Reader::codex, &[b"token_count", b"token_usage_record", b"turn_context", b"session_meta", b"thread_settings"]),
            _ => self.read(path, Reader::claude, &[b"\"usage\""]),
        }
    }

    fn read(&mut self, path: &Path, line: fn(&mut Reader, &Value), needles: &[&[u8]]) -> Option<()> {
        // Most lines are messages and tool output; only these are worth parsing.
        let finders: Vec<_> = needles.iter().map(memchr::memmem::Finder::new).collect();
        let mut file = std::fs::File::open(path).ok()?;
        let length = file.metadata().ok()?.len();
        if length < self.offset {
            *self = Reader::default();
        }
        while self.offset < length {
            file.seek(SeekFrom::Start(self.offset)).ok()?;
            let mut data = Vec::new();
            let got = file.by_ref().take(CHUNK).read_to_end(&mut data).ok()? as u64;
            if got == 0 {
                break;
            }
            self.offset += got;
            let mut bytes = std::mem::take(&mut self.half);
            bytes.extend(data);
            let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
            self.half = bytes.split_off(whole);
            for text in bytes.split(|b| *b == b'\n').filter(|l| finders.iter().any(|f| f.find(l).is_some())) {
                if let Ok(value) = serde_json::from_slice(text) {
                    line(self, &value);
                }
            }
        }
        Some(())
    }

    fn claude(&mut self, line: &Value) {
        self.find_folder(&line["cwd"]);
        let Some(message) = line.get("message").filter(|_| line["type"] == "assistant") else { return };
        let (Some(usage), Some(model)) = (message.get("usage"), message.get("model").and_then(Value::as_str)) else { return };
        if model.starts_with('<') {
            return;
        }
        let write = count(usage, "cache_creation_input_tokens");
        let hour = usage.pointer("/cache_creation/ephemeral_1h_input_tokens").and_then(Value::as_u64).unwrap_or(0).min(write);
        let counts = [count(usage, "input_tokens"), count(usage, "output_tokens"), count(usage, "cache_read_input_tokens"), write - hour, hour];
        let sent = counts[0] + counts[2] + write;
        if sent > 0 && line["isSidechain"] != true {
            self.usage.context = Some((sent, context::window(model)));
        }
        let id = format!("{}{}", message["id"].as_str().unwrap_or_default(), line["requestId"].as_str().unwrap_or_default());
        let id = if id.is_empty() { format!("line {} {}", line["uuid"], self.replies.len()) } else { id };
        self.usage.model = Some(model.into());
        let at = line["timestamp"].as_str().and_then(crate::iso::parse).unwrap_or(0);
        let service = Service {
            fast: usage["speed"] == "fast",
            us_only: usage["inference_geo"] == "us",
            searches: usage.pointer("/server_tool_use/web_search_requests").and_then(Value::as_u64).unwrap_or(0) as u32,
            unknown: false,
        };
        self.replies.insert(id.clone(), Turn { id, at, model: model.into(), counts, service });
    }

    fn find_folder(&mut self, cwd: &Value) {
        if self.folder.is_none() {
            self.folder = cwd.as_str().map(String::from);
        }
    }

    fn codex(&mut self, line: &Value) {
        let payload = &line["payload"];
        self.find_folder(&payload["cwd"]);
        if line["type"] == "session_meta" {
            self.counter.header(payload);
        }
        if line["type"] == "turn_context" {
            self.counter.turn(payload);
            self.usage.model = payload["model"].as_str().map(String::from).or(self.usage.model.take());
        }
        if payload["thread_settings"].is_object() {
            let tier = payload["thread_settings"]["service_tier"].as_str().unwrap_or("default");
            self.service = Service { fast: matches!(tier, "fast" | "priority"), unknown: !matches!(tier, "" | "default" | "auto" | "standard" | "fast" | "priority"), ..Service::default() };
        }
        let at = line["timestamp"].as_str().and_then(crate::iso::parse).unwrap_or(0);
        if line["type"] == "token_usage_record" {
            let added = self.counter.record(payload, at);
            return self.codex_request(added, at);
        }
        if payload["type"] != "token_count" {
            return;
        }
        if payload["rate_limits"].is_object() {
            self.usage.limits = Some(limits(&payload["rate_limits"], line["timestamp"].as_str()));
        }
        let sent = count(&payload["info"]["last_token_usage"], "input_tokens");
        if let (1.., Some(window)) = (sent, payload["info"]["model_context_window"].as_u64()) {
            self.usage.context = Some((sent, window));
        }
        let added = self.counter.total(line, at);
        self.codex_request(added, at);
    }

    fn codex_request(&mut self, added: Option<Added>, at: i64) {
        let Some(added) = added else { return };
        self.counter.keep(&added);
        let [input, output, cached, write] = added.counts;
        let cached = cached.min(input);
        let write = write.min(input - cached);
        // Several requests at once can't be told from one long prompt, which costs more.
        let service = Service { unknown: self.service.unknown || !added.one_request, ..self.service };
        self.turns.push(Turn { id: added.id, at, model: self.usage.model.clone().unwrap_or_default(), counts: [input - cached - write, output, cached, write, 0], service });
    }
}

fn limits(rate: &Value, at: Option<&str>) -> Value {
    let window = |w: &Value| {
        let minutes = w["window_minutes"].as_u64()?;
        let name = if minutes % 1440 == 0 { format!("{} days", minutes / 1440) } else { format!("{} hours", minutes / 60) };
        Some(json!({"name": name, "used_percent": w["used_percent"].as_f64()?.round(), "resets_at": w["resets_at"].as_i64().map(crate::iso::format)}))
    };
    let windows: Vec<Value> = [&rate["primary"], &rate["secondary"]].into_iter().filter_map(window).collect();
    json!({"agent": "codex", "plan": rate["plan_type"].as_str().unwrap_or(""), "checked_at": at,
           "windows": windows})
}

fn grok(session: &Path) -> Option<Usage> {
    let file: Value = serde_json::from_slice(&std::fs::read(session.join("usage.json")).ok()?).ok()?;
    let s = &file["session"];
    let signals: Value = std::fs::read(session.join("signals.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (sent, window) = (count(&signals, "contextTokensUsed"), count(&signals, "contextWindowTokens"));
    Some(Usage {
        model: s["primaryModelId"].as_str().map(String::from),
        tokens: (count(s, "inputTokens")).saturating_sub(count(s, "cachedReadTokens")) + count(s, "outputTokens"),
        // Grok counts in ten-billionths of a dollar.
        cost: s["costUsdTicks"].as_f64().unwrap_or(0.0) / 1e10,
        context: (sent > 0 && window > 0).then_some((sent, window)),
        ..Usage::default()
    })
}

/// Every `.jsonl` under `folder`, at any depth.
fn find_conversations(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        // Not following links, which could lead back here.
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            find_conversations(&path, found);
        } else if path.extension().is_some_and(|e| e == "jsonl") {
            found.push(path);
        }
    }
}

/// Usage of the conversations in open tabs.
#[derive(Default)]
pub struct Meter {
    readers: HashMap<PathBuf, Reader>,
}

impl Meter {
    /// `path` is Claude's or Codex's conversation file, or Grok's session folder.
    pub fn read(&mut self, agent: &str, path: &Path) -> Option<Usage> {
        let mut files: Vec<PathBuf> = vec![path.into()];
        match agent {
            "grok" => return grok(path),
            "codex" => {}
            // Its subagents and workflow agents write their own files beside it.
            "claude" => find_conversations(&path.with_extension("").join("subagents"), &mut files),
            _ => return None,
        }
        let mut usage: Option<Usage> = None;
        // A request copied into both the conversation and a subagent's counts once.
        let mut replies: HashMap<&str, &Turn> = HashMap::new();
        for file in &files {
            self.readers.entry(file.clone()).or_default().follow(agent, file);
        }
        for reader in files.iter().filter_map(|f| self.readers.get(f)) {
            usage.get_or_insert_with(|| reader.usage.clone());
            for turn in reader.replies.values() {
                let kept = replies.entry(&turn.id).or_insert(turn);
                if turn.counts.iter().sum::<u64>() > kept.counts.iter().sum() {
                    *kept = turn;
                }
            }
        }
        let mut usage = usage?;
        replies.values().for_each(|turn| usage.add(turn));
        // Priced each time, as a new price list can arrive while the tab is open.
        files.iter().filter_map(|f| self.readers.get(f)).flat_map(|r| r.counter.billed(&r.turns)).for_each(|turn| usage.add(turn));
        Some(usage)
    }

    /// The turns in one conversation file of Claude's or Codex's.
    pub fn log(&mut self, agent: &str, file: &Path) -> Option<Log> {
        let reader = self.readers.entry(file.into()).or_default();
        reader.follow(agent, file)?;
        let turns = reader.replies.values().chain(reader.counter.billed(&reader.turns)).cloned().collect();
        Some(Log { folder: reader.folder.clone(), turns })
    }

    /// Codex's plan limits, from the newest reply that gave them.
    pub fn limits(&self) -> Option<Value> {
        self.readers.values().filter_map(|r| r.usage.limits.clone()).max_by_key(|l| l["checked_at"].as_str().map(String::from))
    }

    /// Lets go of conversations no open tab is in.
    pub fn keep(&mut self, open: &[PathBuf]) {
        self.readers.retain(|file, _| open.iter().any(|path| file == path || file.starts_with(path.with_extension(""))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn counts_a_claude_reply_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.jsonl");
        let reply = |id: &str, out: u64| format!("{}\n", json!({"type": "assistant", "requestId": "r", "message": {"id": id, "model": "claude-opus-5", "usage": {"input_tokens": 1000, "output_tokens": out, "cache_read_input_tokens": 100_000, "cache_creation_input_tokens": 0}}}));
        std::fs::write(&path, format!("{}{}{}", reply("a", 1), reply("a", 500), &reply("b", 10)[..40])).unwrap();
        let mut meter = Meter::default();
        let first = meter.read("claude", &path).unwrap();
        assert_eq!((first.tokens, first.model.as_deref()), (1500, Some("claude-opus-5")));
        assert_eq!(first.room_text(), ["101k / 1M context"]);
        assert!((first.cost - (0.005 + 0.0125 + 0.05)).abs() < 1e-9);
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(&reply("b", 10).as_bytes()[40..]).unwrap();
        assert_eq!(meter.read("claude", &path).unwrap().tokens, 2510);
        std::fs::create_dir_all(dir.path().join("c/subagents")).unwrap();
        std::fs::write(dir.path().join("c/subagents/agent-1.jsonl"), reply("z", 90)).unwrap();
        assert_eq!(meter.read("claude", &path).unwrap().tokens, 3600);
        std::fs::create_dir_all(dir.path().join("c/subagents/workflows/w")).unwrap();
        std::fs::write(dir.path().join("c/subagents/workflows/w/agent-2.jsonl"), [reply("a", 500), reply("y", 10)].concat()).unwrap();
        assert_eq!(meter.read("claude", &path).unwrap().tokens, 4610, "a workflow agent's reply counts, a copied one doesn't");
        meter.keep(&[]);
        assert!(meter.readers.is_empty());
    }

    #[test]
    fn follows_codexs_running_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.jsonl");
        let row = |total: [u64; 3], last: [u64; 3]| {
            let u = |v: [u64; 3]| json!({"input_tokens": v[0], "cached_input_tokens": v[1], "output_tokens": v[2]});
            format!("{}\n", json!({"timestamp": "2026-12-22T10:00:00Z", "type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": u(total), "last_token_usage": u(last)},
                "rate_limits": {"plan_type": "pro", "primary": {"used_percent": 36.4, "window_minutes": 10080, "resets_at": 1798322359}, "secondary": null}}}))
        };
        let context = format!("{}\n", json!({"type": "turn_context", "payload": {"model": "gpt-6-sol"}}));
        std::fs::write(&path, [context, row([1000, 0, 100], [1000, 0, 100]), row([1000, 0, 100], [1000, 0, 100]), row([3000, 1000, 200], [2000, 1000, 100]), row([500, 0, 50], [500, 0, 50])].concat()).unwrap();
        let usage = Meter::default().read("codex", &path).unwrap();
        assert_eq!(usage.tokens, 1100 + 1000 + 100 + 550);
        assert!((usage.cost - (2500.0 * 2.0 + 1000.0 * 0.2 + 250.0 * 10.0) / 1e6).abs() < 1e-9);
        assert_eq!(usage.limits.unwrap()["windows"][0], json!({"name": "7 days", "used_percent": 36.0, "resets_at": "2026-12-26T21:59:19Z"}));
    }

    #[test]
    fn reads_groks_own_figures() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("usage.json"), r#"{"session":{"inputTokens":182260,"outputTokens":318,"cachedReadTokens":123648,"costUsdTicks":3619120000,"primaryModelId":"grok-4.7-build-fast"}}"#).unwrap();
        let usage = Meter::default().read("grok", dir.path()).unwrap();
        assert_eq!((usage.cost_text().as_deref(), usage.tokens), (Some("$0.36"), 58_930));
    }
}
