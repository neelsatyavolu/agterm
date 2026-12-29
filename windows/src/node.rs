//! Finding programs on PATH (with Windows' PATHEXT) and a Node.js new enough for consult (22+).

use std::path::{Path, PathBuf};
use std::process::Command;

pub const MINIMUM_NODE: u32 = 22;

/// `v22.3.0` → 22.
pub fn major_version(output: &str) -> Option<u32> {
    output.trim().strip_prefix('v')?.split('.').next()?.parse().ok()
}

/// The major version a CLI prints for `--version` ("opencode v2.6.7", "1.19.6"); 0 when it says none.
pub fn program_version(program: &Path) -> u32 {
    let out = hidden(&mut Command::new(program)).arg("--version").output();
    out.map_or(0, |out| any_major(&String::from_utf8_lossy(&out.stdout)))
}

fn any_major(text: &str) -> u32 {
    let word = text.split_whitespace().map(|w| w.trim_start_matches('v')).find(|w| w.contains('.') && w.starts_with(|c: char| c.is_ascii_digit()));
    word.and_then(|w| w.split('.').next()?.parse().ok()).unwrap_or(0)
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['/', '\\']).to_lowercase();
    norm(a) == norm(b)
}

/// The first `name` on `path`, skipping `skip` (agterm's own wrappers). On Windows tries the
/// PATHEXT extensions the shell would (.COM, .EXE, .BAT, .CMD), never PowerShell scripts.
pub fn find_on_path(name: &str, path: &str, skip: Option<&Path>) -> Option<PathBuf> {
    let separator = if cfg!(windows) { ';' } else { ':' };
    let exts: Vec<String> = if cfg!(windows) {
        let pathext = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        pathext.split(';').map(|e| e.to_lowercase()).filter(|e| [".com", ".exe", ".bat", ".cmd"].contains(&e.as_str())).collect()
    } else {
        vec![String::new()]
    };
    for dir in path.split(separator).filter(|d| !d.is_empty()) {
        let dir = Path::new(dir.trim_matches('"'));
        if skip.is_some_and(|s| same_dir(dir, s)) {
            continue;
        }
        for ext in &exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Whether a program is a batch file, which Windows runs through cmd.exe.
pub fn is_batch(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"))
}

pub fn hidden(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

/// Node.js 22 or later on PATH, if there is one.
pub fn find_node() -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    let node = find_on_path("node", &path, None)?;
    let out = hidden(&mut Command::new(&node)).arg("--version").output().ok()?;
    let major = major_version(&String::from_utf8_lossy(&out.stdout))?;
    (major >= MINIMUM_NODE).then_some(node)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_node_versions() {
        assert_eq!(["opencode v2.6.7\n", "1.19.6", "nope"].map(any_major), [2, 1, 0]);
        assert_eq!(major_version("v22.11.0\n"), Some(22));
        assert_eq!(major_version("18.0.0"), None);
        assert_eq!(major_version(""), None);
    }

    #[test]
    fn skips_the_wrapper_folder() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.exe" } else { "tool" };
        std::fs::write(a.path().join(name), "").unwrap();
        std::fs::write(b.path().join(name), "").unwrap();
        let sep = if cfg!(windows) { ";" } else { ":" };
        let path = format!("{}{sep}{}", a.path().display(), b.path().display());
        assert_eq!(find_on_path("tool", &path, None).unwrap().parent().unwrap(), a.path());
        assert_eq!(find_on_path("tool", &path, Some(a.path())).unwrap().parent().unwrap(), b.path());
        assert!(find_on_path("missing", &path, None).is_none());
        assert!(is_batch(Path::new("C:\\npm\\claude.CMD")));
    }
}
