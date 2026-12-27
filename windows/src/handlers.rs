//! The calls consult makes on the local socket, answered as `Sources/AgTerm/TeamSessions+Local.swift`
//! does, plus the My machines additions (remote rows in sessions.list, `mm-` ids in
//! sessions.send, machine.ask) and team sessions (teams/sessions.rs).

use crate::board::BoardFile;
use crate::hub::{Hub, TabInfo};
use crate::iso;
use crate::teams::machines::Machines;
use crate::teams::sessions::TeamSessions;
use crate::wire;
use serde_json::{json, Map, Value};
use std::sync::Arc;

pub struct Handlers {
    pub hub: Arc<Hub>,
    pub board: BoardFile,
    pub machines: Option<Arc<Machines>>,
    pub team: Option<Arc<TeamSessions>>,
}

/// A local tab as consult's list_sessions shows it. `fork` (what ask_session copies) only for
/// native tabs: consult runs on Windows and can't start a copy inside a WSL distro.
pub fn local_row(tab: &TabInfo) -> Option<Value> {
    let agent = tab.agent.as_ref()?;
    let mut row = json!({
        "session_id": tab.tab_id, "agent": agent, "title": tab.title, "cwd": tab.cwd,
        "status": tab.status.unwrap_or(wire::Status::Idle).wire(),
    });
    if let Some(branch) = &tab.branch {
        row["branch"] = json!(branch);
    }
    if let Some(t) = tab.last_output {
        row["last_active"] = json!(iso::format(t));
    }
    if let (Some(conversation), None) = (&tab.conversation, &tab.wsl_distro) {
        row["fork"] = json!({"agent": agent, "session_id": conversation, "cwd": tab.cwd});
    }
    Some(row)
}

pub(crate) fn caller(hub: &Hub, p: &Map<String, Value>) -> Option<TabInfo> {
    let thread = p.get("callerThreadId").and_then(Value::as_str);
    let pid = p.get("callerPid").and_then(Value::as_u64).map(|p| p as u32);
    hub.caller(thread, pid)
}

impl Handlers {
    pub fn serve(&self, method: &str, p: &Map<String, Value>) -> Result<Value, String> {
        if let Some(answer) = self.serve_tabs(method, p) {
            return answer;
        }
        if let Some(answer) = crate::mac_view::serve(&self.hub, method, p) {
            return answer;
        }
        let s = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("");
        match method {
            "team.status" => Ok(json!({"teamSessions": self.team.as_ref().is_some_and(|t| t.live().is_some())})),
            "sessions.list" => Ok(json!({"sessions": self.sessions(p)})),
            "sessions.send" => self.send(s("to"), s("text"), p),
            "machine.ask" => {
                let machines = self.machines.as_ref().ok_or("My machines is off on this PC.")?;
                let effort = p.get("effort").and_then(Value::as_str);
                machines.ask(s("session_id"), s("question"), effort)
            }
            "board.read" | "board.post" | "board.update" => self.team.as_ref().and_then(|t| t.board(method, p)).unwrap_or_else(|| self.board.serve(method, p)),
            "team.list" | "team.ask" | "team.send" => match &self.team {
                Some(team) => team.serve(method, p),
                None => Err("Team sessions are off on this PC.".into()),
            },
            _ => Err(format!("agterm doesn't know {method}.")),
        }
    }

    fn sessions(&self, p: &Map<String, Value>) -> Vec<Value> {
        let me = caller(&self.hub, p).map(|t| t.tab_id);
        let mut rows: Vec<Value> =
            self.hub.tabs().iter().filter(|t| Some(&t.tab_id) != me.as_ref()).filter_map(local_row).collect();
        if let Some(machines) = &self.machines {
            rows.extend(machines.remote_sessions());
        }
        rows
    }

    fn send(&self, to: &str, text: &str, p: &Map<String, Value>) -> Result<Value, String> {
        if to.starts_with("mm-") {
            let machines = self.machines.as_ref().ok_or("My machines is off on this PC.")?;
            return machines.send_message(to, text);
        }
        let tab = self.hub.tab(to).filter(|t| t.agent.is_some()).ok_or_else(|| format!("No agent tab {to} on this PC; call list_sessions again."))?;
        let trimmed = text.trim();
        if trimmed.is_empty() || trimmed.chars().count() > wire::MAX_MESSAGE_CHARS {
            return Err("Send between 1 and 4000 characters.".into());
        }
        let sender = caller(&self.hub, p);
        let typed = wire::local_message(sender.as_ref().and_then(|t| t.agent.as_deref()), sender.as_ref().map(|t| t.title.as_str()), trimmed);
        let status = tab.status.unwrap_or(wire::Status::Idle).wire();
        self.hub.deliver(&tab.tab_id, &typed)?;
        Ok(json!({"agent": tab.agent, "status": status}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hub::Link;
    use std::collections::HashMap;
    use std::sync::Mutex;

    fn tab(id: &str, agent: Option<&str>, distro: Option<&str>) -> TabInfo {
        TabInfo {
            tab_id: id.into(),
            title: format!("tab {id}"),
            cwd: "C:\\r".into(),
            agent: agent.map(String::from),
            conversation: Some("conv-1234".into()),
            wsl_distro: distro.map(String::from),
            pids: vec![id.len() as u32 * 100],
            ..Default::default()
        }
    }

    fn handlers() -> (Handlers, Arc<Mutex<Vec<u8>>>, tempfile::TempDir) {
        let hub = Hub::new();
        let typed = Arc::new(Mutex::new(Vec::new()));
        let sink = typed.clone();
        let link = Link { write: Arc::new(move |b| sink.lock().unwrap().extend(b)), read: Arc::new(|_| String::new()), bracketed: Arc::new(|| false), asking: Arc::new(|| false), screen: Arc::new(Default::default), hold: Arc::new(|| ()), release: Arc::new(|_| ()) };
        hub.update(vec![tab("a", Some("claude"), None), tab("bb", Some("codex"), Some("Ubuntu")), tab("ccc", None, None)],
                   HashMap::from([("bb".to_string(), link)]));
        let dir = tempfile::tempdir().unwrap();
        (Handlers { hub, board: BoardFile::new(dir.path().join("b.json")), machines: None, team: None }, typed, dir)
    }

    fn params(v: Value) -> Map<String, Value> {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn lists_agent_tabs_but_the_callers() {
        let (h, _, _d) = handlers();
        let list = h.serve("sessions.list", &params(json!({"callerThreadId": "a"}))).unwrap();
        let rows = list["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["session_id"], "bb");
        assert!(rows[0].get("fork").is_none(), "WSL tabs can't be forked from Windows");
        let all = h.serve("sessions.list", &params(json!({"callerPid": 7}))).unwrap();
        assert_eq!(all["sessions"][0]["fork"]["session_id"], "conv-1234");
    }

    #[test]
    fn sends_marked_messages() {
        let (h, typed, _d) = handlers();
        let sent = h.serve("sessions.send", &params(json!({"to": "bb", "text": "rebased main", "callerPid": 100}))).unwrap();
        assert_eq!(sent["agent"], "codex");
        let text = String::from_utf8(typed.lock().unwrap().clone()).unwrap();
        assert!(text.starts_with("\u{15}[Message from the claude agent in another agterm tab (\"tab a\")."));
        assert!(text.ends_with("rebased main\r"));
        assert!(h.serve("sessions.send", &params(json!({"to": "ccc", "text": "x"}))).is_err());
        assert!(h.serve("sessions.send", &params(json!({"to": "mm-1", "text": "x"}))).unwrap_err().contains("off"));
    }

    #[test]
    fn board_status_and_unknown_calls() {
        let (h, _, _d) = handlers();
        assert_eq!(h.serve("team.status", &Map::new()).unwrap(), json!({"teamSessions": false}));
        let post = h.serve("board.post", &params(json!({"project": "p", "kind": "note", "text": "hi"}))).unwrap();
        assert!(post["id"].is_string());
        assert_eq!(h.serve("nope", &Map::new()).unwrap_err(), "agterm doesn't know nope.");
    }
}
