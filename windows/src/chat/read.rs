//! Follows a conversation file as the agent appends to it.

use super::{agy, claude, codex, grok, open_code, pi, tools, Entry, Row, Status, Step};
use crate::usage::{stamp, Stamp};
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
    /// OpenCode: the conversation, and its database as last read.
    conversation: String,
    stamp: Stamp,
    pi_nodes: HashMap<String, Value>,
    pi_leaf: Option<String>,
}

impl Feed {
    /// Reads what's new. `path` is Claude's, Codex's or Pi's file, Grok's session folder or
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
                    "pi" | "omp" => self.pi_entry(value),
                    _ => grok::line(self, &value),
                }
            }
        }
        self.version += 1;
        Some(())
    }

    /// OpenCode changes a message's parts as they go on, so its latest are read again each time.
    pub fn read_open_code(&mut self, database: &Path, conversation: &str, cwd: &str) -> Option<()> {
        let now = stamp(database);
        if self.path == database && self.conversation == conversation && self.stamp == now {
            return Some(());
        }
        let entries = open_code::entries(&crate::open_code::parts(database, conversation)?, cwd);
        *self = Feed { path: database.into(), conversation: conversation.into(), stamp: now, version: self.version + 1, entries, ..Feed::default() };
        Some(())
    }

    /// Pi keeps branches in one file. Rebuild only when the next entry
    /// continues a different branch, preserving open calls on its ancestors.
    fn pi_entry(&mut self, entry: Value) {
        let Some(id) = entry["id"].as_str().filter(|_| entry["type"] != "session") else {
            return pi::line(self, &entry);
        };
        if self.pi_nodes.contains_key(id) {
            return;
        }
        if let Some(parent) = entry.get("parentId").filter(|p| p.as_str() != self.pi_leaf.as_deref()) {
            let nodes = std::mem::take(&mut self.pi_nodes);
            let mut branch = Vec::new();
            let mut seen = std::collections::HashSet::new();
            let mut next = parent.as_str();
            while let Some(key) = next.filter(|key| seen.insert(*key)) {
                let Some(node) = nodes.get(key) else { break };
                branch.push(node);
                next = node["parentId"].as_str();
            }
            self.entries.clear();
            self.open.clear();
            for node in branch.into_iter().rev() {
                pi::line(self, node);
            }
            self.pi_nodes = nodes;
        }
        pi::line(self, &entry);
        self.pi_leaf = Some(id.into());
        self.pi_nodes.insert(id.into(), entry);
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
