//! Claude Code's transcript lines.

use super::read::Feed;
use super::{tools, Action, Row, Status, Step};
use serde_json::Value;

/// `<name>…</name>`'s inside.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let from = text.find(&format!("<{name}>"))? + name.len() + 2;
    let to = text[from..].find(&format!("</{name}>"))? + from;
    Some(text[from..to].trim())
}

/// Your message without what Claude Code adds to it; None when it isn't yours.
fn message(text: &str) -> Option<String> {
    if let Some(command) = tag(text, "command-name") {
        return Some(format!("{command} {}", tag(text, "command-args").unwrap_or("")).trim().to_string());
    }
    let mut text = text.to_string();
    while let (Some(from), Some(to)) = (text.find("<system-reminder>"), text.find("</system-reminder>")) {
        if to < from {
            break;
        }
        text.replace_range(from..to + "</system-reminder>".len(), "");
    }
    let text = text.trim();
    let added = ["<local-command", "<task-notification>", "<bash-stdout>", "<bash-stderr>", "Caveat: The messages below"];
    (!text.is_empty() && !added.iter().any(|a| text.starts_with(a))).then(|| text.to_string())
}

/// The diff Claude Code recorded for an edit.
fn recorded(result: &Value) -> Option<String> {
    let hunks = result["structuredPatch"].as_array().filter(|h| !h.is_empty())?;
    let hunk = |h: &Value| {
        let lines: Vec<&str> = h["lines"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        format!("@@ -{} +{} @@\n{}\n", h["oldStart"], h["newStart"], lines.join("\n"))
    };
    Some(hunks.iter().map(hunk).collect())
}

pub fn line(feed: &mut Feed, line: &Value) {
    // A subagent's own conversation, and what Claude Code tells the model.
    if line["isSidechain"] == true || line["isMeta"] == true || line["isCompactSummary"] == true {
        return;
    }
    let at = line["timestamp"].as_str().and_then(crate::iso::parse);
    let content = &line["message"]["content"];
    match line["type"].as_str() {
        Some("user") => user(feed, line, content, at),
        Some("assistant") => {
            for part in content.as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") if part["text"].as_str().is_some_and(|t| !t.trim().is_empty()) => feed.push(Row::Reply(part["text"].as_str().unwrap_or("").trim().into()), at),
                    Some("thinking") if part["thinking"].as_str().is_some_and(|t| !t.trim().is_empty()) => feed.push(Row::Thinking(part["thinking"].as_str().unwrap_or("").trim().into()), at),
                    Some("tool_use") => {
                        let step = tools::step(part["name"].as_str().unwrap_or("Tool"), &part["input"], &feed.cwd);
                        feed.start(part["id"].as_str().unwrap_or(""), step, at);
                    }
                    _ => {}
                }
            }
        }
        _ => {}
    }
}

fn user(feed: &mut Feed, line: &Value, content: &Value, at: Option<i64>) {
    let mut said: Vec<String> = Vec::new();
    match content {
        Value::String(text) => said.push(text.clone()),
        Value::Array(parts) => {
            for part in parts {
                match part["type"].as_str() {
                    Some("tool_result") => {
                        let output = tools::text(&part["content"]);
                        let diff = recorded(&line["toolUseResult"]).map(|d| tools::patch(&d));
                        let output = tag(&output, "tool_use_error").unwrap_or(&output);
                        feed.finish(part["tool_use_id"].as_str().unwrap_or(""), output, part["is_error"] == true, |step| {
                            if let Some(diff) = diff.as_ref().filter(|_| step.action == Action::Edit) {
                                step.diff = diff.clone();
                            }
                        });
                    }
                    Some("text") => said.push(part["text"].as_str().unwrap_or("").into()),
                    Some("image") => said.push("[image]".into()),
                    _ => {}
                }
            }
        }
        _ => {}
    }
    let text = said.join("\n");
    if text.starts_with("[Request interrupted by user") {
        feed.end_turn(Status::Failed);
        return feed.push(Row::Interrupted, at);
    }
    // `!command` typed at Claude's prompt.
    if let Some(command) = tag(&text, "bash-input") {
        let step = Step { action: Action::Run, verb: "Run".into(), subject: command.into(), ..Step::default() };
        return feed.start("!", step, at);
    }
    if let Some(output) = tag(&text, "bash-stdout") {
        let errors = tag(&text, "bash-stderr").unwrap_or("");
        return feed.finish("!", format!("{output}\n{errors}").trim(), false, |_| {});
    }
    if let Some(text) = message(&text) {
        feed.push(Row::User(text), at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_turn() {
        let mut feed = Feed::default();
        let user = |c: Value| json!({"type": "user", "message": {"content": c}, "timestamp": "2026-12-22T10:00:00Z"});
        for l in [
            user(json!("Fix it <system-reminder>secret</system-reminder>")),
            json!({"type": "assistant", "message": {"content": [{"type": "thinking", "thinking": ""}, {"type": "text", "text": "On it."}, {"type": "tool_use", "id": "t1", "name": "Edit", "input": {"file_path": "a", "old_string": "x", "new_string": "y"}}]}}),
            json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "t1", "content": "ok"}]}, "toolUseResult": {"structuredPatch": [{"oldStart": 7, "newStart": 7, "lines": [" a", "-x", "+y", "+z"]}]}}),
            json!({"type": "user", "isMeta": true, "message": {"content": "hidden"}}),
            user(json!("<command-name>/model</command-name><command-args>opus</command-args>")),
            user(json!("<local-command-stdout>Set model</local-command-stdout>")),
            user(json!([{"type": "text", "text": "[Request interrupted by user]"}])),
        ] {
            line(&mut feed, &l);
        }
        let rows: Vec<Row> = feed.entries.into_iter().map(|e| e.row).collect();
        assert_eq!((&rows[0], &rows[1], &rows[3], &rows[4], rows.len()), (&Row::User("Fix it".into()), &Row::Reply("On it.".into()), &Row::User("/model opus".into()), &Row::Interrupted, 5));
        let Row::Step(edit) = &rows[2] else { panic!() };
        assert_eq!((edit.status, edit.counts(), edit.diff[1].number), (Status::Ok, (2, 1), Some(8)));
    }
}
