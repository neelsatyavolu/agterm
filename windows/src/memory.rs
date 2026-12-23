//! Project memory for an agent started in a folder: the git repo containing it gets an id made
//! from its path and a store in agterm's data folder, as the Mac app does without agmux
//! (`AgmuxProject.standalone`, `ProjectMemory.resolve`).

use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    pub id: String,
    pub repo: PathBuf,
    pub data_dir: PathBuf,
}

/// The repo containing `cwd` (a folder with `.git`), or None outside one.
pub fn project(cwd: &Path, projects_dir: &Path, is_repo_root: impl Fn(&Path) -> bool) -> Option<Project> {
    let mut dir = cwd.to_path_buf();
    loop {
        if is_repo_root(&dir) {
            return Some(named(&dir.to_string_lossy(), projects_dir));
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The project of the repo agents know by `name`: its path, with the distro in front in WSL.
pub fn named(name: &str, projects_dir: &Path) -> Project {
    let digest = Sha256::digest(name.as_bytes());
    let id = format!("agterm-{}", digest.iter().take(8).map(|b| format!("{b:02x}")).collect::<String>());
    Project { data_dir: projects_dir.join(&id), id, repo: name.into() }
}

impl Project {
    /// The environment the memory server reads; its Markdown copies stay in the store's folder.
    pub fn env(&self, session_id: &str) -> BTreeMap<String, String> {
        let data = |name: &str| self.data_dir.join(name).to_string_lossy().into_owned();
        BTreeMap::from([
            ("AGMUX_PROJECT_ID".to_string(), self.id.clone()),
            ("AGMUX_MEMORY_STORE".to_string(), data("memory.json")),
            ("AGMUX_HANDOFF_STORE".to_string(), data("handoffs.json")),
            ("AGMUX_MEMORY_MD".to_string(), data("MEMORY.md")),
            ("AGMUX_SESSIONS_MD".to_string(), data("SESSIONS.md")),
            ("AGMUX_SESSION_ID".to_string(), session_id.to_string()),
        ])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repo_above() {
        let root = PathBuf::from("/work/repo");
        let p = project(Path::new("/work/repo/src/deep"), Path::new("/data/projects"), |d| d == root).unwrap();
        assert_eq!(p.repo, root);
        assert!(p.id.starts_with("agterm-") && p.id.len() == "agterm-".len() + 16);
        assert_eq!(p.data_dir, Path::new("/data/projects").join(&p.id));
        assert_eq!(p.env("agterm-tab")["AGMUX_SESSION_ID"], "agterm-tab");
        assert!(project(Path::new("/elsewhere"), Path::new("/d"), |d| d == root).is_none());
    }
}
