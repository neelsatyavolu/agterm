//! What's saved in a project's memory, short enough for an agent's instructions: the Windows copy
//! of `Sources/AgTermCore/ProjectMemoryDigest.swift`. Agents use memory they can already see, and
//! skip a step that asks them to go and list it.

use serde_json::Value;
use std::path::Path;

const MAX_CHARACTERS: usize = 4_000;
const MAX_ENTRIES: usize = 25;
const MAX_HANDOFFS: usize = 3;
const ENTRY_LENGTH: usize = 240;
const HANDOFF_LENGTH: usize = 360;

/// A string field on one line, whitespace collapsed.
fn text(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip(text: &str, length: usize) -> String {
    if text.chars().count() <= length { text.to_string() } else { text.chars().take(length - 1).chain(['…']).collect() }
}

fn rows(path: &Path, key: &str) -> Vec<Value> {
    let store: Value = std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    store[key].as_array().cloned().unwrap_or_default()
}

/// Entries not archived or superseded: binding, important, pins, then newest.
fn current(path: &Path) -> Vec<Value> {
    let mut list: Vec<Value> = rows(path, "entries")
        .into_iter()
        .filter(|r| r["archived"] != true && r["status"].as_str().unwrap_or("current") == "current" && !text(r, "title").is_empty())
        .collect();
    list.sort_by_cached_key(|r| {
        let updated = r["updatedAt"].as_str().or(r["createdAt"].as_str()).unwrap_or("").to_string();
        (r["binding"] != true, r["important"] != true, r["kind"] != "pin", std::cmp::Reverse(updated))
    });
    list
}

/// Handoffs with something in them, newest first.
fn sessions(path: &Path) -> Vec<Value> {
    let mut list: Vec<Value> = rows(path, "sessions").into_iter().filter(|r| !text(r, "summary").is_empty()).collect();
    list.sort_by_cached_key(|r| std::cmp::Reverse(text(r, "updatedAt")));
    list
}

/// A saved entry, whole, for the Project Memory window.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub kind: String,
    pub title: String,
    pub content: String,
    pub binding: bool,
    pub important: bool,
    pub updated: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Handoff {
    pub title: String,
    pub summary: String,
    pub updated: String,
}

fn whole(row: &Value, key: &str) -> String {
    row[key].as_str().unwrap_or("").trim().to_string()
}

pub fn entries(dir: &Path) -> Vec<Entry> {
    current(&dir.join("memory.json")).iter().map(|r| Entry {
        kind: r["kind"].as_str().unwrap_or("note").into(),
        title: text(r, "title"),
        content: whole(r, "content"),
        binding: r["binding"] == true,
        important: r["important"] == true,
        updated: r["updatedAt"].as_str().or(r["createdAt"].as_str()).unwrap_or("").into(),
    }).collect()
}

pub fn handoffs(dir: &Path) -> Vec<Handoff> {
    sessions(&dir.join("handoffs.json")).iter().map(|r| Handoff {
        title: Some(text(r, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| "Session".into()),
        summary: whole(r, "summary"),
        updated: text(r, "updatedAt"),
    }).collect()
}

/// The digest of the stores in `dir`; "" when there is nothing to show.
pub fn render(dir: &Path) -> String {
    let entries = current(&dir.join("memory.json"));
    let handoffs = sessions(&dir.join("handoffs.json"));
    let mut lines = Vec::new();
    let mut used = 0;
    if !entries.is_empty() {
        lines.push("Saved for this repo (newest first; may be out of date, so check against the code):".to_string());
        let mut shown = 0;
        for entry in entries.iter().take(MAX_ENTRIES) {
            let (title, content) = (text(entry, "title"), clip(&text(entry, "content"), ENTRY_LENGTH));
            let kind = entry["kind"].as_str().unwrap_or("note");
            let line = if content.is_empty() { format!("- [{kind}] {title}") } else { format!("- [{kind}] {title}: {content}") };
            if used + line.chars().count() > MAX_CHARACTERS * 3 / 4 {
                break;
            }
            used += line.chars().count();
            lines.push(line);
            shown += 1;
        }
        if entries.len() > shown {
            lines.push(format!("- …and {} more entries; `memory_search` finds them.", entries.len() - shown));
        }
    }
    if !handoffs.is_empty() {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push("Latest session handoffs:".into());
        for h in handoffs.iter().take(MAX_HANDOFFS) {
            let title = Some(text(h, "title")).filter(|t| !t.is_empty()).unwrap_or_else(|| "Session".into());
            let line = format!("- {} {title}: {}", text(h, "updatedAt").chars().take(10).collect::<String>(), clip(&text(h, "summary"), HANDOFF_LENGTH));
            if used + line.chars().count() > MAX_CHARACTERS {
                break;
            }
            used += line.chars().count();
            lines.push(line);
        }
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_current_entries_in_order_and_handoffs() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(render(dir.path()), "");
        std::fs::write(dir.path().join("memory.json"), r#"{"entries":[
            {"kind":"fact","title":"Old","content":"a\n b","updatedAt":"2026-01-01"},
            {"kind":"fact","title":"New","updatedAt":"2026-02-01"},
            {"kind":"decision","title":"Rule","binding":true,"updatedAt":"2025-01-01"},
            {"kind":"fact","title":"Gone","archived":true},{"kind":"fact","title":"Was","status":"superseded"}]}"#).unwrap();
        std::fs::write(dir.path().join("handoffs.json"), r#"{"sessions":[{"title":"T","summary":"Did X","updatedAt":"2026-03-02T01:00:00Z"}]}"#).unwrap();
        let lines: Vec<String> = render(dir.path()).lines().map(String::from).collect();
        assert_eq!(&lines[1..4], ["- [decision] Rule", "- [fact] New", "- [fact] Old: a b"]);
        assert_eq!(lines.last().unwrap(), "- 2026-03-02 T: Did X");
    }

    #[test]
    fn stays_within_its_length() {
        let dir = tempfile::tempdir().unwrap();
        let many: Vec<Value> = (0..60).map(|i| serde_json::json!({"kind": "fact", "title": format!("Entry {i}"), "content": "x".repeat(500), "updatedAt": "2026"})).collect();
        std::fs::write(dir.path().join("memory.json"), serde_json::json!({"entries": many}).to_string()).unwrap();
        let out = render(dir.path());
        assert!(out.chars().count() < 4_300 && out.contains("more entries"));
    }
}
