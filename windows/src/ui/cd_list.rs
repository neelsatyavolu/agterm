//! The list under `cd <word>`: Tab (or a click) puts the highlighted folder on the command line,
//! ↑ and ↓ move, Esc hides it until the word changes.

use super::tab::Tab;
use crate::cd_suggest::{argument, query, rank, short, FolderIndex, Place, Style};
use crate::theme::Palette;
use eframe::egui::{self, Align2, Key, Modifiers, Rect, Sense, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

const WIDTH: f32 = 460.0;
const ROW: f32 = 24.0;
const HINT: f32 = 20.0;
const INSET: f32 = 6.0;

#[derive(Default)]
pub struct CdList {
    index: FolderIndex,
    /// How often each folder has been gone to, and where each tab was last.
    visits: HashMap<Option<String>, HashMap<String, u32>>,
    last: HashMap<String, String>,
    shown: Option<Shown>,
    /// The word it was hidden for with Esc.
    dismissed: Option<String>,
}

#[derive(Clone, Default)]
struct Shown {
    tab: String,
    typed: String,
    cwd: String,
    home: String,
    paths: Vec<String>,
    selected: usize,
}

impl CdList {
    /// Counts the folders tabs go to.
    pub fn visit(&mut self, tabs: &[Tab]) {
        self.last.retain(|id, _| tabs.iter().any(|t| t.id == *id));
        for tab in tabs {
            let Some(cwd) = tab.cwd.as_ref().filter(|c| self.last.get(&tab.id) != Some(c)) else { continue };
            self.last.insert(tab.id.clone(), cwd.clone());
            *self.visits.entry(tab.profile.wsl_distro().map(String::from)).or_default().entry(cwd.clone()).or_default() += 1;
        }
    }

    /// Takes its keys before the terminal does.
    pub fn keys(&mut self, ctx: &egui::Context, tab: &Tab) {
        let Some(shown) = self.shown.as_mut().filter(|s| s.tab == tab.id && !tab.shows_chat()) else { return };
        // Typed since the list was drawn: these keys are the shell's.
        let typing = ctx.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Text(_) | egui::Event::Paste(_) | egui::Event::Key { key: Key::Backspace, pressed: true, .. })));
        let waiting = tab.term.last_input.lock().unwrap().is_some_and(|typed| tab.term.last_output.is_none_or(|out| out < typed));
        if typing || waiting {
            return;
        }
        let pressed = |key| ctx.input_mut(|i| i.count_and_consume_key(Modifiers::NONE, key));
        let count = shown.paths.len();
        shown.selected = (shown.selected + pressed(Key::ArrowDown) + pressed(Key::ArrowUp) * (count - 1)) % count;
        if pressed(Key::Escape) > 0 {
            self.dismissed = Some(shown.typed.clone());
            self.shown = None;
        } else if pressed(Key::Tab) > 0 {
            self.pick(tab);
        }
    }

    /// Backspaces over the word, then types the folder.
    fn pick(&mut self, tab: &Tab) {
        let Some(shown) = self.shown.take() else { return };
        let Some(path) = shown.paths.get(shown.selected) else { return };
        let text = argument(path, &shown.home, &shown.cwd, Style::of(&tab.profile.id));
        tab.term.type_bytes([vec![0x7f; shown.typed.chars().count()], text.into_bytes()].concat());
    }

    /// Looks at what's typed, and draws the list by the cursor.
    pub fn show(&mut self, ctx: &egui::Context, tab: &Tab, caret: Option<Rect>, area: Rect, p: &Palette, repaint: &Arc<dyn Fn() + Send + Sync>) {
        self.update(tab, repaint);
        let (Some(shown), Some(caret)) = (self.shown.clone(), caret) else { return };
        let size = Vec2::new(WIDTH.min(area.width() - 8.0), shown.paths.len() as f32 * ROW + HINT + INSET * 2.0);
        let left = caret.min.x - shown.typed.chars().count() as f32 * caret.width() - INSET;
        let below = caret.max.y + 2.0;
        let top = if below + size.y > area.max.y { caret.min.y - 2.0 - size.y } else { below };
        let at = egui::pos2(left.min(area.max.x - size.x - 4.0).max(area.min.x + 4.0), top);
        let clicked = egui::Area::new("cd-list".into()).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            super::style::popup(p).show(ui, |ui| rows(ui, size, &shown, p)).inner
        }).inner;
        if let (Some(row), Some(list)) = (clicked, self.shown.as_mut()) {
            list.selected = row;
            self.pick(tab);
        }
    }

    fn update(&mut self, tab: &Tab, repaint: &Arc<dyn Fn() + Send + Sync>) {
        let style = Style::of(&tab.profile.id);
        let before = if tab.at_prompt && tab.agent.is_none() { tab.term.before_cursor() } else { None };
        let Some(typed) = before.as_deref().and_then(|b| query(b, style)) else {
            (self.shown, self.dismissed) = (None, None);
            return;
        };
        if self.dismissed.as_deref().is_some_and(|d| d != typed) {
            self.dismissed = None;
        }
        if self.dismissed.is_some() {
            self.shown = None;
            return;
        }
        let distro = tab.profile.wsl_distro().map(String::from);
        let home = if tab.home.as_os_str().is_empty() { crate::claude::home() } else { tab.home.clone() };
        let place = Place { distro, home };
        let cwd = tab.cwd.clone().unwrap_or_default();
        let none = HashMap::new();
        let visits = self.visits.get(&place.distro).unwrap_or(&none);
        let visited: Vec<String> = visits.keys().cloned().collect();
        let [here, all] = self.index.folders(&place, &cwd, repaint);
        let paths = rank(typed, style, &cwd, &[&here, &visited, &all], visits);
        let chosen = self.shown.as_ref().and_then(|s| s.paths.get(s.selected));
        let selected = paths.iter().position(|path| Some(path) == chosen).unwrap_or(0);
        self.shown = (!paths.is_empty()).then(|| Shown { tab: tab.id.clone(), typed: typed.into(), home: place.shown(&place.home), cwd, paths, selected });
    }
}

/// The row clicked.
fn rows(ui: &mut egui::Ui, size: Vec2, shown: &Shown, p: &Palette) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let (font, small) = (crate::term::render::mono(13.0), crate::term::render::mono(11.5));
    let mut clicked = None;
    for (i, path) in shown.paths.iter().enumerate() {
        let row = Rect::from_min_size(rect.min + Vec2::new(INSET, INSET + i as f32 * ROW), Vec2::new(size.x - INSET * 2.0, ROW));
        let response = ui.interact(row, ui.id().with(i), Sense::click());
        if response.clicked() {
            clicked = Some(i);
        }
        let mut right = row.max.x - 8.0;
        if i == shown.selected {
            ui.painter().rect_filled(row, 4.0, p.selection());
            right = ui.painter().text(egui::pos2(right, row.center().y), Align2::RIGHT_CENTER, "Tab", small.clone(), p.fg2()).min.x - 10.0;
        } else if response.hovered() {
            ui.painter().rect_filled(row, 4.0, p.hover());
        }
        let text = |text: String, font: &egui::FontId, color, width: f32| {
            let mut job = egui::text::LayoutJob::simple_singleline(text, font.clone(), color);
            job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
            ui.fonts(|f| f.layout_job(job))
        };
        let (parent, name) = path.rsplit_once(['/', '\\']).unwrap_or(("", path));
        let name = text(name.into(), &font, p.fg.color(), size.x * 0.55);
        let after = row.min.x + 8.0 + name.size().x + 10.0;
        let parent = text(short(parent, &shown.home), &small, p.fg3(), right - after);
        ui.painter().galley(egui::pos2(row.min.x + 8.0, row.center().y - name.size().y / 2.0), name, p.fg.color());
        ui.painter().galley(egui::pos2(after, row.center().y - parent.size().y / 2.0), parent, p.fg3());
    }
    ui.painter().text(rect.left_bottom() + Vec2::new(INSET + 8.0, -INSET), Align2::LEFT_BOTTOM, "↑↓ choose · Tab fills it in · Esc hides", small, p.fg3());
    clicked
}
