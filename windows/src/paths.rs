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

fn short_hash(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// `AGTERM_TEAM_SOCK`: a named pipe on Windows, a Unix socket in the data folder elsewhere.
pub fn team_socket() -> String {
    #[cfg(windows)]
    {
        let user = std::env::var("USERNAME").unwrap_or_else(|_| "user".into());
        let user: String = user.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').collect();
        match std::env::var("AGTERM_STATE_DIR").ok().filter(|d| !d.is_empty()) {
            Some(dir) => format!(r"\\.\pipe\agterm-team-{user}-{}", short_hash(&dir)),
            None => format!(r"\\.\pipe\agterm-team-{user}"),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = short_hash;
        data_dir().join("team.sock").to_string_lossy().into_owned()
    }
}

/// The folder holding the MCP bundles: `mcp` next to agterm.exe, else (running from a checkout)
/// the repo's `Resources/mcp`. `AGTERM_MCP_DIR` overrides.
pub fn mcp_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("AGTERM_MCP_DIR") {
        return Some(PathBuf::from(dir));
    }
    let exe = std::env::current_exe().ok()?;
    let mut dir = exe.parent()?.to_path_buf();
    if dir.join("mcp").join(CONSULT_BUNDLE).exists() {
        return Some(dir.join("mcp"));
    }
    loop {
        let candidate = dir.join("Resources").join("mcp");
        if candidate.join(CONSULT_BUNDLE).exists() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub const CONSULT_BUNDLE: &str = "agmux-consult-mcp.bundle.mjs";
pub const MEMORY_BUNDLE: &str = "agmux-memory-mcp.bundle.mjs";

pub fn consult_bundle() -> Option<PathBuf> {
    mcp_dir().map(|d| d.join(CONSULT_BUNDLE)).filter(|p| p.exists())
}

pub fn memory_bundle() -> Option<PathBuf> {
    mcp_dir().map(|d| d.join(MEMORY_BUNDLE)).filter(|p| p.exists())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wsl_paths() {
        assert_eq!(to_wsl_path(Path::new("C:\\Users\\me\\a b")), Some("/mnt/c/Users/me/a b".into()));
        assert_eq!(to_wsl_path(Path::new("D:/x")), Some("/mnt/d/x".into()));
        assert_eq!(to_wsl_path(Path::new("\\\\server\\share")), None);
    }
}
