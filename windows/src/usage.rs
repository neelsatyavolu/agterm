//! What a tab's agent has used: the tokens and cost in its conversation file, read as it grows.

use crate::prices::{self, Service};
use crate::codex_usage::{Added, Counter};
use crate::context;
use crate::lines::{self, Change, Lines};
use crate::{open_code, records};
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
    /// Lines added and removed, when the conversation says; when not, the tab counts them with git.
    pub lines: Option<(u64, u64)>,
    /// What Pi or omp calls the conversation, or its first message.
    pub title: Option<String>,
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
        match turn.usd.or_else(|| prices::cost(&turn.model, turn.counts, turn.service)) {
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
    /// What the agent says it cost.
    pub usd: Option<f64>,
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
    context_window: u64,
    context_sent: u64,
    folder: Option<String>,
    /// Codex: the speed it's set to.
    service: Service,
    lines: Lines,
    first_prompt: Option<String>,
}

impl Reader {
    fn follow(&mut self, agent: &str, path: &Path) -> Option<()> {
        match agent {
            "codex" => self.read(path, Reader::codex, &[b"token_count", b"token_usage_record", b"turn_context", b"session_meta", b"thread_settings", b"patch_apply_end", b"FileChange"]),
            "pi" | "omp" => self.read(path, Reader::pi, &[b"\"usage\"", b"toolResult", b"toolCall", b"\"title", b"session_info", b"\"user\""]),
            "droid" => self.read(path, |r, line| r.lines.droid(&line["message"]), &[b"tool_result", b"\"Create\""]),
            "gemini" => self.read(path, Reader::gemini, &[b"\"tokens\""]),
            "kimi" => self.read(path, Reader::kimi, &[b"usage.record"]),
            _ => self.read(path, Reader::claude, &[b"\"usage\"", b"tool_result"]),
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
        self.lines.claude(line);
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
        self.replies.insert(id.clone(), Turn { id, at, model: model.into(), counts, service, usd: None });
    }

    fn reply(&mut self, id: String, model: &Value, counts: [u64; 5], usd: Option<f64>) {
        if counts.iter().sum::<u64>() == 0 {
            return;
        }
        // A provider's name can come first: "kimi-code/kimi-for-coding".
        let model = model.as_str().map(|m| m.rsplit('/').next().unwrap_or(m).to_string()).or(self.usage.model.take()).unwrap_or_default();
        self.usage.model = Some(model.clone()).filter(|m| !m.is_empty());
        self.replies.insert(id.clone(), Turn { id, model, counts, usd, ..Turn::default() });
    }

    fn pi(&mut self, line: &Value) {
        let (message, usage) = (&line["message"], &line["message"]["usage"]);
        self.lines.pi(message);
        self.describe_pi(line);
        if message["role"] != "assistant" {
            return;
        }
        let counts = [count(usage, "input"), count(usage, "output"), count(usage, "cacheRead"), count(usage, "cacheWrite"), 0];
        let usd = usage["cost"]["total"].as_f64().filter(|c| *c > 0.0);
        let id = line["id"].as_str().map(String::from).unwrap_or_else(|| format!("line {}", self.replies.len()));
        self.reply(id, &message["model"], counts, usd);
    }

    /// omp keeps the title on its first line and adds a line when it changes; Pi has one from `/name`.
    fn describe_pi(&mut self, line: &Value) {
        let text = |value: &Value| value.as_str().filter(|t| !t.trim().is_empty()).map(String::from);
        match line["type"].as_str() {
            Some("title" | "title_change") => self.usage.title = text(&line["title"]).map(|t| crate::ui::tab::without_label(&t).into()).or(self.usage.title.take()),
            Some("session_info") => self.usage.title = text(&line["name"]),
            _ if self.first_prompt.is_none() && line["message"]["role"] == "user" => {
                let said = crate::chat::tools::text(&line["message"]["content"]);
                // A command's name says less than what follows it.
                let said = if said.starts_with('/') { said.split_once(char::is_whitespace).map_or("", |(_, rest)| rest) } else { &said };
                self.first_prompt = said.trim().lines().next().map(|l| l.trim().chars().take(200).collect());
            }
            _ => {}
        }
    }

    /// Gemini writes the whole conversation again when it changes an earlier message.
    fn gemini(&mut self, line: &Value) {
        for message in line.pointer("/$set/messages").and_then(Value::as_array).into_iter().flatten().chain([line]) {
            let (Some(id), tokens) = (message["id"].as_str(), &message["tokens"]) else { continue };
            if message["type"] != "gemini" {
                continue;
            }
            // Its input includes what came from the cache, but not what its tools sent.
            let cached = count(tokens, "cached");
            let input = count(tokens, "input").saturating_sub(cached) + count(tokens, "tool");
            self.reply(id.into(), &message["model"], [input, count(tokens, "output") + count(tokens, "thoughts"), cached, 0, 0], None);
        }
    }

    fn kimi(&mut self, line: &Value) {
        if line["type"] != "usage.record" {
            return;
        }
        let u = &line["usage"];
        // Records have no name, and its subagents' are in files of their own.
        let id = format!("{} {} {}", line["time"], self.replies.len(), u);
        self.reply(id, &line["model"], [count(u, "inputOther"), count(u, "output"), count(u, "inputCacheRead"), count(u, "inputCacheCreation"), 0], None);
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
        if !self.counter.is_copied(line, at) {
            self.lines.codex(payload);
        }
        if line["type"] == "token_usage_record" {
            let added = self.counter.record(payload, at);
            if let Some(request) = &added {
                self.codex_context(request.counts[0], 0);
            }
            return self.codex_request(added, at);
        }
        if payload["type"] != "token_count" {
            return;
        }
        if payload["rate_limits"].is_object() {
            self.usage.limits = Some(limits(&payload["rate_limits"], line["timestamp"].as_str()));
        }
        let sent = count(&payload["info"]["last_token_usage"], "input_tokens");
        self.codex_context(sent, count(&payload["info"], "model_context_window"));
        let added = self.counter.total(line, at);
        self.codex_request(added, at);
    }

    /// Native response records and the context limit can arrive separately.
    fn codex_context(&mut self, sent: u64, window: u64) {
        if window > 0 {
            self.context_window = window;
        }
        if sent > 0 {
            self.context_sent = sent;
        }
        if self.context_sent > 0 && self.context_window > 0 {
            self.usage.context = Some((self.context_sent, self.context_window));
        }
    }

    fn codex_request(&mut self, added: Option<Added>, at: i64) {
        let Some(added) = added else { return };
        self.counter.keep(&added);
        let [input, output, cached, write] = added.counts;
        let cached = cached.min(input);
        let write = write.min(input - cached);
        // Several requests at once can't be told from one long prompt, which costs more.
        let service = Service { unknown: self.service.unknown || !added.one_request, ..self.service };
        self.turns.push(Turn { id: added.id, at, model: self.usage.model.clone().unwrap_or_default(), counts: [input - cached - write, output, cached, write, 0], service, usd: None });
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
    let s = file.get("session").filter(|s| s.is_object())?;
    let signals: Value = std::fs::read(session.join("signals.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let (sent, window) = (count(&signals, "contextTokensUsed"), count(&signals, "contextWindowTokens"));
    Some(Usage {
        model: s["primaryModelId"].as_str().map(String::from),
        tokens: count(s, "inputTokens").saturating_sub(count(s, "cachedReadTokens"))
            .saturating_sub(count(s, "cacheCreationTokens")) + count(s, "outputTokens"),
        // Grok counts in ten-billionths of a dollar.
        cost: s["costUsdTicks"].as_f64().unwrap_or(0.0).max(0.0) / 1e10,
        partial: !s["costUsdTicks"].is_number(),
        context: (sent > 0 && window > 0).then_some((sent, window)),
        // Grok has written a negative count, which reads as none.
        lines: Some((count(&signals, "agentLinesAdded"), count(&signals, "agentLinesRemoved"))),
        ..Usage::default()
    })
}

/// Droid keeps totals only, so they're priced in small pieces: as one request that size they would
/// get the higher price of a very long prompt.
fn droid(conversation: &Path) -> Option<Usage> {
    let v: Value = serde_json::from_slice(&std::fs::read(conversation.with_extension("settings.json")).ok()?).ok()?;
    let (u, mut model) = (&v["tokenUsage"], v["model"].as_str().unwrap_or_default());
    // One you set up yourself reads "custom:GLM-5.1-[My plan]-0".
    if let Some(custom) = model.strip_prefix("custom:") {
        model = custom.split("-[").next().unwrap_or(custom);
    }
    let all = [count(u, "inputTokens"), count(u, "outputTokens") + count(u, "thinkingTokens"), count(u, "cacheReadTokens"), count(u, "cacheCreationTokens"), 0];
    let pieces = (all[0] + all[2] + all[3]) / 50_000 + 1;
    let mut usage = Usage { model: Some(model.into()).filter(|m: &String| !m.is_empty()), ..Usage::default() };
    if all.iter().sum::<u64>() > 0 {
        (0..pieces).for_each(|i| usage.add(&Turn { model: model.into(), counts: all.map(|n| n / pieces + u64::from(i < n % pieces)), ..Turn::default() }));
    }
    Some(usage)
}

/// The size and date of a database and its log.
pub(crate) fn stamp(database: &Path) -> Stamp {
    let look = |p: PathBuf| std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    vec![look(database.into()), look(format!("{}-wal", database.display()).into())]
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
    /// Read from a database, by it and the conversation.
    stored: HashMap<(PathBuf, String), Stored>,
}

#[derive(Default)]
struct Stored {
    stamp: Stamp,
    turns: Vec<Turn>,
    /// Its edits, and where to read on: Antigravity's first step that could still change, or when
    /// OpenCode's latest edit was written.
    edits: HashMap<String, Change>,
    next: i64,
    /// Its edits couldn't be read.
    unread: bool,
}

pub(crate) type Stamp = Vec<Option<(u64, std::time::SystemTime)>>;

impl Meter {
    /// A conversation in a database: `id` is its name there.
    pub fn stored(&mut self, agent: &str, path: &Path, id: &str) -> Option<Usage> {
        let now = stamp(path);
        let stored = self.stored.entry((path.to_path_buf(), id.to_string())).or_default();
        if stored.stamp != now {
            if agent == "agy" {
                stored.turns = records::antigravity_turns(path)?;
                let steps = records::antigravity_edits(path, stored.next)?;
                stored.next = steps.iter().find(|(_, open, _)| *open).or(steps.last()).map_or(stored.next, |(index, open, _)| index + i64::from(!open));
                for (index, _, change) in steps {
                    stored.edits.insert(index.to_string(), change);
                }
            } else {
                stored.turns = open_code::turns(path, id)?;
                // Its replies still count without them, and git says what changed.
                let edits = open_code::edits(path, id, stored.next);
                stored.unread = edits.is_none();
                for (edit, at, change) in edits.unwrap_or_default() {
                    stored.next = stored.next.max(at);
                    stored.edits.insert(edit, change);
                }
            }
            if !stored.unread {
                stored.stamp = now;
            }
        }
        let turns = &stored.turns;
        let mut usage = Usage { model: turns.iter().rev().map(|t| t.model.clone()).find(|m| !m.is_empty()), ..Usage::default() };
        turns.iter().for_each(|t| usage.add(t));
        if agent == "agy" {
            usage.title = records::antigravity_title(path);
        }
        usage.lines = (!stored.unread || !stored.edits.is_empty()).then(|| lines::sum(stored.edits.values().copied()));
        Some(usage)
    }

    /// `path` is the conversation's file, or Grok's or Kimi's session folder.
    pub fn read(&mut self, agent: &str, path: &Path) -> Option<Usage> {
        let mut files: Vec<PathBuf> = vec![path.into()];
        match agent {
            "grok" => return grok(path),
            "codex" | "pi" | "gemini" => {}
            "droid" => {
                let reader = self.readers.entry(path.into()).or_default();
                reader.follow(agent, path)?;
                // Its totals are in a file of their own, which can come later than its first edit.
                if let Some(usage) = droid(path) {
                    reader.usage = usage;
                }
                return Some(Usage { lines: Some(lines::total([&reader.lines].into_iter())), ..reader.usage.clone() });
            }
            "kimi" => {
                let agents = std::fs::read_dir(path.join("agents")).ok()?;
                files = agents.flatten().map(|e| e.path().join("wire.jsonl")).filter(|f| f.is_file()).collect();
                files.sort();
            }
            // Its subagents and workflow agents write their own files beside it.
            "claude" => find_conversations(&path.with_extension("").join("subagents"), &mut files),
            "omp" => find_conversations(&path.with_extension(""), &mut files),
            _ => return None,
        }
        let mut usage: Option<Usage> = None;
        // A request copied into both the conversation and a subagent's counts once.
        let mut replies: HashMap<&str, &Turn> = HashMap::new();
        for file in &files {
            self.readers.entry(file.clone()).or_default().follow(agent, file);
        }
        for reader in files.iter().filter_map(|f| self.readers.get(f)) {
            usage.get_or_insert_with(|| Usage { title: reader.usage.title.clone().or(reader.first_prompt.clone()), ..reader.usage.clone() });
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
        if matches!(agent, "claude" | "codex" | "pi" | "omp") {
            usage.lines = Some(lines::total(files.iter().filter_map(|f| self.readers.get(f)).map(|r| &r.lines)));
        }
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
        self.stored.retain(|(file, _), _| open.contains(file));
        records::keep_copies(open);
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
    fn omps_title_and_subagents() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("o.jsonl");
        let reply = |id: &str, model: &str| format!("{}\n", json!({"type": "message", "id": id, "message": {"role": "assistant", "model": model, "usage": {"input": 10, "output": 5, "cost": {"total": 0.5}}}}));
        let user = format!("{}\n", json!({"type": "message", "id": "u", "message": {"role": "user", "content": [{"type": "text", "text": "/plan Fix the login\nplease"}]}}));
        std::fs::write(&path, format!("{}\n{user}{}", json!({"type": "title", "title": ""}), reply("a", "big"))).unwrap();
        std::fs::create_dir_all(dir.path().join("o")).unwrap();
        std::fs::write(dir.path().join("o/Helper.jsonl"), user.replace("Fix", "Other") + &reply("b", "small")).unwrap();
        let mut meter = Meter::default();
        let usage = meter.read("omp", &path).unwrap();
        assert_eq!((usage.tokens, usage.cost, usage.model.as_deref(), usage.title.as_deref()), (30, 1.0, Some("big"), Some("Fix the login")));
        std::fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(format!("{}\n", json!({"type": "title_change", "title": "🌐 AGENT: Login fix"})).as_bytes()).unwrap();
        assert_eq!(meter.read("omp", &path).unwrap().title.as_deref(), Some("Login fix"));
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
    fn codex_context_follows_native_responses_for_this_thread() {
        let mut reader = Reader::default();
        reader.codex(&json!({"type":"session_meta","payload":{"id":"own"}}));
        reader.codex(&json!({"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":100000}}}));
        for (thread, input) in [("own", 1500), ("other", 9000)] {
            reader.codex(&json!({"type":"token_usage_record","payload":{"thread_id":thread,"response_id":thread,"usage":{"input_tokens":input}}}));
        }
        assert_eq!(reader.usage.context, Some((1500, 100000)));
        reader.codex(&json!({"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":200000}}}));
        assert_eq!(reader.usage.context, Some((1500, 200000)));
    }

    #[test]
    fn grok_excludes_cache_writes_and_flags_missing_prices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("usage.json");
        std::fs::write(&path, r#"{"session":{"inputTokens":100,"outputTokens":5,"cachedReadTokens":40,"cacheCreationTokens":10}}"#).unwrap();
        let usage = grok(dir.path()).unwrap();
        assert_eq!((usage.tokens, usage.partial), (55, true));
        std::fs::write(path, "{}").unwrap();
        assert!(grok(dir.path()).is_none());
    }

    #[test]
    fn reads_groks_own_figures() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("usage.json"), r#"{"session":{"inputTokens":182260,"outputTokens":318,"cachedReadTokens":123648,"costUsdTicks":3619120000,"primaryModelId":"grok-4.7-build-fast"}}"#).unwrap();
        let usage = Meter::default().read("grok", dir.path()).unwrap();
        assert_eq!((usage.cost_text().as_deref(), usage.tokens), (Some("$0.36"), 58_930));
    }

    #[test]
    fn pi_numbered_edits_and_idless_replies() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pi.jsonl");
        let reply = json!({"message":{"role":"assistant","model":"local","usage":{"input":12,"output":3,"cacheRead":1024,"cost":{"total":0.1}}}});
        let result = |id: &str, failed: bool| json!({"message":{"role":"toolResult","toolCallId":id,"isError":failed,
            "details":{"diff":"  8 kept\n- 9 old\n+ 9 new\n+10 extra"}}});
        std::fs::write(&file, format!("{reply}\n{reply}\n{}\n{}\n", result("a", false), result("b", true))).unwrap();
        let usage = Meter::default().read("pi", &file).unwrap();
        assert_eq!((usage.tokens, usage.cost, usage.lines), (30, 0.2, Some((2, 1))));
    }

    #[test]
    fn reads_the_other_agents_records() {
        let dir = tempfile::tempdir().unwrap();
        let read = |agent: &str, name: &str, text: String| {
            let path = dir.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            Meter::default().read(agent, &path).unwrap()
        };
        let pi = |id: &str| json!({"id": id, "message": {"role": "assistant", "model": "grok-4.6", "usage": {"input": 100, "output": 10, "cacheRead": 640, "cost": {"total": 0.25}}}}).to_string() + "\n";
        let edit = json!({"message": {"role": "toolResult", "toolCallId": "e", "isError": false, "details": {"patch": "--- /a\n+++ /a\n@@ -1,3 +1,3 @@\n same\r\n-old\r\n--- was a rule\n+new\n"}}}).to_string() + "\n";
        let write = |id: &str, failed: bool| json!({"message": {"role": "assistant", "content": [{"type": "toolCall", "id": id, "name": "write", "arguments": {"content": "a\nb\n"}}]}}).to_string() + "\n"
            + &json!({"message": {"role": "toolResult", "toolCallId": id, "isError": failed}}).to_string() + "\n";
        let usage = read("pi", "pi.jsonl", pi("a") + &pi("b") + &pi("b") + &edit + &write("w", false) + &write("x", true));
        assert_eq!((usage.tokens, usage.cost, usage.lines), (220, 0.5, Some((3, 2))));

        let message = json!({"id": "m", "type": "gemini", "model": "claude-opus-5", "tokens": {"input": 1000, "output": 10, "cached": 400, "thoughts": 5, "tool": 7}});
        let usage = read("gemini", "g.jsonl", format!("{message}\n{}\n", json!({"$set": {"messages": [message]}})));
        assert_eq!(usage.tokens, 622);
        assert!((usage.cost - (607.0 * 5.0 + 15.0 * 25.0 + 400.0 * 0.5) / 1e6).abs() < 1e-9);

        std::fs::write(dir.path().join("d.settings.json"), json!({"model": "gpt-6.2-sol", "tokenUsage": {"inputTokens": 1_000_001, "outputTokens": 1000, "cacheReadTokens": 2_000_000, "thinkingTokens": 500}}).to_string()).unwrap();
        let result = |id: &str, failed: bool, content: String| json!({"message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": failed, "content": content}]}}).to_string() + "\n";
        let created = json!({"message": {"content": [{"type": "tool_use", "id": "c", "name": "Create", "input": {"content": "a\nb"}}]}}).to_string() + "\n";
        let shown = json!({"diffLines": [{"type": "unchanged"}, {"type": "removed"}, {"type": "added"}, {"type": "added"}]}).to_string();
        let usage = read("droid", "d.jsonl", created.clone() + &result("c", false, "File created successfully".into()) + &result("e", false, shown) + &result("f", true, "no".into()));
        assert_eq!((usage.tokens, usage.lines), (1_001_501, Some((4, 1))));
        assert!((usage.cost - (1_000_001.0 * 2.0 + 1500.0 * 10.0 + 2_000_000.0 * 0.1) / 1e6).abs() < 1e-6, "not one long prompt");

        let usage = read("droid", "new.jsonl", created + &result("c", false, "File created successfully".into()));
        assert_eq!((usage.tokens, usage.lines), (0, Some((2, 0))), "no totals yet");

        let turn = json!({"type": "usage.record", "model": "kimi-code/kimi-for-coding", "usage": {"inputOther": 10, "output": 4, "inputCacheRead": 17}, "time": 1}).to_string() + "\n";
        read("pi", "k/agents/main/wire.jsonl", turn.clone() + &turn);
        let usage = Meter::default().read("kimi", &dir.path().join("k")).unwrap();
        assert_eq!((usage.tokens, usage.model.as_deref(), usage.cost_text()), (28, Some("kimi-for-coding"), None));
    }

    /// Prints this computer's own figures, to compare with the Mac app's `AGTERM_RECORDS_CHECK`:
    /// `AGTERM_RECORDS=<Claude session IDs, by commas> cargo test real_conversations -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_conversations() {
        let (home, mut meter) = (crate::claude::home(), Meter::default());
        for id in std::env::var("AGTERM_RECORDS").unwrap_or_default().split(',') {
            let usage = crate::claude::transcript(&home, id).and_then(|p| meter.read("claude", &p)).unwrap_or_default();
            let (added, removed) = usage.lines.unwrap_or_default();
            println!("records: {id} {:.4} +{added} -{removed}", usage.cost);
        }
        let mut finder = crate::conversations::Finder::default();
        for place in std::env::var("AGTERM_RECORDS_IN").unwrap_or_default().split(',').filter_map(|p| p.split_once(':')) {
            let running = crate::conversations::Running { argv: vec![], cwd: place.1.into(), start: 2, ..crate::conversations::Running::default() };
            let none = std::collections::HashSet::new();
            let found = match place.0 {
                "agy" => records::antigravity(&home, &running, &none),
                "opencode" | "kilo" => open_code::find(place.0, &home, &running, &none),
                _ => finder.find(place.0, &home, &running, &none),
            };
            let usage = found.as_ref().and_then(|c| if matches!(place.0, "agy" | "opencode" | "kilo") { meter.stored(place.0, &c.path, &c.id) } else { meter.read(place.0, &c.path) });
            println!("records: {} {:?} {:?}", place.0, found.map(|c| c.id), usage.map(|u| (u.model, u.tokens, u.cost, u.partial, u.lines)));
        }
    }
}
