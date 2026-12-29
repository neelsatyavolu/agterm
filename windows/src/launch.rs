//! What agterm adds when an agent starts in one of its tabs: its MCP server (when Node.js 22+ is
//! there), with project memory in a git repo, and the instructions, as arguments or an environment
//! variable depending on the agent.

use crate::agterm_mcp::{self, Saved};
use crate::mcp::{self, Server};
use crate::{digest, memory};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What the launch knows about its tab.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub tab_id: String,
    pub socket: String,
    /// Node.js 22 or later, as the agent will start it.
    pub node: Option<String>,
    pub bundle: Option<String>,
    pub memory: Option<memory::Project>,
    /// Project memory the server finds by itself (WSL, where the repo is only known when the agent starts).
    pub memory_env: BTreeMap<String, String>,
    /// Server names the user already configured for this agent.
    pub configured: Vec<String>,
    /// Paired computers `agterm-remote` reaches: name, and whether it's a Windows PC.
    pub computers: Vec<(String, bool)>,
    /// The real CLI is a .cmd/.bat file, which can't take arguments with line breaks.
    pub batch: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

pub fn server(ctx: &Context) -> Option<Server> {
    let (node, bundle) = (ctx.node.as_ref()?, ctx.bundle.as_ref()?);
    let mut env = BTreeMap::from([("AGTERM_TEAM_SOCK".to_string(), ctx.socket.clone()), ("AGTERM_TAB_ID".to_string(), ctx.tab_id.clone())]);
    if let Some(project) = &ctx.memory {
        env.extend(project.env(&format!("agterm-{}", ctx.tab_id)));
    }
    env.extend(ctx.memory_env.clone());
    if !ctx.computers.is_empty() {
        env.insert("AGTERM_COMPUTERS".into(), "1".into());
    }
    Some(Server { name: agterm_mcp::server_name(&ctx.configured).into(), command: node.clone(), args: vec![bundle.clone()], env })
}

/// The instructions, one line when they must pass through a batch file (which also has no room
/// for what's saved in memory).
fn instructions(server: &Server, ctx: &Context) -> String {
    let memory = match &ctx.memory {
        Some(project) if !ctx.batch => Some(Saved::Digest(digest::render(&project.data_dir))),
        Some(_) => Some(Saved::Unread),
        None => (!ctx.memory_env.is_empty()).then_some(Saved::Unread),
    };
    let mut text = agterm_mcp::instructions(&server.name, memory.as_ref(), &ctx.configured);
    text += &agterm_mcp::computers(&ctx.computers);
    if ctx.batch { text.split_whitespace().collect::<Vec<_>>().join(" ") } else { text }
}

/// The arguments and variables to start `agent` with, or None to run it unchanged.
pub fn plan(agent: &str, user: &[String], ctx: &Context, instructions_file: impl FnOnce(&str) -> Option<PathBuf>) -> Option<Plan> {
    if !mcp::SUPPORTED.contains(&agent) || !mcp::starts_session(agent, user) {
        return None;
    }
    let server = server(ctx)?;
    let text = instructions(&server, ctx);
    let bundle = ctx.bundle.as_ref()?;
    let start = bundle.rfind(['/', '\\']).map_or(0, |i| i + 1);
    if agent == "pi" {
        let mut extension = format!("{}pi-extension.mjs", &bundle[..start]);
        let record = if ctx.memory_env.contains_key("WSLENV") {
            // Pi is Linux-native, but the server runs on Windows to reach the app's named pipe.
            extension = crate::paths::to_wsl_path(std::path::Path::new(&extension))?;
            "@AGTERM_WSL_HOME@/.cache/agterm/pi-@AGTERM_TAB_ID@.json".into()
        } else {
            crate::paths::pi_record(&ctx.tab_id, None).to_string_lossy().into_owned()
        };
        if user.contains(&extension) {
            return None;
        }
        let mut env = server.env;
        env.insert("AGTERM_PI_NODE".into(), server.command);
        env.insert("AGTERM_PI_BUNDLE".into(), bundle.clone());
        env.insert("AGTERM_PI_NAME".into(), server.name);
        env.insert("AGTERM_PI_INSTRUCTIONS".into(), text);
        env.insert("AGTERM_PI_RECORD".into(), record);
        return Some(Plan { args: [vec!["--extension".into(), extension], user.to_vec()].concat(), env: env.into_iter().collect() });
    }
    let mut servers = vec![server];
    // The CLI merges servers by name. Cursor prefixes plugin names, so an
    // extra entry there would add a second server instead of replacing one.
    if !matches!(agent, "cursor-agent" | "omp") && ctx.configured.iter().any(|name| name == agterm_mcp::RETIRED_MEMORY) {
        servers.push(Server {
            name: agterm_mcp::RETIRED_MEMORY.into(),
            command: servers[0].command.clone(),
            args: vec![format!("{}retired-memory.mjs", &bundle[..start]), servers[0].name.clone()],
            env: BTreeMap::new(),
        });
    }
    let args = match agent {
        "claude" => mcp::claude_args(user, &servers, &text),
        "codex" => mcp::codex_args(user, &servers, &text),
        "amp" => mcp::amp_args(user, &servers),
        "cursor-agent" => mcp::cursor_args(user, &servers, &text, &instructions_file(&text)?.with_extension("cursor")),
        "omp" => mcp::omp_args(user, &servers, &text, &instructions_file(&text)?.with_extension("omp")),
        _ => {
            let variable = mcp::inline_config_variable(agent)?;
            let file = instructions_file(&text);
            let config = mcp::opencode_config(&servers, file.as_ref().and_then(|f| f.to_str()))?;
            return Some(Plan { args: user.to_vec(), env: vec![(variable.into(), config)] });
        }
    }?;
    Some(Plan { args, env: Vec::new() })
}

/// Cursor's or omp's plugin for a WSL wrapper, which writes the files itself when it starts.
pub fn plugin_files(agent: &str, ctx: &Context) -> Option<[(&'static str, String); 3]> {
    let server = server(ctx)?;
    let text = instructions(&server, ctx);
    Some(if agent == "omp" { mcp::omp_files(&[server], &text) } else { mcp::cursor_files(&[server], &text) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context { tab_id: "t1".into(), socket: "sock".into(), node: Some("node".into()), bundle: Some("agterm.mjs".into()), ..Default::default() }
    }

    #[test]
    fn no_node_means_no_server() {
        let c = Context { node: None, ..ctx() };
        assert_eq!(plan("claude", &[], &c, |_| None), None);
    }

    #[test]
    fn pi_loads_the_extension_only_in_interactive_unrestricted_sessions() {
        let c = Context { bundle: Some(r"C:\Program Files\agterm\mcp\agterm-mcp.bundle.mjs".into()), ..ctx() };
        let p = plan("pi", &["review this".into()], &c, |_| None).unwrap();
        assert_eq!(p.args, ["--extension", r"C:\Program Files\agterm\mcp\pi-extension.mjs", "review this"]);
        let env: BTreeMap<_, _> = p.env.into_iter().collect();
        assert_eq!(env["AGTERM_PI_NODE"], "node");
        assert_eq!(env["AGTERM_PI_BUNDLE"], c.bundle.as_deref().unwrap());
        assert_eq!(env["AGTERM_PI_NAME"], "agterm");
        assert_eq!(env["AGTERM_TEAM_SOCK"], "sock");
        assert!(env["AGTERM_PI_INSTRUCTIONS"].contains("agterm_status"));
        for flag in ["-ne", "--no-extensions", "-nt", "--no-tools", "-t", "--tools=read", "--print", "-p", "--mode", "--export", "--list-models"] {
            assert_eq!(plan("pi", &["--continue".into(), flag.into()], &c, |_| None), None, "{flag}");
        }
        for action in ["install", "uninstall"] {
            assert_eq!(plan("pi", &[action.into(), "npm:fixture".into()], &c, |_| None), None);
        }
    }

    #[test]
    fn only_a_configured_old_memory_server_is_shadowed_for_the_run() {
        let bundle = r"C:\Program Files\agterm\mcp\agterm-mcp.bundle.mjs";
        let mut c = Context { bundle: Some(bundle.into()), ..ctx() };
        let config = |agent, c: &Context| {
            let p = plan(agent, &[], c, |_| None).unwrap();
            p.args.join(" ") + &p.env.into_iter().map(|(_, value)| value).collect::<String>()
        };
        for agent in ["claude", "codex", "amp", "opencode", "kilo"] {
            assert!(!config(agent, &c).contains("agmux-memory"));
        }
        c.configured = vec!["agterm".into(), "agmux-memory".into(), "consult".into()];
        for agent in ["claude", "codex", "amp", "opencode", "kilo"] {
            let text = config(agent, &c);
            assert!(text.contains("agmux-memory") && text.contains(r#"C:\\Program Files\\agterm\\mcp\\retired-memory.mjs"#), "{agent}");
            assert!(text.contains("agterm-app") && text.contains("agterm-mcp.bundle.mjs"));
        }
        let plugin = plugin_files("cursor-agent", &c).unwrap();
        assert!(plugin[1].1.contains("agterm-app") && !plugin[1].1.contains("agmux-memory"));
    }

    #[test]
    fn claude_plan_has_one_server_and_one_line_instructions_for_batch_files() {
        let c = Context { batch: true, memory: Some(project("/d/agterm-x")), ..ctx() };
        let p = plan("claude", &["-p".into(), "hi".into()], &c, |_| None).unwrap();
        assert!(p.args[1].contains("\"AGTERM_TAB_ID\":\"t1\""));
        assert!(!p.args[3].contains('\n'));
        assert_eq!(&p.args[4..], ["-p", "hi"]);
        // cmd.exe takes 8,191 characters at most, quotes doubled.
        assert!(p.args.iter().map(|a| a.len() + a.matches('"').count() + 3).sum::<usize>() < 7_500);
    }

    #[test]
    fn paired_computers_turn_the_tools_on() {
        let p = plan("claude", &[], &ctx(), |_| None).unwrap();
        assert!(!p.args.concat().contains("AGTERM_COMPUTERS") && !p.args.concat().contains("run_on_computer"));
        let c = Context { computers: vec![("Studio".into(), false), ("Tower".into(), true)], ..ctx() };
        let text = plan("claude", &[], &c, |_| None).unwrap().args.concat();
        assert!(text.contains(r#""AGTERM_COMPUTERS":"1""#) && text.contains("\"Studio\" (Mac), \"Tower\" (Windows PC)"));
    }

    #[test]
    fn opencode_gets_a_variable_and_the_users_own_agterm_server_stays() {
        let p = plan("opencode", &[], &ctx(), |_| Some(PathBuf::from("i.md"))).unwrap();
        assert_eq!(p.env[0].0, "OPENCODE_CONFIG_CONTENT");
        let c = Context { configured: vec!["agterm".into()], ..ctx() };
        assert!(plan("codex", &[], &c, |_| None).unwrap().args[1].starts_with("mcp_servers.agterm-app="));
        assert_eq!(plan("gemini", &[], &ctx(), |_| None), None);
    }

    #[test]
    fn cursor_gets_a_plugin_folder() {
        let dir = tempfile::tempdir().unwrap();
        let p = plan("cursor-agent", &["hi".into()], &ctx(), |_| Some(dir.path().join("t1.md"))).unwrap();
        assert_eq!((p.args[0].as_str(), p.args[2].as_str()), ("--plugin-dir", "hi"));
        let read = |name: &str| std::fs::read_to_string(PathBuf::from(&p.args[1]).join(name)).unwrap();
        assert!(read("mcp.json").contains(r#""AGTERM_TAB_ID":"t1""#) && read("rules/agterm.mdc").starts_with("---\n") && read(".cursor-plugin/plugin.json").contains("agterm"));
        assert_eq!(plan("cursor-agent", &["login".into()], &ctx(), |_| None), None);
    }

    fn project(dir: &str) -> memory::Project {
        memory::Project { id: "agterm-x".into(), repo: "/r".into(), data_dir: dir.into() }
    }

    #[test]
    fn memory_comes_with_a_repo_and_shows_what_is_saved() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("memory.json"), r#"{"entries":[{"kind":"fact","title":"Ports"}]}"#).unwrap();
        let c = Context { memory: Some(project(dir.path().to_str().unwrap())), ..ctx() };
        assert_eq!(server(&c).unwrap().env["AGMUX_SESSION_ID"], "agterm-t1");
        let p = plan("claude", &[], &c, |_| None).unwrap();
        assert!(p.args[3].contains("- [fact] Ports"));
    }
}
