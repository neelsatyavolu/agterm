//! The calls behind agterm's own MCP tools (docs/agterm-mcp.md): this app and the caller's tab,
//! opening, reading, typing into and closing tabs, and notifications. As on the Mac
//! (`TeamSessions+Tabs.swift`), an agent reads any tab but only types into and closes tabs opened
//! from its own tab, so it can't answer another agent's permission prompts.

use crate::handlers::{caller, Handlers};
use crate::hub::{TabInfo, UiRequest};
use crate::{agents, agterm_mcp, mcp, paths, teams, wire};
use serde_json::{json, Map, Value};
use std::path::Path;
use std::time::Duration;

type Params = Map<String, Value>;

fn text<'a>(p: &'a Params, key: &str) -> Option<&'a str> {
    p.get(key).and_then(Value::as_str).filter(|s| !s.trim().is_empty())
}

impl Handlers {
    /// Answers the app calls; None for any other method.
    pub fn serve_tabs(&self, method: &str, p: &Params) -> Option<Result<Value, String>> {
        Some(match method {
            "app.status" => Ok(self.app_status(p)),
            "tabs.list" => Ok(json!({"tabs": self.hub.tabs().iter().map(|t| self.describe(t)).collect::<Vec<_>>()})),
            "tabs.open" => self.open_tab(p),
            "tabs.read" => self.read_tab(p),
            "tabs.type" => self.type_in_tab(p),
            "tabs.close" => self.close_tab(p),
            "usage.get" => Ok(self.usage()),
            "user.notify" => self.notify(p),
            _ => return None,
        })
    }

    fn app_status(&self, p: &Params) -> Value {
        let mut status = json!({
            "app": "agterm", "system": if cfg!(windows) { "Windows" } else { "development" },
            "computer": teams::account::computer_name(), "version": crate::VERSION, "features": ["tabs", "notify", "usage"],
            "signed_in_to_teams": self.machines.as_ref().is_some_and(|m| m.signed_in()),
        });
        if let Some(tab) = caller(&self.hub, p) {
            status["tab"] = self.describe(&tab);
        }
        status
    }

    fn usage(&self) -> Value {
        let tabs = self.hub.tabs();
        let used: Vec<_> = tabs.iter().filter_map(|t| Some((t, t.agent.as_ref()?, t.usage.as_ref()?))).collect();
        let rows: Vec<Value> = used.iter().map(|(tab, agent, usage)| {
            let mut row = json!({"tab_id": tab.tab_id, "agent": agent, "title": tab.title, "tokens": usage.tokens, "cost_usd": (usage.cost * 100.0).round() / 100.0});
            if let Some(model) = &usage.model {
                row["model"] = json!(model);
            }
            if usage.partial {
                row["cost_is_partial"] = json!(true);
            }
            row
        }).collect();
        // Every Codex tab reports the same account's limits: the newest reading counts.
        let limits = used.iter().filter_map(|(_, _, u)| u.limits.as_ref()).max_by_key(|l| l["checked_at"].as_str().map(String::from));
        json!({"tabs": rows, "limits": limits.into_iter().collect::<Vec<_>>()})
    }

    fn describe(&self, tab: &TabInfo) -> Value {
        let mut row = json!({"tab_id": tab.tab_id, "title": tab.title, "cwd": tab.cwd, "shell": tab.shell});
        if let Some(agent) = &tab.agent {
            row["agent"] = json!(agent);
            row["status"] = json!(tab.status.unwrap_or(wire::Status::Idle).wire());
        }
        if let Some(branch) = &tab.branch {
            row["branch"] = json!(branch);
        }
        if self.hub.opener(&tab.tab_id).is_some() {
            row["opened_by_agent"] = json!(true);
        }
        row
    }

    fn find(&self, p: &Params) -> Result<TabInfo, String> {
        let id = p.get("tab_id").and_then(Value::as_str).unwrap_or("");
        self.hub.tab(id).ok_or_else(|| format!("No tab {id} on this PC; read_tab without tab_id lists them."))
    }

    /// The tab, if the caller's tab opened it.
    fn find_own(&self, p: &Params) -> Result<TabInfo, String> {
        let tab = self.find(p)?;
        match caller(&self.hub, p) {
            Some(me) if self.hub.opener(&tab.tab_id).as_deref() == Some(me.tab_id.as_str()) => Ok(tab),
            _ => Err("You didn't open that tab. For another agent's tab use send_message.".into()),
        }
    }

    fn open_tab(&self, p: &Params) -> Result<Value, String> {
        let me = caller(&self.hub, p).ok_or("agterm can't tell which tab you run in, so it can't open one for you.")?;
        let open = self.hub.opened_count();
        if open >= agterm_mcp::MAX_OPENED_TABS {
            return Err(format!("Agents already have {open} tabs open; close some with close_tab first."));
        }
        let wsl = me.wsl_distro.is_some();
        let cwd = text(p, "cwd").map(String::from).unwrap_or_else(|| me.cwd.clone());
        let ok = if wsl { cwd.starts_with('/') } else { Path::new(&cwd).is_dir() };
        if !ok {
            return Err(format!("{cwd} isn't a folder {}.", if wsl { "in your WSL distro" } else { "on this PC" }));
        }
        let command = match text(p, "agent") {
            Some(name) => Some(agent_line(name, text(p, "prompt"), wsl)?),
            None => text(p, "command").map(String::from),
        };
        let request = UiRequest::Open {
            like: me.tab_id.clone(),
            cwd: cwd.clone(),
            command,
            title: text(p, "title").map(|t| t.trim().to_string()),
            focus: p.get("focus") == Some(&json!(true)),
        };
        let id = self.hub.ask_ui(request)?;
        self.hub.set_opener(&id, &me.tab_id);
        Ok(json!({"tab_id": id, "cwd": cwd}))
    }

    fn read_tab(&self, p: &Params) -> Result<Value, String> {
        let tab = self.find(p)?;
        let lines = p.get("lines").and_then(Value::as_u64).unwrap_or(100).clamp(1, agterm_mcp::MAX_READ_LINES as u64) as usize;
        let mut row = self.describe(&tab);
        row["text"] = json!(self.hub.read(&tab.tab_id, lines).ok_or("That tab just closed.")?);
        Ok(row)
    }

    fn type_in_tab(&self, p: &Params) -> Result<Value, String> {
        let tab = self.find_own(p)?;
        if let Some(name) = text(p, "key") {
            let key = agterm_mcp::key(name).ok_or_else(|| format!("Unknown key {name}."))?;
            self.hub.type_bytes(&tab.tab_id, key.to_vec())?;
        } else if let Some(t) = p.get("text").and_then(Value::as_str).filter(|t| !t.is_empty()) {
            let enter = p.get("enter") != Some(&json!(false));
            let typed = if enter && tab.agent.is_some() { crate::hub::closing_list(t) } else { t.to_string() };
            self.hub.paste(&tab.tab_id, &typed)?;
            if enter {
                // Apart from the text, so an agent takes it as Enter rather than part of the paste.
                std::thread::sleep(Duration::from_millis(300));
                self.hub.type_bytes(&tab.tab_id, b"\r".to_vec())?;
            }
        } else {
            return Err("Nothing to type.".into());
        }
        Ok(json!({"ok": true}))
    }

    fn close_tab(&self, p: &Params) -> Result<Value, String> {
        let tab = self.find_own(p)?;
        self.hub.ask_ui(UiRequest::Close { tab_id: tab.tab_id })?;
        Ok(json!({"ok": true}))
    }

    fn notify(&self, p: &Params) -> Result<Value, String> {
        let me = caller(&self.hub, p).ok_or("agterm can't tell which tab you run in.")?;
        let message: String = text(p, "message").ok_or("The message is empty.")?.trim().chars().take(300).collect();
        let title = text(p, "title").map(String::from).unwrap_or_else(|| me.title.clone());
        self.hub.ask_ui(UiRequest::Notify { tab_id: me.tab_id, title, message })?;
        Ok(json!({"ok": true}))
    }
}

/// The line that starts the agent called `name`, with its first prompt.
pub fn agent_line(name: &str, prompt: Option<&str>, wsl: bool) -> Result<String, String> {
    let kind = agents::ALL.iter().find(|k| k.id == name || k.commands.contains(&name)).ok_or_else(|| {
        format!("agterm doesn't know the agent {name}. It knows {}.", agents::ALL.iter().map(|k| k.id).collect::<Vec<_>>().join(", "))
    })?;
    let file = match prompt {
        Some(text) => {
            let dir = paths::data_dir().join("mcp").join("prompts");
            Some(agterm_mcp::save_prompt(&dir, text).map_err(|e| format!("Couldn't save the prompt: {e}"))?)
        }
        None => None,
    };
    agterm_mcp::start_line(kind.id, kind.commands[0], mcp::SUPPORTED.contains(&kind.id), file.as_deref(), wsl)
        .ok_or_else(|| format!("agterm can't give {} a first prompt. Open it without one, then use send_message once it's ready.", kind.title))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::BoardFile;
    use crate::hub::{Hub, Link};
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    fn setup() -> (Handlers, Arc<Mutex<Vec<u8>>>, tempfile::TempDir) {
        let hub = Hub::new();
        let typed = Arc::new(Mutex::new(Vec::new()));
        let link = |sink: Arc<Mutex<Vec<u8>>>| Link {
            write: Arc::new(move |b| sink.lock().unwrap().extend(b)),
            read: Arc::new(|n| format!("last {n}")),
            bracketed: Arc::new(|| true),
            asking: Arc::new(|| false),
            screen: Arc::new(Default::default),
            hold: Arc::new(|| ()),
            release: Arc::new(|_| ()),
        };
        let dir = tempfile::tempdir().unwrap();
        let tab = |id: &str| TabInfo { tab_id: id.into(), title: id.into(), cwd: dir.path().to_string_lossy().into_owned(), ..Default::default() };
        hub.update(vec![tab("me"), tab("mine"), tab("other")],
                   HashMap::from([("mine".to_string(), link(typed.clone())), ("other".to_string(), link(typed.clone()))]));
        hub.set_opener("mine", "me");
        (Handlers { hub, board: BoardFile::new(dir.path().join("b.json")), machines: None, team: None }, typed, dir)
    }

    fn call(h: &Handlers, method: &str, v: Value) -> Result<Value, String> {
        let mut p = v.as_object().unwrap().clone();
        p.insert("callerThreadId".into(), json!("me"));
        h.serve(method, &p)
    }

    #[test]
    fn reads_any_tab_but_types_only_into_its_own() {
        let (h, typed, _d) = setup();
        assert_eq!(call(&h, "tabs.read", json!({"tab_id": "other", "lines": 5})).unwrap()["text"], "last 5");
        assert!(call(&h, "tabs.type", json!({"tab_id": "other", "text": "y"})).unwrap_err().contains("didn't open"));
        assert!(call(&h, "tabs.close", json!({"tab_id": "other"})).is_err());
        call(&h, "tabs.type", json!({"tab_id": "mine", "text": "ls"})).unwrap();
        call(&h, "tabs.type", json!({"tab_id": "mine", "key": "ctrl-c"})).unwrap();
        assert_eq!(&*typed.lock().unwrap(), b"\x1b[200~ls\x1b[201~\r\x03");
    }

    #[test]
    fn opens_through_the_window() {
        let (h, _, dir) = setup();
        let hub = h.hub.clone();
        let ui = std::thread::spawn(move || loop {
            if let Some((request, reply)) = hub.next_request() {
                reply.send(Ok("new".into())).unwrap();
                return request;
            }
            std::thread::sleep(Duration::from_millis(5));
        });
        let opened = call(&h, "tabs.open", json!({"command": "npm test", "title": "Tests"})).unwrap();
        assert_eq!(opened["tab_id"], "new");
        assert_eq!(h.hub.opener("new").as_deref(), Some("me"));
        let UiRequest::Open { like, cwd, command, title, focus } = ui.join().unwrap() else { panic!() };
        assert_eq!((like.as_str(), command.as_deref(), title.as_deref(), focus), ("me", Some("npm test"), Some("Tests"), false));
        assert_eq!(Path::new(&cwd), dir.path());
        assert!(call(&h, "tabs.open", json!({"cwd": "/no/such/folder"})).unwrap_err().contains("isn't a folder"));
        assert!(call(&h, "tabs.open", json!({"agent": "nope"})).unwrap_err().contains("doesn't know"));
    }

    #[test]
    fn status_names_the_callers_tab() {
        let (h, _, _d) = setup();
        let status = call(&h, "app.status", json!({})).unwrap();
        assert_eq!(status["tab"]["tab_id"], "me");
        assert_eq!(status["version"], crate::VERSION);
    }
}
