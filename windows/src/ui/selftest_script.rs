//! What the self-test types into each tab. Each prints its tab id and where `claude` resolves
//! (agterm's wrapper should come first), then runs a stand-in agent so detection and status show:
//! a copy of ping.exe named claude.exe on Windows (with its message file, or it prints nothing), a copy of sleep named claude in WSL, and on
//! macOS small Python scripts named claude and codex that draw like the real ones.

use crate::profiles::{Profile, ProfileKind};
use std::path::Path;

const POWERSHELL: &str = r#"$d=$env:AGTERM_SELFTEST; "tab=$env:AGTERM_TAB_ID"; "claude -> " + ((Get-Command claude -All -EA 0 | % Source) -join ' | '); $p=New-Object IO.Pipes.NamedPipeClientStream('.',($env:AGTERM_TEAM_SOCK -replace '^\\\\\.\\pipe\\',''),[IO.Pipes.PipeDirection]::InOut); $p.Connect(3000); $w=New-Object IO.StreamWriter($p); $w.AutoFlush=$true; $w.WriteLine('{"id":1,"method":"sessions.list","params":{"callerThreadId":"selftest"}}'); (New-Object IO.StreamReader($p)).ReadLine() | Set-Content "$d\pipe-from-powershell.txt"; $f="$env:TEMP\agterm-fake"; md $f -EA 0 | Out-Null; md "$f\en-US" -EA 0 | Out-Null; copy "$env:WINDIR\System32\PING.EXE" "$f\claude.exe"; copy "$env:WINDIR\System32\en-US\PING.EXE.mui" "$f\en-US\claude.exe.mui"; & "$f\claude.exe" -n 30 127.0.0.1"#;

const CMD: &str = r#"echo tab=%AGTERM_TAB_ID% & where claude & echo PATH=%PATH:~0,140%"#;

/// `@FAKE@` is a folder with a stand-in `claude` that uses the server agterm gives it, run in a
/// new git repository, then left running as an agent.
const WSL: &str = r#"(r=$(mktemp -d) && cd "$r" && git init -q && PATH="$PATH:@FAKE@" claude; rm -rf "$r"); echo tab=$AGTERM_TAB_ID; echo "PATH=$(echo "$PATH" | cut -c1-160)"; echo "claude -> $(command -v claude)"; cp /bin/sleep /tmp/claude && HOME=$(mktemp -d) sh -c 'mkdir -p "$HOME/.claude/sessions" "$HOME/.claude/projects/x" && cp "@FAKE@/chat.jsonl" "$HOME/.claude/projects/x/selftest-wsl.jsonl" && echo "{\"sessionId\":\"selftest-wsl\",\"status\":\"busy\"}" > "$HOME/.claude/sessions/$$.json" && exec /tmp/claude 150'"#;

/// Does what Claude Code does with `--mcp-config`: starts the server and calls its tools.
const WSL_CLAUDE: &str = r##"#!/usr/bin/env python3
import json, os, subprocess, sys
server = json.loads(sys.argv[sys.argv.index("--mcp-config") + 1])["mcpServers"]["agterm"]
p = subprocess.Popen([server["command"], *server["args"]], env={**os.environ, **server.get("env", {})}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
def rpc(i, method, params):
    p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params}) + "\n"); p.stdin.flush()
    while True:
        m = json.loads(p.stdout.readline())
        if m.get("id") == i: return m.get("result") or m
call = lambda i, name, args: rpc(i, "tools/call", {"name": name, "arguments": args})["content"][0]["text"]
rpc(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "1"}})
call(2, "memory_add", {"title": "From WSL", "content": "quagga", "kind": "fact"})
found = "From WSL" in call(3, "memory_search", {"query": "quagga"})
mine = os.environ["AGTERM_TAB_ID"] in call(4, "agterm_status", {})
text = f"wsl mcp: memory {'ok' if found else 'FAIL'}, own tab {'ok' if mine else 'FAIL'}"
print(text)
open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "result.txt"), "w").write(text)
p.stdin.close()
"##;

const FAKE_CLAUDE: &str = r#"import sys, time, os
w = sys.stdout.write
w("\x1b]0;✳ Fix login redirect loop\x07")
lines = ["> the login page bounces back to /login after sign-in", "",
 "\x1b[32m●\x1b[0m I'll trace the redirect. Reading the session middleware first.", "",
 "\x1b[32m●\x1b[0m \x1b[1mRead\x1b[0m(src/auth/session.ts)", "  ⎿  Read 84 lines", "",
 "\x1b[32m●\x1b[0m \x1b[1mUpdate\x1b[0m(src/auth/redirect.ts)", "  ⎿  Updated src/auth/redirect.ts with 4 additions and 1 removal",
 "      19 \x1b[41m-   return next(url.searchParams.get(\"to\"))\x1b[0m",
 "      19 \x1b[42m+   const to = url.searchParams.get(\"to\") ?? \"/\"\x1b[0m",
 "      20 \x1b[42m+   if (to.startsWith(\"/login\")) return next(\"/\")\x1b[0m", ""]
for l in lines:
    w(l + "\r\n"); sys.stdout.flush(); time.sleep(0.05)
w("╭──────────────────────────────────────────────────────╮\r\n")
w("│ \x1b[1mBash command\x1b[0m                                         │\r\n")
w("│   npm test -- auth                                   │\r\n")
w("│ Do you want to proceed?                              │\r\n")
w("│ \x1b[34m❯ 1. Yes\x1b[0m                                             │\r\n")
w("│   2. Yes, and don't ask again for npm test commands  │\r\n")
w("│   3. No, and tell Claude what to do differently      │\r\n")
w("╰──────────────────────────────────────────────────────╯\r\n")
w("\x1b]7501;state=blocked:app=claude-code:kind=permission:msg=UnVuIG5wbSB0ZXN0IC0tIGF1dGg/\x07")
w("  Esc to cancel\r\n"); sys.stdout.flush()
time.sleep(5)
if os.path.exists("src/auth/redirect.ts"):
    t = open("src/auth/redirect.ts").read()
    open("src/auth/redirect.ts", "w").write(t.replace('  return next(url.searchParams.get("to"))\n', '  const to = url.searchParams.get("to") ?? "/"\n  if (to.startsWith("/login")) return next("/")\n  return next(to)\n'))
    open("src/auth/redirect.test.ts", "w").write('import { expect, test } from "vitest"\n\ntest("a login page is never where sign-in sends you", () => {\n  expect(target("/login?to=/login")).toBe("/")\n})\n')
time.sleep(120)
"#;

const FAKE_CODEX: &str = r#"import sys, time
w = sys.stdout.write
w("\x1b]0;Rename env vars in workers\x07")
steps = ["Searching for WORKER_ env reads", "Reading workers/queue.ts", "Editing workers/queue.ts",
 "Editing workers/mail.ts", "Running npm run typecheck", "Running npm test -- workers"]
for i in range(400):
    w("\x1b[2m•\x1b[0m " + steps[i % len(steps)] + " \x1b[2m(" + str(i) + "s)\x1b[0m\r\n"); sys.stdout.flush(); time.sleep(0.4)
"#;

const REDIRECT: &str = r#"import { next } from "../router"

/** Where to go once someone has signed in. */
export function redirect(url: URL) {
  return next(url.searchParams.get("to"))
}
"#;

/// A small git repository for the stand-in agent to change, when git is here.
pub fn make_repo(dir: &Path) {
    let repo = dir.join("shop");
    let _ = std::fs::create_dir_all(repo.join("src/auth"));
    let _ = std::fs::write(repo.join("src/auth/redirect.ts"), REDIRECT);
    let _ = std::fs::write(repo.join("README.md"), "# Shop\n");
    for args in [&["init", "-q", "-b", "main"][..], &["add", "."], &["commit", "-qm", "First version"], &["checkout", "-qb", "fix/login-loop"]] {
        let _ = crate::node::hidden(&mut std::process::Command::new("git")).arg("-C").arg(&repo)
            .args(["-c", "user.name=selftest", "-c", "user.email=selftest@example.com", "-c", "commit.gpgsign=false"]).args(args).output();
    }
    let _ = std::fs::write(repo.join("README.md"), "# Shop\n\nRun `npm start`.\n");
}

/// The line typed into tab number `index` (0-based), Enter included.
pub fn commands(profile: &Profile, index: usize, dir: &Path) -> String {
    if let Some(command) = live(index) {
        return command;
    }
    let line = match &profile.kind {
        ProfileKind::Wsl { .. } => wsl(dir),
        ProfileKind::Native { program, .. } if program.to_lowercase().contains("cmd") => CMD.to_string(),
        ProfileKind::Native { program, .. } if program.to_lowercase().contains("powershell") || program.to_lowercase().contains("pwsh") => POWERSHELL.to_string(),
        ProfileKind::Native { .. } => mac_fake(index, dir),
    };
    format!("{line}\r")
}

fn wsl(dir: &Path) -> String {
    let fake = dir.join("wsl-fake");
    let _ = std::fs::create_dir_all(&fake);
    let _ = std::fs::write(fake.join("claude"), WSL_CLAUDE);
    let _ = std::fs::write(fake.join("chat.jsonl"), super::selftest_chat::conversation());
    WSL.replace("@FAKE@", &crate::paths::to_wsl_path(&fake).unwrap_or_default())
}

/// AGTERM_CHAT_LIVE=<command> runs a real agent in the first tab, in AGTERM_CHAT_LIVE_DIR (a folder it trusts).
fn live(index: usize) -> Option<String> {
    let command = std::env::var("AGTERM_CHAT_LIVE").ok().filter(|_| index == 0)?;
    Some(format!("cd '{}'; {command}\r", std::env::var("AGTERM_CHAT_LIVE_DIR").unwrap_or_else(|_| "~".into())))
}

/// macOS development: tab 1 a Claude-like agent waiting on a permission prompt, tab 2 a
/// Codex-like one working, the rest a plain prompt.
fn mac_fake(index: usize, dir: &Path) -> String {
    let fake = dir.join("fake");
    let _ = std::fs::create_dir_all(&fake);
    let _ = std::fs::write(fake.join("claude"), FAKE_CLAUDE);
    let _ = std::fs::write(fake.join("codex"), FAKE_CODEX);
    let probe = "clear; echo tab=$AGTERM_TAB_ID; echo \"claude -> $(command -v claude)\"";
    match index {
        0 => format!("cd '{}'; clear; python3 '{}'", dir.join("shop").display(), fake.join("claude").display()),
        1 => format!("clear; python3 '{}'", fake.join("codex").display()),
        _ => probe.to_string(),
    }
}
