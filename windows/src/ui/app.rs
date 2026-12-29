//! The window: tab strip on top, the selected tab's terminal below, the settings window.

use super::finder::{self, Finder, Outcome};
use super::keys;
use super::search::Search;
use super::selftest::SelfTest;
use super::selftest_persist::PersistCheck;
use super::services::{self, Services};
use super::tab::Tab;
use super::{changes, facts, poller::Watch, settings, sidebar, style, tabbar};
use crate::agents::{self, AgentKind};
use crate::hub::UiRequest;
use crate::panes::{self, Node};
use crate::persist::{self, SavedTab, Settings};
use crate::profiles::{self, Profile};
use crate::update::State as UpdateState;
use crate::wire::Status;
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
    /// The tab you last went to (`note_visit`).
    pub(crate) visited: Option<String>,
    pub(crate) settings_open: bool,
    pub(crate) settings_page: settings::Page,
    pub(crate) computers: std::cell::RefCell<super::computers::Computers>,
    pub(crate) splits: Vec<Node>,
    /// Closed tabs, oldest first, to reopen.
    pub(crate) closed: Vec<SavedTab>,
    pub(crate) finder: Option<Finder>,
    pub(crate) command_bar: Option<super::command_bar::CommandBar>,
    pub(crate) commit: Option<super::commit_view::CommitView>,
    pub(crate) worktree: Option<super::worktree_view::WorktreeView>,
    /// The tab that asks before it closes.
    pub(crate) closing: Option<String>,
    /// Whether agterm is keeping the PC awake now.
    awake: bool,
    /// The "Connect your computers" window is open.
    pub(crate) sign_in: bool,
    /// A sheet about pairing with another computer is up (`link_sheets`).
    pub(crate) linking: bool,
    /// You were told about the request on screen.
    pub(crate) link_told: bool,
    pub(crate) memory: Option<super::memory_view::MemoryView>,
    pub(crate) usage: Option<super::usage_view::UsageView>,
    pub(crate) scanner: Arc<super::usage_view::Scanner>,
    pub(crate) search: Option<Search>,
    /// The agents installed on this PC, for the new-tab menu.
    pub(crate) agents: Vec<&'static AgentKind>,
    pub(crate) selftest: Option<SelfTest>,
    drops: super::drops::Drops,
    /// Files the self-test drops on the window at the next frame.
    pub(crate) dropping: Vec<egui::DroppedFile>,
    /// Keys the self-test presses at the next frame.
    pub(crate) presses: Vec<egui::Event>,
    pressed_frames: usize,
    strip: tabbar::Strip,
    pub(crate) cd_list: super::cd_list::CdList,
    pub(crate) changes: changes::Panel,
    /// Saved tabs that couldn't be opened, kept for the next launch: their shells may still be running.
    unopened: Vec<persist::SavedTab>,
    /// Why the last hand-off failed.
    pub(crate) handoff_problem: Arc<std::sync::Mutex<Option<String>>>,
    /// Quitting ends the tabs this time, whatever the setting.
    pub(crate) end_tabs: bool,
    /// Show the window over others at the next frame.
    come_forward: bool,
    persist_check: Option<PersistCheck>,
    /// Whether agterm is the window you're using.
    window_focused: bool,
    pub(crate) repaint: Arc<dyn Fn() + Send + Sync>,
    applied_theme: Option<ThemeId>,
    last_refresh: Instant,
    last_saved: Option<persist::State>,
    window_title: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, folder: Option<String>) -> App {
        style::install_fonts(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        let repaint: Arc<dyn Fn() + Send + Sync> = Arc::new(move || ctx.request_repaint());
        let state = persist::load(&paths::state_file());
        let profiles = profiles::discover();
        let services = services::start(repaint.clone(), &state.settings, &profiles);
        let persist_check = PersistCheck::from_env();
        let selftest = SelfTest::from_env().filter(|_| persist_check.is_none());
        let agents = agents::installed(&services.setup.bin, profiles.iter().any(|p| p.wsl_distro().is_some()));
        *services.hub.choices.lock().unwrap() = serde_json::json!({
            "shells": profiles.iter().map(|p| &p.name).collect::<Vec<_>>(),
            "agents": agents.iter().map(|a| serde_json::json!({"title": a.title, "command": a.commands[0]})).collect::<Vec<_>>(),
        });
        let mut app = App {
            profiles,
            tabs: Vec::new(),
            selected: 0,
            settings: state.settings.clone(),
            services,
            renaming: None,
            visited: None,
            settings_open: false,
            command_bar: None,
            commit: None,
            worktree: None,
            closing: None,
            awake: false,
            sign_in: false,
            linking: false,
            link_told: false,
            memory: None,
            usage: None,
            scanner: Default::default(),
            settings_page: settings::Page::General,
            computers: std::cell::RefCell::new(super::computers::Computers::load(crate::remote::computers::file())),
            splits: Vec::new(),
            closed: Vec::new(),
            finder: None,
            search: None,
            agents,
            selftest,
            dropping: Vec::new(),
            presses: Vec::new(),
            drops: Default::default(),
            pressed_frames: 0,
            strip: tabbar::Strip::default(),
            cd_list: Default::default(),
            changes: changes::Panel::default(),
            unopened: Vec::new(),
            handoff_problem: Arc::default(),
            end_tabs: false,
            come_forward: false,
            persist_check,
            window_focused: true,
            repaint,
            applied_theme: None,
            last_refresh: Instant::now() - Duration::from_secs(1),
            last_saved: None,
            window_title: String::new(),
        };
        if let Some(theme) = app.selftest.as_ref().and_then(|t| t.theme) {
            app.settings.theme = theme;
        }
        if app.selftest.is_none() {
            for saved in &state.tabs {
                if let Some(profile) = app.profiles.iter().find(|p| p.id == saved.profile).cloned() {
                    if app.open_tab(profile, Some(saved)) {
                        if let Some(tab) = app.tabs.last_mut() {
                            // Its shell may have kept running, agent and all.
                            tab.pending_command = super::tab::resume_line(saved).filter(|_| !tab.term.resumed);
                        }
                    } else {
                        app.unopened.push(saved.clone());
                    }
                }
            }
            let open: Vec<&str> = app.tabs.iter().map(|t| t.id.as_str()).collect();
            app.splits = panes::prune(state.splits.clone(), &open);
            app.selected = state.selected.min(app.tabs.len().saturating_sub(1));
        }
        if let Some(folder) = folder {
            app.open_folder(folder);
        }
        if app.tabs.is_empty() && app.selftest.is_none() {
            app.new_tab(None);
        }
        if app.selftest.is_none() && app.persist_check.is_none() && !app.settings.sign_in_shown {
            app.settings.sign_in_shown = true;
            app.sign_in = !app.services.account.signed_in();
        }
        app
    }

    /// Twice a second: the poller's findings into each tab, then the snapshot for consult.
    fn refresh(&mut self) {
        let now = Instant::now();
        if let Some(folder) = crate::instance::asked() {
            self.open_folder(folder);
            self.come_forward = true;
        }
        if let Some(problem) = self.handoff_problem.lock().unwrap().take() {
            self.services.problems.push(problem);
        }
        let found = self.services.poller.found.lock().unwrap().clone();
        let seen: Vec<bool> = self.tabs.iter().map(|t| self.window_focused && self.is_visible(&t.id)).collect();
        let mut news = Vec::new();
        let facts = self.services.facts.found.lock().unwrap().clone();
        for (tab, seen) in self.tabs.iter_mut().zip(seen) {
            tab.facts = facts.get(&tab.id).cloned().unwrap_or_default();
            let before = tab.status;
            tab.refresh(found.get(&tab.id), seen, now);
            if tab.status != before && !seen {
                news.push((tab.id.clone(), tab.title(), tab.folder(), tab.status, tab.need.clone()));
            }
        }
        let busy = self.settings.keep_awake && self.tabs.iter().any(|t| t.agent.is_some() && (t.status == Status::Working || t.term.program.lock().unwrap().busy() == Some(true)));
        if busy != self.awake {
            self.awake = busy;
            crate::awake::set(busy);
        }
        for (id, title, folder, status, need) in news {
            self.tell(&id, &title, folder, status, need);
        }
        self.cd_list.visit(&self.tabs);
        *self.services.facts.watch.lock().unwrap() = self.tabs.iter().map(|t| facts::Watch {
            tab_id: t.id.clone(), agent: t.agent, cwd: t.cwd.clone(), distro: t.profile.wsl_distro().map(String::from),
            conversation: t.conversation.clone(), running: t.running.clone(), home: t.home.clone(), last_output: t.term.last_output,
            returns: t.term.returns(),
        }).collect();
        *self.services.poller.watch.lock().unwrap() = self
            .tabs
            .iter()
            .map(|t| Watch {
                tab_id: t.id.clone(), shell_pid: t.term.pid, folder: t.term.program.lock().unwrap().folder().map(String::from), wsl_distro: t.profile.wsl_distro().map(String::from),
                last_active: t.term.last_output.max(*t.term.last_input.lock().unwrap()),
            })
            .collect();
        let links: HashMap<_, _> = self.tabs.iter().map(|t| (t.id.clone(), t.term.link())).collect();
        self.services.hub.update(self.tabs.iter().map(Tab::info).collect(), links);
    }

    /// A notification for an agent that finished or needs you in a tab you aren't looking at.
    fn tell(&mut self, id: &str, title: &str, folder: Option<String>, status: Status, need: Option<String>) {
        let what = match status {
            Status::NeedsYou if self.settings.notify_attention => need.map_or("Needs your attention".into(), |n| format!("Needs you: {}", n.chars().take(200).collect::<String>())),
            Status::Done if self.settings.notify_complete => "Finished".to_string(),
            _ => return,
        };
        if self.selftest.is_some() {
            return;
        }
        let body = folder.map(|f| format!("{what} · {f}")).unwrap_or(what);
        if let Err(e) = self.services.notifier.show(title, &body, id, self.settings.notify_sound) {
            eprintln!("agterm: {e}");
        }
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
                UiRequest::New { like, profile, command } => self.open_for_mac(like.as_deref(), profile.as_deref(), command),
                UiRequest::Seen { tab_id } => {
                    self.tabs.iter_mut().filter(|t| t.id == tab_id).for_each(|t| t.set_unread(false));
                    Ok(tab_id)
                }
                UiRequest::Notify { tab_id, title, message } => {
                    self.services.notifier.show(&title, &message, &tab_id, self.settings.notify_sound).map(|()| tab_id)
                }
            };
            self.refresh();
            let _ = reply.send(answer);
        }
    }

    /// A tab like the agent's own, at the end of the strip; you stay where you are unless it asked for focus.
    fn open_for_agent(&mut self, like: &str, cwd: String, command: Option<String>, title: Option<String>, focus: bool) -> Result<String, String> {
        let profile = self.tabs.iter().find(|t| t.id == like).map(|t| t.profile.clone()).ok_or("Your tab just closed.")?;
        let saved = persist::SavedTab { id: uuid::Uuid::new_v4().to_string(), profile: profile.id.clone(), name: title, title: None, cwd: Some(cwd), agent: None, conversation: None, chat: false, unread: false };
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
        persist::State { settings: self.settings.clone(), tabs: self.tabs.iter().map(Tab::saved).chain(self.unopened.iter().cloned()).collect(), selected: self.selected, splits: self.splits.clone() }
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
            team: self.services.team.state(),
            node: self.services.node.as_ref().map(|n| n.display().to_string()),
            bundle: self.services.bundle,
            agents: &self.agents,
            wsl_node: self.services.machines.wsl_node.lock().unwrap().iter().map(|(k, v)| (k.clone(), *v)).collect(),
            update: self.services.updater.state(),
            tasks: &self.services.tasks,
            computers: &self.computers,
            signed_in: self.services.machines.links.computers(),
        };
        if self.settings_page == settings::Page::Computers && self.selftest.is_none() {
            self.services.machines.refresh_computers(self.repaint.clone());
        }
        let mut actions = Vec::new();
        let skipped = self.settings.skip_permissions.clone();
        self.settings_open = settings::show(ctx, &mut self.settings_page, &mut self.settings, p, facts, &mut actions);
        if self.settings.skip_permissions != skipped {
            let wsl = self.profiles.iter().any(|p| p.wsl_distro().is_some());
            self.services.problems.extend(super::services::apply_permissions(&self.services.setup, &self.settings.skip_permissions, wsl).err());
        }
        if self.computers.borrow_mut().take_changed() && self.profiles.iter().any(|p| p.wsl_distro().is_some()) {
            self.services.problems.extend(super::services::write_wsl(&self.services.setup, &self.settings.skip_permissions).err());
        }
        self.settings_actions(ctx, actions);
    }

    pub(crate) fn settings_actions(&mut self, ctx: &egui::Context, actions: Vec<settings::Action>) {
        for action in actions {
            self.settings_action(ctx, action);
        }
    }

    fn settings_action(&mut self, ctx: &egui::Context, action: settings::Action) {
        use settings::Action;
        match action {
            Action::SignIn => {
                let repaint = self.repaint.clone();
                let machines = self.services.machines.clone();
                self.services.account.start_linking(move |_, _| {
                    machines.report();
                    repaint();
                });
            }
            Action::CancelLinking => self.services.account.cancel_linking(),
            Action::Team(team) => {
                self.services.team.choose(&team);
                self.settings.team = Some(team);
            }
            Action::ShareWithTeam { enabled, messages } => self.services.team.share(enabled, messages),
            Action::SignOut => self.services.account.sign_out(),
            Action::CheckForUpdates => self.services.updater.check_in_background(),
            Action::InstallUpdate(release) => self.services.updater.install(release),
            Action::RunTasks(on) => {
                self.settings.run_tasks = on;
                self.services.tasks.turn(on);
            }
            Action::Connect(computer) => self.services.machines.ask_to_link(computer, self.repaint.clone()),
            Action::NewPairingCode => self.services.tasks.new_code(),
            Action::Copy(text) => ctx.copy_text(text),
        }
    }

    /// The settings other parts read, kept in step with them.
    fn apply_settings(&mut self) {
        if let crate::teams::account::State::SignedIn { name, email } = self.services.account.state() {
            self.settings.teams_name = Some(name);
            self.settings.teams_email = email;
        }
        self.services.machines.set_enabled(self.settings.connect_machines);
        self.services.updater.automatic.store(self.settings.check_updates, std::sync::atomic::Ordering::Relaxed);
    }

    /// The selected tab, or the split it's in.
    fn terminals(&mut self, ctx: &egui::Context, ui: &mut egui::Ui, to_terminal: bool) {
        let p = palette(self.settings.theme);
        let area = ui.max_rect();
        let Some(selected) = self.tabs.get(self.selected).map(|t| t.id.clone()) else {
            ui.centered_and_justified(|ui| ui.label(egui::RichText::new("No tabs open. Press Ctrl+T for a new one.").color(p.fg3())));
            return;
        };
        let split = self.visible_split().cloned();
        let (rects, dividers) = split.as_ref().map(|s| s.layout(area)).unwrap_or_else(|| (vec![(selected.clone(), area)], Vec::new()));
        for tab in &self.tabs {
            tab.term.set_on_screen(rects.iter().any(|(id, _)| *id == tab.id));
        }
        let mut focus = None;
        let mut closed_search = false;
        for (id, rect) in rects {
            let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else { continue };
            let here = id == selected;
            let search = self.search.as_mut().filter(|_| here);
            let none = Vec::new();
            let (matches, current) = match search {
                Some(s) => {
                    s.update(&id, &tab.term);
                    (&s.matches, s.current)
                }
                None => (&none, None),
            };
            if tab.shows_chat() {
                let active = here && to_terminal && self.window_focused;
                if tab.show_chat(ui, rect, active, self.settings.font_size, p, &self.services.hub, &self.repaint) {
                    focus = Some(id.clone());
                }
                if here && split.is_some() {
                    ui.painter().rect_filled(egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 2.0)), 0.0, p.accent.color());
                }
                continue;
            }
            let view = render::View { id: render::view_id(&id), focused: here && to_terminal && self.window_focused, font_size: self.settings.font_size, matches, current };
            let out = render::show(ui, rect, &mut tab.term, p, view);
            if let Some(text) = out.copy {
                ctx.copy_text(text);
            }
            if out.paste {
                super::clipboard_paste(ctx, &tab.term);
            }
            if out.clicked {
                focus = Some(id.clone());
            }
            if here && split.is_some() {
                let line = egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 2.0));
                ui.painter().rect_filled(line, 0.0, p.accent.color());
            }
            if here && to_terminal {
                self.cd_list.show(ctx, tab, out.caret, rect, p, &self.repaint);
            }
            if let Some(search) = self.search.as_mut().filter(|_| here) {
                closed_search = !search.show(ctx, p, rect, &tab.term);
            }
        }
        if closed_search {
            self.search = None;
        }
        self.drag_dividers(ui, split, &selected, dividers);
        if let Some(id) = focus {
            self.select_id(&id);
            if let Some(search) = &mut self.search {
                search.focused = false;
            }
        }
    }

    fn drag_dividers(&mut self, ui: &mut egui::Ui, split: Option<Node>, selected: &str, dividers: Vec<panes::Divider>) {
        let Some(split) = split else { return };
        let p = palette(self.settings.theme);
        for divider in dividers {
            let (cursor, grab) = match divider.axis {
                panes::Axis::Columns => (egui::CursorIcon::ResizeHorizontal, egui::vec2(4.0, 0.0)),
                panes::Axis::Rows => (egui::CursorIcon::ResizeVertical, egui::vec2(0.0, 4.0)),
            };
            let response = ui.interact(divider.line.expand2(grab), ui.id().with(("divider", &divider.path)), egui::Sense::drag()).on_hover_cursor(cursor);
            let color = if response.hovered() || response.dragged() { p.accent.color() } else { p.fg.over(p.bg, 0.16) };
            ui.painter().rect_filled(divider.line, 0.0, color);
            let Some(at) = response.interact_pointer_pos().filter(|_| response.dragged()) else { continue };
            let ratio = match divider.axis {
                panes::Axis::Columns => (at.x - divider.whole.left()) / divider.whole.width(),
                panes::Axis::Rows => (at.y - divider.whole.top()) / divider.whole.height(),
            };
            let resized = split.clone().with_ratio(&divider.path, ratio);
            if let Some(place) = self.splits.iter_mut().find(|s| s.contains(selected)) {
                *place = resized;
            }
        }
    }

    fn finder(&mut self, ctx: &egui::Context) {
        let Some(mut finder) = self.finder.take() else { return };
        let items = self.finder_items();
        match finder::show(ctx, palette(self.settings.theme), &mut finder, items) {
            Outcome::Open => self.finder = Some(finder),
            Outcome::Closed => {}
            Outcome::Chosen(command) => self.run(ctx, command),
        }
    }

    /// Tabs whose shell ended are gone; false when that was the last one.
    fn drop_exited(&mut self) -> bool {
        while let Some(i) = self.tabs.iter().position(|t| t.term.exited) {
            let tab = self.tabs.remove(i);
            self.forget_tab(i, &tab.id);
        }
        !self.tabs.is_empty() || self.selftest.is_some()
    }

    fn strip_action(&mut self, ctx: &egui::Context, action: tabbar::Action) {
        match action {
            tabbar::Action::Select(i) => {
                self.selected = i;
                // Also when you're already in it: a click on a tab you just marked takes the mark off.
                if let Some(tab) = self.tabs.get_mut(i).filter(|t| t.unread) {
                    tab.set_unread(false);
                }
            }
            tabbar::Action::ToggleUnread(i) => self.toggle_unread(i),
            tabbar::Action::Close(i) => self.ask_close(i),
            tabbar::Action::StartRename(i) => self.renaming = self.tabs.get(i).map(|t| (i, t.title())),
            tabbar::Action::Move(from, to) => self.move_tab(from, to),
            tabbar::Action::OpenHere(i) => {
                self.selected = i;
                let profile = self.tabs.get(i).map(|t| t.profile.id.clone());
                self.new_tab(profile.as_deref());
            }
            tabbar::Action::Copy(text) => ctx.copy_text(text),
            tabbar::Action::Run(command) => self.run(ctx, command),
            tabbar::Action::ShowUpdate => {
                self.settings_open = true;
                self.settings_page = settings::Page::General;
            }
        }
    }

    fn changes_panel(&mut self, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(self.selected).filter(|_| self.settings.show_changes) else { return };
        let p = palette(self.settings.theme);
        let room = ctx.screen_rect().width();
        let subject = changes::Subject { tab: &tab.id, cwd: tab.cwd.as_deref(), distro: tab.profile.wsl_distro(), facts: tab.agent.map(|_| &tab.facts) };
        let panel = egui::SidePanel::right("changes").default_width((room * 0.42).min(560.0)).width_range(320.0..=(room * 0.7).max(320.0)).frame(egui::Frame::new().fill(p.bg.color()));
        self.settings.show_changes = panel.show(ctx, |ui| self.changes.show(ui, &subject, p, &self.repaint)).inner;
        if std::mem::take(&mut self.changes.commit) {
            self.run(ctx, super::keys::Command::Commit);
        }
    }

    /// Puts dropped files and pasted images into the tab as paths.
    fn take_drops(&mut self, ctx: &egui::Context) {
        let paths = self.drops.take(ctx, &std::env::temp_dir().join("agterm-images"));
        let typing = self.typing_in_terminal();
        let Some(tab) = self.tabs.get_mut(self.selected).filter(|_| typing && !paths.is_empty()) else { return };
        let text = super::drops::typed(&paths, tab.profile.wsl_distro().is_some());
        match &mut tab.chat {
            Some(chat) => chat.insert(ctx, &tab.id, &text),
            None => super::paste(&tab.term, &text),
        }
    }

    /// Problems agterm ran into, until you dismiss them.
    fn problems(&mut self, ctx: &egui::Context) {
        let p = palette(self.settings.theme);
        let Some(problem) = self.services.problems.first().cloned() else { return };
        egui::TopBottomPanel::bottom("problem").exact_height(34.0).frame(egui::Frame::new().fill(p.chrome().color())).show(ctx, |ui| {
            let bar = ui.max_rect();
            ui.painter().hline(bar.x_range(), bar.top(), egui::Stroke::new(1.0, p.border()));
            ui.painter().circle_filled(bar.left_center() + egui::vec2(18.0, 0.0), 3.5, p.danger.color());
            let font = egui::FontId::proportional(13.0);
            let text = tabbar::fit(ui, &problem, &font, bar.width() - 80.0);
            ui.painter().text(bar.left_center() + egui::vec2(30.0, 0.0), egui::Align2::LEFT_CENTER, text, font, p.fg.color());
            let close = egui::Rect::from_center_size(bar.right_center() - egui::vec2(20.0, 0.0), egui::Vec2::splat(24.0));
            if super::icons::button(ui, close, super::icons::Icon::Close, p, false, "Dismiss").clicked() {
                self.services.problems.remove(0);
            }
        });
    }
}

impl eframe::App for App {
    fn raw_input_hook(&mut self, _: &egui::Context, input: &mut egui::RawInput) {
        input.dropped_files.append(&mut self.dropping);
        // Once what they're for has the keyboard.
        if self.pressed_frames > 2 {
            input.events.append(&mut self.presses);
        }
        self.pressed_frames = if self.presses.is_empty() { 0 } else { self.pressed_frames + 1 };
    }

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
        if !self.drop_exited() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }
        if std::mem::take(&mut self.come_forward) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        self.window_focused = ctx.input(|i| i.focused) || self.selftest.is_some();
        for tab in self.services.notifier.take_clicked() {
            self.select_id(&tab);
            self.come_forward = true;
        }
        if let Some(tab) = self.tabs.get(self.selected).filter(|_| self.typing_in_terminal()) {
            self.cd_list.keys(ctx, tab);
        }
        let split = self.visible_split().is_some();
        for command in keys::handle(ctx, self.tabs.get(self.selected).map(|t| &t.term), self.typing_in_terminal() && !self.in_chat(), split) {
            self.run(ctx, command);
        }
        self.take_drops(ctx);
        if self.last_refresh.elapsed() >= Duration::from_millis(500) {
            self.last_refresh = Instant::now();
            self.refresh();
        }
        self.serve_requests();
        self.note_visit();
        let mut actions = Vec::new();
        let update = self.services.updater.state();
        {
            let beside: Vec<String> = self.visible_split().map(|s| s.panes().into_iter().map(String::from).collect()).unwrap_or_default();
            let shown = tabbar::Shown { tabs: &self.tabs, selected: self.selected, beside: &beside, profiles: &self.profiles, agents: &self.agents, update: &update, changes_open: self.settings.show_changes, chat: self.tabs.get(self.selected).filter(|t| t.can_chat()).map(|t| t.chat.is_some()), on_left: self.settings.tabs_on_left };
            if shown.on_left {
                sidebar::show(ctx, &mut self.strip, shown, p, &mut self.renaming, &mut actions);
            } else {
                egui::TopBottomPanel::top("tabs").exact_height(tabbar::HEIGHT).show_separator_line(false).frame(egui::Frame::NONE).show(ctx, |ui| tabbar::show(ui, &mut self.strip, shown, p, &mut self.renaming, &mut actions));
            }
        }
        self.finish_rename(ctx);
        for action in actions {
            self.strip_action(ctx, action);
        }
        self.problems(ctx);
        self.changes_panel(ctx);
        let to_terminal = self.typing_in_terminal();
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(p.bg.color())).show(ctx, |ui| self.terminals(ctx, ui, to_terminal));
        if let Some(id) = self.tabs.get(self.selected).filter(|t| self.typing_in_terminal() && t.shows_chat()).map(|t| super::chat::composer_id(&t.id)) {
            ctx.memory_mut(|m| m.request_focus(id));
        } else if let Some(id) = self.tabs.get(self.selected).map(|t| render::view_id(&t.id)).filter(|_| self.typing_in_terminal()) {
            ctx.memory_mut(|m| {
                m.request_focus(id);
                m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
            });
        }
        self.finder(ctx);
        self.command_bar(ctx);
        if self.settings_open {
            self.settings_window(ctx);
        }
        self.sheets(ctx);
        self.apply_settings();
        if update == UpdateState::Restarting {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
        if let Some(mut check) = self.persist_check.take() {
            check.step(self, ctx);
            self.persist_check = Some(check);
        }
        ctx.request_repaint_after(Duration::from_millis(500));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.last_saved = None;
        self.save_if_changed();
        if self.selftest.is_some() || self.end_tabs || !self.settings.keep_running {
            crate::sessions::client::end_all(&self.tabs.iter().map(|t| t.id.clone()).chain(self.unopened.iter().map(|t| t.id.clone())).collect::<Vec<_>>());
        }
    }
}

impl App {
    /// Whether keys go to the terminal, not to a field or window over it.
    fn in_chat(&self) -> bool {
        self.tabs.get(self.selected).is_some_and(Tab::shows_chat)
    }

    fn typing_in_terminal(&self) -> bool {
        self.renaming.is_none() && self.finder.is_none() && self.command_bar.is_none() && self.commit.is_none() && self.worktree.is_none() && self.closing.is_none() && !self.settings_open && self.memory.is_none() && !self.sign_in && !self.linking && self.usage.is_none() && !self.search.as_ref().is_some_and(|s| s.focused)
    }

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
        }
    }
}
