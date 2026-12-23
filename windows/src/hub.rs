//! What the UI shares with the socket server and the My machines client: a snapshot of every
//! tab (refreshed by the UI twice a second) and a way to type into a tab from any thread.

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
}

/// Something only the window can do, asked for by an agent.
#[derive(Debug, PartialEq)]
pub enum UiRequest {
    /// A new tab with the profile of tab `like`; `command` is typed once its shell is up.
    Open { like: String, cwd: String, command: Option<String>, title: Option<String>, focus: bool },
    Close { tab_id: String },
    Notify { tab_id: String, title: String, message: String },
}
pub type Reply = SyncSender<Result<String, String>>;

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

    /// Hands `request` to the window and waits for its answer (a new tab's id). Not for the UI thread.
    pub fn ask_ui(&self, request: UiRequest) -> Result<String, String> {
        let (tx, rx) = sync_channel(1);
        self.requests.lock().unwrap().push_back((request, tx));
        if let Some(wake) = self.waker.lock().unwrap().clone() {
            wake();
        }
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
    /// only while the same agent is still there, so it can never land at a shell prompt. Blocks.
    pub fn deliver(&self, tab_id: &str, text: &str) -> Result<(), String> {
        self.enter(tab_id, text, paste_bytes)
    }

    /// Your message from the chat. One line is typed, not pasted, so `/model` still works as a command.
    pub fn say(&self, tab_id: &str, text: &str) -> Result<(), String> {
        self.enter(tab_id, text, |text, bracketed| {
            // Enter after a file's name would pick it from the agent's list instead of sending.
            let end = if text.split_whitespace().last().is_some_and(|w| w.starts_with('@')) { " " } else { "" };
            if text.contains('\n') { paste_bytes(&format!("{text}{end}"), bracketed) } else { format!("{text}{end}").into_bytes() }
        })
    }

    fn enter(&self, tab_id: &str, text: &str, typed: fn(&str, bool) -> Vec<u8>) -> Result<(), String> {
        let gone = || "That tab's agent has exited.".to_string();
        let agent = self.tab(tab_id).and_then(|t| t.agent).ok_or_else(gone)?;
        let start = {
            let mut next = self.next_typing.lock().unwrap();
            let start = next.get(tab_id).copied().filter(|t| *t > Instant::now()).unwrap_or_else(Instant::now);
            next.insert(tab_id.to_string(), start + Duration::from_secs(1));
            start
        };
        std::thread::sleep(start.saturating_duration_since(Instant::now()));
        // The snapshot can be a second old: without its agent, the text would run at the shell's prompt.
        let still_there = || self.tab(tab_id).is_some_and(|t| t.agent.as_deref() == Some(agent.as_str()) && (t.agent_pids.is_empty() || t.agent_pids.iter().any(|p| is_running(*p))));
        let link = self.link(tab_id).ok_or_else(gone)?;
        if !still_there() {
            return Err(gone());
        }
        let asking = || Err("That agent is asking its user something, so the message wasn't delivered. Try again once they've answered.".to_string());
        if (link.asking)() {
            return asking();
        }
        // Ctrl-U first clears whatever was half typed in the agent's input.
        (link.write)([b"\x15".to_vec(), typed(text, (link.bracketed)())].concat());
        std::thread::sleep(Duration::from_millis(300));
        if !still_there() {
            (link.write)(b"\x15".to_vec());
            return Err(gone());
        }
        if (link.asking)() {
            return asking();
        }
        (link.write)(b"\r".to_vec());
        Ok(())
    }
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
        let link = Link { write: Arc::new(move |b| sink.lock().unwrap().extend(b)), read: Arc::new(|_| String::new()), bracketed: Arc::new(|| true), asking: Arc::new(move || prompt.load(Ordering::SeqCst)) };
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
}
