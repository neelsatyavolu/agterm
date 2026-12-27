//! Turns a tool call's name and input into a step, for any agent.

use super::{Action, Status, Step};
use crate::changes::diff::{parse_patch, Kind, Line};
use serde_json::Value;

/// What's kept of a result or a diff: more is never useful in a chat.
const MAX_OUTPUT: usize = 20_000;
pub const MAX_DIFF: usize = 400;

pub fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_OUTPUT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.trim_end().to_string(),
    }
}

/// A tool's result: text, or a list of parts with text in them.
pub fn text(value: &Value) -> String {
    match value {
        Value::String(s) => cut(s),
        Value::Array(parts) => cut(&parts.iter().filter_map(|p| p["text"].as_str()).collect::<Vec<_>>().join("\n")),
        _ => String::new(),
    }
}

pub fn patch(diff: &str) -> Vec<Line> {
    parse_patch(diff, MAX_DIFF).lines.into_iter().filter(|l| l.kind != Kind::Hunk).collect()
}

fn lines(text: &str, kind: Kind) -> impl Iterator<Item = Line> + '_ {
    text.lines().take(MAX_DIFF).map(move |l| Line { kind, text: l.into(), number: None })
}

/// The part of a path worth showing: relative to the agent's folder when it's in there.
pub fn short_path(path: &str, cwd: &str) -> String {
    let (path, cwd) = (path.replace('\\', "/"), cwd.replace('\\', "/"));
    let rest = path.strip_prefix(cwd.trim_end_matches('/')).and_then(|r| r.strip_prefix('/')).filter(|_| !cwd.is_empty());
    rest.map(String::from).unwrap_or(path)
}

fn action(name: &str) -> (Action, &str) {
    match name.to_lowercase().as_str() {
        "read" | "read_file" | "notebookread" => (Action::Read, "Read"),
        "grep" => (Action::Read, "Grep"),
        "glob" | "glob_file_search" | "find" => (Action::Read, "Find"),
        "ls" | "list_dir" => (Action::Read, "List"),
        "toolsearch" | "search_tool" => (Action::Read, "Find tools"),
        "edit" | "multiedit" | "notebookedit" | "search_replace" | "apply_patch" => (Action::Edit, "Edit"),
        "write" | "write_file" | "create_file" => (Action::Edit, "Write"),
        "delete_file" => (Action::Edit, "Delete"),
        "bash" | "powershell" | "run_terminal_command" | "exec_command" | "shell" => (Action::Run, "Run"),
        "task" | "agent" | "spawn_agent" | "workflow" => (Action::Agent, "Agent"),
        "websearch" | "web_search" => (Action::Tool, "Web search"),
        "webfetch" | "web_fetch" => (Action::Tool, "Web page"),
        "todowrite" | "todo_write" | "update_plan" => (Action::Tool, "To-do list"),
        _ => (Action::Tool, name),
    }
}

pub fn step(name: &str, input: &Value, cwd: &str) -> Step {
    // An MCP tool: "mcp__server__tool", or Grok's use_tool with its name inside.
    let name = input["tool_name"].as_str().filter(|_| name == "use_tool").unwrap_or(name);
    let (action, verb) = action(name);
    let named = name.strip_prefix("mcp__").unwrap_or(name).replace("__", ": ");
    let get = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str()).unwrap_or("");
    let subject = match action {
        Action::Run => get(&["command", "cmd"]).to_string(),
        Action::Agent => get(&["description", "task_name", "name", "subagent_type"]).to_string(),
        Action::Read if matches!(verb, "Grep" | "Find" | "Find tools") => get(&["pattern", "glob_pattern", "query"]).to_string(),
        Action::Read | Action::Edit => short_path(get(&["file_path", "target_file", "path", "notebook_path", "target_directory"]), cwd),
        Action::Tool => get(&["query", "url", "description", "title", "path"]).to_string(),
    };
    Step { action, verb: if verb == name { named } else { verb.into() }, subject, diff: edit_lines(input), ..Step::default() }
}

/// An edit's lines from its input, until the agent records a real diff.
fn edit_lines(input: &Value) -> Vec<Line> {
    let edits = input["edits"].as_array().map(|e| e.iter().collect()).unwrap_or_else(|| vec![input]);
    let mut out: Vec<Line> = Vec::new();
    for edit in edits {
        if let Some(new) = edit["new_string"].as_str() {
            out.extend(lines(edit["old_string"].as_str().unwrap_or(""), Kind::Removed));
            out.extend(lines(new, Kind::Added));
        } else if let (Some(content), true) = (edit["content"].as_str().or(edit["contents"].as_str()), edit["file_path"].is_string()) {
            out.extend(lines(content, Kind::Added));
        }
    }
    out.truncate(MAX_DIFF);
    out
}

/// The file sections of an `apply_patch` input: "*** Update File: a.rs" and its +/- lines.
pub fn apply_patch(input: &str, cwd: &str) -> Vec<Step> {
    let mut steps: Vec<Step> = Vec::new();
    for line in input.lines() {
        let header = [("*** Update File: ", "Edit"), ("*** Add File: ", "Write"), ("*** Delete File: ", "Delete")];
        if let Some((path, verb)) = header.iter().find_map(|(h, verb)| Some((line.strip_prefix(h)?, *verb))) {
            steps.push(Step { action: Action::Edit, verb: verb.into(), subject: short_path(path, cwd), ..Step::default() });
        } else if let Some(step) = steps.last_mut().filter(|s| s.diff.len() < MAX_DIFF && !line.starts_with("***") && !line.starts_with("@@")) {
            let kind = match line.as_bytes().first() {
                Some(b'+') => Kind::Added,
                Some(b'-') => Kind::Removed,
                _ => Kind::Context,
            };
            step.diff.push(Line { kind, text: line.get(1..).unwrap_or("").into(), number: None });
        }
    }
    steps
}

pub fn finish(step: &mut Step, output: String, failed: bool) {
    step.status = if failed { Status::Failed } else { Status::Ok };
    step.output = output;
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_tools_from_every_agent() {
        let of = |name: &str, input: Value| { let s = step(name, &input, "/r"); (s.action, s.verb, s.subject) };
        assert_eq!(of("Read", json!({"file_path": "/r/src/a.rs"})), (Action::Read, "Read".into(), "src/a.rs".into()));
        assert_eq!(of("run_terminal_command", json!({"command": "ls"})), (Action::Run, "Run".into(), "ls".into()));
        assert_eq!(of("mcp__agterm__open_tab", json!({"title": "x"})), (Action::Tool, "agterm: open_tab".into(), "x".into()));
        assert_eq!(of("use_tool", json!({"tool_name": "web__find", "tool_input": {}})).1, "web: find");
        assert_eq!(step("Edit", &json!({"file_path": "/r/a", "old_string": "a", "new_string": "b\nc"}), "/r").counts(), (2, 1));
        assert_eq!(short_path(r"C:\r\src\a.rs", r"C:\r"), "src/a.rs");
        assert_eq!(short_path("/rest/a", "/r"), "/rest/a");
    }

    #[test]
    fn reads_an_apply_patch() {
        let steps = apply_patch("*** Begin Patch\n*** Update File: /r/a.rs\n@@\n same\n-old\n+new\n*** Add File: b.rs\n+x\n*** End Patch", "/r");
        assert_eq!(steps.iter().map(|s| (s.subject.as_str(), s.counts())).collect::<Vec<_>>(), [("a.rs", (1, 1)), ("b.rs", (1, 0))]);
    }
}
