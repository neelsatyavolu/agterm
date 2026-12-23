//! Answers another machine's question about a tab by running the MCP server's `--answer-team-ask` mode:
//! one read-only copy of the conversation. Native tabs use Windows' node; WSL tabs run it inside
//! their distro (the conversation and the agent live there), with the bundle reached via /mnt/c.

use crate::{node, paths};
use serde_json::Value;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// The answer from the server's output: the last line that is a JSON object with `answer`
/// (a WSL login shell may print other lines first).
pub fn parse_answer(stdout: &str) -> Option<String> {
    stdout.lines().rev().find_map(|line| {
        let v: Value = serde_json::from_str(line.trim()).ok()?;
        v.get("answer")?.as_str().map(String::from)
    })
}

/// The last line of stderr, as the reason a copy failed.
pub fn failure_reason(stderr: &str) -> String {
    stderr.lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("The copy of the session failed.").to_string()
}

fn run(mut command: Command, input: &Value) -> Result<String, String> {
    let mut child = node::hidden(&mut command)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("the MCP server couldn't start: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.to_string().as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    match (out.status.success(), parse_answer(&stdout)) {
        (true, Some(answer)) => Ok(answer),
        _ => Err(failure_reason(&String::from_utf8_lossy(&out.stderr))),
    }
}

/// Runs the copy for a native tab.
pub fn native(node: &Path, input: &Value) -> Result<String, String> {
    let bundle = paths::mcp_bundle().ok_or("agterm's MCP server is missing from its folder.")?;
    let mut command = Command::new(node);
    command.arg(bundle).arg("--answer-team-ask");
    run(command, input)
}

/// The command for a WSL tab: bash as a login, interactive shell, so nvm and ~/.local/bin are on PATH.
pub fn wsl_command(distro: &str, script: &str, args: &[&str]) -> Command {
    let mut command = Command::new("wsl.exe");
    command.args(["-d", distro, "-e", "bash", "-lic", script, "bash"]).args(args);
    command
}

/// Runs the copy inside the tab's distro.
pub fn wsl(distro: &str, input: &Value) -> Result<String, String> {
    let bundle = paths::mcp_bundle().ok_or("agterm's MCP server is missing from its folder.")?;
    let path = paths::to_wsl_path(&bundle).ok_or("agterm's folder can't be reached from WSL.")?;
    run(wsl_command(distro, r#"exec node "$1" --answer-team-ask"#, &[&path]), input)
}

/// Whether the distro has Node.js 22 or later (checked once at launch, on a thread).
pub fn wsl_has_node(distro: &str) -> bool {
    let Ok(out) = node::hidden(&mut wsl_command(distro, "node --version", &[])).stdin(Stdio::null()).output() else {
        return false;
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find_map(node::major_version)
        .is_some_and(|major| major >= node::MINIMUM_NODE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer_past_shell_noise() {
        assert_eq!(parse_answer("Welcome to Ubuntu\n{\"answer\":\"It uses SQLite.\"}\n"), Some("It uses SQLite.".into()));
        assert_eq!(parse_answer("{\"error\":\"x\"}"), None);
        assert_eq!(failure_reason("warn\nclaude: session not found\n\n"), "claude: session not found");
        assert_eq!(failure_reason(""), "The copy of the session failed.");
    }

    #[test]
    fn wsl_command_passes_the_bundle_as_an_argument() {
        let c = wsl_command("Ubuntu", "exec node \"$1\"", &["/mnt/c/a b/x.mjs"]);
        let args: Vec<String> = c.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["-d", "Ubuntu", "-e", "bash", "-lic", "exec node \"$1\"", "bash", "/mnt/c/a b/x.mjs"]);
    }
}
