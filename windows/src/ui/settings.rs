//! Settings, over the terminal: a list of pages on the left and the chosen one's rows, laid out
//! like the Mac app's Settings window.

use super::icons::{self, Icon};
use super::computers::Computers;
use super::tasks::Tasks;
use crate::agents::AgentKind;
use crate::permissions;
use crate::teams::sessions::State as TeamState;
use crate::persist::{Settings, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::profiles::Profile;
use crate::teams::account::State;
use crate::theme::{Palette, ThemeId};
use crate::update::{feed::Release, State as UpdateState};
use egui::{Align, Align2, FontFamily, FontId, Layout, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2};

const WIDTH: f32 = 680.0;
/// The window is as tall as its page needs, within these.
const MIN_HEIGHT: f32 = 250.0;
const MAX_HEIGHT: f32 = 560.0;
const NAV_WIDTH: f32 = 160.0;
const HEADER: f32 = 48.0;
const LABEL_WIDTH: f32 = 120.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    General,
    Appearance,
    Agents,
    Teams,
    Computers,
}

pub const PAGES: [Page; 5] = [Page::General, Page::Appearance, Page::Agents, Page::Teams, Page::Computers];

impl Page {
    pub fn title(self) -> &'static str {
        match self {
            Page::General => "General",
            Page::Appearance => "Appearance",
            Page::Agents => "Agents",
            Page::Teams => "Teams",
            Page::Computers => "Computers",
        }
    }
}

/// What the window shows besides the settings themselves.
pub struct Facts<'a> {
    pub profiles: &'a [Profile],
    pub teams: State,
    pub teams_error: Option<String>,
    pub team: TeamState,
    pub node: Option<String>,
    pub bundle: bool,
    pub agents: &'a [&'static AgentKind],
    pub wsl_node: Vec<(String, bool)>,
    pub update: UpdateState,
    pub tasks: &'a Tasks,
    pub computers: &'a std::cell::RefCell<Computers>,
    /// Your computers signed in to the same account.
    pub signed_in: Vec<crate::teams::links::Computer>,
}

pub enum Action {
    SignIn,
    CancelLinking,
    SignOut,
    Team(String),
    ShareWithTeam { enabled: bool, messages: bool },
    CheckForUpdates,
    InstallUpdate(Release),
    RunTasks(bool),
    NewPairingCode,
    Connect(crate::teams::links::Computer),
    Copy(String),
}

/// Draws the window; false once it's closed (its button, Escape or a click outside).
pub fn show(ctx: &egui::Context, page: &mut Page, settings: &mut Settings, p: &Palette, facts: Facts, actions: &mut Vec<Action>) -> bool {
    let screen = ctx.screen_rect();
    let measured = egui::Id::new(("settings-height", page.title()));
    let height = ctx.data(|d| d.get_temp::<f32>(measured)).unwrap_or(MIN_HEIGHT).clamp(MIN_HEIGHT, MAX_HEIGHT);
    let size = Vec2::new(WIDTH, height).min(screen.size() - Vec2::new(24.0, 74.0));
    let rect = Rect::from_min_size(Pos2::new(screen.center().x - size.x / 2.0, (screen.height() * 0.14).max(62.0).min(screen.height() - size.y - 12.0)), size);
    let mut open = !ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    // Dims what's behind it and takes its clicks.
    egui::Area::new("settings-shade".into()).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let shade = ui.allocate_response(screen.size(), Sense::click());
        ui.painter().rect_filled(screen, 0.0, egui::Color32::from_black_alpha(if p.is_dark { 110 } else { 50 }));
        open &= !shade.clicked();
    });
    egui::Area::new("settings".into()).order(egui::Order::Foreground).fixed_pos(rect.min).show(ctx, |ui| {
        ui.painter().add(super::style::popup(p).fill(p.bg.color()).paint(rect));
        ui.interact(rect, ui.id().with("body"), Sense::click());
        let nav = Rect::from_min_size(rect.min, Vec2::new(NAV_WIDTH, rect.height()));
        ui.painter().rect_filled(nav.shrink(1.0), egui::CornerRadius { nw: 6, sw: 6, ne: 0, se: 0 }, p.chrome().color());
        ui.painter().vline(nav.right(), rect.y_range(), Stroke::new(1.0, p.border()));
        for (i, item) in PAGES.into_iter().enumerate() {
            let row = Rect::from_min_size(nav.min + Vec2::new(8.0, 12.0 + i as f32 * 32.0), Vec2::new(NAV_WIDTH - 16.0, 29.0));
            nav_row(ui, p, row, item, page);
        }
        let head = Rect::from_min_max(Pos2::new(nav.right(), rect.top()), Pos2::new(rect.right(), rect.top() + HEADER));
        ui.painter().text(head.left_center() + Vec2::new(24.0, 2.0), Align2::LEFT_CENTER, page.title(), FontId::new(16.0, FontFamily::Name("ui-strong".into())), p.fg.color());
        open &= !icons::button(ui, Rect::from_center_size(head.right_center() - Vec2::new(24.0, 0.0), Vec2::splat(26.0)), Icon::Close, p, false, "Close (Esc)").clicked();
        let body = Rect::from_min_max(Pos2::new(nav.right() + 24.0, head.bottom()), rect.max - Vec2::new(12.0, 12.0));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
        let page_shown = egui::ScrollArea::vertical().id_salt(page.title()).auto_shrink(false).show(&mut child, |ui| {
            ui.set_max_width(body.width() - 14.0);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
            match page {
                Page::General => general(ui, settings, p, &facts, actions),
                Page::Appearance => appearance(ui, settings, p),
                Page::Agents => agents(ui, settings, p, &facts),
                Page::Teams => teams_page(ui, settings, p, &facts, actions),
                Page::Computers => computers(ui, settings, p, &facts, actions),
            }
        });
        let needed = (page_shown.content_size.y + HEADER + 24.0).ceil();
        if needed != height {
            ctx.data_mut(|d| d.insert_temp(measured, needed));
            if needed.clamp(MIN_HEIGHT, MAX_HEIGHT) != height {
                ctx.request_repaint();
            }
        }
    });
    open
}

fn nav_row(ui: &Ui, p: &Palette, row: Rect, item: Page, page: &mut Page) {
    let response = ui.interact(row, ui.id().with(item.title()), Sense::click());
    if *page == item || response.hovered() {
        ui.painter().rect_filled(row, 4.0, p.fg.over(p.chrome(), if *page == item { 0.10 } else { 0.05 }));
    }
    let color = if *page == item { p.fg.color() } else { p.fg2() };
    ui.painter().text(row.left_center() + Vec2::new(10.0, 0.0), Align2::LEFT_CENTER, item.title(), FontId::proportional(13.0), color);
    if response.clicked() {
        *page = item;
    }
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(8.0);
    ui.label(RichText::new(text).font(FontId::new(13.0, FontFamily::Name("ui-strong".into()))));
}

fn note(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(p.fg2())).wrap());
}

fn row(ui: &mut Ui, label: &str, body: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(Vec2::new(LABEL_WIDTH, 24.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(LABEL_WIDTH);
            ui.label(label);
        });
        // A column of the remaining width, so long text (paths) wraps inside the window.
        let rest = ui.available_width();
        ui.allocate_ui_with_layout(Vec2::new(rest, 24.0), Layout::left_to_right(Align::Center).with_main_wrap(true), body);
    });
}

fn general(ui: &mut Ui, settings: &mut Settings, p: &Palette, facts: &Facts, actions: &mut Vec<Action>) {
    row(ui, "Ctrl+T opens", |ui| {
        let wanted = settings.default_profile.as_ref();
        let current = wanted.and_then(|id| facts.profiles.iter().find(|x| &x.id == id)).or(facts.profiles.first());
        egui::ComboBox::from_id_salt("default-profile").selected_text(current.map(|c| c.name.as_str()).unwrap_or_default()).width(220.0).show_ui(ui, |ui| {
            for profile in facts.profiles {
                ui.selectable_value(&mut settings.default_profile, Some(profile.id.clone()), &profile.name);
            }
        });
    });
    ui.checkbox(&mut settings.keep_running, "Keep tabs running when agterm quits");
    note(ui, p, "Agents keep working, and their tabs are back when you open agterm again. Ctrl+Shift+P has \u{201c}Quit and end all tabs\u{201d}.");
    ui.checkbox(&mut settings.keep_awake, "Keep this PC awake while agents work");
    note(ui, p, "It doesn't go to sleep on its own while an agent is working. The screen still turns off, and closing the lid still sleeps.");
    heading(ui, "Notifications");
    note(ui, p, "For tabs you aren't looking at. Clicking one opens its tab.");
    ui.checkbox(&mut settings.notify_attention, "When an agent needs you");
    ui.checkbox(&mut settings.notify_complete, "When an agent finishes");
    ui.checkbox(&mut settings.notify_sound, "Play a sound");
    heading(ui, "Updates");
    updates(ui, p, &facts.update, actions);
    ui.checkbox(&mut settings.check_updates, "Check for updates every day");
}

fn updates(ui: &mut Ui, p: &Palette, state: &UpdateState, actions: &mut Vec<Action>) {
    let check = |ui: &mut Ui, actions: &mut Vec<Action>| {
        if ui.button("Check now").clicked() {
            actions.push(Action::CheckForUpdates);
        }
    };
    let version = format!("agterm {}", crate::VERSION);
    match state {
        UpdateState::Current(checked) => {
            ui.horizontal(|ui| {
                ui.label(if checked.is_some() { format!("{version} is the newest version") } else { version });
                check(ui, actions);
            });
        }
        UpdateState::Checking => {
            ui.label(format!("{version}. Checking for a newer version…"));
        }
        UpdateState::Available(release) => {
            ui.horizontal(|ui| {
                ui.label(format!("agterm {} is ready; you have {}", release.version, crate::VERSION));
                if ui.button("Update and restart").clicked() {
                    actions.push(Action::InstallUpdate(release.clone()));
                }
            });
            egui::Frame::new().fill(p.chrome().color()).corner_radius(4.0).inner_margin(10.0).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt("notes").max_height(150.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    for line in release.notes.lines().filter(|l| !l.trim().is_empty()) {
                        note(ui, p, &line.trim_start_matches("- ").replace("**", ""));
                    }
                });
            });
        }
        UpdateState::Downloading(release, got) => {
            ui.label(format!("Downloading agterm {}…", release.version));
            ui.add(egui::ProgressBar::new(*got as f32 / release.size.max(1) as f32).desired_height(6.0).fill(p.accent.color()));
        }
        UpdateState::Restarting => {
            ui.label("Restarting…");
        }
        UpdateState::Failed(error) => {
            ui.horizontal(|ui| {
                ui.label(version);
                check(ui, actions);
            });
            problem(ui, p, error);
        }
    }
}

fn problem(ui: &mut Ui, p: &Palette, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.5).color(p.danger.color())).wrap());
}

fn appearance(ui: &mut Ui, settings: &mut Settings, p: &Palette) {
    row(ui, "Theme", |ui| {
        for (id, name) in [(ThemeId::Ink, "Ink (dark)"), (ThemeId::Paper, "Paper (light)")] {
            let palette = crate::theme::palette(id);
            let (rect, response) = ui.allocate_exact_size(Vec2::new(162.0, 88.0), Sense::click());
            theme_card(ui, rect, palette, name, settings.theme == id, p);
            if response.clicked() {
                settings.theme = id;
            }
        }
    });
    ui.add_space(6.0);
    row(ui, "Tabs", |ui| {
        ui.radio_value(&mut settings.tabs_on_left, false, "Along the top");
        ui.add_space(8.0);
        ui.radio_value(&mut settings.tabs_on_left, true, "On the left");
    });
    ui.add_space(6.0);
    row(ui, "Text size", |ui| {
        ui.spacing_mut().slider_width = 180.0;
        ui.add(egui::Slider::new(&mut settings.font_size, MIN_FONT_SIZE..=MAX_FONT_SIZE).step_by(1.0).suffix(" pt"));
        if settings.font_size != DEFAULT_FONT_SIZE && ui.button("Reset").clicked() {
            settings.font_size = DEFAULT_FONT_SIZE;
        }
    });
    note(ui, p, "Ctrl+= and Ctrl+- change it from any tab.");
}

/// A small terminal in the theme's own colors.
fn theme_card(ui: &Ui, rect: Rect, t: &Palette, name: &str, on: bool, p: &Palette) {
    let painter = ui.painter();
    let border = if on { Stroke::new(2.0, p.accent.color()) } else { Stroke::new(1.0, p.fg.over(p.bg, 0.2)) };
    painter.rect(rect, 5.0, t.bg.color(), border, egui::StrokeKind::Inside);
    let font = FontId::new(10.0, FontFamily::Name("mono".into()));
    let line = |i: f32, x: f32, text: &str, color| painter.text(rect.min + Vec2::new(12.0 + x, 12.0 + i * 15.0), Align2::LEFT_TOP, text, font.clone(), color);
    let prompt = line(0.0, 0.0, "> ", t.fg3());
    line(0.0, prompt.width(), "npm test", t.fg.color());
    line(1.0, 0.0, "14 passed", t.ok.color());
    painter.text(rect.left_bottom() + Vec2::new(12.0, -10.0), Align2::LEFT_BOTTOM, name, FontId::proportional(12.5), t.fg.color());
}

/// A switch for each installed agent that can start without asking.
fn skip_permissions(ui: &mut Ui, settings: &mut Settings, p: &Palette, agents: &[&'static AgentKind]) {
    let can: Vec<_> = agents.iter().filter_map(|a| Some((a, permissions::flags(a.id)?))).collect();
    if can.is_empty() {
        return;
    }
    heading(ui, "Skip permission prompts");
    note(ui, p, "These agents run commands and edit files without asking first. Codex's flag also turns off its sandbox. Runs where you pass a permission flag yourself stay as they are.");
    for (agent, flags) in can {
        let was = settings.skip_permissions.iter().any(|a| a == agent.id);
        let mut on = was;
        ui.horizontal(|ui| {
            ui.checkbox(&mut on, agent.title);
            ui.label(RichText::new(flags.join(" ")).font(FontId::new(11.5, FontFamily::Name("mono".into()))).color(p.fg3()));
        });
        if on != was {
            let others = settings.skip_permissions.iter().filter(|a| *a != agent.id).cloned();
            settings.skip_permissions = others.chain(on.then(|| agent.id.to_string())).collect();
        }
    }
}

fn agents(ui: &mut Ui, settings: &mut Settings, p: &Palette, facts: &Facts) {
    note(ui, p, "Agents started in agterm get one set of tools, named agterm: project memory, the other agents in your tabs and on your computers, second opinions, and tabs of their own. Nothing is added to the agents' own settings.");
    let state = match (&facts.node, facts.bundle) {
        (Some(node), true) => format!("On, using {node}"),
        (None, _) => "Off. Install Node.js 22 or later, then restart agterm.".into(),
        (_, false) => "Off. The mcp folder is missing next to agterm.exe; download agterm again.".into(),
    };
    row(ui, "agterm's tools", |ui| {
        ui.add(egui::Label::new(RichText::new(state).color(p.fg2())).wrap());
    });
    for (distro, ok) in &facts.wsl_node {
        row(ui, distro, |ui| {
            let text = if *ok { "Your other computers can ask its agents questions" } else { "Install Node.js 22 or later in it to let other computers ask its agents questions" };
            ui.add(egui::Label::new(RichText::new(text).color(p.fg2())).wrap());
        });
    }
    skip_permissions(ui, settings, p, facts.agents);
}

fn teams_page(ui: &mut Ui, settings: &mut Settings, p: &Palette, facts: &Facts, actions: &mut Vec<Action>) {
    heading(ui, "agterm Teams");
    teams(ui, p, &facts.teams, facts.teams_error.as_deref(), actions);
    ui.add_enabled_ui(matches!(facts.teams, State::SignedIn { .. }), |ui| {
        ui.checkbox(&mut settings.connect_machines, "Connect my other computers");
    });
    note(ui, p, "Agents here and on your computers signed in to the same account can see, ask and message each other.");
    if matches!(facts.teams, State::SignedIn { .. }) {
        team_sessions(ui, p, &facts.team, actions);
    }
}

fn computers(ui: &mut Ui, settings: &mut Settings, p: &Palette, facts: &Facts, actions: &mut Vec<Action>) {
    heading(ui, "Use this PC from other computers");
    let tasks = facts.tasks.state();
    let mut on = settings.run_tasks;
    if ui.add_enabled(!tasks.busy, egui::Checkbox::new(&mut on, "Let my other computers use this PC")).changed() {
        actions.push(Action::RunTasks(on));
    }
    note(ui, p, "Your Macs can open this PC's tabs, and agents on your Macs and other PCs can send builds and tests here. It starts when you sign in and keeps running with agterm closed. Anyone with the pairing code can run commands as you.");
    if tasks.separate && !settings.run_tasks {
        note(ui, p, "agterm-worker is doing this now. Turning this on takes over from it and removes it; your computers stay paired.");
    }
    if let Some(code) = tasks.code.as_ref().filter(|_| settings.run_tasks) {
        ui.horizontal(|ui| {
            if ui.button("Copy pairing code").on_hover_text("Paste it in Settings → Macs & PCs on a Mac, or Settings → Computers on a PC").clicked() {
                actions.push(Action::Copy(code.clone()));
            }
            if ui.button("New code").on_hover_text("Computers with the old code have to be paired again").clicked() {
                actions.push(Action::NewPairingCode);
            }
            let state = if tasks.busy { "Starting…" } else if tasks.running { "Running" } else { "Not running" };
            ui.label(RichText::new(state).color(p.fg2()));
        });
        note(ui, p, "If Windows Firewall asks, allow agterm on private networks.");
    }
    if let Some(error) = &tasks.error {
        problem(ui, p, error);
    }
    ui.add_space(6.0);
    heading(ui, "Send tasks to other computers");
    let mut connect = None;
    let others = crate::teams::links::unpaired(&facts.signed_in, &facts.computers.borrow().names(), &settings.linked);
    let error = facts.computers.borrow_mut().show(ui, p, &others, &mut connect);
    actions.extend(connect.map(Action::Connect));
    note(ui, p, "Agents here can run builds and tests on these with agterm-remote, in a copy of the project. Computers signed in to your account appear by themselves: click Connect, then Allow on the other one. Or paste the code from its agterm Settings. New tabs' agents are told about it.");
    if let Some(error) = error {
        problem(ui, p, &error);
    }
}

fn team_sessions(ui: &mut Ui, p: &Palette, state: &TeamState, actions: &mut Vec<Action>) {
    ui.add_space(6.0);
    heading(ui, "Team sessions");
    if state.teams.is_empty() {
        note(ui, p, if state.error.is_some() || state.busy { "" } else { "You aren't in a team yet. Create or join one at teams.agterm.dev." });
    }
    if state.teams.len() > 1 {
        row(ui, "Team", |ui| {
            let name = state.teams.iter().find(|t| Some(&t.id) == state.team.as_ref()).map_or("", |t| t.name.as_str());
            egui::ComboBox::from_id_salt("team").width(220.0).selected_text(name).show_ui(ui, |ui| {
                for team in &state.teams {
                    if ui.selectable_label(Some(&team.id) == state.team.as_ref(), &team.name).clicked() {
                        actions.push(Action::Team(team.id.clone()));
                    }
                }
            });
        });
    }
    if !state.teams.is_empty() {
        let (mut on, mut messages) = (state.enabled, state.accept_messages);
        if ui.add_enabled(!state.busy, egui::Checkbox::new(&mut on, "Let my agents coordinate with my team's agents")).changed() {
            actions.push(Action::ShareWithTeam { enabled: on, messages: false });
        }
        if ui.add_enabled(on && !state.busy, egui::Checkbox::new(&mut messages, "Let teammates' agents message my agents")).changed() {
            actions.push(Action::ShareWithTeam { enabled: true, messages });
        }
        note(ui, p, "Teammates who turn this on share a board in each repo with you, and see each agent tab's title, folder name, branch and status. Their agents can ask a read-only copy of a tab a question. Messages are marked as coming from a teammate's agent.");
    }
    if let Some(error) = &state.error {
        problem(ui, p, error);
    }
}

fn teams(ui: &mut Ui, p: &Palette, state: &State, error: Option<&str>, actions: &mut Vec<Action>) {
    match state {
        State::SignedOut => {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Not signed in").color(p.fg2()));
                if ui.button("Sign in…").clicked() {
                    actions.push(Action::SignIn);
                }
            });
        }
        State::Linking { code, url } => {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("Finish in your browser. Code: {code}")).color(p.fg2()));
                if ui.button("Cancel").clicked() {
                    actions.push(Action::CancelLinking);
                }
            });
            ui.hyperlink_to(RichText::new(url).size(12.0), url);
        }
        State::SignedIn { name, email } => {
            ui.horizontal(|ui| {
                ui.label(email.as_ref().map(|e| format!("{name} ({e})")).unwrap_or_else(|| name.clone()));
                if ui.button("Sign out").clicked() {
                    actions.push(Action::SignOut);
                }
            });
        }
    }
    if let Some(error) = error {
        problem(ui, p, error);
    }
}
