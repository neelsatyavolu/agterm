//! Which conversation a tab's agent is in. Most don't say so while they run (Claude Code does,
//! claude.rs), so it's the one named on its command line, or the newest it started in its folder.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A running agent, as the process list shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Running {
    /// The agent and its wrappers, for matching Pi's extension report.
    pub pids: Vec<u32>,
    pub argv: Vec<String>,
    pub cwd: String,
    /// Seconds since the epoch.
    pub start: u64,
    /// When Return was last pressed in its tab, oldest first, and in each other tab running the
    /// same agent in the same folder.
    pub returns: Vec<u64>,
    pub rivals: Vec<Vec<u64>>,
}

impl Running {
    /// Whether it started a conversation made at `created`. Return starts one, so among tabs in
    /// the same folder it's the one's where Return was pressed last before then.
    pub fn started(&self, created: u64) -> bool {
        let last = |returns: &[u64]| returns.iter().rev().copied().find(|r| *r <= created).unwrap_or(0);
        let mine = last(&self.returns);
        created + 2 >= self.start && self.rivals.iter().all(|r| last(r) <= mine)
    }

    /// Return presses, with the agent's own start: after a relaunch there may be no others.
    pub fn with_start(&self, returns: &[u64]) -> Vec<u64> {
        let mut all = [&[self.start], returns].concat();
        all.sort_unstable();
        all
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: String,
    /// Its file, or its folder (Grok, Kimi), or the database it's in (OpenCode, Kilo).
    pub path: PathBuf,
}

struct Meta {
    id: String,
    cwd: String,
    created: u64,
}

/// What rollouts and session folders say about themselves, read once each.
#[derive(Default)]
pub struct Finder {
    known: HashMap<PathBuf, Option<Meta>>,
}

pub fn is_uuid(text: &str) -> bool {
    text.len() == 36 && text.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    found.sort();
    found.reverse();
    found
}

/// Files of one kind in the folders of a folder.
fn files(dir: &Path, kind: &'static str) -> impl Iterator<Item = PathBuf> {
    children(dir).into_iter().flat_map(|d| children(&d)).filter(move |p| p.extension().is_some_and(|e| e == kind))
}

fn changed_since(path: &Path, start: u64) -> bool {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    modified >= UNIX_EPOCH + Duration::from_secs(start)
}

pub fn same_folder(a: &str, b: &str) -> bool {
    let plain = |s: &str| s.trim_start_matches(r"\\?\").trim_end_matches(['/', '\\']).replace('\\', "/");
    if cfg!(windows) { plain(a).eq_ignore_ascii_case(&plain(b)) } else { plain(a) == plain(b) }
}

fn codex_meta(path: &Path) -> Option<Meta> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?.take(4_000_000)).read_line(&mut line).ok()?;
    let payload = serde_json::from_str::<Value>(&line).ok()?.get("payload")?.clone();
    // A subagent's rollout isn't the conversation in the tab.
    if payload.pointer("/source/subagent").is_some() {
        return None;
    }
    let text = |k: &str| payload.get(k).and_then(Value::as_str).map(String::from);
    Some(Meta { id: text("id")?, cwd: text("cwd")?, created: crate::iso::parse(&text("timestamp")?)? as u64 })
}

fn grok_meta(dir: &Path) -> Option<Meta> {
    let summary: Value = serde_json::from_slice(&std::fs::read(dir.join("summary.json")).ok()?).ok()?;
    let text = |at: &str| summary.pointer(at).and_then(Value::as_str).map(String::from);
    Some(Meta { id: text("/info/id")?, cwd: text("/info/cwd")?, created: crate::iso::parse(&text("/created_at")?)? as u64 })
}

const RESUME: [&str; 10] = ["--conversation", "-c", "--continue", "-r", "--resume", "resume", "-s", "-S", "--session", "--fork"];

/// The conversation, or part of its ID, that it was told to go on with.
pub fn named(running: &Running) -> Option<&str> {
    let flag = running.argv.iter().skip(1).position(|a| RESUME.contains(&a.as_str()))? + 1;
    running.argv.get(flag + 1).map(String::as_str).filter(|name| name.len() >= 6 && !name.starts_with('-') && !name.contains(' '))
}

/// Whether it was started to go on with an earlier conversation.
pub fn resumed(running: &Running) -> bool {
    running.argv.iter().skip(1).any(|a| RESUME.contains(&a.as_str()))
}

fn first_line(path: &Path) -> Option<Value> {
    let mut line = String::new();
    BufReader::new(std::fs::File::open(path).ok()?.take(4_000_000)).read_line(&mut line).ok()?;
    serde_json::from_str(&line).ok()
}

/// When a file was made; copies and some file systems don't say.
fn made(path: &Path) -> Option<u64> {
    let meta = std::fs::metadata(path).ok()?;
    let time = meta.created().or_else(|_| meta.modified()).ok()?;
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs())
}

/// Pi's and Droid's files start with their ID and folder; omp's have a title above that.
fn headed_meta(path: &Path) -> Option<Meta> {
    let lines = BufReader::new(std::fs::File::open(path).ok()?.take(4_000_000)).lines().take(2);
    let line = lines.map_while(Result::ok).filter_map(|l| serde_json::from_str::<Value>(&l).ok()).find(|l| l["type"] != "title")?;
    let text = |k: &str| line[k].as_str().map(String::from);
    let created = line["timestamp"].as_str().and_then(crate::iso::parse).map(|t| t as u64);
    Some(Meta { id: text("id")?, cwd: text("cwd")?, created: created.or_else(|| made(path))? })
}

/// Pi can switch to an arbitrary session file while running. Its per-tab
/// extension report takes priority over the folder and start-time heuristic.
#[derive(serde::Deserialize)]
pub struct PiReport {
    pid: u32,
    pub file: Option<String>,
    pub model: Option<String>,
    pub used: Option<u64>,
    pub window: Option<u64>,
}

impl PiReport {
    pub fn read(path: &Path, running: &Running) -> Option<Self> {
        let report: Self = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (running.pids.contains(&report.pid) && changed_since(path, running.start.saturating_sub(2))).then_some(report)
    }

    pub fn conversation(&self, distro: Option<&str>) -> Option<Conversation> {
        let file = self.file.as_deref()?;
        let path = distro.map_or_else(|| PathBuf::from(file), |d| crate::paths::from_wsl(file, d));
        let header = first_line(&path)?;
        if header["type"] != "session" {
            return None;
        }
        Some(Conversation { id: header["id"].as_str()?.into(), path })
    }
}

/// Gemini keeps each project's chats in a folder of its own, which names the project.
fn gemini_meta(path: &Path) -> Option<Meta> {
    let line = first_line(path)?;
    let root = std::fs::read_to_string(path.parent()?.parent()?.join(".project_root")).ok()?;
    Some(Meta { id: line["sessionId"].as_str()?.into(), cwd: root.trim().into(), created: crate::iso::parse(line["startTime"].as_str()?)? as u64 })
}

fn kimi_meta(dir: &Path) -> Option<Meta> {
    let state: Value = serde_json::from_slice(&std::fs::read(dir.join("state.json")).ok()?).ok()?;
    Some(Meta { id: state["id"].as_str()?.into(), cwd: state["cwd"].as_str()?.into(), created: state["createdAt"].as_u64()? / 1000 })
}

impl Finder {
    /// `taken` are the conversations of other tabs.
    pub fn find(&mut self, agent: &str, home: &Path, running: &Running, taken: &HashSet<String>) -> Option<Conversation> {
        let named = running.argv.iter().skip(1).find(|a| is_uuid(a)).map(|id| id.to_lowercase());
        match agent {
            "codex" => {
                let sessions = std::env::var_os("CODEX_HOME").map(PathBuf::from).filter(|_| home == crate::claude::home()).unwrap_or_else(|| home.join(".codex")).join("sessions");
                let days = children(&sessions).iter().flat_map(|y| children(y)).flat_map(|m| children(&m)).collect::<Vec<_>>();
                if let Some(id) = named {
                    let ending = format!("-{id}.jsonl");
                    return days.iter().flat_map(|d| children(d)).find(|p| p.to_string_lossy().ends_with(&ending)).map(|path| Conversation { id, path });
                }
                // A conversation is filed under the day it started: today's folder, or around midnight and time zones a neighbor.
                let since = running.start.saturating_sub(86_400);
                let files = days.iter().take(3).filter(|d| changed_since(d, since)).flat_map(|d| children(d));
                self.newest(files.filter(|p| p.extension().is_some_and(|e| e == "jsonl")), running, taken, false, codex_meta)
            }
            "grok" => {
                let folders = children(&home.join(".grok").join("sessions"));
                if let Some(id) = named {
                    return folders.iter().map(|f| f.join(&id)).find(|p| p.is_dir()).map(|path| Conversation { id, path });
                }
                let sessions = folders.into_iter().filter(|f| changed_since(f, running.start)).flat_map(|f| children(&f));
                self.newest(sessions, running, taken, false, grok_meta)
            }
            "pi" | "omp" if running.argv.iter().any(|a| a == "--no-session") => None,
            "pi" => {
                let root = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from).filter(|_| home == crate::claude::home())
                    .unwrap_or_else(|| home.join(".pi/agent")).join("sessions");
                let folder = format!("--{}--", running.cwd.strip_prefix(['/', '\\']).unwrap_or(&running.cwd).replace(['/', '\\', ':'], "-"));
                let dir = root.join(folder);
                let paths = if dir.is_dir() {
                    children(&dir).into_iter().filter(|p| p.extension().is_some_and(|ext| ext == "jsonl")).collect()
                } else {
                    files(&root, "jsonl").collect::<Vec<_>>()
                };
                self.newest(paths.into_iter(), running, taken, resumed(running), headed_meta)
            }
            "omp" => {
                let root = std::env::var_os("PI_CODING_AGENT_DIR").map(PathBuf::from).filter(|_| home == crate::claude::home());
                let profile = running.argv.iter().position(|a| a == "--profile").and_then(|at| running.argv.get(at + 1)).map(String::as_str)
                    .or_else(|| running.argv.iter().find_map(|a| a.strip_prefix("--profile="))).filter(|p| !p.is_empty() && *p != "default");
                let root = match profile {
                    Some(name) => home.join(".omp/profiles").join(name).join("agent"),
                    None => root.unwrap_or_else(|| home.join(".omp/agent")),
                };
                self.newest(files(&root.join("sessions"), "jsonl"), running, taken, resumed(running), headed_meta)
            }
            "droid" => self.newest(files(&home.join(".factory").join("sessions"), "jsonl"), running, taken, resumed(running), headed_meta),
            "gemini" => {
                let chats = children(&home.join(".gemini").join("tmp")).into_iter().flat_map(|p| children(&p.join("chats")));
                self.newest(chats.filter(|p| p.extension().is_some_and(|e| e == "jsonl")), running, taken, resumed(running), gemini_meta)
            }
            "kimi" => {
                let sessions = children(&home.join(".kimi-code").join("sessions")).into_iter().flat_map(|w| children(&w));
                self.newest(sessions, running, taken, resumed(running), kimi_meta)
            }
            _ => None,
        }
    }

    /// `again`: it may be an older conversation this run went on with.
    fn newest(&mut self, paths: impl Iterator<Item = PathBuf>, running: &Running, taken: &HashSet<String>, again: bool, read: fn(&Path) -> Option<Meta>) -> Option<Conversation> {
        // One this run started comes first, as `/new` starts one; then the one it was told to go on with.
        let mut best: Option<((bool, bool, u64), Conversation)> = None;
        let name = named(running).filter(|_| again);
        let has_name = |text: &str| name.is_some_and(|n| text.contains(n));
        for path in paths.filter(|p| changed_since(p, running.start) || has_name(&p.file_name().unwrap_or_default().to_string_lossy())) {
            if !self.known.contains_key(&path) {
                let meta = read(&path);
                // Not written yet, or half: look again next time, unless it has had time.
                if meta.is_none() && std::fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d.as_secs() < 10)) {
                    continue;
                }
                self.known.insert(path.clone(), meta);
            }
            let Some(Some(meta)) = self.known.get(&path) else { continue };
            let own = running.started(meta.created);
            let fits = (own || (again && meta.created + 2 < running.start)) && same_folder(&meta.cwd, &running.cwd) && !taken.contains(&meta.id);
            if fits && best.as_ref().is_none_or(|(rank, _)| (own, has_name(&meta.id), meta.created) > *rank) {
                best = Some(((own, has_name(&meta.id), meta.created), Conversation { id: meta.id.clone(), path }));
            }
        }
        best.map(|(_, c)| c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "01a2a005-51bb-7cf1-b796-eb58ae2cf997";
    const B: &str = "01a2a005-51bb-7cf1-b796-eb58ae2cf998";

    #[test]
    fn finds_the_codex_conversation_a_tab_started() {
        let home = tempfile::tempdir().unwrap();
        let day = home.path().join(".codex/sessions/2026/12/22");
        std::fs::create_dir_all(&day).unwrap();
        let write = |id: &str, cwd: &str, time: &str, extra: &str| {
            std::fs::write(day.join(format!("rollout-x-{id}.jsonl")), format!("{{\"type\":\"session_meta\",\"payload\":{{\"id\":\"{id}\",\"cwd\":\"{cwd}\",\"timestamp\":\"{time}\"{extra}}}}}\n{{}}\n")).unwrap();
        };
        write(A, "/r", "2026-12-22T10:00:10.123Z", "");
        write(B, "/other", "2026-12-22T10:00:20.000Z", "");
        write("01a2a005-51bb-7cf1-b796-eb58ae2cf999", "/r", "2026-12-22T10:00:30.000Z", r#","source":{"subagent":"review"}"#);
        let start = crate::iso::parse("2026-12-22T10:00:09Z").unwrap() as u64;
        let running = |argv: &[&str], start| Running { argv: argv.iter().map(|s| s.to_string()).collect(), cwd: "/r/".into(), start, ..Running::default() };
        let mut finder = Finder::default();
        let none = HashSet::new();
        assert_eq!(finder.find("codex", home.path(), &running(&["codex"], start), &none).unwrap().id, A);
        assert_eq!(finder.find("codex", home.path(), &running(&["codex"], start), &HashSet::from([A.to_string()])), None);
        assert_eq!(finder.find("codex", home.path(), &running(&["codex"], start + 60), &none), None, "it started before this Codex did");
        assert_eq!(finder.find("codex", home.path(), &running(&["codex", "resume", B], start + 60), &none).unwrap().id, B);
    }

    #[test]
    fn finds_the_grok_conversation() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".grok/sessions/%2Fr").join(A);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("summary.json"), format!(r#"{{"info":{{"id":"{A}","cwd":"/r"}},"created_at":"2026-12-22T10:00:10.1Z"}}"#)).unwrap();
        let running = Running { argv: vec!["grok".into()], cwd: "/r".into(), start: crate::iso::parse("2026-12-22T10:00:00Z").unwrap() as u64, ..Running::default() };
        assert_eq!(Finder::default().find("grok", home.path(), &running, &HashSet::new()), Some(Conversation { id: A.into(), path: dir }));
    }

    #[test]
    fn finds_the_other_agents_conversations() {
        let home = tempfile::tempdir().unwrap();
        let write = |path: &str, text: &str| {
            let path = home.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        };
        write(".pi/agent/sessions/--r--/x.jsonl", r#"{"type":"session","id":"p","timestamp":"2026-12-22T10:00:10Z","cwd":"/r"}"#);
        write(".gemini/tmp/r/.project_root", "/r\n");
        write(".gemini/tmp/r/chats/session-1.jsonl", r#"{"sessionId":"g","startTime":"2026-12-22T10:00:10Z"}"#);
        write(".kimi-code/sessions/wd_r_1/session_1/state.json", r#"{"id":"k","cwd":"/r","createdAt":1798106410000}"#);
        write(".factory/sessions/-r/d.jsonl", r#"{"type":"session_start","id":"d","cwd":"/r"}"#);
        let start = crate::iso::parse("2026-12-22T10:00:00Z").unwrap() as u64;
        let find = |agent: &str, cwd: &str, start: u64, flag: &str| {
            let running = Running { argv: vec![agent.into(), flag.into()], cwd: cwd.into(), start, ..Running::default() };
            Finder::default().find(agent, home.path(), &running, &HashSet::new()).map(|c| c.id)
        };
        for (agent, id) in [("pi", "p"), ("gemini", "g"), ("kimi", "k"), ("droid", "d")] {
            assert_eq!(find(agent, "/r", start, "").as_deref(), Some(id), "{agent}");
            assert_eq!(find(agent, "/other", start, ""), None, "{agent}");
        }
        assert_eq!(find("pi", "/r", start + 60, ""), None, "from before this run");
        assert_eq!(find("pi", "/r", start + 60, "--continue").as_deref(), Some("p"));
        // One it was told to go on with, though a newer one changed and this one hasn't yet.
        write(".pi/agent/sessions/--r--/y_old-one.jsonl", r#"{"type":"session","id":"old-one","timestamp":"2026-12-22T09:00:10Z","cwd":"/r"}"#);
        std::fs::File::options().write(true).open(home.path().join(".pi/agent/sessions/--r--/y_old-one.jsonl")).unwrap().set_modified(UNIX_EPOCH).unwrap();
        let running = Running { argv: ["pi", "--session", "old-one"].map(String::from).into(), cwd: "/r".into(), start: start + 60, ..Running::default() };
        assert_eq!(Finder::default().find("pi", home.path(), &running, &HashSet::new()).unwrap().id, "old-one");
    }

    #[test]
    fn pi_reports_follow_custom_session_paths_and_ignore_stale_tabs() {
        let home = tempfile::tempdir().unwrap();
        let report = home.path().join("pi-tab.json");
        let session = home.path().join("custom location.jsonl");
        let running = Running { pids: vec![234], ..Running::default() };
        std::fs::write(&session, r#"{"type":"session","id":"current","cwd":"/r"}"#).unwrap();
        std::fs::write(&report, serde_json::json!({"pid":234,"file":session,"used":507,"window":10000,"model":"test"}).to_string()).unwrap();
        let live = PiReport::read(&report, &running).unwrap();
        assert_eq!(live.conversation(None), Some(Conversation { id: "current".into(), path: session }));
        assert_eq!(live.used.zip(live.window), Some((507, 10000)));
        assert!(PiReport::read(&report, &Running { pids: vec![235], ..Running::default() }).is_none());
        std::fs::write(&report, r#"{"pid":234,"file":null}"#).unwrap();
        assert_eq!(PiReport::read(&report, &running).unwrap().conversation(None), None);
    }

    #[test]
    fn a_shared_folder_goes_by_where_return_was_pressed() {
        let tab = |mine: &[u64], other: &[u64]| Running { start: 100, returns: mine.into(), rivals: vec![other.into()], ..Running::default() };
        assert!(tab(&[100, 120], &[100, 130]).started(120));
        assert!(!tab(&[100, 130], &[100, 120]).started(120));
        assert!(tab(&[100, 130], &[100, 120]).started(130));
        assert!(tab(&[100, 120], &[100, 121]).started(120), "the other's Return came after");
        assert!(!tab(&[100, 130], &[]).started(90), "from before it ran");
    }
}
