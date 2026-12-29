//! Claude Code's record of a running session (`~/.claude/sessions/<pid>.json`): its id, which
//! consult needs to copy the conversation, and whether it's in a turn. From ProcInfo.swift.

use std::path::Path;

/// `(sessionId, busy)`; busy is None on versions that don't write `status`.
pub fn parse_session(data: &[u8]) -> Option<(String, Option<bool>)> {
    let record: serde_json::Value = serde_json::from_slice(data).ok()?;
    let id = record.get("sessionId")?.as_str()?;
    let valid = (8..=64).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !valid {
        return None;
    }
    let busy = match record.get("status").and_then(|s| s.as_str()) {
        Some("busy") => Some(true),
        // "shell": the turn has ended and only its background shells run.
        Some("idle" | "shell") => Some(false),
        _ => None,
    };
    Some((id.to_string(), busy))
}

/// The session of the first of `pids` that has one.
pub fn session_for(home: &Path, pids: &[u32]) -> Option<(String, Option<bool>)> {
    pids.iter().find_map(|pid| {
        let data = std::fs::read(home.join(".claude").join("sessions").join(format!("{pid}.json"))).ok()?;
        parse_session(&data)
    })
}

/// Whether Claude has written conversation `id` yet (`.claude/projects/<folder>/<id>.jsonl`). A session
/// with no messages has a record but no transcript, and consult can't copy it ("No conversation found").
pub fn transcript_exists(home: &Path, id: &str) -> bool {
    transcript(home, id).is_some()
}

pub fn transcript(home: &Path, id: &str) -> Option<std::path::PathBuf> {
    let file = format!("{id}.jsonl");
    std::fs::read_dir(home.join(".claude").join("projects")).ok()?.flatten().map(|d| d.path().join(&file)).find(|p| p.is_file())
}

pub fn home() -> std::path::PathBuf {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(Into::into).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_session_records() {
        assert_eq!(parse_session(br#"{"sessionId":"0f3c9a1e-aaaa","status":"idle"}"#), Some(("0f3c9a1e-aaaa".into(), Some(false))));
        assert_eq!(parse_session(br#"{"sessionId":"0f3c9a1e-aaaa","status":"shell"}"#), Some(("0f3c9a1e-aaaa".into(), Some(false))), "a background shell isn't a turn");
        assert_eq!(parse_session(br#"{"sessionId":"short"}"#), None);
        assert_eq!(parse_session(br#"{"sessionId":"../../etc/passwd"}"#), None);
        assert_eq!(parse_session(b""), None);
    }

    #[test]
    fn a_conversation_counts_once_its_transcript_exists() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!transcript_exists(dir.path(), "12345678-abcd"));
        std::fs::create_dir_all(dir.path().join(".claude/projects/C--Users-neels")).unwrap();
        assert!(!transcript_exists(dir.path(), "12345678-abcd"));
        std::fs::write(dir.path().join(".claude/projects/C--Users-neels/12345678-abcd.jsonl"), b"{}").unwrap();
        assert!(transcript_exists(dir.path(), "12345678-abcd"));
    }

    #[test]
    fn reads_the_file_for_a_pid() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".claude/sessions")).unwrap();
        std::fs::write(dir.path().join(".claude/sessions/42.json"), br#"{"sessionId":"12345678-abcd"}"#).unwrap();
        assert_eq!(session_for(dir.path(), &[7, 42]).map(|s| s.0), Some("12345678-abcd".into()));
    }
}
