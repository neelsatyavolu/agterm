//! Finding text in a tab's scrollback (Ctrl+Shift+F): every match is marked, Enter goes to the
//! one above and Shift+Enter back down, as terminals do, since the newest output is at the bottom.

use super::icons::{self, Icon};
use crate::term::backend::Terminal;
use crate::theme::Palette;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Direction, Point};
use alacritty_terminal::term::search::{Match, RegexIter, RegexSearch};
use alacritty_terminal::term::Term;
use egui::{FontId, Key, Rect, Vec2};
use std::time::Instant;

const MAX_MATCHES: usize = 5_000;
const WIDTH: f32 = 340.0;

#[derive(Default)]
pub struct Search {
    pub query: String,
    pub matches: Vec<Match>,
    pub current: Option<usize>,
    /// Whether the field, not the terminal, has the keyboard.
    pub focused: bool,
    /// What `matches` was found for: the query, the tab and its last output.
    found_for: Option<(String, String, Option<Instant>)>,
}

/// `query` as plain text, any case.
fn find<T>(term: &Term<T>, query: &str) -> Vec<Match> {
    let escaped: String = query.chars().flat_map(|c| if c.is_alphanumeric() || c == ' ' || !c.is_ascii() { vec![c] } else { vec!['\\', c] }).collect();
    let Ok(mut regex) = RegexSearch::new(&format!("(?i){escaped}")) else { return Vec::new() };
    let start = Point::new(term.topmost_line(), alacritty_terminal::index::Column(0));
    let end = Point::new(term.bottommost_line(), term.last_column());
    RegexIter::new(start, end, Direction::Right, term, &mut regex).take(MAX_MATCHES).collect()
}

impl Search {
    pub fn open() -> Search {
        Search { focused: true, ..Default::default() }
    }

    /// Back to typing in the bar that's already open.
    pub fn again(self) -> Search {
        Search { focused: true, ..self }
    }

    /// Finds again when the query, tab or output changed.
    pub fn update(&mut self, tab: &str, term: &Terminal) {
        let wanted = (self.query.clone(), tab.to_string(), term.last_output);
        if self.found_for.as_ref() == Some(&wanted) {
            return;
        }
        let fresh = self.found_for.as_ref().is_none_or(|f| f.0 != wanted.0 || f.1 != wanted.1);
        self.matches = if self.query.is_empty() { Vec::new() } else { find(&*term.term.lock(), &self.query) };
        let last = self.matches.len().checked_sub(1);
        self.current = if fresh { last } else { self.current.zip(last).map(|(c, l)| c.min(l)).or(last) };
        self.found_for = Some(wanted);
        if fresh {
            self.reveal(term);
        }
    }

    fn step(&mut self, term: &Terminal, up: bool) {
        let n = self.matches.len();
        if let Some(c) = self.current.filter(|_| n > 0) {
            self.current = Some(if up { (c + n - 1) % n } else { (c + 1) % n });
            self.reveal(term);
        }
    }

    fn reveal(&self, term: &Terminal) {
        if let Some(m) = self.current.and_then(|c| self.matches.get(c)) {
            term.term.lock().scroll_to_point(*m.start());
        }
    }

    /// Draws the bar in the pane's top right corner; false once it's closed.
    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, pane: Rect, term: &Terminal) -> bool {
        let (enter, shift, escape) = match self.focused {
            true => ctx.input_mut(|i| {
                let shift = i.modifiers.shift;
                (i.consume_key(i.modifiers, Key::Enter), shift, i.consume_key(egui::Modifiers::NONE, Key::Escape))
            }),
            false => (false, false, false),
        };
        if enter {
            self.step(term, !shift);
        }
        let mut open = !escape;
        let width = WIDTH.min(pane.width() - 24.0);
        let at = pane.right_top() + Vec2::new(-width - 12.0, 8.0);
        egui::Area::new("search".into()).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
            super::style::popup(p).show(ui, |ui| {
                ui.set_width(width);
                ui.set_height(34.0);
                let bar = ui.max_rect();
                let field = Rect::from_min_max(bar.min, bar.max - Vec2::new(158.0, 0.0));
                let edit = ui.put(field, egui::TextEdit::singleline(&mut self.query).hint_text(egui::RichText::new("Find in this tab").color(p.fg3())).font(FontId::proportional(13.5))
                    .frame(false).margin(egui::Margin::symmetric(12, 0)).vertical_align(egui::Align::Center));
                if self.focused {
                    edit.request_focus();
                } else if edit.clicked() {
                    self.focused = true;
                }
                let count = match (self.query.is_empty(), self.current) {
                    (true, _) => String::new(),
                    (false, None) => "no matches".into(),
                    (false, Some(c)) => format!("{} of {}", c + 1, self.matches.len()),
                };
                let buttons = bar.right() - 84.0;
                ui.painter().text(egui::pos2(buttons - 6.0, bar.center().y), egui::Align2::RIGHT_CENTER, count, FontId::proportional(12.0), p.fg3());
                let slot = |i: usize| Rect::from_center_size(egui::pos2(buttons + 13.0 + i as f32 * 27.0, bar.center().y), Vec2::splat(24.0));
                if icons::button(ui, slot(0), Icon::ChevronUp, p, false, "Match above (Enter)").clicked() {
                    self.step(term, true);
                }
                if icons::button(ui, slot(1), Icon::ChevronDown, p, false, "Match below (Shift+Enter)").clicked() {
                    self.step(term, false);
                }
                if icons::button(ui, slot(2), Icon::Close, p, false, "Close (Esc)").clicked() {
                    open = false;
                }
            });
        });
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::{test::TermSize, Config};
    use alacritty_terminal::vte::ansi::Processor;

    #[test]
    fn finds_plain_text_in_scrollback_any_case() {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 4), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"a.b Error\r\naxb\r\n1\r\n2\r\n3\r\n4\r\nerror (x)\r\n");
        assert_eq!(find(&term, "error").len(), 2);
        assert_eq!(find(&term, "a.b").len(), 1, "a dot is a dot");
        assert_eq!(find(&term, "(x)").len(), 1);
        assert!(find(&term, "nope").is_empty());
        assert!(find(&term, "error")[0].start().line.0 < 0, "the first is in the scrollback");
    }
}
