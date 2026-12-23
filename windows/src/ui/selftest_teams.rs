//! A stand-in agterm Teams for the self-test: two teams, one teammate's session, one message from
//! that teammate for this PC's last agent tab, and answers to asks. Nothing leaves the computer.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex, OnceLock};

/// The running stand-in. While there is one, it is what you're signed in to.
pub static STAND_IN: OnceLock<StandIn> = OnceLock::new();

#[derive(Clone, Default)]
pub struct StandIn {
    calls: Arc<Mutex<Vec<String>>>,
    /// The last agent tab of the latest report.
    key: Arc<Mutex<Option<String>>>,
    messaged: Arc<Mutex<bool>>,
}

impl StandIn {
    /// Starts it and points agterm at it. Call before anything reads the environment.
    pub fn start() -> Option<()> {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        std::env::set_var("AGTERM_TEAMS_URL", format!("http://{}", listener.local_addr().ok()?));
        let me = StandIn::default();
        let server = me.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = server.clone();
                std::thread::spawn(move || server.serve(stream));
            }
        });
        STAND_IN.set(me).ok()
    }

    /// Every call made, once each.
    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }

    fn serve(&self, mut stream: TcpStream) -> Option<()> {
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut words = line.split(' ').map(String::from);
        let (method, path) = (words.next()?, words.next()?);
        let mut length = 0;
        loop {
            let mut header = String::new();
            reader.read_line(&mut header).ok()?;
            if header.trim().is_empty() {
                break;
            }
            if let Some(n) = header.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let data = self.answer(&method, &path, &serde_json::from_slice(&body).unwrap_or(Value::Null));
        let reply = json!({"ok": true, "data": data}).to_string();
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}", reply.len()).ok()
    }

    fn answer(&self, method: &str, path: &str, body: &Value) -> Value {
        let call = match path.ends_with("/answer") {
            true => format!("{method} {path} {body}"),
            false => format!("{method} {}", path.split('?').next().unwrap_or(path)),
        };
        let mut calls = self.calls.lock().unwrap();
        if !calls.contains(&call) {
            calls.push(call.clone());
        }
        drop(calls);
        match call.as_str() {
            "GET /api/teams" => json!({"teams": [{"id": "core", "slug": "core", "name": "Core"}, {"id": "web", "slug": "web", "name": "Website"}]}),
            "GET /api/teams/core/session-sharing" => json!({"enabled": true, "acceptMessages": true}),
            "PUT /api/teams/core/live-sessions" => {
                *self.key.lock().unwrap() = body["sessions"].as_array().and_then(|s| s.last()).and_then(|s| s["key"].as_str()).map(String::from);
                json!({})
            }
            "POST /api/teams/core/session-inbox" => {
                let key = self.key.lock().unwrap().clone();
                let mut messaged = self.messaged.lock().unwrap();
                match key.filter(|_| !*messaged) {
                    Some(key) => {
                        *messaged = true;
                        json!({"requests": [{"id": "rq1", "sessionKey": key, "kind": "message", "body": "I renamed the queue", "effort": null, "from": "Ana"}]})
                    }
                    None => json!({"requests": []}),
                }
            }
            "GET /api/teams/core/live-sessions" => json!({"sessions": [{"session_id": "ts-0123456789abcdef0123", "member": "Ana", "mine": false, "agent": "claude",
                "title": "Queue names", "project": "shop", "branch": "main", "status": "idle", "can_ask": true, "accepts_messages": true, "last_reported": "2026-12-23T08:00:00Z"}]}),
            "GET /api/teams/core/session-requests/rq2" => json!({"status": "answered", "answer": "The queue is called jobs."}),
            "GET /api/teams/core/board" => json!({"project": "selftest", "now": "2026-12-23T08:00:00Z", "items": []}),
            "POST /api/teams/core/board" => json!({"id": "tb_team"}),
            _ if path.ends_with("/requests") => json!({"id": "rq2", "member": "Ana", "agent": "claude"}),
            _ if path.starts_with("/api/me/") => json!({"sessions": [], "requests": []}),
            _ => json!({"enabled": false, "acceptMessages": false}),
        }
    }
}
