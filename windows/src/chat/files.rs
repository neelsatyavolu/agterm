//! The chat's `@` menu: the path being typed after an `@`, and the files in the tab's folder that
//! match it. As the Mac app's `FileMention.swift`. Claude Code, Codex and Grok read `@path` in a
//! message as a file to look at.

use crate::{changes, fuzzy};
use std::collections::BTreeSet;
use std::path::Path;

const MAX_FILES: usize = 20_000;
const MAX_RESULTS: usize = 50;
/// Folders skipped outside a git repository.
const SKIPPED: [&str; 7] = ["node_modules", "build", "dist", "target", "vendor", "AppData", "__pycache__"];

/// The `@` word ending at the caret (in characters): what follows the `@`, and where the `@` is.
pub fn query(text: &str, caret: usize) -> Option<(String, usize)> {
    let before: Vec<char> = text.chars().take(caret).collect();
    let start = before.iter().rposition(|c| c.is_whitespace()).map_or(0, |i| i + 1);
    let word: String = before[start..].iter().collect();
    let path = word.strip_prefix('@')?;
    (!path.contains(['@', '"'])).then(|| (path.to_string(), start))
}

/// `@path ` for a chosen path, quoted when it has spaces. A folder stays open, so typing goes on
/// to list what's in it.
pub fn completion(path: &str) -> String {
    if path.contains(' ') {
        format!("@\"{path}\" ")
    } else if path.ends_with('/') {
        format!("@{path}")
    } else {
        format!("@{path} ")
    }
}

fn name(path: &str) -> &str {
    path.trim_end_matches('/').rsplit('/').next().unwrap_or(path)
}

/// Paths for `query`, best first; for an empty one, the folder's top level and then the rest.
pub fn matches(query: &str, paths: &[String]) -> Vec<String> {
    let lower = query.to_lowercase();
    let mut found: Vec<(i32, usize, &String)> = paths
        .iter()
        .filter_map(|p| {
            let rank = if query.is_empty() {
                i32::from(p.trim_end_matches('/').contains('/'))
            } else if name(p).to_lowercase().starts_with(&lower) {
                i32::MIN
            } else {
                -fuzzy::score(query, p)?
            };
            Some((rank, if query.is_empty() { 0 } else { p.len() }, p))
        })
        .collect();
    found.sort_by_key(|(rank, length, _)| (*rank, *length));
    found.into_iter().take(MAX_RESULTS).map(|(_, _, p)| p.clone()).collect()
}

/// The files under a folder, relative to it, after the folders they're in (`dir/`): what git tracks
/// or doesn't ignore, or outside a repository everything but hidden files and build folders.
/// `cwd` is the folder as the tab's shell names it and `open` as Windows opens it.
pub fn list(cwd: &str, open: &Path, distro: Option<&str>) -> Vec<String> {
    let listed = changes::git(distro, cwd, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"]);
    let files: BTreeSet<String> = match listed {
        Some(out) => out.split('\0').filter(|f| !f.is_empty()).map(String::from).collect(),
        None => walk(open),
    };
    let folders: BTreeSet<String> = files.iter().flat_map(|f| f.match_indices('/').map(|(i, _)| f[..=i].to_string())).collect();
    folders.into_iter().chain(files).take(MAX_FILES).collect()
}

fn walk(root: &Path) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    let mut waiting = std::collections::VecDeque::from([(root.to_path_buf(), String::new())]);
    while let Some((dir, prefix)) = waiting.pop_front() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            // Links aren't followed, so a loop can't trap this.
            let Ok(kind) = entry.file_type() else { continue };
            if name.starts_with('.') || (kind.is_dir() && SKIPPED.contains(&name.as_str())) {
                continue;
            }
            if kind.is_dir() {
                waiting.push_back((entry.path(), format!("{prefix}{name}/")));
            } else {
                found.insert(format!("{prefix}{name}"));
            }
            if found.len() >= MAX_FILES || waiting.len() >= MAX_FILES {
                return found;
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_word_at_the_caret() {
        assert_eq!(query("look at @src/ma", 15), Some(("src/ma".into(), 8)));
        assert_eq!(query("é @a b", 4), Some(("a".into(), 2)));
        assert_eq!(query("look at @src now", 16), None);
        assert_eq!(query("me@example.com", 14), None);
    }

    #[test]
    fn ranks_names_first_and_completes() {
        let paths: Vec<String> = ["src/", "docs/chat.md", "src/chat/mod.rs", "src/ui/chat.rs", "README.md"].map(String::from).to_vec();
        assert_eq!(matches("chat", &paths)[..2], ["docs/chat.md", "src/ui/chat.rs"]);
        assert_eq!(matches("", &paths)[..2], ["src/", "README.md"]);
        assert_eq!(completion("src/"), "@src/");
        assert_eq!(completion("my notes.md"), "@\"my notes.md\" ");
    }

    #[test]
    fn walks_outside_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["a/b/c.txt", "node_modules/x.js", ".hidden/y"] {
            std::fs::create_dir_all(dir.path().join(file).parent().unwrap()).unwrap();
            std::fs::write(dir.path().join(file), "").unwrap();
        }
        assert_eq!(list(&dir.path().to_string_lossy(), dir.path(), None), ["a/", "a/b/", "a/b/c.txt"]);
    }
}
