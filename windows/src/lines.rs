//! Lines an agent changed, from the diffs its conversation records, the same as the Mac app's
//! `ClaudeEdits` and `CodexTranscript`: an edit that failed counts for nothing, and neither does
//! another tab's work in the same folder.

use crate::changes::diff::count_lines;
use serde_json::Value;
use std::collections::HashMap;

/// Added and removed.
pub type Change = (u64, u64);

#[derive(Default)]
pub struct Lines {
    /// By tool call, so a call copied into another file of the conversation counts once.
    pub changes: HashMap<String, Change>,
    /// What Claude's calls without a result yet asked for: some results have no patch.
    asked: HashMap<String, Change>,
}

pub fn sum(changes: impl Iterator<Item = Change>) -> Change {
    changes.fold((0, 0), |(a, r), (added, removed)| (a + added, r + removed))
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

pub fn count(text: &Value) -> u64 {
    count_lines(text.as_str().unwrap_or_default().as_bytes()) as u64
}

fn signs<'a>(lines: impl Iterator<Item = &'a str>) -> Change {
    sum(lines.map(|l| (l.starts_with('+') as u64, l.starts_with('-') as u64)))
}

fn hunks(patch: &Value) -> Change {
    signs(list(patch).flat_map(|h| list(&h["lines"])).filter_map(Value::as_str))
}

/// Without the lines the old and new text start and end with in common.
fn replacement(edit: &Value) -> Change {
    let split = |v: &Value| v.as_str().unwrap_or_default().lines().map(String::from).collect::<Vec<_>>();
    let (old, new) = (split(&edit["old_string"]), split(&edit["new_string"]));
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    ((new.len() - start - end) as u64, (old.len() - start - end) as u64)
}

fn asked(tool: &str, input: &Value) -> Option<Change> {
    match tool {
        "Edit" => Some(replacement(input)),
        "MultiEdit" => Some(sum(list(&input["edits"]).map(replacement))),
        "Write" => Some((count(&input["content"]), 0)),
        _ => None,
    }
}

/// The change in one of Claude's results; None when it says nothing about files.
fn recorded(result: &Value) -> Option<Change> {
    if let Some(files) = result.pointer("/bashEditDiff/files").filter(|f| f.is_array()) {
        return Some(sum(list(files).map(|f| hunks(&f["hunks"]))));
    }
    let patch = result.get("structuredPatch")?;
    // A new file has no patch, only its text.
    if patch.as_array().is_none_or(|p| p.is_empty()) && result["type"] == "create" {
        return Some((count(&result["content"]), 0));
    }
    Some(hunks(patch))
}

impl Lines {
    pub fn claude(&mut self, line: &Value) {
        for block in line.pointer("/message/content").into_iter().flat_map(list) {
            match block["type"].as_str() {
                Some("tool_use") => {
                    let Some(id) = block["id"].as_str().filter(|id| !self.changes.contains_key(*id)) else { continue };
                    if let Some(change) = asked(block["name"].as_str().unwrap_or_default(), &block["input"]) {
                        self.asked.insert(id.into(), change);
                    }
                }
                Some("tool_result") => {
                    let Some(id) = block["tool_use_id"].as_str() else { continue };
                    let request = self.asked.remove(id);
                    if block["is_error"] == true {
                        continue;
                    }
                    if let Some(change) = recorded(&line["toolUseResult"]).or(request) {
                        self.changes.insert(id.into(), change);
                    }
                }
                _ => {}
            }
        }
    }

    /// Pi records a patch with each edit; for a new file, only that it went well.
    pub fn pi(&mut self, message: &Value) {
        for block in list(&message["content"]).filter(|b| b["type"] == "toolCall" && b["name"] == "write") {
            self.ask(&block["id"], &block["arguments"]["content"]);
        }
        if message["role"] == "toolResult" {
            let patch = message["details"]["patch"].as_str().map(|p| signs(p.lines().skip_while(|l| !l.starts_with("@@"))))
                .or_else(|| message["details"]["diff"].as_str().map(|d| signs(d.lines())));
            self.settle(&message["toolCallId"], message["isError"] == true, patch);
        }
    }

    /// Droid records every line it showed, marked.
    pub fn droid(&mut self, message: &Value) {
        for block in list(&message["content"]) {
            if block["type"] == "tool_use" && block["name"] == "Create" {
                self.ask(&block["id"], &block["input"]["content"]);
            } else if block["type"] == "tool_result" {
                let text = block["content"].as_str().filter(|t| t.contains("diffLines"));
                let shown = text.and_then(|t| serde_json::from_str::<Value>(t).ok()).filter(|v| v["diffLines"].is_array());
                let marks = |v: &Value| sum(list(&v["diffLines"]).map(|l| ((l["type"] == "added") as u64, (l["type"] == "removed") as u64)));
                self.settle(&block["tool_use_id"], block["is_error"] == true, shown.as_ref().map(marks));
            }
        }
    }

    fn ask(&mut self, id: &Value, content: &Value) {
        if let Some(id) = id.as_str() {
            self.asked.insert(id.into(), (count(content), 0));
        }
    }

    fn settle(&mut self, id: &Value, failed: bool, change: Option<Change>) {
        let Some(id) = id.as_str() else { return };
        let request = self.asked.remove(id);
        if let Some(change) = change.or(request).filter(|_| !failed) {
            self.changes.insert(id.into(), change);
        }
    }

    /// Codex records a patch as a `FileChange` item, and once as `patch_apply_end`.
    pub fn codex(&mut self, payload: &Value) {
        let item = &payload["item"];
        let (id, changes) = match payload["type"].as_str() {
            Some("patch_apply_end") if payload["success"] != false => (&payload["call_id"], &payload["changes"]),
            Some("item_completed") if item["type"] == "FileChange" && item["status"] == "completed" => (&item["id"], &item["changes"]),
            _ => return,
        };
        let change = sum(changes.as_object().into_iter().flat_map(|c| c.values()).map(|file| {
            let diff = file["unified_diff"].as_str().unwrap_or_default();
            // The file's names come before its first hunk; after that `+++` is a line too.
            let patch = signs(diff.lines().skip_while(|l| l.starts_with("+++") || l.starts_with("---")));
            match file["type"].as_str() {
                Some("add") => (count(&file["content"]), 0),
                Some("delete") if count(&file["content"]) > 0 => (0, count(&file["content"])),
                Some("delete") => (0, patch.1),
                _ => patch,
            }
        }));
        let id = id.as_str().filter(|s| !s.is_empty()).map_or_else(|| format!("patch {}", self.changes.len()), String::from);
        self.changes.entry(id).or_insert(change);
    }
}

/// All of a conversation's files together.
pub fn total<'a>(files: impl Iterator<Item = &'a Lines>) -> Change {
    let mut all: HashMap<&str, Change> = HashMap::new();
    for lines in files {
        lines.changes.iter().for_each(|(id, change)| {
            all.entry(id).or_insert(*change);
        });
    }
    sum(all.into_values())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn claude(rows: &[(&str, Value, Value, bool)]) -> Change {
        let mut lines = Lines::default();
        for (i, (tool, input, result, error)) in rows.iter().enumerate() {
            let id = i.to_string();
            lines.claude(&json!({"message": {"content": [{"type": "tool_use", "id": id, "name": tool, "input": input}]}}));
            lines.claude(&json!({"message": {"content": [{"type": "tool_result", "tool_use_id": id, "is_error": error}]}, "toolUseResult": result}));
        }
        total([&lines, &lines].into_iter())
    }

    #[test]
    fn counts_claudes_recorded_patches() {
        let edit = json!({"old_string": "a\nb\nc", "new_string": "a\nB\nc"});
        let write = json!({"content": "x\ny\n"});
        assert_eq!(claude(&[("Edit", edit.clone(), json!({"structuredPatch": [{"lines": [" a", "-b", "+B", " c"]}]}), false)]), (1, 1));
        assert_eq!(claude(&[("Edit", edit.clone(), json!("Error"), true)]), (0, 0));
        assert_eq!(claude(&[("Edit", edit, Value::Null, false)]), (1, 1), "a result without a patch");
        assert_eq!(claude(&[("Write", write.clone(), json!({"type": "create", "content": "x\ny\n", "structuredPatch": []}), false)]), (2, 0));
        assert_eq!(claude(&[("Write", write, json!({"type": "update", "structuredPatch": [{"lines": ["-1", "-2", "-3", "+x"]}]}), false)]), (1, 3));
        assert_eq!(claude(&[("Bash", json!({}), json!({"bashEditDiff": {"files": [{"hunks": [{"lines": ["-1", "+2", "+3"]}]}]}}), false)]), (2, 1));
        assert_eq!(claude(&[("Bash", json!({}), json!({"stdout": "+1"}), false)]), (0, 0));
    }

    #[test]
    fn counts_codexs_patches_once() {
        let changes = json!({"/a": {"type": "update", "unified_diff": "--- a\n+++ b\n@@ -1 +1,2 @@\n---x;\n+++y;\n+z\n"}, "/b": {"type": "add", "content": "1\n2\n3\n"}, "/c": {"type": "delete", "content": "1\n"}});
        let mut lines = Lines::default();
        let item = |status: &str, id: &str| json!({"type": "item_completed", "item": {"type": "FileChange", "id": id, "status": status, "changes": changes}});
        [item("completed", "1"), item("completed", "1"), item("failed", "2")].iter().for_each(|p| lines.codex(p));
        lines.codex(&json!({"type": "patch_apply_end", "call_id": "1", "success": true, "changes": changes}));
        assert_eq!(total([&lines].into_iter()), (5, 2));
    }
}
