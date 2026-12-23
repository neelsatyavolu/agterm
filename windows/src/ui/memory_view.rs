//! Project Memory (command palette): what agents saved for the repo of the tab you're in, and its
//! latest handoffs, read from the MCP server's store.

use super::sheet::{self, small};
use crate::digest::{self, Entry, Handoff};
use crate::memory::{self, Project};
use crate::theme::Palette;
use crate::{iso, paths};
use eframe::egui::{Align, Layout, RichText, Ui};
use std::path::Path;

const HANDOFFS: usize = 20;

pub struct MemoryView {
    project: Option<Project>,
    /// The repo's folder name.
    name: String,
    entries: Vec<Entry>,
    handoffs: Vec<Handoff>,
}

/// The project of a tab in `cwd`, on Windows or in a WSL distro (where the MCP server names a repo
/// `<distro>:<path>`).
pub fn project_of(cwd: &str, distro: Option<&str>, projects: &Path) -> Option<Project> {
    let Some(distro) = distro else {
        return memory::project(Path::new(cwd), projects, |d| d.join(".git").exists());
    };
    let mut dir = cwd.trim_end_matches('/');
    while !dir.is_empty() {
        if paths::from_wsl(dir, distro).join(".git").exists() {
            return Some(memory::named(&format!("{distro}:{dir}"), projects));
        }
        dir = dir.rsplit_once('/')?.0;
    }
    None
}

impl MemoryView {
    pub fn of(project: Option<Project>) -> MemoryView {
        let name = project.as_ref().map(|p| p.repo.to_string_lossy().rsplit(['/', '\\']).next().unwrap_or_default().to_string()).unwrap_or_default();
        let mut view = MemoryView { project, name, entries: Vec::new(), handoffs: Vec::new() };
        view.read();
        view
    }

    fn read(&mut self) {
        let Some(project) = &self.project else { return };
        self.entries = digest::entries(&project.data_dir);
        self.handoffs = digest::handoffs(&project.data_dir);
    }

    /// False once it's closed.
    pub fn show(&mut self, ctx: &eframe::egui::Context, p: &Palette) -> bool {
        let (mut again, mut folder) = (false, false);
        let has_store = self.project.as_ref().is_some_and(|p| p.data_dir.exists());
        let open = sheet::show(ctx, p, "Project memory", |ui| {
            if self.project.is_some() {
                again = ui.button("Read again").clicked();
            }
            folder = has_store && ui.button("Open folder").clicked();
        }, |ui| self.body(ui, p));
        if again {
            self.read();
        }
        if let Some(project) = self.project.as_ref().filter(|_| folder) {
            let _ = open::that_detached(&project.data_dir);
        }
        open
    }

    fn body(&self, ui: &mut Ui, p: &Palette) {
        if self.project.is_none() {
            small(ui, "This tab's folder isn't in a git repo, so agents started here have no project memory.", p.fg2());
            return;
        }
        small(ui, format!("What agents saved for {}. Every agent that starts in this repo sees it.", self.name), p.fg3());
        ui.add_space(12.0);
        sheet::heading(ui, p, "Saved", self.entries.len());
        if self.entries.is_empty() {
            small(ui, "Nothing saved yet. Agents save decisions, gotchas and conventions here as they learn them.", p.fg3());
        }
        for (i, entry) in self.entries.iter().enumerate() {
            let weight = if entry.binding { " · binding" } else if entry.important { " · important" } else { "" };
            let label = format!("{}{weight} · {}", capitalized(&entry.kind), date(&entry.updated));
            item(ui, p, i > 0, &entry.title, &label, &entry.content);
        }
        ui.add_space(16.0);
        sheet::heading(ui, p, "Latest handoffs", self.handoffs.len());
        if self.handoffs.is_empty() {
            small(ui, "No handoffs yet. An agent writes one when it finishes work that changed files.", p.fg3());
        }
        for (i, handoff) in self.handoffs.iter().take(HANDOFFS).enumerate() {
            item(ui, p, i > 0, &handoff.title, &date(&handoff.updated), &handoff.summary);
        }
    }
}

fn item(ui: &mut Ui, p: &Palette, divided: bool, title: &str, label: &str, text: &str) {
    ui.add_space(5.0);
    if divided {
        ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), eframe::egui::Stroke::new(1.0, p.border()));
        ui.add_space(8.0);
    }
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.label(RichText::new(label).size(11.5).color(p.fg3()));
        ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
            ui.add(eframe::egui::Label::new(RichText::new(title).font(sheet::strong(13.0)).color(p.fg.color())).wrap());
        });
    });
    if !text.is_empty() {
        small(ui, text, p.fg2());
    }
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// "Dec 23, 2:14" on this PC's clock.
fn date(text: &str) -> String {
    let Some(at) = iso::parse(text) else { return text.chars().take(10).collect() };
    let local = iso::format(at + iso::local_offset());
    format!("{}, {}", iso::day_text(&local), local[11..16].trim_start_matches('0').replacen(':', if local[11..13] == *"00" { "0:" } else { ":" }, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repo_and_reads_its_store() {
        let dir = tempfile::tempdir().unwrap();
        let (repo, projects) = (dir.path().join("shop"), dir.path().join("projects"));
        std::fs::create_dir_all(repo.join("src")).unwrap();
        assert!(project_of(&repo.to_string_lossy(), None, &projects).is_none());
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        let project = project_of(&repo.join("src").to_string_lossy(), None, &projects).unwrap();
        std::fs::create_dir_all(&project.data_dir).unwrap();
        std::fs::write(project.data_dir.join("memory.json"), r#"{"entries":[{"kind":"fact","title":"T","content":"line 1\nline 2","updatedAt":"2026-12-22T10:00:00.000Z"}]}"#).unwrap();
        let view = MemoryView::of(Some(project));
        assert_eq!((view.name.as_str(), view.entries.len(), view.entries[0].content.as_str()), ("shop", 1, "line 1\nline 2"));
        assert_eq!(capitalized("decision"), "Decision");
    }
}
