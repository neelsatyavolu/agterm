//! One tab: its terminal, its profile and what agterm knows about the agent in it.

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
use crate::wire::Status;
use crate::{prompt, wsl};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long a new shell is quiet before its first command is typed.
const PROMPT_SETTLED: Duration = Duration::from_millis(400);

pub struct Tab {
    pub id: String,
    pub profile: Profile,
    /// The name you gave it (double-click the tab).
    pub name: Option<String>,
    pub term: Terminal,
    pub signals: Signals,
    pub status: Status,
    pub agent: Option<&'static str>,
    pub conversation: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub pids: Vec<u32>,
    pub running: Option<crate::conversations::Running>,
    pub facts: Facts,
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
            agent: None,
            conversation: None,
            cwd,
            branch: None,
            pids: Vec::new(),
            running: None,
            facts: Facts::default(),
            pending_command: None,
            restored_title: saved.and_then(|s| s.title.clone()),
        })
    }

    /// The tab's title: your name for it, else what the shell or agent set, else the profile's.
    pub fn title(&self) -> String {
        if let Some(name) = &self.name {
            return name.clone();
        }
        let set = self.term.title.as_deref().map(clean_title).filter(|t| !t.is_empty());
        set.or_else(|| self.restored_title.clone()).unwrap_or_else(|| self.profile.name.clone())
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
                self.signals = Signals { last_seen: self.signals.last_seen, ..Signals::default() };
            }
            self.agent = d.agent;
            self.running = d.running.clone();
            // Claude says which conversation it's in; for the others it's worked out (facts.rs).
            self.conversation = d.conversation.clone().or_else(|| self.facts.conversation.clone().filter(|_| d.agent.is_some() && d.agent != Some("claude")));
            self.signals.agent_busy = d.busy;
            self.pids = d.pids.clone();
            if d.cwd.is_some() {
                self.cwd = d.cwd.clone();
            }
            self.branch = d.branch.clone();
        }
        self.signals.focused = focused;
        if focused {
            self.signals.last_seen = Some(now);
        }
        self.signals.last_output = self.term.last_output;
        self.signals.last_input = *self.term.last_input.lock().unwrap();
        self.signals.last_resize = self.term.last_resize;
        self.signals.prompt_visible = self.agent.is_some() && prompt::is_visible(&self.term.screen_lines());
        if status::is_working(&self.signals, now) {
            self.signals.last_working = Some(now);
        }
        self.status = if self.agent.is_some() { status::status(&self.signals, now) } else { Status::Idle };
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
            usage: self.facts.usage.clone(),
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
        }
    }
}

/// The line that brings back the conversation a saved tab had, if its agent can do that.
pub fn resume_line(saved: &SavedTab) -> Option<String> {
    let id = saved.conversation.as_deref().filter(|c| c.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))?;
    match saved.agent.as_deref()? {
        "claude" => Some(format!("claude --resume {id}")),
        "codex" => Some(format!("codex resume {id}")),
        "grok" => Some(format!("grok --resume {id}")),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resumes_a_conversation() {
        let saved = |agent: &str, id: &str| SavedTab {
            id: "t".into(), profile: "cmd".into(), name: None, title: None, cwd: None,
            agent: Some(agent.into()), conversation: Some(id.into()),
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
