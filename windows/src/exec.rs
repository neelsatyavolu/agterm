//! The agent wrapper. agterm puts copies of `agterm-exec.exe` named `claude.exe`, `codex.exe`, …
//! first on PATH in its native tabs; each finds the real CLI further down PATH, works out
//! agterm's extra arguments (`launch::plan`) and runs it, passing its exit code back. Windows has
//! no exec(), so the wrapper waits; it ignores Ctrl+C, which the agent in the same console gets.
//! (Exe copies, not .cmd scripts: a batch file would ask "Terminate batch job (Y/N)?" on every
//! Ctrl+C the agent is sent, and can't pass JSON arguments safely.)

use crate::{agents, launch, memory, mcp, node, paths};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs the wrapper; returns the exit code.
pub fn run(argv0: &str, mut args: Vec<String>) -> i32 {
    let mut agent = agents::program_stem(argv0);
    if agent == "agterm-exec" {
        if args.is_empty() {
            eprintln!("usage: agterm-exec <agent> [arguments…]");
            return 2;
        }
        agent = args.remove(0);
    }
    let bin = std::env::var_os("AGTERM_BIN").map(PathBuf::from).unwrap_or_else(paths::bin_dir);
    let path = std::env::var("PATH").unwrap_or_default();
    let Some(real) = node::find_on_path(&agent, &path, Some(&bin)) else {
        eprintln!("agterm: {agent} isn't installed (not found on PATH)");
        return 127;
    };
    let mut command = Command::new(&real);
    if std::env::var("AGTERM_MCP").as_deref() != Ok("0") {
        let ctx = context(&agent, node::is_batch(&real));
        let plan = launch::plan(&agent, &args, &ctx, |text| instructions_file(&ctx.tab_id, text));
        if let Some(plan) = plan {
            args = plan.args;
            command.envs(plan.env);
        }
    }
    match command.args(&args).spawn() {
        Ok(mut child) => {
            // After the spawn: a child inherits an ignored Ctrl+C on both Windows and Unix.
            ignore_ctrl_c();
            child.wait().ok().and_then(|s| s.code()).unwrap_or(1)
        }
        Err(e) => {
            eprintln!("agterm: couldn't start {}: {e}", real.display());
            126
        }
    }
}

/// The tab's context from the variables agterm gave its shell.
fn context(agent: &str, batch: bool) -> launch::Context {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let mcp_dir = var("AGTERM_MCP_DIR").map(PathBuf::from).or_else(paths::mcp_dir);
    let bundle = |name: &str| mcp_dir.as_ref().map(|d| d.join(name)).filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned());
    let cwd = std::env::current_dir().unwrap_or_default();
    let want_memory = var("AGTERM_MEMORY").as_deref() != Some("0");
    launch::Context {
        tab_id: var("AGTERM_TAB_ID").unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        socket: var("AGTERM_TEAM_SOCK").unwrap_or_else(paths::team_socket),
        node: var("AGTERM_NODE").filter(|n| Path::new(n).exists()),
        consult_bundle: bundle(paths::CONSULT_BUNDLE),
        memory_bundle: want_memory.then(|| bundle(paths::MEMORY_BUNDLE)).flatten(),
        memory: memory::project(&cwd, &paths::data_dir().join("projects"), |d| d.join(".git").exists()),
        configured: configured_servers(agent, &cwd),
        consult_env: Default::default(),
        batch,
    }
}

/// MCP servers the user already gave this agent, so agterm doesn't add a second copy.
fn configured_servers(agent: &str, cwd: &Path) -> Vec<String> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let keys = |path: PathBuf, pointer: &str| -> Vec<String> {
        let Ok(data) = std::fs::read(path) else { return Vec::new() };
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(&data) else { return Vec::new() };
        value.pointer(pointer).and_then(|v| v.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default()
    };
    match agent {
        "claude" => {
            let mut names = keys(home.join(".claude.json"), "/mcpServers");
            for dir in cwd.ancestors() {
                names.extend(keys(dir.join(".mcp.json"), "/mcpServers"));
            }
            names
        }
        "codex" => {
            let codex_home = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home.join(".codex"));
            mcp::codex_server_names(&std::fs::read_to_string(codex_home.join("config.toml")).unwrap_or_default())
        }
        _ => Vec::new(),
    }
}

/// The instructions as a file for one tab, for agents that read instruction files (OpenCode, Kilo).
fn instructions_file(tab: &str, text: &str) -> Option<PathBuf> {
    if text.is_empty() {
        return None;
    }
    let dir = paths::data_dir().join("mcp").join("instructions");
    std::fs::create_dir_all(&dir).ok()?;
    let name: String = tab.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let file = dir.join(format!("{name}.md"));
    std::fs::write(&file, format!("{text}\n")).ok()?;
    Some(file)
}

fn ignore_ctrl_c() {
    #[cfg(windows)]
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 1);
    }
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGINT, libc::SIG_IGN);
    }
}
