//! Self-test: commit, push and a worktree in a repository made for it inside the WSL distro under
//! test, asking for a command there with a stand-in `claude`, and a folder a program holds open.

use crate::changes::{commit::Status, worktree};
use crate::{answer, node, quick};
use std::process::{Command, Stdio};

const PLACE: &str = "/tmp/agterm-git-check";
const SETUP: &str = r#"rm -rf /tmp/agterm-git-check && mkdir -p /tmp/agterm-git-check/bin && cd /tmp/agterm-git-check && git init -q --bare remote.git && git init -q -b main shop && cd shop &&
git config user.name selftest && git config user.email selftest@example.com && git config commit.gpgsign false && git config core.hooksPath /dev/null &&
git remote add origin ../remote.git && printf '.env\n' > .gitignore && printf 'KEY=1' > .env && echo one > one.txt &&
printf '#!/bin/sh\necho "$# $5"; cat\n' > ../bin/claude && chmod +x ../bin/claude"#;

fn sh(distro: &str, script: &str) -> Result<String, String> {
    let mut command = Command::new("wsl.exe");
    let out = node::hidden(&mut command).args(["-d", distro, "-e", "sh"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().and_then(|mut child| {
        std::io::Write::write_all(&mut child.stdin.take().expect("piped"), script.as_bytes())?;
        child.wait_with_output()
    });
    let out = out.map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if out.status.success() { Ok(text) } else { Err(format!("{text}{}", String::from_utf8_lossy(&out.stderr))) }
}

fn expect(ok: bool, what: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(what.into()) }
}

fn commits(distro: &str) -> Result<(), String> {
    let status = Status::read(&format!("{PLACE}/shop"), Some(distro))?;
    expect(status.changes.len() == 2, "two new files")?;
    status.commit("feat: a \"quoted\" $HOME message\n\nSecond line.")?;
    status.push()?;
    let log = sh(distro, &format!("git -C {PLACE}/remote.git log --format=%B main"))?;
    expect(log == "feat: a \"quoted\" $HOME message\n\nSecond line.", &log)
}

fn worktrees(distro: &str) -> Result<(), String> {
    let made = worktree::create(&format!("{PLACE}/shop"), Some(distro), "feat/x")?;
    expect(sh(distro, &format!("cat '{}/.env'", made.folder))? == "KEY=1", ".env copied")?;
    let removal = worktree::removal(&made.folder, Some(distro))?;
    expect(removal.uncommitted == 0 && removal.unmerged == Some(0), &format!("{removal:?}"))?;
    removal.perform()?;
    let left = sh(distro, &format!("ls -d '{}' 2>/dev/null; git -C {PLACE}/shop branch --list 'feat/*'", made.folder)).unwrap_or_default();
    expect(left.is_empty(), &left)
}

fn asks(distro: &str) -> Result<(), String> {
    let system = "It's one line, with $HOME and `ticks`.";
    let script = format!("PATH={PLACE}/bin:$PATH; {}", quick::wsl_script(system));
    let mut child = answer::wsl_command(distro, &script, &[]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let _ = std::io::Write::write_all(&mut child.stdin.take().expect("piped"), b"the question");
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    let reply = said.rsplit(quick::MARK).next().unwrap_or_default().trim().to_string();
    expect(reply == format!("11 {system}\nthe question"), &format!("{said}{}", String::from_utf8_lossy(&out.stderr)))
}

/// Newer Windows builds let a folder go while a program runs in it, older ones don't: either way
/// what `wait_until_free` says must be true.
fn held_folder() -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("agterm-held-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let mut command = Command::new("ping");
    let mut child = node::hidden(&mut command).args(["-n", "60", "127.0.0.1"]).current_dir(&folder).stdout(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let running = child.try_wait().is_ok_and(|status| status.is_none());
    let said = worktree::wait_until_free(&folder);
    let went = std::fs::remove_dir(&folder).is_ok() && !folder.exists();
    let _ = child.kill();
    let _ = child.wait();
    let after = went || (worktree::wait_until_free(&folder).is_ok() && std::fs::remove_dir(&folder).is_ok());
    println!("selftest: a folder in use could be removed: {went}");
    expect(running && said.is_ok() == went && after, &format!("running {running}, {said:?}, went {went}, after {after}"))
}

/// One "ok" or "FAIL" line a check.
pub fn check(distro: Option<&str>) -> Vec<String> {
    let line = |name: &str, result: Result<(), String>| result.map_or_else(|e| format!("FAIL {name}: {e}"), |()| format!("ok {name}"));
    let mut lines = Vec::new();
    if cfg!(windows) {
        lines.push(line("a folder in use isn't removed", held_folder()));
    }
    let Some(distro) = distro else { return lines };
    lines.push(line("setup", sh(distro, SETUP).map(|_| ())));
    lines.push(line("commit and push in WSL", commits(distro)));
    let title = "Fix \"it\" for $5 & `more`";
    let passed = sh(distro, &format!("git -C {PLACE}/shop config agterm.title ''")).and_then(|_| {
        crate::changes::git(Some(distro), &format!("{PLACE}/shop"), &["config", "agterm.title", title]);
        let kept = sh(distro, &format!("git -C {PLACE}/shop config agterm.title"))?;
        expect(kept == title, &kept)
    });
    lines.push(line("a title reaches WSL whole", passed));
    lines.push(line("worktree in WSL", worktrees(distro)));
    lines.push(line("asking the distro's claude", asks(distro)));
    let _ = sh(distro, &format!("rm -rf {PLACE}"));
    lines
}
