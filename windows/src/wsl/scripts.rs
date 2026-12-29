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
    let mut ctx = Context {
        tab_id: PLACEHOLDERS[0].0.into(),
        socket: server.socket.clone(),
        node: Some(server.node.clone()),
        bundle: Some(server.bundle.clone()),
        memory_env,
        computers: server.computers.clone(),
        ..Default::default()
    };
    if !mcp::SUPPORTED.contains(&agent) {
        return out + "exec \"$real\" \"$@\"\n";
    }
    if agent == "pi" {
        let flags = mcp::PI_RESTRICTED.join("|");
        out += &format!(r#"[ -t 0 ] && [ -t 1 ] || exec "$real" "$@"
for arg do
  case "${{arg%%=*}}" in {flags}) exec "$real" "$@" ;; esac
done
"#);
        let Some(plan) = launch::plan(agent, &[], &ctx, |_| None) else { return out + "exec \"$real\" \"$@\"\n" };
        for (key, value) in plan.env {
            out += &format!("export {key}={}\n", sh_word(&value));
        }
        return out + &format!("exec \"$real\" --extension {} \"$@\"\n", sh_word(&plan.args[1]));
    }
    if agent == "omp" {
        let flags = mcp::OMP_RESTRICTED.join("|");
        out += &format!(r#"[ -t 0 ] && [ -t 1 ] || exec "$real" "$@"
for arg do
  case "${{arg%%=*}}" in {flags}) exec "$real" "$@" ;; esac
done
"#);
    }
    // The agent reads the distro's settings, not Windows'. Choose the launch
    // plan here, once its actual home and working directory are known.
    out += &config_probe(agent, &server.node);
    for (condition, names) in [
        ("if [ \"$legacy\" = 1 ] && [ \"$own\" = 1 ]; then", vec!["agmux-memory", "agterm"]),
        ("elif [ \"$legacy\" = 1 ]; then", vec!["agmux-memory"]),
        ("elif [ \"$own\" = 1 ]; then", vec!["agterm"]),
        ("fi", vec![]),
    ] {
        ctx.configured = names.into_iter().map(String::from).collect();
        out += &format!("{condition}\n{}", start_agent(agent, &ctx));
    }
    out
}

/// Probe just the named settings files. Keep the user's arguments out of the
/// file list and don't require jq or a Linux Node installation.
fn config_probe(agent: &str, node: &str) -> String {
    let (global, local) = mcp::config_files(agent);
    let files = |base: &str, paths: &[&str]| paths.iter().map(|file| format!("\"{base}/{file}\"")).collect::<Vec<_>>().join(" ");
    let home = match agent {
        "codex" => r#""${CODEX_HOME:-$HOME/.codex}/config.toml""#.into(),
        "claude" => String::new(),
        _ => files("$HOME", global),
    };
    let pattern = if agent == "codex" {
        r#"^[[:space:]]*\[mcp_servers\.[\"']?$1[\"']?(\.|\])"#
    } else {
        r#"(^|[,{])[[:space:]]*\"$1\"[[:space:]]*:"#
    };
    let inline = mcp::inline_config_variable(agent).map_or(String::new(), |key| {
        format!("  printf '%s' \"${key}\" | grep -Eq \"$pattern\" && return 0\n")
    });
    // Claude stores every project's local servers in a single file. Only
    // global registrations and the current project's settings apply.
    let claude = if agent == "claude" {
        let read = r#"try {
          const config = JSON.parse(require('fs').readFileSync(0, 'utf8'));
          const cwd = process.argv[1];
          const names = c => Object.keys(c.mcpServers || {});
          const servers = names(config);
          for (const [dir, project] of Object.entries(config.projects || {})) {
            if (cwd === dir || cwd.startsWith(dir + '/')) servers.push(...names(project));
          }
          process.stdout.write(servers.filter(s => ['agterm', 'agmux-memory'].includes(s)).join(' '));
        } catch {}"#;
        format!(r#"file="${{CLAUDE_CONFIG_DIR:-$HOME}}/.claude.json"
if [ -f "$file" ] && grep -Eqs '"(agterm|agmux-memory)"[[:space:]]*:' "$file"; then
  for name in $({} -e {} "$PWD" < "$file"); do
    case "$name" in agterm) own=1 ;; agmux-memory) legacy=1 ;; esac
  done
fi
"#, sh_word(node), sh_word(read))
    } else { String::new() };
    format!(r#"has_server() {{
  pattern="{pattern}"
{inline}  set -- {home}
  dir=$PWD
  while [ -n "$dir" ] && [ "$dir" != / ]; do
    set -- "$@" {local}
    dir=${{dir%/*}}
  done
  for file do
    [ -f "$file" ] && grep -Eqs "$pattern" "$file" && return 0
  done
  return 1
}}
legacy=0; own=0
has_server agmux-memory && legacy=1
has_server agterm && own=1
{claude}"#, local = files("$dir", local))
}

fn start_agent(agent: &str, ctx: &Context) -> String {
    if matches!(agent, "cursor-agent" | "omp") {
        if let Some(files) = launch::plugin_files(agent, ctx) {
            return plugin_start(agent, &files);
        }
    }
    let mut out = String::new();
    if agent == "opencode" {
        // As mcp::opencode_args.
        out += r#"case "$("$real" --version 2>/dev/null)" in
  [2-9].*|[1-9][0-9].*|*v[2-9].*|*v[1-9][0-9].*) alone=--standalone ;; *) alone= ;;
esac
for arg do
  case "$arg" in --server|--server=*|--standalone) alone= ;; esac
done
[ -n "$alone" ] && set -- "$alone" "$@"
"#;
    }
    if let Some(plan) = launch::plan(agent, &[], ctx, |_| None) {
        for (key, value) in &plan.env {
            // Preserve inline settings and unrelated servers. Windows Node
            // reads the user's JSON over stdin, never on its command line.
            let merge = r#"try {
              const config = JSON.parse(require('fs').readFileSync(0, 'utf8'));
              const object = x => x && typeof x === 'object' && !Array.isArray(x);
              if (!object(config) || ('mcp' in config && !object(config.mcp))) process.exit(1);
              config.mcp = {...config.mcp, ...JSON.parse(process.argv[1]).mcp};
              process.stdout.write(JSON.stringify(config));
            } catch { process.exit(1); }"#;
            out += &format!(r#"if [ -z "${key}" ]; then
  export {key}={value}
elif merged=$(printf '%s' "${key}" | {node} -e {merge} {value}); then
  export {key}="$merged"
fi
"#, value = sh_word(value), node = sh_word(ctx.node.as_deref().unwrap()), merge = sh_word(merge));
        }
        let words: Vec<String> = plan.args.iter().map(|a| sh_word(a)).collect();
        if !words.is_empty() {
            out += &format!("exec \"$real\" {} \"$@\"\n", words.join(" "));
            return out;
        }
    }
    out + "exec \"$real\" \"$@\"\n"
}

/// Writes Cursor's or omp's plugin to a folder of this tab's in the distro and starts the agent with
/// it, or without it when it can't be written.
fn plugin_start(agent: &str, files: &[(&str, String)]) -> String {
    let writes: Vec<String> = files.iter().map(|(name, text)| format!("printf '%s' {} > \"$plugin/{name}\"", sh_word(text))).collect();
    let (name, folders, more) = match agent {
        "omp" => ("omp", "\"$plugin/.claude-plugin\"", format!(
            "for arg do\n  case \"$arg\" in --append-system-prompt|--append-system-prompt=*) exec \"$real\" --plugin-dir \"$plugin\" \"$@\" ;; esac\n  done\n  \
             set -- --append-system-prompt \"$plugin/{}\" \"$@\"\n  ", mcp::OMP_INSTRUCTIONS)),
        _ => ("cursor", "\"$plugin/.cursor-plugin\" \"$plugin/rules\"", String::new()),
    };
    format!(
        "plugin=\"${{XDG_CACHE_HOME:-$HOME/.cache}}/agterm/{name}-$AGTERM_TAB_ID\"\n\
         if (umask 077; mkdir -p {folders} &&\n{}); then\n  {more}\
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
    fn pi_uses_linux_extension_path_and_windows_mcp_bundle() {
        let script = agent_wrapper("pi", Some(&server()), false);
        assert!(script.contains("exec \"$real\" --extension '/mnt/c/Users/me/agterm/mcp/pi-extension.mjs' \"$@\""));
        assert!(script.contains("export AGTERM_PI_NODE='/mnt/c/Program Files/nodejs/node.exe'"));
        assert!(script.contains(r"export AGTERM_PI_BUNDLE='C:\Users\me\agterm\mcp\agterm-mcp.bundle.mjs'"));
        assert!(script.contains("AGTERM_TEAM_SOCK/w:AGTERM_TAB_ID/w") && script.contains("export AGTERM_PI_RECORD="));
        assert!(script.contains("--no-tools") && script.contains("--no-extensions") && script.contains("[ -t 0 ] && [ -t 1 ]"));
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
        assert!(oc.contains("[ -z \"$OPENCODE_CONFIG_CONTENT\" ]; then\n  export OPENCODE_CONFIG_CONTENT="));
    }

    #[cfg(unix)]
    fn recorded_launch(home: &Path, server: &WindowsServer, agent: &str, args: &[&str], inline: &str) -> String {
        let bin = home.join("bin");
        let real = home.join("real");
        let cwd = home.join("my repo/sub");
        for folder in [&bin, &real, &cwd] {
            std::fs::create_dir_all(folder).unwrap();
        }
        write_program(&bin.join(agent), agent_wrapper(agent, Some(server), false)).unwrap();
        write_program(&real.join(agent), "#!/bin/sh\nprintf '%s\\n' \"$@\" \"$OPENCODE_CONFIG_CONTENT\"\n".into()).unwrap();
        let out = std::process::Command::new(bin.join(agent)).args(args).current_dir(&cwd)
            .env("PATH", format!("{}:{}:/usr/bin:/bin", bin.display(), real.display())).env("HOME", home)
            .env("CODEX_HOME", home).env_remove("AGTERM_MCP").env_remove("CLAUDE_CONFIG_DIR").env("OPENCODE_CONFIG_CONTENT", inline)
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    #[cfg(unix)]
    #[test]
    fn wsl_respects_claude_project_scope_and_existing_inline_json() {
        use std::process::Command;
        let Ok(node) = Command::new("node").args(["-p", "process.execPath"]).output() else { return };
        let node = String::from_utf8(node.stdout).unwrap().trim().to_owned();
        let server = WindowsServer { node, ..server() };
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        let run = |agent, inline| recorded_launch(&home, &server, agent, &[], inline);
        for project in ["/unrelated", home.to_str().unwrap()] {
            let config = serde_json::json!({"projects":{project:{"mcpServers":{"agmux-memory":{}}}}});
            std::fs::write(home.join(".claude.json"), config.to_string()).unwrap();
            assert_eq!(run("claude", "").contains("retired-memory"), project != "/unrelated");
        }
        let user = r#"{"model":"keep","mcp":{"agmux-memory":{"command":["old"]},"other":{}}}"#;
        let merged: serde_json::Value = serde_json::from_str(&run("opencode", user)).unwrap();
        assert_eq!(merged["model"], "keep");
        assert!(merged["mcp"]["agterm"].is_object() && merged["mcp"]["other"].is_object());
        assert!(merged["mcp"]["agmux-memory"]["command"][1].as_str().unwrap().ends_with("retired-memory.mjs"));
        assert_eq!(run("opencode", "malformed").trim(), "malformed");
    }

    #[cfg(unix)]
    #[test]
    fn wsl_uses_the_distros_config_at_launch_without_changing_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path();
        let run = |agent: &str, args: &[&str]| recorded_launch(home, &server(), agent, args, "");
        assert!(!run("claude", &["hello"]).contains("retired-memory"));
        let path = home.join("my repo/.mcp.json");
        let config = r#"{"mcpServers":{"agmux-memory":{},"agterm":{}}}"#;
        std::fs::write(&path, config).unwrap();
        let args = run("claude", &["hello there"]);
        let json: serde_json::Value = serde_json::from_str(args.lines().nth(1).unwrap()).unwrap();
        let servers = &json["mcpServers"];
        assert_eq!(servers["agmux-memory"]["args"], serde_json::json!([r"C:\Users\me\agterm\mcp\retired-memory.mjs", "agterm-app"]));
        assert!(servers["agterm-app"].is_object() && args.contains("hello there"));
        assert_eq!(std::fs::read_to_string(path).unwrap(), config);
        assert!(!run("claude", &["mcp"]).contains("retired-memory"));
        std::fs::write(home.join("config.toml"), "[mcp_servers.\"agmux-memory\"]\n").unwrap();
        assert!(run("codex", &[]).contains("mcp_servers.agmux-memory="));
        std::fs::write(home.join("my repo/opencode.json"), r#"{"mcp":{"agmux-memory":{}}}"#).unwrap();
        assert!(run("opencode", &[]).contains("retired-memory.mjs"));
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

    /// omp's own wrapper stops without a terminal, so this runs the part after that.
    #[cfg(unix)]
    #[test]
    fn omp_starts_with_a_plugin_and_opencode_with_a_server_of_its_own() {
        let dir = tempfile::tempdir().unwrap();
        let run = |start: &str, version: &str, words: &[&str]| {
            let real = dir.path().join("real");
            write_program(&real, format!("#!/bin/sh\n[ \"$1\" = --version ] && {{ echo {version}; exit; }}\nprintf '%s\\n' \"$@\"\n")).unwrap();
            let script = dir.path().join("start");
            write_program(&script, format!("#!/bin/sh\nreal={}\n{start}", sh_word(real.to_str().unwrap()))).unwrap();
            let out = std::process::Command::new(&script).args(words).env("HOME", dir.path()).env("AGTERM_TAB_ID", "t7").env_remove("XDG_CACHE_HOME").output().unwrap();
            String::from_utf8(out.stdout).unwrap().lines().map(String::from).collect::<Vec<_>>()
        };
        let ctx = Context { tab_id: "t7".into(), node: Some("node".into()), bundle: Some("b.mjs".into()), ..Default::default() };
        let omp = start_agent("omp", &ctx);
        let plugin = dir.path().join(".cache/agterm/omp-t7");
        let (plugin, file) = (plugin.to_str().unwrap(), plugin.join("instructions.md"));
        assert_eq!(run(&omp, "19", &["fix it", "now"]), ["--append-system-prompt", file.to_str().unwrap(), "fix it", "now"].iter().fold(vec!["--plugin-dir", plugin], |mut all, a| { all.push(a); all }));
        assert_eq!(run(&omp, "19", &["--append-system-prompt=x"]), ["--plugin-dir", plugin, "--append-system-prompt=x"]);
        assert!(std::fs::read_to_string(file).unwrap().contains("agterm"));
        let open_code = start_agent("opencode", &ctx);
        assert_eq!(run(&open_code, "'opencode v2.6.7'", &["-c"]), ["--standalone", "-c"]);
        assert_eq!(run(&open_code, "1.19.6", &["-c"]), ["-c"]);
        assert_eq!(run(&open_code, "2.6.7", &["--server=x"]), ["--server=x"]);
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
