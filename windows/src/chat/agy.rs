//! Antigravity's conversation database: a row per step, whose payload is protobuf. As the Mac app's
//! `RemoteTimelineAgy.swift`, which says what the field numbers are.

use super::{tools, Action, Entry, Row, Status, Step};
use crate::changes::diff::{Kind, Line};
use crate::records::{self, field, nested, parts, Field};
use crate::usage::{stamp, Stamp};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

/// Unchanged lines shown around each change.
const AROUND: usize = 3;

/// A step's rows; a tool call has its ID, as the reply that asked for it comes first.
type Rows = Vec<(Option<String>, Entry)>;

/// The steps read so far. Ones still running are read again.
#[derive(Default)]
pub struct Steps {
    stamp: Stamp,
    next: i64,
    /// The settled step before `next`, to notice when you rewind and it goes or changes.
    last: Option<(i64, Vec<u8>)>,
    rows: BTreeMap<i64, Rows>,
}

impl Steps {
    /// True when there was something new; None when the database can't be read.
    pub fn read(&mut self, database: &Path, cwd: &str) -> Option<bool> {
        let now = stamp(database);
        if self.stamp == now {
            return Some(false);
        }
        let from = self.last.as_ref().map_or(self.next, |(index, _)| *index);
        let mut steps = records::antigravity_steps(database, from)?;
        if let Some((index, payload)) = &self.last {
            if steps.first().is_some_and(|s| s.index == *index && s.payload == *payload) {
                steps.remove(0);
            } else {
                steps = records::antigravity_steps(database, 0)?;
                self.next = 0;
                self.last = None;
            }
        }
        self.rows.split_off(&self.next);
        for step in &steps {
            self.rows.insert(step.index, rows(step.kind, step.status, &step.payload, cwd));
        }
        self.next = steps.iter().find(|s| !s.is_settled()).map(|s| s.index).or(steps.last().map(|s| s.index + 1)).unwrap_or(self.next);
        if let Some(settled) = steps.into_iter().take_while(|s| s.is_settled()).last() {
            self.last = Some((settled.index, settled.payload));
        }
        self.stamp = now;
        Some(true)
    }

    pub fn entries(&self) -> Vec<Entry> {
        let mut all: Vec<Entry> = Vec::new();
        let mut calls: HashMap<&str, usize> = HashMap::new();
        for (call, entry) in self.rows.values().flatten() {
            let known = call.as_deref().and_then(|id| calls.get(id).copied());
            if let Some(at) = known {
                // A reply repeats no call that already ran.
                if !matches!(&entry.row, Row::Step(s) if s.status == Status::Running) {
                    all[at].row = entry.row.clone();
                }
                continue;
            }
            if let Some(id) = call {
                calls.insert(id, all.len());
            }
            all.push(entry.clone());
        }
        all
    }
}

fn text(data: &[u8], path: &[u64]) -> Option<String> {
    nested(data, path).map(|b| String::from_utf8_lossy(b).trim().to_string()).filter(|t| !t.is_empty())
}

fn rows(kind: i64, status: i64, step: &[u8], cwd: &str) -> Rows {
    let at = nested(step, &[5, 1]).and_then(|t| match field(t, 1) { Some(Field::Int(s)) => i64::try_from(s).ok(), _ => None });
    let plain = |row: Row| (None, Entry { row, at });
    match kind {
        14 => text(step, &[19, 2]).map(|t| plain(Row::User(t))).into_iter().collect(),
        15 => {
            let Some(reply) = nested(step, &[20]) else { return Vec::new() };
            let thinking = text(reply, &[3]).map(|t| plain(Row::Thinking(t)));
            let said = text(reply, &[1]).or_else(|| text(reply, &[8])).map(|t| plain(Row::Reply(t)));
            let calls = parts(reply, 7).into_iter().filter_map(|call| Some((Some(text(call, &[1])?), Entry { row: Row::Step(called(call, cwd)), at })));
            thinking.into_iter().chain(said).chain(calls).collect()
        }
        17 => longest(step, 4).map(|t| plain(Row::Reply(format!("Antigravity stopped: {t}")))).into_iter().collect(),
        _ => nested(step, &[5, 4]).map(|call| (text(call, &[1]), Entry { row: Row::Step(ran(call, status, step, cwd)), at })).into_iter().collect(),
    }
}

fn ran(call: &[u8], status: i64, step: &[u8], cwd: &str) -> Step {
    let mut shown = called(call, cwd);
    match status {
        3 => {
            let result = nested(step, &[140, 2]).unwrap_or_default();
            let command = nested(result, &[3, 10, 3]);
            let exit = command.and_then(|c| match field(c, 3) { Some(Field::Int(code)) => Some(code), _ => None }).unwrap_or(0);
            let output = command.and_then(|c| text(c, &[4])).or_else(|| text(result, &[1]).map(|t| without_header(&t))).unwrap_or_default();
            tools::finish(&mut shown, tools::cut(&output), exit != 0);
            if let Some(diff) = nested(result, &[6, 2]).and_then(recorded).filter(|_| shown.action == Action::Edit) {
                shown.diff = diff;
            }
        }
        6 | 7 | 12 => {
            let reason = text(step, &[31, 2]).unwrap_or_else(|| if status == 7 { "Failed" } else { "Canceled" }.into());
            tools::finish(&mut shown, tools::cut(&reason), true);
        }
        _ => {}
    }
    shown
}

/// An edit records the file with every line marked: 1 added, 2 removed, 3 unchanged.
fn recorded(file: &[u8]) -> Option<Vec<Line>> {
    let lines: Vec<&[u8]> = parts(file, 3).iter().flat_map(|p| parts(p, 3)).flat_map(|p| parts(p, 3)).collect();
    if lines.is_empty() {
        return None;
    }
    let marks: Vec<u64> = lines.iter().map(|l| match field(l, 2) { Some(Field::Int(mark)) => mark, _ => 3 }).collect();
    let mut close = vec![false; lines.len()];
    for at in (0..marks.len()).filter(|i| marks[*i] != 3) {
        close[at.saturating_sub(AROUND)..(at + AROUND + 1).min(marks.len())].fill(true);
    }
    let (mut old, mut new) = (0, 0);
    let mut diff = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        old += usize::from(marks[i] != 1);
        new += usize::from(marks[i] != 2);
        if close[i] {
            let (kind, number) = match marks[i] { 1 => (Kind::Added, new), 2 => (Kind::Removed, old), _ => (Kind::Context, new) };
            let text = nested(line, &[1]).map(|t| String::from_utf8_lossy(t).into_owned()).unwrap_or_default();
            diff.push(Line { kind, text, number: Some(number) });
        }
    }
    diff.truncate(tools::MAX_DIFF);
    Some(diff)
}

/// A call under the name and arguments of Claude's tool that does the same.
fn called(call: &[u8], cwd: &str) -> Step {
    let name = text(call, &[2]).unwrap_or_else(|| "tool".into());
    let args: Value = text(call, &[3]).and_then(|a| serde_json::from_str(&a).ok()).unwrap_or_default();
    let get = |keys: &[&str]| keys.iter().map(|k| &args[*k]).find(|v| !v.is_null()).cloned().unwrap_or(Value::Null);
    let edit = |v: &Value| json!({"old_string": v["TargetContent"], "new_string": v["ReplacementContent"]});
    let about = get(&["toolSummary"]);
    let (name, input) = match name.as_str() {
        "view_file" | "read_file" => ("Read", json!({"file_path": get(&["AbsolutePath", "Path"])})),
        "list_dir" => ("list_dir", json!({"path": get(&["DirectoryPath"])})),
        "grep_search" => ("Grep", json!({"pattern": get(&["Query"])})),
        "find_by_name" => ("Glob", json!({"pattern": get(&["Pattern"])})),
        "run_command" => ("Bash", json!({"command": get(&["CommandLine"])})),
        "edit_file" => ("Edit", json!({"file_path": get(&["Path"]), "old_string": get(&["Target"]), "new_string": get(&["Replacement"])})),
        "replace_file_content" => ("Edit", json!({"file_path": get(&["TargetFile"]), "old_string": get(&["TargetContent"]), "new_string": get(&["ReplacementContent"])})),
        "multi_replace_file_content" => {
            let chunks = get(&["ReplacementChunks"]);
            let chunks = chunks.as_str().and_then(|c| serde_json::from_str(c).ok()).unwrap_or(chunks);
            ("MultiEdit", json!({"file_path": get(&["TargetFile"]), "edits": chunks.as_array().into_iter().flatten().map(edit).collect::<Vec<_>>()}))
        }
        "write_to_file" | "write_file" => ("Write", json!({"file_path": get(&["TargetFile", "Path"]), "content": get(&["CodeContent", "Content"])})),
        "search_web" => ("WebSearch", json!({"query": get(&["query", "Query"])})),
        "read_url_content" => ("WebFetch", json!({"url": get(&["Url"])})),
        "invoke_subagent" => ("Task", json!({"description": about})),
        other => {
            let mut step = tools::step(other, &json!({"description": about}), cwd);
            // "update_steps" reads "Update steps".
            if !other.starts_with("mcp_") {
                let words = step.verb.replace('_', " ");
                step.verb = words.chars().take(1).flat_map(char::to_uppercase).chain(words.chars().skip(1)).collect();
            }
            return step;
        }
    };
    tools::step(name, &input, cwd)
}

/// A result's text without the times agy puts first.
fn without_header(text: &str) -> String {
    let own: Vec<&str> = text.lines().skip_while(|l| l.starts_with("Created At:") || l.starts_with("Completed At:")).collect();
    own.join("\n").trim().to_string()
}

/// The longest readable text anywhere in a message, outside its metadata (field 5).
fn longest(data: &[u8], depth: u8) -> Option<String> {
    let inner = |bytes: &[u8]| match std::str::from_utf8(bytes) {
        Ok(t) if t.chars().all(|c| c >= ' ' || c == '\n' || c == '\t') => Some(t.to_string()),
        _ if depth > 0 => longest(bytes, depth - 1),
        _ => None,
    };
    let all = records::fields(data)?.into_iter().filter(|(number, _)| depth < 4 || *number != 5);
    all.filter_map(|(_, value)| match value { Field::Bytes(bytes) => inner(bytes), Field::Int(_) => None }).max_by_key(String::len).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn varint(mut n: u64) -> Vec<u8> {
        let mut out = Vec::new();
        while n >= 0x80 {
            out.push(n as u8 | 0x80);
            n >>= 7;
        }
        out.push(n as u8);
        out
    }

    fn int(number: u64, value: u64) -> Vec<u8> {
        [varint(number << 3), varint(value)].concat()
    }

    fn part(number: u64, body: &[u8]) -> Vec<u8> {
        [varint(number << 3 | 2), varint(body.len() as u64), body.to_vec()].concat()
    }

    fn call(id: &str, name: &str, args: Value) -> Vec<u8> {
        [part(1, id.as_bytes()), part(2, name.as_bytes()), part(3, args.to_string().as_bytes())].concat()
    }

    #[test]
    fn reads_a_conversation_as_it_goes_on() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.db");
        let db = rusqlite::Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE steps (idx INTEGER PRIMARY KEY, step_type INT, status INT, step_payload BLOB);").unwrap();
        let mut writes = 0;
        let mut add = |index: i64, kind: i64, status: i64, own: Vec<u8>, meta: Vec<u8>| {
            let payload = [part(5, &[part(1, &int(1, 1000 + index as u64)), meta].concat()), own].concat();
            db.execute("INSERT OR REPLACE INTO steps VALUES (?1, ?2, ?3, ?4)", (index, kind, status, payload)).unwrap();
            writes += 1;
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(writes)).unwrap();
        };
        let edit = call("e", "edit_file", json!({"Path": "/r/a.rs", "Target": "x\nold", "Replacement": "x\nnew"}));
        let run = call("r", "run_command", json!({"CommandLine": "make"}));
        add(0, 14, 3, part(19, &part(2, b"fix it")), vec![]);
        add(1, 15, 3, part(20, &[part(3, b"hm"), part(1, b"Fixing."), part(7, &edit), part(7, &run)].concat()), vec![]);
        add(2, 132, 2, vec![], part(4, &edit));
        let mut steps = Steps::default();
        assert_eq!(steps.read(&path, "/r"), Some(true));
        assert_eq!(steps.read(&path, "/r"), Some(false));
        let shown = steps.entries();
        assert_eq!(shown[..3].iter().map(|e| e.row.clone()).collect::<Vec<_>>(), [Row::User("fix it".into()), Row::Thinking("hm".into()), Row::Reply("Fixing.".into())]);
        assert_eq!((shown.len(), shown[0].at), (5, Some(1000)));
        assert!(matches!(&shown[3].row, Row::Step(s) if s.status == Status::Running && s.subject == "a.rs"));

        let line = |text: &str, mark| part(3, &[part(1, text.as_bytes()), int(2, mark)].concat());
        let file: Vec<u8> = [line("1", 3), line("2", 3), line("3", 3), line("4", 3), line("x", 3), line("old", 2), line("new", 1)].concat();
        add(2, 132, 3, part(140, &part(2, &part(6, &part(2, &part(3, &part(3, &file)))))), part(4, &edit));
        let output = part(3, &part(10, &part(3, &[int(3, 2), part(4, b"no rule")].concat())));
        add(3, 132, 3, part(140, &part(2, &output)), part(4, &run));
        add(4, 132, 7, part(31, &part(2, b"denied")), part(4, &call("u", "update_steps", json!({"toolSummary": "Plan"}))));
        add(5, 17, 3, part(24, &part(3, b"out of quota")), vec![]);
        steps.read(&path, "/r").unwrap();
        let shown = steps.entries();
        assert_eq!(shown.len(), 7);
        let Row::Step(edited) = &shown[3].row else { panic!() };
        assert_eq!((edited.status, edited.counts(), edited.diff.len()), (Status::Ok, (1, 1), 5));
        assert_eq!(edited.diff[3].number.zip(edited.diff[4].number), Some((6, 6)));
        assert!(matches!(&shown[4].row, Row::Step(s) if s.status == Status::Failed && s.output == "no rule" && s.subject == "make"));
        assert!(matches!(&shown[5].row, Row::Step(s) if s.verb == "Update steps" && s.subject == "Plan" && s.output == "denied"));
        assert_eq!(shown[6].row, Row::Reply("Antigravity stopped: out of quota".into()));

        // Rewound to the start and gone on differently, past where it was.
        for index in 0..8 {
            add(index, 14, 3, part(19, &part(2, format!("again {index}").as_bytes())), vec![]);
        }
        steps.read(&path, "/r").unwrap();
        let shown = steps.entries();
        assert_eq!((shown.len(), shown[0].row.clone()), (8, Row::User("again 0".into())));
    }
}
