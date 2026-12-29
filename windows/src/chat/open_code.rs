//! OpenCode's messages, read from its database (`open_code.rs`), as the Mac app's
//! `RemoteTimelineRecords.swift`.

use super::{tools, Entry, Row, Status, Step};
use crate::open_code::Part;
use serde_json::{json, Value};

pub(super) fn entries(parts: &[Part], cwd: &str) -> Vec<Entry> {
    let mut all = Vec::new();
    for (index, part) in parts.iter().enumerate() {
        let data: Value = serde_json::from_str(&part.data).unwrap_or_default();
        let started = ["/state/time/start", "/time/start", "/time/created"].iter().find_map(|at| data.pointer(at)?.as_i64());
        let at = Some(started.unwrap_or(part.created) / 1000);
        all.extend(row(&data, part.role == "user", cwd).map(|row| Entry { row, at }));
        let last = parts.get(index + 1).is_none_or(|next| next.message != part.message);
        if last && !part.error.is_empty() {
            all.push(Entry { row: Row::Reply(format!("OpenCode stopped: {}", part.error)), at });
        }
    }
    all
}

fn row(data: &Value, yours: bool, cwd: &str) -> Option<Row> {
    let said = || Some(tools::text(&data["text"])).filter(|text| !text.trim().is_empty());
    match data["type"].as_str()? {
        "text" if data["synthetic"] != true => said().map(if yours { Row::User } else { Row::Reply }),
        "reasoning" => said().map(Row::Thinking),
        "tool" => Some(Row::Step(step(data, cwd))),
        _ => None,
    }
}

fn step(data: &Value, cwd: &str) -> Step {
    let (state, mut input) = (&data["state"], data["state"]["input"].clone());
    let mut name = data["tool"].as_str().or(data["name"].as_str()).unwrap_or("tool");
    // OpenCode 2 runs its MCP tools from code it writes.
    if let Some(code) = input["code"].as_str() {
        (name, input) = ("Code", json!({"description": code}));
    }
    // Its names for what other agents call old_string and file_path.
    for (theirs, ours) in [("filePath", "file_path"), ("path", "file_path"), ("oldString", "old_string"), ("newString", "new_string")] {
        if let (Some(value), true) = (input.get(theirs).cloned(), input.get(ours).is_none()) {
            input[ours] = value;
        }
    }
    let mut step = tools::step(name, &input, cwd);
    let output = |value: &Value, other: &Value| tools::text(if value.is_null() { other } else { value });
    match state["status"].as_str() {
        Some("completed") => tools::finish(&mut step, output(&state["output"], &state["content"]), false),
        Some("error") => tools::finish(&mut step, output(&state["error"]["message"], &state["error"]), true),
        _ => step.status = Status::Running,
    }
    step
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_messages_tools_and_errors() {
        let part = |message: &str, role: &str, data: Value| Part { message: message.into(), role: role.into(), created: 1000, data: data.to_string(), ..Part::default() };
        let mut failed = part("4", "assistant", Value::Null);
        failed.error = "Signed out".into();
        let all = entries(&[
            part("1", "user", json!({"type": "text", "text": "Fix it"})),
            part("2", "assistant", json!({"type": "tool", "name": "shell", "state": {"status": "completed", "input": {"command": "ls"}, "content": [{"type": "text", "text": "a.txt"}]}, "time": {"created": 5000}})),
            part("2", "assistant", json!({"type": "tool", "tool": "edit", "state": {"status": "completed", "input": {"filePath": "/r/a.txt", "oldString": "two", "newString": "TWO"}, "output": "ok"}})),
            part("2", "assistant", json!({"type": "tool", "name": "read", "state": {"status": "error", "input": {"path": "/r/b"}, "error": {"message": "No such file"}}})),
            part("3", "assistant", json!({"type": "tool", "name": "execute", "state": {"status": "running", "input": {"code": "await x()"}}})),
            failed,
        ], "/r");
        let steps: Vec<_> = all.iter().filter_map(|e| if let Row::Step(s) = &e.row { Some((s.verb.as_str(), s.subject.as_str(), s.status, s.output.as_str())) } else { None }).collect();
        assert_eq!(steps, [("Run", "ls", Status::Ok, "a.txt"), ("Edit", "a.txt", Status::Ok, "ok"), ("Read", "b", Status::Failed, "No such file"), ("Code", "await x()", Status::Running, "")]);
        assert!(matches!(&all[2].row, Row::Step(s) if s.counts() == (1, 1)));
        assert_eq!((all[0].row.clone(), all[1].at), (Row::User("Fix it".into()), Some(5)));
        assert_eq!(all.last().unwrap().row, Row::Reply("OpenCode stopped: Signed out".into()));
    }
}
