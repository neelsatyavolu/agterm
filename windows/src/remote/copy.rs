//! Copies a project to a paired computer and changed files back: only files whose size or time
//! differ, as a tar. A PC lists, unpacks and packs with agterm-worker; a Mac with find and tar.

use super::computers::has_worker;
use super::place::Place;
use agterm_worker::client::{self, Call, Output};
use agterm_worker::{config::Pairing, files};
use std::collections::{BTreeMap, HashSet};
use std::io::{Read, Write};
use std::path::Path;

/// Rebuildable folders, never copied (the Mac app's `CloudMovePlan.excluded`).
const EXCLUDED: [&str; 10] = ["node_modules", ".build", "target", ".venv", "DerivedData", ".next", ".turbo", ".nuxt", ".svelte-kit", "__pycache__"];

/// Relative path, with forward slashes, to size and modification time.
pub type Manifest = BTreeMap<String, (u64, u64)>;

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| w.to_string()).collect()
}

fn sh(script: &str, remote: &str) -> Vec<String> {
    words(&["/bin/sh", "-c", script, "agterm-remote", remote])
}

/// `path\tsize\tmtime` records, each ending in `end`. A tab in a name stays with the name.
fn parse(data: &[u8], end: u8) -> Manifest {
    data.split(|b| *b == end).filter_map(|record| {
        let text = String::from_utf8_lossy(record);
        let mut fields = text.rsplitn(3, '\t');
        let (mtime, size) = (fields.next()?.parse().ok()?, fields.next()?.parse().ok()?);
        let path = fields.next()?;
        Some((path.strip_prefix("./").unwrap_or(path).to_string(), (size, mtime)))
    }).collect()
}

fn list_there(to: &Pairing, remote: &str) -> Result<Manifest, String> {
    let argv = if has_worker(to) {
        let skips = EXCLUDED.iter().flat_map(|name| ["--skip", name]);
        words(&["agterm-worker", "manifest", remote].into_iter().chain(skips).collect::<Vec<_>>())
    } else {
        let names = EXCLUDED.map(|n| format!("-name {n}")).join(" -o ");
        sh(&format!(r#"cd "$1" 2>/dev/null || exit 0; find . -type d \( {names} \) -prune -o -type f -print0 | xargs -0 stat -f '%N%t%z%t%m'"#), remote)
    };
    let (status, out, err) = client::run(to, &argv, b"")?;
    if status != 0 {
        return Err(format!("couldn't list the files there: {}", err.trim()));
    }
    Ok(parse(&out, if has_worker(to) { 0 } else { b'\n' }))
}

fn names(list: &[u8]) -> impl Iterator<Item = String> + '_ {
    list.split(|b| *b == 0).filter(|n| !n.is_empty()).map(|n| String::from_utf8_lossy(n).into_owned())
}

fn path_list<'a>(paths: impl IntoIterator<Item = &'a String>) -> Vec<u8> {
    paths.into_iter().flat_map(|p| p.bytes().chain([0])).collect()
}

/// What goes there: a repo's files that git doesn't ignore plus `.git`, or a whole folder; never
/// the rebuildable folders.
pub fn list_here(place: &Place, folder: &Path) -> Result<Manifest, String> {
    let mut data = Vec::new();
    let there = place.reach(folder);
    files::manifest(&there, &words(&EXCLUDED), &mut data).map_err(|e| format!("couldn't read {}: {e}", folder.display()))?;
    let all = parse(&data, 0);
    if !there.join(".git").exists() {
        return Ok(all);
    }
    // Without git's word on it, ignored files such as .env would go too.
    let cant = match place.distro {
        Some(_) => "git is needed to leave out the files it ignores, and it isn't working in this distro",
        None => "git is needed to leave out the files it ignores, and it isn't working here; install Git for Windows",
    };
    let (true, listed) = place.git(folder, &["ls-files", "-z", "--cached", "--others", "--exclude-standard"], Vec::new()).ok_or(cant)? else { return Err(cant.into()) };
    // Windows keeps a name's case but doesn't tell by it: git's may differ from the folder's.
    let same = |path: &str| if cfg!(windows) { path.to_lowercase() } else { path.to_string() };
    let wanted: HashSet<String> = names(&listed).map(|p| same(&p)).collect();
    // agterm's own part of .git holds conversations handed from agent to agent: they stay here.
    Ok(all.into_iter().filter(|(path, _)| (path.starts_with(".git/") && !path.starts_with(".git/agterm/")) || wanted.contains(&same(path))).collect())
}

/// Files git has as executable: Windows doesn't keep that, and a Mac needs it to run them.
fn executables(place: &Place, folder: &Path) -> HashSet<String> {
    let listed = place.git(folder, &["ls-files", "-s", "-z"], Vec::new()).map(|(_, out)| out).unwrap_or_default();
    names(&listed).filter_map(|line| line.strip_prefix("100755 ")?.split_once('\t').map(|(_, path)| path.to_string())).collect()
}

fn append(tar: &mut tar::Builder<impl Write>, folder: &Path, path: &str, executable: bool) -> std::io::Result<()> {
    let file = match std::fs::File::open(folder.join(path)) {
        // Gone since it was listed.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        other => other?,
    };
    let meta = file.metadata()?;
    let mut header = tar::Header::new_gnu();
    header.set_metadata_in_mode(&meta, tar::HeaderMode::Complete);
    #[cfg(unix)]
    let executable = executable || std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o100 != 0;
    header.set_mode(if executable { 0o755 } else { 0o644 });
    let size = meta.len();
    header.set_size(size);
    // Exactly `size` bytes, whatever is written to the file meanwhile.
    tar.append_data(&mut header, path, file.chain(std::io::repeat(0)).take(size))
}

fn quiet(errors: &mut Vec<u8>) -> impl FnMut(Output) -> std::io::Result<()> + '_ {
    |output| {
        if let Output::Err(bytes) = output {
            errors.extend_from_slice(bytes);
        }
        Ok(())
    }
}

/// Makes `remote` the same as `folder`. What's ignored on this side stays there: what that
/// computer installed or built is kept for the next run.
pub fn push(place: &Place, folder: &Path, to: &Pairing, remote: &str) -> Result<(), String> {
    let (here, there) = (list_here(place, folder)?, list_there(to, remote)?);
    let extra: Vec<&String> = there.keys().filter(|p| !here.contains_key(*p)).collect();
    if !extra.is_empty() {
        let ignored: HashSet<String> = place.git(folder, &["check-ignore", "-z", "--stdin"], path_list(extra.iter().copied()))
            .map(|(_, out)| names(&out).collect()).unwrap_or_default();
        let gone = path_list(extra.into_iter().filter(|p| !ignored.contains(*p)));
        let argv = if has_worker(to) { words(&["agterm-worker", "delete", remote]) } else { sh(r#"cd "$1" && xargs -0 rm -f --"#, remote) };
        if !gone.is_empty() {
            let (status, _, err) = client::run(to, &argv, &gone)?;
            if status != 0 {
                return Err(format!("removing old files failed: {}", err.trim()));
            }
        }
    }
    let send: Vec<&String> = here.iter().filter(|(path, entry)| there.get(*path) != Some(entry)).map(|(path, _)| path).collect();
    if send.is_empty() {
        return Ok(());
    }
    let argv = if has_worker(to) { words(&["agterm-worker", "receive", remote]) } else { sh(r#"mkdir -p "$1" && exec tar -x -f - -C "$1""#, remote) };
    let executable = executables(place, folder);
    let source = place.reach(folder);
    let mut errors = Vec::new();
    let status = {
        let call = Call::start(to, &argv, quiet(&mut errors))?;
        let mut tar = tar::Builder::new(call);
        for path in send {
            append(&mut tar, &source, path, executable.contains(path)).map_err(|e| format!("{path}: {e}"))?;
        }
        tar.into_inner().map_err(|e| e.to_string())?.finish()?
    };
    if status != 0 {
        return Err(format!("it couldn't write the files: {}", String::from_utf8_lossy(&errors).trim()));
    }
    Ok(())
}

/// What `remote` holds, to compare with after the command (`pull`).
pub fn before(from: &Pairing, remote: &str) -> Result<Manifest, String> {
    list_there(from, remote)
}

/// Every file in `folder` here, to notice your own edits while the command runs (`pull`).
pub fn local(folder: &Path) -> Result<Manifest, String> {
    let mut data = Vec::new();
    files::manifest(folder, &words(&EXCLUDED), &mut data).map_err(|e| format!("couldn't read {}: {e}", folder.display()))?;
    Ok(parse(&data, 0))
}

/// Copies back what changed there since `before`, except .git and files changed here since
/// `mine`. Returns how many came back and how many were kept.
pub fn pull(from: &Pairing, remote: &str, folder: &Path, before: &Manifest, mine: &Manifest) -> Result<(usize, usize), String> {
    let after = list_there(from, remote)?;
    let changed: Vec<&String> = after.iter().filter(|(path, entry)| !path.starts_with(".git/") && before.get(*path) != Some(entry)).map(|(path, _)| path).collect();
    if changed.is_empty() {
        return Ok((0, 0));
    }
    let argv = if has_worker(from) { words(&["agterm-worker", "pack", remote]) } else { sh(r#"COPYFILE_DISABLE=1 exec tar -c -f - --no-mac-metadata --no-xattrs -C "$1" --null -T -"#, remote) };
    let archive = std::env::temp_dir().join(format!("agterm-remote-{}.tar", uuid::Uuid::new_v4()));
    let result = fetch(from, &argv, &path_list(changed.iter().copied()), &archive).and_then(|()| {
        let mut file = std::fs::File::open(&archive).map_err(|e| e.to_string())?;
        unpack(folder, &mut file, &changed.iter().map(|p| p.as_str()).collect(), mine).map_err(|e| e.to_string())
    });
    let _ = std::fs::remove_file(&archive);
    match result? {
        (true, back, kept) => Ok((back, kept)),
        (false, ..) => Err("some files were left out".into()),
    }
}

/// Unpacks the files asked for and nothing else the archive holds, checking right before each is
/// written that it's still as it was in `mine`. Whether all fit in the folder, how many were
/// written and how many kept.
fn unpack(folder: &Path, archive: &mut dyn Read, asked: &HashSet<&str>, mine: &Manifest) -> std::io::Result<(bool, usize, usize)> {
    let (mut back, mut kept) = (0, 0);
    let ok = files::receive_only(folder, archive, &mut std::io::stderr(), &mut |path| {
        if !asked.contains(path) {
            return false;
        }
        let now = std::fs::symlink_metadata(folder.join(path)).ok().map(|m| (m.len(), files::mtime(&m)));
        let same = now.as_ref() == mine.get(path);
        if same { back += 1 } else { kept += 1 }
        same
    })?;
    Ok((ok, back, kept))
}

fn fetch(from: &Pairing, argv: &[String], paths: &[u8], archive: &Path) -> Result<(), String> {
    let mut file = std::fs::File::create(archive).map_err(|e| e.to_string())?;
    let mut call = Call::start(from, argv, |output| match output {
        Output::Out(bytes) => file.write_all(bytes),
        Output::Err(bytes) => std::io::stderr().write_all(bytes),
    })?;
    call.write_all(paths).map_err(|e| e.to_string())?;
    match call.finish()? {
        0 => Ok(()),
        status => Err(format!("it couldn't pack the files (status {status})")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_listings_from_both() {
        assert_eq!(parse(b"a/b.txt\t3\t17\0odd\tname\t1\t2\0junk\0", 0), Manifest::from([("a/b.txt".into(), (3, 17)), ("odd\tname".into(), (1, 2))]));
        assert_eq!(parse(b"./a.txt\t3\t17\n", b'\n'), Manifest::from([("a.txt".into(), (3, 17))]));
    }

    #[test]
    fn brings_back_only_what_was_asked_for_and_not_over_your_edits() {
        let (dir, there) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in ["a.txt", "b.txt"] {
            std::fs::write(dir.path().join(name), "here").unwrap();
        }
        for name in ["a.txt", "b.txt", "new.txt", "hook"] {
            std::fs::write(there.path().join(name), "from there").unwrap();
        }
        let mine = local(dir.path()).unwrap();
        std::fs::write(dir.path().join("b.txt"), "edited meanwhile").unwrap();
        let mut tar = Vec::new();
        files::pack(there.path(), &mut &b"a.txt\0b.txt\0new.txt\0hook"[..], &mut tar).unwrap();
        assert_eq!(unpack(dir.path(), &mut &tar[..], &HashSet::from(["a.txt", "b.txt", "new.txt"]), &mine).unwrap(), (true, 2, 1));
        let read = |name: &str| std::fs::read_to_string(dir.path().join(name)).unwrap_or_default();
        assert_eq!([read("a.txt"), read("b.txt"), read("new.txt"), read("hook")], ["from there", "edited meanwhile", "from there", ""]);
    }

    #[test]
    fn sends_what_git_keeps_and_not_what_it_ignores() {
        let dir = tempfile::tempdir().unwrap();
        let write = |path: &str| { let f = dir.path().join(path); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, "x").unwrap(); };
        for path in ["a.txt", ".env", "node_modules/x.js", "src/b.rs"] {
            write(path);
        }
        let here = Place { cwd: dir.path().into(), home: "/nobody".into(), distro: None };
        assert_eq!(list_here(&here, dir.path()).unwrap().keys().collect::<Vec<_>>(), [".env", "a.txt", "src/b.rs"]);
        assert!(here.git(dir.path(), &["init", "-q"], vec![]).unwrap().0);
        std::fs::write(dir.path().join(".gitignore"), ".env\n").unwrap();
        let sent = list_here(&here, dir.path()).unwrap();
        assert!(!sent.contains_key(".env") && sent.contains_key("src/b.rs") && sent.contains_key(".git/HEAD"));
        write(".git/agterm/handoffs/x.md");
        assert!(!list_here(&here, dir.path()).unwrap().contains_key(".git/agterm/handoffs/x.md"));
    }
}
