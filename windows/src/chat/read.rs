//! Follows a conversation file as the agent appends to it.

use super::{agy, claude, codex, grok, tools, Entry, Row, Status, Step};
use serde_json::Value;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// A longer conversation is shown from here back: its start would only slow the view down.
const MAX_BYTES: u64 = 24 * 1024 * 1024;

/// A conversation, as far as it was read.
#[derive(Default)]
pub struct Feed {
    path: PathBuf,
    offset: u64,
    half: Vec<u8>,
    pub entries: Vec<Entry>,
    /// Grows with every change to `entries`.
    pub version: u64,
    /// The start was left out.
    pub cut: bool,
    pub(super) cwd: String,
    /// Tool calls waiting for their results: the call's id and its entries.
    open: HashMap<String, Vec<usize>>,
    steps: agy::Steps,
}

impl Feed {
    /// Reads what's new. `path` is Claude's or Codex's file, Grok's session folder or
    /// Antigravity's database.
    pub fn read(&mut self, agent: &str, path: &Path, cwd: &str) -> Option<()> {
        if agent == "agy" {
            if path != self.path {
                *self = Feed { path: path.into(), version: self.version + 1, ..Feed::default() };
            }
            if self.steps.read(path, cwd)? {
                self.entries = self.steps.entries();
                self.version += 1;
            }
            return Some(());
        }
        let path = if agent == "grok" { path.join("chat_history.jsonl") } else { path.to_path_buf() };
        let mut file = std::fs::File::open(&path).ok()?;
        let length = file.metadata().ok()?.len();
        if path != self.path || length < self.offset {
            let start = length.saturating_sub(MAX_BYTES);
            *self = Feed { path, offset: start, cut: start > 0, cwd: cwd.into(), version: self.version + 1, ..Feed::default() };
            // Lands inside a line: the rest of it doesn't parse and is skipped.
        }
        if length == self.offset {
            return Some(());
        }
        file.seek(SeekFrom::Start(self.offset)).ok()?;
        let mut bytes = std::mem::take(&mut self.half);
        self.offset += file.take(length - self.offset).read_to_end(&mut bytes).ok()? as u64;
        let whole = bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.half = bytes.split_off(whole);
        for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            if let Ok(value) = serde_json::from_slice::<Value>(line) {
                match agent {
                    "claude" => claude::line(self, &value),
                    "codex" => codex::line(self, &value),
                    _ => grok::line(self, &value),
                }
            }
        }
        self.version += 1;
        Some(())
    }

    pub(super) fn push(&mut self, row: Row, at: Option<i64>) {
        self.entries.push(Entry { row, at });
    }

    pub(super) fn start(&mut self, id: &str, step: Step, at: Option<i64>) {
        self.open.entry(id.into()).or_default().push(self.entries.len());
        self.push(Row::Step(step), at);
    }

    pub(super) fn is_open(&self, id: &str) -> bool {
        self.open.contains_key(id)
    }

    /// Finishes the call `id`; `change` may correct its steps from what the agent recorded.
    pub(super) fn finish(&mut self, id: &str, output: &str, failed: bool, change: impl Fn(&mut Step)) {
        for index in self.open.remove(id).unwrap_or_default() {
            if let Some(Entry { row: Row::Step(step), .. }) = self.entries.get_mut(index) {
                tools::finish(step, tools::cut(output), failed);
                change(step);
            }
        }
    }

    /// The turn was stopped or ended: nothing is still running.
    pub(super) fn end_turn(&mut self, status: Status) {
        for index in std::mem::take(&mut self.open).into_values().flatten() {
            if let Some(Entry { row: Row::Step(step), .. }) = self.entries.get_mut(index) {
                step.status = status;
            }
        }
    }
}
