//! Folder suggestions while you type `cd <word>` at a prompt: the word is matched against folder
//! names under home, so `cd sheafnote` can jump to `Documents\GitHub\sheafnote`. As the Mac app's
//! `CdSuggest.swift` and `FolderIndex.swift`.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const LIMIT: usize = 6;
const DEPTH: usize = 4;
const MAX_FOLDERS: usize = 20_000;
/// Each folder in WSL is read over a network share.
const MAX_WSL_FOLDERS: usize = 4_000;
const STALE: Duration = Duration::from_secs(120);
const SKIPPED: [&str; 7] = ["AppData", "Library", "Applications", "node_modules", "Pods", "DerivedData", "target"];

/// How a shell writes paths.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Style {
    PowerShell,
    Cmd,
    Posix,
}

impl Style {
    pub fn of(profile: &str) -> Style {
        match profile {
            "pwsh" | "powershell" => Style::PowerShell,
            "cmd" => Style::Cmd,
            _ => Style::Posix,
        }
    }
}

/// What's typed after `cd`, as typed, from the text left of the cursor. None when the line isn't a
/// `cd`, or the word is a path, which the shell's own completion handles.
pub fn query(before: &str, style: Style) -> Option<&str> {
    let at = before.rfind("cd ")?;
    // cmd's prompt ends in ">" with no space.
    if before[..at].chars().next_back().is_some_and(|c| !c.is_whitespace() && !";&|(>".contains(c)) {
        return None;
    }
    let typed = before[at + 3..].trim_start_matches(' ');
    let name = unescaped(typed, style);
    let paths = |c: char| c == '/' || (c == '\\' && style != Style::Posix);
    let usable = !typed.contains([';', '&', '|', '<', '>', '`', '$', '(', ')']) && !name.contains(paths) && !name.contains(':');
    (usable && name.chars().next().is_some_and(|c| !"~.-%".contains(c))).then_some(typed)
}

fn unescaped(typed: &str, style: Style) -> String {
    let unquoted = typed.strip_prefix(['"', '\'']).unwrap_or(typed);
    let text = if style == Style::Posix { unquoted.replace('\\', "") } else { unquoted.into() };
    text.trim().into()
}

/// `-` and `_` read as spaces, so `show resources` finds `show-resources`.
fn normalized(name: &str) -> String {
    name.to_lowercase().replace(['-', '_'], " ")
}

fn split(path: &str) -> (&str, &str) {
    path.rsplit_once(['/', '\\']).unwrap_or(("", path))
}

/// Best first: the exact name, then its start, any part, and only without those its letters in
/// order. Ties go to folders inside `cwd`, ones visited more, then shallower ones.
pub fn rank(typed: &str, style: Style, cwd: &str, folders: &[&[String]], visits: &HashMap<String, u32>) -> Vec<String> {
    let wanted = normalized(&unescaped(typed, style));
    let mut seen = HashSet::new();
    let mut found: Vec<_> = folders.iter().copied().flatten().filter(|p| *p != cwd && can_type(p, style)).filter_map(|path| {
        let (parent, name) = split(path);
        let tier = tier(&normalized(name), &wanted)?;
        seen.insert(path).then(|| ((tier, parent != cwd, std::cmp::Reverse(visits.get(path).copied().unwrap_or(0)), path.matches(['/', '\\']).count()), path))
    }).collect();
    found.sort();
    let named = found.first().is_some_and(|f| f.0 .0 < 3);
    found.into_iter().filter(|f| !named || f.0 .0 < 3).take(LIMIT).map(|(_, path)| path.clone()).collect()
}

/// Whether the shell can be given this path as it is: cmd fills in `%NAME%` even in quotes.
fn can_type(path: &str, style: Style) -> bool {
    let special = style == Style::Cmd && path.contains(['%', '"']);
    !special && !path.contains(char::is_control)
}

/// PowerShell ends a quoted text at curly quotes too.
fn quoted(path: &str) -> String {
    let doubled = path.chars().flat_map(|c| std::iter::repeat_n(c, if "'\u{2018}\u{2019}\u{201a}\u{201b}".contains(c) { 2 } else { 1 }));
    format!("'{}'", doubled.collect::<String>())
}

fn tier(name: &str, wanted: &str) -> Option<u8> {
    if name == wanted {
        return Some(0);
    }
    if let Some(at) = name.find(wanted) {
        return Some(if at == 0 { 1 } else { 2 });
    }
    let mut rest = name.chars();
    wanted.chars().filter(|c| *c != ' ').all(|c| rest.any(|r| r == c)).then_some(3)
}

/// The path with home as `~`, to read.
pub fn short(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with(['/', '\\'])) => format!("~{rest}"),
        _ => path.into(),
    }
}

/// What to type after `cd ` to get to `path`.
pub fn argument(path: &str, home: &str, cwd: &str, style: Style) -> String {
    let plain = |p: &str| p.chars().all(|c| c.is_alphanumeric() || r"\/:._-~".contains(c));
    match style {
        Style::Posix => short(path, home).chars().enumerate().fold(String::new(), |mut out, (i, c)| {
            if !(c.is_alphanumeric() || "/._-+,:@%=".contains(c) || (i == 0 && c == '~')) {
                out.push('\\');
            }
            out.push(c);
            out
        }),
        // Brackets are wildcards anywhere else, and ~ isn't home there.
        Style::PowerShell if path.contains(['[', ']']) => format!("-LiteralPath {}", quoted(path)),
        Style::PowerShell => match short(path, home) {
            p if plain(&p) => p,
            p => quoted(&p),
        },
        Style::Cmd => {
            // cmd stays on its drive without /d.
            let drive = |p: &str| p.chars().next().map(|c| c.to_ascii_lowercase());
            let flag = if drive(path) == drive(cwd) { "" } else { "/d " };
            if plain(path) { format!("{flag}{path}") } else { format!("{flag}\"{path}\"") }
        }
    }
}

/// Where a tab's folders are: the PC, or a WSL distro.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Place {
    pub distro: Option<String>,
    /// Home, as Windows reads it.
    pub home: PathBuf,
}

impl Place {
    /// A path Windows reads, as this place's shell writes it.
    pub fn shown(&self, path: &Path) -> String {
        let text = path.to_string_lossy();
        match &self.distro {
            // The PC's own drives are read directly (`paths::from_wsl`).
            Some(distro) => crate::paths::to_wsl_path(path).unwrap_or_else(|| text.strip_prefix(&format!(r"\\wsl.localhost\{distro}")).unwrap_or(&text).replace('\\', "/")),
            None => text.into_owned(),
        }
    }

    fn read(&self, path: &str) -> PathBuf {
        self.distro.as_deref().map_or_else(|| path.into(), |d| crate::paths::from_wsl(path, d))
    }
}

type Folders = Arc<Vec<String>>;

/// A list that's read again in the background once it's old.
#[derive(Default)]
struct Listed {
    folders: Folders,
    at: Option<Instant>,
    reading: bool,
}

type Lists = HashMap<(Place, Option<String>), Listed>;

/// The folders under each home and in each folder asked about.
#[derive(Clone, Default)]
pub struct FolderIndex {
    lists: Arc<Mutex<Lists>>,
}

impl FolderIndex {
    /// What's known now, folders in `cwd` first; `ready` is called when there's more.
    pub fn folders(&self, place: &Place, cwd: &str, ready: &Arc<dyn Fn() + Send + Sync>) -> [Folders; 2] {
        [Some(cwd.to_string()), None].map(|inside| self.list((place.clone(), inside), ready))
    }

    fn list(&self, key: (Place, Option<String>), ready: &Arc<dyn Fn() + Send + Sync>) -> Folders {
        let mut lists = self.lists.lock().unwrap();
        let stale = |l: &Listed| !l.reading && l.at.is_none_or(|at| at.elapsed() > STALE);
        if !lists.contains_key(&key) {
            // Only folders you're still using are worth keeping.
            lists.retain(|(_, inside), l| inside.is_none() || !stale(l));
        }
        let listed = lists.entry(key.clone()).or_default();
        if stale(listed) {
            listed.reading = true;
            let (index, ready) = (self.clone(), ready.clone());
            std::thread::spawn(move || {
                let (place, inside) = &key;
                let folders = match inside {
                    Some(cwd) => subfolders(&place.read(cwd)),
                    None => under(&place.home, if place.distro.is_some() { MAX_WSL_FOLDERS } else { MAX_FOLDERS }),
                };
                let folders = Arc::new(folders.iter().map(|f| place.shown(f)).collect());
                index.lists.lock().unwrap().insert(key, Listed { folders, at: Some(Instant::now()), reading: false });
                ready();
            });
        }
        listed.folders.clone()
    }
}

/// A level at a time, so the limit drops the deepest folders and not whole top-level ones.
fn under(home: &Path, most: usize) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut level = subfolders(home);
    // macOS asks before these are read; this is only a development build there.
    level.retain(|f| !cfg!(target_os = "macos") || !["Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures"].iter().any(|n| f.ends_with(n)));
    for depth in 1..=DEPTH {
        level.truncate(most - found.len());
        found.extend(level.iter().cloned());
        if depth == DEPTH || level.is_empty() || found.len() >= most {
            break;
        }
        level = level.iter().flat_map(|f| subfolders(f)).take(most - found.len()).collect();
    }
    found
}

/// Folders you'd go to: not links, hidden ones, or ones tools fill.
fn subfolders(path: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(path).into_iter().flatten().flatten();
    entries.filter(|e| e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()))
        .filter(|e| e.file_name().to_str().is_some_and(|n| !n.starts_with(['.', '$']) && !SKIPPED.contains(&n)))
        .map(|e| e.path()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Style::*;

    #[test]
    fn reads_the_word_after_cd() {
        for (line, style, typed) in [
            ("PS C:\\Users\\me> cd shea", PowerShell, Some("shea")), ("C:\\Users\\me>cd shea", Cmd, Some("shea")),
            ("me@pc:~$ cd show\\ res", Posix, Some("show\\ res")), ("~ % ls && cd  'my app", Posix, Some("'my app")),
            ("$ cd ", Posix, None), ("$ cd ..", Posix, None), ("$ cd ~/x", Posix, None), ("$ cd a/b", Posix, None),
            ("> cd a\\b", PowerShell, None), (">cd d:", Cmd, None), ("$ abcd x", Posix, None), ("$ cd a; ls", Posix, None), ("$ cdx", Posix, None),
        ] {
            assert_eq!(query(line, style), typed, "{line}");
        }
    }

    #[test]
    fn ranks_names_over_letters_and_near_over_far() {
        let all = ["/h/a/shop-api", "/h/shop", "/h/b/shop", "/h/w/c/Shop", "/h/my_shop", "/h/s-h-o-p"].map(String::from);
        let visits = HashMap::from([("/h/w/c/Shop".to_string(), 3)]);
        assert_eq!(rank("shop", Posix, "/h/b", &[&all, &all], &visits), ["/h/b/shop", "/h/w/c/Shop", "/h/shop", "/h/a/shop-api", "/h/my_shop"]);
        assert_eq!(rank("sp", Posix, "/h", &[&all[1..2]], &visits), ["/h/shop"], "letters in order when nothing has the word");
        assert_eq!(rank("my sh", Posix, "/h", &[&all], &visits), ["/h/my_shop"]);
        let odd = ["C:\\shop %A%", "C:\\shop\nx"].map(String::from);
        assert!(rank("shop", Cmd, "C:\\", &[&odd], &visits).is_empty(), "can't be typed as they are");
        assert!(rank("shop", Posix, "/h/shop", &[&all[1..2]], &visits).is_empty(), "not the folder you're in");
    }

    #[test]
    fn writes_the_path_as_each_shell_reads_it() {
        let (home, cwd) = ("C:\\Users\\me", "C:\\x");
        for (path, style, typed) in [
            ("C:\\Users\\me\\app", PowerShell, "~\\app"), ("C:\\Users\\me\\my app", PowerShell, "'~\\my app'"),
            ("C:\\Users\\me\\it's", PowerShell, "'~\\it''s'"), ("C:\\Users\\me\\[a]", PowerShell, "-LiteralPath 'C:\\Users\\me\\[a]'"),
            ("C:\\Users\\me\\a’;b", PowerShell, "'~\\a’’;b'"), ("C:\\Users\\meg", PowerShell, "C:\\Users\\meg"), ("C:\\Users\\me\\app", Cmd, "C:\\Users\\me\\app"), ("D:\\a & b", Cmd, "/d \"D:\\a & b\""),
        ] {
            assert_eq!(argument(path, home, cwd, style), typed, "{path}");
        }
        assert_eq!(argument("/home/me/a b/~c$", "/home/me", "/", Posix), "~/a\\ b/\\~c\\$");
    }

    #[test]
    fn lists_folders_in_the_background() {
        let home = tempfile::tempdir().unwrap();
        for dir in ["code/shop/src/deep/deeper", "code/node_modules/x", ".hidden/y"] {
            std::fs::create_dir_all(home.path().join(dir)).unwrap();
        }
        let place = Place { distro: None, home: home.path().into() };
        let (index, (tx, rx)) = (FolderIndex::default(), std::sync::mpsc::channel());
        let tx = Mutex::new(tx);
        let ready: Arc<dyn Fn() + Send + Sync> = Arc::new(move || tx.lock().unwrap().send(()).unwrap());
        let code = home.path().join("code").to_string_lossy().into_owned();
        assert!(index.folders(&place, &code, &ready).iter().all(|f| f.is_empty()));
        (0..2).for_each(|_| rx.recv_timeout(Duration::from_secs(10)).unwrap());
        let names = |list: &Folders| list.iter().map(|f| split(f).1.to_string()).collect::<Vec<_>>();
        let [here, all] = index.folders(&place, &code, &ready);
        assert_eq!((names(&here), names(&all)), (vec!["shop".into()], ["code", "shop", "src", "deep"].map(String::from).to_vec()));
        let wsl = Place { distro: Some("Ubuntu".into()), home: r"\\wsl.localhost\Ubuntu\home\me".into() };
        assert_eq!(wsl.shown(Path::new(r"\\wsl.localhost\Ubuntu\home\me\app")), "/home/me/app");
        assert_eq!(wsl.shown(&wsl.read("/mnt/c/code").join("shop")).replace("//", "/"), "/mnt/c/code/shop");
    }
}
