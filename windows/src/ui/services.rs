//! Everything started once at launch besides the window: the agent wrappers and WSL scripts,
//! the local socket for agents, the tab poller, the Teams account, My machines and team sessions.

use super::facts::FactFinder;
use super::poller::Poller;
use super::tasks::Tasks;
use crate::board::BoardFile;
use crate::handlers::Handlers;
use crate::hub::Hub;
use crate::notify::Notifier;
use crate::persist::Settings;
use crate::profiles::Profile;
use crate::shims::{self, TabSetup};
use crate::teams::account::Account;
use crate::teams::machines::Machines;
use crate::teams::sessions::TeamSessions;
use crate::update::Updater;
use crate::wsl::scripts::{self, WindowsServer};
use crate::{answer, node, paths, remote, rpc};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub struct Services {
    pub hub: Arc<Hub>,
    pub poller: Arc<Poller>,
    pub facts: Arc<FactFinder>,
    pub account: Arc<Account>,
    pub machines: Arc<Machines>,
    pub team: Arc<TeamSessions>,
    pub notifier: Notifier,
    pub updater: Arc<Updater>,
    pub tasks: Tasks,
    pub setup: TabSetup,
    pub node: Option<PathBuf>,
    pub bundle: bool,
    /// Problems worth showing (a wrapper or socket that couldn't be set up).
    pub problems: Vec<String>,
}

impl Services {
    /// Whether `distro` can answer asks (Node.js 22+ inside it), checked once, off the UI thread,
    /// when its first tab opens (checking at launch would start every distro).
    pub fn check_wsl_node(&self, distro: &str) {
        if self.machines.wsl_node.lock().unwrap().contains_key(distro) {
            return;
        }
        self.machines.wsl_node.lock().unwrap().insert(distro.to_string(), false);
        let (m, distro) = (self.machines.clone(), distro.to_string());
        std::thread::spawn(move || {
            let ok = answer::wsl_has_node(&distro);
            m.wsl_node.lock().unwrap().insert(distro, ok);
        });
    }
}

/// The WSL scripts, which name the paired computers: again whenever those change.
pub fn write_wsl(setup: &TabSetup, skipping: &[String]) -> Result<(), String> {
    let remote = setup.bin.join(format!("{}{}", remote::PROGRAM, std::env::consts::EXE_SUFFIX));
    let server = match (&setup.node, paths::mcp_bundle()) {
        (Some(n), Some(b)) => paths::to_wsl_path(Path::new(n)).map(|wsl_node| WindowsServer {
            node: wsl_node,
            bundle: b.to_string_lossy().into_owned(),
            socket: setup.socket.clone(),
            projects: Some(paths::projects_dir().to_string_lossy().into_owned()),
            remote: remote.to_string_lossy().into_owned(),
            computers: remote::computers::named(),
        }),
        _ => None,
    };
    scripts::write_all(&setup.wsl_dir, server.as_ref(), paths::to_wsl_path(&remote).as_deref(), skipping)
        .map_err(|e| format!("Couldn't write the WSL scripts in {}: {e}", setup.wsl_dir.display()))
}

/// After "Skip permission prompts" changed: the next start of an agent follows it, in open tabs too.
pub fn apply_permissions(setup: &TabSetup, skipping: &[String], wsl: bool) -> Result<(), String> {
    crate::permissions::save(skipping).map_err(|e| format!("Couldn't save that setting: {e}"))?;
    if let Some(exec) = shims::exec_path() {
        shims::install(&exec, &setup.bin, skipping).map_err(|e| format!("Couldn't set up agent wrappers in {}: {e}", setup.bin.display()))?;
    }
    if wsl { write_wsl(setup, skipping) } else { Ok(()) }
}

pub fn start(repaint: Arc<dyn Fn() + Send + Sync>, settings: &Settings, profiles: &[Profile]) -> Services {
    let mut problems = Vec::new();
    // An elevated window owns a pipe that the normal worker and restored tabs cannot open.
    #[cfg(windows)]
    if unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() } != 0 {
        problems.push("Running as administrator can block Mac access and agent tools. Reopen agterm normally to reconnect.".into());
    }
    let node = node::find_node();
    let bundle = paths::mcp_bundle();
    let setup = shims::default_setup(node.clone());
    match shims::exec_path() {
        Some(exec) => {
            if let Err(e) = shims::install(&exec, &setup.bin, &settings.skip_permissions) {
                problems.push(format!("Couldn't set up agent wrappers in {}: {e}", setup.bin.display()));
            }
        }
        None => problems.push("agterm-exec is missing from agterm's folder, so agents don't get agterm's tools.".into()),
    }
    if profiles.iter().any(|p| p.wsl_distro().is_some()) {
        problems.extend(write_wsl(&setup, &settings.skip_permissions).err());
    }
    let hub = Hub::new();
    hub.set_waker(repaint.clone());
    let account = Account::load(settings.teams_name.clone(), settings.teams_email.clone());
    let machines = Machines::new(account.clone(), hub.clone(), node.clone(), settings.connect_machines);
    machines.start();
    let team = TeamSessions::start(machines.clone(), hub.clone(), settings.team.clone(), repaint.clone());
    let handlers = Arc::new(Handlers { hub: hub.clone(), board: BoardFile::new(paths::board_file()), machines: Some(machines.clone()), team: Some(team.clone()) });
    let handler: rpc::Handler = Arc::new(move |method, params| handlers.serve(method, params));
    if let Err(e) = rpc::serve(&setup.socket, handler) {
        problems.push(format!("Couldn't open agterm's socket {}: {e}", setup.socket));
    }
    let notifier = Notifier::new(repaint.clone());
    let updater = Updater::start(settings.check_updates, repaint.clone());
    let tasks = Tasks::start(settings.run_tasks, repaint.clone());
    let facts = FactFinder::start(repaint.clone());
    let poller = Poller::start(repaint);
    Services { hub, poller, facts, account, machines, team, notifier, updater, tasks, setup, node, bundle: bundle.is_some(), problems }
}
