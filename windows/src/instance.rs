//! One agterm window per user: a second start shows the first (and opens the folder it was given
//! there) instead of fighting over the same tabs. `agterm <folder>` opens a tab in that folder.

use crate::paths;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long an agterm that's quitting may keep the lock.
const QUITTING: Duration = Duration::from_millis(1500);

fn note() -> PathBuf {
    paths::data_dir().join("show.txt")
}

/// The folder in the command line, made absolute.
pub fn folder(args: &[String]) -> Option<String> {
    let given = args.get(1).filter(|a| !a.starts_with("--"))?;
    let path = std::path::absolute(given.trim_end_matches('"')).ok()?;
    path.is_dir().then(|| path.to_string_lossy().into_owned())
}

fn lock(dir: &Path) -> std::io::Result<Option<File>> {
    std::fs::create_dir_all(dir)?;
    let file = File::create(dir.join("agterm.lock"))?;
    Ok(file.try_lock().is_ok().then_some(file))
}

/// Keeps this agterm the only one while the file lives. None: another is running and was told
/// to show itself.
pub fn claim(folder: Option<&str>) -> Option<File> {
    let deadline = Instant::now() + QUITTING;
    loop {
        match lock(&paths::data_dir()) {
            Ok(Some(file)) => {
                let _ = std::fs::remove_file(note());
                return Some(file);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Ok(None) => {
                let _ = std::fs::write(note(), folder.unwrap_or_default());
                return None;
            }
            // No lock to be had (a read-only profile, say): run anyway.
            Err(_) => return File::open(std::env::current_exe().ok()?).ok(),
        }
    }
}

/// Another start's request: Some("") to come forward, or the folder to open too.
pub fn asked() -> Option<String> {
    let folder = std::fs::read_to_string(note()).ok()?;
    let _ = std::fs::remove_file(note());
    Some(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_holds_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let first = lock(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(lock(dir.path()).unwrap().is_none());
        drop(first);
        // A process another test is starting may hold a copy of the file for a moment (macOS).
        let deadline = Instant::now() + QUITTING;
        while lock(dir.path()).unwrap().is_none() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn reads_a_folder_from_the_command_line() {
        let args = |a: &str| vec!["agterm".to_string(), a.to_string()];
        assert!(folder(&args(".")).is_some());
        assert_eq!(folder(&args("--after-update")), None);
        assert_eq!(folder(&args("/no/such/folder")), None);
    }
}
