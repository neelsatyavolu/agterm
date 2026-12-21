//! What agterm adds when an agent starts in one of its tabs: the consult server (always, when
//! Node.js 22+ is there), project memory (native tabs in a git repo) and the instructions, as
//! arguments or an environment variable depending on the agent.

use crate::mcp::{self, Server};
use crate::memory;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// What the launch knows about its tab.
#[derive(Clone, Debug, Default)]
pub struct Context {
    pub tab_id: String,
    pub socket: String,
    /// Node.js 22 or later, as the agent will start it.
    pub node: Option<String>,
    pub consult_bundle: Option<String>,
    pub memory_bundle: Option<String>,
    pub memory: Option<memory::Project>,
    /// Server names the user already configured for this agent.
    pub configured: Vec<String>,
    /// Extra variables the consult server needs (WSLENV when the agent runs in WSL).
    pub consult_env: BTreeMap<String, String>,
    /// The real CLI is a .cmd/.bat file, which can't take arguments with line breaks.
    pub batch: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
}

pub fn servers(ctx: &Context) -> Vec<Server> {
    let Some(node) = &ctx.node else { return Vec::new() };
    let mut out = Vec::new();
    if let (Some(bundle), Some(project)) = (&ctx.memory_bundle, &ctx.memory) {
        if !ctx.configured.iter().any(|n| n == "agmux-memory") {
            out.push(Server {
                name: "agmux-memory".into(),
                command: node.clone(),
                args: vec![bundle.clone()],
                env: project.env(&format!("agterm-{}", ctx.tab_id)),
            });
        }
    }
    if let Some(bundle) = &ctx.consult_bundle {
        if !ctx.configured.iter().any(|n| n == "consult") {
            let mut env = BTreeMap::from([
                ("AGTERM_TEAM_SOCK".to_string(), ctx.socket.clone()),
                ("AGMUX_THREAD_ID".to_string(), ctx.tab_id.clone()),
            ]);
            if let Some(project) = &ctx.memory {
                env.insert("AGMUX_PROJECT_ID".into(), project.id.clone());
            }
            env.extend(ctx.consult_env.clone());
            out.push(Server { name: "consult".into(), command: node.clone(), args: vec![bundle.clone()], env });
        }
    }
    out
}

/// The instructions for the servers given, one line when they must pass through a batch file.
pub fn instructions(servers: &[Server], batch: bool) -> String {
    let mut blocks = Vec::new();
    if servers.iter().any(|s| s.name == "agmux-memory") {
        blocks.push(mcp::MEMORY_INSTRUCTIONS);
    }
    if servers.iter().any(|s| s.name == "consult") {
        blocks.push(mcp::CONSULT_INSTRUCTIONS);
    }
    let text = blocks.join("\n\n");
    if batch { text.split_whitespace().collect::<Vec<_>>().join(" ") } else { text }
}

/// The arguments and variables to start `agent` with, or None to run it unchanged.
pub fn plan(agent: &str, user: &[String], ctx: &Context, instructions_file: impl FnOnce(&str) -> Option<PathBuf>) -> Option<Plan> {
    if !mcp::SUPPORTED.contains(&agent) || !mcp::starts_session(agent, user) {
        return None;
    }
    let servers = servers(ctx);
    if servers.is_empty() {
        return None;
    }
    let text = instructions(&servers, ctx.batch);
    let args = match agent {
        "claude" => mcp::claude_args(user, &servers, &text),
        "codex" => mcp::codex_args(user, &servers, &text),
        "amp" => mcp::amp_args(user, &servers),
        _ => {
            let variable = mcp::inline_config_variable(agent)?;
            let file = instructions_file(&text);
            let config = mcp::opencode_config(&servers, file.as_ref().and_then(|f| f.to_str()))?;
            return Some(Plan { args: user.to_vec(), env: vec![(variable.into(), config)] });
        }
    }?;
    Some(Plan { args, env: Vec::new() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Context {
        Context {
            tab_id: "t1".into(),
            socket: "sock".into(),
            node: Some("node".into()),
            consult_bundle: Some("consult.mjs".into()),
            ..Default::default()
        }
    }

    #[test]
    fn no_node_means_no_servers() {
        let c = Context { node: None, ..ctx() };
        assert_eq!(plan("claude", &[], &c, |_| None), None);
    }

    #[test]
    fn claude_plan_has_consult_and_one_line_instructions_for_batch_files() {
        let c = Context { batch: true, ..ctx() };
        let p = plan("claude", &["-p".into(), "hi".into()], &c, |_| None).unwrap();
        assert!(p.args[1].contains("\"AGMUX_THREAD_ID\":\"t1\""));
        assert!(!p.args[3].contains('\n'));
        assert_eq!(&p.args[4..], ["-p", "hi"]);
    }

    #[test]
    fn opencode_gets_a_variable_and_already_configured_servers_are_skipped() {
        let p = plan("opencode", &[], &ctx(), |_| Some(PathBuf::from("i.md"))).unwrap();
        assert_eq!(p.env[0].0, "OPENCODE_CONFIG_CONTENT");
        let c = Context { configured: vec!["consult".into()], ..ctx() };
        assert_eq!(plan("codex", &[], &c, |_| None), None);
        assert_eq!(plan("gemini", &[], &ctx(), |_| None), None);
    }

    #[test]
    fn memory_server_comes_with_a_repo() {
        let c = Context {
            memory_bundle: Some("memory.mjs".into()),
            memory: Some(memory::Project { id: "agterm-x".into(), repo: "/r".into(), data_dir: "/d/agterm-x".into() }),
            ..ctx()
        };
        let names: Vec<String> = servers(&c).into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["agmux-memory", "consult"]);
        assert!(instructions(&servers(&c), false).starts_with("## Project memory"));
    }
}
