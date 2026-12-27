//! My machines (docs/my-machines.md): this PC reports its agent tabs every 30 s, claims requests
//! for them every 4 s (messages are typed in, asks answered by a read-only copy), and lists and
//! reaches the agent tabs of your other machines for consult.

use super::account::{self, Account};
use super::http::{Client, Error};
use crate::hub::{Hub, TabInfo};
use crate::{answer, wire};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MAX_REPORTED: usize = 50;

/// Whether this PC can answer an ask about `tab`: a Claude conversation it knows, and Node.js
/// 22+ where the agent runs (Windows, or the tab's distro).
pub fn can_ask(tab: &TabInfo, native_node: bool, wsl_node: &HashMap<String, bool>) -> bool {
    let agent_ok = tab.agent.as_deref().is_some_and(|a| wire::ASKABLE_AGENTS.contains(&a)) && tab.conversation.is_some();
    let node_ok = match &tab.wsl_distro {
        Some(d) => wsl_node.get(d).copied().unwrap_or(false),
        None => native_node,
    };
    agent_ok && node_ok
}

/// The PUT /api/me/live-sessions body: agent tabs only, folder names only, at most 50.
pub fn report_body(tabs: &[TabInfo], native_node: bool, wsl_node: &HashMap<String, bool>) -> Value {
    let sessions: Vec<Value> = tabs
        .iter()
        .filter_map(|t| {
            let agent = t.agent.as_ref()?;
            let mut row = json!({
                "key": t.tab_id, "agent": agent,
                "status": t.status.unwrap_or(wire::Status::Idle).wire(),
                "canAsk": can_ask(t, native_node, wsl_node),
            });
            if !t.title.is_empty() {
                row["title"] = json!(t.title.chars().take(200).collect::<String>());
            }
            if let Some(project) = wire::folder_name(&t.cwd) {
                row["project"] = json!(project);
            }
            if let Some(branch) = &t.branch {
                row["branch"] = json!(branch);
            }
            Some(row)
        })
        .take(MAX_REPORTED)
        .collect();
    json!({"sessions": sessions})
}

/// The other machines' rows as consult's sessions.list shows them.
pub fn remote_rows(list: &Value) -> Vec<Value> {
    let rows = list.get("sessions").and_then(Value::as_array).cloned().unwrap_or_default();
    rows.into_iter()
        .filter_map(|r| {
            let id = r.get("session_id")?.as_str()?;
            id.starts_with("mm-").then(|| {
                json!({
                    "session_id": id, "machine": r["machine"], "agent": r["agent"], "title": r["title"],
                    "cwd": r["project"], "branch": r["branch"], "status": r["status"],
                    "remote": true, "can_ask": r["can_ask"].as_bool().unwrap_or(false),
                })
            })
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxRequest {
    pub id: String,
    pub session_key: String,
    pub kind: String,
    pub body: String,
    pub effort: Option<String>,
    pub from: String,
}

pub fn parse_inbox(data: &Value) -> Vec<InboxRequest> {
    data.get("requests").and_then(|r| serde_json::from_value(r.clone()).ok()).unwrap_or_default()
}

pub fn answer_body(result: &Result<String, String>) -> Value {
    match result {
        Ok(answer) => json!({"answer": answer}),
        Err(error) => json!({"error": error}),
    }
}

/// POST …/requests body, checked against the server's limits first.
pub fn request_body(kind: &str, body: &str, effort: Option<&str>) -> Result<Value, String> {
    let trimmed = body.trim();
    let max = if kind == "ask" { wire::MAX_QUESTION_CHARS } else { wire::MAX_MESSAGE_CHARS };
    if trimmed.is_empty() || trimmed.chars().count() > max {
        return Err(format!("Send between 1 and {max} characters."));
    }
    let mut v = json!({"kind": kind, "body": trimmed});
    if let Some(effort) = effort {
        v["effort"] = json!(effort);
    }
    Ok(v)
}

pub struct Machines {
    http: Client,
    account: Arc<Account>,
    pub(super) hub: Arc<Hub>,
    pub links: super::links::Links,
    pub enabled: AtomicBool,
    node: Option<PathBuf>,
    pub wsl_node: Mutex<HashMap<String, bool>>,
    inbox_busy: AtomicBool,
}

impl Machines {
    pub fn new(account: Arc<Account>, hub: Arc<Hub>, node: Option<PathBuf>, enabled: bool) -> Arc<Machines> {
        Arc::new(Machines {
            http: Client::default(),
            account,
            hub,
            links: Default::default(),
            enabled: AtomicBool::new(enabled),
            node,
            wsl_node: Mutex::new(HashMap::new()),
            inbox_busy: AtomicBool::new(false),
        })
    }

    pub fn signed_in(&self) -> bool {
        self.account.signed_in()
    }

    fn live_token(&self) -> Result<String, String> {
        if !self.enabled.load(Ordering::Relaxed) {
            return Err("Connect my other machines is off in agterm Settings.".into());
        }
        self.token()
    }

    fn token(&self) -> Result<String, String> {
        if !self.account.signed_in() {
            return Err("Sign in to agterm in its Settings first.".into());
        }
        account::token().ok_or_else(|| "Sign in to agterm in its Settings first.".into())
    }

    pub(super) fn call(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        self.live_token()?;
        self.send(method, path, body)
    }

    /// A call that only needs you signed in, for team sessions.
    pub(super) fn send(&self, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
        let token = self.token()?;
        self.http.send(method, path, body, Some(&token)).map_err(|e| {
            if e == Error::Unauthorized {
                self.account.token_rejected();
            }
            e.to_string()
        })
    }

    /// Reports and checks the inbox on a background thread, for the life of the app.
    pub fn start(self: &Arc<Self>) {
        let me = self.clone();
        std::thread::spawn(move || {
            let mut last_report: Option<Instant> = None;
            loop {
                if me.live_token().is_ok() {
                    if last_report.is_none_or(|t| t.elapsed() >= wire::REPORT_INTERVAL) {
                        last_report = Some(Instant::now());
                        me.report();
                    }
                    me.check_inbox();
                } else {
                    last_report = None;
                }
                std::thread::sleep(wire::INBOX_INTERVAL);
            }
        });
    }

    /// This PC's tabs as reported to your computers or your team.
    pub(super) fn report_body(&self) -> Value {
        report_body(&self.hub.tabs(), self.node.is_some(), &self.wsl_node.lock().unwrap())
    }

    pub fn report(&self) {
        let mut body = self.report_body();
        body["computer"] = super::links::describe();
        if let Err(e) = self.call("PUT", "/api/me/live-sessions", Some(&body)) {
            eprintln!("agterm: my machines report: {e}");
        }
    }

    fn check_inbox(self: &Arc<Self>) {
        if self.inbox_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let claimed = self.call("POST", "/api/me/session-inbox", Some(&json!({})));
        self.inbox_busy.store(false, Ordering::SeqCst);
        let Ok(data) = claimed else { return };
        for request in parse_inbox(&data) {
            let me = self.clone();
            std::thread::spawn(move || {
                let result = me.take(&request);
                let _ = me.call("POST", &format!("/api/me/session-requests/{}/answer", request.id), Some(&answer_body(&result)));
            });
        }
    }

    fn take(&self, request: &InboxRequest) -> Result<String, String> {
        if request.kind == "link" {
            return self.allow_link(&request.from, &request.body);
        }
        let tab = self.hub.tab(&request.session_key).ok_or("That tab was closed.")?;
        match request.kind.as_str() {
            "message" => {
                self.hub.deliver(&tab.tab_id, &wire::machine_message(&request.from, &request.body))?;
                Ok("Delivered.".into())
            }
            "ask" => self.answer_ask(request, &tab),
            _ => Err("This version of agterm doesn't know that request.".into()),
        }
    }

    /// Answers from a read-only copy of the tab's conversation.
    pub(super) fn answer_ask(&self, request: &InboxRequest, tab: &TabInfo) -> Result<String, String> {
        let wsl_node = self.wsl_node.lock().unwrap().clone();
        if !can_ask(tab, self.node.is_some(), &wsl_node) {
            return Err("That tab's agent can't be copied right now.".into());
        }
        let (agent, conversation) = (tab.agent.clone().unwrap_or_default(), tab.conversation.clone().unwrap_or_default());
        let input = wire::answer_request(&agent, &conversation, &tab.cwd, &request.body, request.effort.as_deref());
        match (&tab.wsl_distro, &self.node) {
            (Some(distro), _) => answer::wsl(distro, &input),
            (None, Some(node)) => answer::native(node, &input),
            (None, None) => Err("consult can't run on this PC (it needs Node.js 22 or later).".into()),
        }
    }

    /// The other machines' agent tabs, for sessions.list. Empty when off or signed out.
    pub fn remote_sessions(&self) -> Vec<Value> {
        self.call("GET", "/api/me/live-sessions", None).map(|d| remote_rows(&d)).unwrap_or_default()
    }

    pub fn send_message(&self, session_id: &str, text: &str) -> Result<Value, String> {
        let created = self.call("POST", &format!("/api/me/live-sessions/{session_id}/requests"), Some(&request_body("message", text, None)?))?;
        Ok(json!({"agent": created["agent"], "machine": created["machine"], "status": "idle"}))
    }

    /// Posts an ask and waits for the other machine's answer (up to 21 minutes).
    pub fn ask(&self, session_id: &str, question: &str, effort: Option<&str>) -> Result<Value, String> {
        let started = Instant::now();
        let body = request_body("ask", question, effort)?;
        let created = self.call("POST", &format!("/api/me/live-sessions/{session_id}/requests"), Some(&body))?;
        let id = created["id"].as_str().ok_or("agterm Teams didn't return a request id.")?.to_string();
        let answer = self.wait(&format!("/api/me/session-requests/{id}"), "The other machine couldn't answer.")?;
        Ok(json!({"answer": answer, "machine": created["machine"], "agent": created["agent"], "durationMs": started.elapsed().as_millis() as u64}))
    }

    /// Waits for a request's answer; `failed` is what to say when there's no reason given.
    pub(super) fn wait(&self, path: &str, failed: &str) -> Result<String, String> {
        let started = Instant::now();
        while started.elapsed() < wire::ASK_TIMEOUT {
            std::thread::sleep(wire::ANSWER_POLL_INTERVAL);
            let state = self.send("GET", path, None)?;
            match state["status"].as_str() {
                Some("answered") => return Ok(state["answer"].as_str().unwrap_or("").to_string()),
                Some("failed") => return Err(state["error"].as_str().unwrap_or(failed).to_string()),
                _ => {}
            }
        }
        Err("No answer came back in time.".into())
    }

    pub fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(agent: Option<&str>, conversation: Option<&str>, distro: Option<&str>) -> TabInfo {
        TabInfo {
            tab_id: "t1".into(),
            title: "fix the build".into(),
            cwd: "C:\\Users\\me\\repo".into(),
            agent: agent.map(String::from),
            conversation: conversation.map(String::from),
            wsl_distro: distro.map(String::from),
            status: Some(wire::Status::Working),
            ..Default::default()
        }
    }

    #[test]
    fn reports_agent_tabs_with_folder_names_only() {
        let tabs = vec![tab(Some("claude"), Some("s1"), None), tab(None, None, None)];
        let body = report_body(&tabs, true, &HashMap::new());
        let rows = body["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0], json!({"key": "t1", "agent": "claude", "status": "working", "canAsk": true,
                                   "title": "fix the build", "project": "repo"}));
    }

    #[test]
    fn can_ask_needs_node_where_the_agent_runs() {
        let wsl = tab(Some("claude"), Some("s1"), Some("Ubuntu"));
        assert!(!can_ask(&wsl, true, &HashMap::new()));
        assert!(can_ask(&wsl, false, &HashMap::from([("Ubuntu".to_string(), true)])));
        assert!(!can_ask(&tab(Some("gemini"), Some("s"), None), true, &HashMap::new()));
        assert!(!can_ask(&tab(Some("claude"), None, None), true, &HashMap::new()));
    }

    #[test]
    fn remote_rows_are_marked_remote() {
        let list = json!({"sessions": [
            {"session_id": "mm-abc", "machine": "agterm on Mac", "agent": "codex", "title": "t", "project": "repo",
             "branch": "main", "status": "idle", "can_ask": true, "last_reported": "x"},
            {"session_id": "bogus"}
        ]});
        let rows = remote_rows(&list);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["remote"], true);
        assert_eq!(rows[0]["cwd"], "repo");
        assert_eq!(rows[0]["machine"], "agterm on Mac");
    }

    #[test]
    fn inbox_and_request_bodies() {
        let inbox = json!({"requests": [{"id": "r1", "sessionKey": "t1", "kind": "ask", "body": "why?", "effort": null, "from": "Mac"}]});
        let parsed = parse_inbox(&inbox);
        assert_eq!(parsed[0].session_key, "t1");
        assert_eq!(parsed[0].effort, None);
        assert_eq!(answer_body(&Err("no".into())), json!({"error": "no"}));
        assert_eq!(request_body("ask", " q ", Some("low")).unwrap(), json!({"kind": "ask", "body": "q", "effort": "low"}));
        assert!(request_body("message", &"x".repeat(4001), None).is_err());
        assert!(request_body("message", "  ", None).is_err());
    }
}
