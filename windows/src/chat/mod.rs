//! An agent's conversation as a chat: your messages, its replies, and what it did in between.
//! `read` follows the agent's conversation file; `fold` groups it into turns as the Mac app does
//! (`Sources/AgTermCore/Chat/ChatTurns.swift`).

mod agy;
mod builtins;
pub mod claude;
pub mod commands;
pub mod controls;
pub mod files;
pub mod codex;
pub mod grok;
mod open_code;
mod pi;
pub mod read;
pub mod tools;

use crate::changes::diff::{Kind, Line};

/// Agents whose conversations can be shown.
pub const AGENTS: [&str; 7] = ["claude", "codex", "grok", "agy", "pi", "omp", "opencode"];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Running,
    Ok,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    Read,
    Edit,
    Run,
    Agent,
    #[default]
    Tool,
}

/// One tool call.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Step {
    pub action: Action,
    /// "Read", "Grep", "Edit", a tool's name.
    pub verb: String,
    /// The file, pattern or command.
    pub subject: String,
    pub status: Status,
    pub output: String,
    pub diff: Vec<Line>,
}

impl Step {
    pub fn counts(&self) -> (usize, usize) {
        let count = |kind| self.diff.iter().filter(|l| l.kind == kind).count();
        (count(Kind::Added), count(Kind::Removed))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    User(String),
    Reply(String),
    Thinking(String),
    Step(Step),
    Interrupted,
}

/// A row and when it was written, in Unix seconds.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub row: Row,
    pub at: Option<i64>,
}

/// What the view draws, top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Row(Row),
    /// Everything a finished turn did before its answer.
    Worked { steps: Vec<Row>, seconds: Option<i64> },
    /// The files a finished turn changed, once each.
    Changed(Vec<Step>),
}

/// `live`: the last turn is still going, so its steps stay in view.
pub fn fold(entries: &[Entry], live: bool) -> Vec<Block> {
    let starts: Vec<usize> = (0..entries.len()).filter(|i| *i == 0 || matches!(entries[*i].row, Row::User(_))).collect();
    let mut blocks = Vec::new();
    for (n, start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(entries.len());
        let turn = &entries[*start..end];
        if live && end == entries.len() {
            blocks.extend(turn.iter().map(|e| Block::Row(e.row.clone())));
        } else {
            blocks.extend(finished(turn));
        }
    }
    blocks
}

fn finished(turn: &[Entry]) -> Vec<Block> {
    let message = usize::from(matches!(turn.first().map(|e| &e.row), Some(Row::User(_))));
    let (head, body) = turn.split_at(message);
    // The last reply is the answer; the ones before it are said between steps.
    let answer = body.iter().rposition(|e| matches!(e.row, Row::Reply(_)));
    let is_step = |(i, e): &(usize, &Entry)| Some(*i) != answer && e.row != Row::Interrupted;
    let steps: Vec<Row> = body.iter().enumerate().filter(is_step).map(|(_, e)| e.row.clone()).collect();
    if steps.is_empty() {
        return turn.iter().map(|e| Block::Row(e.row.clone())).collect();
    }
    let last = answer.map_or(body.last(), |i| body.get(i));
    let seconds = turn[0].at.zip(last.and_then(|e| e.at)).map(|(a, b)| b - a).filter(|s| *s >= 0);
    let changed = changed(&steps);
    let mut blocks: Vec<Block> = head.iter().map(|e| Block::Row(e.row.clone())).collect();
    blocks.push(Block::Worked { steps, seconds });
    blocks.extend(answer.map(|i| Block::Row(body[i].row.clone())));
    if body.iter().any(|e| e.row == Row::Interrupted) {
        blocks.push(Block::Row(Row::Interrupted));
    }
    if !changed.is_empty() {
        blocks.push(Block::Changed(changed));
    }
    blocks
}

fn changed(steps: &[Row]) -> Vec<Step> {
    let mut files: Vec<Step> = Vec::new();
    for row in steps {
        let Row::Step(step) = row else { continue };
        if step.action != Action::Edit || step.status == Status::Failed || step.diff.is_empty() {
            continue;
        }
        match files.iter_mut().find(|f| f.subject == step.subject) {
            Some(file) => file.diff.extend(step.diff.iter().cloned()),
            None => files.push(step.clone()),
        }
    }
    files
}

/// "read 3 · edited 2 · ran 4 · 1 failed".
pub fn summary(steps: &[Row]) -> String {
    let done: Vec<&Step> = steps.iter().filter_map(|r| if let Row::Step(s) = r { Some(s) } else { None }).collect();
    let count = |action| done.iter().filter(|s| s.action == action).count();
    let plural = |n: usize, one: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") };
    let failed = done.iter().filter(|s| s.status == Status::Failed).count();
    let parts = [
        (usize::from(steps.iter().any(|r| matches!(r, Row::Thinking(_)))), "thought".to_string()),
        (count(Action::Read), format!("read {}", count(Action::Read))),
        (count(Action::Edit), format!("edited {}", count(Action::Edit))),
        (count(Action::Run), format!("ran {}", count(Action::Run))),
        (count(Action::Agent), plural(count(Action::Agent), "agent")),
        (count(Action::Tool), plural(count(Action::Tool), "tool")),
        (failed, format!("{failed} failed")),
    ];
    parts.into_iter().filter(|(n, _)| *n > 0).map(|(_, text)| text).collect::<Vec<_>>().join(" · ")
}

/// "1m 12s".
pub fn duration(seconds: i64) -> String {
    match seconds {
        s if s < 60 => format!("{s}s"),
        s if s < 3600 => format!("{}m {}s", s / 60, s % 60),
        s => format!("{}h {}m", s / 3600, s % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(action: Action, subject: &str) -> Row {
        let diff = if action == Action::Edit { vec![Line { kind: Kind::Added, text: "x".into(), number: None }] } else { vec![] };
        Row::Step(Step { action, subject: subject.into(), status: Status::Ok, diff, ..Step::default() })
    }

    #[test]
    fn folds_finished_turns_and_keeps_the_live_one_open() {
        let rows = [Row::User("a".into()), Row::Thinking("".into()), Row::Reply("looking".into()), step(Action::Read, "f"), step(Action::Edit, "f"), step(Action::Edit, "f"),
                    Row::Reply("done".into()), Row::User("b".into()), step(Action::Run, "ls")];
        let entries: Vec<Entry> = rows.into_iter().enumerate().map(|(i, row)| Entry { row, at: Some(i as i64 * 20) }).collect();
        let blocks = fold(&entries, true);
        assert_eq!(blocks.len(), 6);
        let Block::Worked { steps, seconds } = &blocks[1] else { panic!("{blocks:?}") };
        assert_eq!((steps.len(), *seconds, summary(steps).as_str()), (5, Some(120), "thought · read 1 · edited 2"));
        assert_eq!(blocks[2], Block::Row(Row::Reply("done".into())));
        assert!(matches!(&blocks[3], Block::Changed(files) if files.len() == 1 && files[0].counts() == (2, 0)));
        assert_eq!(blocks[5], Block::Row(step(Action::Run, "ls")));
        assert!(matches!(fold(&entries, false)[5], Block::Worked { .. }));
        assert_eq!(duration(72), "1m 12s");
    }
}
