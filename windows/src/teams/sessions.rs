//! Team sessions (`Sources/AgTerm/TeamSessions.swift`): turned on, this PC lists its agent tabs to
//! teammates who turned it on too. Their agents can ask a read-only copy of one and, if you allow
//! it, message one; the board in each repo becomes the team's. The sharing setting is kept by
//! agterm Teams, for you in each team.

use super::machines::{answer_body, parse_inbox, request_body, InboxRequest, Machines};
use crate::hub::Hub;
use crate::wire;
use serde_json::{json, Map, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const OFF: &str = "Turn on team sessions in agterm Settings → Teams & computers first.";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Team {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub teams: Vec<Team>,
    pub team: Option<String>,
    pub enabled: bool,
    pub accept_messages: bool,
    pub error: Option<String>,
    /// Asking agterm Teams.
    pub busy: bool,
}

pub struct TeamSessions {
    machines: Arc<Machines>,
    hub: Arc<Hub>,
    state: Mutex<State>,
    loaded: AtomicBool,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

/// Percent-encodes a query value.
fn encode(text: &str) -> String {
    text.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn teams(list: &Value) -> Vec<Team> {
    let text = |t: &Value, k: &str| t[k].as_str().map(String::from);
    list["teams"].as_array().into_iter().flatten().filter_map(|t| Some(Team { id: text(t, "id")?, name: text(t, "name")? })).collect()
}

/// The method, path and body for a call on the team's board.
fn board_call(team: &str, method: &str, p: &Map<String, Value>) -> (&'static str, String, Option<Value>) {
    let base = format!("/api/teams/{team}/board");
    let text = |k: &str| p.get(k).and_then(Value::as_str);
    match method {
        "board.read" => {
            let since = text("since").map(|s| format!("&since={}", encode(s))).unwrap_or_default();
            ("GET", format!("{base}?project={}{since}", encode(text("project").unwrap_or(""))), None)
        }
        "board.post" => ("POST", base, Some(json!(p))),
        _ => {
            let body: Map<String, Value> = p.iter().filter(|(k, _)| *k != "id").map(|(k, v)| (k.clone(), v.clone())).collect();
            ("PATCH", format!("{base}/{}", encode(text("id").unwrap_or(""))), Some(json!(body)))
        }
    }
}

impl TeamSessions {
    /// `team` is the one you chose last, for people in several.
    pub fn start(machines: Arc<Machines>, hub: Arc<Hub>, team: Option<String>, repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<TeamSessions> {
        let state = Mutex::new(State { team, ..State::default() });
        let me = Arc::new(TeamSessions { machines, hub, state, loaded: AtomicBool::new(false), repaint });
        let run = me.clone();
        std::thread::spawn(move || {
            let mut reported: Option<Instant> = None;
            loop {
                run.tick(&mut reported);
                std::thread::sleep(wire::INBOX_INTERVAL);
            }
        });
        me
    }

    fn tick(self: &Arc<Self>, reported: &mut Option<Instant>) {
        if !self.machines.signed_in() {
            if self.loaded.swap(false, Ordering::SeqCst) {
                let team = self.state().team;
                self.set(State { team, ..State::default() });
            }
            return;
        }
        if !self.loaded.swap(true, Ordering::SeqCst) {
            self.load();
        }
        let Some(team) = self.live() else {
            *reported = None;
            return;
        };
        if reported.is_none_or(|t| t.elapsed() >= wire::REPORT_INTERVAL) {
            *reported = Some(Instant::now());
            if let Err(e) = self.machines.send("PUT", &format!("/api/teams/{team}/live-sessions"), Some(&self.machines.report_body())) {
                eprintln!("agterm: team sessions report: {e}");
            }
        }
        self.check_inbox(&team);
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap().clone()
    }

    fn set(&self, state: State) {
        *self.state.lock().unwrap() = state;
        (self.repaint)();
    }

    /// The team whose sessions are shared now.
    pub fn live(&self) -> Option<String> {
        let state = self.state.lock().unwrap();
        state.team.clone().filter(|_| state.enabled && self.machines.signed_in())
    }

    /// Reads your teams and the sharing setting in the chosen one.
    fn load(&self) {
        let loaded = self.machines.send("GET", "/api/teams", None).and_then(|list| {
            let teams = teams(&list);
            let chosen = self.state().team.filter(|id| teams.iter().any(|t| &t.id == id)).or_else(|| teams.first().map(|t| t.id.clone()));
            let sharing = match &chosen {
                Some(team) => self.machines.send("GET", &format!("/api/teams/{team}/session-sharing"), None)?,
                None => Value::Null,
            };
            Ok(Self::with(State { teams, team: chosen, ..State::default() }, &sharing))
        });
        match loaded {
            Ok(state) => self.set(state),
            // Tries again on the next tick.
            Err(error) => {
                self.loaded.store(false, Ordering::SeqCst);
                self.set(State { error: Some(error), busy: false, ..self.state() });
            }
        }
    }

    fn with(state: State, sharing: &Value) -> State {
        State {
            enabled: sharing["enabled"].as_bool().unwrap_or(false),
            accept_messages: sharing["acceptMessages"].as_bool().unwrap_or(false),
            error: None,
            busy: false,
            ..state
        }
    }

    pub fn choose(&self, team: &str) {
        // Off until the new team's own setting is known.
        self.set(State { team: Some(team.into()), enabled: false, accept_messages: false, busy: true, ..self.state() });
        self.loaded.store(false, Ordering::SeqCst);
    }

    pub fn share(self: &Arc<Self>, enabled: bool, accept_messages: bool) {
        let Some(team) = self.state().team else { return };
        self.set(State { busy: true, ..self.state() });
        let me = self.clone();
        std::thread::spawn(move || {
            let body = json!({"enabled": enabled, "acceptMessages": enabled && accept_messages});
            let result = me.machines.send("PUT", &format!("/api/teams/{team}/session-sharing"), Some(&body));
            let now = me.state();
            if now.team.as_ref() == Some(&team) {
                me.set(match result {
                    Ok(sharing) => Self::with(now, &sharing),
                    Err(error) => State { error: Some(error), busy: false, ..now },
                });
            }
        });
    }

    fn check_inbox(self: &Arc<Self>, team: &str) {
        let Ok(data) = self.machines.send("POST", &format!("/api/teams/{team}/session-inbox"), Some(&json!({}))) else { return };
        // Turned off or changed team meanwhile: run nothing (the server fails the requests).
        if self.live().as_deref() != Some(team) {
            return;
        }
        for request in parse_inbox(&data) {
            let (me, team) = (self.clone(), team.to_string());
            std::thread::spawn(move || {
                let result = me.take(&request);
                let _ = me.machines.send("POST", &format!("/api/teams/{team}/session-requests/{}/answer", request.id), Some(&answer_body(&result)));
            });
        }
    }

    fn take(&self, request: &InboxRequest) -> Result<String, String> {
        let tab = self.hub.tab(&request.session_key).ok_or("That tab was closed.")?;
        match request.kind.as_str() {
            "message" if !self.state().accept_messages => Err("They don't accept messages any more.".into()),
            "message" => {
                self.hub.deliver(&tab.tab_id, &wire::team_message(&request.from, &request.body))?;
                Ok("Delivered.".into())
            }
            "ask" => self.machines.answer_ask(request, &tab),
            _ => Err("This version of agterm doesn't know that request.".into()),
        }
    }

    /// consult's team tools: `team.list`, `team.ask`, `team.send`.
    pub fn serve(&self, method: &str, p: &Map<String, Value>) -> Result<Value, String> {
        let text = |k: &str| p.get(k).and_then(Value::as_str).unwrap_or("");
        if !self.machines.signed_in() {
            return Err("Sign in to agterm Teams in agterm Settings → Teams & computers first.".into());
        }
        let team = self.live().ok_or(OFF)?;
        let requests = format!("/api/teams/{team}/live-sessions/{}/requests", encode(text("session_id")));
        match method {
            "team.list" => Ok(json!({"sessions": self.machines.send("GET", &format!("/api/teams/{team}/live-sessions"), None)?["sessions"]})),
            "team.ask" => {
                let started = Instant::now();
                let body = request_body("ask", text("question"), p.get("effort").and_then(Value::as_str))?;
                let created = self.machines.send("POST", &requests, Some(&body))?;
                let id = created["id"].as_str().ok_or("agterm Teams didn't return a request id.")?;
                let answer = self.machines.wait(&format!("/api/teams/{team}/session-requests/{id}"), "Their computer couldn't answer.")?;
                Ok(json!({"answer": answer, "member": created["member"], "agent": created["agent"], "durationMs": started.elapsed().as_millis() as u64}))
            }
            _ => {
                let created = self.machines.send("POST", &requests, Some(&request_body("message", text("message"), None)?))?;
                Ok(json!({"member": created["member"], "agent": created["agent"]}))
            }
        }
    }

    /// The team's board, while team sessions are on; None when this PC's own board answers.
    pub fn board(&self, method: &str, p: &Map<String, Value>) -> Option<Result<Value, String>> {
        let (verb, path, body) = board_call(&self.live()?, method, p);
        Some(self.machines.send(verb, &path, body.as_ref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_boards_calls() {
        let params = |v: Value| v.as_object().unwrap().clone();
        let read = board_call("t1", "board.read", &params(json!({"project": "me/a repo", "since": "2026-12-23T01:00:00Z"})));
        assert_eq!(read, ("GET", "/api/teams/t1/board?project=me%2Fa%20repo&since=2026-12-23T01%3A00%3A00Z".into(), None));
        let update = board_call("t1", "board.update", &params(json!({"id": "tb_1", "status": "done"})));
        assert_eq!(update, ("PATCH", "/api/teams/t1/board/tb_1".into(), Some(json!({"status": "done"}))));
    }

    #[test]
    fn reads_teams_and_sharing() {
        assert_eq!(teams(&json!({"teams": [{"id": "t", "name": "Core", "slug": "core"}, {"id": 3}]})), [Team { id: "t".into(), name: "Core".into() }]);
        let on = TeamSessions::with(State { busy: true, error: Some("x".into()), ..State::default() }, &json!({"enabled": true, "acceptMessages": false}));
        assert_eq!(on, State { enabled: true, ..State::default() });
    }
}
