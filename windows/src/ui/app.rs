//! The window: tab strip on top, the selected tab's terminal below, the settings window.

use super::keys::{self, Command};
use super::selftest::SelfTest;
use super::services::{self, Services};
use super::tab::Tab;
use super::{poller::Watch, settings, style, tabbar};
use crate::hub::UiRequest;
use crate::persist::{self, Settings, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::profiles::{self, Profile};
use crate::term::render;
use crate::theme::{palette, ThemeId};
use crate::paths;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct App {
    pub(crate) profiles: Vec<Profile>,
    pub(crate) tabs: Vec<Tab>,
    pub(crate) selected: usize,
    pub(crate) settings: Settings,
    pub(crate) services: Services,
    pub(crate) renaming: Option<(usize, String)>,
    pub(crate) settings_open: bool,
    pub(crate) selftest: Option<SelfTest>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    applied_theme: Option<ThemeId>,
    last_refresh: Instant,
    last_saved: Option<persist::State>,
    window_title: String,
    next_number: u64,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> App {
        style::install_fonts(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        let state = persist::load(&paths::state_file());
        let profiles = profiles::discover();
        let services = services::start(repaint.clone(), &state.settings, &profiles);
        let selftest = SelfTest::from_env();
        let mut app = App {
            profiles,
            tabs: Vec::new(),
            selected: 0,
            settings: state.settings.clone(),
            services,
            renaming: None,
            settings_open: false,
            selftest,
            repaint,
            applied_theme: None,
            last_refresh: Instant::now() - Duration::from_secs(1),
            last_saved: None,
            window_title: String::new(),
            next_number: 1,
        };
        if let Some(theme) = app.selftest.as_ref().and_then(|t| t.theme) {
            app.settings.theme = theme;
        }
        if app.selftest.is_none() {
            for saved in &state.tabs {
                if let Some(profile) = app.profiles.iter().find(|p| p.id == saved.profile).cloned() {
                    app.open_tab(profile, Some(saved));
                }
            }
            app.selected = state.selected.min(app.tabs.len().saturating_sub(1));
        }
        if app.tabs.is_empty() && app.selftest.is_none() {
            app.new_tab(None);
        }
        app
    }

    pub(crate) fn default_profile(&self) -> Option<Profile> {
        let wanted = self.settings.default_profile.as_ref();
        wanted.and_then(|id| self.profiles.iter().find(|p| &p.id == id)).or(self.profiles.first()).cloned()
    }

    pub(crate) fn new_tab(&mut self, profile_id: Option<&str>) {
        let profile = profile_id.and_then(|id| self.profiles.iter().find(|p| p.id == id).cloned()).or_else(|| self.default_profile());
        if let Some(profile) = profile {
            if self.open_tab(profile, None) {
                self.selected = self.tabs.len() - 1;
            }
        }
    }

    fn open_tab(&mut self, profile: Profile, saved: Option<&persist::SavedTab>) -> bool {
        if let Some(distro) = profile.wsl_distro() {
            self.services.check_wsl_node(distro);
        }
        self.next_number += 1;
        match Tab::open(profile.clone(), saved, &self.services.setup, self.next_number, self.repaint.clone()) {
            Ok(tab) => {
                self.tabs.push(tab);
                true
            }
            Err(e) => {
                self.services.problems.push(format!("Couldn't start {}: {e}", profile.name));
                false
            }
        }
    }

    fn close_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tabs.remove(i);
            if self.selected >= self.tabs.len() || (i < self.selected) {
                self.selected = self.selected.saturating_sub(1);
            }
            self.renaming = None;
        }
    }

    fn run(&mut self, ctx: &egui::Context, command: Command) {
        let n = self.tabs.len();
        match command {
            Command::NewTab => self.new_tab(None),
            Command::CloseTab => self.close_tab(self.selected),
            Command::NextTab if n > 0 => self.selected = (self.selected + 1) % n,
            Command::PrevTab if n > 0 => self.selected = (self.selected + n - 1) % n,
            Command::SelectTab(i) => self.selected = if i == 8 { n.saturating_sub(1) } else { i.min(n.saturating_sub(1)) },
            Command::Copy(text) => ctx.copy_text(text),
            Command::FontBigger => self.settings.font_size = (self.settings.font_size + 1.0).min(MAX_FONT_SIZE),
            Command::FontSmaller => self.settings.font_size = (self.settings.font_size - 1.0).max(MIN_FONT_SIZE),
            Command::FontReset => self.settings.font_size = DEFAULT_FONT_SIZE,
            Command::Settings => self.settings_open = !self.settings_open,
            _ => {}
        }
    }

    /// Twice a second: the poller's findings into each tab, then the snapshot for consult.
    fn refresh(&mut self) {
        let now = Instant::now();
        let found = self.services.poller.found.lock().unwrap().clone();
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            tab.refresh(found.get(&tab.id), i == self.selected, now);
        }
        *self.services.poller.watch.lock().unwrap() = self
            .tabs
            .iter()
            .map(|t| Watch { tab_id: t.id.clone(), shell_pid: t.term.pid, wsl_distro: t.profile.wsl_distro().map(String::from) })
            .collect();
        let links: HashMap<_, _> = self.tabs.iter().map(|t| (t.id.clone(), t.term.link())).collect();
        self.services.hub.update(self.tabs.iter().map(Tab::info).collect(), links);
    }

    /// What agents asked the window for (open_tab, close_tab, notify_user).
    fn serve_requests(&mut self) {
        while let Some((request, reply)) = self.services.hub.next_request() {
            let answer = match request {
                UiRequest::Open { like, cwd, command, title, focus } => self.open_for_agent(&like, cwd, command, title, focus),
                UiRequest::Close { tab_id } => match self.tabs.iter().position(|t| t.id == tab_id) {
                    Some(i) => {
                        self.close_tab(i);
                        Ok(tab_id)
                    }
                    None => Err("That tab just closed.".into()),
                },
                UiRequest::Notify { .. } => Err("Notifications aren't in agterm for Windows yet.".into()),
            };
            self.refresh();
            let _ = reply.send(answer);
        }
    }

    /// A tab like the agent's own, at the end of the strip; you stay where you are unless it asked for focus.
    fn open_for_agent(&mut self, like: &str, cwd: String, command: Option<String>, title: Option<String>, focus: bool) -> Result<String, String> {
        let profile = self.tabs.iter().find(|t| t.id == like).map(|t| t.profile.clone()).ok_or("Your tab just closed.")?;
        let saved = persist::SavedTab { id: uuid::Uuid::new_v4().to_string(), profile: profile.id.clone(), name: title, title: None, cwd: Some(cwd) };
        if !self.open_tab(profile, Some(&saved)) {
            return Err(self.services.problems.last().cloned().unwrap_or_default());
        }
        if let Some(tab) = self.tabs.last_mut() {
            tab.pending_command = command;
        }
        if focus {
            self.selected = self.tabs.len() - 1;
        }
        Ok(saved.id)
    }

    pub(crate) fn state(&self) -> persist::State {
        persist::State { settings: self.settings.clone(), tabs: self.tabs.iter().map(Tab::saved).collect(), selected: self.selected }
    }

    fn save_if_changed(&mut self) {
        if self.selftest.is_some() {
            return;
        }
        let state = self.state();
        if self.last_saved.as_ref() != Some(&state) {
            if let Err(e) = persist::save(&paths::state_file(), &state) {
                eprintln!("agterm: couldn't save {}: {e}", paths::state_file().display());
            }
            self.last_saved = Some(state);
        }
    }

    fn settings_window(&mut self, ctx: &egui::Context) {
        let p = palette(self.settings.theme);
        let facts = settings::Facts {
            profiles: &self.profiles,
            teams: self.services.account.state(),
            teams_error: self.services.account.last_error.lock().unwrap().clone(),
            node: self.services.node.as_ref().map(|n| n.display().to_string()),
            bundle: self.services.bundle,
            socket: &self.services.setup.socket,
            wsl_node: self.services.machines.wsl_node.lock().unwrap().iter().map(|(k, v)| (k.clone(), *v)).collect(),
        };
        let mut actions = Vec::new();
        let mut open = self.settings_open;
        settings::show(ctx, &mut open, &mut self.settings, p, facts, &mut actions);
        self.settings_open = open;
        for action in actions {
            match action {
                settings::Action::SignIn => {
                    let repaint = self.repaint.clone();
                    let machines = self.services.machines.clone();
                    self.services.account.start_linking(move |_, _| {
                        machines.report();
                        repaint();
                    });
                }
                settings::Action::CancelLinking => self.services.account.cancel_linking(),
                settings::Action::SignOut => self.services.account.sign_out(),
            }
        }
        if let crate::teams::account::State::SignedIn { name, email } = self.services.account.state() {
            self.settings.teams_name = Some(name);
            self.settings.teams_email = email;
        }
        self.services.machines.set_enabled(self.settings.connect_machines);
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let p = palette(self.settings.theme);
        if self.applied_theme != Some(self.settings.theme) {
            style::apply(ctx, p);
            self.applied_theme = Some(self.settings.theme);
        }
        for tab in &mut self.tabs {
            for happening in tab.term.drain() {
                if let crate::term::backend::Happening::Clipboard(text) = happening {
                    ctx.copy_text(text);
                }
            }
        }
        let before = self.tabs.len();
        self.tabs.retain(|t| !t.term.exited);
        if self.tabs.len() != before {
            self.selected = self.selected.min(self.tabs.len().saturating_sub(1));
            if self.tabs.is_empty() && self.selftest.is_none() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        }
        let focus = ctx.memory(|m| m.focused());
        let to_terminal = self.renaming.is_none() && focus.is_none_or(|f| f == render::view_id());
        let commands = keys::handle(ctx, self.tabs.get(self.selected).map(|t| &t.term), to_terminal);
        for command in commands {
            self.run(ctx, command);
        }
        if self.last_refresh.elapsed() >= Duration::from_millis(500) {
            self.last_refresh = Instant::now();
            self.refresh();
        }
        self.serve_requests();
        let mut actions = Vec::new();
        egui::TopBottomPanel::top("tabs").exact_height(tabbar::HEIGHT).frame(egui::Frame::NONE).show(ctx, |ui| {
            tabbar::show(ui, &self.tabs, self.selected, p, &self.profiles, &mut self.renaming, &mut actions);
        });
        self.finish_rename(ctx);
        for action in actions {
            match action {
                tabbar::Action::Select(i) => self.selected = i,
                tabbar::Action::Close(i) => self.close_tab(i),
                tabbar::Action::New(profile) => self.new_tab(profile.as_deref()),
                tabbar::Action::StartRename(i) => self.renaming = self.tabs.get(i).map(|t| (i, t.title())),
                tabbar::Action::Settings => self.settings_open = !self.settings_open,
            }
        }
        let font_size = self.settings.font_size;
        let focused = to_terminal && !self.settings_open;
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg.color())).show(ctx, |ui| {
            if let Some(tab) = self.tabs.get_mut(self.selected) {
                let out = render::show(ui, &mut tab.term, p, font_size, focused);
                if let Some(text) = out.copy {
                    ctx.copy_text(text);
                }
                if out.paste {
                    super::clipboard_paste(ctx, &tab.term);
                }
            } else {
                ui.centered_and_justified(|ui| ui.label("No tabs. Press Ctrl+T for a new one."));
            }
        });
        if to_terminal {
            let id = render::view_id();
            ctx.memory_mut(|m| {
                m.request_focus(id);
                m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
            });
        }
        if self.settings_open {
            self.settings_window(ctx);
        }
        let title = self.tabs.get(self.selected).map(|t| format!("{} — agterm", t.title())).unwrap_or_else(|| "agterm".into());
        if title != self.window_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.window_title = title;
        }
        self.save_if_changed();
        if let Some(mut test) = self.selftest.take() {
            test.step(self, ctx);
            self.selftest = Some(test);
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.last_saved = None;
        self.save_if_changed();
    }
}

impl App {
    /// Enter keeps the new name (empty clears it), Escape cancels.
    fn finish_rename(&mut self, ctx: &egui::Context) {
        let Some((i, text)) = self.renaming.clone() else { return };
        let (enter, escape) = ctx.input(|inp| (inp.key_pressed(egui::Key::Enter), inp.key_pressed(egui::Key::Escape)));
        if escape {
            self.renaming = None;
        } else if enter {
            if let Some(tab) = self.tabs.get_mut(i) {
                let name = text.trim();
                tab.name = (!name.is_empty()).then(|| name.to_string());
            }
            self.renaming = None;
            ctx.memory_mut(|m| m.request_focus(render::view_id()));
        }
    }
}
