//! The computers this one sends commands to, paired in Settings with the code the other shows.

use agterm_worker::config::{parse_code, Pairing};
use std::path::{Path, PathBuf};

pub fn file() -> PathBuf {
    crate::paths::data_dir().join("computers.json")
}

/// In pairing order; the first is the default.
pub fn load(file: &Path) -> Vec<Pairing> {
    std::fs::read(file).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default()
}

/// Holds secrets: readable by this user only (`%APPDATA%` already is).
fn save(file: &Path, list: &[Pairing]) -> Result<(), String> {
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(file.parent().expect("in the data folder"))?;
        let temp = file.with_extension("json.new");
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        std::io::Write::write_all(&mut options.open(&temp)?, &serde_json::to_vec_pretty(list)?)?;
        std::fs::rename(&temp, file)
    };
    write().map_err(|e| format!("Couldn't save the paired computers: {e}"))
}

/// Adds the computer in `code`, or updates the one of that name.
pub fn add(file: &Path, code: &str) -> Result<Vec<Pairing>, String> {
    let new = parse_code(code).ok_or("That isn't a whole pairing code. Copy it again on the other computer.")?;
    let mut list = load(file);
    match list.iter_mut().find(|p| p.name.eq_ignore_ascii_case(&new.name)) {
        Some(old) => *old = new,
        None => list.push(new),
    }
    save(file, &list).map(|()| list)
}

pub fn remove(file: &Path, name: &str) -> Result<Vec<Pairing>, String> {
    let list: Vec<Pairing> = load(file).into_iter().filter(|p| p.name != name).collect();
    save(file, &list).map(|()| list)
}

/// Whether it speaks agterm-worker's own commands (a PC); a Mac runs plain Unix ones.
pub fn has_worker(pairing: &Pairing) -> bool {
    !pairing.system.is_empty()
}

pub fn is_windows(pairing: &Pairing) -> bool {
    pairing.system == "windows"
}

/// Every paired computer's name, and whether it's a Windows PC, as agents are told of them.
pub fn named() -> Vec<(String, bool)> {
    load(&file()).into_iter().map(|c| (c.name.clone(), is_windows(&c))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use agterm_worker::{config::code, crypto::new_secret};

    #[test]
    fn pairing_again_replaces_the_old_code() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a").join("computers.json");
        let pairing = |name: &str| Pairing { addresses: vec![], host: "h".into(), name: name.into(), port: 1, secret: new_secret(), system: String::new() };
        add(&file, &code(&pairing("Studio"))).unwrap();
        add(&file, &code(&pairing("PC"))).unwrap();
        let again = pairing("studio");
        assert_eq!(add(&file, &code(&again)).unwrap()[0], again);
        assert!(add(&file, "agterm-mac:x").is_err());
        assert_eq!(remove(&file, "studio").unwrap().len(), 1);
        assert_eq!(load(&file)[0].name, "PC");
    }
}
