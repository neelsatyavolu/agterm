//! Every slash command an agent offers in a folder: its built-ins, then the skills, custom commands
//! and plugin commands it reads from disk. As the Mac app's `SlashCatalog.swift`. Reads files, so
//! call it off the UI thread.

use super::builtins;
use crate::fuzzy;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Command {
    /// Without the slash: `model`, `vercel:workflow`.
    pub name: String,
    pub about: String,
}

/// The command name being typed: what follows a leading `/`, until a space or another slash.
pub fn query(text: &str) -> Option<&str> {
    text.strip_prefix('/').filter(|rest| !rest.contains(|c: char| c.is_whitespace() || c == '/'))
}

/// Commands for `query`, best first: the same name, names that start with it (or whose part after
/// a plugin's `name:` does), then loose matches. All of them for an empty query.
pub fn matches(query: &str, commands: &[Command]) -> Vec<Command> {
    let lower = query.to_lowercase();
    let mut found: Vec<(i32, &Command)> = commands
        .iter()
        .filter_map(|c| {
            let name = c.name.to_lowercase();
            let rank = if lower.is_empty() || name == lower {
                i32::MIN
            } else if name.starts_with(&lower) {
                i32::MIN + 1
            } else if name.rsplit(':').next().is_some_and(|part| part.starts_with(&lower)) {
                i32::MIN + 2
            } else {
                -fuzzy::score(query, &c.name)?
            };
            Some((rank, c))
        })
        .collect();
    found.sort_by_key(|(rank, _)| *rank);
    found.into_iter().map(|(_, c)| c.clone()).collect()
}

/// The commands of `agent` in `cwd` (as Windows opens it). `home` is the home folder the agent runs
/// with, and `open` turns a path the agent wrote into one Windows opens (they differ in WSL).
pub fn list(agent: &str, cwd: &Path, home: &Path, open: &dyn Fn(&str) -> PathBuf) -> Vec<Command> {
    let mut all: Vec<Command> = builtins::list(agent).iter().map(|(n, a)| Command { name: n.to_string(), about: a.to_string() }).collect();
    let above = folders(cwd, home);
    match agent {
        "claude" => {
            all.extend(above.iter().flat_map(|d| skills_and_commands(&d.join(".claude"))));
            all.extend(skills_and_commands(&home.join(".claude")));
            all.extend(plugins(cwd, &home.join(".claude"), open));
        }
        "codex" => all.extend(files(&home.join(".codex").join("prompts"), "prompts:")),
        "pi" => {
            for root in [cwd.join(".pi"), home.join(".pi/agent")] {
                all.extend(files(&root.join("prompts"), ""));
                for mut skill in skills(&root.join("skills")) {
                    skill.name = format!("skill:{}", skill.name);
                    all.push(skill);
                }
            }
        }
        "omp" => {
            for root in [cwd.join(".omp"), home.join(".omp/agent")] {
                all.extend(files(&root.join("commands"), ""));
                all.extend(skills(&root.join("skills")).into_iter().map(|s| Command { name: format!("skill:{}", s.name), ..s }));
            }
        }
        "opencode" => {
            all.extend(above.iter().flat_map(|d| skills_and_commands(&d.join(".opencode"))));
            all.extend(skills_and_commands(&home.join(".config").join("opencode")));
        }
        "grok" => {
            all.extend(above.iter().flat_map(|d| [".grok", ".agents", ".claude"].map(|n| skills_and_commands(&d.join(n)))).flatten());
            all.extend(skills_and_commands(&home.join(".grok")));
            all.extend(skills_and_commands(&home.join(".claude")));
        }
        _ => {}
    }
    let mut seen = HashSet::new();
    all.retain(|c| seen.insert(c.name.clone()));
    all
}

/// The folder and those above it, up to the repo's root, never the home folder itself.
fn folders(cwd: &Path, home: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in cwd.ancestors().take_while(|d| *d != home && d.parent().is_some()) {
        out.push(dir.to_path_buf());
        if dir.join(".git").exists() {
            break;
        }
    }
    out
}

fn skills_and_commands(root: &Path) -> Vec<Command> {
    let mut found = skills(&root.join("skills"));
    found.extend(files(&root.join("commands"), ""));
    found
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| !n.starts_with('.')).collect();
    names.sort();
    names
}

/// `<dir>/<skill>/SKILL.md`, unless it says `user-invocable: false`.
fn skills(dir: &Path) -> Vec<Command> {
    let read = |folder: String| {
        let mut fields = fields(&std::fs::read_to_string(dir.join(&folder).join("SKILL.md")).ok()?);
        if fields.get("user-invocable").is_some_and(|v| v.eq_ignore_ascii_case("false")) {
            return None;
        }
        let name = fields.remove("name").filter(|n| !n.is_empty()).unwrap_or(folder);
        Some(Command { name, about: fields.remove("description").unwrap_or_default() })
    };
    names(dir).into_iter().filter_map(read).collect()
}

/// `<dir>/<name>.md`, and `<dir>/<group>/<name>.md` as `group:name`.
fn files(dir: &Path, prefix: &str) -> Vec<Command> {
    let mut found = Vec::new();
    for name in names(dir) {
        let path = dir.join(&name);
        if path.is_dir() {
            if prefix.is_empty() {
                found.extend(files(&path, &format!("{name}:")));
            }
        } else if let (Some(stem), Ok(text)) = (name.strip_suffix(".md"), std::fs::read_to_string(&path)) {
            let about = fields(&text).remove("description").unwrap_or_else(|| first_line(&text));
            found.push(Command { name: format!("{prefix}{stem}"), about });
        }
    }
    found
}

fn json(path: &Path) -> Option<Value> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

/// Commands and skills of the Claude plugins your settings turn on, as `plugin:command`.
fn plugins(cwd: &Path, claude: &Path, open: &dyn Fn(&str) -> PathBuf) -> Vec<Command> {
    let Some(installed) = json(&claude.join("plugins").join("installed_plugins.json")) else { return Vec::new() };
    let mut enabled: HashMap<String, bool> = HashMap::new();
    for file in [claude.join("settings.json"), cwd.join(".claude").join("settings.json"), cwd.join(".claude").join("settings.local.json")] {
        let settings = json(&file).unwrap_or_default();
        enabled.extend(settings["enabledPlugins"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_bool()?))));
    }
    let applies = |install: &&Value| match install["scope"].as_str() {
        None | Some("user") => true,
        _ => install["projectPath"].as_str().is_some_and(|p| cwd.starts_with(open(p))),
    };
    let mut found = Vec::new();
    for (key, installs) in installed["plugins"].as_object().into_iter().flatten().filter(|(k, _)| enabled.get(*k) == Some(&true)) {
        let Some(path) = installs.as_array().and_then(|i| i.iter().find(applies)).and_then(|i| i["installPath"].as_str()) else { continue };
        let plugin = key.split('@').next().unwrap_or(key);
        found.extend(skills_and_commands(&open(path)).into_iter().map(|c| Command { name: format!("{plugin}:{}", c.name), about: c.about }));
    }
    found
}

/// The frontmatter's `key: value` lines, with `>` and `|` blocks folded onto one line.
fn fields(text: &str) -> HashMap<String, String> {
    let mut fields: HashMap<String, String> = HashMap::new();
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") {
        return fields;
    }
    let mut block: Option<String> = None;
    for line in lines.take_while(|l| l.trim() != "---") {
        if line.starts_with(char::is_whitespace) {
            if let Some(value) = block.as_ref().and_then(|key| fields.get_mut(key)) {
                *value = format!("{value} {}", line.trim()).trim().to_string();
            }
            continue;
        }
        block = None;
        let Some((key, value)) = line.split_once(':') else { continue };
        let (key, mut value) = (key.trim().to_lowercase(), value.trim());
        if [">", "|", ">-", "|-", ""].contains(&value) {
            block = Some(key.clone());
            value = "";
        }
        let quoted = ['"', '\''].iter().find_map(|q| value.strip_prefix(*q)?.strip_suffix(*q));
        fields.insert(key, quoted.unwrap_or(value).to_string());
    }
    fields
}

/// The body's first line with text, without a leading `#`.
fn first_line(text: &str) -> String {
    let body = text.strip_prefix("---").and_then(|rest| rest.split_once("\n---")).map_or(text, |(_, body)| body);
    body.lines().map(|l| l.trim_matches(|c: char| c == '#' || c.is_whitespace())).find(|l| !l.is_empty()).unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn a_command_is_typed_until_its_first_space() {
        assert_eq!(query("/mod"), Some("mod"));
        assert_eq!(query("/"), Some(""));
        assert_eq!(query("/model opus"), None);
        assert_eq!(query("/usr/bin"), None);
        assert_eq!(query("see /model"), None);
    }

    #[test]
    fn reads_skills_commands_and_enabled_plugins() {
        let dir = tempfile::tempdir().unwrap();
        let (home, repo) = (dir.path().join("home"), dir.path().join("home/repo"));
        write(repo.join(".git/HEAD"), "");
        write(repo.join(".claude/skills/ship/SKILL.md"), "---\nname: ship\ndescription: >\n  Commit\n  and push\n---\n");
        write(repo.join(".claude/skills/quiet/SKILL.md"), "---\nuser-invocable: false\n---\n");
        write(home.join(".claude/commands/git/undo.md"), "# Undo the last commit\n");
        write(home.join(".claude/commands/model.md"), "Mine");
        let plugin = dir.path().join("plugin");
        write(plugin.join("commands/deploy.md"), "---\ndescription: \"Deploy it\"\n---\n");
        write(home.join(".claude/plugins/installed_plugins.json"), &serde_json::json!({"plugins": {
            "vercel@m": [{"scope": "user", "installPath": plugin}], "off@m": [{"scope": "user", "installPath": plugin}]}}).to_string());
        write(home.join(".claude/settings.json"), r#"{"enabledPlugins": {"vercel@m": true, "off@m": false}}"#);
        let all = list("claude", &repo.join("src"), &home, &|p| PathBuf::from(p));
        let about = |name: &str| all.iter().find(|c| c.name == name).map(|c| c.about.clone());
        assert_eq!(about("ship").as_deref(), Some("Commit and push"));
        assert_eq!(about("git:undo").as_deref(), Some("Undo the last commit"));
        assert_eq!(about("vercel:deploy").as_deref(), Some("Deploy it"));
        assert_eq!(about("model").as_deref(), Some("Set the AI model for Claude Code"), "a built-in wins");
        assert!(about("quiet").is_none() && about("off:deploy").is_none());
    }

    #[test]
    fn the_same_name_comes_first() {
        let commands: Vec<Command> = ["compact-mode", "compact", "x:compare", "clear"].iter().map(|n| Command { name: n.to_string(), about: String::new() }).collect();
        let names = |q: &str| matches(q, &commands).into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(names("compact")[0], "compact");
        assert_eq!(names("comp"), ["compact-mode", "compact", "x:compare"]);
        assert_eq!(names("").len(), 4);
        assert!(names("zz").is_empty());
    }
}
