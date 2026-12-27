//! agterm's link to agterm Teams, ported from `Sources/AgTerm/TeamsAccount.swift`: this PC links
//! as its own device through the device-link flow (start → open the link page in the browser →
//! poll until claimed). The token goes in Windows Credential Manager (the macOS keychain in
//! development); the name and email in settings.

use super::http::{Client, Error};
use crate::paths;
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    SignedOut,
    /// Waiting for you to finish in the browser.
    Linking { code: String, url: String },
    SignedIn { name: String, email: Option<String> },
}

pub struct Account {
    pub state: Mutex<State>,
    pub last_error: Mutex<Option<String>>,
    cancel: Mutex<Option<Arc<Mutex<bool>>>>,
}

fn keyring_entry() -> Option<keyring::Entry> {
    let service = match std::env::var("AGTERM_STATE_DIR").ok().filter(|d| !d.is_empty()) {
        Some(dir) => format!("agterm-windows.teams.{}", dir.len()),
        None if cfg!(windows) => "agterm.teams".into(),
        None => "agterm-windows-dev.teams".into(),
    };
    keyring::Entry::new(&service, "device-token").ok()
}

pub fn token() -> Option<String> {
    if crate::ui::selftest_teams::STAND_IN.get().is_some() {
        return Some("selftest".into());
    }
    // scripts/link-check.sh signs in to a local server this way.
    #[cfg(debug_assertions)]
    if let Ok(token) = std::env::var("AGTERM_TEAMS_TOKEN") {
        return Some(token);
    }
    keyring_entry()?.get_password().ok().filter(|t| !t.is_empty())
}

fn store_token(token: Option<&str>) {
    let Some(entry) = keyring_entry() else { return };
    let _ = match token {
        Some(t) => entry.set_password(t),
        None => entry.delete_credential(),
    };
}

/// Stable per install, kept next to agterm's other state.
pub fn device_id() -> String {
    let file = paths::data_dir().join("teams-device-id");
    if let Ok(id) = std::fs::read_to_string(&file) {
        let id = id.trim().to_string();
        if !id.is_empty() {
            return id;
        }
    }
    let id = format!("agterm-win-{}", uuid::Uuid::new_v4());
    let _ = std::fs::create_dir_all(paths::data_dir());
    let _ = std::fs::write(&file, &id);
    id
}

/// The machine's name as other machines see it.
pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").or_else(|_| std::env::var("HOSTNAME")).unwrap_or_else(|_| "PC".into())
}

pub fn device_label() -> String {
    let host = computer_name();
    format!("agterm on {host}")
}

pub fn link_start_body(device_id: &str, label: &str) -> Value {
    json!({"deviceId": device_id, "label": label})
}

/// A claim answer: Some((token, name, email)) once the link was approved.
pub fn parse_claim(data: &Value) -> Option<(String, String, Option<String>)> {
    if data.get("pending").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let token = data.get("token")?.as_str()?.to_string();
    let user = data.get("user");
    let field = |k: &str| user.and_then(|u| u.get(k)).and_then(Value::as_str).map(String::from);
    let name = field("display_name").or_else(|| field("handle")).unwrap_or_else(|| "Signed in".into());
    Some((token, name, field("email")))
}

impl Account {
    /// Reads the saved sign-in; `name`/`email` come from settings.
    pub fn load(name: Option<String>, email: Option<String>) -> Arc<Account> {
        let state = if token().is_some() {
            State::SignedIn { name: name.unwrap_or_else(|| "Signed in".into()), email }
        } else {
            State::SignedOut
        };
        Arc::new(Account { state: Mutex::new(state), last_error: Mutex::new(None), cancel: Mutex::new(None) })
    }

    pub fn state(&self) -> State {
        self.state.lock().map(|s| s.clone()).unwrap_or(State::SignedOut)
    }

    pub fn signed_in(&self) -> bool {
        matches!(self.state(), State::SignedIn { .. })
    }

    fn set(&self, state: State) {
        if let Ok(mut s) = self.state.lock() {
            *s = state;
        }
    }

    fn fail(&self, message: String) {
        self.set(State::SignedOut);
        if let Ok(mut e) = self.last_error.lock() {
            *e = Some(message);
        }
    }

    /// Starts the device link on a thread; `done` gets the name and email once signed in.
    pub fn start_linking(self: &Arc<Self>, done: impl FnOnce(String, Option<String>) + Send + 'static) {
        let cancelled = Arc::new(Mutex::new(false));
        if let Ok(mut c) = self.cancel.lock() {
            if let Some(old) = c.replace(cancelled.clone()) {
                *old.lock().unwrap() = true;
            }
        }
        if let Ok(mut e) = self.last_error.lock() {
            *e = None;
        }
        let account = self.clone();
        std::thread::spawn(move || {
            let client = Client::default();
            let start = match client.send("POST", "/api/auth/device/start", Some(&link_start_body(&device_id(), &device_label())), None) {
                Ok(v) => v,
                Err(e) => return account.fail(e.to_string()),
            };
            let (Some(code), Some(url)) = (start["code"].as_str(), start["url"].as_str()) else {
                return account.fail("The link page address was invalid.".into());
            };
            account.set(State::Linking { code: code.into(), url: url.into() });
            let _ = open::that(url);
            let deadline = Instant::now() + Duration::from_secs(start["expiresInSeconds"].as_u64().unwrap_or(1800));
            while Instant::now() < deadline {
                std::thread::sleep(Duration::from_secs(2));
                if *cancelled.lock().unwrap() {
                    return;
                }
                match client.send("POST", "/api/auth/device/claim", Some(&json!({"code": code})), None) {
                    Ok(data) => {
                        if let Some((token, name, email)) = parse_claim(&data) {
                            store_token(Some(&token));
                            account.set(State::SignedIn { name: name.clone(), email: email.clone() });
                            return done(name, email);
                        }
                    }
                    Err(Error::Unauthorized) => return account.fail("agterm Teams refused the link.".into()),
                    Err(e) => return account.fail(e.to_string()),
                }
            }
            account.fail("The link expired. Try again.".into());
        });
    }

    pub fn cancel_linking(&self) {
        if let Ok(mut c) = self.cancel.lock() {
            if let Some(flag) = c.take() {
                *flag.lock().unwrap() = true;
            }
        }
        if matches!(self.state(), State::Linking { .. }) {
            self.set(State::SignedOut);
        }
    }

    pub fn sign_out(&self) {
        self.cancel_linking();
        store_token(None);
        self.set(State::SignedOut);
    }

    /// The server rejected the token (revoked on the web): forget it.
    pub fn token_rejected(&self) {
        self.sign_out();
        if let Ok(mut e) = self.last_error.lock() {
            *e = Some("agterm Teams signed this PC out. Sign in again to keep reporting.".into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims() {
        assert_eq!(parse_claim(&json!({"pending": true})), None);
        let done = json!({"token": "tok", "user": {"display_name": "Ana", "email": "a@x"}});
        assert_eq!(parse_claim(&done), Some(("tok".into(), "Ana".into(), Some("a@x".into()))));
        let handle = json!({"token": "tok", "user": {"handle": "ana"}});
        assert_eq!(parse_claim(&handle).unwrap().1, "ana");
        assert_eq!(link_start_body("d", "agterm on PC")["label"], "agterm on PC");
    }
}
