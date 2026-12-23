//! The command palette (Ctrl+Shift+P): a few letters of a command or an open tab, then Enter.

use super::keys::Command;
use crate::theme::Palette;
use egui::{Align2, FontFamily, FontId, Key, Rect, Sense, Vec2};

const WIDTH: f32 = 560.0;
const ROW: f32 = 32.0;
const SHOWN: usize = 10;

pub struct Item {
    pub title: String,
    /// The shortcut, or what the item is.
    pub hint: String,
    pub command: Command,
}

#[derive(Default)]
pub struct Finder {
    pub query: String,
    index: usize,
}

pub enum Outcome {
    Open,
    Closed,
    Chosen(Command),
}

/// How well `query`'s letters, in order, match `text`: more for runs and word starts. None when
/// they aren't all there.
fn score(query: &str, text: &str) -> Option<i32> {
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let (mut at, mut total, mut last) = (0, 0, None);
    for c in query.to_lowercase().chars().filter(|c| !c.is_whitespace()) {
        let found = at + text[at..].iter().position(|t| *t == c)?;
        let starts_word = found == 0 || !text[found - 1].is_alphanumeric();
        total += 1 + if last.is_some_and(|l| l + 1 == found) { 4 } else { 0 } + if starts_word { 3 } else { 0 };
        last = Some(found);
        at = found + 1;
    }
    Some(total * 100 - text.len() as i32)
}

/// Indices of the matching items, best first; all of them, in order, with no query.
fn rank(query: &str, items: &[Item]) -> Vec<usize> {
    if query.trim().is_empty() {
        return (0..items.len()).collect();
    }
    let mut found: Vec<(i32, usize)> = items.iter().enumerate().filter_map(|(i, item)| Some((score(query, &item.title)?, i))).collect();
    found.sort_by_key(|(s, i)| (-s, *i));
    found.into_iter().map(|(_, i)| i).collect()
}

pub fn show(ctx: &egui::Context, p: &Palette, finder: &mut Finder, mut items: Vec<Item>) -> Outcome {
    let (up, down, enter, escape) = ctx.input_mut(|i| {
        let mut take = |k| i.consume_key(egui::Modifiers::NONE, k);
        (take(Key::ArrowUp), take(Key::ArrowDown), take(Key::Enter), take(Key::Escape))
    });
    if escape {
        return Outcome::Closed;
    }
    let mut chosen = None;
    let screen = ctx.screen_rect();
    let width = WIDTH.min(screen.width() - 32.0);
    let area = egui::Area::new("finder".into()).order(egui::Order::Foreground).anchor(Align2::CENTER_TOP, [0.0, 62.0]);
    let shown = area.show(ctx, |ui| {
        super::style::popup(p).show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            let field = egui::TextEdit::singleline(&mut finder.query).hint_text(egui::RichText::new("Type a command or a tab's name").color(p.fg3()))
                .font(FontId::proportional(15.0)).frame(false).margin(egui::Margin::symmetric(14, 11)).desired_width(width);
            let edit = ui.add(field);
            edit.request_focus();
            if edit.changed() {
                finder.index = 0;
            }
            ui.painter().hline(ui.max_rect().x_range(), ui.cursor().top(), egui::Stroke::new(1.0, p.border()));
            ui.add_space(5.0);
            let order = rank(&finder.query, &items);
            let last = order.len().saturating_sub(1);
            finder.index = if down { (finder.index + 1).min(last) } else if up { finder.index.saturating_sub(1) } else { finder.index.min(last) };
            if order.is_empty() {
                ui.allocate_ui(Vec2::new(width, ROW), |ui| {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| { ui.add_space(14.0); ui.label(egui::RichText::new("Nothing matches").color(p.fg3())); });
                });
            }
            let first = finder.index.saturating_sub(SHOWN - 1);
            for (row, item) in order.iter().enumerate().skip(first).take(SHOWN) {
                let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW), Sense::click());
                draw_row(ui, p, rect, &items[*item], row == finder.index);
                if response.hovered() && ctx.input(|i| i.pointer.delta() != Vec2::ZERO) {
                    finder.index = row;
                }
                if response.clicked() || (enter && row == finder.index) {
                    chosen = Some(*item);
                }
            }
            ui.add_space(5.0);
        });
    });
    if let Some(i) = chosen {
        return Outcome::Chosen(items.swap_remove(i).command);
    }
    let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !shown.response.rect.contains(at)));
    if outside { Outcome::Closed } else { Outcome::Open }
}

fn draw_row(ui: &egui::Ui, p: &Palette, rect: Rect, item: &Item, selected: bool) {
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect.shrink2(Vec2::new(5.0, 0.0)), 4.0, p.accent.over(p.bg, 0.22));
    }
    let hint = painter.text(rect.right_center() - Vec2::new(14.0, 0.0), Align2::RIGHT_CENTER, &item.hint, FontId::new(11.0, FontFamily::Name("mono".into())), p.fg3());
    let font = FontId::proportional(13.5);
    let title = super::tabbar::fit(ui, &item.title, &font, hint.left() - rect.left() - 28.0);
    painter.text(rect.left_center() + Vec2::new(14.0, 0.0), Align2::LEFT_CENTER, title, font, p.fg.color());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(query: &str) -> Vec<String> {
        let items: Vec<Item> = ["Close tab", "Split right", "Split down", "Settings", "Switch to: fix login"]
            .iter().map(|t| Item { title: t.to_string(), hint: String::new(), command: Command::NewTab }).collect();
        rank(query, &items).into_iter().map(|i| items[i].title.clone()).collect()
    }

    #[test]
    fn ranks_by_word_starts_and_runs() {
        assert_eq!(titles("sd")[0], "Split down");
        assert_eq!(titles("login"), ["Switch to: fix login"]);
        assert_eq!(titles("").len(), 5);
        assert!(titles("zzz").is_empty());
    }
}
