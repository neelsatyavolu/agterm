//! The bin folder put first on PATH in native tabs (copies of agterm-exec named after each
//! agent agterm gives MCP servers to) and the environment each tab's shell starts with.

use crate::{mcp, paths, profiles::Profile};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// The wrapper file name for `command`: `claude.exe` on Windows, `claude` elsewhere.
pub fn wrapper_name(command: &str) -> String {
    if cfg!(windows) { format!("{command}.exe") } else { command.to_string() }
}

/// Copies `exec` (agterm-exec) into `bin` once per supported agent and per agent in `also`, replacing
/// outdated copies and removing other agents' ones.
/// A copy in use by a running agent can't be replaced on Windows; it stays until next launch.
pub fn install(exec: &Path, bin: &Path, also: &[String]) -> std::io::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(bin)?;
    let source = std::fs::metadata(exec)?;
    let mut written = Vec::new();
    // agterm-exec under its own name starts the other agents with a first prompt; as agterm-remote
    // it runs commands on paired computers.
    let own: &[&str] = &["agterm-exec", crate::remote::PROGRAM];
    let wrapped = |id: &str| mcp::SUPPORTED.contains(&id) || also.iter().any(|a| a == id);
    for command in crate::agents::ALL.iter().filter(|k| !wrapped(k.id)).flat_map(|k| k.commands) {
        let _ = std::fs::remove_file(bin.join(wrapper_name(command)));
    }
    let commands = crate::agents::ALL.iter().filter(|k| wrapped(k.id)).map(|k| k.commands).chain([own]);
    for commands in commands {
        for command in commands {
            let target = bin.join(wrapper_name(command));
            let current = std::fs::metadata(&target).ok();
            if current.is_some_and(|m| m.len() == source.len() && m.modified().ok() >= source.modified().ok()) {
                continue;
            }
            let _ = std::fs::remove_file(&target);
            if std::fs::hard_link(exec, &target).is_err() {
                std::fs::copy(exec, &target)?;
            }
            written.push(target);
        }
    }
    Ok(written)
}

/// Where agterm-exec ships: next to agterm itself.
pub fn exec_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let path = exe.with_file_name(if cfg!(windows) { "agterm-exec.exe" } else { "agterm-exec" });
    path.exists().then_some(path)
}

/// What every tab's environment carries.
#[derive(Clone, Debug, Default)]
pub struct TabSetup {
    pub socket: String,
    pub node: Option<String>,
    pub mcp_dir: Option<String>,
    pub bin: PathBuf,
    pub wsl_dir: PathBuf,
}

/// Variables for a new tab's shell. WSL tabs pass theirs on through WSLENV (/u: Windows to
/// Linux only; /p: as a Linux path).
pub fn tab_env(profile: &Profile, tab_id: &str, setup: &TabSetup) -> HashMap<String, String> {
    let mut env = HashMap::new();
    env.insert("AGTERM_TAB_ID".into(), tab_id.into());
    env.insert("AGTERM_TEAM_SOCK".into(), setup.socket.clone());
    env.insert("TERM_PROGRAM".into(), "agterm".into());
    if profile.wsl_distro().is_some() {
        env.insert("AGTERM_WSL_DIR".into(), setup.wsl_dir.to_string_lossy().into_owned());
        let mut wslenv = "AGTERM_TAB_ID/u:AGTERM_TEAM_SOCK/u:AGTERM_WSL_DIR/up:TERM_PROGRAM/u".to_string();
        if let Ok(existing) = std::env::var("WSLENV") {
            if !existing.is_empty() {
                wslenv = format!("{wslenv}:{existing}");
            }
        }
        env.insert("WSLENV".into(), wslenv);
        return env;
    }
    env.insert("AGTERM_BIN".into(), setup.bin.to_string_lossy().into_owned());
    if let Some(node) = &setup.node {
        env.insert("AGTERM_NODE".into(), node.clone());
    }
    if let Some(dir) = &setup.mcp_dir {
        env.insert("AGTERM_MCP_DIR".into(), dir.clone());
    }
    if let Ok(state) = std::env::var("AGTERM_STATE_DIR") {
        env.insert("AGTERM_STATE_DIR".into(), state);
    }
    let separator = if cfg!(windows) { ";" } else { ":" };
    let path = std::env::var("PATH").unwrap_or_default();
    env.insert("PATH".into(), format!("{}{separator}{path}", setup.bin.display()));
    if cfg!(unix) {
        env.insert("TERM".into(), "xterm-256color".into());
        env.insert("COLORTERM".into(), "truecolor".into());
    }
    env
}

/// The default setup from agterm's folders.
pub fn default_setup(node: Option<PathBuf>) -> TabSetup {
    TabSetup {
        socket: paths::team_socket(),
        node: node.map(|n| n.to_string_lossy().into_owned()),
        mcp_dir: paths::mcp_dir().map(|d| d.to_string_lossy().into_owned()),
        bin: paths::bin_dir(),
        wsl_dir: paths::wsl_dir(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profiles::{wsl_profile, ProfileKind};

    #[test]
    fn native_tabs_get_the_bin_folder_first() {
        let profile = Profile { id: "cmd".into(), name: "cmd".into(), kind: ProfileKind::Native { program: "cmd.exe".into(), args: vec![] } };
        let setup = TabSetup { socket: "s".into(), bin: PathBuf::from("BIN"), ..Default::default() };
        let env = tab_env(&profile, "t1", &setup);
        assert!(env["PATH"].starts_with("BIN"));
        assert_eq!(env["AGTERM_TAB_ID"], "t1");
        assert!(!env.contains_key("WSLENV"));
    }

    #[test]
    fn wsl_tabs_pass_variables_through_wslenv() {
        let setup = TabSetup { socket: "s".into(), wsl_dir: PathBuf::from("C:\\agterm\\wsl"), ..Default::default() };
        let env = tab_env(&wsl_profile("Ubuntu"), "t2", &setup);
        assert!(env["WSLENV"].starts_with("AGTERM_TAB_ID/u:AGTERM_TEAM_SOCK/u:AGTERM_WSL_DIR/up"));
        assert!(!env.contains_key("PATH"));
    }

    #[test]
    fn installs_one_copy_per_agent_command() {
        let dir = tempfile::tempdir().unwrap();
        let exec = dir.path().join("agterm-exec");
        std::fs::write(&exec, b"binary").unwrap();
        let bin = dir.path().join("bin");
        let written = install(&exec, &bin, &[]).unwrap();
        assert!(written.iter().any(|p| p.ends_with(wrapper_name("claude"))));
        assert!(bin.join(wrapper_name("kilocode")).exists());
        // Up to date: nothing to do the second time.
        assert!(install(&exec, &bin, &[]).unwrap().is_empty());
        // Others only while they skip prompts.
        install(&exec, &bin, &["gemini".into()]).unwrap();
        assert!(bin.join(wrapper_name("gemini")).exists());
        install(&exec, &bin, &[]).unwrap();
        assert!(!bin.join(wrapper_name("gemini")).exists() && bin.join(wrapper_name("claude")).exists());
    }
}
