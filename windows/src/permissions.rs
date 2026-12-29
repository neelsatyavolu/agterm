//! Settings → Agents → "Skip permission prompts": the flag each agent starts with when it's on,
//! as the Mac app's `AgentKind`. Off by default. Runs with a permission flag of your own, and
//! subcommands such as `mcp`, stay as you typed them.

use crate::{mcp, paths};
use std::path::PathBuf;

struct Rule {
    agent: &'static str,
    /// The flag that turns the prompts off.
    skip: &'static [&'static str],
    /// Other flags that choose how it asks.
    chosen: &'static [&'static str],
}

const fn r(agent: &'static str, skip: &'static [&'static str], chosen: &'static [&'static str]) -> Rule {
    Rule { agent, skip, chosen }
}

const RULES: &[Rule] = &[
    r("claude", &["--dangerously-skip-permissions"], &["--permission-mode"]),
    r("codex", &["--dangerously-bypass-approvals-and-sandbox"], &["--yolo", "--full-auto", "-a", "--ask-for-approval", "-s", "--sandbox"]),
    r("grok", &["--permission-mode", "bypassPermissions"], &["--always-approve"]),
    r("gemini", &["--yolo"], &["-y", "--approval-mode"]),
    r("agy", &["--dangerously-skip-permissions"], &[]),
    r("cursor-agent", &["--force"], &["-f", "--yolo"]),
    r("opencode", &["--auto"], &[]),
    r("kimi", &["--yolo"], &["-y", "--auto"]),
    r("aider", &["--yes-always"], &["--yes"]),
    r("amp", &["--dangerously-allow-all"], &[]),
    r("qwen", &["--yolo"], &["-y", "--approval-mode"]),
    r("crush", &["--yolo"], &["-y"]),
    r("omp", &["--auto-approve"], &["--approval-mode"]),
    r("copilot", &["--allow-all-tools"], &["--allow-tool", "--deny-tool", "--allow-all", "--yolo"]),
];

fn rule(agent: &str) -> Option<&'static Rule> {
    RULES.iter().find(|r| r.agent == agent)
}

/// What agterm adds for `agent`; None for one that has no such flag.
pub fn flags(agent: &str) -> Option<&'static [&'static str]> {
    rule(agent).map(|r| r.skip)
}

/// The agents it's on for, where the wrappers read it.
fn file() -> PathBuf {
    paths::data_dir().join("skip-permissions.json")
}

pub fn save(agents: &[String]) -> std::io::Result<()> {
    std::fs::create_dir_all(paths::data_dir())?;
    std::fs::write(file(), serde_json::to_vec(agents)?)
}

pub fn is_on(agent: &str) -> bool {
    let saved: Vec<String> = std::fs::read(file()).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    saved.iter().any(|a| a == agent)
}

/// `args` with the prompts off, or as they are.
pub fn skipping(agent: &str, args: Vec<String>) -> Vec<String> {
    let Some(rule) = rule(agent).filter(|_| mcp::starts_session(agent, &args)) else { return args };
    let chose = args.iter().any(|arg| {
        let name = arg.split('=').next().unwrap_or(arg);
        // A short option may have its value attached, like -sread-only.
        let short = if arg.starts_with("--") { name } else { arg.get(..2).unwrap_or(arg) };
        rule.skip[0] == name || rule.chosen.contains(&name) || rule.chosen.contains(&short)
    });
    if chose { args } else { rule.skip.iter().map(|f| f.to_string()).chain(args).collect() }
}

/// The same for a WSL wrapper, in sh: changes "$@".
pub fn skipping_sh(agent: &str) -> String {
    let Some(rule) = rule(agent) else { return String::new() };
    let patterns: Vec<String> = std::iter::once(&rule.skip[0]).chain(rule.chosen).map(|f| if f.starts_with("--") { format!("{f}|{f}=*") } else { format!("{f}*") }).collect();
    format!("skip=1\nfor arg in \"$@\"; do case \"$arg\" in {}) skip= ;; esac; done\n[ -n \"$skip\" ] && set -- {} \"$@\"\n", patterns.join("|"), rule.skip.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| a.to_string()).collect()
    }

    const CASES: &[(&str, &[&str], &[&str])] = &[
        ("claude", &[], &["--dangerously-skip-permissions"]),
        ("claude", &["--resume", "x y"], &["--dangerously-skip-permissions", "--resume", "x y"]),
        ("claude", &["--permission-mode=plan"], &["--permission-mode=plan"]),
        ("codex", &["-sread-only"], &["-sread-only"]),
        ("codex", &["--dangerously-bypass-approvals-and-sandbox"], &["--dangerously-bypass-approvals-and-sandbox"]),
        ("grok", &["hi"], &["--permission-mode", "bypassPermissions", "hi"]),
    ];

    #[test]
    fn adds_the_flag_unless_you_chose_one() {
        for (agent, args, expected) in CASES {
            assert_eq!(skipping(agent, s(args)), s(expected), "{agent} {args:?}");
        }
        assert_eq!(skipping("claude", s(&["mcp", "list"])), s(&["mcp", "list"]));
        assert_eq!(skipping("goose", s(&["x"])), s(&["x"]));
    }

    #[cfg(unix)]
    #[test]
    fn the_wsl_script_decides_the_same() {
        for (agent, args, expected) in CASES {
            let out = std::process::Command::new("sh").arg("-c").arg(format!("{}printf '%s\\n' \"$@\"", skipping_sh(agent))).arg("sh").args(*args).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&out.stdout).lines().collect::<Vec<_>>(), *expected, "{agent} {args:?}");
        }
    }
}
