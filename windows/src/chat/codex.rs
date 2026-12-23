//! Codex's rollout lines. Commands, edits and tool calls come as completed items; older versions
//! only have the calls and their outputs, so both are read and matched by id.

use super::read::Feed;
use super::{tools, Action, Row, Status, Step};
use serde_json::Value;

/// AGENTS.md, the environment and other text Codex sends as yours.
fn is_yours(text: &str) -> bool {
    let text = text.trim_start();
    !text.is_empty() && !["# AGENTS.md", "<environment_context>", "<turn_aborted>", "<user_instructions>", "<skill>", "<INSTRUCTIONS>"].iter().any(|s| text.starts_with(s))
}

fn message(payload: &Value) -> String {
    let parts = payload["content"].as_array().into_iter().flatten();
    parts.filter(|p| matches!(p["type"].as_str(), Some("input_text" | "output_text"))).filter_map(|p| p["text"].as_str()).filter(|t| payload["role"] != "user" || is_yours(t)).collect::<Vec<_>>().join("\n").trim().to_string()
}

pub fn line(feed: &mut Feed, line: &Value) {
    let at = line["timestamp"].as_str().and_then(crate::iso::parse);
    let payload = &line["payload"];
    match (line["type"].as_str(), payload["type"].as_str()) {
        (Some("response_item"), Some("message")) => {
            let text = message(payload);
            match payload["role"].as_str() {
                _ if text.is_empty() => {}
                Some("user") => feed.push(Row::User(text), at),
                Some("assistant") => feed.push(Row::Reply(text), at),
                _ => {}
            }
        }
        (Some("response_item"), Some("function_call" | "custom_tool_call")) => call(feed, payload, at),
        (Some("response_item"), Some("function_call_output" | "custom_tool_call_output")) => {
            let output = tools::text(&payload["output"]);
            let failed = output.contains("exited with code ") && !output.contains("exited with code 0");
            // What Codex puts before a command's own output.
            let own = output.split_once("\nOutput:\n").map_or(output.as_str(), |(_, own)| own);
            feed.finish(payload["call_id"].as_str().unwrap_or(""), own, failed, |_| {});
        }
        (Some("event_msg"), Some("item_completed")) => item(feed, &payload["item"], at),
        (Some("event_msg"), Some("turn_aborted")) => {
            feed.end_turn(Status::Failed);
            feed.push(Row::Interrupted, at);
        }
        (Some("event_msg"), Some("task_complete")) => feed.end_turn(Status::Ok),
        _ => {}
    }
}

fn call(feed: &mut Feed, payload: &Value, at: Option<i64>) {
    let (name, id) = (payload["name"].as_str().unwrap_or(""), payload["call_id"].as_str().unwrap_or(""));
    match name {
        // A script that calls other tools (each is an item of its own), and waiting for one.
        "exec" | "wait" | "write_stdin" => {}
        "apply_patch" => {
            for step in tools::apply_patch(payload["input"].as_str().unwrap_or(""), &feed.cwd.clone()) {
                feed.start(id, step, at);
            }
        }
        _ => {
            let input = payload["arguments"].as_str().and_then(|a| serde_json::from_str(a).ok()).unwrap_or(Value::Null);
            let step = tools::step(name, &input, &feed.cwd);
            feed.start(id, step, at);
        }
    }
}

fn item(feed: &mut Feed, item: &Value, at: Option<i64>) {
    let id = item["id"].as_str().unwrap_or("");
    let failed = item["status"] == "failed" || item["exit_code"].as_i64().is_some_and(|c| c != 0);
    let output = item["aggregated_output"].as_str().unwrap_or("");
    let steps = match item["type"].as_str() {
        Some("Reasoning") => {
            let text = item["summary_text"].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join("\n\n");
            if !text.trim().is_empty() {
                feed.push(Row::Thinking(text.trim().into()), at);
            }
            return;
        }
        Some("CommandExecution") => vec![Step { action: Action::Run, verb: "Run".into(), subject: command(item), ..Step::default() }],
        Some("FileChange") => item["changes"].as_object().into_iter().flatten().map(|(path, change)| file(path, change, &feed.cwd)).collect(),
        Some("McpToolCall") => {
            let name = format!("mcp__{}__{}", item["server"].as_str().unwrap_or(""), item["tool"].as_str().unwrap_or(""));
            vec![tools::step(&name, &item["arguments"], &feed.cwd)]
        }
        Some("Extension") => vec![Step { verb: if item["kind"] == "web.search" { "Web search" } else { "Tool" }.into(), subject: item["query"].as_str().unwrap_or("").into(), ..Step::default() }],
        Some("ImageView") => vec![Step { action: Action::Read, verb: "View".into(), subject: tools::short_path(item["path"].as_str().unwrap_or("").trim_start_matches("file://"), &feed.cwd), ..Step::default() }],
        _ => return,
    };
    let output = if output.is_empty() { tools::text(&item["result"]["content"]) } else { output.into() };
    if feed.is_open(id) {
        return feed.finish(id, &output, failed, |_| {});
    }
    for mut step in steps {
        tools::finish(&mut step, tools::cut(&output), failed);
        feed.push(Row::Step(step), at);
    }
}

/// The command itself, without the shell it runs in.
fn command(item: &Value) -> String {
    let parsed: Vec<&str> = item["parsed_cmd"].as_array().into_iter().flatten().filter_map(|c| c["cmd"].as_str()).collect();
    let words: Vec<&str> = item["command"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    match words[..] {
        [_, "-lc" | "-c" | "-Command", script, ..] => script.into(),
        _ if !parsed.is_empty() => parsed.join(" && "),
        _ => words.join(" "),
    }
}

fn file(path: &str, change: &Value, cwd: &str) -> Step {
    let verb = match change["type"].as_str() {
        Some("add") => "Write",
        Some("delete") => "Delete",
        _ => "Edit",
    };
    let subject = tools::short_path(path.trim_start_matches("file://"), cwd);
    let as_new = |sign: &str| change["content"].as_str().unwrap_or("").lines().map(|l| format!("{sign}{l}\n")).collect::<String>();
    let diff = match verb {
        "Edit" => change["unified_diff"].as_str().unwrap_or("").to_string(),
        "Write" => format!("@@ -0 +1 @@\n{}", as_new("+")),
        _ => format!("@@ -1 +0 @@\n{}", as_new("-")),
    };
    Step { action: Action::Edit, verb: verb.into(), subject, diff: tools::patch(&diff), ..Step::default() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_items_and_older_calls() {
        let mut feed = Feed::default();
        let response = |p: Value| json!({"type": "response_item", "payload": p});
        let done = |i: Value| json!({"type": "event_msg", "payload": {"type": "item_completed", "item": i}});
        for l in [
            response(json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "# AGENTS.md x"}, {"type": "input_text", "text": "<environment_context>"}]})),
            response(json!({"type": "message", "role": "user", "content": [{"type": "input_text", "text": "Run it"}]})),
            done(json!({"type": "CommandExecution", "id": "e1", "command": ["/bin/zsh", "-lc", "npm test"], "status": "completed", "aggregated_output": "1 failed\n", "exit_code": 1})),
            response(json!({"type": "function_call", "name": "exec_command", "call_id": "c1", "arguments": "{\"cmd\":\"ls\"}"})),
            done(json!({"type": "CommandExecution", "id": "c1", "command": ["ls"], "status": "completed", "aggregated_output": "a.rs", "exit_code": 0})),
            done(json!({"type": "FileChange", "id": "f", "status": "completed", "changes": {"a.rs": {"type": "update", "unified_diff": "@@ -1,2 +1,2 @@\n a\n-b\n+c\n"}}})),
            response(json!({"type": "message", "role": "assistant", "content": [{"type": "output_text", "text": "Done."}]})),
            json!({"type": "event_msg", "payload": {"type": "turn_aborted"}}),
        ] {
            line(&mut feed, &l);
        }
        let rows: Vec<Row> = feed.entries.into_iter().map(|e| e.row).collect();
        assert_eq!((&rows[0], &rows[4], &rows[5], rows.len()), (&Row::User("Run it".into()), &Row::Reply("Done.".into()), &Row::Interrupted, 6));
        let step = |i: usize| if let Row::Step(s) = &rows[i] { s.clone() } else { panic!() };
        assert_eq!((step(1).subject, step(1).status, step(2).output, step(2).status), ("npm test".into(), Status::Failed, "a.rs".into(), Status::Ok));
        assert_eq!(step(3).counts(), (1, 1));
    }
}
