//! The databases OpenCode, Kilo Code and Antigravity keep their conversations in, read for a tab's
//! model, tokens and cost, the same as the Mac app's `AgentRecords`, `AgentTally` and `AgyUsage`.
//! Only this computer's own: SQLite can't follow a WSL distribution's while its agent writes.

use crate::conversations::{resumed, same_folder, Conversation, Running};
use crate::usage::{count, Turn};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

fn open(path: &Path) -> Option<Connection> {
    let beside = |end: &str| PathBuf::from(format!("{}{end}", path.display())).exists();
    // Once its agent has quit there's no log to follow, and SQLite needs telling that nothing will change.
    let live = beside("-wal") && beside("-shm");
    let text = path.to_str()?.replace('\\', "/").replace('%', "%25").replace('?', "%3f").replace('#', "%23");
    let slash = if text.starts_with('/') { "" } else { "/" };
    let uri = format!("file:{slash}{text}?{}", if live { "mode=ro" } else { "immutable=1" });
    let db = Connection::open_with_flags(uri, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_URI).ok()?;
    db.busy_timeout(Duration::from_millis(200)).ok()?;
    Some(db)
}

fn rows<T>(db: &Connection, sql: &str, bind: impl rusqlite::Params, read: impl FnMut(&Row) -> rusqlite::Result<T>) -> Option<Vec<T>> {
    let mut statement = db.prepare(sql).ok()?;
    let found = statement.query_map(bind, read).ok()?.collect::<Result<Vec<T>, _>>().ok();
    found
}

// MARK: OpenCode and Kilo

pub fn database(agent: &str, home: &Path) -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".local").join("share"));
    data.join(agent).join(format!("{agent}.db"))
}

/// The conversation named on the command line, or the newest this run started in its folder.
pub fn open_code(agent: &str, home: &Path, running: &Running, taken: &HashSet<String>) -> Option<Conversation> {
    let path = database(agent, home);
    let sql = "SELECT id, directory, time_created, time_updated FROM session WHERE parent_id IS NULL AND time_updated >= ?1 ORDER BY time_updated DESC LIMIT 200";
    let start = running.start.saturating_sub(2) as i64 * 1000;
    let all = rows(&open(&path)?, sql, [start], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
    let mine: Vec<_> = all.into_iter().filter(|(id, folder, _)| same_folder(folder, &running.cwd) && !taken.contains(id)).collect();
    let own = mine.iter().filter(|(_, _, created)| *created >= start && running.started((*created / 1000) as u64)).max_by_key(|(_, _, created)| *created);
    let named = mine.iter().find(|(id, _, _)| running.argv.iter().any(|a| a == id));
    let latest = mine.first().filter(|_| resumed(running));
    own.or(named).or(latest).map(|(id, _, _)| Conversation { id: id.clone(), path })
}

/// The replies in a conversation and its subagents'.
pub fn open_code_turns(database: &Path, session: &str) -> Option<Vec<Turn>> {
    let sql = "WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT s.id FROM session s JOIN family f ON s.parent_id = f.id) \
               SELECT id, data FROM message WHERE session_id IN (SELECT id FROM family) AND json_extract(data, '$.role') = 'assistant' ORDER BY time_created, id";
    let all = rows(&open(database)?, sql, [session], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Some(all.into_iter().filter_map(|(id, data)| open_code_turn(id, &serde_json::from_str(&data).ok()?)).collect())
}

fn open_code_turn(id: String, message: &Value) -> Option<Turn> {
    let tokens = &message["tokens"];
    let (input, mut output) = (count(tokens, "input"), count(tokens, "output"));
    let (read, write) = (count(&tokens["cache"], "read"), count(&tokens["cache"], "write"));
    // Older versions count the reasoning in the output, and then the total has no room for it.
    if tokens["total"].as_u64() != Some(input + output + read + write) {
        output += count(tokens, "reasoning");
    }
    let usd = message["cost"].as_f64().filter(|c| *c > 0.0);
    (input + output + read + write > 0 || usd.is_some())
        .then(|| Turn { id, model: message["modelID"].as_str().unwrap_or_default().into(), counts: [input, output, read, write, 0], usd, ..Turn::default() })
}

// MARK: Antigravity

/// The newest conversation this run started in its folder: a database each.
pub fn antigravity(home: &Path, running: &Running, taken: &HashSet<String>) -> Option<Conversation> {
    let folder = home.join(".gemini").join("antigravity-cli").join("conversations");
    let since = UNIX_EPOCH + Duration::from_secs(running.start.saturating_sub(2));
    let again = resumed(running);
    let mut files: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "db")).filter_map(|path| {
        let meta = std::fs::metadata(&path).ok()?;
        let log = std::fs::metadata(format!("{}-wal", path.display())).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        let changed = meta.modified().ok()?.max(log);
        let id = path.file_stem()?.to_str()?.to_string();
        let fits = changed >= since && meta.created().is_ok_and(|c| if c < since { again } else { running.started(c.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())) }) && !taken.contains(&id);
        fits.then_some((changed, id, path))
    }).collect();
    files.sort_by_key(|(changed, _, _)| std::cmp::Reverse(*changed));
    files.into_iter().find(|(_, _, path)| is_in(path, &running.cwd)).map(|(_, id, path)| Conversation { id, path })
}

/// Its metadata names the folder as a `file://` URL.
fn is_in(database: &Path, cwd: &str) -> bool {
    let blob = open(database).and_then(|db| rows(&db, "SELECT data FROM trajectory_metadata_blob LIMIT 1", [], |r| r.get::<_, Vec<u8>>(0))).and_then(|r| r.into_iter().next());
    let Some(blob) = blob else { return false };
    let text = String::from_utf8_lossy(&blob);
    text.split("file://").skip(1).any(|rest| {
        // Up to the next field, which starts with a control byte, or 0x7A (z) for field 15.
        let url: String = rest.chars().take_while(|c| *c >= ' ' && *c != '\u{fffd}').collect();
        let url = url.replace("%3A", ":").replace("%3a", ":").replace("%20", " ");
        let path = if url.as_bytes().get(2) == Some(&b':') { &url[1..] } else { &url };
        same_folder(path, cwd) || path.strip_suffix('z').is_some_and(|p| same_folder(p, cwd))
    })
}

/// One turn per model call. In field 1 of each, 19 is the model and 4 its token counts (2 input,
/// 3 output with thinking, 5 cache reads).
pub fn antigravity_turns(database: &Path) -> Option<Vec<Turn>> {
    let all = rows(&open(database)?, "SELECT idx, data FROM gen_metadata ORDER BY idx", [], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
    Some(all.into_iter().filter_map(|(index, data)| {
        let Some(Field::Bytes(call)) = field(&data, 1) else { return None };
        let Some(Field::Bytes(counts)) = field(call, 4) else { return None };
        let number = |at| match field(counts, at) { Some(Field::Int(n)) => n, _ => 0 };
        let model = match field(call, 19) { Some(Field::Bytes(name)) => String::from_utf8_lossy(name).into_owned(), _ => String::new() };
        Some(Turn { id: index.to_string(), model, counts: [number(2), number(3), number(5), 0, 0], ..Turn::default() })
    }).collect())
}

enum Field<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}

fn varint(data: &mut &[u8]) -> Option<u64> {
    let mut value = 0u64;
    for shift in (0..64).step_by(7) {
        let (byte, rest) = data.split_first()?;
        *data = rest;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
    }
    None
}

/// The last field numbered `wanted` in a protobuf message.
fn field(mut data: &[u8], wanted: u64) -> Option<Field<'_>> {
    let mut found = None;
    while !data.is_empty() {
        let key = varint(&mut data)?;
        let value = match key & 7 {
            0 => Field::Int(varint(&mut data)?),
            kind @ (1 | 2 | 5) => {
                let length = match kind { 1 => 8, 5 => 4, _ => usize::try_from(varint(&mut data)?).ok()? };
                let (bytes, rest) = data.split_at_checked(length)?;
                data = rest;
                Field::Bytes(bytes)
            }
            _ => return None,
        };
        if key >> 3 == wanted {
            found = Some(value);
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn running(argv: &[&str], cwd: &str, start: u64) -> Running {
        Running { argv: argv.iter().map(|s| s.to_string()).collect(), cwd: cwd.into(), start, ..Running::default() }
    }

    #[test]
    fn reads_open_codes_conversation_and_its_subagents() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join(".local/share/opencode/opencode.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE session (id TEXT, parent_id TEXT, directory TEXT, time_created INT, time_updated INT);
            CREATE TABLE message (id TEXT, session_id TEXT, time_created INT, data TEXT);
            INSERT INTO session VALUES ('old', NULL, '/r', 1000, 900000), ('a', NULL, '/r', 500000, 600000), ('sub', 'a', '/r', 510000, 700000), ('b', NULL, '/other', 500000, 800000);").unwrap();
        let say = |id: &str, session: &str, data: Value| db.execute("INSERT INTO message VALUES (?1, ?2, 1, ?3)", [id, session, &data.to_string()]).unwrap();
        say("1", "a", json!({"role": "user"}));
        say("2", "a", json!({"role": "assistant", "modelID": "kimi-k2.6", "cost": 0.5, "tokens": {"total": 110, "input": 100, "output": 10, "reasoning": 0, "cache": {"read": 0, "write": 0}}}));
        say("3", "sub", json!({"role": "assistant", "modelID": "claude-opus-5", "cost": 0, "tokens": {"total": 1300, "input": 1000, "output": 100, "reasoning": 200, "cache": {"read": 0, "write": 0}}}));
        say("4", "old", json!({"role": "assistant", "modelID": "x", "cost": 9, "tokens": {}}));
        let none = HashSet::new();
        let found = open_code("opencode", home.path(), &running(&["opencode"], "/r", 400), &none).unwrap();
        assert_eq!(found.id, "a");
        assert_eq!(open_code("opencode", home.path(), &running(&["opencode"], "/r", 400), &HashSet::from(["a".into()])), None);
        assert_eq!(open_code("opencode", home.path(), &running(&["opencode", "-c"], "/r", 800), &none).unwrap().id, "old");
        let turns = open_code_turns(&found.path, "a").unwrap();
        assert_eq!(turns.iter().map(|t| (t.counts[0], t.counts[1], t.usd)).collect::<Vec<_>>(), [(100, 10, Some(0.5)), (1000, 300, None)]);
    }

    #[test]
    fn reads_antigravitys_calls() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(".gemini/antigravity-cli/conversations");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("c1.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("CREATE TABLE gen_metadata (idx INT, data BLOB); CREATE TABLE trajectory_metadata_blob (data BLOB);").unwrap();
        let part = |key: u8, body: &[u8]| [&[key, body.len() as u8][..], body].concat();
        // 19 << 3 | 2 = 154, two bytes as a varint.
        let model = [&[0x9a, 0x01, 13][..], b"gemini-4-neon"].concat();
        let call = part(0x0a, &[part(0x22, &[0x10, 0xe8, 0x07, 0x18, 5, 0x28, 7]), model].concat());
        db.execute("INSERT INTO gen_metadata VALUES (0, ?1), (1, x'0A00')", [&call]).unwrap();
        db.execute("INSERT INTO trajectory_metadata_blob VALUES (?1)", [part(0x0a, b"file:///w/repo")]).unwrap();
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let none = HashSet::new();
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w/repo", now - 5), &none).unwrap().id, "c1");
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w", now - 5), &none), None);
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w/repo", now + 60), &none), None);
        let turns = antigravity_turns(&path).unwrap();
        assert_eq!((turns.len(), turns[0].model.as_str(), turns[0].counts), (1, "gemini-4-neon", [1000, 5, 7, 0, 0]));
    }
}
