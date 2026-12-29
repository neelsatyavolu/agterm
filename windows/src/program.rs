//! What the program in a terminal says it's doing, over the Program Status Protocol (OSC 7501,
//! <https://www.superlogical.com/rex/docs/build/program-status>). The Mac's `ProgramStatus`
//! (Sources/AgTermCore/ProgramStatus.swift) is the same thing. The terminal library doesn't know
//! the sequence, so `Scanner` picks it out of the output.

use base64::alphabet::STANDARD;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use base64::Engine;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// The answer to a program asking whether this terminal supports the protocol.
pub const QUERY_REPLY: &str = "\x1b]7501;?:states=idle,working,done,blocked,error:kinds=permission,question,auth\x1b\\";
/// Antigravity says it needs a sign-in for a few seconds each time it starts, while it checks.
const SIGN_IN_DELAY: Duration = Duration::from_secs(5);
const MAX_BODY: usize = 4096;
const MAX_RECORDS: usize = 256;
const BASE64: GeneralPurpose = GeneralPurpose::new(&STANDARD, GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent).with_decode_allow_trailing_bits(true));

/// Finds `ESC ] 7501 ; … BEL` (or `ESC \`) in output that arrives in pieces.
#[derive(Default)]
pub struct Scanner {
    /// The sequence so far, from its ESC; empty between sequences.
    held: Vec<u8>,
}

const START: &[u8] = b"\x1b]7501;";

impl Scanner {
    pub fn feed(&mut self, bytes: &[u8], mut found: impl FnMut(&[u8])) {
        let mut rest = bytes;
        while !rest.is_empty() {
            if self.held.is_empty() {
                let Some(at) = rest.iter().position(|b| *b == 0x1b) else { return };
                self.held.push(0x1b);
                rest = &rest[at + 1..];
                continue;
            }
            let byte = rest[0];
            if self.held.len() < START.len() {
                if byte == START[self.held.len()] {
                    self.held.push(byte);
                    rest = &rest[1..];
                } else {
                    // Another sequence. This byte can start the next one.
                    self.held.clear();
                }
                continue;
            }
            rest = &rest[1..];
            let after_esc = self.held.len() > START.len() && self.held.last() == Some(&0x1b);
            match byte {
                0x07 => self.end(self.held.len(), &mut found),
                b'\\' if after_esc => self.end(self.held.len() - 1, &mut found),
                // Cut off by another sequence.
                _ if after_esc => {
                    self.held.clear();
                    self.held.push(0x1b);
                    if byte == START[1] { self.held.push(byte) } else { self.held.clear() }
                }
                _ if self.held.len() > START.len() + MAX_BODY => self.held.clear(),
                _ => self.held.push(byte),
            }
        }
    }

    fn end(&mut self, len: usize, found: &mut impl FnMut(&[u8])) {
        found(&self.held[START.len()..len]);
        self.held.clear();
    }
}

pub fn is_query(body: &[u8]) -> bool {
    body == b"?"
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Idle,
    Working,
    Done,
    Blocked,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub state: State,
    kind: Option<String>,
    app: Option<String>,
    pub title: Option<String>,
    pub message: Option<String>,
    since: Instant,
    updated: Instant,
    order: u64,
}

#[derive(Clone, Debug, Default)]
pub struct ProgramStatus {
    records: HashMap<String, Record>,
    updates: u64,
    /// The conversation's name: a report mid-turn without one keeps the last.
    title: Option<String>,
    /// The folder the shell says it's in (`profiles::FOLLOW_FOLDER`).
    folder: Option<String>,
}

const STATES: [(&str, State); 5] = [("idle", State::Idle), ("working", State::Working), ("done", State::Done), ("blocked", State::Blocked), ("error", State::Error)];

fn segment_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"_.+-".contains(&b)
}

fn is_segment(text: &str) -> bool {
    (1..=32).contains(&text.len()) && text.bytes().all(segment_byte)
}

fn is_id(id: &str) -> bool {
    id.len() <= 128 && id.split('/').count() <= 8 && id.split('/').all(is_segment)
}

/// One line of text; None when it isn't. Characters that flip or hide text are dropped.
fn text(encoded: Option<&&str>, limit: usize) -> Result<Option<String>, ()> {
    let Some(encoded) = encoded else { return Ok(None) };
    if encoded.len() > limit {
        return Err(());
    }
    let text = String::from_utf8(BASE64.decode(encoded).map_err(|_| ())?).map_err(|_| ())?;
    if text.chars().any(char::is_control) {
        return Err(());
    }
    let hidden = |c: char| matches!(c, '\u{ad}' | '\u{200b}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{e0000}'..='\u{e007f}');
    let shown = text.chars().filter(|c| !hidden(*c)).collect::<String>().trim().to_string();
    Ok(Some(shown).filter(|t| !t.is_empty()))
}

/// `C:\…` or `/…`, not `\\server\share`, `//server/share` or a relative path.
fn is_local(path: &str) -> bool {
    let bytes = path.as_bytes();
    let on_drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'\\' | b'/');
    on_drive || (path.starts_with('/') && !path.starts_with("//") && !path.starts_with("/\\"))
}

impl ProgramStatus {
    /// Takes in a report (what follows `7501;`). False when it's malformed and nothing changed.
    pub fn apply(&mut self, body: &[u8], now: Instant) -> bool {
        self.take(body, now).is_some()
    }

    fn take(&mut self, body: &[u8], now: Instant) -> Option<()> {
        let body = std::str::from_utf8(body).ok().filter(|b| b.len() <= MAX_BODY)?;
        if let Some(encoded) = body.strip_prefix("folder=") {
            // Anything printed can say this, so never a network share, which Windows would sign in to.
            self.folder = text(Some(&encoded), MAX_BODY).ok()?.filter(|f| is_local(f));
            return Some(());
        }
        let mut pairs: HashMap<&str, &str> = HashMap::new();
        for (key, value) in body.split(':').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.trim(), v.trim())) {
            if key.len() > 16 {
                return None;
            }
            if !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase()) && value.bytes().all(|b| segment_byte(b) || b",/=".contains(&b)) {
                pairs.insert(key, value);
            }
        }
        let state = *pairs.get("state")?;
        let id = pairs.get("id").copied();
        if id.is_some_and(|id| !is_id(id)) {
            return None;
        }
        let id = id.unwrap_or_default().to_string();
        if state == "clear" {
            let beneath = format!("{id}/");
            self.records.retain(|k, _| !id.is_empty() && *k != id && !k.starts_with(&beneath));
        } else {
            let state = STATES.iter().find(|(name, _)| *name == state)?.1;
            let kind = pairs.get("kind").filter(|k| state == State::Blocked && ["permission", "question", "auth"].contains(k)).map(|k| k.to_string());
            let (message, title) = (text(pairs.get("msg"), 2732).ok()?, text(pairs.get("title"), 256).ok()?);
            let app = pairs.get("app").filter(|a| is_segment(a)).map(|a| a.to_string());
            // Antigravity says it's blocked for as long as a plan it wrote hasn't been reviewed, but
            // its turn is over and it takes your next message like any other time.
            let unreviewed_plan = app.as_deref() == Some("antigravity") && kind.as_deref() == Some("permission") && message.as_deref() == Some("Approve plan");
            let (state, kind) = if unreviewed_plan { (State::Done, None) } else { (state, kind) };
            let since = self.records.get(&id).filter(|r| r.state == state && r.kind == kind).map_or(now, |r| r.since);
            self.updates += 1;
            self.records.insert(id, Record { state, kind, app, title, message, since, updated: now, order: self.updates });
            if self.records.len() > MAX_RECORDS {
                let oldest = self.records.iter().min_by_key(|(_, r)| r.order).map(|(k, _)| k.clone());
                oldest.map(|k| self.records.remove(&k));
            }
        }
        match self.records.get("").and_then(|r| r.title.clone()) {
            Some(title) => self.title = Some(title),
            None if self.busy() != Some(true) => self.title = None,
            None => {}
        }
        Some(())
    }

    /// What it waits on you for, the longest wait first.
    pub fn waiting(&self, now: Instant) -> Option<&Record> {
        let counts = |r: &&Record| r.state == State::Blocked && (r.kind.as_deref() != Some("auth") || now.saturating_duration_since(r.since) >= SIGN_IN_DELAY);
        self.records.values().filter(counts).min_by_key(|r| r.since)
    }

    /// Whether something is running; None when no program has said.
    pub fn busy(&self) -> Option<bool> {
        let said = self.records.contains_key("") || self.records.values().any(|r| r.state != State::Blocked);
        said.then(|| self.records.values().any(|r| r.state == State::Working))
    }

    /// The shell has the terminal back, so whatever reported before `then` is gone.
    pub fn forget(&mut self, then: Instant) {
        self.records.retain(|_, r| r.updated > then);
        if self.records.is_empty() {
            self.title = None;
        }
    }

    /// Its agent has gone: only what the shell said still holds.
    pub fn agent_ended(&mut self) {
        *self = ProgramStatus { folder: self.folder.take(), ..Default::default() };
    }

    pub fn folder(&self) -> Option<&str> {
        self.folder.as_deref()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The reports that give a window connecting now these records: programs only report changes.
    pub fn replay(&self) -> Vec<u8> {
        let mut records: Vec<_> = self.records.iter().collect();
        records.sort_by_key(|(_, r)| r.order);
        let mut out = String::from("\x1b]7501;state=clear\x1b\\");
        if let Some(folder) = &self.folder {
            out += &format!("\x1b]7501;folder={}\x1b\\", base64::engine::general_purpose::STANDARD.encode(folder));
        }
        for (id, r) in records {
            let state = STATES.iter().find(|(_, s)| *s == r.state).map_or("idle", |s| s.0);
            out += &format!("\x1b]7501;state={state}");
            let encode = |t: &String| base64::engine::general_purpose::STANDARD.encode(t);
            let pairs = [("id", Some(id.clone()).filter(|i| !i.is_empty())), ("kind", r.kind.clone()), ("app", r.app.clone()), ("title", r.title.as_ref().map(encode)), ("msg", r.message.as_ref().map(encode))];
            for (key, value) in pairs.into_iter().filter_map(|(k, v)| Some((k, v?))) {
                out += &format!(":{key}={value}");
            }
            out += "\x1b\\";
        }
        out.into_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    fn status(reports: &[&str], now: Instant) -> ProgramStatus {
        let mut s = ProgramStatus::default();
        for r in reports { s.apply(r.as_bytes(), now); }
        s
    }

    #[test]
    fn finds_reports_however_the_output_is_cut() {
        let output = b"hi\x1b[1m\x1b]0;t\x07\x1b]7501;?\x1b\\x\x1b\x1b]7501;state=idle\x07\x1b]7501;cut\x1b]7501;state=done\x1b\\\x1b]7502;no\x07";
        for size in 1..output.len() {
            let (mut scanner, mut found) = (Scanner::default(), Vec::new());
            output.chunks(size).for_each(|c| scanner.feed(c, |b| found.push(String::from_utf8_lossy(b).into_owned())));
            assert_eq!(found, ["?", "state=idle", "state=done"], "in pieces of {size}");
        }
        let (mut scanner, mut count) = (Scanner::default(), 0);
        scanner.feed(&[START, &vec![b'a'; 9000], b"\x07\x1b]7501;state=idle\x07"].concat(), |_| count += 1);
        assert_eq!((count, scanner.held.len()), (1, 0), "one too long is dropped");
    }

    #[test]
    fn a_turn_with_a_question() {
        let now = Instant::now();
        let mut s = status(&["state=blocked:app=codex:kind=permission:id=startup/hooks"], now);
        assert!(s.waiting(now).is_some());
        assert_eq!(s.busy(), None);
        s.apply(b"state=clear:id=startup", now);
        s.apply(format!("state=working:title={}", b64("Fix login")).as_bytes(), now);
        s.apply(b"state=working", now);
        assert_eq!((s.busy(), s.title()), (Some(true), Some("Fix login")));
        s.apply(format!("state=blocked:kind=question:msg={}", b64("Run\u{202e} it?")).as_bytes(), now);
        assert_eq!(s.waiting(now).and_then(|r| r.message.as_deref()), Some("Run it?"));
        s.apply(b"state=idle", now);
        assert_eq!((s.busy(), s.title()), (Some(false), None));
    }

    #[test]
    fn a_shell_says_its_folder() {
        let now = Instant::now();
        let folder = |path: &str| status(&[&format!("folder={}", b64(path))], now);
        let mut s = folder("C:\\Users\\Zoë\\my app");
        assert_eq!(s.folder(), Some("C:\\Users\\Zoë\\my app"));
        s.apply(b"state=working", now);
        s.agent_ended();
        assert_eq!((s.busy(), s.folder().is_some()), (None, true));
        let mut again = ProgramStatus::default();
        Scanner::default().feed(&s.replay(), |b| { again.apply(b, now); });
        assert_eq!(again.folder(), s.folder());
        for elsewhere in ["\\\\server\\share", "//server/share", "/\\server", "app", "C:app"] {
            assert_eq!(folder(elsewhere).folder(), None, "{elsewhere}");
        }
    }

    #[test]
    fn a_sign_in_counts_once_it_has_lasted() {
        let now = Instant::now();
        let s = status(&["state=blocked:kind=auth"], now);
        assert!(s.waiting(now + Duration::from_secs(3)).is_none());
        assert!(s.waiting(now + Duration::from_secs(6)).is_some());
    }

    #[test]
    fn an_unreviewed_plan_is_not_waiting_but_a_command_is() {
        let now = Instant::now();
        let blocked = |app: &str, msg: &str| status(&[&format!("state=blocked:kind=permission:app={app}:msg={}", b64(msg))], now);
        let plan = blocked("antigravity", "Approve plan");
        assert_eq!((plan.waiting(now), plan.busy()), (None, Some(false)));
        assert!(blocked("antigravity", "Run rm -r build?").waiting(now).is_some());
        assert!(blocked("codex", "Approve plan").waiting(now).is_some());
    }

    #[test]
    fn a_program_that_is_gone_is_forgotten() {
        let start = Instant::now();
        let mut s = status(&[&format!("state=blocked:id=a:title={}", b64("x")), &format!("state=working:title={}", b64("Old"))], start);
        s.apply(b"state=idle:id=new", start + Duration::from_secs(5));
        s.forget(start + Duration::from_secs(2));
        assert!(s.waiting(start + Duration::from_secs(9)).is_none());
        assert_eq!(s.records.len(), 1);
        s.forget(start + Duration::from_secs(5));
        assert_eq!((s.busy(), s.title()), (None, None));
    }

    #[test]
    fn bad_reports_change_nothing() {
        let now = Instant::now();
        let mut s = status(&["state=working"], now);
        for bad in ["", "state=paused", "state=idle:id=", "state=idle:id=a//b", "state=idle:msg=A", &format!("state=idle:msg={}", b64("a\nb"))] {
            assert!(!s.apply(bad.as_bytes(), now), "{bad}");
        }
        assert_eq!(s.busy(), Some(true));
        for i in 0..300 { s.apply(format!("state=done:id=t{i}").as_bytes(), now); }
        assert_eq!(s.records.len(), MAX_RECORDS);
    }

    #[test]
    fn replay_gives_the_same_records() {
        let now = Instant::now();
        let s = status(&[&format!("state=working:app=codex:title={}", b64("Émile")), "state=blocked:id=a/b:kind=question"], now);
        let (mut copy, mut scanner) = (status(&["state=done:id=stale"], now), Scanner::default());
        scanner.feed(&s.replay(), |b| assert!(copy.apply(b, now)));
        assert_eq!(copy.records.len(), 2);
        assert_eq!(copy.title(), Some("Émile"));
        assert!(copy.waiting(now).is_some());
    }
}
