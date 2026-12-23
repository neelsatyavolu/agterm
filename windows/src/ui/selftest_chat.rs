//! The conversation the self-test shows in the chat view, in Claude Code's format.

use super::app::App;
use super::chat::Chat;
use crate::theme::ThemeId;
use serde_json::{json, Value};

fn user(content: Value, at: u32) -> Value {
    json!({"type": "user", "timestamp": format!("2026-12-22T10:{:02}:{:02}Z", at / 60, at % 60), "message": {"content": content}})
}

fn agent(content: Value, at: u32) -> Value {
    json!({"type": "assistant", "timestamp": format!("2026-12-22T10:{:02}:{:02}Z", at / 60, at % 60), "message": {"content": [content]}})
}

fn call(id: &str, name: &str, input: Value) -> Value {
    agent(json!({"type": "tool_use", "id": id, "name": name, "input": input}), 20)
}

fn result(id: &str, output: &str, failed: bool) -> Value {
    user(json!([{"type": "tool_result", "tool_use_id": id, "content": output, "is_error": failed}]), 30)
}

const ANSWER: &str = "Fixed. `afterSignIn` passed `?to=` straight to `next()`, so a link like `/login?to=/login` sent a signed-in user back to the form.\n\n- Falls back to `/` when `to` is missing\n- Ignores `to` when it points at `/login`\n\n### How it behaves now\n\n| Link | Goes to |\n|---|---|\n| `/login` | `/` |\n| `/login?to=/account` | `/account` |\n\n```ts\nif (to.startsWith(\"/login\")) return next(\"/\")\n```\n\n**All 14 auth tests pass**, including two new ones. The rule is in [the router's guide](https://example.com/guide).";

fn conversation() -> String {
    let patch = json!([{"oldStart": 19, "newStart": 19, "lines": ["   const url = new URL(req.url)", "-  return next(url.searchParams.get(\"to\"))", "+  // Never send a signed-in user back to the form.", "+  const to = url.searchParams.get(\"to\") ?? \"/\"", "+  if (to.startsWith(\"/login\")) return next(\"/\")", "+  return next(to)", " }"]}]);
    let mut edited = result("3", "ok", false);
    edited["toolUseResult"] = json!({"structuredPatch": patch});
    let mut lines = vec![
        user(json!("the login page bounces back to /login after sign-in"), 0),
        agent(json!({"type": "thinking", "thinking": "The callback may trust the query string."}), 4),
        agent(json!({"type": "text", "text": "I'll trace the redirect. Reading the session middleware first."}), 6),
        call("1", "Read", json!({"file_path": "src/auth/session.ts"})), result("1", "84 lines", false),
        call("2", "Grep", json!({"pattern": "next\\("})), result("2", "3 matches", false),
        call("3", "Edit", json!({"file_path": "src/auth/redirect.ts", "old_string": "a", "new_string": "b"})), edited.clone(),
        call("4", "Bash", json!({"command": "npm test -- auth"})), result("4", "14 passed (1.2 s)", false),
        agent(json!({"type": "text", "text": ANSWER}), 72),
        user(json!("now do the same for sign-out, and check that the session cookie is cleared"), 90),
        agent(json!({"type": "text", "text": "Sign-out has the same callback. Fixing the guard there too:"}), 94),
        call("5", "Read", json!({"file_path": "src/auth/signout.ts"})), result("5", "31 lines", false),
        call("3", "Edit", json!({"file_path": "src/auth/signout.ts", "old_string": "a", "new_string": "b"})), edited,
        call("6", "Bash", json!({"command": "npm test -- signout"})), result("6", "expected cookie to be cleared\n1 failed, 3 passed", true),
        call("7", "mcp__agterm__memory_add", json!({"title": "Sign-out keeps its cookie on Safari"})), result("7", "saved", false),
    ];
    lines.push(call("8", "Bash", json!({"command": "npm test -- auth"})));
    lines.iter().map(|l| format!("{l}\n")).collect()
}

/// Shows it in the first tab.
pub fn show(app: &mut App, theme: ThemeId, open: bool, start: bool) {
    let path = std::env::temp_dir().join(format!("agterm-chat-{}.jsonl", std::process::id()));
    let _ = std::fs::write(&path, conversation());
    app.settings.theme = theme;
    app.selected = 0;
    let mut chat = Chat::default();
    chat.fixture = Some(("claude".into(), path));
    chat.to_start = start;
    if open {
        chat.open_all();
        chat.draft = "also rename the helper\nand update its tests".into();
    }
    app.tabs[0].chat = Some(Box::new(chat));
}

const SAID: &str = "sent from the chat";

/// Types a message into the second tab's chat and presses Enter.
pub fn send(app: &mut App, ctx: &egui::Context) {
    app.selected = 1;
    app.tabs[1].chat = Some(Box::default());
    let press = |key| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE };
    app.presses.extend([egui::Event::Text(SAID.into()), press(egui::Key::Enter)]);
    ctx.request_repaint();
}

/// Whether the chat's answer and message reached the agents' terminals.
pub fn typed(app: &App) -> Value {
    let shows = |tab: usize, text: &str| app.tabs.get(tab).is_some_and(|t| (t.term.link().read)(2000).lines().any(|l| l.trim_end().ends_with(text)));
    json!({"answered": shows(0, "3"), "sent": shows(1, SAID)})
}
