//! The board on this PC for agents in its tabs: the same posts, fields and rules as the agterm
//! Teams board, ported from `Sources/AgTermCore/Teams/LocalBoard.swift`. Kept in board.json.

use crate::iso;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const KINDS: [&str; 5] = ["claim", "question", "decision", "note", "reply"];
const MAX_TEXT: usize = 2_000;
const DEFAULT_CLAIM_HOURS: f64 = 4.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub project: String,
    pub kind: String,
    pub reply_to: Option<String>,
    pub text: String,
    pub status: String,
    pub agent: Option<String>,
    pub posted: i64,
    pub updated: i64,
    pub expires: Option<i64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Board {
    pub items: Vec<Item>,
}

fn keep_seconds(kind: &str) -> i64 {
    match kind {
        "note" => 14 * 86_400,
        "decision" => 180 * 86_400,
        _ => 7 * 86_400,
    }
}

fn claim_seconds(hours: Option<f64>) -> i64 {
    (hours.unwrap_or(DEFAULT_CLAIM_HOURS).clamp(0.25, 24.0) * 3600.0) as i64
}

/// Control characters other than tab and newline become spaces, as on the server.
fn printable(text: &str) -> String {
    text.chars().map(|c| if c.is_control() && c != '\n' && c != '\t' { ' ' } else { c }).collect()
}

fn clean(text: &str, max: usize, what: &str) -> Result<String, String> {
    let cleaned = printable(text).trim().to_string();
    if cleaned.is_empty() {
        return Err(format!("{what} is empty."));
    }
    if cleaned.chars().count() > max {
        return Err(format!("Keep {} under {max} characters.", what.to_lowercase()));
    }
    Ok(cleaned)
}

impl Board {
    /// The board for one repo as list rows (newest change first), as the server shows it.
    pub fn read(&self, project: &str, since: Option<i64>, now: i64) -> Vec<Value> {
        let mut rows: Vec<&Item> = self
            .items
            .iter()
            .filter(|item| {
                if item.project != project {
                    return false;
                }
                let Some(since) = since else { return true };
                let open_claim = item.kind == "claim" && item.status == "open";
                let expired_since = open_claim && item.expires.is_some_and(|e| e >= since && e <= now);
                item.updated >= since || expired_since
            })
            .collect();
        rows.sort_by_key(|r| std::cmp::Reverse(r.updated));
        rows.into_iter()
            .map(|item| {
                let expired = item.kind == "claim" && item.status == "open" && item.expires.is_some_and(|e| e < now);
                let mut row = json!({
                    "id": item.id, "kind": item.kind, "text": item.text,
                    "status": if expired { "expired" } else { item.status.as_str() },
                    "member": "You", "mine": true,
                    "posted": iso::format(item.posted), "updated": iso::format(item.updated),
                });
                if let Some(agent) = &item.agent {
                    row["agent"] = json!(agent);
                }
                if let Some(reply_to) = &item.reply_to {
                    row["reply_to"] = json!(reply_to);
                }
                if let (true, Some(e)) = (item.kind == "claim", item.expires) {
                    row["expires"] = json!(iso::format(e));
                }
                row
            })
            .collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn post(&mut self, project: &str, kind: &str, text: &str, reply_to: Option<&str>, hours: Option<f64>,
                agent: Option<&str>, now: i64, id: String) -> Result<Item, String> {
        if !KINDS.contains(&kind) {
            return Err("kind must be one of claim, question, decision, note, reply.".into());
        }
        let project = clean(project, 200, "Project")?;
        let text = clean(text, MAX_TEXT, "Text")?;
        if kind == "reply" {
            let Some(target) = reply_to else { return Err("A reply needs reply_to: the item it answers.".into()) };
            if !self.items.iter().any(|i| i.id == target && i.project == project) {
                return Err("That board item is gone.".into());
            }
        }
        let item = Item {
            id,
            project,
            kind: kind.into(),
            reply_to: if kind == "reply" { reply_to.map(String::from) } else { None },
            text,
            status: "open".into(),
            agent: agent.map(|a| printable(a).chars().take(40).collect()),
            posted: now,
            updated: now,
            expires: (kind == "claim").then(|| now + claim_seconds(hours)),
        };
        self.items.push(item.clone());
        Ok(item)
    }

    pub fn update(&mut self, id: &str, status: Option<&str>, renew: bool, hours: Option<f64>, text: Option<&str>,
                  now: i64) -> Result<(), String> {
        let item = self.items.iter_mut().find(|i| i.id == id).ok_or("That board item is gone.")?;
        if let Some(status) = status {
            if !["open", "done", "released"].contains(&status) {
                return Err("status must be open, done or released.".into());
            }
            item.status = status.into();
        }
        if let Some(text) = text {
            item.text = clean(text, MAX_TEXT, "Text")?;
        }
        if renew || status == Some("open") {
            if item.kind != "claim" {
                return Err("Only a claim can be renewed.".into());
            }
            item.expires = Some(now + claim_seconds(hours));
        }
        item.updated = now;
        Ok(())
    }

    /// Drops what each kind no longer needs.
    pub fn sweep(&mut self, now: i64) {
        self.items.retain(|item| {
            let held = item.kind == "claim" && item.status == "open" && item.expires.is_some_and(|e| e >= now);
            held || now - item.updated <= keep_seconds(&item.kind)
        });
    }
}

/// The board in a file, changed under a lock; a failed save fails the call.
pub struct BoardFile {
    path: PathBuf,
    lock: Mutex<()>,
}

impl BoardFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, lock: Mutex::new(()) }
    }

    /// Answers `board.read`, `board.post` and `board.update`.
    pub fn serve(&self, method: &str, p: &Map<String, Value>) -> Result<Value, String> {
        let _held = self.lock.lock().map_err(|_| "The board is unavailable.")?;
        let now = iso::now();
        let mut board = load(&self.path);
        board.sweep(now);
        let s = |k: &str| p.get(k).and_then(Value::as_str);
        let hours = p.get("hours").and_then(Value::as_f64);
        let result = match method {
            "board.read" => {
                let project = s("project").unwrap_or("");
                let since = s("since").and_then(iso::parse);
                return Ok(json!({"project": project, "now": iso::format(now), "items": board.read(project, since, now)}));
            }
            "board.post" => {
                let id = format!("tb_{}", uuid::Uuid::new_v4());
                let item = board.post(s("project").unwrap_or(""), s("kind").unwrap_or(""), s("text").unwrap_or(""),
                                      s("replyTo"), hours, s("agent"), now, id)?;
                let mut posted = json!({"id": item.id});
                if let Some(e) = item.expires {
                    posted["expires"] = json!(iso::format(e));
                }
                posted
            }
            _ => {
                let renew = p.get("renew").and_then(Value::as_bool).unwrap_or(false);
                board.update(s("id").unwrap_or(""), s("status"), renew, hours, s("text"), now)?;
                json!({"ok": true})
            }
        };
        save(&self.path, &board).map_err(|e| format!("agterm couldn't save the board: {e}"))?;
        Ok(result)
    }
}

/// The saved board; an unreadable file is set aside and a new board starts.
fn load(path: &Path) -> Board {
    let Ok(data) = std::fs::read(path) else { return Board::default() };
    if let Ok(board) = serde_json::from_slice(&data) {
        return board;
    }
    let aside = path.with_file_name(format!("board-unreadable-{}.json", iso::now()));
    let _ = std::fs::rename(path, aside);
    Board::default()
}

fn save(path: &Path, board: &Board) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(board)?)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_expire_and_show_as_expired() {
        let mut b = Board::default();
        b.post("p", "claim", "taking x", None, Some(1.0), Some("claude"), 0, "a".into()).unwrap();
        assert_eq!(b.read("p", None, 10)[0]["status"], "open");
        assert_eq!(b.read("p", None, 3601)[0]["status"], "expired");
        // Expired since the last read counts as a change.
        assert_eq!(b.read("p", Some(3000), 3601).len(), 1);
        assert!(b.read("other", None, 0).is_empty());
    }

    #[test]
    fn replies_need_their_item() {
        let mut b = Board::default();
        assert!(b.post("p", "reply", "x", None, None, None, 0, "r".into()).is_err());
        assert_eq!(b.post("p", "reply", "x", Some("nope"), None, None, 0, "r".into()).unwrap_err(), "That board item is gone.");
        b.post("p", "question", "why?", None, None, None, 0, "q".into()).unwrap();
        assert!(b.post("p", "reply", "because", Some("q"), None, None, 0, "r".into()).is_ok());
        assert!(b.post("p", "bogus", "x", None, None, None, 0, "z".into()).is_err());
    }

    #[test]
    fn update_and_sweep() {
        let mut b = Board::default();
        b.post("p", "note", "n", None, None, None, 0, "n".into()).unwrap();
        b.post("p", "claim", "c", None, None, None, 0, "c".into()).unwrap();
        assert_eq!(b.update("n", None, true, None, None, 5).unwrap_err(), "Only a claim can be renewed.");
        b.update("c", Some("done"), false, None, Some("finished"), 5).unwrap();
        b.sweep(15 * 86_400);
        assert!(b.items.is_empty());
    }

    #[test]
    fn file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let file = BoardFile::new(dir.path().join("board.json"));
        let mut p = Map::new();
        p.insert("project".into(), json!("proj"));
        p.insert("kind".into(), json!("note"));
        p.insert("text".into(), json!("hello"));
        let posted = file.serve("board.post", &p).unwrap();
        assert!(posted["id"].as_str().unwrap().starts_with("tb_"));
        let read = file.serve("board.read", &p).unwrap();
        assert_eq!(read["items"][0]["text"], "hello");
    }
}
