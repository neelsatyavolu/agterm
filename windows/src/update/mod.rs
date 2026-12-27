//! Automatic updates: looks at the signed feed (`feed`) shortly after launch and once a day,
//! offers a newer release, and on your say-so downloads it, puts it in place (`install`) and
//! starts the new version. Nothing is installed without a click.

pub mod feed;
pub mod install;
pub mod version;

use feed::Release;
use std::io::Read;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use version::Version;

const FIRST_CHECK: Duration = Duration::from_secs(20);
const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);
/// A release is about 6 MB; anything far larger isn't one.
const MAX_DOWNLOAD: u64 = 200_000_000;
/// The new version waits for the old one to quit, so they never share the socket or saved tabs.
const WAIT_FLAG: &str = "--after-update";
const WAIT_LIMIT: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    /// Not checked yet, or nothing newer; when it was last checked.
    Current(Option<Instant>),
    Checking,
    Available(Release),
    /// Bytes so far.
    Downloading(Release, u64),
    /// In place: the app should quit, and the new version is waiting for that.
    Restarting,
    Failed(String),
}

pub struct Updater {
    state: Mutex<State>,
    pub automatic: AtomicBool,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

/// The app's folder and program name.
fn app() -> Option<(PathBuf, String)> {
    let exe = std::env::current_exe().ok()?;
    Some((exe.parent()?.to_path_buf(), exe.file_name()?.to_string_lossy().into_owned()))
}

/// The feed's release if it's newer than `current`.
fn newer(release: Release, current: &str) -> Option<Release> {
    (Version::parse(&release.version)? > Version::parse(current)?).then_some(release)
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new().timeout_connect(Duration::from_secs(15)).timeout_read(Duration::from_secs(60)).build()
}

fn check() -> Result<Option<Release>, String> {
    let reply = agent().get(feed::FEED_URL).call().map_err(|e| match e {
        ureq::Error::Status(code, _) => format!("The update feed answered HTTP {code}."),
        _ => "Couldn't reach GitHub to check for updates.".to_string(),
    })?;
    let body = reply.into_string().map_err(|e| e.to_string())?;
    Ok(newer(feed::verify(&body, feed::PUBLIC_KEY)?, crate::VERSION))
}

impl Updater {
    pub fn start(automatic: bool, repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<Updater> {
        let updater = Arc::new(Updater { state: Mutex::new(State::Current(None)), automatic: AtomicBool::new(automatic), repaint });
        if let Some((dir, _)) = app() {
            std::thread::spawn(move || install::clean(&dir));
        }
        let me = updater.clone();
        std::thread::spawn(move || {
            // For trying an update end to end: checks at once and installs what it finds.
            if std::env::var_os("AGTERM_UPDATE_TEST").is_some() {
                me.check_now(false);
                println!("update: {:?}", me.state());
                if let State::Available(release) = me.state() {
                    me.install(release);
                }
                return;
            }
            std::thread::sleep(FIRST_CHECK);
            loop {
                if me.automatic.load(Ordering::Relaxed) && matches!(me.state(), State::Current(_) | State::Failed(_)) {
                    me.check_now(true);
                }
                std::thread::sleep(CHECK_INTERVAL);
            }
        });
        updater
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    pub fn set(&self, state: State) {
        *self.state.lock().unwrap() = state;
        (self.repaint)();
    }

    /// Moves to `next` unless an update is being checked for or installed: two at once would share files.
    fn begin(&self, next: State) -> bool {
        let mut state = self.state.lock().unwrap();
        if matches!(*state, State::Checking | State::Downloading(..) | State::Restarting) {
            return false;
        }
        *state = next;
        drop(state);
        (self.repaint)();
        true
    }

    /// Checks on this thread. A background check that fails says nothing: the PC may be offline.
    pub fn check_now(&self, quiet: bool) {
        if !self.begin(State::Checking) {
            return;
        }
        self.set(match check() {
            Ok(Some(release)) => State::Available(release),
            Ok(None) => State::Current(Some(Instant::now())),
            Err(_) if quiet => State::Current(None),
            Err(e) => State::Failed(e),
        });
    }

    pub fn check_in_background(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || me.check_now(false));
    }

    /// Downloads and installs `release`, then starts it; the window quits when it sees Restarting.
    pub fn install(self: &Arc<Self>, release: Release) {
        if !self.begin(State::Downloading(release.clone(), 0)) {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let result = me.download(&release).and_then(|zip| {
                install::check(&zip, release.size, &release.sha256)?;
                let (dir, program) = app().ok_or("agterm can't tell where it's installed.")?;
                install::install(&zip, &dir, &program)?;
                Command::new(dir.join(&program)).arg(WAIT_FLAG).arg(std::process::id().to_string()).spawn()
                    .map_err(|e| format!("The update is in place, but agterm couldn't restart: {e}"))
            });
            me.set(match result {
                Ok(_) => State::Restarting,
                Err(e) => State::Failed(e),
            });
        });
    }

    fn download(&self, release: &Release) -> Result<Vec<u8>, String> {
        if release.size > MAX_DOWNLOAD {
            return Err("The update is larger than expected.".into());
        }
        let failed = |e: String| format!("The download stopped: {e}");
        let reply = agent().get(&release.url).call().map_err(|e| failed(e.to_string()))?;
        let mut reader = reply.into_reader().take(release.size + 1);
        let mut out = Vec::with_capacity(release.size as usize);
        let mut chunk = vec![0; 128 * 1024];
        loop {
            match reader.read(&mut chunk).map_err(|e| failed(e.to_string()))? {
                0 => return Ok(out),
                n => out.extend(&chunk[..n]),
            }
            self.set(State::Downloading(release.clone(), out.len() as u64));
        }
    }
}

/// In the version an update started: waits for the old one to quit.
pub fn wait_for_old_version(args: &[String]) {
    let pid = args.iter().position(|a| a == WAIT_FLAG).and_then(|i| args.get(i + 1)).and_then(|p| p.parse::<u32>().ok());
    let Some(pid) = pid else { return };
    let started = Instant::now();
    while crate::procs::is_running(pid) && started.elapsed() < WAIT_LIMIT {
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_update_at_a_time() {
        let updater = Updater { state: Mutex::new(State::Current(None)), automatic: AtomicBool::new(false), repaint: Arc::new(|| {}) };
        assert!(updater.begin(State::Checking));
        assert!(!updater.begin(State::Checking));
        updater.set(State::Restarting);
        assert!(!updater.begin(State::Checking));
        updater.set(State::Failed("offline".into()));
        assert!(updater.begin(State::Checking));
    }

    #[test]
    fn offers_only_newer_releases() {
        let release = |v: &str| Release { version: v.into(), url: String::new(), size: 0, sha256: String::new(), notes: String::new() };
        assert!(newer(release("1.6.0"), "1.5.1").is_some());
        assert!(newer(release("1.5.1"), "1.5.1").is_none());
        assert!(newer(release("1.4.0"), "1.5.1").is_none());
        assert!(newer(release("junk"), "1.5.1").is_none());
        assert!(newer(release("1.6.0"), "1.6.0-beta.1").is_some());
    }
}
