//! Finds the agent running in a native tab by walking the shell's child processes. On Windows a
//! shell has no "foreground process group", so the agent is the shallowest process under the
//! shell whose command line names one (`agents::agent_for_argv`).

use crate::agents;
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub argv: Vec<String>,
    pub cwd: Option<String>,
    /// Seconds since the epoch; guards against Windows reusing a dead parent's pid.
    pub start: u64,
}

/// What a tab is running, from its process tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TabProcesses {
    /// The agent's short name and the pids of its processes (the wrapper and the real CLI).
    pub agent: Option<&'static str>,
    pub agent_pids: Vec<u32>,
    /// The real CLI's command line and start (seconds since the epoch).
    pub agent_argv: Vec<String>,
    pub agent_start: u64,
    /// Every pid under the shell, the shell included: how a call's `callerPid` is matched.
    pub pids: Vec<u32>,
    /// The agent's folder, else the shell's.
    pub cwd: Option<String>,
}

/// The processes under `root` (inclusive), each with its depth, in breadth-first order.
pub fn descendants(procs: &[Proc], root: u32) -> Vec<(&Proc, usize)> {
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in procs {
        if let Some(parent) = p.parent.and_then(|pp| by_pid.get(&pp)) {
            if p.start >= parent.start && p.pid != parent.pid {
                children.entry(parent.pid).or_default().push(p);
            }
        }
    }
    let Some(root) = by_pid.get(&root) else { return Vec::new() };
    let mut out = vec![(*root, 0)];
    let mut i = 0;
    while i < out.len() && out.len() < 4096 {
        let (p, depth) = out[i];
        if let Some(kids) = children.get(&p.pid) {
            out.extend(kids.iter().map(|k| (*k, depth + 1)));
        }
        i += 1;
    }
    out
}

/// The agent in the tree under `shell`, if any, and the tree's pids. `folder` is where the shell
/// says it is, when it does.
pub fn tab_processes(procs: &[Proc], shell: u32, folder: Option<&str>) -> TabProcesses {
    let tree = descendants(procs, shell);
    let mut result = TabProcesses { pids: tree.iter().map(|(p, _)| p.pid).collect(), ..Default::default() };
    result.cwd = folder.map(String::from).or_else(|| tree.first().and_then(|(p, _)| p.cwd.clone()));
    let found = tree.iter().filter(|(p, d)| *d > 0 && agents::agent_for_argv(&p.argv).is_some()).min_by_key(|(_, d)| *d);
    if let Some((first, _)) = found {
        let agent = agents::agent_for_argv(&first.argv);
        result.agent = agent;
        // The agent and its own agent-named children (agterm's wrapper starts the real CLI).
        result.agent_pids = descendants(procs, first.pid)
            .into_iter()
            .filter(|(p, _)| agents::agent_for_argv(&p.argv) == agent)
            .map(|(p, _)| p.pid)
            .collect();
        let real = result.agent_pids.last().and_then(|pid| procs.iter().find(|p| p.pid == *pid));
        if let Some(cwd) = real.and_then(|p| p.cwd.clone()) {
            result.cwd = Some(cwd);
        }
        if let Some(real) = real {
            (result.agent_argv, result.agent_start) = (real.argv.clone(), real.start);
        }
    }
    result
}

/// Whether a process with this id is running.
pub fn is_running(pid: u32) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, ProcessRefreshKind::nothing());
    system.process(Pid::from_u32(pid)).is_some_and(|p| p.status() != sysinfo::ProcessStatus::Zombie)
}

/// Whether the process `pid` was started with `argument`.
pub fn has_argument(pid: u32, argument: &str) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, kind);
    system.process(Pid::from_u32(pid)).is_some_and(|p| p.cmd().iter().any(|a| a == argument))
}

/// Whether `pid` is a program from this one's own folder, started with `argument`.
pub fn is_ours(pid: u32, argument: &str) -> bool {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut system = System::new();
    let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).with_exe(UpdateKind::Always);
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(pid)]), true, kind);
    let folder = |exe: &std::path::Path| exe.parent().and_then(|dir| dir.canonicalize().ok());
    let Some(process) = system.process(Pid::from_u32(pid)) else { return false };
    let mine = std::env::current_exe().ok().and_then(|exe| folder(&exe));
    mine.is_some() && process.exe().and_then(folder) == mine && process.cmd().iter().skip(1).any(|a| a == argument)
}

pub fn has_children(pid: u32) -> bool {
    Snapshot::new().refresh().iter().any(|p| p.parent == Some(pid))
}

/// Ends a process and everything it started.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let _ = crate::node::hidden(&mut std::process::Command::new("taskkill")).args(["/F", "/T", "/PID", &pid.to_string()]).output();
    #[cfg(unix)]
    let _ = std::process::Command::new("pkill").args(["-P", &pid.to_string()]).output()
        .and_then(|_| std::process::Command::new("kill").arg(pid.to_string()).output());
}

/// Every process on the machine, read with sysinfo.
pub struct Snapshot {
    system: sysinfo::System,
}

impl Default for Snapshot {
    fn default() -> Self {
        Self::new()
    }
}

impl Snapshot {
    pub fn new() -> Self {
        Self { system: sysinfo::System::new() }
    }

    pub fn refresh(&mut self) -> Vec<Proc> {
        use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, UpdateKind};
        let kind = ProcessRefreshKind::nothing().with_cmd(UpdateKind::OnlyIfNotSet).with_cwd(UpdateKind::Always);
        self.system.refresh_processes_specifics(ProcessesToUpdate::All, true, kind);
        self.system
            .processes()
            .values()
            .map(|p| {
                let mut argv: Vec<String> = p.cmd().iter().map(|a| a.to_string_lossy().into_owned()).collect();
                if argv.is_empty() {
                    argv.push(p.name().to_string_lossy().into_owned());
                }
                Proc {
                    pid: p.pid().as_u32(),
                    parent: p.parent().map(|pp| pp.as_u32()),
                    argv,
                    cwd: p.cwd().map(|c| c.to_string_lossy().into_owned()).filter(|c| !c.is_empty()),
                    start: p.start_time(),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: u32, argv: &[&str], start: u64) -> Proc {
        Proc { pid, parent: Some(parent), argv: argv.iter().map(|s| s.to_string()).collect(), cwd: Some(format!("C:\\p{pid}")), start }
    }

    #[test]
    fn finds_the_shallowest_agent() {
        let procs = vec![
            p(10, 1, &["pwsh.exe"], 5),
            p(11, 10, &["C:\\agterm\\bin\\claude.exe"], 6),
            p(12, 11, &["C:\\Users\\me\\.local\\bin\\claude.exe", "--mcp-config", "x"], 6),
            p(13, 12, &["node.exe", "C:\\agterm\\mcp\\agterm-mcp.bundle.mjs"], 7),
            p(14, 13, &["codex.exe", "exec"], 8),
            p(20, 1, &["codex.exe"], 5),
        ];
        let tab = tab_processes(&procs, 10, None);
        assert_eq!(tab.agent, Some("claude"));
        assert_eq!(tab.agent_pids, vec![11, 12]);
        assert_eq!(tab.pids, vec![10, 11, 12, 13, 14]);
        assert_eq!(tab.cwd.as_deref(), Some("C:\\p12"));
    }

    #[test]
    fn a_shell_alone_has_no_agent() {
        let procs = vec![p(10, 1, &["cmd.exe"], 5), p(11, 10, &["ping.exe"], 6)];
        let tab = tab_processes(&procs, 10, None);
        assert_eq!(tab.agent, None);
        assert_eq!(tab.cwd.as_deref(), Some("C:\\p10"));
        assert_eq!(tab_processes(&procs, 10, Some("D:\\app")).cwd.as_deref(), Some("D:\\app"), "PowerShell says where it is");
        assert!(tab_processes(&procs, 99, None).pids.is_empty());
    }

    #[test]
    fn ignores_children_older_than_a_reused_parent_pid() {
        let procs = vec![p(10, 1, &["pwsh.exe"], 50), p(11, 10, &["claude.exe"], 6)];
        assert_eq!(tab_processes(&procs, 10, None).agent, None);
    }
}
