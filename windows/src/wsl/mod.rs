//! WSL tabs. A tab starts `wsl.exe -d <distro> --cd ~` running agterm's start script (in
//! `%APPDATA%\agterm\wsl`, reached as /mnt/c/… through AGTERM_WSL_DIR), which starts your login
//! shell with agterm's agent wrappers put first on PATH after your own startup files have run,
//! the way the Mac app does with zsh. No file in the distro is changed.
//!
//! Agent detection: the Windows side only sees wsl.exe, so `poll` runs one small script per
//! distro that lists the processes carrying a tab's AGTERM_TAB_ID in their environment (every
//! process the tab's shell started has it), with their parent, folder and command line.

pub mod scripts;

use crate::agents;
use crate::conversations::Running;
use std::collections::HashMap;

/// The arguments for wsl.exe for a tab in `distro`, starting in `cwd` (a Linux path; home when
/// None). Falls back to the plain login shell if agterm's folder isn't mounted in the distro.
pub fn launch_args(distro: &str, cwd: Option<&str>) -> Vec<String> {
    let script = r#"s="$AGTERM_WSL_DIR/start.sh"; [ -r "$s" ] && exec sh "$s"; exec "${SHELL:-/bin/sh}" -l"#;
    let dir = cwd.filter(|c| c.starts_with('/')).unwrap_or("~");
    ["-d", distro, "--cd", dir, "-e", "sh", "-c", script].iter().map(|s| s.to_string()).collect()
}

/// What ends each argument in the poll script's output.
const ARGUMENT_END: char = '\u{1f}';

/// Prints `tab \t pid \t ppid \t fg \t cwd \t claude-session-json \t start \t home \t argv` for each process of
/// a tab; `start` in seconds since the epoch.
/// `fg` is 1 when the process is in its terminal's foreground group (pgrp == tpgid, with a tty).
pub const POLL_SCRIPT: &str = r#"b=$(sed -n 's/^btime //p' /proc/stat); hz=$(getconf CLK_TCK 2>/dev/null || echo 100)
for f in $(grep -l -s -a -F AGTERM_TAB_ID= /proc/[0-9]*/environ 2>/dev/null); do
d=${f%/environ}; p=${d#/proc/}
e=$(tr '\0' '\n' < "$f" 2>/dev/null)
t=$(echo "$e" | sed -n 's/^AGTERM_TAB_ID=//p' | head -n 1)
[ -n "$t" ] || continue
h=$(echo "$e" | sed -n 's/^HOME=//p' | head -n 1)
st=$(sed 's/.*) //' "$d/stat" 2>/dev/null)
pp=$(echo "$st" | cut -d' ' -f2)
[ -n "$st" ] || continue
g=$(echo "$st" | awk '{ print ($3 == $6 && $5 != 0) ? 1 : 0 }')
at=$(( b + $(echo "$st" | cut -d' ' -f20) / hz ))
w=$(readlink "$d/cwd" 2>/dev/null)
s=""; [ -r "$h/.claude/sessions/$p.json" ] && s=$(tr -d '\n\t' < "$h/.claude/sessions/$p.json")
c=$(tr '\0\n\t' '\037  ' < "$d/cmdline" 2>/dev/null)
printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$t" "$p" "$pp" "$g" "$w" "$s" "$at" "$h" "$c"
done"#;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WslTab {
    pub agent: Option<&'static str>,
    /// The agent's folder, else the shell's.
    pub cwd: Option<String>,
    /// Claude Code's session id and whether it's in a turn, from ~/.claude/sessions/<pid>.json.
    pub claude_session: Option<(String, Option<bool>)>,
    /// The agent's command line, folder and start.
    pub running: Option<Running>,
    /// The home folder, a Linux path.
    pub home: String,
    /// The shell itself has the terminal.
    pub at_prompt: bool,
}

struct Row {
    pid: u32,
    ppid: u32,
    /// In its terminal's foreground group: what the tab is running now.
    foreground: bool,
    cwd: String,
    session: String,
    start: u64,
    home: String,
    argv: Vec<String>,
}

/// Each tab's agent from the poll script's output.
pub fn parse_poll(output: &str) -> HashMap<String, WslTab> {
    let mut by_tab: HashMap<String, Vec<Row>> = HashMap::new();
    for line in output.lines() {
        let f: Vec<&str> = line.splitn(9, '\t').collect();
        if f.len() < 9 {
            continue;
        }
        let (Ok(pid), Ok(ppid)) = (f[1].parse(), f[2].parse()) else { continue };
        // A program that renames itself leaves one string with spaces.
        let between = if f[8].contains(ARGUMENT_END) { ARGUMENT_END } else { ' ' };
        let argv = f[8].split(between).filter(|s| !s.is_empty()).map(String::from).collect();
        let row = Row { pid, ppid, foreground: f[3] == "1", cwd: f[4].into(), session: f[5].into(), start: f[6].parse().unwrap_or(0), home: f[7].into(), argv };
        by_tab.entry(f[0].to_string()).or_default().push(row);
    }
    by_tab.into_iter().map(|(tab, rows)| (tab, summarize(&rows))).collect()
}

fn summarize(rows: &[Row]) -> WslTab {
    let parent: HashMap<u32, u32> = rows.iter().map(|r| (r.pid, r.ppid)).collect();
    let depth = |mut pid: u32| {
        let mut d = 0;
        while let Some(p) = parent.get(&pid) {
            pid = *p;
            d += 1;
            if d > 64 {
                break;
            }
        }
        d
    };
    let root = rows.iter().min_by_key(|r| depth(r.pid));
    let mut tab = WslTab { cwd: root.map(|r| r.cwd.clone()).filter(|c| !c.is_empty()), at_prompt: root.is_some_and(|r| r.foreground), home: root.map(|r| r.home.clone()).unwrap_or_default(), ..Default::default() };
    let agent_rows: Vec<&Row> = rows.iter().filter(|r| agents::agent_for_argv(&r.argv).is_some()).collect();
    // The agent in the terminal's foreground is the tab's. An agent another one started in the
    // background (Claude running Codex) can end up re-parented above it once its parent exits, so
    // closeness to the top only decides between agents that are all, or all not, in the foreground.
    let Some(first) = agent_rows.iter().min_by_key(|r| (!r.foreground, depth(r.pid))) else { return tab };
    let agent = agents::agent_for_argv(&first.argv);
    tab.agent = agent;
    let same: Vec<&&Row> = agent_rows.iter().filter(|r| agents::agent_for_argv(&r.argv) == agent).collect();
    if let Some(deepest) = same.iter().max_by_key(|r| depth(r.pid)) {
        if !deepest.cwd.is_empty() {
            tab.cwd = Some(deepest.cwd.clone());
        }
        tab.home = deepest.home.clone();
        tab.running = Some(Running { pids: same.iter().map(|r| r.pid).collect(), argv: deepest.argv.clone(), cwd: deepest.cwd.clone(), start: first.start, ..Running::default() });
    }
    tab.claude_session = same.iter().find_map(|r| crate::claude::parse_session(r.session.as_bytes()));
    tab
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_task_stays_one_argument() {
        let out = "t\t7\t1\t1\t/r\t\t0\t/home/me\tcursor-agent\u{1f}Fix the login\u{1f}\n";
        assert_eq!(parse_poll(out)["t"].running.as_ref().unwrap().argv, ["cursor-agent", "Fix the login"]);
    }

    #[test]
    fn launch_runs_the_start_script() {
        let args = launch_args("Ubuntu-24.04", None);
        assert_eq!(&args[..6], ["-d", "Ubuntu-24.04", "--cd", "~", "-e", "sh"]);
        assert!(args[7].contains("start.sh"));
        assert_eq!(launch_args("D", Some("/home/me/repo"))[3], "/home/me/repo");
        assert_eq!(launch_args("D", Some("C:\\x"))[3], "~");
    }

    #[test]
    fn parses_tabs_and_their_agents() {
        let out = "t1\t100\t1\t0\t/home/me\t\t1766480000\t/home/me\t-bash \n\
                   t1\t200\t100\t1\t/home/me/repo\t\t1766480000\t/home/me\tsh /mnt/c/agterm/wsl/bin/claude \n\
                   t1\t201\t200\t1\t/home/me/repo\t{\"sessionId\":\"abcd1234-5678\",\"status\":\"busy\"}\t1766480000\t/home/me\t/home/me/.local/bin/claude --mcp-config x \n\
                   t2\t300\t2\t1\t/tmp\t\t1766480000\t/home/me\tzsh \nbroken line\n";
        let tabs = parse_poll(out);
        let t1 = &tabs["t1"];
        assert_eq!(t1.agent, Some("claude"));
        assert_eq!(t1.cwd.as_deref(), Some("/home/me/repo"));
        assert_eq!(t1.claude_session, Some(("abcd1234-5678".into(), Some(true))));
        assert_eq!(t1.running.as_ref().map(|r| (r.start, r.argv.len())), Some((1766480000, 3)));
        assert_eq!((t1.home.as_str(), t1.at_prompt), ("/home/me", false));
        assert_eq!(tabs["t2"], WslTab { cwd: Some("/tmp".into()), home: "/home/me".into(), at_prompt: true, ..Default::default() });
    }

    /// Seen on a real PC: Claude started Codex in the background, Codex's parent exited and it was
    /// re-parented to the WSL session above the tab's shell, closer to the top than Claude.
    #[test]
    fn the_foreground_agent_wins_over_a_background_one_started_by_it() {
        let out = "t\t2807042\t2807040\t0\t/home/f/fl\t\t1766480000\t/home/me\t/bin/bash --rcfile /mnt/c/agterm/wsl/bashrc -i \n\
                   t\t2815763\t2807042\t1\t/home/f/fl\t{\"sessionId\":\"13caab10-cad3\",\"status\":\"busy\"}\t1766480000\t/home/me\t/home/f/.local/bin/claude --mcp-config x \n\
                   t\t2842870\t2807040\t0\t/home/f/fl\t\t1766480000\t/home/me\t/home/f/.npm-global/lib/node_modules/@openai/codex/bin/codex exec x \n";
        let tab = &parse_poll(out)["t"];
        assert_eq!(tab.agent, Some("claude"));
        assert_eq!(tab.claude_session.as_ref().map(|s| s.0.as_str()), Some("13caab10-cad3"));
    }
}
