//! What the UI shares with the socket server and the My machines client: a snapshot of every
//! tab (refreshed by the UI twice a second) and a way to type into a tab from any thread.

use crate::wire::Status;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub type Writer = Arc<dyn Fn(Vec<u8>) + Send + Sync>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabInfo {
    pub tab_id: String,
    pub title: String,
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
    pub last_output: Option<i64>,
}

#[derive(Default)]
pub struct Hub {
    tabs: Mutex<Vec<TabInfo>>,
    writers: Mutex<HashMap<String, Writer>>,
    /// When each tab is free for the next message, so two never type over each other.
    next_typing: Mutex<HashMap<String, Instant>>,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    pub fn update(&self, tabs: Vec<TabInfo>, writers: HashMap<String, Writer>) {
        *self.tabs.lock().unwrap() = tabs;
        *self.writers.lock().unwrap() = writers;
    }

    pub fn tabs(&self) -> Vec<TabInfo> {
        self.tabs.lock().unwrap().clone()
    }

    pub fn tab(&self, id: &str) -> Option<TabInfo> {
        self.tabs.lock().unwrap().iter().find(|t| t.tab_id == id).cloned()
    }

    /// The tab a consult call came from: its AGMUX_THREAD_ID, else the agent process's pid.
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
        let gone = || "That tab's agent has exited.".to_string();
        let agent = self.tab(tab_id).and_then(|t| t.agent).ok_or_else(gone)?;
        let start = {
            let mut next = self.next_typing.lock().unwrap();
            let start = next.get(tab_id).copied().filter(|t| *t > Instant::now()).unwrap_or_else(Instant::now);
            next.insert(tab_id.to_string(), start + Duration::from_secs(1));
            start
        };
        std::thread::sleep(start.saturating_duration_since(Instant::now()));
        let still_there = || self.tab(tab_id).and_then(|t| t.agent).as_deref() == Some(agent.as_str());
        let writer = self.writers.lock().unwrap().get(tab_id).cloned().ok_or_else(gone)?;
        if !still_there() {
            return Err(gone());
        }
        // Ctrl-U first clears whatever was half typed in the agent's input.
        writer([b"\x15".as_slice(), text.as_bytes()].concat());
        std::thread::sleep(Duration::from_millis(300));
        if !still_there() {
            writer(b"\x15".to_vec());
            return Err(gone());
        }
        writer(b"\r".to_vec());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let sink = typed.clone();
        let writer: Writer = Arc::new(move |b| sink.lock().unwrap().extend(b));
        hub.update(vec![tab("a", Some("claude"), &[])], HashMap::from([("a".to_string(), writer)]));
        hub.deliver("a", "hello").unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x15hello\r");
        hub.update(vec![tab("a", None, &[])], HashMap::new());
        assert_eq!(hub.deliver("a", "x").unwrap_err(), "That tab's agent has exited.");
    }
}
