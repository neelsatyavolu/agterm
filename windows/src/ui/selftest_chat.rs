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

pub fn conversation() -> String {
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
    lines[2]["message"]["model"] = json!("claude-opus-5-5");
    lines[2]["message"]["usage"] = json!({"input_tokens": 1200, "output_tokens": 800, "cache_read_input_tokens": 40_000, "cache_creation_input_tokens": 0});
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

/// Shows the conversation named by AGTERM_CHAT_FILE, "<agent>:<file>".
pub fn show_file(app: &mut App, theme: ThemeId) {
    let named = std::env::var("AGTERM_CHAT_FILE").unwrap_or_default();
    let Some((agent, path)) = named.split_once(':') else { return };
    app.settings.theme = theme;
    app.selected = 0;
    let mut chat = Chat::default();
    chat.fixture = Some((agent.into(), path.into()));
    app.tabs[0].chat = Some(Box::new(chat));
}

const SAID: &str = "sent from the chat";

/// Types a message into a tab's chat and presses Enter.
pub fn send_to(app: &mut App, ctx: &egui::Context, tab: usize, text: &str) {
    app.selected = tab;
    app.tabs[tab].chat = Some(Box::default());
    app.presses.extend([egui::Event::Text(text.into()), press(egui::Key::Enter)]);
    ctx.request_repaint();
}

pub fn press(key: egui::Key) -> egui::Event {
    egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }
}

/// Types into the first tab's chat, which opens the `/` or `@` menu.
pub fn type_in(app: &mut App, ctx: &egui::Context, theme: ThemeId, text: &str) {
    show(app, theme, false, false);
    app.presses.push(egui::Event::Text(text.into()));
    ctx.request_repaint();
}

/// Fills in the menu's second row.
pub fn choose_second(app: &mut App, ctx: &egui::Context) {
    app.settings.theme = ThemeId::Ink;
    app.presses.extend([press(egui::Key::ArrowDown), press(egui::Key::Tab)]);
    ctx.request_repaint();
}

/// Drops a file whose name has a space after the message so far.
pub fn drop_file(app: &mut App, ctx: &egui::Context) {
    let path = std::env::temp_dir().join("a screenshot.png");
    app.dropping.push(egui::DroppedFile { path: Some(path), ..Default::default() });
    ctx.request_repaint();
}

pub fn send(app: &mut App, ctx: &egui::Context) {
    send_to(app, ctx, 1, SAID);
}

/// Asks the real agent (AGTERM_CHAT_LIVE) for one word.
pub fn ask_live(app: &mut App, ctx: &egui::Context) {
    // Never answers a trust or update prompt.
    if crate::prompt::is_visible(&app.tabs[0].term.screen_lines()) {
        app.services.problems.push("The agent is asking something, so nothing was sent.".into());
        return;
    }
    send_to(app, ctx, 0, "Reply with only the word quagga, in bold.");
}

/// The WSL tab's conversation, read from Windows.
pub fn show_wsl(app: &mut App) {
    if let Some(i) = app.tabs.iter().position(|t| t.profile.wsl_distro().is_some()) {
        app.selected = i;
        app.tabs[i].chat = Some(Box::default());
    }
}

/// Whether the shown chat still waits for its conversation.
pub fn is_loading(app: &App) -> bool {
    let live = std::env::var_os("AGTERM_CHAT_LIVE").is_some();
    app.tabs.get(app.selected).is_some_and(|t| t.chat.as_ref().is_some_and(|c| {
        if live { !c.has_reply("quagga") || t.status == crate::wire::Status::Working } else { ((c.fixture.is_some() || t.facts.path.is_some()) && !c.is_loaded()) || c.menu.is_reading() }
    }))
}

/// Whether the chat's answer and message reached the agents' terminals.
pub fn typed(app: &App) -> Value {
    let shows = |agent: &str, text: &str| app.tabs.iter().find(|t| t.agent == Some(agent)).is_some_and(|t| (t.term.link().read)(2000).contains(text));
    json!({"answered": shows("claude", "\n3"), "refused": !shows("claude", "while it asks"), "sent": shows("codex", SAID), "replied": app.tabs.first().and_then(|t| t.chat.as_ref()).is_some_and(|c| c.has_reply("quagga")), "loaded": app.tabs.iter().map(|t| t.chat.as_ref().is_some_and(|c| c.is_loaded())).collect::<Vec<_>>()})
}
