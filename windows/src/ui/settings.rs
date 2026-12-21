//! The settings window: theme, font size, the profile Ctrl+T opens, agterm Teams and My
//! machines, and whether agents get consult.

use crate::persist::{Settings, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::profiles::Profile;
use crate::teams::account::State;
use crate::theme::{Palette, ThemeId};
use egui::{RichText, Ui};

/// What the window shows besides the settings themselves.
pub struct Facts<'a> {
    pub profiles: &'a [Profile],
    pub teams: State,
    pub teams_error: Option<String>,
    pub node: Option<String>,
    pub bundle: bool,
    pub socket: &'a str,
    pub wsl_node: Vec<(String, bool)>,
}

const LABEL_WIDTH: f32 = 110.0;

pub enum Action {
    SignIn,
    CancelLinking,
    SignOut,
}

fn heading(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).monospace().size(11.0).color(p.fg3()));
    ui.add_space(2.0);
}

fn row(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::vec2(LABEL_WIDTH, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.label(label);
        });
        // A column of the remaining width, so long text (paths) wraps inside the window.
        let rest = ui.available_width();
        ui.allocate_ui_with_layout(egui::vec2(rest, 20.0), egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true), body);
    });
}

pub fn show(ctx: &egui::Context, open: &mut bool, settings: &mut Settings, p: &Palette, facts: Facts, actions: &mut Vec<Action>) {
    let width = (ctx.screen_rect().width() - 40.0).clamp(260.0, 460.0);
    egui::Window::new("Settings")
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(width)
        .max_width(width)
        .anchor(egui::Align2::CENTER_TOP, [0.0, 70.0])
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            heading(ui, p, "Appearance");
            row(ui, "Theme", |ui| {
                ui.selectable_value(&mut settings.theme, ThemeId::Ink, "Ink (dark)");
                ui.selectable_value(&mut settings.theme, ThemeId::Paper, "Paper (light)");
            });
            row(ui, "Font size", |ui| {
                ui.add(egui::Slider::new(&mut settings.font_size, MIN_FONT_SIZE..=MAX_FONT_SIZE).step_by(1.0).suffix(" pt"));
                if ui.small_button("Reset").clicked() {
                    settings.font_size = DEFAULT_FONT_SIZE;
                }
            });
            heading(ui, p, "New tabs");
            row(ui, "Ctrl+T opens", |ui| {
                let current = settings.default_profile.clone().and_then(|id| facts.profiles.iter().find(|x| x.id == id).cloned())
                    .or_else(|| facts.profiles.first().cloned());
                egui::ComboBox::from_id_salt("default-profile")
                    .selected_text(current.map(|c| c.name).unwrap_or_default())
                    .width(220.0)
                    .show_ui(ui, |ui| {
                        for profile in facts.profiles {
                            ui.selectable_value(&mut settings.default_profile, Some(profile.id.clone()), &profile.name);
                        }
                    });
            });
            heading(ui, p, "Agents");
            let consult = match (&facts.node, facts.bundle) {
                (Some(node), true) => format!("On. Node.js: {node}"),
                (None, _) => "Off: install Node.js 22 or later, then restart agterm.".into(),
                (_, false) => "Off: the consult bundle is missing from agterm's folder.".into(),
            };
            row(ui, "consult", |ui| {
                ui.add(egui::Label::new(RichText::new(consult).color(p.fg2())).wrap());
            });
            for (distro, ok) in &facts.wsl_node {
                row(ui, distro, |ui| {
                    let text = if *ok { "Node.js 22+ found: other machines can ask its agents" } else { "No Node.js 22+: its agents can be messaged, not asked" };
                    ui.add(egui::Label::new(RichText::new(text).color(p.fg2())).wrap());
                });
            }
            row(ui, "Socket", |ui| {
                ui.add(egui::Label::new(RichText::new(facts.socket).monospace().size(11.0).color(p.fg3())).wrap());
            });
            heading(ui, p, "agterm Teams");
            teams(ui, p, &facts.teams, facts.teams_error.as_deref(), actions);
            ui.add_enabled_ui(matches!(facts.teams, State::SignedIn { .. }), |ui| {
                ui.checkbox(&mut settings.connect_machines, "Connect my other machines")
                    .on_hover_text("Lists this PC's agent tabs to your other computers signed in to the same account, and theirs to agents here.");
            });
        });
}

fn teams(ui: &mut Ui, p: &Palette, state: &State, error: Option<&str>, actions: &mut Vec<Action>) {
    match state {
        State::SignedOut => {
            row(ui, "Account", |ui| {
                ui.label(RichText::new("Not signed in").color(p.fg2()));
                if ui.button("Sign in…").clicked() {
                    actions.push(Action::SignIn);
                }
            });
        }
        State::Linking { code, url } => {
            row(ui, "Account", |ui| {
                ui.label(RichText::new(format!("Finish in your browser. Code: {code}")).color(p.fg2()));
                if ui.button("Cancel").clicked() {
                    actions.push(Action::CancelLinking);
                }
            });
            ui.hyperlink_to(RichText::new(url).size(11.0), url);
        }
        State::SignedIn { name, email } => {
            row(ui, "Account", |ui| {
                let who = email.as_ref().map(|e| format!("{name} ({e})")).unwrap_or_else(|| name.clone());
                ui.label(who);
                if ui.button("Sign out").clicked() {
                    actions.push(Action::SignOut);
                }
            });
        }
    }
    if let Some(error) = error {
        ui.label(RichText::new(error).color(p.danger.color()));
    }
}
