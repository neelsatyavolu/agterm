//! Calls to agterm Teams: JSON in, the `{ok, data, error}` envelope unwrapped. Base URL
//! https://teams.agterm.dev, or AGTERM_TEAMS_URL.

use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// The server no longer accepts this device's token.
    Unauthorized,
    Message(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unauthorized => write!(f, "agterm Teams no longer accepts this PC's sign-in."),
            Error::Message(m) => write!(f, "{m}"),
        }
    }
}

pub fn base_url() -> String {
    std::env::var("AGTERM_TEAMS_URL").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| "https://teams.agterm.dev".into())
        .trim_end_matches('/')
        .to_string()
}

/// The envelope's `data`, or the server's error.
pub fn unwrap_envelope(status: u16, body: &str) -> Result<Value, Error> {
    if status == 401 {
        return Err(Error::Unauthorized);
    }
    let Ok(envelope) = serde_json::from_str::<Value>(body) else {
        return Err(Error::Message(format!("Unexpected reply from agterm Teams (HTTP {status}).")));
    };
    if envelope.get("ok").and_then(Value::as_bool) == Some(true) {
        if let Some(data) = envelope.get("data") {
            return Ok(data.clone());
        }
    }
    let message = envelope.get("error").and_then(Value::as_str).map(String::from);
    Err(Error::Message(message.unwrap_or_else(|| format!("agterm Teams refused the request (HTTP {status}).")) ))
}

pub struct Client {
    agent: ureq::Agent,
    base: String,
}

impl Default for Client {
    fn default() -> Self {
        Self::new(base_url())
    }
}

impl Client {
    pub fn new(base: String) -> Self {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(30)).build();
        Self { agent, base }
    }

    /// Any method; `body` None sends none.
    pub fn send(&self, method: &str, path: &str, body: Option<&Value>, token: Option<&str>) -> Result<Value, Error> {
        let mut request = self.agent.request(method, &format!("{}{path}", self.base)).set("X-Client", "agterm-windows");
        if let Some(token) = token {
            request = request.set("Authorization", &format!("Bearer {token}"));
        }
        let result = match body {
            Some(body) => request.send_json(body.clone()),
            None => request.call(),
        };
        let (status, text) = match result {
            Ok(response) => (response.status(), response.into_string().unwrap_or_default()),
            Err(ureq::Error::Status(code, response)) => (code, response.into_string().unwrap_or_default()),
            Err(e) => return Err(Error::Message(format!("Couldn't reach agterm Teams: {e}"))),
        };
        unwrap_envelope(status, &text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unwraps_the_envelope() {
        assert_eq!(unwrap_envelope(200, r#"{"ok":true,"data":{"a":1}}"#).unwrap()["a"], 1);
        assert_eq!(unwrap_envelope(400, r#"{"ok":false,"error":"Too long."}"#), Err(Error::Message("Too long.".into())));
        assert_eq!(unwrap_envelope(401, ""), Err(Error::Unauthorized));
        assert!(matches!(unwrap_envelope(502, "<html>"), Err(Error::Message(m)) if m.contains("HTTP 502")));
    }
}
