//! Usage (command palette): what Claude Code and Codex used over the last 30 days, estimated at
//! API prices from the conversations on this PC and in the WSL distros with open tabs.

use super::sheet::{self, small};
use crate::spending::{self, cost_text, tokens_text, Report, Summary, Totals, PERIODS};
use crate::theme::Palette;
use crate::{iso, usage::Meter};
use eframe::egui::{self, Align2, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const ROWS: usize = 8;
const CHART: f32 = 96.0;
const DAY: i64 = 86_400;

/// Reads in the background; kept while agterm runs, so opening it again reads only what's new.
#[derive(Default)]
pub struct Scanner {
    meters: Mutex<Vec<Meter>>,
    state: Mutex<(bool, Option<Report>)>,
}

impl Scanner {
    pub fn start(self: &Arc<Self>, homes: Vec<PathBuf>, repaint: Arc<dyn Fn() + Send + Sync>) {
        if std::mem::replace(&mut self.state.lock().unwrap().0, true) {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let report = spending::scan(&homes, &mut me.meters.lock().unwrap());
            *me.state.lock().unwrap() = (false, Some(report));
            repaint();
        });
    }

    /// Self-test only: this instead of reading conversations.
    pub fn set(&self, report: Report) {
        *self.state.lock().unwrap() = (false, Some(report));
    }
}

pub struct UsageView {
    /// Days covered.
    pub period: usize,
}

pub enum Outcome {
    Open,
    Closed,
    ReadAgain,
}

impl UsageView {
    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, scanner: &Scanner) -> Outcome {
        let (busy, report) = scanner.state.lock().unwrap().clone();
        let (mut again, mut period) = (false, self.period);
        let open = sheet::show(ctx, p, "Usage", |ui| {
            again = ui.add_enabled(!busy, egui::Button::new(if busy { "Reading…" } else { "Read again" })).clicked();
            ui.add_space(6.0);
            for (days, name) in PERIODS.iter().rev() {
                ui.selectable_value(&mut period, *days, *name);
            }
        }, |ui| match &report {
            Some(report) => self.body(ui, p, report),
            None => small(ui, "Reading the last 30 days of Claude Code and Codex conversations. The first time can take a while; after that only what's new is read.", p.fg2()),
        });
        self.period = period;
        match (open, again) {
            (false, _) => Outcome::Closed,
            (_, true) => Outcome::ReadAgain,
            _ => Outcome::Open,
        }
    }

    fn body(&self, ui: &mut Ui, p: &Palette, report: &Report) {
        small(ui, "Claude Code and Codex conversations on this PC and in open WSL tabs' distros, estimated at API prices. Not your bill.", p.fg3());
        ui.add_space(12.0);
        let summary = report.summary(self.period);
        figures(ui, p, &summary.totals);
        ui.add_space(18.0);
        chart(ui, p, report, self.period);
        limits(ui, p, report.limits.as_ref());
        ui.add_space(18.0);
        let Summary { models, projects, .. } = summary;
        ui.spacing_mut().item_spacing.x = 36.0;
        ui.columns(2, |columns| {
            rows(&mut columns[0], p, "Models", &models);
            rows(&mut columns[1], p, "Projects", &projects);
        });
    }
}

/// "7 days: 36% used, resets Dec 26, 14:59" for each window Codex's last reply named.
fn limits(ui: &mut Ui, p: &Palette, limits: Option<&serde_json::Value>) {
    let now = iso::now();
    let windows = limits.and_then(|l| l["windows"].as_array()).into_iter().flatten().filter_map(|w| {
        let resets = iso::parse(w["resets_at"].as_str()?)?;
        let used = if resets > now { format!("{}% used, resets {}", w["used_percent"].as_f64()?, iso::moment_text(w["resets_at"].as_str()?)) } else { "reset since the last reply".into() };
        Some(format!("{}: {used}", w["name"].as_str()?))
    });
    let text = windows.collect::<Vec<_>>().join("  ·  ");
    if !text.is_empty() {
        ui.add_space(18.0);
        sheet::heading(ui, p, "Codex plan limits", 0);
        small(ui, text, p.fg2());
    }
}

fn figures(ui: &mut Ui, p: &Palette, t: &Totals) {
    let tokens = format!("{} in · {} out · {} cache", tokens_text(t.input), tokens_text(t.output), tokens_text(t.cache));
    let cells = [
        ("Estimated cost", cost_text(t), if t.partial { "Some models have no price".to_string() } else { "At API prices".into() }),
        ("Tokens", tokens_text(t.tokens()), tokens),
        ("Conversations", t.sessions.to_string(), "Subagents not counted".into()),
    ];
    ui.columns(3, |columns| {
        for (ui, (label, value, detail)) in columns.iter_mut().zip(cells) {
            ui.label(RichText::new(label).size(12.0).color(p.fg3()));
            ui.label(RichText::new(value).font(sheet::strong(24.0)).color(p.fg.color()));
            ui.label(RichText::new(detail).size(11.5).color(p.fg3()));
        }
    });
}

/// A bar for each day, by cost, or by tokens when nothing has a price; days in the period are solid.
fn chart(ui: &mut Ui, p: &Palette, report: &Report, period: usize) {
    sheet::heading(ui, p, "Last 30 days", 0);
    let (area, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), CHART), Sense::hover());
    let by_cost = report.days.iter().any(|d| d.cost > 0.0);
    let value = |d: &Totals| if by_cost { d.cost } else { d.tokens() as f64 };
    let most = report.days.iter().map(value).fold(0.0, f64::max);
    let step = area.width() / report.days.len().max(1) as f32;
    ui.painter().hline(area.x_range(), area.bottom(), Stroke::new(1.0, p.border()));
    for (i, day) in report.days.iter().enumerate() {
        let slot = Rect::from_min_size(Pos2::new(area.left() + i as f32 * step, area.top()), Vec2::new(step, CHART));
        let hover = ui.interact(slot, ui.id().with(("day", i)), Sense::hover());
        let age = report.days.len() - 1 - i;
        if value(day) > 0.0 {
            let height = ((value(day) / most) as f32 * (CHART - 6.0)).max(2.0);
            let bar = Rect::from_min_max(Pos2::new(slot.left() + 2.0, area.bottom() - height), Pos2::new(slot.right() - 2.0, area.bottom()));
            let color = if age < period || hover.hovered() { p.accent.color() } else { p.accent.over(p.bg, 0.35) };
            ui.painter().rect_filled(bar, egui::CornerRadius { nw: 2, ne: 2, sw: 0, se: 0 }, color);
        }
        hover.on_hover_text(format!("{}: {}, {} tokens", iso::day_text(&iso::format((report.today - age as i64) * DAY)), cost_text(day), tokens_text(day.tokens())));
    }
    let (labels, _) = ui.allocate_exact_size(Vec2::new(area.width(), 14.0), Sense::hover());
    let first = iso::day_text(&iso::format((report.today - report.days.len() as i64 + 1) * DAY));
    ui.painter().text(labels.left_center(), Align2::LEFT_CENTER, first, FontId::proportional(11.5), p.fg3());
    ui.painter().text(labels.right_center(), Align2::RIGHT_CENTER, "Today", FontId::proportional(11.5), p.fg3());
}

fn rows(ui: &mut Ui, p: &Palette, title: &str, list: &[(String, Totals)]) {
    sheet::heading(ui, p, title, 0);
    if list.is_empty() {
        small(ui, "Nothing in this period.", p.fg3());
    }
    for (i, (name, totals)) in list.iter().take(ROWS).enumerate() {
        let (row, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 24.0), Sense::hover());
        if i > 0 {
            ui.painter().hline(row.x_range(), row.top() - 2.0, Stroke::new(1.0, p.border()));
        }
        let font = FontId::proportional(12.5);
        ui.painter().text(row.right_center(), Align2::RIGHT_CENTER, cost_text(totals), font.clone(), p.fg.color());
        ui.painter().text(row.right_center() - Vec2::new(72.0, 0.0), Align2::RIGHT_CENTER, tokens_text(totals.tokens()), font.clone(), p.fg3());
        let place = Rect::from_min_max(row.min, row.max - Vec2::new(130.0, 0.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(place).layout(egui::Layout::left_to_right(egui::Align::Center)));
        child.add(egui::Label::new(RichText::new(name).font(font).color(p.fg2())).truncate());
        response.on_hover_text(name);
    }
    if list.len() > ROWS {
        small(ui, format!("{} more", list.len() - ROWS), p.fg3());
    }
}
