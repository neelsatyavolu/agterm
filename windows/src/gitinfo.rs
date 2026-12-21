//! The branch a folder is on, read from `.git/HEAD` in it or a folder above (no git needed).

use std::path::{Path, PathBuf};

/// `ref: refs/heads/main` → `main`; a detached HEAD → its short hash.
pub fn parse_head(head: &str) -> Option<String> {
    let head = head.trim();
    if let Some(name) = head.strip_prefix("ref: ") {
        return Some(name.strip_prefix("refs/heads/").unwrap_or(name).to_string());
    }
    (head.len() >= 7 && head.chars().all(|c| c.is_ascii_hexdigit())).then(|| head[..7].to_string())
}

fn git_dir(dir: &Path) -> Option<PathBuf> {
    let dot_git = dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    // A worktree or submodule: `.git` is a file saying `gitdir: <path>`.
    let text = std::fs::read_to_string(&dot_git).ok()?;
    let target = PathBuf::from(text.trim().strip_prefix("gitdir: ")?);
    Some(if target.is_absolute() { target } else { dir.join(target) })
}

pub fn branch(cwd: &Path) -> Option<String> {
    cwd.ancestors().find_map(|dir| {
        let git = git_dir(dir)?;
        parse_head(&std::fs::read_to_string(git.join("HEAD")).ok()?)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_heads() {
        assert_eq!(parse_head("ref: refs/heads/feat/x\n"), Some("feat/x".into()));
        assert_eq!(parse_head("0123456789abcdef"), Some("0123456".into()));
        assert_eq!(parse_head("junk"), None);
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        std::fs::write(dir.path().join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        assert_eq!(branch(&dir.path().join("a/b")), Some("main".into()));
    }
}
