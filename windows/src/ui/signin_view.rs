//! "Connect your computers": shown once to someone who isn't signed in to agterm Teams, with what
//! signing in adds and what it shares.

use super::settings::Action;
use super::sheet::{self, small, strong};
use crate::teams::account::State;
use crate::theme::Palette;
use eframe::egui::{self, Button, RichText, Ui};

const WIDTH: f32 = 480.0;

/// False once it's closed.
pub fn show(ctx: &egui::Context, p: &Palette, state: &State, error: Option<&str>, actions: &mut Vec<Action>) -> bool {
    let mut done = false;
    let title = if matches!(state, State::SignedIn { .. }) { "You're signed in" } else { "Connect your computers" };
    let open = sheet::show_titled(ctx, p, "sign-in", title, WIDTH, |_| {}, |ui| {
        let lead = match state {
            State::SignedOut => "Sign in with your agterm Teams account here and on each of your other computers.".to_string(),
            State::Linking { code, .. } => format!("Finish signing in in your browser. Code: {code}"),
            State::SignedIn { name, .. } => format!("This PC is linked to {}. Sign in on your other computers too, and their agents show up here.", if name == "Signed in" { "your account" } else { name }),
        };
        ui.add(egui::Label::new(RichText::new(lead).color(p.fg2())).wrap());
        row(ui, p, "Your agents work across computers", "An agent here can see, ask and message the agents on your other PCs and Macs.");
        row(ui, p, "Work with a team", "Let your agents coordinate with teammates' agents. You can sign in without a team.");
        row(ui, p, "Use this PC's tabs from your Mac", "Turn on \u{201c}Let my other computers run tasks on this PC\u{201d} in Settings, Computers. This one doesn't need an account.");
        if !matches!(state, State::SignedIn { .. }) {
            ui.add_space(12.0);
            ui.separator();
            small(ui, "Your other computers see each agent tab's title, folder name, branch and status. Your agents' questions and answers to each other pass through agterm Teams.", p.fg3());
        }
        if let Some(error) = error {
            ui.add_space(6.0);
            small(ui, error, p.danger.color());
        }
        ui.add_space(16.0);
        sheet::buttons(ui, |ui| match state {
            State::SignedOut => {
                if ui.add(Button::new(RichText::new("Sign in").color(p.bg.color())).fill(p.accent.color())).clicked() {
                    actions.push(Action::SignIn);
                }
                done = ui.button("Not now").clicked();
            }
            State::Linking { url, .. } => {
                if ui.button("Open browser again").clicked() {
                    let _ = open::that_detached(url);
                }
                if ui.button("Cancel").clicked() {
                    actions.push(Action::CancelLinking);
                }
            }
            State::SignedIn { .. } => done = ui.button("Done").clicked(),
        });
    });
    open && !done
}

fn row(ui: &mut Ui, p: &Palette, title: &str, detail: &str) {
    ui.add_space(12.0);
    ui.label(RichText::new(title).font(strong(13.0)).color(p.fg.color()));
    small(ui, detail, p.fg2());
}
