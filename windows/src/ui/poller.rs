//! Finds the agent in each tab off the UI thread: every second for native tabs (the process
//! tree), every two seconds per WSL distro (`wsl::POLL_SCRIPT`), plus each tab's git branch.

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
    pub wsl_distro: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Detected {
    pub agent: Option<&'static str>,
    pub pids: Vec<u32>,
    pub agent_pids: Vec<u32>,
    pub cwd: Option<String>,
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
                let mut wsl_last: Option<Instant> = None;
                let mut wsl_found: HashMap<String, wsl::WslTab> = HashMap::new();
                loop {
                    let watch = me.watch.lock().unwrap().clone();
                    let mut found = HashMap::new();
                    if watch.iter().any(|w| w.wsl_distro.is_none()) {
                        let all = snapshot.refresh();
                        for w in watch.iter().filter(|w| w.wsl_distro.is_none()) {
                            found.insert(w.tab_id.clone(), native(&all, w.shell_pid));
                        }
                    }
                    if watch.iter().any(|w| w.wsl_distro.is_some()) && wsl_last.is_none_or(|t| t.elapsed() >= Duration::from_secs(2)) {
                        wsl_last = Some(Instant::now());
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

fn native(all: &[procs::Proc], shell: u32) -> Detected {
    let tab = procs::tab_processes(all, shell);
    let home = claude::home();
    let session = if tab.agent == Some("claude") { claude::session_for(&home, &tab.agent_pids) } else { None };
    // Only a conversation with a transcript can be copied for ask_session.
    let conversation = session.as_ref().map(|s| s.0.clone()).filter(|id| claude::transcript_exists(&home, id));
    Detected {
        agent: tab.agent,
        branch: tab.cwd.as_deref().and_then(|c| gitinfo::branch(std::path::Path::new(c))),
        running: tab.agent.is_some().then(|| Running { argv: tab.agent_argv, cwd: tab.cwd.clone().unwrap_or_default(), start: tab.agent_start }),
        cwd: tab.cwd,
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
    fn wsl_paths_read_through_the_share() {
        assert_eq!(readable_path("/home/me/r", Some("Ubuntu")), PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\r"));
        assert_eq!(readable_path("C:\\x", None), PathBuf::from("C:\\x"));
    }
}
