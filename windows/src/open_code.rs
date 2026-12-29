//! OpenCode's and Kilo's database, as the Mac app's `OpenCodeRecords.swift`. OpenCode 2 has tables of
//! its own in the same file, moved every older conversation there and no longer writes the first ones,
//! which Kilo still uses. In them a message's parts are rows, except in a conversation that was moved,
//! whose messages hold theirs.

use crate::changes::diff::count_lines;
use crate::conversations::{named, resumed, same_folder, Conversation, Running};
use crate::lines::Change;
use crate::records::{database, open, rows};
use crate::usage::{count, Turn};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::HashSet;
use std::path::Path;

/// The newest parts the Chat view shows.
const MOST_PARTS: usize = 3_000;

/// The conversation named on the command line, or the newest this run started in its folder.
pub fn find(agent: &str, home: &Path, running: &Running, taken: &HashSet<String>) -> Option<Conversation> {
    let path = database(agent, home);
    let db = open(&path)?;
    let start = running.start.saturating_sub(2) as i64 * 1000;
    let name = named(running).unwrap_or_default();
    let read = |table: &str| {
        let sql = format!("SELECT id, directory, time_created, time_updated FROM {table} WHERE parent_id IS NULL AND (time_updated >= ?1 OR id = ?2) ORDER BY time_updated DESC LIMIT 200");
        rows(&db, &sql, (start, name), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))
    };
    let all = read("session_v2").or_else(|| read("session"))?;
    let mine: Vec<_> = all.into_iter().filter(|(id, folder, _)| same_folder(folder, &running.cwd) && !taken.contains(id)).collect();
    let own = mine.iter().filter(|(_, _, created)| *created >= start && running.started((*created / 1000) as u64)).max_by_key(|(_, _, created)| *created);
    let named = mine.iter().find(|(id, _, _)| id == name);
    let latest = mine.first().filter(|_| resumed(running) && !name.starts_with("ses_"));
    own.or(named).or(latest).map(|(id, _, _)| Conversation { id: id.clone(), path })
}

/// `family`: the conversation bound first and its subagents'.
fn family(sessions: &str) -> String {
    format!("WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT s.id FROM {sessions} s JOIN family f ON s.parent_id = f.id) ")
}

/// The replies in a conversation and its subagents'.
pub fn turns(database: &Path, session: &str) -> Option<Vec<Turn>> {
    let db = open(database)?;
    let read = |sessions: &str, messages: &str, role: &str| {
        let sql = family(sessions) + &format!("SELECT id, data FROM {messages} WHERE session_id IN (SELECT id FROM family) AND {role} = 'assistant' ORDER BY time_created, id");
        rows(&db, &sql, [session], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
    };
    let all = read("session_v2", "session_message", "type").or_else(|| read("session", "message", "json_extract(data, '$.role')"))?;
    Some(all.into_iter().filter_map(|(id, data)| turn(id, &serde_json::from_str(&data).ok()?)).collect())
}

fn turn(id: String, message: &Value) -> Option<Turn> {
    let tokens = &message["tokens"];
    let (input, mut output) = (count(tokens, "input"), count(tokens, "output"));
    let (read, write) = (count(&tokens["cache"], "read"), count(&tokens["cache"], "write"));
    // Older versions count the reasoning in the output, and then the total has no room for it.
    if tokens["total"].as_u64() != Some(input + output + read + write) {
        output += count(tokens, "reasoning");
    }
    let usd = message["cost"].as_f64().filter(|c| *c > 0.0);
    let model = message["modelID"].as_str().or(message["model"]["id"].as_str()).unwrap_or_default();
    (input + output + read + write > 0 || usd.is_some())
        .then(|| Turn { id, model: model.into(), counts: [input, output, read, write, 0], usd, ..Turn::default() })
}

/// An edit's ID, when it was last written, and what it changed.
pub type Edit = (String, i64, Change);

/// Lines an edit added or removed: one number, or one for each file.
fn changed(count: &str) -> String {
    format!("COALESCE(json_extract(data, '$.state.metadata.filediff.{count}'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.{count}'), \
             json_extract(e.value, '$.filediff.{count}'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'), \
             json_extract(data, '$.state.metadata.results'), '[]')) e), 0)")
}

/// The edits in a conversation and its subagents' written since `since` (milliseconds). A new
/// file's says nothing but its text.
pub fn edits(database: &Path, session: &str, since: i64) -> Option<Vec<Edit>> {
    let db = open(database)?;
    let read = |sessions: &str, parts: &str| {
        let tool = "COALESCE(json_extract(data, '$.tool'), json_extract(data, '$.name'))";
        let sql = family(sessions) + &format!(
            "SELECT id, time_updated, {}, {}, \
             CASE WHEN {tool} = 'write' AND json_extract(data, '$.state.metadata.filediff') IS NULL THEN json_extract(data, '$.state.input.content') END \
             FROM ({parts}) WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?2 \
             AND json_extract(data, '$.type') = 'tool' AND json_extract(data, '$.state.status') = 'completed' \
             AND {tool} IN ('edit', 'multiedit', 'write', 'apply_patch', 'patch')", changed("additions"), changed("deletions"));
        rows(&db, &sql, (session, since), |r| {
            let written = r.get::<_, Option<String>>(4)?.map(|text| (count_lines(text.as_bytes()) as u64, 0));
            Ok((r.get(0)?, r.get(1)?, written.unwrap_or((r.get::<_, u32>(2)?.into(), r.get::<_, u32>(3)?.into()))))
        })
    };
    read("session_v2", "SELECT message_id || '-' || ordinal AS id, session_id, time_updated, data FROM session_part WHERE type = 'tool' \
                        UNION ALL SELECT m.id || '-' || c.key, m.session_id, m.time_updated, c.value \
                        FROM session_message m, json_each(m.data, '$.content') c WHERE m.type = 'assistant'")
        .or_else(|| read("session", "SELECT id, session_id, time_updated, data FROM part"))
}

/// A piece of a message, for the Chat view.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Part {
    pub message: String,
    pub role: String,
    /// Milliseconds.
    pub created: i64,
    /// Why the message failed, "" when it didn't.
    pub error: String,
    pub data: String,
}

/// The newest parts of one conversation (not its subagents'), oldest first.
pub fn parts(database: &Path, session: &str) -> Option<Vec<Part>> {
    let db = open(database)?;
    let mut parts = parts_v2(&db, session).or_else(|| {
        read_parts(&db, session, &format!(
            "SELECT m.id, json_extract(m.data, '$.role'), m.time_created, {ERROR}, p.data FROM message m LEFT JOIN part p ON p.message_id = m.id \
             WHERE m.session_id = ?1 ORDER BY m.time_created DESC, m.id DESC, p.id DESC LIMIT ?2"))
    })?;
    parts.reverse();
    Some(parts)
}

const ERROR: &str = "COALESCE(json_extract(m.data, '$.error.data.message'), json_extract(m.data, '$.error.message'), json_extract(m.data, '$.error.name'))";

fn parts_v2(db: &Connection, session: &str) -> Option<Vec<Part>> {
    // What you said has no parts, and a reply can fail before it has any.
    read_parts(db, session, &format!(
        "SELECT m.id, m.type, m.time_created, {ERROR}, p.data, m.seq AS seq, p.ordinal AS part \
         FROM session_message m JOIN session_part p ON p.message_id = m.id WHERE m.session_id = ?1 AND m.type = 'assistant' \
         UNION ALL SELECT m.id, m.type, m.time_created, {ERROR}, c.value, m.seq, c.key \
         FROM session_message m, json_each(m.data, '$.content') c WHERE m.session_id = ?1 AND m.type = 'assistant' \
         UNION ALL SELECT m.id, m.type, m.time_created, {ERROR}, \
         CASE m.type WHEN 'user' THEN json_object('type', 'text', 'text', json_extract(m.data, '$.text')) END, m.seq, -1 \
         FROM session_message m WHERE m.session_id = ?1 AND (m.type = 'user' OR json_extract(m.data, '$.error') IS NOT NULL) \
         ORDER BY seq DESC, part DESC LIMIT ?2"))
}

fn read_parts(db: &Connection, session: &str, sql: &str) -> Option<Vec<Part>> {
    let text = |value: Option<String>| value.unwrap_or_default();
    rows(db, sql, (session, MOST_PARTS as i64), |r| {
        Ok(Part { message: r.get(0)?, role: text(r.get(1)?), created: r.get(2)?, error: text(r.get(3)?), data: text(r.get(4)?) })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The tables of OpenCode 2.6.7, with the first version's beside them as it leaves them.
    #[test]
    fn reads_open_code_2s_own_tables() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".local/share/opencode/opencode.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE session (id TEXT, parent_id TEXT, directory TEXT, time_created INT, time_updated INT);
            CREATE TABLE session_v2 (id TEXT, parent_id TEXT, directory TEXT, time_created INT, time_updated INT);
            CREATE TABLE session_message (id TEXT, session_id TEXT, type TEXT, seq INT, time_created INT, time_updated INT, data TEXT);
            CREATE TABLE session_part (message_id TEXT, session_id TEXT, ordinal INT, type TEXT, time_updated INT, data TEXT);
            INSERT INTO session VALUES ('stale', NULL, '/r', 500000, 990000);
            INSERT INTO session_v2 VALUES ('a', NULL, '/r', 500000, 600000);").unwrap();
        let say = |id: &str, kind: &str, seq: i64, data: Value| db.execute("INSERT INTO session_message VALUES (?1, 'a', ?2, ?3, 9000, 20, ?4)", (id, kind, seq, data.to_string())).unwrap();
        let edit = json!({"type": "tool", "name": "edit", "state": {"status": "completed", "input": {"path": "/r/a"}, "metadata": {"files": [{"additions": 3, "deletions": 1}]}}});
        say("m1", "user", 1, json!({"text": "Fix it"}));
        say("m2", "assistant", 2, json!({"model": {"id": "gemini-4-neon"}, "cost": 0.5, "tokens": {"input": 100, "output": 20, "reasoning": 7, "cache": {"read": 40, "write": 0}}}));
        say("m3", "assistant", 3, json!({"content": [edit]}));
        say("m4", "assistant", 4, json!({"error": {"type": "auth", "message": "Signed out"}}));
        say("m5", "idle", 5, json!({}));
        for (at, data) in [json!({"type": "text", "text": "Done"}), edit.clone()].iter().enumerate() {
            db.execute("INSERT INTO session_part VALUES ('m2', 'a', ?1, ?2, 10, ?3)", (at as i64, data["type"].as_str(), data.to_string())).unwrap();
        }
        let running = Running { argv: vec!["opencode".into()], cwd: "/r".into(), start: 400, ..Running::default() };
        let found = find("opencode", home.path(), &running, &HashSet::new()).unwrap();
        assert_eq!(found.id, "a");
        let turns = turns(&path, "a").unwrap();
        assert_eq!((turns.len(), turns[0].model.as_str(), turns[0].counts), (1, "gemini-4-neon", [100, 27, 40, 0, 0]));
        let changes: Vec<_> = edits(&path, "a", 0).unwrap().into_iter().map(|(id, _, change)| (id, change)).collect();
        assert_eq!(changes, [("m2-1".to_string(), (3, 1)), ("m3-0".to_string(), (3, 1))]);
        let parts = parts(&path, "a").unwrap();
        assert_eq!(parts.iter().map(|p| p.message.as_str()).collect::<Vec<_>>(), ["m1", "m2", "m2", "m3", "m4"]);
        assert_eq!((parts[0].role.as_str(), parts[4].error.as_str(), parts[4].data.as_str()), ("user", "Signed out", ""));
    }
}
