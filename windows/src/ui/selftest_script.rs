//! What the self-test types into each tab. Each prints its tab id and where `claude` resolves
//! (agterm's wrapper should come first), then runs a stand-in agent so detection and status show:
//! a copy of ping.exe named claude.exe on Windows (with its message file, or it prints nothing), a copy of sleep named claude in WSL, and on
//! macOS small Python scripts named claude and codex that draw like the real ones.

use crate::profiles::{Profile, ProfileKind};
use std::path::Path;

const POWERSHELL: &str = r#"$d=$env:AGTERM_SELFTEST; "tab=$env:AGTERM_TAB_ID"; "claude -> " + ((Get-Command claude -All -EA 0 | % Source) -join ' | '); $p=New-Object IO.Pipes.NamedPipeClientStream('.',($env:AGTERM_TEAM_SOCK -replace '^\\\\\.\\pipe\\',''),[IO.Pipes.PipeDirection]::InOut); $p.Connect(3000); $w=New-Object IO.StreamWriter($p); $w.AutoFlush=$true; $w.WriteLine('{"id":1,"method":"sessions.list","params":{"callerThreadId":"selftest"}}'); (New-Object IO.StreamReader($p)).ReadLine() | Set-Content "$d\pipe-from-powershell.txt"; $f="$env:TEMP\agterm-fake"; md $f -EA 0 | Out-Null; md "$f\en-US" -EA 0 | Out-Null; copy "$env:WINDIR\System32\PING.EXE" "$f\claude.exe"; copy "$env:WINDIR\System32\en-US\PING.EXE.mui" "$f\en-US\claude.exe.mui"; & "$f\claude.exe" -n 30 127.0.0.1"#;

const CMD: &str = r#"echo tab=%AGTERM_TAB_ID% & where claude & echo PATH=%PATH:~0,140%"#;

const WSL: &str = r#"echo tab=$AGTERM_TAB_ID; echo "PATH=$(echo "$PATH" | cut -c1-160)"; echo "claude -> $(command -v claude)"; cp /bin/sleep /tmp/claude && /tmp/claude 30"#;

const FAKE_CLAUDE: &str = r#"import sys, time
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
w("  Esc to cancel\r\n"); sys.stdout.flush()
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

/// The line typed into tab number `index` (0-based), Enter included.
pub fn commands(profile: &Profile, index: usize, dir: &Path) -> String {
    let line = match &profile.kind {
        ProfileKind::Wsl { .. } => WSL.to_string(),
        ProfileKind::Native { program, .. } if program.to_lowercase().contains("cmd") => CMD.to_string(),
        ProfileKind::Native { program, .. } if program.to_lowercase().contains("powershell") || program.to_lowercase().contains("pwsh") => POWERSHELL.to_string(),
        ProfileKind::Native { .. } => mac_fake(index, dir),
    };
    format!("{line}\r")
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
        0 => format!("clear; python3 '{}'", fake.join("claude").display()),
        1 => format!("clear; python3 '{}'", fake.join("codex").display()),
        _ => probe.to_string(),
    }
}
