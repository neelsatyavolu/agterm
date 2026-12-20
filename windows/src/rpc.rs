//! The local socket consult calls (`AGTERM_TEAM_SOCK`): one request per connection, the shape of
//! `Sources/AgTermSessionKit/LineRPCServer.swift`. The client writes `{id, method, params}` and a
//! newline; the server answers `{id, result}` or `{id, error: {message}}` and a newline, then
//! closes. A named pipe on Windows, a Unix socket elsewhere.

use interprocess::local_socket::{prelude::*, GenericFilePath, ListenerOptions};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::sync::Arc;

pub const MAX_REQUEST_BYTES: u64 = 256 * 1024;

/// Answers one call; may block (machine.ask waits for another machine's answer).
pub type Handler = Arc<dyn Fn(&str, &Map<String, Value>) -> Result<Value, String> + Send + Sync>;

pub struct Request {
    pub id: Value,
    pub method: Option<String>,
    pub params: Map<String, Value>,
}

pub fn parse(line: &[u8]) -> Request {
    let Ok(Value::Object(object)) = serde_json::from_slice::<Value>(line) else {
        return Request { id: Value::Null, method: None, params: Map::new() };
    };
    let method = object.get("method").and_then(Value::as_str).filter(|m| !m.is_empty()).map(String::from);
    let params = object.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    Request { id: object.get("id").cloned().unwrap_or(Value::Null), method, params }
}

pub fn encode(id: &Value, result: &Result<Value, String>) -> Vec<u8> {
    let reply = match result {
        Ok(value) => json!({"id": id, "result": value}),
        Err(message) => json!({"id": id, "error": {"message": message}}),
    };
    let mut data = serde_json::to_vec(&reply).unwrap_or_else(|_| br#"{"error":{"message":"bad reply"}}"#.to_vec());
    data.push(b'\n');
    data
}

/// Reads one request line and answers it.
pub fn answer<S: Read + Write>(stream: S, handler: &Handler) {
    let mut reader = BufReader::new(stream);
    let mut line = Vec::new();
    if reader.by_ref().take(MAX_REQUEST_BYTES).read_until(b'\n', &mut line).is_err() || !line.ends_with(b"\n") {
        return;
    }
    let request = parse(&line);
    let result = match &request.method {
        Some(method) => handler(method, &request.params),
        None => Err("Expected {id, method, params}.".into()),
    };
    let stream = reader.get_mut();
    let _ = stream.write_all(&encode(&request.id, &result));
    let _ = stream.flush();
}

/// Listens on `name` on a background thread, a thread per connection.
pub fn serve(name: &str, handler: Handler) -> std::io::Result<()> {
    #[cfg(unix)]
    if let Some(dir) = std::path::Path::new(name).parent() {
        std::fs::create_dir_all(dir)?;
    }
    let listener = ListenerOptions::new().name(name.to_fs_name::<GenericFilePath>()?).try_overwrite(true).create_sync()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Only this user may connect.
        let _ = std::fs::set_permissions(name, std::fs::Permissions::from_mode(0o600));
    }
    std::thread::Builder::new().name("team-socket".into()).spawn(move || {
        for conn in listener.incoming().flatten() {
            let handler = handler.clone();
            let _ = std::thread::Builder::new().name("team-call".into()).spawn(move || answer(conn, &handler));
        }
    })?;
    Ok(())
}

/// One call to a running server, for tests and the self-test.
pub fn call(name: &str, method: &str, params: Value) -> Result<Value, String> {
    let mut stream = interprocess::local_socket::Stream::connect(name.to_fs_name::<GenericFilePath>().map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let line = serde_json::to_vec(&json!({"id": 1, "method": method, "params": params})).map_err(|e| e.to_string())?;
    stream.write_all(&line).and_then(|_| stream.write_all(b"\n")).map_err(|e| e.to_string())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply).map_err(|e| e.to_string())?;
    let value: Value = serde_json::from_str(&reply).map_err(|e| e.to_string())?;
    match value.get("error") {
        Some(err) => Err(err["message"].as_str().unwrap_or("error").to_string()),
        None => Ok(value["result"].clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_requests() {
        let r = parse(br#"{"id":7,"method":"sessions.list","params":{"callerPid":12}}"#);
        assert_eq!(r.id, json!(7));
        assert_eq!(r.method.as_deref(), Some("sessions.list"));
        assert_eq!(r.params["callerPid"], 12);
        assert!(parse(b"nope").method.is_none());
        assert!(parse(br#"{"id":1,"method":""}"#).method.is_none());
    }

    #[test]
    fn encodes_results_and_errors() {
        assert_eq!(encode(&json!(1), &Ok(json!({"a": 1}))), b"{\"id\":1,\"result\":{\"a\":1}}\n".to_vec());
        let err = String::from_utf8(encode(&json!("x"), &Err("no".into()))).unwrap();
        assert_eq!(err, "{\"error\":{\"message\":\"no\"},\"id\":\"x\"}\n");
    }

    #[test]
    fn serves_over_a_real_socket() {
        let dir = tempfile::tempdir().unwrap();
        #[cfg(unix)]
        let name = dir.path().join("t.sock").to_string_lossy().into_owned();
        #[cfg(windows)]
        let name = format!(r"\\.\pipe\agterm-test-{}", uuid::Uuid::new_v4());
        let handler: Handler = Arc::new(|method, params| match method {
            "echo" => Ok(Value::Object(params.clone())),
            _ => Err(format!("agterm doesn't know {method}.")),
        });
        serve(&name, handler).unwrap();
        assert_eq!(call(&name, "echo", json!({"x": 1})).unwrap(), json!({"x": 1}));
        assert_eq!(call(&name, "nope", json!({})).unwrap_err(), "agterm doesn't know nope.");
        drop(dir);
    }
}
