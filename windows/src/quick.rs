//! Writes a shell command from a description (Ctrl+Shift+K), as the Mac app's ⌘K does: Claude Haiku
//! or Codex at its lowest effort, through the CLI you're signed in to, with no tools, no MCP servers
//! and nothing kept in its history. In a WSL tab, the CLI in that distro.

use crate::wsl::scripts::sh_word;
use crate::{answer, node, paths};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const TIMEOUT: Duration = Duration::from_secs(45);
const OUTPUT_LINES: usize = 150;
const OUTPUT_CHARACTERS: usize = 8_000;
/// Comes before the reply in WSL, where a login shell may print lines of its own.
pub(crate) const MARK: &str = "@@agterm@@";
pub const MISSING: &str = "Install Claude Code or Codex to have commands written.";

/// One line without double quotes: it may pass through a batch file.
const INSTRUCTIONS: &str = "You write one shell command. The message says for which shell and system. Reply with only the command on a \
single line: no explanation, no code fences, no prompt sign. If the request is unclear or unsafe, reply with a harmless echo saying why. \
The recent terminal output shows earlier commands and what they printed; use it for requests like 'fix that error' or 'run that again'.";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shell {
    PowerShell,
    Cmd,
    Unix,
}

impl Shell {
    pub fn of(profile: &str) -> Shell {
        match profile {
            "pwsh" | "powershell" => Shell::PowerShell,
            "cmd" => Shell::Cmd,
            _ => Shell::Unix,
        }
    }
}

pub struct Request {
    pub text: String,
    /// The tab's profile id and distro, folder and recent output.
    pub profile: String,
    pub distro: Option<String>,
    pub cwd: String,
    pub output: String,
}

fn message(request: &Request) -> String {
    let shell = match (Shell::of(&request.profile), &request.distro) {
        (Shell::PowerShell, _) if request.profile == "powershell" => "Windows PowerShell 5.1 on Windows (it has no && or ||)",
        (Shell::PowerShell, _) => "PowerShell 7 on Windows",
        (Shell::Cmd, _) => "Command Prompt (cmd.exe) on Windows",
        (Shell::Unix, Some(_)) => "bash or zsh on Linux (WSL)",
        (Shell::Unix, None) => "zsh on macOS",
    };
    let recent = tail(&request.output);
    let recent = if recent.is_empty() { recent } else { format!("Recent terminal output, oldest first:\n{recent}\n") };
    format!("Shell: {shell}\nFolder: {}\n{recent}Request: {}", request.cwd, request.text)
}

/// The last lines that aren't blank, dropping whole ones from the top to fit.
fn tail(output: &str) -> String {
    let mut lines: Vec<&str> = output.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.drain(..lines.len().saturating_sub(OUTPUT_LINES));
    let mut count: usize = lines.iter().map(|l| l.chars().count() + 1).sum();
    let mut first = 0;
    while count > OUTPUT_CHARACTERS && first + 1 < lines.len() {
        count -= lines[first].chars().count() + 1;
        first += 1;
    }
    let text = lines[first..].join("\n");
    let extra = text.chars().count().saturating_sub(OUTPUT_CHARACTERS);
    text.chars().skip(extra).collect()
}

/// The arguments for one answer; the message goes in through stdin.
fn arguments<'a>(cli: &str, system: &'a str) -> Vec<&'a str> {
    match cli {
        "claude" => vec!["-p", "--model", "haiku", "--system-prompt", system, "--tools", "", "--strict-mcp-config", "--setting-sources", "", "--no-session-persistence"],
        _ => vec!["exec", "-c", "model_reasoning_effort=low", "-c", "mcp_servers={}", "-c", "features.plugins=false", "-c", "features.shell_tool=false",
                  "-c", "web_search=disabled", "--ephemeral", "--skip-git-repo-check", "-s", "read-only", "-"],
    }
}

/// The CLI to ask and how to start it; Codex has no way to replace its instructions, so they go first
/// in the message.
fn command(distro: Option<&str>, system: &str) -> Option<Command> {
    let Some(distro) = distro else {
        let path = std::env::var("PATH").unwrap_or_default();
        let (cli, real) = ["claude", "codex"].into_iter().find_map(|cli| Some((cli, node::find_on_path(cli, &path, Some(&paths::bin_dir()))?)))?;
        let mut command = Command::new(real);
        // An empty folder, so no project's instructions are read.
        let folder = std::env::temp_dir().join("agterm-quick");
        let _ = std::fs::create_dir_all(&folder);
        command.args(arguments(cli, system)).current_dir(folder);
        return Some(command);
    };
    Some(answer::wsl_command(distro, &wsl_script(system), &[]))
}

/// The arguments are in the script, not after it: some are empty, which wsl.exe may not pass on.
pub(crate) fn wsl_script(system: &str) -> String {
    let line = |cli: &str| arguments(cli, system).into_iter().map(sh_word).collect::<Vec<_>>().join(" ");
    format!(
        "mkdir -p /tmp/agterm-quick && cd /tmp/agterm-quick; echo {MARK}; if command -v claude >/dev/null; then exec claude {}; \
         elif command -v codex >/dev/null; then exec codex {}; else echo '{MISSING}' >&2; exit 127; fi",
        line("claude"), line("codex")
    )
}

/// The command in a reply: fences, prompt signs and blank lines removed, several lines joined.
fn clean(reply: &str, shell: Shell) -> Option<String> {
    let fence = |l: &&str| l.trim().starts_with("```");
    let lines: Vec<&str> = match reply.lines().position(|l| fence(&l)) {
        Some(open) => reply.lines().skip(open + 1).take_while(|l| !fence(l)).collect(),
        None => reply.lines().collect(),
    };
    let commands = lines.into_iter().map(|l| {
        let l = l.trim();
        ["$ ", "% ", "PS> ", "> "].iter().find_map(|sign| l.strip_prefix(sign)).unwrap_or(l)
    }).filter(|l| !l.is_empty());
    let (carries_on, and) = match shell {
        Shell::PowerShell => ('`', "; "),
        Shell::Cmd => ('^', " && "),
        Shell::Unix => ('\\', " && "),
    };
    let joined = commands.fold(String::new(), |all, line| match all.strip_suffix(carries_on) {
        Some(before) => format!("{before}{line}"),
        None if all.is_empty() => line.to_string(),
        None => format!("{all}{and}{line}"),
    });
    // Nothing in it may act as a key when it's put at the prompt.
    Some(joined.chars().filter(|c| !c.is_control()).collect::<String>().trim().to_string()).filter(|c| !c.is_empty())
}

fn read_all(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = from.read_to_end(&mut data);
        String::from_utf8_lossy(&data).into_owned()
    })
}

/// Waits for `child`; None when it was cancelled or took too long, and then it's stopped.
fn wait(child: &mut Child, cancelled: &AtomicBool) -> Option<std::process::ExitStatus> {
    let started = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return Some(status);
        }
        if cancelled.load(Ordering::Relaxed) || started.elapsed() > TIMEOUT {
            // An npm install's claude is a .cmd that starts node: both go.
            crate::procs::kill_tree(child.id());
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}

/// Asks for the command; blocks until it's here, `cancelled` is set or it takes too long.
pub fn ask(request: &Request, cancelled: &Arc<AtomicBool>) -> Result<String, String> {
    let reply = reply(request.distro.as_deref(), INSTRUCTIONS, &message(request), cancelled)?;
    clean(&reply, Shell::of(&request.profile)).ok_or_else(|| "The model didn't reply with a command.".into())
}

/// The model's reply to `message`. `system` is one line without double quotes.
pub fn reply(distro: Option<&str>, system: &str, message: &str, cancelled: &Arc<AtomicBool>) -> Result<String, String> {
    let mut command = command(distro, system).ok_or(MISSING)?;
    let mut child = node::hidden(&mut command).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Couldn't start the model: {e}"))?;
    let (out, err) = (child.stdout.take().map(read_all), child.stderr.take().map(read_all));
    if let Some(mut stdin) = child.stdin.take() {
        let text = format!("{system}\n\n{message}");
        std::thread::spawn(move || stdin.write_all(text.as_bytes()));
    }
    let status = wait(&mut child, cancelled).ok_or_else(|| format!("The model took longer than {} seconds.", TIMEOUT.as_secs()))?;
    let text = |t: Option<std::thread::JoinHandle<String>>| t.and_then(|t| t.join().ok()).unwrap_or_default();
    let (out, err) = (text(out), text(err));
    if !status.success() {
        let said = err.lines().chain(out.lines()).rev().map(str::trim).find(|l| !l.is_empty() && *l != MARK).map(String::from);
        return Err(said.unwrap_or_else(|| "The model stopped without a reply.".into()));
    }
    Ok(out.rsplit(MARK).next().unwrap_or(&out).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_becomes_one_command() {
        assert_eq!(clean("```bash\n$ ls -la\n```\n", Shell::Unix).unwrap(), "ls -la");
        assert_eq!(clean("cd x\nmake \\\n  all\n", Shell::Unix).unwrap(), "cd x && make all");
        assert_eq!(clean("PS> cd x\nGet-ChildItem", Shell::PowerShell).unwrap(), "cd x; Get-ChildItem");
        assert_eq!(clean("dir\u{1b}[31m", Shell::Cmd).unwrap(), "dir[31m");
        assert_eq!(clean("\n\n", Shell::Unix), None);
    }

    #[test]
    fn the_message_says_which_shell_and_keeps_the_newest_output() {
        let output = (0..400).map(|i| format!("line {i} {}\n\n", "x".repeat(90))).collect::<String>();
        let text = message(&Request { text: "undo".into(), profile: "powershell".into(), distro: None, cwd: "C:\\x".into(), output });
        assert!(text.starts_with("Shell: Windows PowerShell 5.1") && text.contains("line 399") && !text.contains("line 300 "));
        assert!(text.ends_with("Request: undo") && text.len() < 8_300);
        assert!(!INSTRUCTIONS.contains(['"', '\n']) && !arguments("codex", INSTRUCTIONS).concat().contains('"'));
    }

    #[cfg(unix)]
    #[test]
    fn the_wsl_script_starts_the_cli_with_every_argument() {
        let dir = tempfile::tempdir().unwrap();
        let fake = dir.path().join("claude");
        std::fs::write(&fake, "#!/bin/sh\necho \"$# $5 $7\"; cat\n").unwrap();
        std::fs::set_permissions(&fake, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let script = format!("echo hello from .bashrc; PATH={}:$PATH; {}", dir.path().display(), wsl_script("It's a rule."));
        let out = Command::new("bash").args(["-c", &script, "bash"]).stdin(Stdio::null()).output().unwrap();
        let said = String::from_utf8_lossy(&out.stdout).into_owned();
        assert_eq!(said.rsplit(MARK).next().unwrap().trim(), "11 It's a rule.");
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_stops_the_model() {
        let mut child = Command::new("sleep").arg("30").spawn().unwrap();
        assert!(wait(&mut child, &AtomicBool::new(true)).is_none());
        assert!(wait(&mut Command::new("true").spawn().unwrap(), &AtomicBool::new(false)).unwrap().success());
    }

    /// Asks the real model with your own login: `cargo test real_model -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_model() {
        let request = Request { text: "list the five largest files here".into(), profile: "shell".into(), distro: None, cwd: "/tmp".into(), output: String::new() };
        println!("{:?}", ask(&request, &Default::default()));
    }
}
