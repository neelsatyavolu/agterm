//! "Let my other computers run tasks on this PC": agterm-worker's listener, run by agterm itself as a second,
//! windowless process (`agterm.exe --worker`) that starts when you sign in, so it answers with the
//! window closed. It keeps agterm-worker.exe's settings file, so a code paired with that program
//! still works, and takes its place: turning this on stops the old program and removes it.

use agterm_worker::{builtin, config, server};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub const FLAG: &str = "--worker";
const RUNNING_FILE: &str = "worker-running.json";
const START_LIMIT: Duration = Duration::from_secs(5);

/// What the running worker says about itself, so a newer agterm knows to restart it.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Running {
    pid: u32,
    version: String,
}

/// Runs the worker, or one of its built-in commands, when that's what the arguments ask for.
pub fn run_if_asked(args: &[String]) -> Option<i32> {
    match args.get(1).map(String::as_str) {
        Some("--builtin") => Some(builtin::run(&args[2..])),
        Some(FLAG) => {
            let me = Running { pid: std::process::id(), version: crate::VERSION.into() };
            let _ = std::fs::write(config::dir().join(RUNNING_FILE), serde_json::to_vec(&me).unwrap_or_default());
            Some(server::run(Some(std::sync::Arc::new(crate::mac_view::PcTabs))).map_or(1, |()| 0))
        }
        _ => None,
    }
}

/// A run with its own state (a self-test) keeps the worker to that folder: another port, no
/// sign-in entry, and the PC's real worker left alone.
fn is_private() -> bool {
    std::env::var_os("AGTERM_STATE_DIR").is_some_and(|d| !d.is_empty())
}

/// Before anything else reads the worker's folder.
pub fn set_up_folder() {
    if is_private() && std::env::var_os("AGTERM_WORKER_DIR").is_none() {
        std::env::set_var("AGTERM_WORKER_DIR", crate::paths::data_dir().join("worker"));
    }
}

fn settings() -> Result<config::Config, String> {
    let dir = config::dir();
    let port = if is_private() { free_port() } else { config::DEFAULT_PORT };
    config::load_or_create_on(&dir, port).map_err(|e| format!("Couldn't read the pairing code in {}: {e}", dir.display()))
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(config::DEFAULT_PORT)
}

/// The code to paste in Settings → Macs & PCs on a Mac.
pub fn pairing_code() -> Result<String, String> {
    settings().map(|c| config::code(&config::pairing(&c)))
}

/// A new code; Macs with the old one have to be paired again.
pub fn new_code() -> Result<(), String> {
    config::new_code(&config::dir()).map(|_| ()).map_err(|e| e.to_string())
}

/// Whether the separate agterm-worker.exe is on this PC, still doing the job.
pub fn has_separate_program() -> bool {
    #[cfg(windows)]
    {
        !is_private() && agterm_worker::windows::is_installed()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

fn running(dir: &Path) -> Option<Running> {
    let r: Running = serde_json::from_slice(&std::fs::read(dir.join(RUNNING_FILE)).ok()?).ok()?;
    // The pid may belong to something else by now.
    crate::procs::has_argument(r.pid, FLAG).then_some(r)
}

pub fn is_running() -> bool {
    running(&config::dir()).is_some()
}

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

fn start() -> Result<(), String> {
    #[cfg(windows)]
    agterm_worker::windows::start_detached(&exe()?, FLAG)?;
    #[cfg(not(windows))]
    std::process::Command::new(exe()?).arg(FLAG).spawn().map_err(|e| e.to_string())?;
    let (port, started) = (settings()?.port, Instant::now());
    while started.elapsed() < START_LIMIT {
        if std::net::TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(format!("It didn't start: port {port} may be in use by another program."))
}

fn stop() {
    if let Some(r) = running(&config::dir()) {
        crate::procs::kill_tree(r.pid);
    }
    let _ = std::fs::remove_file(config::dir().join(RUNNING_FILE));
}

/// Turns it on: starts now and whenever you sign in.
pub fn enable() -> Result<(), String> {
    settings()?;
    #[cfg(windows)]
    if !is_private() {
        agterm_worker::windows::start_at_login(&exe()?, FLAG)?;
        agterm_worker::windows::retire();
    }
    stop();
    start()
}

pub fn disable() {
    #[cfg(windows)]
    if !is_private() {
        agterm_worker::windows::remove_from_login();
    }
    stop();
}

/// At launch, with it turned on: starts it if it isn't running, and restarts one from before an
/// update unless it's in the middle of a task.
pub fn keep_current() -> Result<(), String> {
    match running(&config::dir()) {
        Some(r) if r.version == crate::VERSION || crate::procs::has_children(r.pid) => Ok(()),
        Some(_) => {
            stop();
            start()
        }
        None => enable(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stale_pid_is_not_a_running_worker() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(running(dir.path()), None);
        let me = Running { pid: std::process::id(), version: "1".into() };
        std::fs::write(dir.path().join(RUNNING_FILE), serde_json::to_vec(&me).unwrap()).unwrap();
        assert_eq!(running(dir.path()), None, "this test isn't a worker");
    }
}
