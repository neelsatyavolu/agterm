//! The agent wrapper. agterm puts copies of `agterm-exec.exe` named `claude.exe`, `codex.exe`, …
//! first on PATH in its native tabs; each finds the real CLI further down PATH, works out
//! agterm's extra arguments (`launch::plan`) and runs it, passing its exit code back. Windows has
//! no exec(), so the wrapper waits; it ignores Ctrl+C, which the agent in the same console gets.
//! (Exe copies, not .cmd scripts: a batch file would ask "Terminate batch job (Y/N)?" on every
//! Ctrl+C the agent is sent, and can't pass JSON arguments safely.)

use crate::remote::{self, computers};
use crate::{agents, agterm_mcp, launch, memory, mcp, node, paths, permissions};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs the wrapper; returns the exit code.
pub fn run(argv0: &str, mut args: Vec<String>) -> i32 {
    let mut agent = agents::program_stem(argv0);
    if agent == remote::PROGRAM {
        return remote::run(&args);
    }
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
    let batch = node::is_batch(&real);
    if let Err(e) = add_prompt(&agent, &mut args, batch) {
        eprintln!("agterm: {e}");
        return 2;
    }
    let kind = agents::ALL.iter().find(|k| k.commands.contains(&agent.as_str())).map_or(agent.as_str(), |k| k.id);
    if permissions::is_on(kind) {
        args = permissions::skipping(kind, args);
    }
    let mut command = Command::new(&real);
    let interactive = !matches!(kind, "pi" | "omp") || (std::io::stdin().is_terminal() && std::io::stdout().is_terminal());
    if interactive && std::env::var("AGTERM_MCP").as_deref() != Ok("0") {
        let ctx = context(kind, batch);
        let plan = launch::plan(kind, &args, &ctx, |text| instructions_file(&ctx.tab_id, text));
        if let Some(plan) = plan {
            args = plan.args;
            if kind == "opencode" {
                args = mcp::opencode_args(args, node::program_version(&real));
            }
            for (key, value) in plan.env {
                let value = match std::env::var(&key) {
                    Ok(existing) if !existing.is_empty() && mcp::inline_config_variable(kind) == Some(&key) => merge_inline(&existing, &value),
                    _ => Some(value),
                };
                if let Some(value) = value {
                    command.env(key, value);
                }
            }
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

/// Puts the first prompt from `--agterm-prompt-file <path>` (a tab an agent opened) where `agent` takes it.
fn add_prompt(agent: &str, args: &mut Vec<String>, batch: bool) -> Result<(), String> {
    let Some(at) = args.iter().position(|a| a == agterm_mcp::PROMPT_FLAG) else { return Ok(()) };
    let file = PathBuf::from(args.get(at + 1).ok_or("the prompt's file is missing")?);
    args.drain(at..at + 2);
    let text = std::fs::read_to_string(&file).map_err(|e| format!("couldn't read {}: {e}", file.display()))?;
    let prompt = agterm_mcp::prompt_argument(&text, &file, batch);
    args.extend(agterm_mcp::prompt_args(agent, &prompt).ok_or_else(|| format!("{agent} doesn't take a first prompt"))?);
    Ok(())
}

/// The tab's context from the variables agterm gave its shell.
fn context(agent: &str, batch: bool) -> launch::Context {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    let mcp_dir = var("AGTERM_MCP_DIR").map(PathBuf::from).or_else(paths::mcp_dir);
    let cwd = std::env::current_dir().unwrap_or_default();
    let want_memory = var("AGTERM_MEMORY").as_deref() != Some("0");
    launch::Context {
        tab_id: var("AGTERM_TAB_ID").unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        socket: var("AGTERM_TEAM_SOCK").unwrap_or_else(paths::team_socket),
        node: var("AGTERM_NODE").filter(|n| Path::new(n).exists()),
        bundle: mcp_dir.map(|d| d.join(paths::MCP_BUNDLE)).filter(|p| p.exists()).map(|p| p.to_string_lossy().into_owned()),
        memory: if want_memory { memory::project(&cwd, &paths::projects_dir(), |d| d.join(".git").exists()) } else { None },
        memory_env: Default::default(),
        configured: configured_servers(agent, &cwd),
        computers: computers::named(),
        batch,
    }
}

/// OpenCode and Kilo may already have inline settings. Leave unrecognised
/// formats alone, and preserve unrelated servers and instruction files.
fn merge_inline(existing: &str, added: &str) -> Option<String> {
    let mut config = serde_json::from_str::<serde_json::Value>(existing).ok()?.as_object()?.clone();
    let extra = serde_json::from_str::<serde_json::Value>(added).ok()?;
    config.entry("mcp").or_insert_with(|| serde_json::json!({})).as_object_mut()?.extend(extra["mcp"].as_object()?.clone());
    if let Some(files) = extra["instructions"].as_array() {
        config.entry("instructions").or_insert_with(|| serde_json::json!([])).as_array_mut()?.extend(files.iter().cloned());
    }
    serde_json::to_string(&config).ok()
}

/// MCP servers the user already gave this agent, for the server's name and the instructions.
fn configured_servers(agent: &str, cwd: &Path) -> Vec<String> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let (global, local) = mcp::config_files(agent);
    let mut paths = match (agent, std::env::var_os("CODEX_HOME"), std::env::var_os("CLAUDE_CONFIG_DIR")) {
        ("codex", Some(dir), _) => vec![PathBuf::from(dir).join("config.toml")],
        ("claude", _, Some(dir)) => vec![PathBuf::from(dir).join(".claude.json")],
        _ => global.iter().map(|file| home.join(file)).collect(),
    };
    paths.extend(cwd.ancestors().flat_map(|dir| local.iter().map(move |file| dir.join(file))));
    let mut names = Vec::new();
    for file in paths {
        if let Ok(text) = std::fs::read_to_string(file) {
            names.extend(server_names(agent, cwd, &text));
        }
    }
    if let Some(content) = mcp::inline_config_variable(agent).and_then(|key| std::env::var(key).ok()) {
        names.extend(server_names(agent, cwd, &content));
    }
    names
}

fn server_names(agent: &str, cwd: &Path, text: &str) -> Vec<String> {
    if agent == "codex" {
        return mcp::codex_server_names(text);
    }
    let key = match agent {
        "opencode" | "kilo" => "mcp",
        "amp" => "amp.mcpServers",
        _ => "mcpServers",
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
        // JSONC settings may contain comments or trailing commas. Check only
        // the two relevant keys, skipping commented-out registrations.
        return text.lines().map(str::trim_start)
            .filter(|line| !line.starts_with(['/', '*']))
            .flat_map(|line| ["agterm", agterm_mcp::RETIRED_MEMORY].into_iter().filter(move |name| {
                line.split_once(&format!("\"{name}\"")).is_some_and(|(_, rest)| rest.trim_start().starts_with(':'))
            }))
            .map(String::from).collect();
    };
    let mut names = Vec::new();
    let mut collect = |config: &serde_json::Value| {
        if let Some(servers) = config[key].as_object() {
            names.extend(servers.keys().cloned());
        }
    };
    collect(&value);
    if agent == "claude" {
        for (folder, project) in value["projects"].as_object().into_iter().flatten() {
            if cwd.starts_with(folder) {
                collect(project);
            }
        }
    }
    names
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_global_and_local_memory_only_for_this_project() {
        let cwd = Path::new("/repo/sub");
        let old = "agmux-memory";
        let config = r#"{"projects":{"/repo":{"mcpServers":{"agmux-memory":{}}}}}"#;
        assert_eq!(server_names("claude", cwd, config), [old]);
        assert!(server_names("claude", Path::new("/repo-other"), config).is_empty());
        assert_eq!(server_names("codex", cwd, "[mcp_servers.'agmux-memory'] # user"), [old]);
        assert_eq!(server_names("amp", cwd, r#"{"amp.mcpServers":{"agmux-memory":{}}}"#), [old]);
        assert_eq!(server_names("opencode", cwd, r#"{"mcp":{"agmux-memory":{},}}"#), [old]);
        assert!(server_names("opencode", cwd, "{\n // \"agmux-memory\": {}\n}").is_empty());
        assert_eq!(server_names("kilo", cwd, r#"{"mcp":{"agmux-memory":{}}}"#), [old]);
    }

    #[test]
    fn inline_merge_keeps_other_servers_and_settings() {
        let user = r#"{"model":"keep","instructions":["a"],"mcp":{"agmux-memory":{"command":"old"},"other":{}}}"#;
        let extra = r#"{"instructions":["b"],"mcp":{"agmux-memory":{"command":"new"},"agterm":{}}}"#;
        let merged: serde_json::Value = serde_json::from_str(&merge_inline(user, extra).unwrap()).unwrap();
        assert_eq!(merged["model"], "keep");
        assert_eq!(merged["instructions"], serde_json::json!(["a","b"]));
        assert_eq!(merged["mcp"].as_object().unwrap().len(), 3);
        assert_eq!(merged["mcp"]["agmux-memory"]["command"], "new");
        assert_eq!(merge_inline("invalid", extra), None);
    }

    #[test]
    fn the_prompt_file_becomes_the_agents_first_prompt() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("p.txt");
        std::fs::write(&file, "fix \"it\"\nnow").unwrap();
        let mut args = vec![agterm_mcp::PROMPT_FLAG.to_string(), file.to_string_lossy().into_owned()];
        add_prompt("gemini", &mut args, false).unwrap();
        assert_eq!(args, ["-i", "fix \"it\"\nnow"]);
        let mut missing = vec![agterm_mcp::PROMPT_FLAG.to_string(), "nope".into()];
        assert!(add_prompt("claude", &mut missing, false).is_err());
        let mut none = vec!["--resume".to_string()];
        add_prompt("claude", &mut none, false).unwrap();
        assert_eq!(none, ["--resume"]);
    }
}
