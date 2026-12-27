//! The databases OpenCode, Kilo Code and Antigravity keep their conversations in, read for a tab's
//! model, tokens and cost, the same as the Mac app's `AgentRecords`, `AgentTally` and `AgyUsage`.
//! SQLite can't follow a WSL distribution's while its agent writes, so those are read from a copy.

use crate::changes::diff::count_lines;
use crate::conversations::{named, resumed, same_folder, Conversation, Running};
use crate::lines::{self, Change};
use crate::usage::{count, stamp, Stamp, Turn};
use rusqlite::{Connection, OpenFlags, Row};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

/// Larger ones in WSL aren't copied; their tabs show no cost.
const LARGEST_COPY: u64 = 256 * 1024 * 1024;

const COPY_NAME: &str = "agterm-records-";

type About = (Option<u64>, Vec<u8>);

thread_local! {
    /// Antigravity's conversations.
    static ABOUT: RefCell<HashMap<PathBuf, About>> = RefCell::default();
    /// The latest copy of each WSL database, and its original's stamp then. One thread reads them.
    static COPIES: RefCell<Option<HashMap<PathBuf, (Stamp, tempfile::TempDir)>>> = const { RefCell::new(None) };
}

fn in_wsl(path: &Path) -> bool {
    let text = path.to_string_lossy();
    text.starts_with(r"\\wsl.localhost\") || text.starts_with(r"\\wsl$\")
}

fn open(path: &Path) -> Option<Connection> {
    if in_wsl(path) { open_copy(path) } else { open_here(path) }
}

/// Copies the database and its log, unless the last copy still matches. None when its agent wrote
/// meanwhile, as the two parts might not belong together.
fn open_copy(path: &Path) -> Option<Connection> {
    COPIES.with_borrow_mut(|copies| copy(path, copies))
}

fn copy(path: &Path, copies: &mut Option<HashMap<PathBuf, (Stamp, tempfile::TempDir)>>) -> Option<Connection> {
    let copies = copies.get_or_insert_with(|| {
        clear_old_copies();
        HashMap::new()
    });
    let now = stamp(path);
    if copies.get(path).is_none_or(|(then, _)| *then != now) {
        if now.iter().flatten().map(|(size, _)| size).sum::<u64>() > LARGEST_COPY {
            return None;
        }
        let folder = tempfile::Builder::new().prefix(COPY_NAME).tempdir().ok()?;
        std::fs::copy(path, folder.path().join("copy.db")).ok()?;
        if now[1].is_some() {
            std::fs::copy(format!("{}-wal", path.display()), folder.path().join("copy.db-wal")).ok()?;
        }
        if stamp(path) != now {
            return None;
        }
        copies.insert(path.into(), (now, folder));
    }
    // SQLite makes the copy's log index itself, so it has to be able to write.
    Connection::open_with_flags(copies.get(path)?.1.path().join("copy.db"), OpenFlags::SQLITE_OPEN_READ_WRITE).ok()
}

/// Those a run that was cut short left behind; another agterm may be using newer ones.
fn clear_old_copies() {
    for entry in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        let old = entry.metadata().and_then(|m| m.modified()).is_ok_and(|at| at.elapsed().is_ok_and(|e| e > Duration::from_secs(86400)));
        if old && entry.file_name().to_string_lossy().starts_with(COPY_NAME) {
            _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Deletes the copies of databases no open tab is in.
pub fn keep_copies(open: &[PathBuf]) {
    COPIES.with_borrow_mut(|copies| {
        if let Some(copies) = copies {
            copies.retain(|path, _| open.contains(path));
        }
    });
}

fn open_here(path: &Path) -> Option<Connection> {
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
    let data = std::env::var_os("XDG_DATA_HOME").filter(|_| !in_wsl(home)).map(PathBuf::from).unwrap_or_else(|| home.join(".local").join("share"));
    data.join(agent).join(format!("{agent}.db"))
}

/// The conversation named on the command line, or the newest this run started in its folder.
pub fn open_code(agent: &str, home: &Path, running: &Running, taken: &HashSet<String>) -> Option<Conversation> {
    let path = database(agent, home);
    let sql = "SELECT id, directory, time_created, time_updated FROM session WHERE parent_id IS NULL AND (time_updated >= ?1 OR id = ?2) ORDER BY time_updated DESC LIMIT 200";
    let start = running.start.saturating_sub(2) as i64 * 1000;
    let name = named(running).unwrap_or_default();
    let all = rows(&open(&path)?, sql, (start, name), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
    let mine: Vec<_> = all.into_iter().filter(|(id, folder, _)| same_folder(folder, &running.cwd) && !taken.contains(id)).collect();
    let own = mine.iter().filter(|(_, _, created)| *created >= start && running.started((*created / 1000) as u64)).max_by_key(|(_, _, created)| *created);
    let named = mine.iter().find(|(id, _, _)| id == name);
    let latest = mine.first().filter(|_| resumed(running) && !name.starts_with("ses_"));
    own.or(named).or(latest).map(|(id, _, _)| Conversation { id: id.clone(), path })
}

/// The replies in a conversation and its subagents'.
pub fn open_code_turns(database: &Path, session: &str) -> Option<Vec<Turn>> {
    let sql = "WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT s.id FROM session s JOIN family f ON s.parent_id = f.id) \
               SELECT id, data FROM message WHERE session_id IN (SELECT id FROM family) AND json_extract(data, '$.role') = 'assistant' ORDER BY time_created, id";
    let all = rows(&open(database)?, sql, [session], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    Some(all.into_iter().filter_map(|(id, data)| open_code_turn(id, &serde_json::from_str(&data).ok()?)).collect())
}

/// An edit's ID, when it was last written, and what it changed.
pub type Edit = (String, i64, Change);

/// The edits in a conversation and its subagents' written since `since` (milliseconds). A new
/// file's says nothing but its text.
pub fn open_code_edits(database: &Path, session: &str, since: i64) -> Option<Vec<Edit>> {
    let sql = "WITH RECURSIVE family(id) AS (SELECT ?1 UNION SELECT s.id FROM session s JOIN family f ON s.parent_id = f.id) \
               SELECT id, time_updated, \
               COALESCE(json_extract(data, '$.state.metadata.filediff.additions'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.additions'), json_extract(e.value, '$.filediff.additions'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'), json_extract(data, '$.state.metadata.results'), '[]')) e), 0), \
               COALESCE(json_extract(data, '$.state.metadata.filediff.deletions'), 0) + COALESCE((SELECT SUM(COALESCE(json_extract(e.value, '$.deletions'), json_extract(e.value, '$.filediff.deletions'))) FROM json_each(COALESCE(json_extract(data, '$.state.metadata.files'), json_extract(data, '$.state.metadata.results'), '[]')) e), 0), \
               CASE WHEN json_extract(data, '$.tool') = 'write' AND json_extract(data, '$.state.metadata.filediff') IS NULL THEN json_extract(data, '$.state.input.content') END \
               FROM part WHERE session_id IN (SELECT id FROM family) AND time_updated >= ?2 \
               AND json_extract(data, '$.type') = 'tool' AND json_extract(data, '$.state.status') = 'completed' \
               AND json_extract(data, '$.tool') IN ('edit', 'multiedit', 'write', 'apply_patch', 'patch')";
    rows(&open(database)?, sql, (session, since), |r| {
        let written = r.get::<_, Option<String>>(4)?.map(|text| (count_lines(text.as_bytes()) as u64, 0));
        Ok((r.get(0)?, r.get(1)?, written.unwrap_or((r.get::<_, u32>(2)?.into(), r.get::<_, u32>(3)?.into()))))
    })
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
    // Told which one: it's that, even before anything is said in it.
    let told = named(running).map(|id| (id.to_string(), folder.join(format!("{id}.db"))));
    if let Some((id, path)) = told.filter(|(id, path)| !id.contains(['/', '\\']) && !taken.contains(id) && path.is_file()) {
        return Some(Conversation { id, path });
    }
    let since = UNIX_EPOCH + Duration::from_secs(running.start.saturating_sub(2));
    let again = resumed(running);
    let mut files: Vec<_> = std::fs::read_dir(folder).ok()?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "db")).filter_map(|path| {
        let meta = std::fs::metadata(&path).ok()?;
        let log = std::fs::metadata(format!("{}-wal", path.display())).and_then(|m| m.modified()).unwrap_or(UNIX_EPOCH);
        let changed = meta.modified().ok()?.max(log);
        let id = path.file_stem()?.to_str()?.to_string();
        if changed < since || taken.contains(&id) {
            return None;
        }
        // Linux's files don't say when they were made, but the first step does.
        let created = if in_wsl(&path) { about(&path)?.0? } else { meta.created().ok()?.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) };
        let fits = if created < running.start.saturating_sub(2) { again } else { running.started(created) };
        fits.then_some((changed, id, path))
    }).collect();
    files.sort_by_key(|(changed, _, _)| std::cmp::Reverse(*changed));
    files.into_iter().find(|(_, _, path)| about(path).is_some_and(|(_, blob)| is_in(&blob, &running.cwd))).map(|(_, id, path)| Conversation { id, path })
}

/// When a conversation started and what it says about its folder. Neither changes, so it's read once.
fn about(database: &Path) -> Option<About> {
    if let Some(known) = ABOUT.with_borrow(|all| all.get(database).cloned()) {
        return Some(known);
    }
    let blob = rows(&open(database)?, "SELECT data FROM trajectory_metadata_blob LIMIT 1", [], |r| r.get::<_, Vec<u8>>(0))?.into_iter().next()?;
    let known = (first_step(database), blob);
    if known.0.is_some() {
        ABOUT.with_borrow_mut(|all| all.insert(database.into(), known.clone()));
    }
    Some(known)
}

/// Seconds since the epoch.
fn first_step(database: &Path) -> Option<u64> {
    let step = rows(&open(database)?, "SELECT step_payload FROM steps ORDER BY idx LIMIT 1", [], |r| r.get::<_, Vec<u8>>(0))?.into_iter().next()?;
    match field(nested(&step, &[5, 1])?, 1) { Some(Field::Int(seconds)) => Some(seconds), _ => None }
}

/// Its metadata names the folder as a `file://` URL.
fn is_in(blob: &[u8], cwd: &str) -> bool {
    let text = String::from_utf8_lossy(blob);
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

pub struct AntigravityStep {
    pub index: i64,
    pub kind: i64,
    pub status: i64,
    pub payload: Vec<u8>,
}

impl AntigravityStep {
    pub fn is_settled(&self) -> bool {
        is_settled(self.status)
    }
}

/// Done, cleared, canceled, failed or interrupted: it won't change any more.
fn is_settled(status: i64) -> bool {
    matches!(status, 3..=7 | 12)
}

pub fn antigravity_steps(database: &Path, from: i64) -> Option<Vec<AntigravityStep>> {
    let sql = "SELECT idx, step_type, status, step_payload FROM steps WHERE idx >= ?1 ORDER BY idx";
    rows(&open(database)?, sql, [from], |r| Ok(AntigravityStep { index: r.get(0)?, kind: r.get(1)?, status: r.get(2)?, payload: r.get::<_, Option<Vec<u8>>>(3)?.unwrap_or_default() }))
}

/// The steps from `from` on: each one's number, whether it can still change, and the lines it
/// changed. An edit records the file with every line marked (1 added, 2 removed, 3 unchanged).
pub fn antigravity_edits(database: &Path, from: i64) -> Option<Vec<(i64, bool, Change)>> {
    // Messages (14) and replies (15) can be long, and change no files.
    let sql = "SELECT idx, status, CASE WHEN step_type IN (14, 15) OR status != 3 THEN x'' ELSE step_payload END FROM steps WHERE idx >= ?1 ORDER BY idx";
    let all = rows(&open(database)?, sql, [from], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, Vec<u8>>(2)?)))?;
    Some(all.into_iter().map(|(index, status, step)| (index, !is_settled(status), edited(&step).unwrap_or_default())).collect())
}

pub(crate) fn nested<'a>(data: &'a [u8], path: &[u64]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, at| match field(data, *at) { Some(Field::Bytes(inner)) => Some(inner), _ => None })
}

fn edited(step: &[u8]) -> Option<Change> {
    let Some(file) = nested(step, &[140, 2, 6, 2]) else { return asked(nested(step, &[5, 4])?) };
    let mut change = (0, 0);
    for line in parts(file, 3).iter().flat_map(|p| parts(p, 3)).flat_map(|p| parts(p, 3)) {
        match field(line, 2) {
            Some(Field::Int(1)) => change.0 += 1,
            Some(Field::Int(2)) => change.1 += 1,
            _ => {}
        }
    }
    Some(change)
}

/// Older versions record no diff, only what the edit asked for.
fn asked(call: &[u8]) -> Option<Change> {
    let name = nested(call, &[2])?;
    let args: Value = serde_json::from_slice(nested(call, &[3])?).ok()?;
    let text = |keys: [&str; 2]| lines::count(keys.iter().map(|k| &args[*k]).find(|v| v.is_string()).unwrap_or(&Value::Null));
    match name {
        b"edit_file" | b"replace_file_content" => Some((text(["Replacement", "ReplacementContent"]), text(["Target", "TargetContent"]))),
        b"write_file" | b"write_to_file" => Some((text(["Content", "CodeContent"]), 0)),
        b"multi_replace_file_content" => {
            let chunks = args["ReplacementChunks"].as_array()?;
            Some(lines::sum(chunks.iter().map(|c| (lines::count(&c["ReplacementContent"]), lines::count(&c["TargetContent"])))))
        }
        _ => None,
    }
}

pub(crate) enum Field<'a> {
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

/// Every field in a protobuf message, with its number; None when it isn't one.
pub(crate) fn fields(mut data: &[u8]) -> Option<Vec<(u64, Field<'_>)>> {
    let mut found = Vec::new();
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
        found.push((key >> 3, value));
    }
    Some(found)
}

/// The last field numbered `wanted`.
pub(crate) fn field(data: &[u8], wanted: u64) -> Option<Field<'_>> {
    fields(data)?.into_iter().rev().find(|(number, _)| *number == wanted).map(|(_, value)| value)
}

/// Every message in the field numbered `wanted`.
pub(crate) fn parts(data: &[u8], wanted: u64) -> Vec<&[u8]> {
    fields(data).unwrap_or_default().into_iter().filter(|(number, _)| *number == wanted)
        .filter_map(|(_, value)| match value { Field::Bytes(bytes) => Some(bytes), Field::Int(_) => None }).collect()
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
            CREATE TABLE part (id TEXT, session_id TEXT, time_updated INT, data TEXT);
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
        assert_eq!(open_code("opencode", home.path(), &running(&["opencode", "-s", "ses_quiet"], "/r", 800), &none), None);
        db.execute("INSERT INTO session VALUES ('ses_quiet', NULL, '/r', 1000, 2000)", []).unwrap();
        assert_eq!(open_code("opencode", home.path(), &running(&["opencode", "-s", "ses_quiet"], "/r", 800), &none).unwrap().id, "ses_quiet");
        assert_eq!(open_code("opencode", home.path(), &running(&["opencode", "-c"], "/r", 800), &none).unwrap().id, "old");
        let turns = open_code_turns(&found.path, "a").unwrap();
        assert_eq!(turns.iter().map(|t| (t.counts[0], t.counts[1], t.usd)).collect::<Vec<_>>(), [(100, 10, Some(0.5)), (1000, 300, None)]);

        let edit = |id: &str, session: &str, at: i64, tool: &str, status: &str, metadata: Value| {
            let data = json!({"type": "tool", "tool": tool, "state": {"status": status, "input": {"content": "one\ntwo\n"}, "metadata": metadata}}).to_string();
            db.execute("INSERT INTO part VALUES (?1, ?2, ?3, ?4)", (id, session, at, data)).unwrap();
        };
        let counts = json!({"additions": 3, "deletions": 1});
        edit("p1", "a", 10, "edit", "completed", json!({"filediff": counts}));
        edit("p2", "a", 20, "edit", "error", json!({"filediff": counts}));
        edit("p3", "sub", 30, "apply_patch", "completed", json!({"files": [counts, {"additions": 4, "deletions": 0}]}));
        edit("p4", "a", 40, "multiedit", "completed", json!({"results": [{"filediff": counts}]}));
        edit("p5", "a", 50, "write", "completed", json!({"exists": false}));
        edit("p6", "a", 60, "read", "completed", json!({}));
        edit("p7", "b", 60, "edit", "completed", json!({"filediff": counts}));
        let edits = |since| open_code_edits(&found.path, "a", since).unwrap().into_iter().map(|(id, _, change)| (id, change)).collect::<HashMap<_, _>>();
        assert_eq!(edits(0), HashMap::from([("p1", (3, 1)), ("p3", (7, 1)), ("p4", (3, 1)), ("p5", (2, 0))].map(|(id, c)| (id.to_string(), c))));
        assert_eq!(edits(40).len(), 2);

        let mut meter = crate::usage::Meter::default();
        db.execute_batch("ALTER TABLE part RENAME TO aside").unwrap();
        assert_eq!(meter.stored("opencode", &found.path, "a").unwrap().lines, None, "git counts instead");
        db.execute_batch("ALTER TABLE aside RENAME TO part").unwrap();
        assert_eq!(meter.stored("opencode", &found.path, "a").unwrap().lines, Some((15, 3)));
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
        // An edit's result: a line kept, one removed and two added.
        let line = |mark: u8| part(0x1a, &[0x0a, 1, b'x', 0x10, mark]);
        let file = part(0x1a, &part(0x1a, &[line(3), line(2), line(1), line(1)].concat()));
        let result = part(0x12, &part(0x32, &part(0x12, &file)));
        let edit = [part(0x2a, &part(0x0a, &[0x08, 77])), [&[0xe2, 0x08, result.len() as u8][..], &result].concat()].concat();
        let write = part(0x2a, &part(0x22, &[part(0x12, b"write_to_file"), part(0x1a, br#"{"CodeContent":"1\n2\n3"}"#)].concat()));
        db.execute_batch("CREATE TABLE steps (idx INT, step_type INT, status INT, step_payload BLOB);").unwrap();
        db.execute("INSERT INTO steps VALUES (0, 132, 3, ?1), (1, 132, 7, ?1), (2, 132, 3, ?2), (3, 132, 2, ?1), (4, 132, 3, ?1)", [&edit, &write]).unwrap();
        let now = std::time::SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let none = HashSet::new();
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w/repo", now - 5), &none).unwrap().id, "c1");
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w", now - 5), &none), None);
        assert_eq!(antigravity(home.path(), &running(&["agy"], "/w/repo", now + 60), &none), None);
        let turns = antigravity_turns(&path).unwrap();
        assert_eq!((turns.len(), turns[0].model.as_str(), turns[0].counts), (1, "gemini-4-neon", [1000, 5, 7, 0, 0]));
        assert_eq!(antigravity_edits(&path, 0).unwrap(), [(0, false, (2, 1)), (1, false, (0, 0)), (2, false, (3, 0)), (3, true, (0, 0)), (4, false, (2, 1))]);
        assert_eq!(first_step(&path), Some(77));
        let mut meter = crate::usage::Meter::default();
        assert_eq!(meter.stored("agy", &path, "c1").unwrap().lines, Some((7, 2)));
        db.execute("UPDATE steps SET status = 3 WHERE idx = 3", []).unwrap();
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(UNIX_EPOCH).unwrap();
        assert_eq!(meter.stored("agy", &path, "c1").unwrap().lines, Some((9, 3)), "the step that was still running");
    }

    /// WSL's are read from a copy, with what's still in the log.
    #[test]
    fn copies_a_database_with_its_log() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("a.db");
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE t (n INT); INSERT INTO t VALUES (1);").unwrap();
        let total = |path: &Path| rows(&open_copy(path).unwrap(), "SELECT sum(n) FROM t", [], |r| r.get::<_, i64>(0)).unwrap()[0];
        assert_eq!(total(&path), 1);
        db.execute("INSERT INTO t VALUES (2)", []).unwrap();
        assert_eq!(total(&path), 3);
        let copy = COPIES.with_borrow(|c| c.as_ref().unwrap()[&path].1.path().to_path_buf());
        assert!(copy.join("copy.db").exists());
        keep_copies(&[]);
        assert!(!copy.exists());
    }
}
