//! Opening a pull request with the GitHub CLI, as the Mac app's Commit window does: the fast model
//! writes the title and body, or the commits do when it can't.

use super::Repo;
use crate::quick;
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const PATCH_CHARACTERS: usize = 12_000;

/// One line without double quotes: it may pass through a batch file.
const INSTRUCTIONS: &str = "You write GitHub pull request titles and descriptions. Reply with the title on the first line (under 70 characters, \
plain text), a blank line, then a markdown body: ## Summary with one to four bullets saying what changed and why, and ## Testing only if the diff \
adds or changes tests. No code fences around the reply, no preamble.";

/// GitHub's CLI, on PATH or where its installer puts it.
fn native_gh() -> Option<PathBuf> {
    let name = if cfg!(windows) { "gh.exe" } else { "gh" };
    let installed = std::env::var_os("ProgramFiles").map(|d| PathBuf::from(d).join("GitHub CLI"));
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).chain(installed).map(|d| d.join(name)).find(|p| p.is_file())
}

/// `gh` for the repository's side, in its folder.
fn gh(repo: &Repo) -> Result<Command, String> {
    Ok(match &repo.distro {
        Some(distro) => {
            let mut command = Command::new("wsl.exe");
            command.args(["-d", distro, "--cd", &repo.root, "-e", "env", "GH_PROMPT_DISABLED=1", "gh"]);
            command
        }
        None => {
            let mut command = Command::new(native_gh().ok_or("Opening a pull request needs the GitHub CLI (gh), signed in. Get it at cli.github.com.")?);
            command.current_dir(&repo.root);
            command
        }
    })
}

/// The branch pull requests go into: where a worktree's branch was made from, or the default one.
pub fn target(repo: &Repo, branch: &str) -> Option<String> {
    let made_from = repo.line(&["config", "--get", &format!("branch.{branch}.agterm-base")]);
    let default = || {
        let origin = repo.line(&["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]).and_then(|r| r.strip_prefix("refs/remotes/origin/").map(String::from));
        origin.or_else(|| ["main", "master"].into_iter().find(|b| repo.git(&["rev-parse", "--verify", "-q", &format!("refs/heads/{b}")]).is_some()).map(String::from))
    };
    made_from.or_else(default).filter(|base| base != branch)
}

/// The title and the body in a reply.
fn parse(reply: &str) -> Option<(String, String)> {
    let text = reply.lines().filter(|l| !l.trim().starts_with("```")).collect::<Vec<_>>().join("\n");
    let (title, body) = text.trim().split_once('\n').unwrap_or((text.trim(), ""));
    let title = title.trim().trim_start_matches("# ").trim_start_matches("Title:").trim();
    (!title.is_empty()).then(|| (title.to_string(), body.trim().to_string()))
}

fn write(repo: &Repo, base: &str) -> (String, String) {
    let origin = format!("origin/{base}");
    let from = if repo.git(&["rev-parse", "--verify", "-q", &origin]).is_some() { &origin } else { base };
    let ask = |args: &[&str]| repo.git(args).unwrap_or_default();
    let commits = ask(&["log", "--reverse", "--format=- %s", &format!("{from}..HEAD")]);
    let range = format!("{from}...HEAD");
    let patch: String = ask(&["diff", "--no-color", "--no-ext-diff", &range]).chars().take(PATCH_CHARACTERS).collect();
    let request = format!("Commits:\n{commits}\nFiles:\n{}\nDiff:\n{patch}", ask(&["diff", "--stat=100", &range]));
    let written = quick::reply(repo.distro.as_deref(), INSTRUCTIONS, &request, &Default::default()).ok().and_then(|r| parse(&r));
    written.unwrap_or_else(|| {
        let title = commits.lines().next().and_then(|l| l.strip_prefix("- ")).unwrap_or("Changes").to_string();
        (title, format!("## Summary\n{commits}"))
    })
}

/// The branch's open pull request, or a new one; its address. The branch is already pushed.
pub fn open(repo: &Repo, branch: &str, base: &str) -> Result<String, String> {
    open_with(&|| gh(repo), branch, base, || write(repo, base))
}

fn open_with(gh: &dyn Fn() -> Result<Command, String>, branch: &str, base: &str, write: impl FnOnce() -> (String, String)) -> Result<String, String> {
    let run = |args: &[&str], input: &str| {
        let mut command = gh()?;
        command.env("GH_PROMPT_DISABLED", "1").args(args);
        super::feed(&mut command, input)
    };
    let mine = run(&["pr", "list", "--head", branch, "--base", base, "--state", "open", "--json", "url", "--limit", "1"], "")?;
    if let Some(url) = serde_json::from_str::<Value>(&mine).ok().and_then(|v| v[0]["url"].as_str().map(String::from)) {
        return Ok(url);
    }
    let (title, body) = write();
    let said = run(&["pr", "create", "--title", &title, "--body-file", "-", "--base", base, "--head", branch], &body)?;
    said.lines().rev().map(str::trim).find(|l| l.starts_with("https://")).map(String::from).ok_or_else(|| format!("gh didn't say where the pull request is: {said}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_becomes_a_title_and_body() {
        assert_eq!(parse("```\n# Fix login\n\n## Summary\n- x\n```").unwrap(), ("Fix login".into(), "## Summary\n- x".into()));
        assert_eq!(parse("Title: Fix").unwrap(), ("Fix".into(), String::new()));
        assert_eq!(parse("\n"), None);
    }

    #[cfg(unix)]
    #[test]
    fn opens_one_or_finds_the_open_one() {
        let dir = tempfile::tempdir().unwrap();
        let fake = |name: &str, list: &str| {
            let path = dir.path().join(name);
            let log = dir.path().join("log");
            std::fs::write(&path, format!("#!/bin/sh\nif [ \"$2\" = list ]; then echo '{list}'; else printf '%s|' \"$@\" > {0}; cat >> {0}; echo https://github.com/a/b/pull/7; fi\n", log.display())).unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
            path
        };
        let (none, one) = (fake("none", "[]"), fake("one", r#"[{"url":"https://github.com/a/b/pull/3"}]"#));
        let text = || ("Fix \"it\"".to_string(), "Body\nline".to_string());
        assert_eq!(open_with(&|| Ok(Command::new(&none)), "x", "main", text).unwrap(), "https://github.com/a/b/pull/7");
        assert_eq!(std::fs::read_to_string(dir.path().join("log")).unwrap(), "pr|create|--title|Fix \"it\"|--body-file|-|--base|main|--head|x|Body\nline");
        assert_eq!(open_with(&|| Ok(Command::new(&one)), "x", "main", || panic!("not written")).unwrap(), "https://github.com/a/b/pull/3");
    }
}
