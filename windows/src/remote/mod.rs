//! `agterm-remote`: runs a command on a computer paired in Settings (a PC or a Mac) for an agent
//! or for you, the Windows app's copy of the Mac's `MacRemote.swift`. `run` copies the project
//! there, runs the command, passes its output on and exits with its status; 255 when the
//! computer can't be reached.

pub mod computers;
pub mod copy;

use agterm_worker::client::{self, Call, Output};
use agterm_worker::config::{computer_name, Pairing};
use computers::{has_worker, is_windows};
use std::io::Write;
use std::path::{Path, PathBuf};

/// The command's name, a copy of agterm-exec in agterm's bin folder.
pub const PROGRAM: &str = "agterm-remote";
const UNREACHABLE: i32 = 255;

const USAGE: &str = "usage: agterm-remote run [--mac <name>] [--no-sync] [--back] -- <command…>
       agterm-remote list

run    Copies this folder's git repo (or the folder) to the other computer, runs the
       command there (a Mac's login shell, a PC's PowerShell), shows its output as it
       runs and exits with its status. Ctrl-C stops it there.
       --mac <name>  a paired computer other than the first
       --no-sync     don't copy first; use what the last run copied
       --back        afterwards, copy back files the command made or changed
                     (files you changed here meanwhile are kept)
       One word after -- is run as a command line; several are quoted as separate words.
list   The computers paired in agterm Settings, and whether each answers.";

const NOT_PAIRED: &str = "no computer is paired. On the other one, turn on \"Let my other computers run tasks on this PC\" (on a Mac, \
\"Let my other Macs run tasks on this Mac\") in agterm Settings and copy its pairing code; then add it in Settings → Computers here.";

#[derive(Clone, Debug, Default, PartialEq)]
struct Task {
    computer: Option<String>,
    no_sync: bool,
    back: bool,
    command: Vec<String>,
}

fn note(text: &str) {
    eprintln!("agterm-remote: {text}");
}

pub fn run(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        None | Some("help" | "-h" | "--help") => {
            println!("{USAGE}");
            0
        }
        Some("list") => list(&computers::load(&computers::file())),
        Some("run") => match parse(&args[1..]) {
            Ok(task) => perform(&task).unwrap_or_else(|(problem, status)| {
                note(&problem);
                status
            }),
            Err(e) => {
                note(&format!("{e}\n\n{USAGE}"));
                2
            }
        },
        Some(other) => {
            note(&format!("unknown command {other}\n\n{USAGE}"));
            2
        }
    }
}

fn parse(words: &[String]) -> Result<Task, String> {
    let mut task = Task::default();
    let mut rest = words.iter();
    while let Some(word) = rest.next() {
        match word.as_str() {
            "--" => task.command = rest.by_ref().cloned().collect(),
            "--mac" => task.computer = Some(rest.next().filter(|n| !n.is_empty()).ok_or("--mac needs a name")?.clone()),
            "--no-sync" => task.no_sync = true,
            "--back" => task.back = true,
            option if option.starts_with('-') => return Err(format!("unknown option {option}")),
            _ => task.command = std::iter::once(word).chain(rest.by_ref()).cloned().collect(),
        }
    }
    if task.command.iter().all(|w| w.trim().is_empty()) {
        return Err("no command to run".into());
    }
    Ok(task)
}

/// One word is a command line as written; several are quoted for the other computer's shell.
fn command_line(words: &[String], windows: bool) -> String {
    if let [line] = words {
        return line.clone();
    }
    let quoted = |word: &String| {
        let plain = !word.is_empty() && word.chars().all(|c| c.is_alphanumeric() || "-_./=:+".contains(c) || (windows && c == '\\'));
        match (plain, windows) {
            (true, _) => word.clone(),
            (_, true) => format!("'{}'", word.replace('\'', "''")),
            (_, false) => format!("'{}'", word.replace('\'', "'\\''")),
        }
    };
    words.iter().map(quoted).collect::<Vec<_>>().join(" ")
}

/// Its home folder, with forward slashes, and what runs commands there.
fn describe(there: &Pairing) -> Result<(String, String), String> {
    if !has_worker(there) {
        let home = [r#"/bin/sh"#, "-c", r#"printf %s "$HOME""#].map(String::from);
        let (status, out, _) = client::run(there, &home, b"")?;
        let home = String::from_utf8_lossy(&out).into_owned();
        return if status == 0 && home.starts_with('/') { Ok((home, "Mac, runs its login shell".into())) } else { Err("couldn't read its home folder".into()) };
    }
    let (_, out, _) = client::run(there, &["agterm-worker", "info"].map(String::from), b"")?;
    let info: serde_json::Value = serde_json::from_slice(&out).map_err(|_| "it answered, but didn't say what it is")?;
    let home = info["home"].as_str().ok_or("it didn't say where its home folder is")?;
    let shell = match info["shell"].as_str() {
        Some("pwsh") => "Windows PC, runs PowerShell 7",
        Some("powershell") => "Windows PC, runs Windows PowerShell 5.1 (no &&)",
        _ => "runs its own shell",
    };
    Ok((home.to_string(), shell.to_string()))
}

fn list(paired: &[Pairing]) -> i32 {
    if paired.is_empty() {
        note(NOT_PAIRED);
        return UNREACHABLE;
    }
    for (i, there) in paired.iter().enumerate() {
        let state = match describe(there) {
            Ok((_, shell)) => format!("{shell}  {}:{}  ready", there.host, there.port),
            Err(problem) => format!("{}  {}:{}  not reachable: {problem}", if is_windows(there) { "Windows PC" } else { "Mac" }, there.host, there.port),
        };
        println!("{}{}  {state}", there.name, if i == 0 { " (default)" } else { "" });
    }
    0
}

/// The repo around `cwd`, or `cwd` itself; None for the home folder or one above it.
fn project(cwd: &Path, home: &Path) -> Option<PathBuf> {
    let root = cwd.ancestors().find(|d| d.join(".git").exists()).filter(|d| !home.starts_with(d)).unwrap_or(cwd);
    (!home.starts_with(root)).then(|| root.to_path_buf())
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Its own folder on the other computer, so nothing its user keeps is overwritten:
/// `agterm-tasks/<this computer>/<the path under this home>`.
fn remote_folder(folder: &Path, home: &Path, remote_home: &str, client: &str) -> String {
    let safe: String = client.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
    let relative = match folder.strip_prefix(home) {
        Ok(inside) => slashes(inside),
        Err(_) => format!("root/{}", slashes(folder).replace(':', "").trim_start_matches('/')),
    };
    format!("{}/agterm-tasks/{safe}/{relative}", remote_home.trim_end_matches('/'))
}

/// One run at a time in each copy: another agent's upload would change files under this one's build.
fn lock(remote: &str, name: &str) -> Option<std::fs::File> {
    use sha2::Digest;
    let key: String = sha2::Sha256::digest(format!("{name}\0{remote}")).iter().take(8).map(|b| format!("{b:02x}")).collect();
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(std::env::temp_dir().join(format!("agterm-remote-{key}.lock"))).ok()?;
    if file.try_lock().is_err() {
        note(&format!("waiting for another agterm-remote run in this project on {name} to finish…"));
        file.lock().ok()?;
    }
    Some(file)
}

fn perform(task: &Task) -> Result<i32, (String, i32)> {
    let paired = computers::load(&computers::file());
    let first = paired.first().ok_or((NOT_PAIRED.to_string(), UNREACHABLE))?;
    let there = match &task.computer {
        None => first,
        Some(name) => paired.iter().find(|p| p.name.eq_ignore_ascii_case(name)).ok_or_else(|| {
            (format!("nothing paired is called {name}; paired: {}", paired.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")), UNREACHABLE)
        })?,
    };
    let name = &there.name;
    let home = agterm_worker::config::home();
    let cwd = std::env::current_dir().map_err(|e| (e.to_string(), 2))?;
    let folder = project(&cwd, &home).ok_or(("run it from a project folder: your home folder, or anything above it, isn't copied".to_string(), 2))?;
    let failed = |what: String| move |e: String| (format!("{what}: {e}"), UNREACHABLE);
    let (remote_home, _) = describe(there).map_err(failed(format!("can't reach {name}")))?;
    let remote = remote_folder(&folder, &home, &remote_home, &computer_name());
    let _lock = lock(&remote, name);
    let started = crate::iso::now() as u64;
    if !task.no_sync {
        note(&format!("copying {} to {name}…", folder.display()));
        copy::push(&folder, there, &remote).map_err(failed(format!("copying to {name} failed")))?;
    }
    let before = if task.back { copy::before(there, &remote).map_err(failed(format!("listing files on {name} failed")))? } else { Default::default() };
    let inside = cwd.strip_prefix(&folder).map(slashes).unwrap_or_default();
    let remote_cwd = if inside.is_empty() { remote.clone() } else { format!("{remote}/{inside}") };
    note(&format!("running on {name} in {remote_cwd}"));
    let status = stream(there, &remote_cwd, &command_line(&task.command, is_windows(there))).map_err(failed(name.clone()))?;
    if !task.back {
        return Ok(status);
    }
    match copy::pull(there, &remote, &folder, &before, started) {
        Ok((count, kept)) => {
            let kept = if kept > 0 { format!(" (kept {kept} you changed here meanwhile)") } else { String::new() };
            note(&format!("copied {count} changed file(s) back from {name}{kept}"));
            Ok(status)
        }
        Err(e) => {
            note(&format!("copying back failed: {e}"));
            Ok(if status == 0 { 1 } else { status })
        }
    }
}

fn stream(there: &Pairing, cwd: &str, line: &str) -> Result<i32, String> {
    let argv: Vec<String> = if has_worker(there) {
        ["agterm-worker", "shell", cwd, line].map(String::from).to_vec()
    } else {
        ["/bin/sh", "-c", r#"cd "$1" || exit 1; "${SHELL:-/bin/sh}" -l -c "$2""#, PROGRAM, cwd, line].map(String::from).to_vec()
    };
    let show = |output: Output| match output {
        Output::Out(bytes) => { let mut out = std::io::stdout(); out.write_all(bytes).and_then(|()| out.flush()) }
        Output::Err(bytes) => std::io::stderr().write_all(bytes),
    };
    Call::start(there, &argv, show)?.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(line: &str) -> Vec<String> {
        line.split(' ').map(String::from).collect()
    }

    #[test]
    fn reads_its_words() {
        let task = parse(&words("--mac Studio --back -- npm test")).unwrap();
        assert_eq!(task, Task { computer: Some("Studio".into()), back: true, no_sync: false, command: words("npm test") });
        assert!(parse(&words("--wat x")).is_err());
        assert!(parse(&words("--back")).is_err());
        assert_eq!(command_line(&["a; b".into()], true), "a; b");
        assert_eq!(command_line(&["echo".into(), "it's".into()], true), "echo 'it''s'");
        assert_eq!(command_line(&["echo".into(), "it's".into()], false), "echo 'it'\\''s'");
    }

    #[test]
    fn each_project_has_its_own_folder_there() {
        let home = Path::new("/Users/me");
        assert_eq!(remote_folder(Path::new("/Users/me/code/shop"), home, "C:/Users/you", "My PC"), "C:/Users/you/agterm-tasks/My-PC/code/shop");
        assert_eq!(remote_folder(Path::new("/work/shop"), home, "/Users/you", "pc"), "/Users/you/agterm-tasks/pc/root/work/shop");
        assert_eq!(project(Path::new("/Users/me"), home), None);
        assert_eq!(project(Path::new("/Users"), home), None);
        assert_eq!(project(Path::new("/Users/me/none"), home), Some("/Users/me/none".into()));
    }
}
