//! Tabs down the left side of the window (Settings, Appearance): the same two lines per tab as the
//! strip, with room for longer titles, and a bar over the terminal with its title and the buttons.

use super::tabbar::{self, draw_tab, fit, scroll_to, title_font, Action, Shown, Strip, HEIGHT};
use crate::theme::Palette;
use egui::{Align2, Pos2, Rect, Stroke, Ui, Vec2};

const WIDTH: f32 = 250.0;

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
    let total = HEIGHT * shown.tabs.len() as f32;
    let selected = shown.tabs.get(shown.selected).map(|t| t.id.clone());
    if strip.showing != selected {
        strip.scroll = scroll_to(strip.scroll, shown.selected, HEIGHT, area.height());
        strip.showing = selected;
    }
    if ui.rect_contains_pointer(area) {
        strip.scroll -= ui.input(|i| i.raw_scroll_delta.y);
    }
    strip.scroll = strip.scroll.clamp(0.0, (total - area.height()).max(0.0));

    let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("column"));
    tabs.set_clip_rect(area);
    for (i, tab) in shown.tabs.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(area.left(), area.top() + i as f32 * HEIGHT - strip.scroll), Vec2::new(area.width(), HEIGHT));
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
