//! Worktrees agterm makes, `~/.agterm/worktrees/<repo>/<branch>`: a branch in a folder of its own,
//! with the ignored .env files it needs, as the Mac app's `WorktreeActions`. Every function blocks.

use super::{git, Repo};
use crate::node::hidden;
use crate::paths;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const SETUP_SCRIPT: &str = ".agterm/worktree-setup.sh";
const PLACE: &str = "/.agterm/worktrees/";
const LONGEST: usize = 60;
const ADJECTIVES: [&str; 12] = ["amber", "brisk", "calm", "clever", "eager", "gentle", "keen", "nimble", "quiet", "rapid", "steady", "sunny"];
const NOUNS: [&str; 12] = ["badger", "comet", "falcon", "fern", "fox", "harbor", "heron", "maple", "otter", "pine", "river", "wren"];

#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub folder: String,
    /// The repository has a setup script, for the new tab to run first.
    pub setup: bool,
}

/// The worktree a tab is in, and what removing it would lose.
#[derive(Clone, Debug, PartialEq)]
pub struct Removal {
    pub folder: String,
    pub branch: String,
    pub uncommitted: usize,
    /// Commits only its branch has; None when that can't be told.
    pub unmerged: Option<usize>,
    /// The repository's own checkout.
    pub main: String,
    pub distro: Option<String>,
    /// What the uncommitted files were, to notice any change since.
    seen: String,
}

/// A branch name git accepts, from whatever was typed: "Fix login!" → "fix-login".
pub fn branch_name(raw: &str) -> String {
    let mut name = String::new();
    for c in raw.to_lowercase().chars() {
        let c = if c.is_whitespace() || c == '_' { '-' } else { c };
        let again = "-./".contains(c) && name.ends_with(c);
        if (c.is_ascii_alphanumeric() || "-./".contains(c)) && !again {
            name.push(c);
        }
    }
    let ends = |c: char| "-.".contains(c);
    let parts: Vec<&str> = name.split('/').map(|p| p.trim_matches(ends)).map(|p| p.strip_suffix(".lock").unwrap_or(p).trim_matches(ends)).filter(|p| !p.is_empty()).collect();
    parts.join("/").chars().take(LONGEST).collect::<String>().trim_matches(|c| "-./".contains(c)).to_string()
}

/// A short, readable default like `agterm/quiet-fox`.
pub fn suggested(seed: usize) -> String {
    format!("agterm/{}-{}", ADJECTIVES[seed % ADJECTIVES.len()], NOUNS[seed / ADJECTIVES.len() % NOUNS.len()])
}

/// Whether `folder` is in a worktree agterm made.
pub fn is_managed(folder: &str) -> bool {
    folder.replace('\\', "/").contains(PLACE)
}

/// Ignored settings a new checkout needs to run: .env, .env.* and .envrc, up to two folders deep.
fn env_files(ignored: &str) -> Vec<&str> {
    ignored.split('\0').filter(|path| {
        let parts: Vec<&str> = path.split('/').collect();
        let name = parts[parts.len() - 1];
        parts.len() <= 3 && !parts.contains(&"node_modules") && (name == ".env" || name == ".envrc" || name.starts_with(".env."))
    }).collect()
}

fn home(distro: Option<&str>) -> Option<String> {
    let Some(distro) = distro else {
        return Some(agterm_worker::config::home().to_string_lossy().replace('\\', "/"));
    };
    let out = hidden(Command::new("wsl.exe").args(["-d", distro, "-e", "sh", "-c", "printf %s \"$HOME\""])).stdin(Stdio::null()).output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|h| h.starts_with('/'))
}

/// A folder of the repository's side as Windows opens it.
fn reach(folder: &str, distro: Option<&str>) -> PathBuf {
    distro.map_or_else(|| PathBuf::from(folder), |d| paths::from_wsl(folder, d))
}

/// The repository's own checkout, also from inside one of its worktrees.
fn main_checkout(repo: &Repo) -> Result<String, String> {
    let common = repo.line(&["rev-parse", "--path-format=absolute", "--git-common-dir"]).unwrap_or_default().replace('\\', "/");
    common.strip_suffix("/.git").map(String::from).ok_or_else(|| "Worktrees need a git repository with a .git folder.".into())
}

/// A new folder with `branch` checked out, made from the current commit if it doesn't exist.
pub fn create(dir: &str, distro: Option<&str>, branch: &str) -> Result<Made, String> {
    let repo = Repo::find(dir, distro)?;
    let main = main_checkout(&repo)?;
    let home = home(distro).ok_or("Couldn't find your home folder there.")?;
    let name = main.rsplit('/').next().unwrap_or("repo");
    let folder = format!("{home}{PLACE}{name}/{}", branch.replace('/', "-"));
    if reach(&folder, distro).exists() {
        return Err(format!("{folder} already exists."));
    }
    let exists = repo.git(&["rev-parse", "--verify", "-q", &format!("refs/heads/{branch}")]).is_some();
    let base = repo.line(&["symbolic-ref", "--short", "-q", "HEAD"]);
    if exists {
        repo.run(&["worktree", "add", &folder, branch], "")?;
    } else {
        repo.run(&["worktree", "add", "-b", branch, &folder, "HEAD"], "")?;
        if let Some(base) = base {
            repo.run(&["config", &format!("branch.{branch}.agterm-base"), &base], "")?;
        }
    }
    let ignored = repo.git(&["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"]).unwrap_or_default();
    let tree = Repo { root: folder.clone(), distro: repo.distro.clone() };
    for file in env_files(&ignored) {
        let to = reach(&folder, distro).join(file);
        // The branch may have its own, or not ignore it, and then it would be committed. git says
        // no for a path behind a link too.
        if to.symlink_metadata().is_ok() || tree.git(&["check-ignore", "-q", "--", file]).is_none() {
            continue;
        }
        let _ = to.parent().map(std::fs::create_dir_all);
        std::fs::copy(repo.path(file), to).map_err(|e| format!("The worktree is ready in {folder}, but {file} couldn't be copied: {e}"))?;
    }
    Ok(Made { setup: reach(&folder, distro).join(SETUP_SCRIPT).exists(), folder })
}

/// What removing the worktree `dir` is in would lose.
pub fn removal(dir: &str, distro: Option<&str>) -> Result<Removal, String> {
    let repo = Repo::find(dir, distro)?;
    if !is_managed(&repo.root) {
        return Err("This tab isn't in a worktree agterm made.".into());
    }
    let main = main_checkout(&repo)?;
    let branch = repo.line(&["symbolic-ref", "--short", "-q", "HEAD"]).unwrap_or_default();
    let base = repo.line(&["config", "--get", &format!("branch.{branch}.agterm-base")]);
    let unmerged = base.and_then(|base| repo.line(&["rev-list", "--count", &format!("{base}..HEAD")])?.parse().ok());
    let (uncommitted, seen) = dirty(&repo)?;
    Ok(Removal { uncommitted, seen, folder: repo.root, branch, unmerged, main, distro: distro.map(String::from) })
}

/// How many files aren't committed, and text that differs once any of them, or HEAD, changes.
fn dirty(repo: &Repo) -> Result<(usize, String), String> {
    let status = repo.run(&["status", "--porcelain", "-uall"], "")?;
    let diff = repo.run(&["diff", &repo.head(), "--binary", "--no-ext-diff"], "")?;
    let new = repo.untracked().into_iter().map(|file| {
        let meta = repo.path(&file).symlink_metadata();
        format!("{file} {:?}\n", meta.map(|m| (m.len(), m.modified().ok())).ok())
    });
    Ok((status.lines().count(), format!("{}\n{status}{diff}{}", repo.head(), new.collect::<String>())))
}

/// Windows deletes no folder a program is running in, and git would leave it half removed. A folder
/// that can be renamed is free; the shells of the tabs just closed take a moment to go.
pub(crate) fn wait_until_free(folder: &Path) -> Result<(), String> {
    let aside = folder.with_extension("removing");
    for _ in 0..25 {
        if std::fs::rename(folder, &aside).is_ok() {
            return std::fs::rename(&aside, folder).map_err(|e| format!("The worktree is now at {}: {e}", aside.display()));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(format!("A program still has {} open, so nothing was removed. Close it and try again.", folder.display()))
}

impl Removal {
    /// Removes the folder; the branch stays unless everything on it is merged. Stops when files
    /// changed since you were told what would be lost: an agent may still be writing.
    pub fn perform(&self) -> Result<(), String> {
        let distro = self.distro.as_deref();
        let tree = Repo { root: self.folder.clone(), distro: self.distro.clone() };
        if cfg!(windows) && distro.is_none() {
            wait_until_free(Path::new(&self.folder))?;
        }
        // Last, once the tabs' agents can't write any more.
        let (now, seen) = dirty(&tree)?;
        if seen != self.seen {
            return Err("Files here changed since this opened, so nothing was removed. Its tabs come back with Ctrl+Shift+T. Open this again to see what would be lost.".into());
        }
        let main = Repo { root: self.main.clone(), distro: self.distro.clone() };
        let force: &[&str] = if now > 0 { &["--force"] } else { &[] };
        main.run(&[&["worktree", "remove"], force, &[self.folder.as_str()]].concat(), "")?;
        if self.unmerged == Some(0) && self.uncommitted == 0 {
            // -d refuses a branch whose commits aren't merged.
            let _ = git(distro, &self.main, &["branch", "-d", &self.branch]);
        }
        // No empty folder left for the repository; one with more worktrees stays.
        let _ = reach(&self.folder, distro).parent().map(|p: &Path| std::fs::remove_dir(p));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_git_accepts() {
        assert_eq!(branch_name("Fix  the login_page!"), "fix-the-login-page");
        assert_eq!(branch_name("feat//New..Thing/.lock"), "feat/new.thing/lock");
        assert_eq!(branch_name("a.lock/-b-"), "a/b");
        assert_eq!(branch_name("!!"), "");
        assert_eq!(suggested(12 * 4 + 8), "agterm/quiet-fox");
        assert!(is_managed(r"C:\Users\me\.agterm\worktrees\shop\x") && !is_managed("/home/me/shop"));
    }

    #[test]
    fn env_files_near_the_top_only() {
        assert_eq!(env_files("a.log\0.env\0web/.env.local\0node_modules/\0a/b/c/.env\0.envrc\0"), [".env", "web/.env.local", ".envrc"]);
    }

    #[test]
    fn a_branch_that_would_commit_env_files_gets_none() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join(format!("shop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let repo = Repo { root: root.to_string_lossy().into_owned(), distro: None };
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "t"], &["config", "user.email", "t@t"], &["config", "commit.gpgsign", "false"], &["config", "core.hooksPath", "/dev/null"], &["commit", "-qm", "one", "--allow-empty"], &["branch", "old"]] {
            repo.run(args, "").unwrap();
        }
        std::fs::write(root.join(".gitignore"), ".env\n").unwrap();
        std::fs::write(root.join(".env"), "KEY=1").unwrap();
        let made = create(&repo.root, None, "old").unwrap();
        assert!(!Path::new(&made.folder).join(".env").exists());
        removal(&made.folder, None).unwrap().perform().unwrap();
    }

    #[test]
    fn a_free_folder_keeps_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("fix-1.2");
        std::fs::create_dir(&folder).unwrap();
        wait_until_free(&folder).unwrap();
        assert!(folder.exists() && std::fs::read_dir(dir.path()).unwrap().count() == 1);
    }

    #[test]
    fn makes_and_removes_one() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap().join(format!("shop-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let repo = Repo { root: root.to_string_lossy().into_owned(), distro: None };
        for args in [&["init", "-q", "-b", "main"][..], &["config", "user.name", "t"], &["config", "user.email", "t@t"], &["config", "commit.gpgsign", "false"], &["config", "core.hooksPath", "/dev/null"]] {
            repo.run(args, "").unwrap();
        }
        std::fs::write(root.join(".gitignore"), ".env\n").unwrap();
        repo.run(&["add", "-A"], "").unwrap();
        repo.run(&["commit", "-qm", "one"], "").unwrap();
        std::fs::write(root.join(".env"), "KEY=1").unwrap();
        let made = create(&repo.root, None, "feat/x").unwrap();
        assert!(made.folder.ends_with("/feat-x") && !made.setup);
        assert_eq!(std::fs::read_to_string(Path::new(&made.folder).join(".env")).unwrap(), "KEY=1");
        assert!(create(&repo.root, None, "feat/x").unwrap_err().contains("already exists"));
        assert!(removal(&repo.root, None).is_err());
        let removal = super::removal(&made.folder, None).unwrap();
        assert_eq!((removal.branch.as_str(), removal.uncommitted, removal.unmerged), ("feat/x", 0, Some(0)));
        std::fs::write(Path::new(&made.folder).join("new.txt"), "x").unwrap();
        assert!(removal.perform().unwrap_err().contains("nothing was removed"));
        let removal = super::removal(&made.folder, None).unwrap();
        std::fs::write(Path::new(&made.folder).join("new.txt"), "more").unwrap();
        assert!(removal.perform().unwrap_err().contains("nothing was removed"), "the same file, changed again");
        super::removal(&made.folder, None).unwrap().perform().unwrap();
        assert!(!Path::new(&made.folder).parent().unwrap().exists());
        assert!(repo.git(&["rev-parse", "--verify", "-q", "refs/heads/feat/x"]).is_some(), "kept: it had uncommitted changes");
    }
}
