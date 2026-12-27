//! Pairing with another of your computers: the sheet that waits for it, and the one that asks
//! whether it may use this PC (`teams::links`).

use super::sheet::{self, small, QUESTION};
use crate::theme::Palette;
use eframe::egui::{self, Button, FontId, RichText, Ui};

/// False once it's cancelled.
pub fn waiting(ctx: &egui::Context, p: &Palette, name: &str, code: &str) -> bool {
    let mut cancelled = false;
    let open = sheet::show_titled(ctx, p, "link-waiting", &format!("Click Allow on {}", short(name)), QUESTION, |_| {}, |ui| {
        text(ui, p, &format!("agterm on {name} is asking whether this PC may use it. Check that it shows this code:"));
        code_row(ui, p, code, true);
        sheet::buttons(ui, |ui| cancelled = ui.button("Cancel").clicked());
    });
    open && !cancelled
}

/// False once it's closed.
pub fn failed(ctx: &egui::Context, p: &Palette, name: &str, error: &str) -> bool {
    let mut done = false;
    let open = sheet::show_titled(ctx, p, "link-failed", &format!("{} isn't connected", short(name)), QUESTION, |_| {}, |ui| {
        text(ui, p, error);
        ui.add_space(12.0);
        sheet::buttons(ui, |ui| done = ui.button("OK").clicked());
    });
    open && !done
}

/// Your answer, once there is one. Return does nothing, so a key meant for a tab can't allow it.
pub fn allow(ctx: &egui::Context, p: &Palette, name: &str, code: &str) -> Option<bool> {
    let mut answer = None;
    let open = sheet::show_titled(ctx, p, "link-allow", &format!("Let {} use this PC?", short(name)), QUESTION, |_| {}, |ui| {
        text(ui, p, &format!("It will be able to open and type in this PC's tabs and run commands here as you, until you make a new pairing code in Settings, Computers. Only allow it if you just asked from {name} and it shows this code:"));
        code_row(ui, p, code, false);
        small(ui, "If Windows Firewall asks next, allow agterm on private networks.", p.fg3());
        ui.add_space(10.0);
        sheet::buttons(ui, |ui| {
            if ui.add(Button::new(RichText::new("Allow").color(p.bg.color())).fill(p.accent.color())).clicked() {
                answer = Some(true);
            }
            if ui.button("Not now").clicked() {
                answer = Some(false);
            }
        });
    });
    if open { answer } else { answer.or(Some(false)) }
}

/// A title is one line; the text below has the whole name.
fn short(name: &str) -> String {
    const MAX: usize = 24;
    if name.chars().count() <= MAX { name.into() } else { name.chars().take(MAX - 1).chain(['…']).collect() }
}

fn text(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(p.fg2())).wrap());
}

fn code_row(ui: &mut Ui, p: &Palette, code: &str, waiting: bool) {
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(code).font(FontId::monospace(24.0)).color(p.fg.color()));
        if waiting {
            ui.add(egui::Spinner::new().size(16.0).color(p.fg3()));
        }
    });
    ui.add_space(10.0);
}
