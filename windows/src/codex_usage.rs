//! Which tokens each line of a Codex rollout adds, the same as the Mac's `CodexTranscript`:
//! repeated and restarted running totals, history copied into forks, and the newer records that
//! name each request (`token_usage_record`).

use crate::usage::{count, Turn};
use serde_json::Value;
use std::collections::HashSet;

/// Tokens as Codex counts them: input (cached included), output, cached, cache write.
type Counts = [u64; 4];

fn counts(v: &Value) -> Counts {
    [count(v, "input_tokens"), count(v, "output_tokens"), count(v, "cached_input_tokens").max(count(v, "cache_read_input_tokens")), count(v, "cache_write_input_tokens")]
}

/// Tokens a line adds, and whether they're known to be one request's, which its price depends on.
pub struct Added {
    /// The same wherever the request is written, as in a copy of the conversation.
    pub id: String,
    pub counts: Counts,
    pub one_request: bool,
    turn: String,
    native: bool,
}

#[derive(Default)]
pub struct Counter {
    id: Option<String>,
    /// A fork's rows before this time or ordinal are its parent's.
    created: Option<i64>,
    first_own: Option<u64>,
    turn: String,
    total: Counts,
    seen: Vec<Counts>,
    responses: HashSet<String>,
    /// Turns with a record per request: their running totals say the same again.
    recorded: HashSet<String>,
    first_record: Option<i64>,
    /// The turn each kept request is from, and whether a record named it.
    origins: Vec<(String, bool)>,
}

impl Counter {
    /// The rollout's own header, which comes first; a fork's copies of older ones follow.
    pub fn header(&mut self, payload: &Value) {
        if self.id.is_some() {
            return;
        }
        let text = |key: &str| payload[key].as_str().filter(|s| !s.is_empty());
        self.id = Some(text("id").or(text("session_id")).unwrap_or_default().into());
        let fork = text("forked_from_id").or(text("forkedFromId")).is_some();
        self.created = text("timestamp").filter(|_| fork).and_then(crate::iso::parse);
        self.first_own = payload["subagent_history_start_ordinal"].as_u64().or_else(|| payload["forked_from_ordinal_exclusive"].as_u64().filter(|_| fork));
    }

    pub fn turn(&mut self, payload: &Value) {
        self.turn = payload["turn_id"].as_str().unwrap_or_default().into();
    }

    pub fn is_copied(&self, line: &Value, at: i64) -> bool {
        match (line["ordinal"].as_u64(), self.first_own) {
            (Some(ordinal), Some(own)) => ordinal < own,
            _ => self.created.is_some_and(|created| at != 0 && at < created),
        }
    }

    /// A `token_usage_record`: one request, billed to the thread it names.
    pub fn record(&mut self, payload: &Value, at: i64) -> Option<Added> {
        let response = payload["response_id"].as_str().filter(|r| !r.is_empty())?;
        if payload["thread_id"].as_str() != self.id.as_deref() || !self.responses.insert(response.into()) {
            return None;
        }
        let turn = payload["turn_id"].as_str().unwrap_or_default().to_string();
        self.recorded.insert(turn.clone());
        self.first_record = Some(self.first_record.map_or(at, |first| first.min(at)));
        let counts = counts(&payload["usage"]);
        (counts != [0; 4]).then_some(Added { id: response.into(), counts, one_request: true, turn, native: true })
    }

    /// A `token_count`: the conversation's running total, and usually its last request.
    pub fn total(&mut self, line: &Value, at: i64) -> Option<Added> {
        let info = &line["payload"]["info"];
        let last = info["last_token_usage"].is_object().then(|| counts(&info["last_token_usage"]));
        let added = if info["total_token_usage"].is_object() { self.grow(counts(&info["total_token_usage"]), last)? } else { self.add(last?) };
        // A fork starts from its parent's total without paying for it again.
        if added == [0; 4] || self.is_copied(line, at) {
            return None;
        }
        Some(Added { id: format!("{at} {:?}", self.total), counts: added, one_request: last == Some(added), turn: self.turn.clone(), native: false })
    }

    fn add(&mut self, last: Counts) -> Counts {
        self.total = std::array::from_fn(|i| self.total[i] + last[i]);
        last
    }

    fn grow(&mut self, total: Counts, last: Option<Counts>) -> Option<Counts> {
        if total == [0; 4] {
            (self.total, self.seen) = (total, Vec::new());
            return None;
        }
        if self.seen.contains(&total) {
            return None;
        }
        let before = std::mem::replace(&mut self.total, total);
        self.seen.push(total);
        if self.seen.len() > 64 {
            self.seen.remove(0);
        }
        // It starts over when Codex compacts or resumes: then the last request is what's new.
        if (0..3).any(|i| total[i] < before[i]) {
            return last;
        }
        let growth: Counts = std::array::from_fn(|i| total[i].saturating_sub(before[i]));
        Some(last.map_or(growth, |last| std::array::from_fn(|i| last[i].min(growth[i]))))
    }

    /// Notes where the request that was just kept came from.
    pub fn keep(&mut self, added: &Added) {
        self.origins.push((added.turn.clone(), added.native));
    }

    /// The requests that count, of `turns`, which has one for each `keep`.
    pub fn billed<'a>(&'a self, turns: &'a [Turn]) -> impl Iterator<Item = &'a Turn> {
        turns.iter().zip(&self.origins).filter(|(turn, (from, native))| {
            *native || !(self.recorded.contains(from) || (from.is_empty() && self.first_record.is_some_and(|first| turn.at >= first)))
        }).map(|(turn, _)| turn)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Meter;
    use serde_json::json;

    fn tokens(input: u64, output: u64) -> Value {
        json!({"input_tokens": input, "output_tokens": output})
    }

    fn row(at: &str, total: Value, last: Value) -> Value {
        json!({"timestamp": at, "type": "event_msg", "payload": {"type": "token_count", "info": {"total_token_usage": total, "last_token_usage": last}}})
    }

    fn turn(id: &str) -> Value {
        json!({"type": "turn_context", "payload": {"model": "gpt-6-sol", "turn_id": id}})
    }

    fn read(lines: &[Value]) -> crate::usage::Usage {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("r.jsonl");
        std::fs::write(&path, lines.iter().map(|l| format!("{l}\n")).collect::<String>()).unwrap();
        Meter::default().read("codex", &path).unwrap()
    }

    const T: &str = "2026-12-22T10:00:00Z";

    #[test]
    fn requests_reported_together_are_not_one_long_prompt() {
        let usage = read(&[turn("t"), row(T, tokens(320_000, 0), Value::Null)]);
        assert_eq!((usage.tokens, usage.cost, usage.partial), (320_000, 0.0, true));
        let usage = read(&[turn("t"), row(T, tokens(160_000, 0), tokens(160_000, 0)), row(T, tokens(320_000, 0), tokens(160_000, 0))]);
        assert!((usage.cost - 0.64).abs() < 1e-9 && !usage.partial, "{usage:?}");
    }

    #[test]
    fn a_fork_does_not_pay_for_its_parents_requests() {
        let header = json!({"type": "session_meta", "payload": {"id": "b", "forked_from_id": "a", "timestamp": "2026-12-22T12:00:00Z"}});
        let parent = json!({"type": "session_meta", "payload": {"id": "a", "timestamp": T}});
        let usage = read(&[header, parent, turn("t"), row(T, tokens(1000, 10), tokens(1000, 10)), row("2026-12-22T12:01:00Z", tokens(1500, 20), tokens(500, 10))]);
        assert_eq!(usage.tokens, 510);
    }

    #[test]
    fn a_request_with_its_own_record_counts_once() {
        let record = |thread: &str, response: &str| json!({"timestamp": T, "type": "token_usage_record", "payload": {"thread_id": thread, "turn_id": "t", "response_id": response, "usage": tokens(1000, 10)}});
        let header = json!({"type": "session_meta", "payload": {"id": "a", "timestamp": T}});
        let mirror = row(T, tokens(1000, 10), tokens(1000, 10));
        let usage = read(&[header, turn("t"), mirror, record("a", "1"), record("a", "1"), record("another", "2"), turn("u"), row(T, tokens(3000, 30), tokens(2000, 20))]);
        assert_eq!(usage.tokens, 1010 + 2020);
    }
}
