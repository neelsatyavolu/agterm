//! The tab strip: two lines per tab, as in the Mac app (status dot and title; status, agent,
//! folder and branch), the new-tab button with its profile menu, and the settings button.

use super::tab::Tab;
use crate::profiles::Profile;
use crate::theme::Palette;
use crate::wire::Status;
use egui::{Align2, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, Sense, Stroke, Vec2};

pub const HEIGHT: f32 = 50.0;
const MAX_TAB: f32 = 280.0;
const MIN_TAB: f32 = 150.0;
const BUTTONS: f32 = 112.0;

pub enum Action {
    Select(usize),
    Close(usize),
    New(Option<String>),
    StartRename(usize),
    Settings,
}

/// The dot and label color for a status; None draws the hollow idle dot.
pub fn status_color(p: &Palette, status: Status) -> Option<Color32> {
    match status {
        Status::Working => Some(p.accent.color()),
        Status::NeedsYou => Some(p.warn().color()),
        Status::Done => Some(p.ok.color()),
        Status::Idle => None,
    }
}

fn label_font() -> FontId {
    FontId::new(10.5, FontFamily::Name("mono-bold".into()))
}

fn meta_font() -> FontId {
    FontId::new(11.0, FontFamily::Name("mono".into()))
}

fn title_font() -> FontId {
    FontId::new(13.5, FontFamily::Name("ui-strong".into()))
}

/// Text cut to `width` with an ellipsis.
fn fit(ui: &egui::Ui, text: &str, font: &FontId, width: f32) -> String {
    let measure = |s: &str| ui.fonts(|f| f.layout_no_wrap(s.to_string(), font.clone(), Color32::WHITE).size().x);
    if measure(text) <= width {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().collect::<String>() + "…";
        if measure(&candidate) <= width { lo = mid } else { hi = mid - 1 }
    }
    chars[..lo].iter().collect::<String>() + "…"
}

#[allow(clippy::too_many_arguments)]
pub fn show(ui: &mut egui::Ui, tabs: &[Tab], selected: usize, p: &Palette, profiles: &[Profile],
            renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    let full = ui.max_rect();
    let strip = Rect::from_min_size(full.min, Vec2::new(full.width(), HEIGHT));
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 0.0, p.chrome().color());
    painter.hline(strip.x_range(), strip.bottom() - 0.5, Stroke::new(1.0, p.border()));
    let room = (strip.width() - BUTTONS).max(MIN_TAB);
    let width = (room / tabs.len().max(1) as f32).clamp(MIN_TAB.min(room), MAX_TAB);
    for (i, tab) in tabs.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(strip.left() + i as f32 * width, strip.top()), Vec2::new(width, HEIGHT));
        if rect.left() > strip.right() - BUTTONS {
            break;
        }
        draw_tab(ui, tab, i, i == selected, rect, p, renaming, actions);
    }
    buttons(ui, strip, p, profiles, actions);
}

#[allow(clippy::too_many_arguments)]
fn draw_tab(ui: &mut egui::Ui, tab: &Tab, i: usize, selected: bool, rect: Rect, p: &Palette,
            renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    let response = ui.interact(rect, ui.id().with(("tab", &tab.id)), Sense::click());
    let painter = ui.painter_at(rect);
    if selected {
        painter.rect_filled(rect.shrink2(Vec2::new(0.0, 0.0)), 0.0, p.bg.color());
        painter.rect_filled(Rect::from_min_size(rect.min, Vec2::new(rect.width(), 2.0)), 0.0, p.accent.color());
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, p.hover());
    }
    painter.vline(rect.right() - 0.5, (rect.top() + 12.0)..=(rect.bottom() - 12.0), Stroke::new(1.0, p.border()));
    let left = rect.left() + 14.0;
    let dot = Pos2::new(left + 4.0, rect.top() + 17.0);
    match status_color(p, tab.status).filter(|_| tab.agent.is_some()) {
        Some(c) => painter.circle_filled(dot, 4.0, c),
        None => painter.circle_stroke(dot, 3.5, Stroke::new(1.2, p.fg3())),
    };
    let text_left = left + 16.0;
    let close_room = if response.hovered() || selected { 22.0 } else { 6.0 };
    let title_width = rect.right() - text_left - close_room;
    let title_pos = Pos2::new(text_left, rect.top() + 8.0);
    let editing = matches!(renaming, Some((r, _)) if *r == i);
    if editing {
        if let Some((_, text)) = renaming.as_mut() {
            let edit_rect = Rect::from_min_size(title_pos - Vec2::new(2.0, 1.0), Vec2::new(title_width, 20.0));
            let edit = ui.put(edit_rect, egui::TextEdit::singleline(text).font(title_font()).frame(false));
            edit.request_focus();
        }
    } else {
        let title = fit(ui, &tab.title(), &title_font(), title_width);
        let color = if selected { p.fg.color() } else { p.fg2() };
        painter.text(title_pos, Align2::LEFT_TOP, title, title_font(), color);
    }
    let mut x = text_left;
    let y = rect.top() + 29.0;
    if let Some(agent) = tab.agent {
        let label = tab.status.label().to_uppercase();
        let color = status_color(p, tab.status).unwrap_or_else(|| p.fg3());
        let drawn = painter.text(Pos2::new(x, y), Align2::LEFT_TOP, label, label_font(), color);
        x = drawn.right() + 7.0;
        let drawn = painter.text(Pos2::new(x, y), Align2::LEFT_TOP, agent, meta_font(), p.fg2());
        x = drawn.right() + 7.0;
    }
    let meta: Vec<String> = [tab.folder().or_else(|| tab.agent.is_none().then(|| tab.profile.name.clone())), tab.branch.clone()]
        .into_iter()
        .flatten()
        .collect();
    let meta = fit(ui, &meta.join("  "), &meta_font(), (rect.right() - x - 8.0).max(0.0));
    painter.text(Pos2::new(x, y), Align2::LEFT_TOP, meta, meta_font(), p.fg3());
    if (response.hovered() || selected) && !editing {
        let close = Rect::from_center_size(Pos2::new(rect.right() - 15.0, rect.top() + 17.0), Vec2::splat(16.0));
        let hit = ui.interact(close, ui.id().with(("close", &tab.id)), Sense::click());
        if hit.hovered() {
            painter.rect_filled(close, 3.0, p.hover());
        }
        painter.text(close.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), p.fg3());
        if hit.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            actions.push(Action::Close(i));
            return;
        }
    }
    if response.double_clicked() {
        actions.push(Action::StartRename(i));
    } else if response.clicked() {
        actions.push(Action::Select(i));
    } else if response.middle_clicked() {
        actions.push(Action::Close(i));
    }
}

fn buttons(ui: &mut egui::Ui, strip: Rect, p: &Palette, profiles: &[Profile], actions: &mut Vec<Action>) {
    let area = Rect::from_min_max(Pos2::new(strip.right() - BUTTONS, strip.top()), strip.max);
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area.shrink2(Vec2::new(8.0, 11.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.spacing_mut().item_spacing.x = 4.0;
    let size = Vec2::new(28.0, 28.0);
    let plus = child.add_sized(size, egui::Button::new(egui::RichText::new("+").size(18.0).color(p.fg2())).frame(false))
        .on_hover_text("New tab (Ctrl+T)");
    if plus.clicked() {
        actions.push(Action::New(None));
    }
    // The profile menu: a chevron drawn by hand (no font has a good one everywhere).
    let chevron = child.allocate_response(Vec2::new(18.0, 28.0), Sense::click()).on_hover_text("New tab with a profile");
    let c = chevron.rect.center();
    let color = if chevron.hovered() { p.fg.color() } else { p.fg2() };
    child.painter().line_segment([c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0)], Stroke::new(1.4, color));
    child.painter().line_segment([c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)], Stroke::new(1.4, color));
    let popup = child.id().with("profiles");
    if chevron.clicked() {
        child.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_below_widget(&child, popup, &chevron, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(200.0);
        for profile in profiles {
            if ui.add(egui::Button::new(&profile.name).frame(false)).clicked() {
                actions.push(Action::New(Some(profile.id.clone())));
            }
        }
    });
    let gear = child.add_sized(size, egui::Button::new(egui::RichText::new("⚙").size(15.0).color(p.fg2())).frame(false))
        .on_hover_text("Settings (Ctrl+,)");
    if gear.clicked() {
        actions.push(Action::Settings);
    }
}
