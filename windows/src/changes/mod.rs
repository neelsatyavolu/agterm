//! What changed in a tab's repository: since its agent started, since the last commit, or on its
//! branch. The same git calls as the Mac app (`GitPoller.swift`, `Review/DiffLoader.swift`).

pub mod commit;
pub mod diff;
pub mod pull;
pub mod worktree;

use crate::node::hidden;
use diff::{Document, FileChange};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::OnceLock;

/// Git's well-known empty tree, for a repository with no commits yet.
const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";
const MAX_LINES: usize = 5_000;
const MAX_NEW_FILE: u64 = 2_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Agent,
    Uncommitted,
    Branch,
}

pub const SCOPES: [Scope; 3] = [Scope::Agent, Scope::Uncommitted, Scope::Branch];

impl Scope {
    pub fn title(self) -> &'static str {
        match self {
            Scope::Agent => "Agent",
            Scope::Uncommitted => "Uncommitted",
            Scope::Branch => "Branch",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Scope::Agent => "What the agent in this tab changed since it started",
            Scope::Uncommitted => "Every change not committed yet",
            Scope::Branch => "Everything on this branch since it split from the default branch",
        }
    }
}

/// The working tree when an agent started. `git stash create` records uncommitted changes as a
/// commit without touching the tree or the stash list.
#[derive(Clone, Debug, PartialEq)]
pub struct Baseline {
    pub commit: String,
    pub untracked: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    pub files: Vec<FileChange>,
    /// "since the agent started", "since origin/main".
    pub since: String,
    base: String,
}

/// A repository, and how to run git in it: with Git for Windows, or inside its WSL distro.
#[derive(Clone, Debug, PartialEq)]
pub struct Repo {
    pub root: String,
    distro: Option<String>,
}

/// Git for Windows, on PATH or where its installer puts it.
pub fn native_git() -> Option<&'static PathBuf> {
    static GIT: OnceLock<Option<PathBuf>> = OnceLock::new();
    GIT.get_or_init(|| {
        let name = if cfg!(windows) { "git.exe" } else { "git" };
        let path = std::env::var_os("PATH").unwrap_or_default();
        let installed = ["ProgramFiles", "LOCALAPPDATA"].into_iter().filter_map(std::env::var_os).flat_map(|d| {
            let dir = PathBuf::from(d);
            [dir.join(r"Git\cmd"), dir.join(r"Programs\Git\cmd")]
        });
        std::env::split_paths(&path).chain(installed).map(|d| d.join(name)).find(|p| p.is_file())
    })
    .as_ref()
}

pub fn git(distro: Option<&str>, dir: &str, args: &[&str]) -> Option<String> {
    let mut command = match distro {
        Some(distro) => {
            let mut c = Command::new("wsl.exe");
            c.args(["-d", distro, "-e", "git"]);
            c
        }
        None => Command::new(native_git()?),
    };
    // --no-optional-locks: never fight an agent for .git/index.lock.
    let out = hidden(&mut command).args(["--no-optional-locks", "-C", dir]).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Runs a step with `input`: its output, or the last lines of what it said when it failed.
fn feed(command: &mut Command, input: &str) -> Result<String, String> {
    let mut child = hidden(command).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if out.status.success() {
        return Ok(String::from_utf8_lossy(&out.stdout).into_owned());
    }
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let lines: Vec<&str> = said.lines().filter(|l| !l.trim().is_empty()).collect();
    Err(lines[lines.len().saturating_sub(6)..].join("\n"))
}

impl Repo {
    /// The repository `dir` is in; what to say when there's none.
    pub fn find(dir: &str, distro: Option<&str>) -> Result<Repo, &'static str> {
        if distro.is_none() && native_git().is_none() {
            return Err("Install Git for Windows, then restart agterm, to see changes here.");
        }
        // git reads an empty folder as the one agterm runs in.
        if dir.is_empty() {
            return Err("This tab's folder isn't known yet. Try again in a moment.");
        }
        let root = git(distro, dir, &["rev-parse", "--show-toplevel"]).map(|r| r.trim().to_string()).filter(|r| !r.is_empty());
        root.map(|root| Repo { root, distro: distro.map(String::from) }).ok_or("This folder isn't in a git repository.")
    }

    fn git(&self, args: &[&str]) -> Option<String> {
        git(self.distro.as_deref(), &self.root, args)
    }

    /// For steps that change something: what git said when it failed. It never asks for a password
    /// in a terminal, which there isn't.
    fn run(&self, args: &[&str], input: &str) -> Result<String, String> {
        let mut command = match &self.distro {
            Some(distro) => {
                let mut c = Command::new("wsl.exe");
                c.args(["-d", distro, "-e", "env", "GIT_TERMINAL_PROMPT=0", "git"]);
                c
            }
            None => Command::new(native_git().ok_or("Git isn't installed.")?),
        };
        command.env("GIT_TERMINAL_PROMPT", "0").args(["-C", &self.root]).args(args);
        feed(&mut command, input)
    }

    fn line(&self, args: &[&str]) -> Option<String> {
        self.git(args).map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
    }

    fn head(&self) -> String {
        self.line(&["rev-parse", "--verify", "-q", "HEAD"]).unwrap_or_else(|| EMPTY_TREE.into())
    }

    fn untracked(&self) -> BTreeSet<String> {
        let out = self.git(&["ls-files", "--others", "--exclude-standard", "-z"]).unwrap_or_default();
        out.split('\0').filter(|s| !s.is_empty()).map(String::from).collect()
    }

    pub fn baseline(&self) -> Baseline {
        Baseline { commit: self.line(&["stash", "create"]).unwrap_or_else(|| self.head()), untracked: self.untracked() }
    }

    /// A file of the repository as Windows opens it.
    fn path(&self, file: &str) -> PathBuf {
        match &self.distro {
            Some(distro) => crate::paths::from_wsl(&format!("{}/{file}", self.root), distro),
            None => Path::new(&self.root).join(file),
        }
    }

    fn read_new(&self, file: &str) -> Option<Vec<u8>> {
        let path = self.path(file);
        std::fs::metadata(&path).ok().filter(|m| m.is_file() && m.len() <= MAX_NEW_FILE)?;
        std::fs::read(path).ok()
    }

    /// The commit a scope compares with, and what to call it.
    fn base(&self, scope: Scope, agent: Option<&Baseline>) -> Result<(String, String), String> {
        match (scope, agent) {
            (Scope::Agent, Some(start)) => Ok((start.commit.clone(), "since the agent started".into())),
            (Scope::Agent, None) => Err("No agent has started in this tab yet.".into()),
            (Scope::Uncommitted, _) => Ok((self.head(), "since the last commit".into())),
            (Scope::Branch, _) => {
                let origin = self.line(&["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]);
                let locals = self.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/main", "refs/heads/master"]).unwrap_or_default();
                let name = diff::default_branch(origin.as_deref(), &locals.lines().collect::<Vec<_>>()).ok_or("There's no main branch to compare with.")?;
                let split = self.line(&["merge-base", &name, "HEAD"]).ok_or_else(|| format!("This branch has nothing in common with {name}."))?;
                Ok((split, format!("since {name}")))
            }
        }
    }

    pub fn listing(&self, scope: Scope, agent: Option<&Baseline>) -> Result<Listing, String> {
        let (base, since) = self.base(scope, agent)?;
        let numstat = self.git(&["diff", "--numstat", "-z", "-M", "--no-ext-diff", &base]).ok_or("git couldn't read the changes.")?;
        let mut files = diff::parse_numstat(&numstat);
        let before = agent.filter(|_| scope == Scope::Agent).map(|a| &a.untracked);
        files.extend(self.untracked().into_iter().filter(|f| !before.is_some_and(|b| b.contains(f))).map(|path| {
            let data = self.read_new(&path);
            let binary = data.as_ref().is_none_or(|d| d.contains(&0));
            FileChange { added: data.map_or(0, |d| diff::count_lines(&d)), binary, untracked: true, path, ..FileChange::default() }
        }));
        files.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(Listing { files, since, base })
    }

    pub fn document(&self, listing: &Listing, file: &FileChange) -> Document {
        if file.binary {
            return diff::note("Binary or very large file");
        }
        if file.untracked {
            return self.read_new(&file.path).map(|d| diff::new_file(&String::from_utf8_lossy(&d), MAX_LINES)).unwrap_or_else(|| diff::note("The file is gone"));
        }
        let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-M", "-U3", &listing.base, "--"];
        args.extend(file.old_path.as_deref());
        args.push(&file.path);
        diff::parse_patch(&self.git(&args).unwrap_or_default(), MAX_LINES)
    }

    /// Lines added and removed since `start`.
    pub fn since(&self, start: &Baseline) -> (usize, usize) {
        let files = self.listing(Scope::Agent, Some(start)).map(|l| l.files).unwrap_or_default();
        files.iter().fold((0, 0), |(a, r), f| (a + f.added, r + f.removed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) {
        let ok = Command::new("git").arg("-C").arg(dir).args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"]).args(args).output().unwrap();
        assert!(ok.status.success(), "{args:?}: {}", String::from_utf8_lossy(&ok.stderr));
    }

    #[test]
    fn follows_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let at = |name: &str| dir.path().join(name);
        run(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(at("a.txt"), "one\ntwo\n").unwrap();
        run(dir.path(), &["add", "."]);
        run(dir.path(), &["commit", "-qm", "first"]);
        run(dir.path(), &["checkout", "-qb", "work"]);
        // Yours, before the agent starts: the agent's scope leaves them out.
        std::fs::write(at("a.txt"), "one\ntwo\nmine\n").unwrap();
        std::fs::write(at("mine.txt"), "x\n").unwrap();
        let repo = Repo::find(&dir.path().to_string_lossy(), None).unwrap();
        let start = repo.baseline();
        assert_eq!(repo.since(&start), (0, 0));

        std::fs::write(at("a.txt"), "one\nmine\nagent\n").unwrap();
        std::fs::write(at("new file.txt"), "1\n2\n3").unwrap();
        assert_eq!(repo.since(&start), (4, 1));
        let names = |scope| repo.listing(scope, Some(&start)).unwrap().files.iter().map(|f| f.path.clone()).collect::<Vec<_>>();
        assert_eq!(names(Scope::Agent), ["a.txt", "new file.txt"]);
        assert_eq!(names(Scope::Uncommitted), ["a.txt", "mine.txt", "new file.txt"]);
        run(dir.path(), &["add", "."]);
        run(dir.path(), &["commit", "-qm", "second"]);
        assert!(names(Scope::Uncommitted).is_empty());
        let branch = repo.listing(Scope::Branch, None).unwrap();
        assert_eq!((branch.files.len(), branch.since.as_str()), (3, "since main"));
        assert_eq!(repo.document(&branch, &branch.files[0]).lines.iter().filter(|l| l.kind == diff::Kind::Added).count(), 2);
        assert!(repo.listing(Scope::Agent, None).is_err());
        assert!(Repo::find(&std::env::temp_dir().to_string_lossy(), None).is_err());
    }
}
