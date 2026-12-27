//! Hands a tab's conversation to another agent: writes it to a file and starts the other agent in a
//! new tab, told to read it and carry on. As the Mac app's `Handoff.swift` and `HandoffWriter.swift`.

use crate::agents::AgentKind;
use crate::chat::{read::Feed, Entry, Row, Status};
use crate::hub::{Hub, TabInfo, UiRequest};
use crate::{agents, paths, tabs_api};
use std::path::{Path, PathBuf};

/// Briefs kept per folder.
const KEEP: usize = 20;
const MAX: usize = 40_000;
const SCREEN_LINES: usize = 600;

fn title(agent: &str) -> &str {
    agents::ALL.iter().find(|k| k.id == agent).map_or(agent, |k| k.title)
}

/// Writes the brief and opens the tab. Reads files and waits for the window, so not for the UI thread.
/// `conversation` is the agent's conversation file, when agterm knows it.
pub fn start(hub: &Hub, tab: &TabInfo, conversation: Option<PathBuf>, to: &AgentKind) -> Result<(), String> {
    let from = tab.agent.as_deref().ok_or("There's no agent in this tab to hand off.")?;
    let mut feed = Feed::default();
    let read = conversation.and_then(|path| feed.read(from, &path, &tab.cwd));
    let talked = read.is_some() && feed.entries.iter().any(|e| matches!(e.row, Row::User(_)));
    let body = if talked { conversation_text(&feed.entries, MAX) } else { screen_text(&hub.read(&tab.tab_id, SCREEN_LINES).unwrap_or_default(), MAX) };
    let branch = tab.branch.as_ref().map(|b| format!("\n- Branch: {b}")).unwrap_or_default();
    let brief = format!(
        "# Handoff from {}\n\nAnother agent was working on this task. Its conversation is below; the files may have changed since.\n\n- Folder: {}{branch}\n\n{body}",
        title(from), tab.cwd
    );
    let file = save(tab, &format!("{from}-to-{}", to.id), &brief).map_err(|e| format!("Couldn't save the handoff: {e}"))?;
    let prompt = format!(
        "You're taking over a task from {}. Read {file} for the conversation so far, check the current state of the files, then continue with the latest request. Don't redo finished steps.",
        title(from)
    );
    let command = tabs_api::agent_line(to.id, Some(&prompt), tab.wsl_distro.is_some())?;
    hub.ask_ui(UiRequest::Open { like: tab.tab_id.clone(), cwd: tab.cwd.clone(), command: Some(command), title: None, focus: true }).map(|_| ())
}

/// Saves the brief in the repo's git folder, where it's never committed, or in agterm's data folder.
/// Returns its path as the tab's agent opens it.
fn save(tab: &TabInfo, name: &str, brief: &str) -> std::io::Result<String> {
    let open = |path: &str| tab.wsl_distro.as_ref().map_or_else(|| PathBuf::from(path), |d| paths::from_wsl(path, d));
    let root = Path::new(&tab.cwd).ancestors().map(|d| d.to_string_lossy().into_owned()).find(|d| open(d).join(".git").is_dir());
    let name = format!("{}-{name}.md", crate::iso::now());
    let (dir, shown) = match &root {
        Some(root) if tab.wsl_distro.is_some() => (open(root).join(".git/agterm/handoffs"), format!("{}/.git/agterm/handoffs/{name}", root.trim_end_matches('/'))),
        Some(root) => {
            let dir = Path::new(root).join(".git").join("agterm").join("handoffs");
            (dir.clone(), dir.join(&name).to_string_lossy().into_owned())
        }
        None => {
            let dir = paths::data_dir().join("handoffs");
            let file = dir.join(&name);
            let wsl = tab.wsl_distro.as_ref().and_then(|_| paths::to_wsl_path(&file));
            (dir, wsl.unwrap_or_else(|| file.to_string_lossy().into_owned()))
        }
    };
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join(&name), brief)?;
    // Names start with the time, so the oldest sort first.
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)?.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "md")).collect();
    old.sort();
    old.iter().take(old.len().saturating_sub(KEEP)).for_each(|p| drop(std::fs::remove_file(p)));
    Ok(shown)
}

fn block(entry: &Entry) -> Option<String> {
    let said = |who: &str, text: &str| (!text.trim().is_empty()).then(|| format!("### {who}\n\n{}\n", text.trim()));
    match &entry.row {
        Row::User(text) => said("User", text),
        Row::Reply(text) => said("Agent", text),
        Row::Step(step) => {
            let (added, removed) = step.counts();
            let lines = if added + removed > 0 { format!(" (+{added} -{removed})") } else { String::new() };
            let failed = if step.status == Status::Failed { ", failed" } else { "" };
            Some(format!("- {} {}{lines}{failed}", step.verb, step.subject.trim()))
        }
        Row::Thinking(_) | Row::Interrupted => None,
    }
}

/// Cuts the middle out of a text that's too long.
fn cut(text: &str, limit: usize) -> String {
    let count = text.chars().count();
    if count <= limit {
        return text.into();
    }
    let half = limit.saturating_sub(12) / 2;
    let (start, end): (String, String) = (text.chars().take(half).collect(), text.chars().skip(count - half).collect());
    format!("{start}\n[… cut …]\n{end}")
}

/// The conversation as markdown: when it's too long, the first request and as many of the latest
/// rows as fit.
fn conversation_text(entries: &[Entry], limit: usize) -> String {
    let blocks: Vec<String> = entries.iter().filter_map(block).collect();
    let length = |s: &String| s.chars().count() + 1;
    let heading = "## Conversation\n\n";
    if blocks.iter().map(length).sum::<usize>() <= limit {
        return format!("{heading}{}", blocks.join("\n"));
    }
    let first = blocks.iter().position(|b| b.starts_with("### User")).unwrap_or(0);
    let task = cut(&blocks[first], limit / 3);
    let mut room = limit - length(&task);
    let mut latest: Vec<String> = Vec::new();
    for text in blocks[first + 1..].iter().rev() {
        // The newest row is kept even when it has to be cut.
        let text = if latest.is_empty() { cut(text, room.saturating_sub(1)) } else { text.clone() };
        if length(&text) > room {
            break;
        }
        room -= length(&text);
        latest.insert(0, text);
    }
    let left = blocks.len() - first - 1 - latest.len();
    format!("{heading}{task}\n_… {left} earlier steps left out …_\n\n{}", latest.join("\n"))
}

fn screen_text(screen: &str, limit: usize) -> String {
    let skip = screen.chars().count().saturating_sub(limit);
    let end: String = screen.chars().skip(skip).collect();
    format!("## The end of the terminal\n\nThe agent's conversation couldn't be read, so this is what its tab showed.\n\n```\n{end}\n```\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(row: Row) -> Entry {
        Entry { row, at: None }
    }

    #[test]
    fn keeps_the_task_and_the_latest_rows() {
        let mut entries = vec![said(Row::User("Fix the login loop".into())), said(Row::Thinking("hmm".into()))];
        entries.extend((0..500).map(|i| said(Row::Reply(format!("step number {i} of the work")))));
        let whole = conversation_text(&entries[..3], 40_000);
        assert_eq!(whole, "## Conversation\n\n### User\n\nFix the login loop\n\n### Agent\n\nstep number 0 of the work\n");
        let short = conversation_text(&entries, 2_000);
        assert!(short.contains("Fix the login loop") && short.contains("number 499") && !short.contains("number 100 "));
        assert!(short.contains("earlier steps left out") && short.chars().count() < 2_100);
    }

    #[test]
    fn opens_a_tab_told_to_read_the_brief() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".git")).unwrap();
        let hub = Hub::new();
        let tab = TabInfo { tab_id: "a".into(), agent: Some("claude".into()), cwd: dir.path().to_string_lossy().into_owned(), branch: Some("main".into()), ..Default::default() };
        hub.update(vec![tab.clone()], Default::default());
        let asking = hub.clone();
        let codex = agents::ALL.iter().find(|k| k.id == "codex").unwrap();
        let window = std::thread::spawn(move || start(&asking, &tab, None, codex));
        let (request, reply) = loop {
            if let Some(found) = hub.next_request() {
                break found;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let UiRequest::Open { like, command: Some(command), focus: true, .. } = request else { panic!("{request:?}") };
        assert!(like == "a" && command.contains("codex"), "{command}");
        reply.send(Ok("b".into())).unwrap();
        window.join().unwrap().unwrap();
        let brief = std::fs::read_dir(dir.path().join(".git/agterm/handoffs")).unwrap().flatten().next().unwrap().path();
        let brief = std::fs::read_to_string(brief).unwrap();
        assert!(brief.starts_with("# Handoff from Claude Code") && brief.contains("- Branch: main"), "{brief}");
    }

    #[test]
    fn saves_in_the_git_folder_and_keeps_twenty() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git/agterm/handoffs")).unwrap();
        std::fs::create_dir_all(dir.path().join("src")).unwrap();
        for i in 0..25 {
            std::fs::write(dir.path().join(format!(".git/agterm/handoffs/1{i:03}-old.md")), "").unwrap();
        }
        let tab = TabInfo { cwd: dir.path().join("src").to_string_lossy().into_owned(), ..Default::default() };
        let file = save(&tab, "claude-to-codex", "brief").unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "brief");
        assert_eq!(std::fs::read_dir(dir.path().join(".git/agterm/handoffs")).unwrap().count(), KEEP);
    }
}
