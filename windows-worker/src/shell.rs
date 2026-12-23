//! Running a command line the way a person would at this computer's prompt: PowerShell on
//! Windows (pwsh 7 when installed, else Windows PowerShell), `/bin/sh` elsewhere (tests).

use std::{path::Path, process::Command};

/// "pwsh", "powershell" or "sh".
pub fn name() -> &'static str {
    if !cfg!(windows) {
        "sh"
    } else if find_on_path("pwsh.exe") {
        "pwsh"
    } else {
        "powershell"
    }
}

fn find_on_path(exe: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|path| std::env::split_paths(&path).any(|dir| dir.join(exe).is_file()))
}

/// What PowerShell's `-Command` gets: UTF-8 output, then the command, then an exit status that
/// reflects it, as `sh -c` would: the last native program's exit code, else 1 if the last
/// statement failed. `$?` is read straight after the command, before anything resets it.
///
/// The command goes in base64, which sidesteps Windows command-line quoting, and in a block of its
/// own, so errors quote only it. Not with `-EncodedCommand`: Windows PowerShell then writes errors
/// as XML into a pipe, whatever `-OutputFormat` says.
pub fn powershell_script(command: &str) -> String {
    let block = openssl::base64::encode_block(format!("{command}\n$global:agtermOk = $?").as_bytes());
    format!(
        "[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false); \
         $OutputEncoding = [Console]::OutputEncoding; \
         $ProgressPreference = 'SilentlyContinue'; \
         $global:LASTEXITCODE = 0; \
         . ([scriptblock]::Create([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String('{block}')))); \
         if ($global:LASTEXITCODE) {{ exit $global:LASTEXITCODE }} elseif (-not $global:agtermOk) {{ exit 1 }} else {{ exit 0 }}"
    )
}

/// The process for `command` in `cwd`. Pipes and process-group settings are the caller's.
pub fn command(cwd: &Path, command: &str) -> Command {
    let mut cmd = if cfg!(windows) {
        let mut cmd = Command::new(format!("{}.exe", name()));
        cmd.args(["-NoLogo", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command"]).arg(powershell_script(command));
        cmd
    } else {
        let mut cmd = Command::new("/bin/sh");
        cmd.arg("-c").arg(command);
        cmd
    };
    cmd.current_dir(cwd);
    cmd
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_carries_the_command_and_reports_its_status() {
        let script = powershell_script("cargo test \"a b\"");
        let block = script.split("FromBase64String('").nth(1).unwrap().split('\'').next().unwrap();
        assert_eq!(openssl::base64::decode_block(block).unwrap(), b"cargo test \"a b\"\n$global:agtermOk = $?");
        assert!(!script.contains('"') && !script.contains('\n'), "nothing Windows would need quoted");
        assert!(script.contains("; if ($global:LASTEXITCODE) { exit $global:LASTEXITCODE }"));
    }
}
