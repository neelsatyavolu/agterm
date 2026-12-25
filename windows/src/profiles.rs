//! Shell profiles for new tabs: PowerShell (pwsh 7 when installed, else Windows PowerShell),
//! Command Prompt and one per WSL distro on Windows; the login shell on macOS (for development).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ProfileKind {
    /// A Windows (or macOS) program run directly.
    Native { program: String, args: Vec<String> },
    /// A WSL distro, started with `wsl.exe -d <distro> --cd ~`.
    Wsl { distro: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// Stable key, saved with each tab: `pwsh`, `powershell`, `cmd`, `wsl:<distro>`, `shell`.
    pub id: String,
    pub name: String,
    pub kind: ProfileKind,
}

impl Profile {
    pub fn wsl_distro(&self) -> Option<&str> {
        match &self.kind {
            ProfileKind::Wsl { distro } => Some(distro),
            ProfileKind::Native { .. } => None,
        }
    }
}

/// Decodes `wsl.exe` output, which is UTF-16LE (with or without a BOM) unless WSL_UTF8=1 is set.
pub fn decode_wsl_output(bytes: &[u8]) -> String {
    let looks_utf16 = bytes.len() >= 2 && (bytes.starts_with(&[0xFF, 0xFE]) || bytes.iter().skip(1).step_by(2).take(8).all(|b| *b == 0));
    if !looks_utf16 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let text = String::from_utf16_lossy(&units);
    text.strip_prefix('\u{feff}').map(String::from).unwrap_or(text)
}

/// Distro names from `wsl.exe -l -q`, skipping blank lines and Docker Desktop's internal ones.
pub fn parse_wsl_list(bytes: &[u8]) -> Vec<String> {
    decode_wsl_output(bytes)
        .lines()
        .map(|l| l.trim_matches(|c: char| c.is_whitespace() || c == '\0').to_string())
        .filter(|l| !l.is_empty() && !l.starts_with("docker-desktop"))
        .collect()
}

pub fn wsl_profile(distro: &str) -> Profile {
    Profile { id: format!("wsl:{distro}"), name: distro.to_string(), kind: ProfileKind::Wsl { distro: distro.into() } }
}

/// PowerShell's `cd` doesn't move its process, so its prompt says where it is (`ProgramStatus::folder`),
/// then shows your own prompt, with `$?` as your last command left it.
const FOLLOW_FOLDER: &str = "if($ExecutionContext.SessionState.LanguageMode -eq 'FullLanguage'){$global:__agtermPrompt=$function:prompt;function global:prompt{$ok=$?;$at=$ExecutionContext.SessionState.Path.CurrentFileSystemLocation.ProviderPath;Write-Host -NoNewline ([char]27+']7501;folder='+[Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($at))+[char]7);if(!$ok){Write-Error ' ' -ErrorAction Ignore};& $global:__agtermPrompt}}";
const POWERSHELL_ARGS: [&str; 4] = ["-NoLogo", "-NoExit", "-Command", FOLLOW_FOLDER];

/// The Windows profiles, given whether pwsh is installed and the WSL distros.
pub fn windows_profiles(pwsh: Option<String>, distros: &[String]) -> Vec<Profile> {
    let mut list = Vec::new();
    let native = |id: &str, name: &str, program: String, args: &[&str]| Profile {
        id: id.into(),
        name: name.into(),
        kind: ProfileKind::Native { program, args: args.iter().map(|s| s.to_string()).collect() },
    };
    match pwsh {
        Some(path) => list.push(native("pwsh", "PowerShell", path, &POWERSHELL_ARGS)),
        None => list.push(native("powershell", "Windows PowerShell", "powershell.exe".into(), &POWERSHELL_ARGS)),
    }
    list.push(native("cmd", "Command Prompt", "cmd.exe".into(), &[]));
    list.extend(distros.iter().map(|d| wsl_profile(d)));
    list
}

/// The profiles on this machine; the first is the default.
pub fn discover() -> Vec<Profile> {
    #[cfg(windows)]
    {
        windows_profiles(find_pwsh(), &list_distros())
    }
    #[cfg(not(windows))]
    {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let name = shell.rsplit('/').next().unwrap_or("shell").to_string();
        vec![Profile { id: "shell".into(), name, kind: ProfileKind::Native { program: shell, args: vec!["-l".into()] } }]
    }
}

#[cfg(windows)]
fn find_pwsh() -> Option<String> {
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    for var in ["ProgramFiles", "ProgramW6432"] {
        if let Ok(dir) = std::env::var(var) {
            candidates.push(std::path::Path::new(&dir).join("PowerShell").join("7").join("pwsh.exe"));
        }
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        candidates.push(std::path::Path::new(&local).join("Microsoft").join("WindowsApps").join("pwsh.exe"));
    }
    candidates.into_iter().find(|p| p.exists()).map(|p| p.to_string_lossy().into_owned())
}

#[cfg(windows)]
fn list_distros() -> Vec<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("wsl.exe")
        .args(["-l", "-q"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match out {
        Ok(o) if o.status.success() => parse_wsl_list(&o.stdout),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utf16(text: &str, bom: bool) -> Vec<u8> {
        let mut out = if bom { vec![0xFF, 0xFE] } else { vec![] };
        for unit in text.encode_utf16() {
            out.extend(unit.to_le_bytes());
        }
        out
    }

    #[test]
    fn parses_utf16_distro_list() {
        let bytes = utf16("Ubuntu-24.04\r\nFlightline\r\ndocker-desktop\r\n\r\n", false);
        assert_eq!(parse_wsl_list(&bytes), vec!["Ubuntu-24.04", "Flightline"]);
        assert_eq!(parse_wsl_list(&utf16("Debian\r\n", true)), vec!["Debian"]);
    }

    #[test]
    fn parses_utf8_when_wsl_utf8_is_set() {
        assert_eq!(parse_wsl_list(b"Ubuntu\nArch\n"), vec!["Ubuntu", "Arch"]);
        assert!(parse_wsl_list(b"").is_empty());
    }

    #[test]
    fn prefers_pwsh_and_lists_distros_last() {
        let list = windows_profiles(Some("C:\\pwsh.exe".into()), &["Ubuntu".into()]);
        let ids: Vec<&str> = list.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["pwsh", "cmd", "wsl:Ubuntu"]);
        assert_eq!(list[2].wsl_distro(), Some("Ubuntu"));
        assert_eq!(windows_profiles(None, &[])[0].id, "powershell");
    }
}
