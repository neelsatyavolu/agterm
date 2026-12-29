//! What the UI shares with the socket server and the My machines client: a snapshot of every
//! tab (refreshed by the UI twice a second) and a way to type into a tab from any thread.

use crate::draft::{self, InputBox, Screen};
use crate::procs::is_running;
use crate::term::input::paste_bytes;
use crate::wire::Status;
use std::collections::HashMap;
use std::collections::VecDeque;
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Writer = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

/// A tab's terminal, reachable from any thread.
#[derive(Clone)]
pub struct Link {
    pub write: Writer,
    /// The last lines of text, scrollback included.
    pub read: Arc<dyn Fn(usize) -> String + Send + Sync>,
    /// Whether the program in it takes bracketed pastes.
    pub bracketed: Arc<dyn Fn() -> bool + Send + Sync>,
    /// Whether its agent is asking you something: Enter would pick an answer.
    pub asking: Arc<dyn Fn() -> bool + Send + Sync>,
    /// The live screen, to see whether you're writing in the agent's input box.
    pub screen: Arc<dyn Fn() -> Screen + Send + Sync>,
    /// Makes your keys wait while a message is typed.
    pub hold: Arc<dyn Fn() + Send + Sync>,
    /// Passes the waiting keys on, or drops them (`true`).
    pub release: Arc<dyn Fn(bool) + Send + Sync>,
}

/// Something only the window can do, asked for by an agent.
#[derive(Debug, PartialEq)]
pub enum UiRequest {
    /// A new tab with the profile of tab `like`; `command` is typed once its shell is up.
    Open { like: String, cwd: String, command: Option<String>, title: Option<String>, focus: bool },
    Close { tab_id: String },
    Notify { tab_id: String, title: String, message: String },
    /// A new tab for a paired Mac: `profile` by name, else like tab `like`, else your usual one.
    New { like: Option<String>, profile: Option<String>, command: Option<String> },
    /// You looked at the tab from a paired Mac.
    Seen { tab_id: String },
}
pub type Reply = SyncSender<Result<String, String>>;

const ASKING: &str = "That agent is asking its user something, so the message wasn't delivered. Try again once they've answered.";
const WRITING: &str = "That agent's user is in the middle of writing to it, so the message wasn't delivered. Try again in a few minutes.";
/// The longest one message takes to type, with your draft put away and brought back.
const TYPING_TAKES: Duration = Duration::from_millis(3500);

fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// How long a call waits for the window, which may be busy starting a shell.
const UI_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabInfo {
    pub tab_id: String,
    pub title: String,
    /// The profile's name: "PowerShell", "Ubuntu".
    pub shell: String,
    /// A Windows path for native tabs, a Linux path for WSL tabs.
    pub cwd: String,
    pub agent: Option<String>,
    pub status: Option<Status>,
    /// The agent's own conversation id (Claude Code's session), which consult can copy.
    pub conversation: Option<String>,
    pub wsl_distro: Option<String>,
    pub branch: Option<String>,
    /// Every process in the tab (native tabs), for matching a consult call's callerPid.
    pub pids: Vec<u32>,
    /// The agent's own processes (native tabs).
    pub agent_pids: Vec<u32>,
    pub last_output: Option<i64>,
    pub usage: Option<crate::usage::Usage>,
    /// What its agent is asking you.
    pub need: Option<String>,
    pub unread: bool,
    /// Lines its agent added and removed.
    pub lines: Option<(u64, u64)>,
}

#[derive(Default)]
pub struct Hub {
    tabs: Mutex<Vec<TabInfo>>,
    links: Mutex<HashMap<String, Link>>,
    requests: Mutex<VecDeque<(UiRequest, Reply)>>,
    /// Wakes the window so it takes the requests.
    waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    /// Tabs agents opened: the tab, and the tab of the agent that opened it.
    opened: Mutex<HashMap<String, String>>,
    /// The shells and agents a new tab can start with, for a paired Mac's + menu.
    pub choices: Mutex<serde_json::Value>,
    /// When each tab is free for the next message, so two never type over each other.
    next_typing: Mutex<HashMap<String, Instant>>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    pub fn update(&self, tabs: Vec<TabInfo>, links: HashMap<String, Link>) {
        *self.tabs.lock().unwrap() = tabs;
        *self.links.lock().unwrap() = links;
    }

    pub fn tabs(&self) -> Vec<TabInfo> {
        self.tabs.lock().unwrap().clone()
    }

    pub fn tab(&self, id: &str) -> Option<TabInfo> {
        self.tabs.lock().unwrap().iter().find(|t| t.tab_id == id).cloned()
    }

    pub fn set_waker(&self, wake: Arc<dyn Fn() + Send + Sync>) {
        *self.waker.lock().unwrap() = Some(wake);
    }

    /// Has the window look at what's waiting for it.
    pub fn wake(&self) {
        if let Some(wake) = self.waker.lock().unwrap().clone() {
            wake();
        }
    }

    /// Hands `request` to the window and waits for its answer (a new tab's id). Not for the UI thread.
    pub fn ask_ui(&self, request: UiRequest) -> Result<String, String> {
        let (tx, rx) = sync_channel(1);
        self.requests.lock().unwrap().push_back((request, tx));
        self.wake();
        rx.recv_timeout(UI_TIMEOUT).map_err(|_| "agterm's window isn't answering.".to_string())?
    }

    pub fn next_request(&self) -> Option<(UiRequest, Reply)> {
        self.requests.lock().unwrap().pop_front()
    }

    pub fn opener(&self, tab_id: &str) -> Option<String> {
        self.opened.lock().unwrap().get(tab_id).cloned()
    }

    pub fn set_opener(&self, tab_id: &str, opener: &str) {
        self.opened.lock().unwrap().insert(tab_id.into(), opener.into());
    }

    /// How many tabs opened by agents are still there.
    pub fn opened_count(&self) -> usize {
        let live: Vec<String> = self.tabs().into_iter().map(|t| t.tab_id).collect();
        let mut opened = self.opened.lock().unwrap();
        opened.retain(|id, _| live.contains(id));
        opened.len()
    }

    fn link(&self, tab_id: &str) -> Option<Link> {
        self.links.lock().unwrap().get(tab_id).cloned()
    }

    pub fn read(&self, tab_id: &str, lines: usize) -> Option<String> {
        self.link(tab_id).map(|l| (l.read)(lines))
    }

    pub fn type_bytes(&self, tab_id: &str, bytes: Vec<u8>) -> Result<(), String> {
        let link = self.link(tab_id).ok_or("That tab just closed.")?;
        (link.write)(bytes);
        Ok(())
    }

    /// Types `text` as one paste where the program takes them: a long text otherwise reaches an
    /// agent in pieces.
    pub fn paste(&self, tab_id: &str, text: &str) -> Result<(), String> {
        let link = self.link(tab_id).ok_or("That tab just closed.")?;
        (link.write)(paste_bytes(text, (link.bracketed)()));
        Ok(())
    }

    /// The tab a call came from: its tab id, else the agent process's pid.
    pub fn caller(&self, thread_id: Option<&str>, pid: Option<u32>) -> Option<TabInfo> {
        let tabs = self.tabs.lock().unwrap();
        if let Some(id) = thread_id.filter(|t| !t.is_empty()) {
            if let Some(tab) = tabs.iter().find(|t| t.tab_id == id) {
                return Some(tab.clone());
            }
        }
        let pid = pid?;
        tabs.iter().find(|t| t.pids.contains(&pid)).cloned()
    }

    /// Types `text` into the tab's agent and presses Enter: one message at a time per tab, and
    /// only while the same agent is still there, so it can never land at a shell prompt. What you
    /// were writing there is put away first and comes back after. Blocks.
    pub fn deliver(&self, tab_id: &str, text: &str) -> Result<(), String> {
        self.enter(tab_id, text, |text, bracketed| paste_bytes(&closing_list(text), bracketed))
    }

    /// Your message from the chat. One line is typed, not pasted, so `/model` still works as a command.
    pub fn say(&self, tab_id: &str, text: &str) -> Result<(), String> {
        self.enter(tab_id, text, |text, bracketed| {
            let text = closing_list(text);
            if text.contains('\n') || text.chars().count() > LONGEST_TYPED { paste_bytes(&text, bracketed) } else { text.into_bytes() }
        })
    }

    fn enter(&self, tab_id: &str, text: &str, typed: fn(&str, bool) -> Vec<u8>) -> Result<(), String> {
        let gone = || "That tab's agent has exited.".to_string();
        let agent = self.tab(tab_id).and_then(|t| t.agent).ok_or_else(gone)?;
        let start = {
            let mut next = self.next_typing.lock().unwrap();
            let start = next.get(tab_id).copied().filter(|t| *t > Instant::now()).unwrap_or_else(Instant::now);
            next.insert(tab_id.to_string(), start + TYPING_TAKES);
            start
        };
        std::thread::sleep(start.saturating_duration_since(Instant::now()));
        // The snapshot can be a second old: without its agent, the text would run at the shell's prompt.
        let still_there = || self.tab(tab_id).is_some_and(|t| t.agent.as_deref() == Some(agent.as_str()) && (t.agent_pids.is_empty() || t.agent_pids.iter().any(|p| is_running(*p))));
        let link = self.link(tab_id).ok_or_else(gone)?;
        if !still_there() {
            return Err(gone());
        }
        if (link.asking)() {
            return Err(ASKING.into());
        }
        (link.hold)();
        let sent = type_past_draft(&link, &agent, &typed(text, (link.bracketed)()), &still_there);
        // Keys meant for your draft must not answer a prompt or run in a shell instead.
        (link.release)(!still_there() || (link.asking)());
        sent.map_err(|why| why.unwrap_or_else(gone))
    }
}

/// Codex takes longer text typed key by key for a paste, and the Enter after it for part of that
/// paste, so the message stays in its box.
const LONGEST_TYPED: usize = 500;

/// A `@path` or `$skill` at the end would leave the agent's list open, and Enter would pick from
/// it instead of sending; a space after it closes the list.
pub fn closing_list(text: &str) -> String {
    let open = !text.ends_with(char::is_whitespace) && text.split_whitespace().last().is_some_and(|w| w.starts_with(['@', '$']));
    format!("{text}{}", if open { " " } else { "" })
}

/// `Err(None)`: the agent has exited.
fn type_past_draft(link: &Link, agent: &str, message: &[u8], still_there: &dyn Fn() -> bool) -> Result<(), Option<String>> {
    // What you typed just before is still on its way to the screen.
    pause(150);
    let mut bring_back: &[&[u8]] = &[];
    let mut put_away = false;
    let screen = (link.screen)();
    if agent == "pi" {
        // Pi has no safe stash key. Never clear its editor or retry Enter:
        // the first Enter may have opened a picker.
        if screen.pi_editor() != InputBox::Empty {
            return Err(Some(WRITING.into()));
        }
        if !still_there() {
            return Err(None);
        }
        if (link.asking)() {
            return Err(Some(ASKING.into()));
        }
        (link.write)(message.to_vec());
        pause(300);
        if !still_there() {
            return Err(None);
        }
        if (link.asking)() || (link.screen)().pi_editor() != InputBox::Draft {
            return Err(Some("Pi's editor changed. Check the terminal before sending again.".into()));
        }
        (link.write)(b"\r".to_vec());
        pause(300);
        return Ok(());
    }
    match screen.read(agent) {
        InputBox::Empty | InputBox::Unknown => {}
        InputBox::CutOff => return Err(Some(WRITING.into())),
        InputBox::Draft => {
            let (clear, back) = draft::keys(agent).filter(|_| !screen.has_stash()).ok_or(Some(WRITING.to_string()))?;
            if !still_there() {
                return Err(None);
            }
            (link.write)(clear.to_vec());
            let emptied = (0..10).any(|_| {
                pause(100);
                (link.screen)().read(agent) == InputBox::Empty
            });
            if !emptied {
                return Err(Some(WRITING.into()));
            }
            bring_back = back;
            put_away = true;
        }
    }
    if !still_there() {
        return Err(None);
    }
    (link.write)([b"\x15", message].concat());
    pause(300);
    if !still_there() {
        (link.write)(b"\x15".to_vec());
        return Err(None);
    }
    if (link.asking)() {
        return Err(Some(ASKING.into()));
    }
    (link.write)(b"\r".to_vec());
    // Claude Code and Grok put your draft back themselves, so what's in their box then is yours.
    let yours = put_away && bring_back.is_empty();
    // An agent can take Enter as part of the text or for a list it has open, leaving the message
    // in its box. On an empty box Enter does nothing.
    for _ in 0..2 {
        pause(500);
        if yours || (link.screen)().read(agent) != InputBox::Draft || !still_there() || (link.asking)() {
            break;
        }
        (link.write)(b"\r".to_vec());
    }
    // Also gives an agent that restores the draft itself time to, before your keys follow.
    pause(300);
    for key in bring_back {
        if still_there() && !(link.asking)() {
            (link.write)(key.to_vec());
            pause(100);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn tab(id: &str, agent: Option<&str>, pids: &[u32]) -> TabInfo {
        TabInfo { tab_id: id.into(), agent: agent.map(String::from), pids: pids.to_vec(), ..Default::default() }
    }

    #[test]
    fn finds_the_caller_by_thread_then_pid() {
        let hub = Hub::new();
        hub.update(vec![tab("a", Some("claude"), &[1, 2]), tab("b", None, &[3])], HashMap::new());
        assert_eq!(hub.caller(Some("b"), Some(2)).unwrap().tab_id, "b");
        assert_eq!(hub.caller(None, Some(2)).unwrap().tab_id, "a");
        assert_eq!(hub.caller(Some("zzz"), Some(3)).unwrap().tab_id, "b");
        assert!(hub.caller(None, None).is_none());
    }

    #[test]
    fn delivers_text_then_enter() {
        let hub = Hub::new();
        let typed = Arc::new(Mutex::new(Vec::<u8>::new()));
        let (sink, asks) = (typed.clone(), Arc::new(AtomicBool::new(false)));
        let prompt = asks.clone();
        let link = Link { write: Arc::new(move |b| sink.lock().unwrap().extend(b)), read: Arc::new(|_| String::new()), bracketed: Arc::new(|| true), asking: Arc::new(move || prompt.load(Ordering::SeqCst)), screen: Arc::new(Screen::default), hold: Arc::new(|| ()), release: Arc::new(|_| ()) };
        hub.update(vec![tab("a", Some("claude"), &[])], HashMap::from([("a".to_string(), link)]));
        hub.deliver("a", "hello").unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x15\x1b[200~hello\x1b[201~\r");
        hub.say("a", "/model").unwrap();
        assert!(typed.lock().unwrap().ends_with(b"\x15/model\r"));
        // While it asks its user something, nothing is typed: Enter would answer for them.
        asks.store(true, Ordering::SeqCst);
        let before = typed.lock().unwrap().len();
        assert!(hub.deliver("a", "x").unwrap_err().contains("asking its user"));
        assert_eq!(typed.lock().unwrap().len(), before);
        // Its process ended, but the window hasn't noticed yet.
        asks.store(false, Ordering::SeqCst);
        let mut child = std::process::Command::new(if cfg!(windows) { "whoami" } else { "true" }).stdout(std::process::Stdio::null()).spawn().unwrap();
        let ended = child.id();
        child.wait().unwrap();
        let link = hub.link("a").unwrap();
        hub.update(vec![TabInfo { agent_pids: vec![ended], ..tab("a", Some("claude"), &[]) }], HashMap::from([("a".to_string(), link.clone())]));
        assert_eq!(hub.deliver("a", "x").unwrap_err(), "That tab's agent has exited.");
        hub.update(vec![TabInfo { agent_pids: vec![std::process::id()], ..tab("a", Some("claude"), &[]) }], HashMap::from([("a".to_string(), link)]));
        hub.deliver("a", "x").unwrap();
        hub.update(vec![tab("a", None, &[])], HashMap::new());
        assert_eq!(hub.deliver("a", "x").unwrap_err(), "That tab's agent has exited.");
    }

    #[test]
    fn an_open_list_is_closed() {
        assert_eq!(closing_list("use $perch"), "use $perch ");
        assert_eq!(closing_list("see @src/a.rs"), "see @src/a.rs ");
        assert_eq!(closing_list("mail me@home.com"), "mail me@home.com");
        assert_eq!(closing_list("see @a "), "see @a ");
    }

    /// An agent that takes the first Enter for something else gets another.
    #[test]
    fn enter_is_pressed_again_while_the_message_waits() {
        let hub = Hub::new();
        let typed = Arc::new(Mutex::new(Vec::<u8>::new()));
        let (sink, seen) = (typed.clone(), typed.clone());
        let link = Link {
            write: Arc::new(move |b| sink.lock().unwrap().extend(b)),
            read: Arc::new(|_| String::new()),
            bracketed: Arc::new(|| false),
            asking: Arc::new(|| false),
            screen: Arc::new(move || {
                let enters = seen.lock().unwrap().iter().filter(|b| **b == b'\r').count();
                draft::tests::screen(if enters == 1 { &["› hello"] } else { &["›"] }, 2, 0)
            }),
            hold: Arc::new(|| ()),
            release: Arc::new(|_| ()),
        };
        hub.update(vec![tab("a", Some("codex"), &[])], HashMap::from([("a".to_string(), link)]));
        hub.deliver("a", "hello").unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x15hello\r\r");
    }

    type Log<T> = Arc<Mutex<Vec<T>>>;

    /// A stand-in agent: ⌃S or ⌃C empties its box, and `stuck` ignores them.
    fn drafting(agent: &str, stuck: bool) -> (Arc<Hub>, Log<u8>, Log<&'static str>) {
        let hub = Hub::new();
        let (typed, holds) = (Arc::new(Mutex::new(Vec::<u8>::new())), Arc::new(Mutex::new(Vec::new())));
        let (sink, seen, held, released) = (typed.clone(), typed.clone(), holds.clone(), holds.clone());
        let link = Link {
            write: Arc::new(move |b| sink.lock().unwrap().extend(b)),
            read: Arc::new(|_| String::new()),
            bracketed: Arc::new(|| false),
            asking: Arc::new(|| false),
            screen: Arc::new(move || {
                let away = !stuck && seen.lock().unwrap().iter().any(|b| matches!(b, 0x13 | 0x03));
                draft::tests::screen(if away { &["❯"] } else { &["❯ half written"] }, 2, 0)
            }),
            hold: Arc::new(move || held.lock().unwrap().push("hold")),
            release: Arc::new(move |discard| released.lock().unwrap().push(if discard { "drop" } else { "release" })),
        };
        hub.update(vec![tab("a", Some(agent), &[])], HashMap::from([("a".to_string(), link)]));
        (hub, typed, holds)
    }

    #[test]
    fn a_draft_is_put_away_and_brought_back() {
        let (hub, typed, holds) = drafting("claude", false);
        hub.deliver("a", "hello").unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x13\x15hello\r");
        assert_eq!(*holds.lock().unwrap(), ["hold", "release"]);
        let (hub, typed, _) = drafting("codex", false);
        hub.deliver("a", "hello").unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x03\x15hello\r\x1b[A\x1b[A");
    }

    #[test]
    fn pi_delivery_requires_an_empty_editor_and_never_clears_or_retries() {
        let border = "────────────";
        let send = |before: Screen, after: Screen| {
            let hub = Hub::new();
            let typed = Arc::new(Mutex::new(Vec::new()));
            let (sink, seen) = (typed.clone(), typed.clone());
            let link = Link {
                write: Arc::new(move |bytes| sink.lock().unwrap().extend(bytes)),
                read: Arc::new(|_| String::new()),
                bracketed: Arc::new(|| false),
                asking: Arc::new(|| false),
                screen: Arc::new(move || if seen.lock().unwrap().is_empty() { before.clone() } else { after.clone() }),
                hold: Arc::new(|| ()),
                release: Arc::new(|_| ()),
            };
            hub.update(vec![tab("a", Some("pi"), &[])], HashMap::from([("a".to_string(), link)]));
            let sent = hub.deliver("a", "hello");
            let bytes = typed.lock().unwrap().clone();
            (sent, bytes)
        };
        let screen = draft::tests::screen;
        let empty = screen(&[border, "", border], 0, 1);
        let full = screen(&[border, "hello", border], 5, 1);
        for before in [
            screen(&[border, "draft", border], 0, 1),
            screen(&[border, "~dim", border], 0, 1),
            screen(&[border, " ", border], 1, 1),
            screen(&[border, "", "line two", border], 0, 1),
            screen(&["Select model", "› choice"], 0, 1),
            Screen::default(),
        ] {
            let (sent, bytes) = send(before, full.clone());
            assert!(sent.is_err() && bytes.is_empty());
        }
        let (sent, bytes) = send(empty.clone(), Screen::default());
        assert!(sent.is_err() && bytes == b"hello");
        let scrolled = screen(&["─── ↑ 3 more ────", "wrapped", "hello", border], 5, 2);
        assert_eq!(send(empty.clone(), scrolled), (Ok(()), b"hello\r".to_vec()));
        assert_eq!(send(empty, full), (Ok(()), b"hello\r".to_vec()));
    }

    #[test]
    fn nothing_is_sent_over_a_draft_that_stays() {
        let (hub, typed, holds) = drafting("claude", true);
        assert!(hub.deliver("a", "hello").unwrap_err().contains("middle of writing"));
        assert_eq!(&*typed.lock().unwrap(), b"\x13");
        assert_eq!(*holds.lock().unwrap(), ["hold", "release"]);
        // No known way to put this agent's draft away.
        let (hub, typed, _) = drafting("agy", false);
        assert!(hub.deliver("a", "hello").unwrap_err().contains("middle of writing"));
        assert!(typed.lock().unwrap().is_empty());
    }
}
