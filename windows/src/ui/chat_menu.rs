//! The list above the chat's message box: commands while you type `/name`, files while you type
//! `@path`. The lists are read on a thread and kept for a while.

use super::markdown::{self, font};
use super::tabbar::fit;
use crate::chat::{commands, files};
use crate::theme::Palette;
use egui::{Align2, CursorIcon, Key, Modifiers, Sense, Ui, Vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SHOWN: usize = 8;
const KEPT: Duration = Duration::from_secs(20);

/// Whose commands and files to list.
#[derive(Clone, PartialEq)]
pub struct Place {
    pub agent: String,
    pub cwd: String,
    pub home: PathBuf,
    pub distro: Option<String>,
}

impl Place {
    fn open(&self, path: &str) -> PathBuf {
        self.distro.as_ref().map_or_else(|| PathBuf::from(path), |d| crate::paths::from_wsl(path, d))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Commands,
    Files,
}

struct Row {
    title: String,
    about: String,
    /// The whole message with this row chosen, and whether Enter sends it at once.
    text: String,
    sends: bool,
}

#[derive(Default)]
struct Lists {
    place: Option<Place>,
    commands: Option<(Instant, Arc<Vec<commands::Command>>)>,
    files: Option<(Instant, Arc<Vec<String>>)>,
    reading: bool,
}

#[derive(Default)]
pub struct Menu {
    lists: Arc<Mutex<Lists>>,
    rows: Vec<Row>,
    index: usize,
    /// The text the rows are for, and the text you closed the menu on.
    shown_for: Option<(String, usize)>,
    /// When the list the rows came from was read.
    shown_from: Option<Instant>,
    closed_for: Option<String>,
}

/// What a key or click in the menu did.
pub enum Picked {
    Fill(String),
    Send(String),
}

impl Menu {
    pub fn is_open(&self) -> bool {
        !self.rows.is_empty()
    }

    /// Whether a list is still being read (self-test).
    pub fn is_reading(&self) -> bool {
        self.lists.lock().unwrap().reading
    }

    /// Finds the rows for the message as typed so far.
    pub fn update(&mut self, text: &str, caret: usize, place: &Place, repaint: &Arc<dyn Fn() + Send + Sync>) {
        let mention = files::query(text, caret);
        let command = commands::query(text);
        if self.closed_for.as_deref() != Some(text) {
            self.closed_for = None;
        }
        let kind = if command.is_some() { Kind::Commands } else { Kind::Files };
        if (command.is_none() && mention.is_none()) || self.closed_for.is_some() {
            self.rows.clear();
            self.shown_for = None;
            return;
        }
        let from = self.read(kind, place, repaint);
        let key = (text.to_string(), caret);
        if from == self.shown_from && self.shown_for.as_ref() == Some(&key) {
            return;
        }
        let lists = self.lists.lock().unwrap();
        self.rows = match (command, mention) {
            (Some(query), _) => lists.commands.iter().flat_map(|(_, all)| commands::matches(query, all))
                .map(|c| Row { title: format!("/{}", c.name), text: format!("/{}", c.name), about: c.about, sends: true }).collect(),
            (None, Some((query, start))) => lists.files.iter().flat_map(|(_, all)| files::matches(&query, all)).map(|path| {
                let before: String = text.chars().take(start).collect();
                let after: String = text.chars().skip(caret).collect();
                Row { text: format!("{before}{}{after}", files::completion(&path)), title: path, about: String::new(), sends: false }
            }).collect(),
            (None, None) => Vec::new(),
        };
        drop(lists);
        if self.shown_for.as_ref().map(|(t, _)| t) != Some(&key.0) {
            self.index = 0;
        }
        self.index = self.index.min(self.rows.len().saturating_sub(1));
        (self.shown_for, self.shown_from) = (Some(key), from);
    }

    /// When the list was read; starts reading it when it's missing or old.
    fn read(&mut self, kind: Kind, place: &Place, repaint: &Arc<dyn Fn() + Send + Sync>) -> Option<Instant> {
        let mut lists = self.lists.lock().unwrap();
        if lists.place.as_ref() != Some(place) {
            *lists = Lists { place: Some(place.clone()), reading: lists.reading, ..Lists::default() };
        }
        let read_at = match kind {
            Kind::Commands => lists.commands.as_ref().map(|(t, _)| *t),
            Kind::Files => lists.files.as_ref().map(|(t, _)| *t),
        };
        if lists.reading || read_at.is_some_and(|t| t.elapsed() < KEPT) {
            return read_at;
        }
        lists.reading = true;
        drop(lists);
        let (lists, place, repaint) = (self.lists.clone(), place.clone(), repaint.clone());
        std::thread::spawn(move || {
            let dir = place.open(&place.cwd);
            let (mut found, mut paths) = (None, None);
            match kind {
                Kind::Commands => found = Some(Arc::new(commands::list(&place.agent, &dir, &place.home, &|p| place.open(p)))),
                Kind::Files => paths = Some(Arc::new(files::list(&place.cwd, &dir, place.distro.as_deref()))),
            }
            let now = Instant::now();
            let mut lists = lists.lock().unwrap();
            lists.reading = false;
            if lists.place.as_ref() == Some(&place) {
                lists.commands = found.map(|f| (now, f)).or(lists.commands.take());
                lists.files = paths.map(|f| (now, f)).or(lists.files.take());
            }
            drop(lists);
            repaint();
        });
        read_at
    }

    /// The menu's keys: arrows move, Tab fills the row in, Enter sends a command or fills in a
    /// file, Esc closes.
    pub fn keys(&mut self, ui: &Ui, enter: bool, text: &str) -> Option<Picked> {
        let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        let last = self.rows.len().checked_sub(1)?;
        if take(Key::ArrowDown) {
            self.index = if self.index == last { 0 } else { self.index + 1 };
        }
        if take(Key::ArrowUp) {
            self.index = self.index.checked_sub(1).unwrap_or(last);
        }
        if take(Key::Escape) {
            self.closed_for = Some(text.to_string());
            self.rows.clear();
            return None;
        }
        if take(Key::Tab) {
            return Some(self.pick(self.index, false));
        }
        enter.then(|| self.pick(self.index, true))
    }

    fn pick(&mut self, index: usize, send: bool) -> Picked {
        let row = &self.rows[index];
        let picked = match row.sends {
            true if send => Picked::Send(row.text.clone()),
            true => Picked::Fill(format!("{} ", row.text)),
            false => Picked::Fill(row.text.clone()),
        };
        self.rows.clear();
        self.shown_for = None;
        picked
    }

    /// Draws the rows; the one you clicked, filled in.
    pub fn show(&mut self, ui: &mut Ui, size: f32, p: &Palette) -> Option<Picked> {
        let mut clicked = None;
        let first = self.index.saturating_sub(SHOWN - 1);
        let height = size + 11.0;
        let names = self.rows.iter().skip(first).take(SHOWN).map(|r| r.title.chars().count()).max().unwrap_or(0);
        super::style::popup(p).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.add_space(4.0);
            let letter = ui.fonts(|f| f.glyph_width(&font(size * 0.96, false), 'm'));
            for (i, row) in self.rows.iter().enumerate().skip(first).take(SHOWN) {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::click());
                let response = response.on_hover_cursor(CursorIcon::PointingHand);
                if i == self.index || response.hovered() {
                    let strength = if i == self.index { 0.22 } else { 0.10 };
                    ui.painter().rect_filled(rect.shrink2(Vec2::new(4.0, 0.0)), 4.0, p.accent.over(p.bg, strength));
                }
                let (name, about) = (font(size * 0.96, false), font(size * 0.9, false));
                let left = rect.left_center() + Vec2::new(12.0, 0.0);
                // Descriptions line up after the longest name, where there's room for them.
                let column = if row.about.is_empty() { rect.width() } else { (names as f32 * letter + 18.0).min(rect.width() * 0.5) };
                let title = fit(ui, &row.title, &name, column - 14.0);
                ui.painter().text(left, Align2::LEFT_CENTER, title, name, p.fg.color());
                let room = rect.width() - column - 24.0;
                if !row.about.is_empty() && room > 80.0 {
                    let text = fit(ui, row.about.lines().next().unwrap_or_default(), &about, room);
                    ui.painter().text(left + Vec2::new(column, 0.0), Align2::LEFT_CENTER, text, about, p.fg3());
                }
                if response.clicked() {
                    clicked = Some(i);
                }
            }
            if self.rows.len() > SHOWN {
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    ui.label(markdown::plain(&format!("{} of {}", self.index + 1, self.rows.len()), 11.0, p.fg3()));
                });
            }
            ui.add_space(4.0);
        });
        clicked.map(|i| self.pick(i, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_that_arrives_late_still_shows() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "").unwrap();
        let place = Place { agent: "claude".into(), cwd: dir.path().to_string_lossy().into_owned(), home: dir.path().into(), distro: None };
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut menu = Menu::default();
        menu.update("see @", 5, &place, &repaint);
        assert!(!menu.is_open());
        while menu.is_reading() {
            std::thread::sleep(Duration::from_millis(5));
        }
        // As a slow folder's list looks by the next frame.
        let read = menu.lists.lock().unwrap().files.as_mut().map(|f| f.0 -= Duration::from_secs(5));
        assert!(read.is_some());
        menu.update("see @", 5, &place, &repaint);
        assert_eq!(menu.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["see @notes.md "]);
        let Picked::Fill(text) = menu.pick(0, true) else { panic!("a file never sends the message") };
        menu.update(&text, text.len(), &place, &repaint);
        assert!(!menu.is_open());
    }
}
