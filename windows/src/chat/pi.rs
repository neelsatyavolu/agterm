//! Pi's session JSONL: one message can interleave text, thinking and tool calls.

use super::read::Feed;
use super::{tools, Row, Status};
use crate::changes::diff::{Kind, Line};
use serde_json::Value;

/// Recent Pi versions number each line of the edit preview ("+ 12 text").
fn numbered(diff: &str) -> Vec<Line> {
    diff.lines().take(tools::MAX_DIFF).filter_map(|line| {
        let kind = match line.as_bytes().first()? {
            b'+' => Kind::Added,
            b'-' => Kind::Removed,
            _ => Kind::Context,
        };
        let row = line.get(1..)?.trim_start();
        // omp's reads "+12|text".
        let (number, text) = row.split_once([' ', '|']).unwrap_or(("", row));
        Some(Line { kind, number: number.parse().ok(), text: text.into() })
    }).collect()
}

pub(super) fn line(feed: &mut Feed, entry: &Value) {
    let msg = &entry["message"];
    let at = entry["timestamp"].as_str().and_then(crate::iso::parse).or_else(|| msg["timestamp"].as_i64().map(|ms| ms / 1000));
    let content = &msg["content"];
    let summary = match entry["type"].as_str() {
        Some("branch_summary") => tools::text(&entry["summary"]),
        Some("custom_message") if entry["display"] == true => tools::text(&entry["content"]),
        _ => String::new(),
    };
    if !summary.is_empty() {
        feed.push(Row::Reply(summary), at);
    }
    match msg["role"].as_str() {
        Some("user") => {
            let mut text = tools::text(content);
            if text.is_empty() && content.as_array().is_some_and(|parts| parts.iter().any(|p| p["type"] == "image")) {
                text = "[Image]".into();
            }
            if !text.is_empty() {
                feed.push(Row::User(text), at);
            }
        }
        Some("assistant") => {
            if let Some(text) = content.as_str().filter(|s| !s.is_empty()) {
                feed.push(Row::Reply(tools::cut(text)), at);
            }
            for part in content.as_array().into_iter().flatten() {
                match part["type"].as_str() {
                    Some("text") if part["text"].is_string() => feed.push(Row::Reply(tools::text(&part["text"])), at),
                    Some("thinking") if part["thinking"].is_string() => feed.push(Row::Thinking(tools::text(&part["thinking"])), at),
                    Some("toolCall") => {
                        let (Some(id), Some(name)) = (part["id"].as_str(), part["name"].as_str()) else { continue };
                        let args = &part["arguments"];
                        let mut step = tools::step(name, args, &feed.cwd);
                        if name == "write" {
                            if let Some(text) = args["content"].as_str() {
                                step.diff = text.lines().take(tools::MAX_DIFF).map(|s| Line { kind: Kind::Added, text: s.into(), number: None }).collect();
                            }
                        }
                        feed.start(id, step, at);
                    }
                    _ => {}
                }
            }
            match msg["stopReason"].as_str() {
                Some("aborted") => {
                    feed.end_turn(Status::Failed);
                    feed.push(Row::Interrupted, at);
                }
                Some("error") => {
                    feed.end_turn(Status::Failed);
                    if let Some(error) = msg["errorMessage"].as_str() {
                        feed.push(Row::Reply(tools::cut(error)), at);
                    }
                }
                _ => {}
            }
        }
        Some("toolResult") => {
            let Some(id) = msg["toolCallId"].as_str() else { return };
            let details = &msg["details"];
            let cwd = feed.cwd.clone();
            feed.finish(id, &tools::text(content), msg["isError"] == true, |step| {
                // omp's edits name their files only in the result.
                let edited = details["editedPaths"].as_array().map_or(&[][..], Vec::as_slice);
                if let Some(path) = details["path"].as_str().or(edited.first().and_then(Value::as_str)).filter(|_| step.subject.is_empty()) {
                    let more = if edited.len() > 1 { format!(" and {} more", edited.len() - 1) } else { String::new() };
                    step.subject = tools::short_path(path, &cwd) + &more;
                }
                if let Some(patch) = details["patch"].as_str() {
                    step.diff = tools::patch(patch);
                } else if let Some(diff) = details["diff"].as_str() {
                    step.diff = numbered(diff);
                }
            });
        }
        Some("bashExecution") => {
            let mut step = tools::step("bash", msg, &feed.cwd);
            let failed = msg["cancelled"] == true || msg["exitCode"].as_i64().is_some_and(|n| n != 0);
            tools::finish(&mut step, tools::text(&msg["output"]), failed);
            feed.push(Row::Step(step), at);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_omp_edit_names_its_files_in_the_result() {
        let mut feed = Feed::default();
        for (id, details) in [("a", json!({"editedPaths": ["x.rs", "y.rs", "z.rs"], "diff": " 1|one\n-2|two\n+2|TWO"})), ("b", json!({"path": "/w/q.rs", "editedPaths": ["q.rs"]}))] {
            line(&mut feed, &json!({"message": {"role": "assistant", "content": [{"type": "toolCall", "id": id, "name": "edit", "arguments": {"input": "…"}}]}}));
            line(&mut feed, &json!({"message": {"role": "toolResult", "toolCallId": id, "content": "", "details": details}}));
        }
        assert!(matches!(&feed.entries[0].row, Row::Step(s) if s.subject == "x.rs and 2 more" && s.counts() == (1, 1) && s.diff[2].number == Some(2) && s.diff[2].text == "TWO"));
        assert!(matches!(&feed.entries[1].row, Row::Step(s) if s.subject == "/w/q.rs"));
    }

    #[test]
    fn follows_the_active_pi_branch() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tree.jsonl");
        let lines = [
            json!({"id":"one","parentId":null,"message":{"role":"user","content":"hello"}}),
            json!({"id":"two","parentId":"one","message":{"role":"assistant","content":"stale"}}),
            json!({"id":"three","parentId":"one","message":{"role":"assistant","content":"current"}}),
        ];
        std::fs::write(&path, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();
        let mut feed = Feed::default();
        feed.read("pi", &path, "").unwrap();
        assert_eq!(feed.entries.len(), 2);
        assert_eq!(feed.entries[1].row, Row::Reply("current".into()));
    }

    #[test]
    fn reads_pi_turns_and_updates_tools_across_reads() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let write = |msg: Value| json!({"type":"message","timestamp":"2026-12-27T00:00:01Z","message":msg}).to_string() + "\n";
        let start = write(json!({"role":"user","content":[{"type":"text","text":"fix it"}]}))
            + &write(json!({"role":"assistant","content":[{"type":"thinking","thinking":"read first"},
                {"type":"toolCall","id":"e","name":"edit","arguments":{"path":"/r/main.rs"}},
                {"type":"toolCall","id":"w","name":"write","arguments":{"path":"b","content":"1\n2"}}]}));
        let mut feed = Feed::default();
        std::fs::write(&path, &start).unwrap();
        feed.read("pi", &path, "/r").unwrap();
        assert!(matches!(&feed.entries[2].row, Row::Step(s) if s.status == Status::Running));
        std::fs::write(&path, start + &write(json!({"role":"toolResult","toolCallId":"w","isError":true,"content":"denied"}))
            + &write(json!({"role":"toolResult","toolCallId":"e","details":{"diff":"- 9 old\n+ 9 new\n+10  indented"}}))
            + &write(json!({"role":"assistant","content":[{"type":"text","text":"done"}]}))
            + &write(json!({"role":"assistant","stopReason":"aborted"}))).unwrap();
        feed.read("pi", &path, "/r").unwrap();
        assert_eq!(feed.entries.len(), 6);
        assert_eq!(feed.entries[0].row, Row::User("fix it".into()));
        assert_eq!(feed.entries[1].row, Row::Thinking("read first".into()));
        assert!(matches!(&feed.entries[2].row, Row::Step(s) if s.status == Status::Ok && s.subject == "main.rs"
            && s.counts() == (2, 1) && s.diff[2].text == " indented"));
        assert!(matches!(&feed.entries[3].row, Row::Step(s) if s.status == Status::Failed && s.output == "denied"));
        assert_eq!(feed.entries[4].row, Row::Reply("done".into()));
        assert_eq!(feed.entries[5].row, Row::Interrupted);
    }
}
