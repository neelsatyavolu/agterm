//! The extra arguments that give an agent agterm's MCP server,
//! ported from `Sources/AgTermCore/AgentLaunch.swift` and `AgentMCPLaunch.swift`: an inline
//! `--mcp-config` for Claude Code and Amp, `-c mcp_servers.<name>=…` for Codex, and an inline
//! config variable for OpenCode and Kilo, and a plugin folder (`--plugin-dir`) for Cursor Agent. The user's own config files are never changed.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::Path;

/// Agents agterm adds its server to.
pub const SUPPORTED: [&str; 8] = ["claude", "codex", "opencode", "kilo", "amp", "cursor-agent", "pi", "omp"];

/// Explicit extensions load even with -ne. Never add tools to a restricted
/// run or start the bridge in a machine-readable mode.
pub const PI_RESTRICTED: &[&str] = &["--no-extensions", "-ne", "--no-tools", "-nt", "--tools", "-t", "--mode", "--print", "-p",
                                     "--export", "--list-models", "--help", "-h", "--version", "-v"];

/// omp's runs without tools or a screen, which get nothing of agterm's.
pub const OMP_RESTRICTED: &[&str] = &["--no-tools", "--only-mcp", "--mode", "--print", "-p", "--export", "--alias", "--help", "-h",
                                      "--version", "-v"];

/// Config files relative to the user's home and each project folder, respectively.
/// WSL wrappers check the same paths inside the distro when the agent starts.
pub fn config_files(agent: &str) -> (&'static [&'static str], &'static [&'static str]) {
    match agent {
        "claude" => (&[".claude.json"], &[".mcp.json"]),
        "codex" => (&[".codex/config.toml"], &[".codex/config.toml"]),
        "cursor-agent" => (&[".cursor/mcp.json"], &[".cursor/mcp.json"]),
        "amp" => (&[".config/amp/settings.json", ".config/amp/settings.jsonc"], &[".amp/settings.json", ".amp/settings.jsonc"]),
        "omp" => (&[".omp/agent/mcp.json", ".omp/agent/.mcp.json"], &[".omp/mcp.json", ".omp/.mcp.json", "mcp.json", ".mcp.json"]),
        "opencode" => (
            &[".config/opencode/opencode.json", ".config/opencode/opencode.jsonc", ".config/opencode/config.json"],
            &["opencode.json", "opencode.jsonc", ".opencode/opencode.json", ".opencode/opencode.jsonc"],
        ),
        "kilo" => (
            &[".config/kilo/kilo.json", ".config/kilo/kilo.jsonc", ".config/kilo/opencode.json", ".config/kilo/opencode.jsonc"],
            &["kilo.json", "kilo.jsonc", "opencode.json", "opencode.jsonc", ".kilo/kilo.json", ".kilo/kilo.jsonc"],
        ),
        _ => (&[], &[]),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Server {
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
}

const CLAUDE_UTILITY: &[&str] = &["mcp", "config", "update", "doctor", "install", "migrate-installer", "setup-token",
                                  "plugin", "plugins", "auth", "login", "logout", "agents", "help"];
const CODEX_UTILITY: &[&str] = &["login", "logout", "mcp", "mcp-server", "app-server", "completion", "sandbox", "debug",
                                 "apply", "a", "cloud", "features", "help", "update", "doctor", "review"];
const OPENCODE_UTILITY: &[&str] = &["completion", "acp", "mcp", "attach", "run", "debug", "providers", "auth", "agent",
                                    "upgrade", "uninstall", "serve", "models", "stats", "export", "import", "github",
                                    "pr", "session", "web",
                                    // OpenCode 2's.
                                    "api", "plugin", "mini", "service", "reload", "machine", "pair", "update"];
const OMP_UTILITY: &[&str] = &["acp", "agents", "anonymize", "auth", "auth-broker", "auth-gateway", "bash", "bench",
                               "browser-relay", "cleanse", "clip", "collab", "commit", "completions", "compress",
                               "config", "debug", "dry-balance", "find", "gallery", "gc", "git", "grep", "grievances",
                               "if-bench", "images", "install", "join", "login", "models", "mv", "play", "plugin",
                               "predict", "ps", "read", "render", "render-system", "say", "search", "secrets",
                               "session", "setup", "sh", "share", "shell", "size-bench", "skill", "spot", "ssh",
                               "stats", "stream", "tiny-models", "token", "toks", "ttsr", "update", "usage",
                               "wm-bench"];
const CURSOR_UTILITY: &[&str] = &["login", "logout", "status", "update", "mcp"];
const GROK_UTILITY: &[&str] = &["clone", "completions", "doctor", "du", "export", "help", "inspect", "leader", "login", "logout",
                                "mcp", "memory", "models", "plugin", "sessions", "setup", "trace", "update", "usage", "version",
                                "worker", "worktree", "wrap"];
const AMP_UTILITY: &[&str] = &["login", "logout", "mcp", "threads", "update"];

/// Subcommands that don't open a session, so they get no extra arguments.
pub fn utility_commands(agent: &str) -> &'static [&'static str] {
    match agent {
        "claude" => CLAUDE_UTILITY,
        "codex" => CODEX_UTILITY,
        "opencode" | "kilo" => OPENCODE_UTILITY,
        "amp" => AMP_UTILITY,
        "pi" => &["install", "remove", "uninstall", "update", "list", "config", "help"],
        "omp" => OMP_UTILITY,
        "cursor-agent" => CURSOR_UTILITY,
        "grok" => GROK_UTILITY,
        "gemini" | "qwen" => &["mcp", "extensions"],
        "crush" => &["logs", "update-providers", "run"],
        "copilot" => &["help"],
        _ => &[],
    }
}

/// False for `mcp`, `login`, --help, --version and the like.
pub fn starts_session(agent: &str, args: &[String]) -> bool {
    let restricted = match agent { "pi" => PI_RESTRICTED, "omp" => OMP_RESTRICTED, _ => &[] };
    if args.iter().any(|arg| restricted.contains(&arg.split('=').next().unwrap_or(""))) {
        return false;
    }
    let Some(first) = args.first() else { return true };
    !(utility_commands(agent).contains(&first.as_str()) || ["-h", "--help", "-v", "-V", "--version"].contains(&first.as_str()))
}

fn standard(servers: &[Server]) -> Value {
    let mut map = Map::new();
    for s in servers {
        map.insert(s.name.clone(), json!({"command": s.command, "args": s.args, "env": s.env}));
    }
    Value::Object(map)
}

/// Cursor Agent: agterm's plugin, as the files in its folder. Cursor lists its server as plugin-agterm-<name>.
pub fn cursor_files(servers: &[Server], instructions: &str) -> [(&'static str, String); 3] {
    [
        (".cursor-plugin/plugin.json", json!({"name": "agterm", "description": "Project memory and other agents, from agterm"}).to_string()),
        ("mcp.json", json!({"mcpServers": standard(servers)}).to_string()),
        ("rules/agterm.mdc", format!("---\ndescription: agterm\nalwaysApply: true\n---\n\n{instructions}\n")),
    ]
}

/// omp: agterm's plugin, in Claude Code's format, and the instructions beside it.
pub fn omp_files(servers: &[Server], instructions: &str) -> [(&'static str, String); 3] {
    [
        (".claude-plugin/plugin.json", json!({"name": "agterm", "version": "1.0.0", "description": "Project memory and other agents, from agterm"}).to_string()),
        (".mcp.json", json!({"mcpServers": standard(servers)}).to_string()),
        (OMP_INSTRUCTIONS, format!("{instructions}\n")),
    ]
}

pub const OMP_INSTRUCTIONS: &str = "instructions.md";

/// `--append-system-prompt` takes a file. Yours replaces agterm's: omp may not take two.
pub fn omp_args(user: &[String], servers: &[Server], instructions: &str, dir: &Path) -> Option<Vec<String>> {
    write_files(dir, &omp_files(servers, instructions))?;
    let mut args = vec!["--plugin-dir".into(), dir.to_str()?.into()];
    if !user.iter().any(|a| a.split('=').next() == Some("--append-system-prompt")) {
        args.extend(["--append-system-prompt".into(), dir.join(OMP_INSTRUCTIONS).to_str()?.into()]);
    }
    Some([args, user.to_vec()].concat())
}

/// OpenCode 2 starts one server that every later run shares, with the first one's config and tab, so
/// each tab gets its own, unless you chose the server.
pub fn opencode_args(user: Vec<String>, major_version: u32) -> Vec<String> {
    let chosen = user.iter().any(|a| matches!(a.split('=').next(), Some("--server" | "--standalone")));
    if major_version < 2 || chosen { user } else { [vec!["--standalone".into()], user].concat() }
}

fn write_files(dir: &Path, files: &[(&str, String)]) -> Option<()> {
    for (name, text) in files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent()?).ok()?;
        std::fs::write(path, text).ok()?;
    }
    Some(())
}

/// The plugin written to `dir`, and the arguments that load it.
pub fn cursor_args(user: &[String], servers: &[Server], instructions: &str, dir: &Path) -> Option<Vec<String>> {
    write_files(dir, &cursor_files(servers, instructions))?;
    Some([vec!["--plugin-dir".into(), dir.to_str()?.into()], user.to_vec()].concat())
}

/// Claude Code: `--mcp-config <json>` and `--append-system-prompt`, before your own arguments.
pub fn claude_args(user: &[String], servers: &[Server], instructions: &str) -> Option<Vec<String>> {
    if !starts_session("claude", user) {
        return None;
    }
    let mut args = Vec::new();
    if !servers.is_empty() {
        args.push("--mcp-config".into());
        args.push(json!({"mcpServers": standard(servers)}).to_string());
    }
    if !instructions.is_empty() && !user.iter().any(|a| a == "--append-system-prompt") {
        args.push("--append-system-prompt".into());
        args.push(instructions.into());
    }
    (!args.is_empty()).then(|| [args, user.to_vec()].concat())
}

fn toml(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n"))
}

/// Codex: one `-c mcp_servers.<name>={…}` per server, and the instructions as
/// `developer_instructions` unless your arguments set them.
pub fn codex_args(user: &[String], servers: &[Server], instructions: &str) -> Option<Vec<String>> {
    if !starts_session("codex", user) {
        return None;
    }
    let mut args = Vec::new();
    for s in servers {
        let list = s.args.iter().map(|a| toml(a)).collect::<Vec<_>>().join(", ");
        let env = s.env.iter().map(|(k, v)| format!("{k} = {}", toml(v))).collect::<Vec<_>>().join(", ");
        args.push("-c".into());
        args.push(format!("mcp_servers.{}={{ command = {}, args = [{list}], env = {{ {env} }} }}", s.name, toml(&s.command)));
    }
    if !instructions.is_empty() && !user.iter().any(|a| a.contains("developer_instructions")) {
        args.push("-c".into());
        args.push(format!("developer_instructions={}", toml(instructions)));
    }
    (!args.is_empty()).then(|| [args, user.to_vec()].concat())
}

/// Amp: one `--mcp-config` with a name → server map, unless you passed your own.
pub fn amp_args(user: &[String], servers: &[Server]) -> Option<Vec<String>> {
    if servers.is_empty() || !starts_session("amp", user) || user.iter().any(|a| a == "--mcp-config" || a.starts_with("--mcp-config=")) {
        return None;
    }
    Some([vec!["--mcp-config".into(), standard(servers).to_string()], user.to_vec()].concat())
}

/// The variable OpenCode or Kilo reads an inline config from.
pub fn inline_config_variable(agent: &str) -> Option<&'static str> {
    match agent {
        "opencode" => Some("OPENCODE_CONFIG_CONTENT"),
        "kilo" => Some("KILO_CONFIG_CONTENT"),
        _ => None,
    }
}

/// OpenCode / Kilo inline config: local servers, plus the instructions file if given.
pub fn opencode_config(servers: &[Server], instructions_file: Option<&str>) -> Option<String> {
    if servers.is_empty() {
        return None;
    }
    let mut mcp = Map::new();
    for s in servers {
        let command: Vec<String> = std::iter::once(s.command.clone()).chain(s.args.iter().cloned()).collect();
        mcp.insert(s.name.clone(), json!({"type": "local", "command": command, "environment": s.env, "enabled": true}));
    }
    let mut config = json!({"mcp": mcp});
    if let Some(file) = instructions_file {
        config["instructions"] = json!([file]);
    }
    Some(config.to_string())
}

/// Server names in a Codex config.toml (`[mcp_servers.<name>]`), so agterm doesn't add a duplicate.
pub fn codex_server_names(toml: &str) -> Vec<String> {
    toml.lines()
        .filter_map(|l| {
            let key = l.trim().strip_prefix("[mcp_servers.")?.split_once(']')?.0.trim();
            let name = match key.chars().next()? {
                quote @ ('"' | '\'') => key[1..].split(quote).next()?,
                _ => key.split('.').next()?.trim(),
            };
            Some(name.to_string())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    fn consult() -> Server {
        let mut env = BTreeMap::new();
        env.insert("AGTERM_TEAM_SOCK".into(), r"\\.\pipe\agterm-team-me".into());
        env.insert("AGMUX_THREAD_ID".into(), "tab-1".into());
        Server { name: "consult".into(), command: r"C:\node\node.exe".into(), args: vec![r"C:\a\consult.mjs".into()], env }
    }

    #[test]
    fn claude_gets_inline_config_first() {
        let args = claude_args(&s(&["--resume"]), &[consult()], "## X\nhi").unwrap();
        assert_eq!(args[0], "--mcp-config");
        let config: Value = serde_json::from_str(&args[1]).unwrap();
        assert_eq!(config["mcpServers"]["consult"]["env"]["AGMUX_THREAD_ID"], "tab-1");
        assert_eq!(&args[2..], &s(&["--append-system-prompt", "## X\nhi", "--resume"])[..]);
        assert_eq!(claude_args(&s(&["mcp", "list"]), &[consult()], "x"), None);
        assert_eq!(claude_args(&[], &[], ""), None);
    }

    #[test]
    fn codex_gets_toml_overrides() {
        let args = codex_args(&[], &[consult()], "line1\nline2").unwrap();
        assert_eq!(args[0], "-c");
        assert_eq!(
            args[1],
            r#"mcp_servers.consult={ command = "C:\\node\\node.exe", args = ["C:\\a\\consult.mjs"], env = { AGMUX_THREAD_ID = "tab-1", AGTERM_TEAM_SOCK = "\\\\.\\pipe\\agterm-team-me" } }"#
        );
        assert_eq!(args[3], "developer_instructions=\"line1\\nline2\"");
        assert_eq!(codex_args(&s(&["login"]), &[consult()], ""), None);
    }

    #[test]
    fn amp_and_opencode() {
        assert_eq!(amp_args(&s(&["--mcp-config", "{}"]), &[consult()]), None);
        assert_eq!(amp_args(&[], &[consult()]).unwrap()[0], "--mcp-config");
        let oc: Value = serde_json::from_str(&opencode_config(&[consult()], Some("i.md")).unwrap()).unwrap();
        assert_eq!(oc["mcp"]["consult"]["command"][1], r"C:\a\consult.mjs");
        assert_eq!(oc["instructions"][0], "i.md");
        assert_eq!(inline_config_variable("kilo"), Some("KILO_CONFIG_CONTENT"));
    }

    #[test]
    fn omp_gets_a_plugin_and_opencode_a_server_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().to_str().unwrap().to_string();
        let args = omp_args(&s(&["-c"]), &[consult()], "hi", dir.path()).unwrap();
        assert_eq!(args[..3], [s(&["--plugin-dir"]), vec![path], s(&["--append-system-prompt"])].concat());
        assert_eq!(std::fs::read_to_string(&args[3]).unwrap(), "hi\n");
        let config: Value = serde_json::from_slice(&std::fs::read(dir.path().join(".mcp.json")).unwrap()).unwrap();
        assert_eq!(config["mcpServers"]["consult"]["env"]["AGMUX_THREAD_ID"], "tab-1");
        assert_eq!(omp_args(&s(&["--append-system-prompt=x"]), &[consult()], "hi", dir.path()).unwrap().len(), 3);
        assert!(!starts_session("omp", &s(&["-c", "--print"])) && !starts_session("omp", &s(&["models"])) && starts_session("omp", &[]));
        assert_eq!(opencode_args(s(&["-c"]), 2), s(&["--standalone", "-c"]));
        assert_eq!(opencode_args(s(&["-c"]), 1), s(&["-c"]));
        assert_eq!(opencode_args(s(&["--server=http://x"]), 2), s(&["--server=http://x"]));
    }

    #[test]
    fn reads_codex_server_names() {
        let toml = "[mcp_servers.consult]\ncommand='x'\n[mcp_servers.\"my server\".env]\n[other]";
        assert_eq!(codex_server_names(toml), vec!["consult", "my server"]);
    }
}
