//! The files in agterm's WSL folder: the start script, bash and zsh startup files that run
//! yours and then put agterm's wrappers first on PATH, and one wrapper per agent. A wrapper gives
//! the agent the consult server as Windows' own node.exe run through WSL interop (consult talks to
//! the app over a Windows named pipe, which Linux programs can't open), passing the tab's
//! variables on through WSLENV (/w: Linux to Windows).

use crate::launch::{self, Context};
use crate::mcp;
use std::path::Path;

const TAB_PLACEHOLDER: &str = "@AGTERM_TAB_ID@";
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

/// `arg` as one sh word, with the tab-id placeholder becoming "$AGTERM_TAB_ID".
pub fn sh_word(arg: &str) -> String {
    arg.split(TAB_PLACEHOLDER)
        .map(|part| format!("'{}'", part.replace('\'', "'\\''")))
        .collect::<Vec<_>>()
        .join("\"$AGTERM_TAB_ID\"")
}

/// The Windows side of a WSL agent's consult server.
pub struct WindowsConsult {
    /// node.exe as WSL reaches it (/mnt/c/…/node.exe).
    pub node: String,
    /// The bundle's Windows path, which node.exe reads.
    pub bundle: String,
    pub socket: String,
}

/// The wrapper for `agent`: finds the real CLI on PATH past this folder, then runs it with
/// agterm's servers unless AGTERM_MCP=0 or the arguments are a utility subcommand.
pub fn agent_wrapper(agent: &str, consult: Option<&WindowsConsult>) -> String {
    let mut out = format!(
        "#!/bin/sh\n# Added by agterm for Windows: starts {agent} with agterm's consult server. AGTERM_MCP=0 {agent} … skips it.\n\
         here=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         PATH=$(printf '%s' \"$PATH\" | tr ':' '\\n' | grep -vxF \"$here\" | paste -sd: -)\nexport PATH\n\
         real=$(command -v {agent}) || {{ echo \"agterm: {agent} isn't installed in this distro\" >&2; exit 127; }}\n\
         [ \"$AGTERM_MCP\" = 0 ] && exec \"$real\" \"$@\"\n"
    );
    let utility: Vec<&str> = mcp::utility_commands(agent).iter().copied().chain(["-h", "--help", "-v", "-V", "--version"]).collect();
    out += &format!("case \"$1\" in {}) exec \"$real\" \"$@\" ;; esac\n", utility.join("|"));
    let Some(consult) = consult else {
        return out + "exec \"$real\" \"$@\"\n";
    };
    let ctx = Context {
        tab_id: TAB_PLACEHOLDER.into(),
        socket: consult.socket.clone(),
        node: Some(consult.node.clone()),
        consult_bundle: Some(consult.bundle.clone()),
        consult_env: [("WSLENV".to_string(), "AGTERM_TEAM_SOCK/w:AGMUX_THREAD_ID/w".to_string())].into(),
        ..Default::default()
    };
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

/// Writes every file into `dir` (LF line endings; wrappers executable where that means anything).
pub fn write_all(dir: &Path, consult: Option<&WindowsConsult>) -> std::io::Result<()> {
    std::fs::create_dir_all(dir.join("bin"))?;
    std::fs::create_dir_all(dir.join("zsh"))?;
    std::fs::write(dir.join("start.sh"), START)?;
    std::fs::write(dir.join("bashrc"), BASHRC)?;
    for (name, body) in zsh_files() {
        std::fs::write(dir.join("zsh").join(name), body)?;
    }
    for agent in mcp::SUPPORTED {
        for command in crate::agents::named(agent).map(|k| k.commands).unwrap_or(&[]) {
            let file = dir.join("bin").join(command);
            std::fs::write(&file, agent_wrapper(agent, consult).replace(&format!("command -v {agent}"), &format!("command -v {command}")))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn consult() -> WindowsConsult {
        WindowsConsult {
            node: "/mnt/c/Program Files/nodejs/node.exe".into(),
            bundle: r"C:\Users\me\agterm\mcp\agmux-consult-mcp.bundle.mjs".into(),
            socket: r"\\.\pipe\agterm-team-me".into(),
        }
    }

    #[test]
    fn sh_words_splice_the_tab_id() {
        assert_eq!(sh_word("a'b"), r"'a'\''b'");
        assert_eq!(sh_word("x@AGTERM_TAB_ID@y"), "'x'\"$AGTERM_TAB_ID\"'y'");
    }

    #[test]
    fn claude_wrapper_passes_windows_node_and_wslenv() {
        let script = agent_wrapper("claude", Some(&consult()));
        assert!(script.contains("case \"$1\" in mcp|config|"));
        let exec = &script[script.find("exec \"$real\" '--mcp-config' ").unwrap()..];
        assert!(exec.contains("\"AGMUX_THREAD_ID\":\"'\"$AGTERM_TAB_ID\"'\""));
        assert!(exec.contains("AGTERM_TEAM_SOCK/w:AGMUX_THREAD_ID/w"));
        assert!(exec.contains(r#"C:\\Users\\me\\agterm"#));
        assert!(exec.ends_with("\"$@\"\n"));
    }

    #[test]
    fn without_node_the_wrapper_runs_the_agent_unchanged() {
        assert!(agent_wrapper("codex", None).ends_with("exec \"$real\" \"$@\"\n"));
        let oc = agent_wrapper("opencode", Some(&consult()));
        assert!(oc.contains("[ -z \"$OPENCODE_CONFIG_CONTENT\" ] && OPENCODE_CONFIG_CONTENT="));
    }

    #[test]
    fn writes_every_file() {
        let dir = tempfile::tempdir().unwrap();
        write_all(dir.path(), None).unwrap();
        assert!(dir.path().join("start.sh").exists());
        assert!(dir.path().join("zsh/.zshrc").exists());
        assert!(std::fs::read_to_string(dir.path().join("bin/kilocode")).unwrap().contains("command -v kilocode"));
    }
}
