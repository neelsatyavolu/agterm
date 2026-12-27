//! The tab strip: two lines per tab, as in the Mac app (status dot and title; status, agent,
//! folder and branch), then the new-tab button and its menu; updates and settings on the right.
//! Tabs that don't fit scroll; drag one to move it, right-click for its menu.

use super::icons::{self, Icon};
use super::keys::Command;
use super::tab::Tab;
use crate::agents::AgentKind;
use crate::panes::Axis;
use crate::profiles::Profile;
use crate::theme::Palette;
use crate::update::State as UpdateState;
use crate::wire::Status;
use egui::{Align2, Color32, CursorIcon, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

pub const HEIGHT: f32 = 50.0;
const MAX_TAB: f32 = 280.0;
const MIN_TAB: f32 = 150.0;
/// + and its menu, after the last tab.
const NEW_WIDTH: f32 = 58.0;
const SETTINGS_WIDTH: f32 = 105.0;
const UPDATE_WIDTH: f32 = 118.0;
const BUTTON: Vec2 = Vec2::new(28.0, 28.0);

pub enum Action {
    Select(usize),
    Close(usize),
    StartRename(usize),
    ToggleUnread(usize),
    Move(usize, usize),
    /// A new tab with the same profile and folder.
    OpenHere(usize),
    Copy(String),
    Run(Command),
    ShowUpdate,
}

/// Where the strip is scrolled to, and the tab that was selected then (a new one is scrolled to).
#[derive(Default)]
pub struct Strip {
    pub(super) scroll: f32,
    pub(super) showing: Option<String>,
}

pub struct Shown<'a> {
    pub tabs: &'a [Tab],
    pub selected: usize,
    /// The tabs in the split you're looking at.
    pub beside: &'a [String],
    pub profiles: &'a [Profile],
    pub agents: &'a [&'static AgentKind],
    pub update: &'a UpdateState,
    pub changes_open: bool,
    /// Whether the selected tab's agent is shown as a chat; None when it can't be.
    pub chat: Option<bool>,
    /// The tabs are a column on the left (`sidebar`).
    pub on_left: bool,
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

/// The label and color a tab shows: its status, or UNREAD when it's idle and you marked it.
pub(super) fn mark(p: &Palette, tab: &Tab) -> (String, Option<Color32>) {
    if tab.unread && tab.status == Status::Idle {
        return ("UNREAD".into(), Some(p.ok.color()));
    }
    (tab.status.label().to_uppercase(), status_color(p, tab.status))
}

pub(super) fn label_font() -> FontId {
    FontId::new(10.5, FontFamily::Name("mono-bold".into()))
}

pub(super) fn meta_font() -> FontId {
    FontId::new(11.0, FontFamily::Name("mono".into()))
}

pub(super) fn title_font() -> FontId {
    FontId::new(13.5, FontFamily::Name("ui-strong".into()))
}

/// Text cut to `width` with an ellipsis.
pub fn fit(ui: &Ui, text: &str, font: &FontId, width: f32) -> String {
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
    if lo == 0 { String::new() } else { chars[..lo].iter().collect::<String>() + "…" }
}

/// The scroll that shows tab `selected` whole, moving as little as it can.
pub(super) fn scroll_to(scroll: f32, selected: usize, width: f32, room: f32) -> f32 {
    let left = selected as f32 * width;
    scroll.min(left).max(left + width - room)
}

pub fn show(ui: &mut Ui, strip: &mut Strip, shown: Shown, p: &Palette, renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    let full = Rect::from_min_size(ui.max_rect().min, Vec2::new(ui.max_rect().width(), HEIGHT));
    let painter = ui.painter_at(full);
    painter.rect_filled(full, 0.0, p.chrome().color());
    painter.hline(full.x_range(), full.bottom() - 0.5, Stroke::new(1.0, p.border()));

    let update_width = if matches!(shown.update, UpdateState::Available(_) | UpdateState::Downloading(..)) { UPDATE_WIDTH } else { 0.0 };
    let room = (full.width() - NEW_WIDTH - SETTINGS_WIDTH - update_width).max(MIN_TAB);
    let count = shown.tabs.len();
    let width = (room / count.max(1) as f32).clamp(MIN_TAB, MAX_TAB);
    let total = width * count as f32;
    let area = Rect::from_min_size(full.min, Vec2::new(total.min(room), HEIGHT));

    let selected_id = shown.tabs.get(shown.selected).map(|t| t.id.clone());
    if strip.showing != selected_id {
        strip.scroll = scroll_to(strip.scroll, shown.selected, width, room);
        strip.showing = selected_id;
    }
    if ui.rect_contains_pointer(area) {
        let delta = ui.input(|i| i.raw_scroll_delta);
        strip.scroll -= delta.x + delta.y;
    }
    strip.scroll = strip.scroll.clamp(0.0, (total - room).max(0.0));

    let mut tabs = ui.new_child(egui::UiBuilder::new().max_rect(area).id_salt("strip"));
    tabs.set_clip_rect(area);
    for (i, tab) in shown.tabs.iter().enumerate() {
        let rect = Rect::from_min_size(Pos2::new(area.left() + i as f32 * width - strip.scroll, area.top()), Vec2::new(width, HEIGHT));
        if rect.intersects(area) {
            draw_tab(&mut tabs, &shown, i, tab, rect, p, renaming, actions);
        }
    }
    new_buttons(ui, area.right(), full, p, &shown, actions);
    right_buttons(ui, full, p, &shown, actions);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_tab(ui: &mut Ui, shown: &Shown, i: usize, tab: &Tab, rect: Rect, p: &Palette, renaming: &mut Option<(usize, String)>, actions: &mut Vec<Action>) {
    let selected = i == shown.selected;
    let on_screen = selected || shown.beside.contains(&tab.id);
    let response = ui.interact(rect, ui.id().with(("tab", &tab.id)), Sense::click_and_drag());
    let painter = ui.painter_at(rect.intersect(ui.clip_rect()));
    if on_screen {
        painter.rect_filled(rect, 0.0, p.bg.color());
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, p.hover());
    }
    if selected {
        let edge = if shown.on_left { Vec2::new(2.0, rect.height()) } else { Vec2::new(rect.width(), 2.0) };
        painter.rect_filled(Rect::from_min_size(rect.min, edge), 0.0, p.accent.color());
    }
    if !shown.on_left {
        painter.vline(rect.right() - 0.5, (rect.top() + 12.0)..=(rect.bottom() - 12.0), Stroke::new(1.0, p.border()));
    }
    let left = rect.left() + 14.0;
    let dot = Pos2::new(left + 4.0, rect.top() + 17.5);
    match mark(p, tab).1 {
        Some(c) => painter.circle_filled(dot, 4.0, c),
        None => painter.circle_stroke(dot, 3.5, Stroke::new(1.2, p.fg3())),
    };
    let text_left = left + 16.0;
    let closable = response.hovered() || selected || ui.rect_contains_pointer(rect);
    let title_width = rect.right() - text_left - if closable { 28.0 } else { 10.0 };
    let title_pos = Pos2::new(text_left, rect.top() + 8.0);
    let editing = matches!(renaming, Some((r, _)) if *r == i);
    if editing {
        if let Some((_, text)) = renaming.as_mut() {
            let edit_rect = Rect::from_min_size(title_pos - Vec2::new(2.0, 1.0), Vec2::new(title_width, 20.0));
            ui.put(edit_rect, egui::TextEdit::singleline(text).font(title_font()).frame(false)).request_focus();
        }
    } else {
        let title = fit(ui, &tab.title(), &title_font(), title_width);
        painter.text(title_pos, Align2::LEFT_TOP, title, title_font(), if on_screen { p.fg.color() } else { p.fg2() });
    }
    let below = Pos2::new(text_left, rect.top() + 29.0);
    if shown.on_left && tab.agent.is_some() {
        super::sidebar::agent_lines(ui, &painter, tab, below, rect.right() - 12.0, p);
    } else {
        second_line(ui, &painter, tab, below, rect.right() - 10.0, p);
    }
    if closable && !editing && close_button(ui, &tab.id, rect, p) {
        return actions.push(Action::Close(i));
    }
    if response.double_clicked() {
        actions.push(Action::StartRename(i));
    } else if response.clicked() || response.drag_started() {
        actions.push(Action::Select(i));
    } else if response.middle_clicked() {
        actions.push(Action::Close(i));
    }
    if response.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        // Trades places once the pointer is over the next tab.
        if let Some(at) = response.interact_pointer_pos() {
            let (at, start, end) = if shown.on_left { (at.y, rect.top(), rect.bottom()) } else { (at.x, rect.left(), rect.right()) };
            // In the column a neighbor can be taller: wait until the pointer would be on this tab after the trade.
            let extent = |t: &Tab| if shown.on_left { super::sidebar::row_height(t) } else { rect.width() };
            if i > 0 && at < start && at <= start - extent(&shown.tabs[i - 1]) + (end - start) {
                actions.push(Action::Move(i, i - 1));
            } else if i + 1 < shown.tabs.len() && at > end && at >= start + extent(&shown.tabs[i + 1]) {
                actions.push(Action::Move(i, i + 1));
            }
        }
    }
    response.context_menu(|ui| tab_menu(ui, shown, i, tab, actions));
}

/// Status, agent, lines it changed, folder, branch and cost.
fn second_line(ui: &Ui, painter: &egui::Painter, tab: &Tab, at: Pos2, right: f32, p: &Palette) {
    let mut x = at.x;
    let (label, color) = mark(p, tab);
    if tab.agent.is_some() || color.is_some() {
        let color = color.unwrap_or_else(|| p.fg3());
        x = painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, label, label_font(), color).right() + 7.0;
        if let Some(agent) = tab.agent {
            x = painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, agent, meta_font(), p.fg2()).right() + 7.0;
        }
        if let Some(need) = tab.need.as_ref().filter(|_| tab.status == Status::NeedsYou) {
            let need = fit(ui, need, &meta_font(), (right - x).max(0.0));
            painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, need, meta_font(), p.fg2());
            return;
        }
        for (sign, count, color) in [("+", tab.facts.added, p.ok), ("−", tab.facts.removed, p.danger)] {
            if count > 0 && x < right - 40.0 {
                x = painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, format!("{sign}{count}"), meta_font(), color.color()).right() + 5.0;
            }
        }
        x += 2.0;
    }
    let cost = tab.agent.and(tab.facts.usage.as_ref()).and_then(|u| u.cost_text());
    let place = tab.folder().or_else(|| tab.agent.is_none().then(|| tab.profile.name.clone()));
    let meta: Vec<String> = [place, tab.branch.clone(), cost].into_iter().flatten().collect();
    let meta = fit(ui, &meta.join("  "), &meta_font(), (right - x).max(0.0));
    painter.text(Pos2::new(x, at.y), Align2::LEFT_TOP, meta, meta_font(), p.fg3());
}

fn close_button(ui: &Ui, id: &str, tab: Rect, p: &Palette) -> bool {
    let rect = Rect::from_center_size(Pos2::new(tab.right() - 16.0, tab.top() + 17.5), Vec2::splat(18.0));
    let hit = ui.interact(rect, ui.id().with(("close", id)), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    if hit.hovered() {
        ui.painter().rect_filled(rect, 4.0, p.fg.over(p.chrome(), 0.12));
    }
    icons::draw(ui.painter(), Icon::Close, rect.center(), if hit.hovered() { p.fg.color() } else { p.fg3() });
    hit.clicked()
}

fn tab_menu(ui: &mut Ui, shown: &Shown, i: usize, tab: &Tab, actions: &mut Vec<Action>) {
    ui.set_min_width(210.0);
    let mut item = |ui: &mut Ui, label: &str, action: Action| {
        if menu_item(ui, label, "") {
            actions.push(action);
            ui.close_menu();
        }
    };
    item(ui, "Rename…", Action::StartRename(i));
    item(ui, if tab.is_unread() { "Mark as read" } else { "Mark as unread" }, Action::ToggleUnread(i));
    item(ui, "New tab in this folder", Action::OpenHere(i));
    ui.separator();
    if i == shown.selected {
        item(ui, "Split right", Action::Run(Command::Split(Axis::Columns)));
        item(ui, "Split down", Action::Run(Command::Split(Axis::Rows)));
        if !shown.beside.is_empty() {
            item(ui, "Unsplit", Action::Run(Command::Unsplit));
        }
    } else {
        item(ui, "Show beside the current tab", Action::Run(Command::ShowBeside(i)));
    }
    if let Some(cwd) = &tab.cwd {
        ui.separator();
        item(ui, "Copy folder path", Action::Copy(cwd.clone()));
        if tab.profile.wsl_distro().is_none() && menu_item(ui, "Open folder", "") {
            let _ = open::that_detached(cwd);
            ui.close_menu();
        }
    }
    ui.separator();
    if menu_item(ui, "Close", "") {
        actions.push(Action::Close(i));
        ui.close_menu();
    }
}

/// A full-width menu row with its shortcut on the right.
pub(super) fn menu_item(ui: &mut Ui, label: &str, hint: &str) -> bool {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 26.0), Sense::click());
    let visuals = ui.visuals();
    if response.hovered() {
        ui.painter().rect_filled(rect, 4.0, visuals.widgets.hovered.weak_bg_fill);
    }
    let (fg, dim) = (visuals.text_color(), visuals.widgets.noninteractive.fg_stroke.color);
    ui.painter().text(rect.left_center() + Vec2::new(8.0, 0.0), Align2::LEFT_CENTER, label, FontId::proportional(13.0), fg);
    ui.painter().text(rect.right_center() - Vec2::new(8.0, 0.0), Align2::RIGHT_CENTER, hint, meta_font(), dim);
    response.clicked()
}

pub(super) fn new_buttons(ui: &mut Ui, left: f32, full: Rect, p: &Palette, shown: &Shown, actions: &mut Vec<Action>) {
    let center = full.center().y;
    let plus = Rect::from_center_size(Pos2::new(left + 20.0, center), BUTTON);
    if icons::button(ui, plus, Icon::Plus, p, false, "New tab (Ctrl+T)").clicked() {
        actions.push(Action::Run(Command::NewTab));
    }
    let chevron = icons::button(ui, Rect::from_center_size(Pos2::new(left + 44.0, center), Vec2::new(18.0, 28.0)), Icon::ChevronDown, p, false, "Choose a shell or an agent");
    let popup = ui.id().with("new-tab");
    if chevron.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_below_widget(ui, popup, &chevron, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(230.0);
        let default = shown.profiles.first().map(|x| x.id.as_str());
        for profile in shown.profiles {
            if menu_item(ui, &profile.name, if Some(profile.id.as_str()) == default { "Ctrl+T" } else { "" }) {
                actions.push(Action::Run(Command::NewTabWith(profile.id.clone())));
            }
        }
        if !shown.agents.is_empty() {
            ui.separator();
            ui.label(RichText::new("Start in this folder").size(11.0).color(p.fg3()));
        }
        for agent in shown.agents {
            if menu_item(ui, agent.title, "") {
                actions.push(Action::Run(Command::NewAgentTab(agent.commands[0])));
            }
        }
    });
}

/// Returns where they start.
pub(super) fn right_buttons(ui: &mut Ui, full: Rect, p: &Palette, shown: &Shown, actions: &mut Vec<Action>) -> f32 {
    let center = full.center().y;
    let gear = Rect::from_center_size(Pos2::new(full.right() - 24.0, center), BUTTON);
    if icons::button(ui, gear, Icon::Settings, p, false, "Settings (Ctrl+,)").clicked() {
        actions.push(Action::Run(Command::Settings));
    }
    let changes = gear.translate(Vec2::new(-31.0, 0.0));
    if icons::button(ui, changes, Icon::Panel, p, shown.changes_open, "Changes (Ctrl+Shift+E)").clicked() {
        actions.push(Action::Run(Command::Changes));
    }
    let mut left = changes.left();
    if let Some(on) = shown.chat {
        let chat = changes.translate(Vec2::new(-31.0, 0.0));
        left = chat.left();
        let tip = if on { "Show the terminal (Ctrl+`)" } else { "Show as a chat (Ctrl+`)" };
        if icons::button(ui, chat, Icon::Chat, p, on, tip).clicked() {
            actions.push(Action::Run(Command::Chat));
        }
    }
    let text = match shown.update {
        UpdateState::Available(release) => format!("Update {}", release.version),
        UpdateState::Downloading(release, got) => format!("Updating {}%", got * 100 / release.size.max(1)),
        _ => return left,
    };
    let pill = Rect::from_center_size(Pos2::new(left - UPDATE_WIDTH / 2.0, center), Vec2::new(UPDATE_WIDTH - 10.0, 24.0));
    let response = ui.interact(pill, ui.id().with("update"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    ui.painter().rect_filled(pill, 4.0, p.accent.over(p.chrome(), if response.hovered() { 0.32 } else { 0.22 }));
    ui.painter().text(pill.center(), Align2::CENTER_CENTER, text, FontId::proportional(12.5), p.fg.color());
    if response.clicked() {
        actions.push(Action::ShowUpdate);
    }
    pill.left()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolls_only_as_far_as_the_selected_tab_needs() {
        assert_eq!(scroll_to(0.0, 1, 150.0, 400.0), 0.0);
        assert_eq!(scroll_to(0.0, 3, 150.0, 400.0), 200.0);
        assert_eq!(scroll_to(200.0, 0, 150.0, 400.0), 0.0);
    }
}
