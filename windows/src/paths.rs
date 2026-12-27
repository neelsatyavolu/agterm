//! Where agterm keeps its state: `%APPDATA%\agterm` on Windows, `~/Library/Application
//! Support/agterm-windows-dev` on macOS (development). `AGTERM_STATE_DIR` overrides both, so
//! self-tests never touch your real tabs.

use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("AGTERM_STATE_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        base.join("agterm")
    }
    #[cfg(not(windows))]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
        home.join("Library/Application Support/agterm-windows-dev")
    }
}

/// The agent wrappers for native tabs, first on PATH there.
pub fn bin_dir() -> PathBuf {
    data_dir().join("bin")
}

/// Shell startup files and agent wrappers for WSL tabs.
pub fn wsl_dir() -> PathBuf {
    data_dir().join("wsl")
}

pub fn board_file() -> PathBuf {
    data_dir().join("board.json")
}

pub fn state_file() -> PathBuf {
    data_dir().join("state.json")
}

/// Pi's extension reports its current session file and context for this tab.
pub fn pi_record(tab: &str, wsl_home: Option<&Path>) -> PathBuf {
    let name: String = tab.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect();
    let dir = wsl_home.map_or_else(data_dir, |home| home.join(".cache/agterm"));
    dir.join(format!("pi-{name}.json"))
}

fn short_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// A named pipe for this user and data folder on Windows, a Unix socket in the data folder elsewhere.
fn socket(name: &str) -> String {
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        match std::env::var("AGTERM_STATE_DIR").ok().filter(|d| !d.is_empty()) {
            Some(dir) => format!(r"\\.\pipe\agterm-{name}-{user}-{}", short_hash(&dir)),
            None => format!(r"\\.\pipe\agterm-{name}-{user}"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = short_hash;
        data_dir().join(format!("{name}.sock")).to_string_lossy().into_owned()
    }
}

/// `AGTERM_TEAM_SOCK`, which agterm's MCP server calls.
pub fn team_socket() -> String {
    socket("team")
}

/// The sessions helper's (sessions/).
pub fn sessions_socket() -> String {
    socket("sessions")
}

/// The folder holding the MCP server: `mcp` next to agterm.exe, else (running from a checkout)
/// the repo's `Resources/mcp`. `AGTERM_MCP_DIR` overrides.
pub fn mcp_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AGTERM_MCP_DIR") {
        return Some(PathBuf::from(dir));
    }
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    if dir.join("mcp").join(MCP_BUNDLE).exists() {
        return Some(dir.join("mcp"));
    }
    loop {
        let candidate = dir.join("Resources").join("mcp");
        if candidate.join(MCP_BUNDLE).exists() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// agterm's MCP server, which also answers other computers' questions (`--answer-team-ask`).
pub const MCP_BUNDLE: &str = "agterm-mcp.bundle.mjs";

pub fn mcp_bundle() -> Option<PathBuf> {
    mcp_dir().map(|d| d.join(MCP_BUNDLE)).filter(|p| p.exists())
}

/// Project memory, one folder per repo.
pub fn projects_dir() -> PathBuf {
    data_dir().join("projects")
}

/// A Windows path as WSL sees it: `C:\Users\me\x` → `/mnt/c/Users/me/x`. None for UNC paths.
pub fn to_wsl_path(path: &Path) -> Option<String> {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut chars = text.chars();
    let drive = chars.next()?;
    if !drive.is_ascii_alphabetic() || chars.next()? != ':' {
        return None;
    }
    Some(format!("/mnt/{}{}", drive.to_ascii_lowercase(), &text[2..]))
}

/// A folder inside a WSL distro as Windows opens it: the PC's own drives directly, which it can't
/// reach through the distro.
pub fn from_wsl(path: &str, distro: &str) -> PathBuf {
    let drive = path.strip_prefix("/mnt/").and_then(|rest| {
        let (letter, inside) = rest.split_once('/').unwrap_or((rest, ""));
        (letter.len() == 1 && letter.as_bytes()[0].is_ascii_alphabetic()).then(|| format!("{}:\\{}", letter.to_uppercase(), inside.replace('/', "\\")))
    });
    if let Some(path) = drive {
        return path.into();
    }
    PathBuf::from(format!(r"\\wsl.localhost\{distro}{}", path.replace('/', "\\")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reaches_a_distros_folders_and_the_pcs_drives() {
        assert_eq!(from_wsl("/home/me/shop", "Ubuntu").to_string_lossy(), r"\\wsl.localhost\Ubuntu\home\me\shop");
        assert_eq!(from_wsl("/mnt/c/code/shop", "Ubuntu").to_string_lossy(), r"C:\code\shop");
        assert_eq!(from_wsl("/mnt/d", "Ubuntu").to_string_lossy(), r"D:\");
        assert_eq!(from_wsl("/mnt/wsl/x", "Ubuntu").to_string_lossy(), r"\\wsl.localhost\Ubuntu\mnt\wsl\x");
    }

    #[test]
    fn wsl_paths() {
        assert_eq!(to_wsl_path(Path::new("C:\\Users\\me\\a b")), Some("/mnt/c/Users/me/a b".into()));
        assert_eq!(to_wsl_path(Path::new("D:/x")), Some("/mnt/d/x".into()));
        assert_eq!(to_wsl_path(Path::new("\\\\server\\share")), None);
    }
}
