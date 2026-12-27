//! The chat's model and effort menu: what each agent offers and the slash command that switches,
//! as the Mac app's `AgentControls.swift`. Codex's `/model` takes no argument, so there the menu
//! opens Codex's own picker.

use serde_json::Value;
use std::path::Path;

/// A row of the menu: what it says and what it types.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    pub title: String,
    pub command: String,
}

fn choice(title: &str, command: String) -> Choice {
    Choice { title: title.into(), command }
}

/// `home`: the folder Grok keeps `.grok` in.
pub fn models(agent: &str, home: &Path) -> Vec<Choice> {
    let mut list: Vec<Choice> = match agent {
        "claude" => ["Fable", "Opus", "Sonnet", "Haiku"].iter().map(|m| choice(m, format!("/model {}", m.to_lowercase()))).collect(),
        "grok" => std::fs::read(home.join(".grok").join("models_cache.json")).map(|data| grok_models(&data)).unwrap_or_default(),
        _ => Vec::new(),
    };
    let more = if list.is_empty() { "Choose in" } else { "More in" };
    let title = crate::agents::ALL.iter().find(|k| k.id == agent).map_or(agent, |k| k.title);
    list.push(choice(&format!("{more} {title}…"), "/model".into()));
    list
}

pub fn efforts(agent: &str) -> Vec<Choice> {
    let levels: &[&str] = match agent {
        "claude" => &["low", "medium", "high", "xhigh", "max"],
        "grok" => &["low", "medium", "high", "xhigh"],
        _ => &[],
    };
    levels.iter().map(|l| choice(l, format!("/effort {l}"))).collect()
}

/// `{"models": {id: {"info": {"name": …}}}}`, the table sometimes stored as a JSON string. Newest names first.
fn grok_models(cache: &[u8]) -> Vec<Choice> {
    let Ok(root) = serde_json::from_slice::<Value>(cache) else { return Vec::new() };
    let table = match &root["models"] {
        Value::String(text) => serde_json::from_str(text).unwrap_or_default(),
        other => other.clone(),
    };
    // The id is typed into the agent: only plain ones.
    let plain = |id: &str| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || "-._:/".contains(c));
    let mut list: Vec<Choice> = table.as_object().into_iter().flatten().filter(|(id, _)| plain(id))
        .map(|(id, v)| choice(v["info"]["name"].as_str().unwrap_or(id), format!("/model {id}"))).collect();
    list.sort_by(|a, b| b.title.cmp(&a.title));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_agent_gets_its_own_commands() {
        let none = Path::new("/nowhere");
        let claude = models("claude", none);
        assert_eq!((claude[1].title.as_str(), claude[1].command.as_str()), ("Opus", "/model opus"));
        assert_eq!(claude.last().unwrap(), &choice("More in Claude Code…", "/model".into()));
        assert_eq!(models("codex", none).len(), 1);
        assert_eq!(efforts("claude").last().unwrap().command, "/effort max");
        assert!(efforts("codex").is_empty());
    }

    #[test]
    fn reads_groks_list_either_way() {
        let table = r#"{"grok-4":{"info":{"name":"Grok 4"}},"grok-5":{"info":{"name":"Grok 5"}},"bad id\n":{}}"#;
        let wanted = vec![choice("Grok 5", "/model grok-5".into()), choice("Grok 4", "/model grok-4".into())];
        assert_eq!(grok_models(format!(r#"{{"models":{table}}}"#).as_bytes()), wanted);
        assert_eq!(grok_models(serde_json::json!({"models": table}).to_string().as_bytes()), wanted);
    }
}
