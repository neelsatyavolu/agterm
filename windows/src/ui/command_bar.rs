//! Ctrl+Shift+K: describe a command, Enter has it written, Enter again puts it at your prompt to
//! check (Ctrl+Enter runs it).

use crate::quick::{self, Request};
use crate::theme::Palette;
use eframe::egui::{self, FontFamily, FontId, Key, Modifiers, RichText};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const WIDTH: f32 = 600.0;

enum State {
    Typing,
    Writing(Receiver<Result<String, String>>),
    Written(String),
    Failed(String),
}

pub struct CommandBar {
    /// The tab it was opened in; it closes when you go to another.
    pub tab: String,
    request: String,
    state: State,
    cancelled: Arc<AtomicBool>,
}

pub enum Outcome {
    Open,
    Closed,
    /// Write a command for what was typed.
    Ask(String),
    /// Put this at the prompt; run it too when true.
    Insert(String, bool),
}

impl Drop for CommandBar {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

impl CommandBar {
    pub fn for_tab(tab: &str) -> CommandBar {
        CommandBar { tab: tab.into(), request: String::new(), state: State::Typing, cancelled: Default::default() }
    }

    pub fn ask(&mut self, request: Request, repaint: Arc<dyn Fn() + Send + Sync>) {
        let (sender, receiver) = channel();
        self.cancelled = Default::default();
        self.state = State::Writing(receiver);
        let cancelled = self.cancelled.clone();
        std::thread::spawn(move || {
            let _ = sender.send(quick::ask(&request, &cancelled));
            repaint();
        });
    }

    /// Self-test only: as if this had been written for `request`.
    pub fn written(tab: &str, request: &str, command: &str) -> CommandBar {
        let mut bar = CommandBar::for_tab(tab);
        bar.request = request.into();
        bar.state = State::Written(command.into());
        bar
    }

    fn settle(&mut self) {
        let State::Writing(receiver) = &self.state else { return };
        match receiver.try_recv() {
            Ok(Ok(command)) => self.state = State::Written(command),
            Ok(Err(problem)) => self.state = State::Failed(problem),
            Err(_) => {}
        }
    }

    fn keys(&self, ctx: &egui::Context) -> Option<Outcome> {
        let (enter, run, escape) = ctx.input_mut(|i| (i.consume_key(Modifiers::NONE, Key::Enter), i.consume_key(Modifiers::COMMAND, Key::Enter), i.consume_key(Modifiers::NONE, Key::Escape)));
        match (&self.state, enter || run) {
            _ if escape => Some(Outcome::Closed),
            (State::Written(command), true) => Some(Outcome::Insert(command.clone(), run)),
            (State::Typing | State::Failed(_), true) if !self.request.trim().is_empty() => Some(Outcome::Ask(self.request.trim().into())),
            _ => None,
        }
    }

    pub fn show(&mut self, ctx: &egui::Context, p: &Palette) -> Outcome {
        self.settle();
        if let Some(outcome) = self.keys(ctx) {
            return outcome;
        }
        let width = WIDTH.min(ctx.screen_rect().width() - 32.0);
        let area = egui::Area::new("command-bar".into()).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_TOP, [0.0, 62.0]);
        let shown = area.show(ctx, |ui| {
            super::style::popup(p).show(ui, |ui| {
                ui.set_width(width);
                egui::Frame::new().inner_margin(egui::Margin::symmetric(14, 11)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 8.0;
                    let field = egui::TextEdit::singleline(&mut self.request).hint_text(RichText::new("Describe a command").color(p.fg3()));
                    let edit = ui.add(field.font(FontId::proportional(15.0)).frame(false).margin(egui::Margin::ZERO).desired_width(f32::INFINITY));
                    edit.request_focus();
                    if edit.changed() {
                        // What was written no longer answers it.
                        self.cancelled.store(true, Ordering::Relaxed);
                        self.state = State::Typing;
                    }
                    self.result(ui, p);
                });
            });
        });
        let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| !shown.response.rect.contains(at)));
        if outside { Outcome::Closed } else { Outcome::Open }
    }

    fn result(&self, ui: &mut egui::Ui, p: &Palette) {
        let mono = FontId::new(13.0, FontFamily::Name("mono".into()));
        let hint = match &self.state {
            State::Typing => "Enter writes the command",
            State::Writing(_) => "Writing a command…",
            State::Written(command) => {
                ui.add(egui::Label::new(RichText::new(command).font(mono).color(p.fg.color())).wrap());
                "Enter puts it at your prompt · Ctrl+Enter runs it"
            }
            State::Failed(problem) => {
                ui.add(egui::Label::new(RichText::new(problem).size(12.5).color(p.warn().color())).wrap());
                "Enter tries again"
            }
        };
        ui.label(RichText::new(hint).size(11.5).color(p.fg3()));
    }
}
