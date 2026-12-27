//! What the self-test shows in the Project Memory and Usage windows.

use super::memory_view::MemoryView;
use crate::spending::{self, Report, Source};
use crate::usage::{Log, Turn};
use crate::{iso, memory, paths};

pub fn memory() -> MemoryView {
    let project = memory::named("C:\\code\\shop", &paths::data_dir().join("selftest-projects"));
    let at = |hours: i64| iso::format(iso::now() - hours * 3_600);
    let entries = serde_json::json!({"entries": [
        {"kind": "decision", "title": "Sessions live in Postgres, not Redis", "binding": true, "updatedAt": at(30), "content": "Redis lost sessions on every deploy. src/auth/store.ts is the only writer."},
        {"kind": "fact", "title": "Run the auth tests one at a time", "updatedAt": at(5), "content": "They share one database schema: npm test -- auth --runInBand"},
        {"kind": "fact", "title": "Stripe's test clock needs a restart after it's moved back", "important": true, "updatedAt": at(70), "content": ""}]});
    let handoffs = serde_json::json!({"sessions": [
        {"title": "Fix login redirect loop", "updatedAt": at(1), "summary": "The login page bounced back to /login after sign-in because ?to= pointed at itself.\nFixed in src/auth/redirect.ts with a test. Left: the same check for magic links."}]});
    let _ = std::fs::create_dir_all(&project.data_dir);
    let _ = std::fs::write(project.data_dir.join("memory.json"), entries.to_string());
    let _ = std::fs::write(project.data_dir.join("handoffs.json"), handoffs.to_string());
    MemoryView::of(Some(project))
}

pub fn report() -> Report {
    let now = iso::now();
    let log = |i: i64, folder: &str, model: &str| {
        let turns = (0..30).filter(|day| (day * 7 + i) % 5 != 0).map(|day| {
            let size = 40_000 + ((day * 37 + i * 11) % 23) as u64 * 9_000;
            Turn { id: format!("{i} {day}"), at: now - day * 86_400, model: model.into(), counts: [size, size / 3, size * 24, size * 2, 0], ..Turn::default() }
        });
        let source = Source { agent: if model.starts_with("gpt") { "codex" } else { "claude" }, path: format!("{i}").into(), subagent: false };
        (source, Log { folder: Some(folder.into()), turns: turns.collect() })
    };
    let logs = [log(1, "C:\\code\\shop", "claude-opus-5"), log(2, "C:\\code\\api", "claude-sonnet-5"), log(3, "/home/me/shop", "gpt-6-sol"), log(4, "/home/me/a-project-with-quite-a-long-folder-name", "claude-haiku-4-5")];
    let window = |name: &str, used: u32, hours: i64| serde_json::json!({"name": name, "used_percent": used, "resets_at": iso::format(now + hours * 3_600)});
    let limits = serde_json::json!({"windows": [window("5 hours", 62, 2), window("7 days", 36, 80)]});
    let mut report = spending::build(&logs, now, iso::local_offset());
    report.limits = Some(limits);
    report
}

/// Gives the stand-in agents a model and a cost, which the sidebar shows.
pub fn spent(app: &super::app::App) {
    let mut found = app.services.facts.found.lock().unwrap();
    for (tab, (model, cost)) in app.tabs.iter().filter(|t| t.agent.is_some()).zip([("claude-opus-5-6", 1.24), ("gpt-6.1-sol", 0.31)]) {
        let usage = crate::usage::Usage { model: Some(model.into()), tokens: 38_000, cost, ..Default::default() };
        found.entry(tab.id.clone()).or_default().usage = Some(usage);
    }
}
