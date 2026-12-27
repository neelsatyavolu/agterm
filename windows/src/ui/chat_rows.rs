//! The chat's rows: your messages, replies, steps with their output or diff, and folded turns.

use super::markdown::{self, font};
use crate::changes::diff::{Kind, Line};
use crate::chat::{self, Action, Block, Row, Status, Step};
use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, CursorIcon, Label, Margin, Sense, Stroke, Ui, Vec2};
use std::collections::HashSet;

/// Lines shown before "more": of your message, an output, a live edit.
const MESSAGE: usize = 12;
const OUTPUT: usize = 40;
const EDIT: usize = 14;
/// Lines text up with your message's.
const INDENT: f32 = 22.0;

/// What you opened or closed: a block, and a step in it.
#[derive(Default)]
pub struct Opened {
    toggled: HashSet<(usize, usize)>,
    pub all: bool,
}

impl Opened {
    fn is(&self, at: (usize, usize)) -> bool {
        self.toggled.contains(&at) != self.all
    }

    fn toggle(&mut self, at: (usize, usize)) {
        if !self.toggled.remove(&at) {
            self.toggled.insert(at);
        }
    }
}

struct Look<'a> {
    size: f32,
    p: &'a Palette,
}

/// Pieces of one line, each with its color and weight.
fn line(parts: &[(&str, Color32, bool)], size: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    for (i, (text, color, bold)) in parts.iter().filter(|(t, _, _)| !t.is_empty()).enumerate() {
        let space = if i == 0 { 0.0 } else { size * 0.6 };
        job.append(text, space, TextFormat { font_id: font(size, *bold), color: *color, ..TextFormat::default() });
    }
    job
}

/// One line you click to open what's under it.
fn toggle(ui: &mut Ui, job: LayoutJob) -> bool {
    ui.add(Label::new(job).truncate().selectable(false).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

pub fn block(ui: &mut Ui, index: usize, block: &Block, opened: &mut Opened, size: f32, measure: f32, p: &Palette) {
    let look = Look { size, p };
    if let Block::Row(Row::User(text)) = block {
        return message(ui, index, text, opened, &look);
    }
    let width = (ui.available_width() - INDENT - 28.0).min(measure).max(80.0);
    ui.horizontal_top(|ui| {
        ui.add_space(INDENT);
        ui.vertical(|ui| {
            ui.set_width(width);
            match block {
                Block::Row(row) => step_or_text(ui, (index, 0), row, opened, &look),
                Block::Worked { steps, seconds } => {
                    let open = opened.is((index, 0));
                    let worked = seconds.map_or("Worked".into(), |s| format!("Worked {}", chat::duration(s)));
                    if toggle(ui, line(&[(arrow(open), p.fg3(), false), (&worked, p.fg2(), false), (&chat::summary(steps), p.fg3(), false)], size)) {
                        opened.toggle((index, 0));
                    }
                    for (i, row) in steps.iter().enumerate().filter(|_| open) {
                        ui.add_space(size * 0.7);
                        ui.push_id(i, |ui| step_or_text(ui, (index, i + 1), row, opened, &look));
                    }
                }
                Block::Changed(files) => {
                    let (added, removed) = files.iter().map(Step::counts).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
                    let title = if files.len() == 1 { "1 file changed".into() } else { format!("{} files changed", files.len()) };
                    ui.label(line(&[(&title, p.fg2(), false), (&format!("+{added}"), p.ok.color(), false), (&format!("−{removed}"), p.danger.color(), false)], size));
                    for (i, file) in files.iter().enumerate() {
                        ui.add_space(5.0);
                        let (open, (added, removed)) = (opened.is((index, i)), file.counts());
                        let parts = [(arrow(open), p.fg3(), false), (file.subject.as_str(), p.fg.color(), false), (&format!("+{added}"), p.ok.color(), false), (&format!("−{removed}"), p.danger.color(), false)];
                        if toggle(ui, line(&parts, size)) {
                            opened.toggle((index, i));
                        }
                        if open {
                            ui.add_space(4.0);
                            ui.push_id(i, |ui| diff(ui, &file.diff, usize::MAX, &look));
                        }
                    }
                }
            }
        });
    });
    ui.add_space(size * 1.1);
}

fn arrow(open: bool) -> &'static str {
    if open { "▾" } else { "▸" }
}

/// Your message: a band across the pane.
fn message(ui: &mut Ui, index: usize, text: &str, opened: &mut Opened, look: &Look) {
    let (p, size) = (look.p, look.size);
    let open = opened.is((index, 0));
    let lines = text.lines().count();
    let shown = if open { text.to_string() } else { text.lines().take(MESSAGE).collect::<Vec<_>>().join("\n") };
    ui.add_space(4.0);
    let frame = egui::Frame::NONE.fill(p.fg.over(p.bg, 0.045)).inner_margin(Margin { left: 14, right: 20, top: 10, bottom: 10 });
    let band = frame.show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.label(egui::RichText::new("›").font(font(size, true)).color(p.accent.color()));
            ui.vertical(|ui| {
                ui.add(Label::new(markdown::plain(&shown, size, p.fg.color())).wrap());
                if lines > MESSAGE && toggle(ui, line(&[(&if open { "Show less".to_string() } else { format!("{} more lines", lines - MESSAGE) }, p.fg3(), false)], size)) {
                    opened.toggle((index, 0));
                }
            });
        });
    });
    let rect = band.response.rect;
    for y in [rect.top(), rect.bottom()] {
        ui.painter().hline(rect.x_range(), y, Stroke::new(1.0, p.border()));
    }
    ui.add_space(size * 1.1);
}

fn step_or_text(ui: &mut Ui, at: (usize, usize), row: &Row, opened: &mut Opened, look: &Look) {
    let (p, size) = (look.p, look.size);
    match row {
        Row::User(text) => { ui.label(markdown::plain(text, size, p.fg.color())); }
        Row::Reply(text) => markdown::show(ui, text, size, p),
        Row::Interrupted => { ui.label(line(&[("Interrupted", p.warn().color(), false)], size)); }
        Row::Thinking(text) => {
            let open = opened.is(at);
            if toggle(ui, line(&[(arrow(open), p.fg3(), false), ("thinking", p.fg3(), false)], size)) {
                opened.toggle(at);
            }
            if open {
                ui.add_space(4.0);
                ui.add(Label::new(markdown::plain(text, size * 0.95, p.fg2())).wrap());
            }
        }
        Row::Step(step) if step.action == Action::Edit && !step.diff.is_empty() => edit(ui, at, step, opened, look),
        Row::Step(step) => call(ui, at, step, opened, look),
    }
}

/// How a step went, drawn: not every font has a check mark.
fn mark(ui: &mut Ui, status: Status, look: &Look) {
    let (p, side) = (look.p, look.size * 0.8);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(side + 2.0, look.size * 1.3), Sense::hover());
    let at = |x: f32, y: f32| rect.left_center() + Vec2::new(x, y) * side;
    let draw = |points: Vec<egui::Pos2>, color: Color32| { ui.painter().add(egui::Shape::line(points, Stroke::new(1.5, color))); };
    match status {
        Status::Running => { ui.painter().circle_filled(at(0.4, 0.0), side * 0.32, p.accent.color()); }
        Status::Ok => draw(vec![at(0.05, 0.05), at(0.32, 0.32), at(0.85, -0.32)], p.ok.color()),
        Status::Failed => {
            draw(vec![at(0.12, -0.3), at(0.72, 0.3)], p.danger.color());
            draw(vec![at(0.12, 0.3), at(0.72, -0.3)], p.danger.color());
        }
    }
}

fn call(ui: &mut Ui, at: (usize, usize), step: &Step, opened: &mut Opened, look: &Look) {
    let (p, size) = (look.p, look.size);
    let open = opened.is(at);
    let subject = step.subject.lines().next().unwrap_or("");
    let first = step.output.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    let run = step.action == Action::Run;
    let more = !step.output.is_empty() || step.subject.lines().count() > 1;
    let parts = [
        (if run { "$" } else { step.verb.as_str() }, if run { p.fg3() } else { p.fg.color() }, false),
        (subject, if run { p.fg.color() } else { p.fg2() }, false),
        (if open || step.action == Action::Read { "" } else { first }, p.fg3(), false),
        (if more { arrow(open) } else { "" }, p.fg3(), false),
    ];
    let clicked = ui.horizontal(|ui| {
        mark(ui, step.status, look);
        toggle(ui, line(&parts, size))
    }).inner;
    if clicked && more {
        opened.toggle(at);
    }
    if !open || !more {
        return;
    }
    ui.add_space(5.0);
    let mut text = if step.subject.lines().count() > 1 { format!("{}\n\n", step.subject) } else { String::new() };
    let lines = step.output.lines().count();
    text.push_str(&step.output.lines().take(OUTPUT).collect::<Vec<_>>().join("\n"));
    if lines > OUTPUT {
        text.push_str(&format!("\n… {} more lines in the terminal", lines - OUTPUT));
    }
    markdown::code_box(ui, at, markdown::plain(text.trim_end(), size * 0.93, if step.status == Status::Failed { p.fg.color() } else { p.fg2() }), p);
}

fn edit(ui: &mut Ui, at: (usize, usize), step: &Step, opened: &mut Opened, look: &Look) {
    let (p, size) = (look.p, look.size);
    let open = opened.is(at);
    let (added, removed) = step.counts();
    let parts = [(step.verb.as_str(), p.fg.color(), true), (step.subject.as_str(), p.fg2(), false), (&format!("+{added}"), p.ok.color(), false), (&format!("−{removed}"), p.danger.color(), false)];
    ui.horizontal(|ui| {
        if step.status != Status::Ok {
            mark(ui, step.status, look);
        }
        ui.add(Label::new(line(&parts, size)).truncate());
    });
    ui.add_space(5.0);
    diff(ui, &step.diff, if open { usize::MAX } else { EDIT }, look);
    if step.diff.len() > EDIT {
        ui.add_space(4.0);
        let text = if open { "Show less".to_string() } else { format!("{} more lines", step.diff.len() - EDIT) };
        if toggle(ui, line(&[(&text, p.fg3(), false)], size)) {
            opened.toggle(at);
        }
    }
}

fn diff(ui: &mut Ui, lines: &[Line], limit: usize, look: &Look) {
    let (p, size) = (look.p, look.size * 0.93);
    let height = (size * 1.45).round();
    let frame = egui::Frame::NONE.stroke(Stroke::new(1.0, p.border())).corner_radius(5.0).inner_margin(Margin::symmetric(1, 4));
    frame.show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for l in lines.iter().take(limit) {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
            let (sign, tint, color) = match l.kind {
                Kind::Added => ("+", Some(p.ok), p.fg.color()),
                Kind::Removed => ("−", Some(p.danger), p.fg.color()),
                _ => ("", None, p.fg2()),
            };
            let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
            if let Some(tint) = tint {
                painter.rect_filled(rect, 0.0, tint.over(p.bg, 0.15));
                painter.text(rect.left_center() + Vec2::new(11.0, 0.0), egui::Align2::LEFT_CENTER, sign, font(size, false), tint.color());
            }
            painter.text(rect.left_center() + Vec2::new(30.0, 0.0), egui::Align2::LEFT_CENTER, l.text.replace('\t', "    "), font(size, false), color);
        }
    });
}
