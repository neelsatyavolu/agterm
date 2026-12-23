//! The files in agterm's WSL folder: the start script, bash and zsh startup files that run
//! yours and then put agterm's wrappers first on PATH, and one wrapper per agent. A wrapper gives
//! the agent agterm's MCP server as Windows' own node.exe run through WSL interop (it talks to
//! the app over a Windows named pipe, which Linux programs can't open), passing the tab's
//! variables on through WSLENV (/w: Linux to Windows).

use crate::launch::{self, Context};
use crate::mcp;
use std::path::Path;

/// Replaced in the wrapper's arguments by the variable of the same name.
const PLACEHOLDERS: [(&str, &str); 5] = [
    ("@AGTERM_TAB_ID@", "\"$AGTERM_TAB_ID\""),
    ("@AGTERM_REPO@", "\"$AGTERM_REPO\""),
    ("@AGTERM_WSL@", "\"$WSL_DISTRO_NAME\""),
    ("@AGTERM_WSL_CWD@", "\"$PWD\""),
    ("@AGTERM_WSL_HOME@", "\"$HOME\""),
];
/// What tells the Windows `agterm-remote` which distro and folder it was run in.
const REMOTE_WSLENV: &str = "AGTERM_WSL/w:AGTERM_WSL_CWD/w:AGTERM_WSL_HOME/w:AGTERM_STATE_DIR/w";
const HEADER: &str = "# Added by agterm for Windows. Rewritten each time agterm starts.\n";

pub const START: &str = r#"# Added by agterm for Windows. Starts your login shell with agterm's agent wrappers first on PATH.
d=$AGTERM_WSL_DIR
export AGTERM_WSL_BIN="$d/bin"
shell=$(getent passwd "$(id -un)" 2>/dev/null | cut -d: -f7)
[ -x "$shell" ] || shell=${SHELL:-/bin/sh}
case "$shell" in
  */bash) exec "$shell" --rcfile "$d/bashrc" -i ;;
  */zsh) export AGTERM_USER_ZDOTDIR="${ZDOTDIR:-$HOME}"; export ZDOTDIR="$d/zsh"; exec "$shell" -l ;;
  *) PATH="$AGTERM_WSL_BIN:$PATH"; export PATH; exec "$shell" -l ;;
esac
"#;

/// bash: what a login shell reads, then the wrappers first.
pub const BASHRC: &str = r#"# Added by agterm for Windows. Runs your startup files as a login bash would, then keeps agterm's wrappers first on PATH.
# Debian and Ubuntu bash read /etc/bash.bashrc even with --rcfile, and /etc/profile reads it
# again when PS1 is set, so PS1 is cleared while /etc/profile runs.
if [ -r /etc/profile ]; then agterm_ps1=$PS1; PS1=; . /etc/profile; PS1=$agterm_ps1; unset agterm_ps1; fi
if [ -r "$HOME/.bash_profile" ]; then . "$HOME/.bash_profile"
elif [ -r "$HOME/.bash_login" ]; then . "$HOME/.bash_login"
elif [ -r "$HOME/.profile" ]; then . "$HOME/.profile"; fi
grep -qs bashrc "$HOME/.profile" "$HOME/.bash_profile" "$HOME/.bash_login" || { [ -r "$HOME/.bashrc" ] && . "$HOME/.bashrc"; }
PATH="$AGTERM_WSL_BIN:$(printf '%s' "$PATH" | tr ':' '\n' | grep -vxF "$AGTERM_WSL_BIN" | paste -sd: -)"
export PATH
"#;

/// zsh: each file runs yours with ZDOTDIR pointing at your folder, then points it back here.
pub fn zsh_files() -> Vec<(&'static str, String)> {
    let load = |file: &str| {
        format!(
            "_agterm_dir=$ZDOTDIR\nZDOTDIR=${{AGTERM_USER_ZDOTDIR:-$HOME}}\n[[ -r $ZDOTDIR/{file} ]] && source $ZDOTDIR/{file}\n\
             AGTERM_USER_ZDOTDIR=$ZDOTDIR\nZDOTDIR=$_agterm_dir\n"
        )
    };
    let first = "[[ -n $AGTERM_WSL_BIN ]] && path=(\"$AGTERM_WSL_BIN\" ${path:#$AGTERM_WSL_BIN})\n";
    let finish = format!("{first}if [[ $AGTERM_USER_ZDOTDIR == $HOME ]]; then unset ZDOTDIR; else ZDOTDIR=$AGTERM_USER_ZDOTDIR; fi\nunset _agterm_dir\n");
    vec![
        (".zshenv", format!("{HEADER}{}", load(".zshenv"))),
        (".zprofile", format!("{HEADER}{}", load(".zprofile"))),
        (".zshrc", format!("{HEADER}{}{first}[[ -o login ]] || {{\n{finish}}}\n", load(".zshrc"))),
        (".zlogin", format!("{HEADER}{}{finish}", load(".zlogin"))),
    ]
}

/// `arg` as one sh word, with the placeholders becoming "$AGTERM_TAB_ID" and "$AGTERM_REPO".
pub fn sh_word(arg: &str) -> String {
    let quoted = format!("'{}'", arg.replace('\'', "'\\''"));
    PLACEHOLDERS.iter().fold(quoted, |word, (placeholder, variable)| word.replace(placeholder, &format!("'{variable}'")))
}

/// The Windows side of a WSL agent's MCP server.
pub struct WindowsServer {
    /// node.exe as WSL reaches it (/mnt/c/…/node.exe).
    pub node: String,
    /// The bundle's Windows path, which node.exe reads.
    pub bundle: String,
    pub socket: String,
    /// Where project memory is kept (a Windows path); None with memory off.
    pub projects: Option<String>,
    /// `agterm-remote.exe`, a Windows path, and the paired computers it reaches (name, Windows PC).
    pub remote: String,
    pub computers: Vec<(String, bool)>,
}

/// The wrapper for `agent`: finds the real CLI on PATH past this folder, then runs it with
/// agterm's server unless AGTERM_MCP=0 or the arguments are a utility subcommand. `skip` starts it
/// without permission prompts.
pub fn agent_wrapper(agent: &str, server: Option<&WindowsServer>, skip: bool) -> String {
    let mut out = format!(
        "#!/bin/sh\n# Added by agterm for Windows: starts {agent} with agterm's MCP server. AGTERM_MCP=0 {agent} … skips it.\n\
         here=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         PATH=$(printf '%s' \"$PATH\" | tr ':' '\\n' | grep -vxF \"$here\" | paste -sd: -)\nexport PATH\n\
         real=$(command -v {agent}) || {{ echo \"agterm: {agent} isn't installed in this distro\" >&2; exit 127; }}\n\
"
    );
    let utility: Vec<&str> = mcp::utility_commands(agent).iter().copied().chain(["-h", "--help", "-v", "-V", "--version"]).collect();
    out += &format!("case \"$1\" in {}) exec \"$real\" \"$@\" ;; esac\n", utility.join("|"));
    if skip {
        out += &crate::permissions::skipping_sh(agent);
    }
    out += "[ \"$AGTERM_MCP\" = 0 ] && exec \"$real\" \"$@\"\n";
    let Some(server) = server else {
        return out + "exec \"$real\" \"$@\"\n";
    };
    let mut memory_env = std::collections::BTreeMap::new();
    let mut wslenv = "AGTERM_TEAM_SOCK/w:AGTERM_TAB_ID/w".to_string();
    if let Some(projects) = &server.projects {
        out += "AGTERM_REPO=$(git rev-parse --show-toplevel 2>/dev/null) && AGTERM_REPO=\"$WSL_DISTRO_NAME:$AGTERM_REPO\"\n";
        memory_env.insert("AGTERM_PROJECTS_DIR".to_string(), projects.clone());
        memory_env.insert("AGTERM_REPO".to_string(), PLACEHOLDERS[1].0.to_string());
        wslenv += ":AGTERM_PROJECTS_DIR/w:AGTERM_REPO/w";
    }
    if !server.computers.is_empty() {
        for name in ["AGTERM_WSL", "AGTERM_WSL_CWD", "AGTERM_WSL_HOME"] {
            memory_env.insert(name.to_string(), format!("@{name}@"));
        }
        memory_env.insert("AGTERM_REMOTE".to_string(), server.remote.clone());
        if let Ok(dir) = std::env::var("AGTERM_STATE_DIR") {
            memory_env.insert("AGTERM_STATE_DIR".to_string(), dir);
        }
        wslenv += &format!(":AGTERM_COMPUTERS/w:AGTERM_REMOTE/w:{REMOTE_WSLENV}");
    }
    memory_env.insert("WSLENV".to_string(), wslenv);
    let ctx = Context {
        tab_id: PLACEHOLDERS[0].0.into(),
        socket: server.socket.clone(),
        node: Some(server.node.clone()),
        bundle: Some(server.bundle.clone()),
        memory_env,
        computers: server.computers.clone(),
        ..Default::default()
    };
    if let Some(files) = launch::cursor_files(&ctx).filter(|_| agent == "cursor-agent") {
        return out + &cursor_start(&files);
    }
    match launch::plan(agent, &[], &ctx, |_| None) {
        Some(plan) => {
            for (key, value) in &plan.env {
                out += &format!("[ -z \"${key}\" ] && {key}={} && export {key}\n", sh_word(value));
            }
            let words: Vec<String> = plan.args.iter().map(|a| sh_word(a)).collect();
            out + &format!("exec \"$real\" {} \"$@\"\n", words.join(" "))
        }
        None => out + "exec \"$real\" \"$@\"\n",
    }
}

/// Writes Cursor's plugin to a folder of this tab's in the distro and starts Cursor with it, or
/// without it when it can't be written.
fn cursor_start(files: &[(&str, String)]) -> String {
    let writes: Vec<String> = files.iter().map(|(name, text)| format!("printf '%s' {} > \"$plugin/{name}\"", sh_word(text))).collect();
    format!(
        "plugin=\"${{XDG_CACHE_HOME:-$HOME/.cache}}/agterm/cursor-$AGTERM_TAB_ID\"\n\
         if (umask 077; mkdir -p \"$plugin/.cursor-plugin\" \"$plugin/rules\" &&\n{}); then\n  \
         exec \"$real\" --plugin-dir \"$plugin\" \"$@\"\nfi\nexec \"$real\" \"$@\"\n",
        writes.join(" &&\n")
    )
}

/// `agterm-remote` in a distro: the Windows program at `exe` (as WSL reaches it), told where it was run.
pub fn remote_script(exe: &str) -> String {
    let state = std::env::var("AGTERM_STATE_DIR").map(|dir| format!("export AGTERM_STATE_DIR={}\n", sh_word(&dir))).unwrap_or_default();
    format!(
        "#!/bin/sh\n# Added by agterm for Windows: runs commands on the computers paired in Settings.\n\
         export AGTERM_WSL=\"$WSL_DISTRO_NAME\" AGTERM_WSL_CWD=\"$PWD\" AGTERM_WSL_HOME=\"$HOME\"\n{state}\
         export WSLENV=\"{REMOTE_WSLENV}${{WSLENV:+:$WSLENV}}\"\nexec {} \"$@\"\n",
        sh_word(exe)
    )
}

fn write_program(file: &Path, body: String) -> std::io::Result<()> {
    std::fs::write(file, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Writes every file into `dir` (LF line endings; wrappers executable where that means anything).
pub fn write_all(dir: &Path, server: Option<&WindowsServer>, remote: Option<&str>, skipping: &[String]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join("bin"))?;
    std::fs::create_dir_all(dir.join("zsh"))?;
    std::fs::write(dir.join("start.sh"), START)?;
    std::fs::write(dir.join("bashrc"), BASHRC)?;
    for (name, body) in zsh_files() {
        std::fs::write(dir.join("zsh").join(name), body)?;
    }
    if let Some(exe) = remote {
        write_program(&dir.join("bin").join(crate::remote::PROGRAM), remote_script(exe))?;
    }
    for kind in crate::agents::ALL {
        let (agent, skip) = (kind.id, skipping.iter().any(|a| a == kind.id));
        for command in kind.commands {
            let file = dir.join("bin").join(command);
            if !skip && !mcp::SUPPORTED.contains(&agent) {
                let _ = std::fs::remove_file(file);
                continue;
            }
            write_program(&file, agent_wrapper(agent, server, skip).replace(&format!("command -v {agent}"), &format!("command -v {command}")))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server() -> WindowsServer {
        WindowsServer {
            node: "/mnt/c/Program Files/nodejs/node.exe".into(),
            bundle: r"C:\Users\me\agterm\mcp\agterm-mcp.bundle.mjs".into(),
            socket: r"\\.\pipe\agterm-team-me".into(),
            projects: Some(r"C:\Users\me\AppData\Roaming\agterm\projects".into()),
            remote: r"C:\Users\me\agterm\bin\agterm-remote.exe".into(),
            computers: Vec::new(),
        }
    }

    #[test]
    fn sh_words_splice_the_tab_id() {
        assert_eq!(sh_word("a'b"), r"'a'\''b'");
        assert_eq!(sh_word("x@AGTERM_TAB_ID@y"), "'x'\"$AGTERM_TAB_ID\"'y'");
    }

    #[test]
    fn claude_wrapper_passes_windows_node_and_wslenv() {
        let script = agent_wrapper("claude", Some(&server()), false);
        assert!(script.contains("case \"$1\" in mcp|config|"));
        let exec = &script[script.find("exec \"$real\" '--mcp-config' ").unwrap()..];
        assert!(exec.contains("\"AGTERM_TAB_ID\":\"'\"$AGTERM_TAB_ID\"'\""));
        assert!(exec.contains("AGTERM_TEAM_SOCK/w:AGTERM_TAB_ID/w:AGTERM_PROJECTS_DIR/w:AGTERM_REPO/w"));
        assert!(exec.contains("\"AGTERM_REPO\":\"'\"$AGTERM_REPO\"'\""));
        assert!(exec.contains(r#"C:\\Users\\me\\agterm"#));
        assert!(exec.ends_with("\"$@\"\n"));
    }

    #[test]
    fn paired_computers_reach_wsl_agents_and_shells() {
        assert!(!agent_wrapper("claude", Some(&server()), false).contains("AGTERM_COMPUTERS"));
        let script = agent_wrapper("claude", Some(&WindowsServer { computers: vec![("Studio".into(), false)], ..server() }), false);
        assert!(script.contains(r#""AGTERM_WSL_CWD":"'"$PWD"'""#) && script.contains(r#""AGTERM_COMPUTERS":"1""#));
        assert!(script.contains("AGTERM_WSL_CWD/w") && script.contains("\"Studio\" (Mac)"));
        let run = remote_script("/mnt/c/Users/me/agterm/bin/agterm-remote.exe");
        assert!(run.contains("AGTERM_WSL_CWD=\"$PWD\"") && run.ends_with("exec '/mnt/c/Users/me/agterm/bin/agterm-remote.exe' \"$@\"\n"));
    }

    #[test]
    fn without_node_the_wrapper_runs_the_agent_unchanged() {
        assert!(agent_wrapper("codex", None, false).ends_with("exec \"$real\" \"$@\"\n"));
        let oc = agent_wrapper("opencode", Some(&server()), false);
        assert!(oc.contains("[ -z \"$OPENCODE_CONFIG_CONTENT\" ] && OPENCODE_CONFIG_CONTENT="));
    }

    #[cfg(unix)]
    #[test]
    fn cursor_starts_with_a_plugin_it_wrote() {
        use std::process::Command;
        let dir = tempfile::tempdir().unwrap();
        let (bin, real, home) = (dir.path().join("bin"), dir.path().join("real"), dir.path().join("it's home"));
        for folder in [&bin, &real, &home] {
            std::fs::create_dir_all(folder).unwrap();
        }
        write_program(&bin.join("cursor-agent"), agent_wrapper("cursor-agent", Some(&server()), false)).unwrap();
        write_program(&real.join("cursor-agent"), "#!/bin/sh\nprintf '%s\\n' \"$@\"\n".into()).unwrap();
        let run = |home: &Path, words: &[&str]| {
            let path = format!("{}:{}:/usr/bin:/bin", bin.display(), real.display());
            let out = Command::new(bin.join("cursor-agent")).args(words).env("PATH", path).env("HOME", home).env("AGTERM_TAB_ID", "t7")
                .env_remove("XDG_CACHE_HOME").env_remove("AGTERM_MCP").current_dir(dir.path()).output().unwrap();
            String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect::<Vec<_>>()
        };
        let plugin = home.join(".cache/agterm/cursor-t7");
        assert_eq!(run(&home, &["fix it", "now"]), ["--plugin-dir", plugin.to_str().unwrap(), "fix it", "now"]);
        let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(plugin.join("mcp.json")).unwrap()).unwrap();
        let ours = &config["mcpServers"]["agterm"];
        assert_eq!((ours["env"]["AGTERM_TAB_ID"].as_str(), ours["args"][0].as_str()), (Some("t7"), Some(r"C:\Users\me\agterm\mcp\agterm-mcp.bundle.mjs")));
        assert!(plugin.join(".cursor-plugin/plugin.json").exists() && plugin.join("rules/agterm.mdc").exists());
        assert_eq!(run(&home, &["login"]), ["login"]);
        assert_eq!(run(Path::new("/dev/null"), &["hi"]), ["hi"]);
    }

    #[test]
    fn writes_every_file() {
        let dir = tempfile::tempdir().unwrap();
        write_all(dir.path(), None, Some("/mnt/c/a.exe"), &["gemini".into()]).unwrap();
        assert!(dir.path().join("bin/agterm-remote").exists());
        assert!(dir.path().join("start.sh").exists());
        assert!(dir.path().join("zsh/.zshrc").exists());
        assert!(std::fs::read_to_string(dir.path().join("bin/kilocode")).unwrap().contains("command -v kilocode"));
    }
}
