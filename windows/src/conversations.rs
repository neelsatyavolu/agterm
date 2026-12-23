//! Which conversation a Codex or Grok tab is in. Neither says so while it runs (Claude Code does,
//! claude.rs), so it's the one named on its command line, or the newest it started in its folder.

use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A running agent, as the process list shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Running {
    pub argv: Vec<String>,
    pub cwd: String,
    /// Seconds since the epoch.
    pub start: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Conversation {
    pub id: String,
    /// Codex's rollout, or Grok's session folder.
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

fn changed_since(path: &Path, start: u64) -> bool {
    let modified = std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
    modified >= UNIX_EPOCH + Duration::from_secs(start)
}

fn same_folder(a: &str, b: &str) -> bool {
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
                self.newest(files.filter(|p| p.extension().is_some_and(|e| e == "jsonl")), running, taken, codex_meta)
            }
            "grok" => {
                let folders = children(&home.join(".grok").join("sessions"));
                if let Some(id) = named {
                    return folders.iter().map(|f| f.join(&id)).find(|p| p.is_dir()).map(|path| Conversation { id, path });
                }
                let sessions = folders.into_iter().filter(|f| changed_since(f, running.start)).flat_map(|f| children(&f));
                self.newest(sessions, running, taken, grok_meta)
            }
            _ => None,
        }
    }

    fn newest(&mut self, paths: impl Iterator<Item = PathBuf>, running: &Running, taken: &HashSet<String>, read: fn(&Path) -> Option<Meta>) -> Option<Conversation> {
        let mut best: Option<(u64, Conversation)> = None;
        for path in paths.filter(|p| changed_since(p, running.start)) {
            if !self.known.contains_key(&path) {
                let meta = read(&path);
                // Not written yet, or half: look again next time, unless it has had time.
                if meta.is_none() && std::fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|d| d.as_secs() < 10)) {
                    continue;
                }
                self.known.insert(path.clone(), meta);
            }
            let Some(Some(meta)) = self.known.get(&path) else { continue };
            let fits = meta.created + 2 >= running.start && same_folder(&meta.cwd, &running.cwd) && !taken.contains(&meta.id);
            if fits && best.as_ref().is_none_or(|(created, _)| meta.created > *created) {
                best = Some((meta.created, Conversation { id: meta.id.clone(), path }));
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
        let running = |argv: &[&str], start| Running { argv: argv.iter().map(|s| s.to_string()).collect(), cwd: "/r/".into(), start };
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
        let running = Running { argv: vec!["grok".into()], cwd: "/r".into(), start: crate::iso::parse("2026-12-22T10:00:00Z").unwrap() as u64 };
        assert_eq!(Finder::default().find("grok", home.path(), &running, &HashSet::new()), Some(Conversation { id: A.into(), path: dir }));
    }
}
