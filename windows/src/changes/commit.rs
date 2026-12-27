//! Committing from agterm, as the Mac app's `GitActions` and `GitPublish` do: everything in the
//! working tree, with a message the fast model drafts, then a push when asked. Every function
//! blocks.

use super::Repo;
use crate::quick;

const PATCH_CHARACTERS: usize = 12_000;

/// One line without double quotes: it may pass through a batch file.
const INSTRUCTIONS: &str = "You write git commit messages. Reply with the message only: no quotes, no code fences, no preamble. First line: an \
imperative summary under 72 characters. If the recent subjects use a style, such as fix: or feat:, use the same style. Add a blank line and a body \
of one to four short lines only when the reason for the change isn't obvious from the summary.";

/// The repository as it was when Commit opened.
#[derive(Clone, Debug, PartialEq)]
pub struct Status {
    pub repo: Repo,
    pub branch: String,
    /// `git status --short` lines.
    pub changes: Vec<String>,
    /// Commits this branch on `remote` doesn't have; None when it isn't there yet.
    pub ahead: Option<usize>,
    /// Where a push goes: the remote the branch tracks, or origin, or the only one.
    pub remote: Option<String>,
    tracks: bool,
    /// The branch a pull request goes into; None on the default branch itself.
    pub target: Option<String>,
    distro: Option<String>,
}

impl Status {
    pub fn read(dir: &str, distro: Option<&str>) -> Result<Status, String> {
        let repo = Repo::find(dir, distro)?;
        let branch = repo.line(&["symbolic-ref", "--short", "-q", "HEAD"]).ok_or("No branch is checked out, so there's nothing to commit to.")?;
        let changes = repo.git(&["status", "--porcelain", "-uall"]).ok_or("git couldn't read this repository.")?.lines().map(String::from).collect();
        let remotes = repo.git(&["remote"]).unwrap_or_default();
        let names: Vec<&str> = remotes.lines().collect();
        let tracked = repo.line(&["config", "--get", &format!("branch.{branch}.remote")]).filter(|r| names.contains(&r.as_str()));
        let tracks = tracked.is_some();
        let remote = tracked.or(names.iter().find(|r| **r == "origin").or(names.first().filter(|_| names.len() == 1)).map(|r| r.to_string()));
        let ahead = remote.as_ref().and_then(|r| repo.line(&["rev-list", "--count", &format!("refs/remotes/{r}/{branch}..HEAD")])?.parse().ok());
        let target = super::pull::target(&repo, &branch);
        Ok(Status { repo, branch, changes, ahead, remote, tracks, target, distro: distro.map(String::from) })
    }

    /// A message for what would be committed now.
    pub fn draft(&self) -> Result<String, String> {
        let head = self.repo.head();
        let new: String = self.changes.iter().filter_map(|l| l.strip_prefix("?? ")).map(|f| format!(" {f} (new file)\n")).collect();
        let stat = self.repo.git(&["diff", &head, "--stat=100"]).unwrap_or_default() + &new;
        let patch = self.repo.git(&["diff", &head, "--no-color", "--no-ext-diff"]).unwrap_or_default();
        let subjects = self.repo.git(&["log", "-8", "--format=- %s"]).unwrap_or_default();
        let cut: String = patch.chars().take(PATCH_CHARACTERS).collect();
        let more = if cut.len() < patch.len() { "\n… (diff cut here)" } else { "" };
        let recent = if subjects.is_empty() { subjects } else { format!("Recent commit subjects:\n{subjects}\n") };
        let reply = quick::reply(self.distro.as_deref(), INSTRUCTIONS, &format!("{recent}Files:\n{stat}\nDiff:\n{cut}{more}"), &Default::default())?;
        clean(&reply).ok_or_else(|| "The model didn't write a message.".into())
    }

    fn still_here(&self) -> Result<(), String> {
        match self.repo.line(&["symbolic-ref", "--short", "-q", "HEAD"]) {
            Some(now) if now == self.branch => Ok(()),
            now => Err(format!("The folder moved to {} since this opened. Close this and open Commit again.", now.as_deref().unwrap_or("no branch"))),
        }
    }

    /// Stages everything and commits it. Nothing left to commit counts as done: an attempt whose
    /// push failed is tried again from here.
    pub fn commit(&self, message: &str) -> Result<(), String> {
        self.still_here()?;
        // Staging a file marks its conflict resolved, markers and all.
        if self.repo.run(&["ls-files", "-u"], "")?.lines().next().is_some() {
            return Err("Some files still have merge conflicts. Resolve and stage them first.".into());
        }
        self.repo.run(&["add", "-A"], "")?;
        if self.repo.git(&["diff", "--cached", "--quiet"]).is_some() {
            return Ok(());
        }
        self.repo.run(&["commit", "-F", "-"], message).map(|_| ())
    }

    /// The repository after a step failed.
    pub fn again(&self) -> Result<Status, String> {
        Status::read(&self.repo.root, self.distro.as_deref())
    }

    /// Always this branch by name, whatever push.default says. What it tracks stays as it was.
    pub fn push(&self) -> Result<(), String> {
        self.still_here()?;
        let remote = self.remote.as_deref().ok_or("This repository has no remote to push to.")?;
        let refs = format!("refs/heads/{0}:refs/heads/{0}", self.branch);
        let track: &[&str] = if self.tracks { &[] } else { &["-u"] };
        self.repo.run(&[&["push"], track, &[remote, refs.as_str()]].concat(), "").map(|_| ())
    }
}

/// The message without fences, a label or quotes around it.
fn clean(reply: &str) -> Option<String> {
    let text = reply.lines().filter(|l| !l.trim().starts_with("```")).collect::<Vec<_>>().join("\n");
    let mut text = text.trim();
    for label in ["commit message:", "message:"] {
        if text.get(..label.len()).is_some_and(|start| start.eq_ignore_ascii_case(label)) {
            text = text[label.len()..].trim();
        }
    }
    for quote in ['"', '\'', '`'] {
        text = text.strip_prefix(quote).and_then(|t| t.strip_suffix(quote)).unwrap_or(text);
    }
    (!text.is_empty()).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let set = ["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"];
        assert!(Command::new("git").arg("-C").arg(dir).args(set).args(args).output().unwrap().status.success(), "{args:?}");
    }

    #[test]
    fn commits_everything_and_pushes_the_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, remote) = (dir.path().join("shop"), dir.path().join("remote.git"));
        std::fs::create_dir_all(&repo).unwrap();
        git(dir.path(), &["init", "-q", "--bare", "remote.git"]);
        git(&repo, &["init", "-q", "-b", "main"]);
        for (key, value) in [("user.name", "t"), ("user.email", "t@t"), ("commit.gpgsign", "false"), ("core.hooksPath", "/dev/null")] {
            git(&repo, &["config", key, value]);
        }
        git(&repo, &["remote", "add", "origin", &remote.to_string_lossy()]);
        std::fs::write(repo.join("a.txt"), "a").unwrap();
        let status = Status::read(&repo.to_string_lossy(), None).unwrap();
        assert_eq!((status.branch.as_str(), status.changes.as_slice(), status.ahead), ("main", &["?? a.txt".to_string()][..], None));
        status.commit("feat: add a\n\nIt \"quotes\" things.").unwrap();
        status.commit("again").unwrap();
        status.push().unwrap();
        let after = Status::read(&repo.to_string_lossy(), None).unwrap();
        assert!(after.changes.is_empty() && after.ahead == Some(0));
        assert_eq!(after.repo.line(&["log", "--format=%B"]).unwrap(), "feat: add a\n\nIt \"quotes\" things.");
        git(&repo, &["checkout", "-qb", "other"]);
        assert!(status.commit("x").unwrap_err().contains("moved to other"));
        // A branch that tracks another remote goes there, not to origin; two unknown remotes: nowhere.
        git(&repo, &["remote", "add", "private", &remote.to_string_lossy()]);
        git(&repo, &["config", "branch.other.remote", "private"]);
        assert_eq!(status.again().unwrap().remote.as_deref(), Some("private"));
        git(&repo, &["config", "--unset", "branch.other.remote"]);
        git(&repo, &["remote", "rename", "origin", "public"]);
        assert_eq!(status.again().unwrap().remote, None);
    }

    #[test]
    fn conflicts_are_never_committed() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path();
        let write = |text: &str| std::fs::write(repo.join("a.txt"), text).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        for (branch, text) in [("main", "one"), ("b", "two"), ("main", "three")] {
            if branch == "b" { git(repo, &["checkout", "-qb", "b"]) } else if text == "three" { git(repo, &["checkout", "-q", "main"]) }
            write(text);
            git(repo, &["add", "."]);
            git(repo, &["commit", "-qm", text]);
        }
        let _ = Command::new("git").arg("-C").arg(repo).args(["merge", "b"]).output();
        let status = Status::read(&repo.to_string_lossy(), None).unwrap();
        assert!(status.commit("x").unwrap_err().contains("conflicts"));
    }

    /// Asks the model for real, on your account: `cargo test real_draft -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real_draft() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("greet.py"), "def greet(name):\n    return 'Hello ' + name\n").unwrap();
        println!("{}", Status::read(&dir.path().to_string_lossy(), None).unwrap().draft().unwrap());
    }

    #[test]
    fn a_reply_becomes_a_message() {
        assert_eq!(clean("```\nCommit message: \"fix: a thing\"\n```").unwrap(), "fix: a thing");
        assert_eq!(clean("fix: a\n\nBecause b.\n").unwrap(), "fix: a\n\nBecause b.");
        assert_eq!(clean("``` \n"), None);
    }
}
