//! Putting a downloaded release in place of the running app: unpacks the zip next to it, then
//! moves each file over its old copy. Windows lets a running program be renamed but not replaced,
//! so old files are renamed aside and deleted at a later launch, once nothing runs them.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

const STAGING: &str = ".agterm-update";
const OLD: &str = ".agterm-old";

pub fn check(zip: &[u8], size: u64, sha256: &str) -> Result<(), String> {
    let hash: String = Sha256::digest(zip).iter().map(|b| format!("{b:02x}")).collect();
    if zip.len() as u64 != size || !hash.eq_ignore_ascii_case(sha256) {
        return Err("The download doesn't match the release, so it wasn't installed. Try again later.".into());
    }
    Ok(())
}

/// Files under `dir`, relative to it.
fn files(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut folders = vec![dir.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                out.push(path.strip_prefix(dir).expect("under dir").to_path_buf());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Unpacks the release's `agterm` folder into `into`.
fn unpack(zip: &[u8], into: &Path) -> Result<(), String> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).map_err(|e| e.to_string())?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        let Some(name) = entry.enclosed_name() else { return Err("The download has an unsafe path in it.".into()) };
        let Ok(relative) = name.strip_prefix("agterm") else { continue };
        if entry.is_dir() || relative.as_os_str().is_empty() {
            continue;
        }
        let target = into.join(relative);
        std::fs::create_dir_all(target.parent().expect("inside into")).map_err(|e| e.to_string())?;
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        std::fs::write(&target, bytes).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&target, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

/// Installs `zip` over the app in `app`; on any failure every file is put back.
pub fn install(zip: &[u8], app: &Path, program: &str) -> Result<(), String> {
    let staging = app.join(STAGING);
    let _ = std::fs::remove_dir_all(&staging);
    let cant = |e: String| format!("Couldn't update {}: {e}", app.display());
    let result = unpack(zip, &staging).and_then(|()| {
        if !staging.join(program).is_file() {
            return Err(format!("the download has no {program} in it"));
        }
        swap(&staging, app)
    });
    let _ = std::fs::remove_dir_all(&staging);
    result.map_err(cant)
}

fn swap(staging: &Path, app: &Path) -> Result<(), String> {
    let mark = format!("{OLD}-{}", std::process::id());
    let aside = |file: &Path| app.join(format!("{}{mark}", file.display()));
    let mut done: Vec<(PathBuf, bool)> = Vec::new();
    for file in files(staging).map_err(|e| e.to_string())? {
        let target = app.join(&file);
        let step = (|| {
            std::fs::create_dir_all(target.parent().expect("inside app"))?;
            let had = target.exists();
            if had {
                std::fs::rename(&target, aside(&file))?;
            }
            done.push((file.clone(), had));
            std::fs::rename(staging.join(&file), &target)
        })();
        if let Err(e) = step {
            for (file, had) in done.iter().rev() {
                let _ = std::fs::remove_file(app.join(file));
                if *had {
                    let _ = std::fs::rename(aside(file), app.join(file));
                }
            }
            return Err(e.to_string());
        }
    }
    Ok(())
}

/// `agterm.exe.agterm-old-1234`: the name `swap` gives a file it replaces.
fn is_old(name: &str) -> bool {
    name.rsplit_once(OLD).and_then(|(_, end)| end.strip_prefix('-')).is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()))
}

/// Deletes what earlier updates renamed aside. A file still running stays for next time.
pub fn clean(app: &Path) {
    let mut folders = vec![app.to_path_buf(), app.join("mcp")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if is_old(&entry.file_name().to_string_lossy()) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_only_what_an_update_renamed() {
        assert!(is_old("agterm.exe.agterm-old-1234"));
        for other in ["notes.agterm-old.txt", "agterm.exe.agterm-old-", "a.agterm-old-12.txt", "agterm.exe"] {
            assert!(!is_old(other), "{other}");
        }
    }
    use std::io::Write;

    fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in files {
            writer.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn replaces_files_keeps_others_and_cleans_up() {
        let app = tempfile::tempdir().unwrap();
        std::fs::create_dir(app.path().join("mcp")).unwrap();
        for (name, body) in [("agterm.exe", "old"), ("mcp/a.mjs", "old"), ("mine.txt", "keep")] {
            std::fs::write(app.path().join(name), body).unwrap();
        }
        install(&zip(&[("agterm/agterm.exe", "new"), ("agterm/mcp/a.mjs", "new"), ("agterm/extra.txt", "new")]), app.path(), "agterm.exe").unwrap();
        let read = |n: &str| std::fs::read_to_string(app.path().join(n)).unwrap();
        assert_eq!((read("agterm.exe"), read("mcp/a.mjs"), read("extra.txt"), read("mine.txt")), ("new".into(), "new".into(), "new".into(), "keep".into()));
        assert_eq!(files(app.path()).unwrap().len(), 6, "two old copies are kept aside");
        clean(app.path());
        assert_eq!(files(app.path()).unwrap().len(), 4);
    }

    #[test]
    fn a_failed_update_leaves_the_app_as_it_was() {
        let app = tempfile::tempdir().unwrap();
        std::fs::write(app.path().join("agterm.exe"), "old").unwrap();
        // A folder where the release has a file inside a folder of the same name: the second step fails.
        std::fs::write(app.path().join("mcp"), "a file").unwrap();
        let broken = zip(&[("agterm/agterm.exe", "new"), ("agterm/mcp/a.mjs", "new")]);
        assert!(install(&broken, app.path(), "agterm.exe").is_err());
        assert_eq!(std::fs::read_to_string(app.path().join("agterm.exe")).unwrap(), "old");
        assert_eq!(files(app.path()).unwrap().len(), 2);
        assert!(install(&zip(&[("agterm/readme", "x")]), app.path(), "agterm.exe").unwrap_err().contains("no agterm.exe"));
        assert!(install(&zip(&[("../agterm.exe", "x")]), app.path(), "agterm.exe").is_err());
    }

    #[test]
    fn checks_size_and_hash() {
        assert!(check(b"abc", 3, "BA7816BF8F01CFEA414140DE5DAE2223B00361A396177A9CB410FF61F20015AD").is_ok());
        assert!(check(b"abd", 3, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").is_err());
    }
}
