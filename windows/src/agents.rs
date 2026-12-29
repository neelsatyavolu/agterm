//! The coding-agent CLIs agterm recognises in a tab, from `Sources/AgTermCore/AgentKind.swift`
//! and `AgentCatalog` (AgentDiff.swift), with Windows program names (`claude.exe`, npm's
//! `node …\@openai\codex\bin\codex.js`, Codex's `codex-x86_64-pc-windows-msvc.exe`).

pub struct AgentKind {
    pub id: &'static str,
    pub title: &'static str,
    pub commands: &'static [&'static str],
}

const fn a(id: &'static str, title: &'static str, commands: &'static [&'static str]) -> AgentKind {
    AgentKind { id, title, commands }
}

pub const ALL: &[AgentKind] = &[
    a("claude", "Claude Code", &["claude"]),
    a("codex", "Codex", &["codex"]),
    a("grok", "Grok", &["grok"]),
    a("agl", "agl", &["agl"]),
    a("gemini", "Gemini CLI", &["gemini"]),
    a("agy", "Antigravity", &["agy"]),
    a("cursor-agent", "Cursor Agent", &["cursor-agent"]),
    a("opencode", "OpenCode", &["opencode"]),
    a("kimi", "Kimi Code", &["kimi"]),
    a("aider", "Aider", &["aider"]),
    a("amp", "Amp", &["amp"]),
    a("qwen", "Qwen Code", &["qwen"]),
    a("crush", "Crush", &["crush"]),
    a("copilot", "GitHub Copilot CLI", &["copilot"]),
    a("droid", "Factory Droid", &["droid"]),
    a("kilo", "Kilo Code", &["kilo", "kilocode"]),
    a("cline", "Cline", &["cline"]),
    a("goose", "Goose", &["goose"]),
    a("auggie", "Auggie", &["auggie"]),
    a("qodo", "Qodo", &["qodo"]),
    a("kiro", "Kiro CLI", &["kiro-cli"]),
    a("continue", "Continue", &["cn"]),
    a("pi", "Pi", &["pi"]),
    a("omp", "Oh My Pi", &["omp"]),
];

pub fn named(id: &str) -> Option<&'static AgentKind> {
    ALL.iter().find(|k| k.id == id)
}

/// The agents on PATH outside `skip` (agterm's own wrappers). With WSL there, also the two most
/// people run: what a distro has installed isn't known without starting it.
pub fn installed(skip: &std::path::Path, wsl: bool) -> Vec<&'static AgentKind> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<_> = std::env::split_paths(&path).filter(|d| d != skip).collect();
    let extensions: &[&str] = if cfg!(windows) { &[".exe", ".cmd"] } else { &[""] };
    let found = |k: &AgentKind| folders.iter().any(|d| extensions.iter().any(|e| d.join(format!("{}{e}", k.commands[0])).is_file()));
    ALL.iter().filter(|k| found(k) || (wsl && matches!(k.id, "claude" | "codex"))).collect()
}

/// Package folder names some agents install under when run by node or python.
const PACKAGES: &[(&str, &str)] =
    &[("claude-code", "claude"), ("gemini-cli", "gemini"), ("qwen-code", "qwen"), ("kilocode", "kilo"), ("pi-coding-agent", "pi")];
const INTERPRETERS: &[&str] = &["node", "bun", "deno", "python", "python3", "uv", "uvx", "py"];

/// A path's last component without `.exe`/`.cmd`/`.js`…, lowercased: `C:\x\Claude.EXE` → `claude`.
pub fn program_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path).to_ascii_lowercase();
    for ext in [".exe", ".cmd", ".bat", ".ps1", ".mjs", ".cjs", ".js"] {
        if let Some(stem) = name.strip_suffix(ext) {
            return stem.to_string();
        }
    }
    name
}

fn by_name(name: &str) -> Option<&'static str> {
    if let Some(kind) = ALL.iter().find(|k| k.commands.contains(&name)) {
        return Some(kind.id);
    }
    if let Some((_, id)) = PACKAGES.iter().find(|(p, _)| *p == name) {
        return Some(id);
    }
    // Codex's native binary: codex-x86_64-pc-windows-msvc, codex-aarch64-apple-darwin, …
    if name.starts_with("codex-x86_64") || name.starts_with("codex-aarch64") {
        return Some("codex");
    }
    None
}

/// The agent's short name for a process's argv, or None for anything else.
pub fn agent_for_argv(argv: &[String]) -> Option<&'static str> {
    let first = argv.first()?;
    // omp's helpers run in a folder of their own.
    if argv.iter().any(|a| a.starts_with("__omp_")) {
        return None;
    }
    let program = program_stem(first);
    if let Some(id) = by_name(&program) {
        return Some(id);
    }
    if !(INTERPRETERS.contains(&program.as_str()) || program.starts_with("python")) {
        return None;
    }
    // node …\node_modules\@anthropic-ai\claude-code\cli.js, python …\Scripts\aider
    let script = argv[1..].iter().find(|a| !a.starts_with('-'))?;
    // omp's package has Pi's name: …\node_modules\@oh-my-pi\pi-coding-agent\…
    if script.split(['/', '\\']).any(|part| part == "@oh-my-pi") {
        return Some("omp");
    }
    let parts: Vec<&str> = script.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    for (i, part) in parts.iter().enumerate().rev() {
        let lower = part.to_ascii_lowercase();
        let name = if i == parts.len() - 1 { program_stem(&lower) } else { lower };
        if let Some(id) = by_name(&name) {
            return Some(id);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argv(parts: &[&str]) -> Vec<String> {
        parts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn recognises_pi_from_its_npm_package() {
        assert_eq!(agent_for_argv(&argv(&["node", r"C:\npm\node_modules\@mariozechner\pi-coding-agent\dist\cli.js"])), Some("pi"));
        assert_eq!(agent_for_argv(&argv(&["node", "/usr/lib/node_modules/@earendil-works/pi-coding-agent/dist/cli.js"])), Some("pi"));
        assert_eq!(agent_for_argv(&argv(&["bun", r"C:\bun\node_modules\@oh-my-pi\pi-coding-agent\dist\cli.js"])), Some("omp"));
        assert_eq!(agent_for_argv(&argv(&["omp.exe"])), Some("omp"));
        assert_eq!(agent_for_argv(&argv(&["omp.exe", "__omp_worker_daemon"])), None);
    }

    #[test]
    fn recognises_windows_programs() {
        assert_eq!(agent_for_argv(&argv(&["C:\\Users\\me\\.local\\bin\\claude.exe"])), Some("claude"));
        assert_eq!(agent_for_argv(&argv(&["Codex.EXE", "resume"])), Some("codex"));
        assert_eq!(
            agent_for_argv(&argv(&["C:\\npm\\node_modules\\@openai\\codex\\vendor\\codex-x86_64-pc-windows-msvc.exe"])),
            Some("codex")
        );
        assert_eq!(agent_for_argv(&argv(&["kiro-cli"])), Some("kiro"));
        assert_eq!(agent_for_argv(&argv(&["cn"])), Some("continue"));
    }

    #[test]
    fn recognises_scripts_run_by_interpreters() {
        let node = argv(&["C:\\Program Files\\nodejs\\node.exe", "C:\\npm\\node_modules\\@anthropic-ai\\claude-code\\cli.js"]);
        assert_eq!(agent_for_argv(&node), Some("claude"));
        let gemini = argv(&["node", "--no-warnings", "/usr/lib/node_modules/@google/gemini-cli/dist/index.js"]);
        assert_eq!(agent_for_argv(&gemini), Some("gemini"));
        assert_eq!(agent_for_argv(&argv(&["python3", "/home/me/.local/bin/aider"])), Some("aider"));
        assert_eq!(agent_for_argv(&argv(&["node", "server.js"])), None);
    }

    #[test]
    fn ignores_shells_and_other_programs() {
        assert_eq!(agent_for_argv(&argv(&["pwsh.exe", "-NoLogo"])), None);
        assert_eq!(agent_for_argv(&argv(&["cmd.exe"])), None);
        assert_eq!(agent_for_argv(&[]), None);
    }
}
