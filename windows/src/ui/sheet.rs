//! A window over the tabs with one page of content, a form or a question.

use super::icons::{self, Icon};
use crate::theme::Palette;
use eframe::egui::{self, Align, Align2, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Ui, Vec2};

const WIDTH: f32 = 760.0;
/// A form's width, and a question's.
pub const FORM: f32 = 560.0;
pub const QUESTION: f32 = 460.0;
const HEIGHT: std::ops::RangeInclusive<f32> = 110.0..=640.0;
const HEADER: f32 = 52.0;
const SIDE: f32 = 26.0;

pub fn strong(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("ui-strong".into()))
}

pub fn heading(ui: &mut Ui, p: &Palette, text: &str, count: usize) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(text).font(strong(13.0)).color(p.fg.color()));
        if count > 0 {
            ui.label(RichText::new(count.to_string()).size(12.0).color(p.fg3()));
        }
    });
}

/// A row of buttons at the right, the first one last in the row.
pub fn buttons<T>(ui: &mut Ui, body: impl FnOnce(&mut Ui) -> T) -> T {
    let row = egui::Vec2::new(ui.available_width(), 28.0);
    ui.allocate_ui_with_layout(row, egui::Layout::right_to_left(egui::Align::Center), body).inner
}

pub fn small(ui: &mut Ui, text: impl Into<String>, color: egui::Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
}

pub fn show(ctx: &egui::Context, p: &Palette, title: &str, tools: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) -> bool {
    show_titled(ctx, p, title, title, WIDTH, tools, body)
}

/// Draws it, as tall as its content; false once it's closed (its button, Escape or a click outside). `tools` draws beside the
/// close button, from the right. `id` stays the same when the title changes.
pub fn show_titled(ctx: &egui::Context, p: &Palette, id: &str, title: &str, width: f32, tools: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) -> bool {
    let screen = ctx.screen_rect();
    let measured = egui::Id::new(("sheet-height", id));
    let height = ctx.data(|d| d.get_temp::<f32>(measured)).unwrap_or(*HEIGHT.end()).clamp(*HEIGHT.start(), *HEIGHT.end());
    let size = Vec2::new(width, height).min(screen.size() - Vec2::new(24.0, 74.0));
    let rect = Rect::from_min_size(Pos2::new(screen.center().x - size.x / 2.0, (screen.height() * 0.14).max(62.0).min(screen.height() - size.y - 12.0)), size);
    let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    egui::Area::new("sheet-shade".into()).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let shade = ui.allocate_response(screen.size(), Sense::click());
        ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(if p.is_dark { 110 } else { 50 }));
        open &= !shade.clicked();
    });
    egui::Area::new("sheet".into()).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
        ui.painter().add(super::style::popup(p).fill(p.bg.color()).paint(rect));
        ui.interact(rect, ui.id().with("body"), Sense::click());
        let head = Rect::from_min_size(rect.min, Vec2::new(rect.width(), HEADER));
        ui.painter().text(head.left_center() + Vec2::new(SIDE, 3.0), Align2::LEFT_CENTER, title, strong(17.0), p.fg.color());
        let close = Rect::from_center_size(head.right_center() - Vec2::new(24.0, -2.0), Vec2::splat(26.0));
        open &= !icons::button(ui, close, Icon::Close, p, false, "Close (Esc)").clicked();
        let row = Rect::from_min_max(Pos2::new(head.center().x - 60.0, close.top()), Pos2::new(close.left() - 8.0, close.bottom()));
        ui.scope_builder(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)), tools);
        let inner = Rect::from_min_max(Pos2::new(rect.left() + SIDE, head.bottom()), rect.max - Vec2::new(8.0, 8.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(Layout::top_down(Align::Min)));
        let shown = egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(&mut child, |ui| {
            ui.set_max_width(inner.width() - SIDE + 8.0);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
            body(ui);
            ui.add_space(14.0);
        });
        let wanted = HEADER + shown.content_size.y + 8.0;
        if (wanted - height).abs() > 1.0 {
            ctx.data_mut(|d| d.insert_temp(measured, wanted));
            ctx.request_repaint();
        }
    });
    open
}
