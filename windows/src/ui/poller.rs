//! Finds the agent in each tab off the UI thread: every second for native tabs (the process
//! tree), every two seconds per WSL distro (`wsl::POLL_SCRIPT`), plus each tab's git branch. Less
//! often while the tabs are quiet: an agent that starts, works or quits prints something.

use crate::conversations::Running;
use crate::{claude, gitinfo, node, procs, wsl};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A tab the poller watches.
#[derive(Clone, Debug)]
pub struct Watch {
    pub tab_id: String,
    pub shell_pid: u32,
    /// Where the shell says it is.
    pub folder: Option<String>,
    pub wsl_distro: Option<String>,
    /// When it last printed something or you typed in it.
    pub last_active: Option<Instant>,
}

/// Tabs are quiet once nothing has happened in them for this long.
const SETTLED: Duration = Duration::from_secs(10);
const NATIVE: Pace = Pace { active: Duration::from_millis(900), quiet: Duration::from_secs(5) };
const WSL: Pace = Pace { active: Duration::from_secs(2), quiet: Duration::from_secs(5) };

/// How long to leave between two looks at the tabs.
struct Pace {
    active: Duration,
    quiet: Duration,
}

/// The last look at the native tabs, or at the WSL ones.
#[derive(Default)]
struct Look {
    at: Option<Instant>,
    tabs: Vec<String>,
}

impl Look {
    /// Whether to look again, noting that it's being done. While an agent says it's `busy`, tabs aren't
    /// quiet: that word is in a file, and can change without anything being printed.
    fn due(&mut self, watch: &[&Watch], busy: bool, pace: &Pace, now: Instant) -> bool {
        let tabs: Vec<String> = watch.iter().map(|w| w.tab_id.clone()).collect();
        let quiet = !busy && watch.iter().all(|w| w.last_active.is_none_or(|t| now.saturating_duration_since(t) > SETTLED));
        let wait = if quiet { pace.quiet } else { pace.active };
        let due = !tabs.is_empty() && (tabs != self.tabs || self.at.is_none_or(|at| now.saturating_duration_since(at) >= wait));
        if due {
            *self = Look { at: Some(now), tabs };
        }
        due
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detected {
    pub agent: Option<&'static str>,
    pub pids: Vec<u32>,
    pub agent_pids: Vec<u32>,
    pub cwd: Option<String>,
    /// Only the shell is running.
    pub at_prompt: bool,
    pub conversation: Option<String>,
    pub busy: Option<bool>,
    pub branch: Option<String>,
    /// Its command line, folder and start.
    pub running: Option<Running>,
    /// The home folder its conversations are in, as Windows reads it.
    pub home: PathBuf,
}

#[derive(Default)]
pub struct Poller {
    pub watch: Mutex<Vec<Watch>>,
    pub found: Mutex<HashMap<String, Detected>>,
}

/// The folder as Windows reads it: WSL paths through \\wsl.localhost\<distro>.
fn readable_path(cwd: &str, distro: Option<&str>) -> PathBuf {
    match distro {
        Some(d) if cwd.starts_with('/') => crate::paths::from_wsl(cwd, d),
        _ => PathBuf::from(cwd),
    }
}

impl Poller {
    pub fn start(repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<Poller> {
        let poller = Arc::new(Poller::default());
        let me = poller.clone();
        std::thread::Builder::new()
            .name("tab-poller".into())
            .spawn(move || {
                let mut snapshot = procs::Snapshot::new();
                let (mut native_look, mut wsl_look) = (Look::default(), Look::default());
                let mut native_found: HashMap<String, Detected> = HashMap::new();
                let mut wsl_found: HashMap<String, wsl::WslTab> = HashMap::new();
                loop {
                    let watch = me.watch.lock().unwrap().clone();
                    let mut found = HashMap::new();
                    let (in_wsl, here): (Vec<&Watch>, Vec<&Watch>) = watch.iter().partition(|w| w.wsl_distro.is_some());
                    if native_look.due(&here, native_found.values().any(|d| d.busy == Some(true)), &NATIVE, Instant::now()) {
                        let all = snapshot.refresh();
                        native_found = here.iter().map(|w| (w.tab_id.clone(), native(&all, w))).collect();
                    }
                    found.extend(here.iter().filter_map(|w| Some((w.tab_id.clone(), native_found.get(&w.tab_id)?.clone()))));
                    let busy = wsl_found.values().any(|t| matches!(t.claude_session, Some((_, Some(true)))));
                    if wsl_look.due(&in_wsl, busy, &WSL, Instant::now()) {
                        wsl_found = poll_wsl(&watch);
                    }
                    for w in &watch {
                        if let Some(distro) = &w.wsl_distro {
                            let t = wsl_found.get(&w.tab_id).cloned().unwrap_or_default();
                            found.insert(w.tab_id.clone(), Detected {
                                agent: t.agent,
                                pids: vec![],
                                agent_pids: vec![],
                                branch: t.cwd.as_deref().and_then(|c| gitinfo::branch(&readable_path(c, Some(distro)))),
                                cwd: t.cwd,
                                at_prompt: t.at_prompt,
                                conversation: t.claude_session.as_ref().map(|s| s.0.clone()),
                                busy: t.claude_session.and_then(|s| s.1),
                                running: t.running,
                                home: readable_path(&t.home, Some(distro)),
                            });
                        }
                    }
                    let changed = *me.found.lock().unwrap() != found;
                    *me.found.lock().unwrap() = found;
                    if changed {
                        repaint();
                    }
                    std::thread::sleep(Duration::from_secs(1));
                }
            })
            .expect("poller thread");
        poller
    }
}

fn native(all: &[procs::Proc], watch: &Watch) -> Detected {
    let tab = procs::tab_processes(all, watch.shell_pid, watch.folder.as_deref());
    let home = claude::home();
    let session = if tab.agent == Some("claude") { claude::session_for(&home, &tab.agent_pids) } else { None };
    // Only a conversation with a transcript can be copied for ask_session.
    let conversation = session.as_ref().map(|s| s.0.clone()).filter(|id| claude::transcript_exists(&home, id));
    Detected {
        agent: tab.agent,
        branch: tab.cwd.as_deref().and_then(|c| gitinfo::branch(std::path::Path::new(c))),
        running: tab.agent.is_some().then(|| Running { pids: tab.agent_pids.clone(), argv: tab.agent_argv, cwd: tab.cwd.clone().unwrap_or_default(), start: tab.agent_start, ..Running::default() }),
        cwd: tab.cwd,
        at_prompt: tab.pids.len() == 1,
        pids: tab.pids,
        agent_pids: tab.agent_pids,
        conversation,
        busy: session.and_then(|s| s.1),
        home,
    }
}

/// One poll script run per distro with tabs open.
fn poll_wsl(watch: &[Watch]) -> HashMap<String, wsl::WslTab> {
    let mut distros: Vec<&str> = watch.iter().filter_map(|w| w.wsl_distro.as_deref()).collect();
    distros.sort();
    distros.dedup();
    let mut out = HashMap::new();
    for distro in distros {
        let run = node::hidden(&mut std::process::Command::new("wsl.exe"))
            .args(["-d", distro, "-e", "sh", "-c", wsl::POLL_SCRIPT])
            .stdin(std::process::Stdio::null())
            .output();
        if let Ok(o) = run {
            out.extend(wsl::parse_poll(&String::from_utf8_lossy(&o.stdout)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_tabs_are_looked_at_less() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let tab = |id: &str, active: u64| Watch { tab_id: id.into(), shell_pid: 1, folder: None, wsl_distro: None, last_active: Some(at(active)) };
        let (mut look, a) = (Look::default(), tab("a", 0));
        assert!(!look.due(&[], false, &NATIVE, at(0)), "no tabs, nothing to look for");
        assert!(look.due(&[&a], false, &NATIVE, at(0)));
        assert!(look.due(&[&a], false, &NATIVE, at(1)));
        assert!(look.due(&[&a], false, &NATIVE, at(11)));
        assert!(!look.due(&[&a], false, &NATIVE, at(12)), "quiet for over ten seconds");
        assert!(look.due(&[&a], true, &NATIVE, at(12)), "its agent is busy");
        assert!(look.due(&[&tab("a", 13)], false, &NATIVE, at(13)), "it printed something");
        assert!(look.due(&[&a], false, &NATIVE, at(18)), "still looked at now and then");
        assert!(look.due(&[&a, &tab("b", 0)], false, &NATIVE, at(19)), "a new tab");
    }

    #[test]
    fn wsl_paths_read_through_the_share() {
        assert_eq!(readable_path("/home/me/r", Some("Ubuntu")), PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\r"));
        assert_eq!(readable_path("C:\\x", None), PathBuf::from("C:\\x"));
    }
}
