//! One tab: its terminal, its profile and what agterm knows about the agent in it.

use super::chat::{Chat, Out, Subject};
use super::facts::Facts;
use super::poller::Detected;
use crate::hub::TabInfo;
use crate::persist::SavedTab;
use crate::profiles::{Profile, ProfileKind};
use crate::shims::{self, TabSetup};
use crate::status::{self, Signals};
use crate::sessions::Shell;
use crate::term::backend::Terminal;
use crate::term::input;
use crate::hub::Hub;
use crate::term::render;
use crate::theme::Palette;
use crate::wire::Status;
use crate::{chat, prompt, wsl};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a new shell is quiet before its first command is typed.
const PROMPT_SETTLED: Duration = Duration::from_millis(400);
/// How far behind the poller can be.
const REPORT_GRACE: Duration = Duration::from_secs(4);

pub struct Tab {
    pub id: String,
    pub profile: Profile,
    /// The name you gave it (double-click the tab).
    pub name: Option<String>,
    pub term: Terminal,
    pub signals: Signals,
    pub status: Status,
    /// Marked unread, to come back to; cleared when you next go to the tab.
    pub unread: bool,
    pub agent: Option<&'static str>,
    pub conversation: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    /// Only its shell is running.
    pub at_prompt: bool,
    /// Claude Code's session file's word.
    busy: Option<bool>,
    pub pids: Vec<u32>,
    pub agent_pids: Vec<u32>,
    pub running: Option<crate::conversations::Running>,
    /// Where its agent keeps its conversations.
    pub home: PathBuf,
    pub facts: Facts,
    /// Its agent shown as a chat instead of its terminal.
    pub chat: Option<Box<Chat>>,
    /// The chat while its terminal is shown: it keeps what you were writing.
    hidden_chat: Option<Box<Chat>>,
    /// What its agent says it's waiting for you to answer.
    pub need: Option<String>,
    /// The last output the screen was read after, and whether it showed a prompt.
    looked: (Option<Instant>, bool),
    /// What the screen asks, for an agent that doesn't say (Codex).
    asked: Option<String>,
    /// Typed once the shell has printed its prompt.
    pub pending_command: Option<String>,
    /// The title it had when saved, until the shell sets one.
    restored_title: Option<String>,
}

fn home() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from)
}

/// agterm's own environment with a tab's variables over it. Windows ignores case in names, so
/// a `Path` there gives way to the tab's `PATH`.
fn whole_env(own: impl Iterator<Item = (String, String)>, tab: HashMap<String, String>) -> HashMap<String, String> {
    let replaced = |name: &str| tab.keys().any(|k| if cfg!(windows) { k.eq_ignore_ascii_case(name) } else { k == name });
    own.filter(|(name, _)| !replaced(name)).collect::<Vec<_>>().into_iter().chain(tab.clone()).collect()
}

impl Tab {
    pub fn open(profile: Profile, saved: Option<&SavedTab>, setup: &TabSetup,
                repaint: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Tab> {
        let id = saved.map(|s| s.id.clone()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let cwd = saved.and_then(|s| s.cwd.clone());
        let env = whole_env(std::env::vars(), shims::tab_env(&profile, &id, setup));
        let shell = match &profile.kind {
            ProfileKind::Native { program, args } => Shell {
                program: program.clone(),
                args: args.clone(),
                cwd: cwd.as_ref().map(PathBuf::from).filter(|p| p.is_dir()).or_else(home).map(|p| p.to_string_lossy().into_owned()),
                env,
            },
            ProfileKind::Wsl { distro } => Shell {
                program: "wsl.exe".into(),
                args: wsl::launch_args(distro, cwd.as_deref()),
                cwd: home().map(|p| p.to_string_lossy().into_owned()),
                env,
            },
        };
        let term = Terminal::open(&id, shell, repaint)?;
        Ok(Tab {
            id,
            profile,
            name: saved.and_then(|s| s.name.clone()),
            term,
            signals: Signals::default(),
            status: Status::Idle,
            unread: saved.is_some_and(|s| s.unread),
            agent: None,
            conversation: None,
            cwd,
            branch: None,
            at_prompt: false,
            busy: None,
            pids: Vec::new(),
            agent_pids: Vec::new(),
            running: None,
            home: PathBuf::new(),
            facts: Facts::default(),
            chat: saved.filter(|s| s.chat).map(|_| Box::default()),
            hidden_chat: None,
            need: None,
            looked: (None, false),
            asked: None,
            pending_command: None,
            restored_title: saved.and_then(|s| s.title.clone()),
        })
    }

    /// The tab's title: your name for it, else what the shell or agent set, else the profile's.
    pub fn title(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        if let Some(title) = self.facts.usage.as_ref().filter(|_| self.agent == Some("agy")).and_then(|u| u.title.clone()) {
            return title;
        }
        // Antigravity names its conversation this way and sets no window title.
        if let Some(title) = self.term.program.lock().unwrap().title().map(String::from) {
            return title;
        }
        let set = self.term.title.as_deref().map(clean_title).filter(|t| !t.is_empty());
        let set = if self.agent.is_some() { set.map(|t| agent_title(&t, self.folder().as_deref())) } else { set };
        // Pi and omp only say the folder until the conversation has a name.
        if let Some(agent) = self.agent.and_then(crate::agents::named).filter(|a| matches!(a.id, "pi" | "omp") && set.as_deref().is_none_or(|t| t.is_empty() || t == a.id)) {
            return self.facts.usage.as_ref().and_then(|u| u.title.clone()).unwrap_or_else(|| agent.title.into());
        }
        set.or_else(|| self.restored_title.clone()).unwrap_or_else(|| self.profile.name.clone())
    }

    /// Marked, or finished while you were in another tab.
    pub fn is_unread(&self) -> bool {
        self.unread || self.status == Status::Done
    }

    pub fn set_unread(&mut self, on: bool) {
        self.unread = on;
        if !on {
            self.signals.last_seen = Some(Instant::now());
            if self.status == Status::Done {
                self.status = Status::Idle;
            }
        }
    }

    /// The folder's last component, for the second line.
    pub fn folder(&self) -> Option<String> {
        self.cwd.as_deref().and_then(crate::wire::folder_name)
    }

    /// Takes the poller's findings and recomputes the status. Called twice a second.
    pub fn refresh(&mut self, found: Option<&Detected>, focused: bool, now: Instant) {
        // Once the shell's first output has settled: PowerShell and cmd keep what's typed before
        // their prompt, but would show it twice.
        if self.term.last_output.is_some_and(|t| now.saturating_duration_since(t) > PROMPT_SETTLED) {
            if let Some(command) = self.pending_command.take() {
                self.term.type_bytes([input::paste_bytes(&command, false), b"\r".to_vec()].concat());
            }
        }
        if let Some(d) = found {
            if d.agent != self.agent {
                if d.agent.is_none() {
                    self.term.program.lock().unwrap().agent_ended();
                }
                let has_task = d.running.as_ref().is_some_and(|r| status::starts_with_prompt(&r.argv));
                self.signals = Signals { last_seen: self.signals.last_seen, agent_started: d.agent.filter(|_| !has_task).map(|_| now), ..Signals::default() };
            }
            // Only the shell is left. The poller's look can be older than a program that just started.
            if d.agent.is_none() && d.pids.len() <= 1 {
                if let Some(then) = now.checked_sub(REPORT_GRACE) {
                    self.term.program.lock().unwrap().forget(then);
                }
            }
            self.agent = d.agent;
            self.running = d.running.clone();
            self.home = d.home.clone();
            // Claude says which conversation it's in; for the others it's worked out (facts.rs).
            self.conversation = d.conversation.clone().or_else(|| self.facts.conversation.clone().filter(|_| d.agent.is_some() && d.agent != Some("claude")));
            self.busy = d.busy;
            self.pids = d.pids.clone();
            self.agent_pids = d.agent_pids.clone();
            if d.cwd.is_some() {
                self.cwd = d.cwd.clone();
            }
            self.branch = d.branch.clone();
            self.at_prompt = d.at_prompt;
        }
        self.signals.focused = focused;
        if focused {
            self.signals.last_seen = Some(now);
        }
        self.signals.last_output = self.term.last_output;
        self.signals.last_input = *self.term.last_input.lock().unwrap();
        self.signals.last_resize = self.term.last_resize;
        // Only a screen that changed is worth reading again. Half a second later, too: output can
        // still be on its way to the screen when it's first seen.
        let settled = self.term.last_output.is_none_or(|t| now.saturating_duration_since(t) > Duration::from_secs(1));
        if self.agent.is_none() {
            (self.looked, self.asked) = ((None, false), None);
        } else if !settled || self.looked.0 != self.term.last_output || self.looked.0.is_none() {
            let lines = self.term.screen_lines();
            self.looked = (self.term.last_output, prompt::is_visible(&lines));
            self.asked = prompt::summary(&lines);
        }
        // An agent over SSH can't be seen in this PC's processes, but its reports get here.
        let reports = {
            let program = self.term.program.lock().unwrap();
            let waiting = program.waiting(now);
            self.need = waiting.and_then(|r| r.message.clone()).or_else(|| self.asked.clone());
            self.signals.needs_answer = self.looked.1 || waiting.is_some();
            // The session file first: Claude stays busy while its subagents run.
            let busy = self.busy.or_else(|| program.busy());
            // Until now its output was all there was to go by, and drawing itself isn't a turn to call done.
            if self.signals.agent_busy.is_none() && busy == Some(false) {
                self.signals.last_working = None;
            }
            self.signals.agent_busy = busy;
            waiting.is_some() || program.busy().is_some()
        };
        if status::is_working(&self.signals, now) {
            self.signals.last_working = Some(now);
        }
        self.status = if self.agent.is_some() || reports { status::status(&self.signals, now) } else { Status::Idle };
    }

    pub fn info(&self) -> TabInfo {
        TabInfo {
            tab_id: self.id.clone(),
            title: self.title(),
            shell: self.profile.name.clone(),
            cwd: self.cwd.clone().unwrap_or_default(),
            agent: self.agent.map(String::from),
            status: Some(self.status),
            conversation: self.conversation.clone(),
            wsl_distro: self.profile.wsl_distro().map(String::from),
            branch: self.branch.clone(),
            pids: self.pids.clone(),
            agent_pids: self.agent_pids.clone(),
            usage: self.facts.usage.clone(),
            need: self.need.clone(),
            unread: self.unread,
            lines: self.agent.is_some().then_some((self.facts.added as u64, self.facts.removed as u64)),
            last_output: self.term.last_output.map(|t| crate::iso::now() - t.elapsed().as_secs() as i64),
        }
    }

    pub fn saved(&self) -> SavedTab {
        SavedTab {
            id: self.id.clone(),
            profile: self.profile.id.clone(),
            name: self.name.clone(),
            title: Some(self.title()),
            cwd: self.cwd.clone(),
            agent: self.agent.map(String::from),
            conversation: self.conversation.clone(),
            chat: self.chat.is_some(),
            unread: self.unread,
        }
    }

    /// Whether its agent's conversation can be shown as a chat.
    pub fn can_chat(&self) -> bool {
        self.agent.is_some_and(|a| chat::AGENTS.contains(&a))
    }

    pub fn toggle_chat(&mut self) {
        match self.chat.take() {
            Some(chat) => self.hidden_chat = Some(chat),
            None => self.chat = Some(self.hidden_chat.take().unwrap_or_default()),
        }
    }

    pub fn shows_chat(&self) -> bool {
        self.chat.as_ref().is_some_and(|c| c.fixture.is_some() || self.can_chat())
    }

    /// Draws the chat in `rect`; true when you clicked in it.
    #[allow(clippy::too_many_arguments)]
    pub fn show_chat(&mut self, ui: &mut egui::Ui, rect: egui::Rect, active: bool, size: f32, p: &Palette, hub: &Arc<Hub>, repaint: &Arc<dyn Fn() + Send + Sync>) -> bool {
        render::resize(ui.ctx(), rect, &mut self.term, size);
        let Some(chat) = &mut self.chat else { return false };
        let agent = self.agent.unwrap_or("claude");
        let app_cursor = self.term.mode().contains(alacritty_terminal::term::TermMode::APP_CURSOR);
        let home = if self.home.as_os_str().is_empty() { crate::claude::home() } else { self.home.clone() };
        let subject = Subject {
            home: &home, distro: self.profile.wsl_distro(),
            tab: &self.id, agent, path: self.facts.path.as_deref(), conversation: self.facts.conversation.as_deref(), cwd: self.cwd.as_deref().unwrap_or_default(), status: self.status,
            usage: self.facts.usage.as_ref(), size, focused: active,
            arrows: if app_cursor { |k| input::key_bytes(k, egui::Modifiers::NONE, true).unwrap_or_default() } else { |k| input::key_bytes(k, egui::Modifiers::NONE, false).unwrap_or_default() },
        };
        let term = &self.term;
        let mut close = false;
        for out in chat.show(ui, rect, subject, || term.screen_lines(), p, repaint) {
            match out {
                Out::Press(keys) => term.type_bytes(keys),
                Out::ShowTerminal => close = true,
                Out::Say { text, written } => {
                    let (hub, id, problem, unsent, repaint) = (hub.clone(), self.id.clone(), chat.problem.clone(), chat.unsent.clone(), repaint.clone());
                    std::thread::spawn(move || {
                        let failed = hub.say(&id, &text).err();
                        if failed.is_some() && written {
                            unsent.lock().unwrap().push(text);
                        }
                        *problem.lock().unwrap() = failed;
                        repaint();
                    });
                }
            }
        }
        if close {
            self.toggle_chat();
        }
        ui.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| rect.contains(at)))
    }
}

/// The line that brings back the conversation a saved tab had, if its agent can do that.
pub fn resume_line(saved: &SavedTab) -> Option<String> {
    let id = saved.conversation.as_deref().filter(|c| c.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))?;
    match saved.agent.as_deref()? {
        "claude" => Some(format!("claude --resume {id}")),
        "codex" => Some(format!("codex resume {id}")),
        "grok" => Some(format!("grok --resume {id}")),
        "agy" => Some(format!("agy --conversation {id}")),
        "opencode" => Some(format!("opencode --session {id}")),
        "kilo" => Some(format!("kilo --session {id}")),
        "pi" => Some(format!("pi --session {id}")),
        "omp" => Some(format!("omp --session {id}")),
        "kimi" => Some(format!("kimi --session {id}")),
        "droid" => Some(format!("droid --resume {id}")),
        _ => None,
    }
}

/// Window titles from shells: PowerShell's and cmd's are the program's path; show its name.
pub fn clean_title(title: &str) -> String {
    let t = title.trim();
    let lower = t.to_ascii_lowercase();
    if lower.ends_with(".exe") && (t.contains('\\') || t.contains('/')) {
        let name = t.rsplit(['\\', '/']).next().unwrap_or(t);
        return name[..name.len() - 4].to_string();
    }
    t.strip_prefix("Administrator: ").unwrap_or(t).to_string()
}

/// An agent's title without its spinner, which the tab's status shows, or the folder Codex adds
/// ("Fix login | folder"), which the second line does. "" when Pi or omp says no more than the folder.
fn agent_title(title: &str, folder: Option<&str>) -> String {
    if let Some(rest) = title.strip_prefix('π').map(str::trim_start).filter(|r| r.is_empty() || r.starts_with([':', '>', '-'])) {
        let topic = rest.trim_start_matches([':', '>', '-']).trim();
        let folder = folder.unwrap_or_default();
        let topic = if topic == folder { "" } else { topic.strip_suffix(folder).and_then(|t| t.strip_suffix(" - ")).unwrap_or(topic) };
        return without_label(topic).into();
    }
    let spinner = |c: char| "✳✶✻✽✢·∗".contains(c) || ('\u{2800}'..='\u{28ff}').contains(&c) || ('\u{25d0}'..='\u{25d3}').contains(&c);
    // Codex blinks this in front while it waits for an answer; OpenCode always starts with its initials.
    let title = ["[ ! ] Action Required | ", "[ . ] Action Required | ", "OC | "].iter().find_map(|m| title.strip_prefix(m)).unwrap_or(title);
    // Until its first reply.
    if title.starts_with("New session - 20") {
        return "OpenCode".into();
    }
    let topic = title.trim_start_matches(|c| spinner(c) || c == ' ');
    let topic = folder.and_then(|f| topic.strip_suffix(f)).and_then(|t| t.strip_suffix(" | ")).unwrap_or(topic);
    if topic.is_empty() { title.into() } else { topic.into() }
}

/// omp's own titles start with an emoji and a label: "🌐 AGENT: Make the release".
pub fn without_label(title: &str) -> &str {
    let Some((emoji, (label, rest))) = title.split_once(' ').and_then(|(e, r)| Some((e, r.split_once(": ")?))) else { return title };
    let is_emoji = !emoji.is_empty() && emoji.chars().all(|c| !c.is_ascii() && !c.is_alphanumeric());
    let is_label = label.contains(char::is_alphabetic) && !label.contains(char::is_lowercase);
    if is_emoji && is_label && !rest.trim().is_empty() { rest.trim() } else { title }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_titles_leave_out_what_the_tab_shows() {
        assert_eq!(agent_title("✳ Fix login", Some("shop")), "Fix login");
        assert_eq!(agent_title("⠋ Fix login | shop", Some("shop")), "Fix login");
        assert_eq!(agent_title("[ . ] Action Required | Fix login | shop", Some("shop")), "Fix login");
        assert_eq!(agent_title("OC | Fix login", Some("shop")), "Fix login");
        assert_eq!(agent_title("OC | New session - 2026-12-29T06:50:57.392Z", None), "OpenCode");
        for (title, topic) in [("π - shop", ""), ("π - My chat - shop", "My chat"), ("π: shop", ""), ("π > shop", ""), ("π >", ""), ("π: 📝 NOTES: Edit a", "Edit a"), ("π: 🛠️ CI FIXES: Build: retry - shop", "Build: retry")] {
            assert_eq!(agent_title(title, Some("shop")), topic);
        }
        for kept in ["API: Fix login", "🌐 Agent: Fix login", "🌐 Fix login", "修 API: x", "🌐 AGENT: "] {
            assert_eq!(without_label(kept), kept);
        }
        assert_eq!(agent_title("a | b", Some("shop")), "a | b");
        assert_eq!(agent_title("shop", Some("shop")), "shop");
        assert_eq!(agent_title("◐", None), "◐");
    }

    #[test]
    fn resumes_a_conversation() {
        let saved = |agent: &str, id: &str| SavedTab {
            id: "t".into(), profile: "cmd".into(), name: None, title: None, cwd: None,
            agent: Some(agent.into()), conversation: Some(id.into()), chat: false, unread: false,
        };
        assert_eq!(resume_line(&saved("codex", "0198-ab")).as_deref(), Some("codex resume 0198-ab"));
        assert_eq!(resume_line(&saved("claude", "x; rm -rf /")), None, "the id is typed into a shell");
        assert_eq!(resume_line(&saved("amp", "1")), None);
    }

    #[test]
    fn cleans_shell_titles() {
        assert_eq!(clean_title("C:\\Program Files\\PowerShell\\7\\pwsh.exe"), "pwsh");
        assert_eq!(clean_title("C:\\WINDOWS\\system32\\cmd.exe"), "cmd");
        assert_eq!(clean_title("✳ Fix login loop"), "✳ Fix login loop");
    }
}
