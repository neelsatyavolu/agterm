//! Tabs down the left side of the window (Settings, Appearance): the strip's two lines per tab, a
//! third for an agent's folder and what it did, and a bar over the terminal with its title and the buttons.

use super::tab::Tab;
use super::tabbar::{self, draw_tab, fit, label_font, meta_font, status_color, title_font, Action, Shown, Strip, HEIGHT};
use crate::model_name;
use crate::wire::Status;
use crate::theme::Palette;
use egui::{Align2, Pos2, Rect, Stroke, Ui, Vec2};

const WIDTH: f32 = 250.0;
const LINE: f32 = 17.0;

pub(super) fn row_height(tab: &Tab) -> f32 {
    if tab.agent.is_some() { HEIGHT + LINE } else { HEIGHT }
}

pub fn show(ctx: &egui::Context, strip: &mut Strip, shown: Shown, p: &Palette, renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    egui::SidePanel::left("tabs-left").exact_width(WIDTH).resizable(false).show_separator_line(false).frame(egui::Frame::NONE).show(ctx, |ui| {
        column(ui, strip, &shown, p, renaming, actions);
    });
    egui::TopBottomPanel::top("title").exact_height(HEIGHT).show_separator_line(false).frame(egui::Frame::NONE).show(ctx, |ui| {
        title_bar(ui, &shown, p, actions);
    });
}

fn column(ui: &mut Ui, strip: &mut Strip, shown: &Shown, p: &Palette, renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, p.chrome().color());
    ui.painter().vline(full.right() - 0.5, full.y_range(), Stroke::new(1.0, p.border()));
    let head = Rect::from_min_size(full.min, Vec2::new(full.width(), HEIGHT));
    tabbar::new_buttons(ui, head.left(), head, p, shown, actions);

    let area = Rect::from_min_max(Pos2::new(full.left(), head.bottom()), Pos2::new(full.right() - 1.0, full.bottom()));
    // Where each tab starts, and where the last one ends.
    let tops: Vec<f32> = std::iter::once(0.0).chain(shown.tabs.iter().scan(0.0, |y, tab| { *y += row_height(tab); Some(*y) })).collect();
    let total = tops[shown.tabs.len()];
    let selected = shown.tabs.get(shown.selected).map(|t| t.id.clone());
    if strip.showing != selected {
        if let (Some(top), Some(bottom)) = (tops.get(shown.selected), tops.get(shown.selected + 1)) {
            strip.scroll = strip.scroll.min(*top).max(bottom - area.height());
        }
        strip.showing = selected;
    }
    if ui.rect_contains_pointer(area) {
        strip.scroll -= ui.input(|i| i.raw_scroll_delta.y);
    }
    strip.scroll = strip.scroll.clamp(0.0, (total - area.height()).max(0.0));

    let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("column"));
    tabs.set_clip_rect(area);
    for (i, tab) in shown.tabs.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(area.left(), area.top() + tops[i] - strip.scroll), Vec2::new(area.width(), row_height(tab)));
        if rect.intersects(area) {
            draw_tab(&mut tabs, shown, i, tab, rect, p, renaming, actions);
        }
    }
}

fn title_bar(ui: &mut Ui, shown: &Shown, p: &Palette, actions: &mut Vec<Action>) {
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0.0, p.chrome().color());
    ui.painter().hline(full.x_range(), full.bottom() - 0.5, Stroke::new(1.0, p.border()));
    let end = tabbar::right_buttons(ui, full, p, shown, actions);
    if let Some(tab) = shown.tabs.get(shown.selected) {
        let left = full.left() + 16.0;
        let title = fit(ui, &tab.title(), &title_font(), (end - 16.0 - left).max(0.0));
        ui.painter().text(Pos2::new(left, full.center().y), Align2::LEFT_CENTER, title, title_font(), p.fg2());
    }
}

/// An agent's two lines under its title: its status and model (or its question while it waits for
/// an answer), then the folder and branch, with the lines it changed and its cost on the right.
pub(super) fn agent_lines(ui: &Ui, painter: &egui::Painter, tab: &Tab, at: Pos2, right: f32, p: &Palette) {
    let color = status_color(p, tab.status).unwrap_or_else(|| p.fg3());
    let status = painter.text(at, Align2::LEFT_TOP, tab.status.label().to_uppercase(), label_font(), color);
    let x = status.right() + 7.0;
    let usage = tab.facts.usage.as_ref();
    let model = usage.and_then(|u| model_name::short(u.model.as_deref()?));
    let who: Vec<String> = [tab.agent.map(String::from), model].into_iter().flatten().collect();
    let need = tab.need.clone().filter(|_| tab.status == Status::NeedsYou);
    // The question takes the agent's place, so the agent is named below.
    let asking = need.as_ref().and(tab.agent).map(String::from);
    let detail = need.unwrap_or_else(|| who.join(" · "));
    painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, fit(ui, &detail, &meta_font(), (right - x).max(0.0)), meta_font(), p.fg2());

    let y = at.y + LINE;
    let mut end = right;
    let cost = usage.and_then(|u| u.cost_text()).map(|cost| (cost, p.fg3()));
    let lines = |sign: &str, count: usize, color: egui::Color32| (count > 0).then(|| (format!("{sign}{count}"), color));
    for (text, color) in [cost, lines("−", tab.facts.removed, p.danger.color()), lines("+", tab.facts.added, p.ok.color())].into_iter().flatten() {
        end = painter.text(Pos2::new(end, y), Align2::RIGHT_TOP, text, meta_font(), color).left() - 6.0;
    }
    let place: Vec<String> = [asking, tab.folder(), tab.branch.clone()].into_iter().flatten().collect();
    painter.text(Pos2::new(at.x, y), Align2::LEFT_TOP, fit(ui, &place.join("  "), &meta_font(), (end - 4.0 - at.x).max(0.0)), meta_font(), p.fg3());
}
