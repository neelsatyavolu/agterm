//! What shortcuts, menus and the command palette do: tabs, splits and the palette's list.

use crate::teams::links::{self, Asking};
use super::app::App;
use super::command_bar::{self, CommandBar};
use super::commit_view::CommitView;
use super::finder::{Finder, Item};
use super::memory_view::{self, MemoryView};
use super::usage_view::{Outcome, UsageView};
use super::worktree_view::{self, Source, WorktreeView};
use crate::changes::worktree::{self, Made};
use super::keys::{Command, ScrollBy};
use super::search::Search;
use super::sheet;
use super::tab::{resume_line, Tab};
use crate::panes::{self, Axis, Direction, Node};
use crate::persist::{SavedTab, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::profiles::Profile;
use crate::quick::Request;
use crate::term::backend::recent_text;
use crate::theme::{palette, ThemeId};
use alacritty_terminal::grid::Scroll;

/// How many closed tabs can be reopened, as in the Mac app.
const CLOSED_KEPT: usize = 10;
/// Scrollback looked through for the lines a command writer gets.
const QUICK_LINES: usize = 400;

impl App {
    pub(crate) fn run(&mut self, ctx: &egui::Context, command: Command) {
        let n = self.tabs.len();
        match command {
            Command::NewTab => { let _ = self.new_tab(None); }
            Command::NewTabWith(profile) => { let _ = self.new_tab(Some(&profile)); }
            Command::NewAgentTab(program) => self.new_agent_tab(program),
            Command::CloseTab => self.ask_close(self.selected),
            Command::ReopenTab => self.reopen_tab(),
            Command::RenameTab => self.renaming = self.tabs.get(self.selected).map(|t| (self.selected, t.title())),
            Command::ToggleUnread => self.toggle_unread(self.selected),
            Command::NextTab if n > 0 => self.selected = (self.selected + 1) % n,
            Command::PrevTab if n > 0 => self.selected = (self.selected + n - 1) % n,
            Command::SelectTab(i) => self.selected = if i == 8 { n.saturating_sub(1) } else { i.min(n.saturating_sub(1)) },
            Command::GoTo(i) => self.selected = i.min(n.saturating_sub(1)),
            Command::MoveTab(by) if n > 0 => self.move_tab(self.selected, self.selected.saturating_add_signed(by).min(n - 1)),
            Command::Split(axis) => self.split(axis),
            Command::Unsplit => self.unsplit(),
            Command::ShowBeside(i) => self.show_beside(i),
            Command::FocusPane(direction) => self.focus_pane(direction),
            Command::Finder => self.finder = if self.finder.is_some() { None } else { Some(Finder::default()) },
            Command::Find => self.search = Some(self.search.take().map(Search::again).unwrap_or_else(Search::open)),
            Command::WriteCommand => {
                let tab = self.tabs.get(self.selected).filter(|_| self.command_bar.is_none() && self.can_write_command());
                self.command_bar = tab.map(|t| CommandBar::for_tab(&t.id));
            }
            Command::Changes => self.settings.show_changes = !self.settings.show_changes,
            Command::TabsOnLeft => self.settings.tabs_on_left = !self.settings.tabs_on_left,
            Command::Chat => self.toggle_chat(),
            Command::HandOff(to) => self.hand_off(to),
            Command::Scroll(by) => self.scroll(by),
            Command::Copy(text) => ctx.copy_text(text),
            Command::FontBigger => self.settings.font_size = (self.settings.font_size + 1.0).min(MAX_FONT_SIZE),
            Command::FontSmaller => self.settings.font_size = (self.settings.font_size - 1.0).max(MIN_FONT_SIZE),
            Command::FontReset => self.settings.font_size = DEFAULT_FONT_SIZE,
            Command::SwitchTheme => self.settings.theme = if self.settings.theme == ThemeId::Ink { ThemeId::Paper } else { ThemeId::Ink },
            Command::CheckForUpdates => {
                self.services.updater.check_in_background();
                self.settings_open = true;
                self.settings_page = super::settings::Page::General;
            }
            Command::QuitAndEnd => {
                self.end_tabs = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Command::Commit => self.open_commit(),
            Command::NewWorktree => self.open_worktree(false),
            Command::RemoveWorktree => self.open_worktree(true),
            Command::Memory => self.open_memory(),
            Command::Usage => self.open_usage(),
            Command::Settings => self.settings_open = !self.settings_open,
            Command::NextTab | Command::PrevTab | Command::MoveTab(_) => {}
        }
    }

    /// At a shell's prompt; an agent has a prompt of its own.
    fn can_write_command(&self) -> bool {
        self.tabs.get(self.selected).is_some_and(|t| t.agent.is_none() && !t.shows_chat())
    }

    pub(crate) fn command_bar(&mut self, ctx: &egui::Context) {
        let (Some(mut bar), Some(tab)) = (self.command_bar.take(), self.tabs.get(self.selected)) else { return };
        if bar.tab != tab.id {
            return;
        }
        match bar.show(ctx, palette(self.settings.theme)) {
            command_bar::Outcome::Open => self.command_bar = Some(bar),
            command_bar::Outcome::Closed => {}
            command_bar::Outcome::Ask(text) => {
                let request = Request {
                    text,
                    profile: tab.profile.id.clone(),
                    distro: tab.profile.wsl_distro().map(String::from),
                    cwd: tab.cwd.clone().unwrap_or_default(),
                    output: recent_text(&*tab.term.term.lock(), QUICK_LINES),
                };
                bar.ask(request, self.repaint.clone());
                self.command_bar = Some(bar);
            }
            command_bar::Outcome::Insert(command, run) => {
                super::paste(&tab.term, &command);
                if run {
                    tab.term.type_bytes(b"\r".to_vec());
                }
            }
        }
    }

    fn open_commit(&mut self) {
        let Some(tab) = self.tabs.get(self.selected) else { return };
        let (cwd, distro) = (tab.cwd.clone().unwrap_or_default(), tab.profile.wsl_distro().map(String::from));
        self.commit = Some(CommitView::open(cwd, distro, self.selftest.is_none(), self.repaint.clone()));
    }

    fn open_worktree(&mut self, remove: bool) {
        let Some(tab) = self.tabs.get(self.selected) else { return };
        let source = Source { cwd: tab.cwd.clone().unwrap_or_default(), distro: tab.profile.wsl_distro().map(String::from) };
        let agent = tab.agent.and_then(crate::agents::named).or(self.agents.first().copied());
        self.worktree = Some(if remove { WorktreeView::remove(source, self.repaint.clone()) } else { WorktreeView::new_tab(source, agent, self.repaint.clone()) });
    }

    fn worktree_sheet(&mut self, ctx: &egui::Context) {
        let Some(mut view) = self.worktree.take() else { return };
        match view.show(ctx, palette(self.settings.theme), &self.agents) {
            worktree_view::Outcome::Open => self.worktree = Some(view),
            worktree_view::Outcome::Closed => {}
            worktree_view::Outcome::Made(made, start) => self.open_made_worktree(made, start),
            worktree_view::Outcome::Removing(removal) => {
                self.worktree = Some(view);
                self.leave_worktree(&removal);
            }
        }
    }

    /// Closes the tabs in a worktree that's going. The window closes with its last tab, so when
    /// there's no other, one opens in the repository.
    fn leave_worktree(&mut self, removal: &worktree::Removal) {
        let inside = |tab: &Tab| {
            let cwd = tab.cwd.as_deref().unwrap_or_default().replace('\\', "/");
            let distro = removal.distro.as_deref();
            // Windows doesn't tell upper from lower case; a distro does.
            let (cwd, folder) = if distro.is_none() { (cwd.to_lowercase(), removal.folder.to_lowercase()) } else { (cwd, removal.folder.clone()) };
            tab.profile.wsl_distro() == distro && cwd.strip_prefix(&folder).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        if self.tabs.iter().all(inside) {
            let Some(profile) = self.tabs.get(self.selected).map(|t| t.profile.clone()) else { return };
            if !self.open_tab(profile.clone(), Some(&fresh(&profile, Some(removal.main.clone())))) {
                return;
            }
        }
        while let Some(i) = self.tabs.iter().position(inside) {
            self.close_tab(i);
        }
    }

    fn open_made_worktree(&mut self, made: Made, start: worktree_view::Start) {
        let Some(profile) = self.tabs.get(self.selected).map(|t| t.profile.clone()) else { return };
        if !self.open_tab(profile.clone(), Some(&fresh(&profile, Some(made.folder)))) {
            return;
        }
        self.selected = self.tabs.len() - 1;
        // The script is for sh, which PowerShell and cmd tabs don't have.
        let setup = (made.setup && profile.wsl_distro().is_some()).then(|| format!("sh {}", worktree::SETUP_SCRIPT));
        let task = Some(start.task.trim()).filter(|t| !t.is_empty());
        let agent = start.agent.map(|a| {
            // An agent picked after the task was typed may not take one.
            let task = task.filter(|_| crate::agterm_mcp::prompt_args(a.id, "").is_some());
            crate::tabs_api::agent_line(a.id, task, profile.wsl_distro().is_some()).unwrap_or_else(|problem| {
                self.services.problems.push(problem);
                a.commands[0].to_string()
            })
        });
        let steps: Vec<String> = setup.into_iter().chain(agent).collect();
        if let Some(tab) = self.tabs.last_mut().filter(|_| !steps.is_empty()) {
            tab.pending_command = Some(steps.join(" && "));
        }
    }

    fn open_memory(&mut self) {
        let project = self.tabs.get(self.selected).and_then(|t| {
            memory_view::project_of(t.cwd.as_deref()?, t.profile.wsl_distro(), &crate::paths::projects_dir())
        });
        (self.memory, self.usage) = (Some(MemoryView::of(project)), None);
    }

    fn open_usage(&mut self) {
        (self.memory, self.usage) = (None, Some(UsageView { period: 7 }));
        self.read_usage();
    }

    /// Your own conversations, and those in the WSL distros that are running for a tab.
    fn read_usage(&self) {
        let mut homes = vec![crate::claude::home()];
        for tab in self.tabs.iter().filter(|t| t.profile.wsl_distro().is_some()) {
            if !tab.home.as_os_str().is_empty() && !homes.contains(&tab.home) {
                homes.push(tab.home.clone());
            }
        }
        self.scanner.start(homes, self.repaint.clone());
    }

    /// The Commit, Project Memory and Usage windows.
    pub(crate) fn sheets(&mut self, ctx: &egui::Context) {
        let p = palette(self.settings.theme);
        if self.commit.as_mut().is_some_and(|view| !view.show(ctx, p)) {
            self.commit = None;
        }
        self.worktree_sheet(ctx);
        self.closing_sheet(ctx);
        self.link_sheets(ctx);
        if self.sign_in {
            // The self-test shows it signed out, whatever this computer is.
            let state = if self.selftest.is_some() { crate::teams::account::State::SignedOut } else { self.services.account.state() };
            let error = self.services.account.last_error.lock().unwrap().clone();
            let mut actions = Vec::new();
            self.sign_in = super::signin_view::show(ctx, p, &state, error.as_deref(), &mut actions);
            self.settings_actions(ctx, actions);
        }
        if self.memory.as_mut().is_some_and(|view| !view.show(ctx, p)) {
            self.memory = None;
        }
        match self.usage.as_mut().map(|view| view.show(ctx, p, &self.scanner)) {
            Some(Outcome::Closed) => self.usage = None,
            Some(Outcome::ReadAgain) => self.read_usage(),
            Some(Outcome::Open) | None => {}
        }
    }

    /// Pairing by clicking Allow: another computer's question first, then the one asked from here.
    fn link_sheets(&mut self, ctx: &egui::Context) {
        let p = palette(self.settings.theme);
        let machines = self.services.machines.clone();
        let mut requests = machines.links.requests.lock().unwrap();
        requests.retain(|r| r.until > std::time::Instant::now());
        if let Some(request) = requests.first() {
            self.linking = true;
            if !std::mem::replace(&mut self.link_told, true) && self.selftest.is_none() {
                let _ = self.services.notifier.show(&format!("{} wants to connect", request.name), "Open agterm to allow it or not.", "", self.settings.notify_sound);
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(5));
            let Some(allowed) = super::link_view::allow(ctx, p, &request.name, &request.code) else { return };
            request.answer(allowed);
            requests.remove(0);
            self.link_told = false;
            if allowed && !self.settings.run_tasks {
                self.settings.run_tasks = true;
                self.services.tasks.turn(true);
            }
            return;
        }
        drop(requests);
        self.link_told = false;
        let asking = machines.links.asking.lock().unwrap().clone();
        self.linking = asking.is_some();
        let open = match asking {
            None => return,
            Some(Asking::Waiting { name, code, .. }) => super::link_view::waiting(ctx, p, &name, &code),
            Some(Asking::Failed { name, error }) => super::link_view::failed(ctx, p, &name, &error),
            Some(Asking::Paired { computer, code }) => match agterm_worker::config::parse_code(&code) {
                Some(new) if self.computers.borrow().is_known_differently(&new) && links::is_anothers(&new.name, &computer.id, &self.settings.linked) => {
                    let error = format!("Another computer called {} is already connected. Rename one of them, or remove it in Settings, Computers, then connect again.", new.name);
                    *machines.links.asking.lock().unwrap() = Some(Asking::Failed { name: computer.name, error });
                    return;
                }
                new => {
                    self.computers.borrow_mut().add(&code);
                    if let Some(new) = new {
                        self.settings.linked.retain(|_, name| *name != new.name);
                        self.settings.linked.insert(computer.id, new.name);
                    }
                    false
                }
            },
        };
        if !open {
            *machines.links.asking.lock().unwrap() = None;
            self.linking = false;
        }
    }

    pub(crate) fn default_profile(&self) -> Option<Profile> {
        let wanted = self.settings.default_profile.as_ref();
        wanted.and_then(|id| self.profiles.iter().find(|p| &p.id == id)).or(self.profiles.first()).cloned()
    }

    /// A tab with a profile, or the default one; in the current tab's folder when both see the
    /// same files.
    pub(crate) fn new_tab(&mut self, profile_id: Option<&str>) -> bool {
        let Some(profile) = profile_id.and_then(|id| self.profiles.iter().find(|p| p.id == id).cloned()).or_else(|| self.default_profile()) else { return false };
        let here = self.tabs.get(self.selected).filter(|t| t.profile.wsl_distro() == profile.wsl_distro()).and_then(|t| t.cwd.clone());
        if self.open_tab(profile.clone(), Some(&fresh(&profile, here))) {
            self.selected = self.tabs.len() - 1;
            return true;
        }
        false
    }

    /// A tab opened from a paired Mac, at the end of the strip, in the folder of the one it was
    /// opened from; this window stays on the tab it's on.
    pub(crate) fn open_for_mac(&mut self, like: Option<&str>, profile: Option<&str>, command: Option<String>) -> Result<String, String> {
        let near = like.and_then(|id| self.tabs.iter().find(|t| t.id == id)).map(|t| (t.profile.clone(), t.cwd.clone()));
        let profile = match profile {
            Some(name) => self.profiles.iter().find(|p| p.name == name).cloned().ok_or(format!("There's no {name} on this PC."))?,
            None => near.as_ref().map(|n| n.0.clone()).or_else(|| self.default_profile()).ok_or("No shell to start.")?,
        };
        let cwd = near.filter(|n| n.0.wsl_distro() == profile.wsl_distro()).and_then(|n| n.1);
        if !self.open_tab(profile.clone(), Some(&fresh(&profile, cwd))) {
            return Err(self.services.problems.last().cloned().unwrap_or_default());
        }
        let tab = self.tabs.last_mut().ok_or("That tab just closed.")?;
        tab.pending_command = command;
        Ok(tab.id.clone())
    }

    /// A tab in `folder` (`agterm <folder>`); nothing for an empty one.
    pub(crate) fn open_folder(&mut self, folder: String) {
        let Some(profile) = self.default_profile().filter(|_| !folder.is_empty()) else { return };
        if self.open_tab(profile.clone(), Some(&fresh(&profile, Some(folder)))) {
            self.selected = self.tabs.len() - 1;
        }
    }

    fn new_agent_tab(&mut self, program: &'static str) {
        let Some(profile) = self.tabs.get(self.selected).map(|t| t.profile.clone()).or_else(|| self.default_profile()) else { return };
        // Not into the tab that was last before, when this one couldn't start.
        if !self.new_tab(Some(&profile.id)) {
            return;
        }
        if let Some(tab) = self.tabs.last_mut() {
            tab.pending_command = Some(program.to_string());
        }
    }

    pub(crate) fn open_tab(&mut self, profile: Profile, saved: Option<&SavedTab>) -> bool {
        if let Some(distro) = profile.wsl_distro() {
            self.services.check_wsl_node(distro);
        }
        match Tab::open(profile.clone(), saved, &self.services.setup, self.repaint.clone()) {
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

    /// Closes a tab, asking first when a program is running in it. Programs in WSL are only known
    /// when they're agents.
    pub(crate) fn ask_close(&mut self, i: usize) {
        let Some(tab) = self.tabs.get(i) else { return };
        if tab.agent.is_some() || (tab.profile.wsl_distro().is_none() && crate::procs::has_children(tab.term.pid)) {
            self.closing = Some(tab.id.clone());
        } else {
            self.close_tab(i);
        }
    }

    fn closing_sheet(&mut self, ctx: &egui::Context) {
        let Some(i) = self.closing.as_ref().and_then(|id| self.tabs.iter().position(|t| &t.id == id)) else {
            self.closing = None;
            return;
        };
        let tab = &self.tabs[i];
        let p = palette(self.settings.theme);
        let what = tab.agent.and_then(crate::agents::named).map_or("A program", |a| a.title);
        let mut close = ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let open = sheet::show_titled(ctx, p, "closing", "Close this tab?", sheet::QUESTION, |_| {}, |ui| {
            sheet::small(ui, format!("{what} is still running in \u{201c}{}\u{201d}. Closing the tab ends it.", tab.title()), p.fg2());
            ui.add_space(6.0);
            close |= sheet::buttons(ui, |ui| ui.button("Close tab").clicked());
        });
        if close {
            self.close_tab(i);
        }
        if close || !open {
            self.closing = None;
        }
    }

    pub(crate) fn close_tab(&mut self, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        let tab = self.tabs.remove(i);
        tab.term.end();
        self.closed.push(tab.saved());
        let extra = self.closed.len().saturating_sub(CLOSED_KEPT);
        self.closed.drain(..extra);
        self.forget_tab(i, &tab.id);
    }

    /// After tab `i` is gone: its split closes up, and its neighbor there is the one you're in.
    pub(crate) fn forget_tab(&mut self, i: usize, id: &str) {
        let beside = self.splits.iter().find(|s| s.contains(id)).and_then(|s| s.panes().into_iter().find(|p| *p != id).map(String::from));
        let open: Vec<&str> = self.tabs.iter().map(|t| t.id.as_str()).collect();
        self.splits = panes::prune(std::mem::take(&mut self.splits), &open);
        if i == self.selected && beside.is_some() {
            self.select_id(&beside.unwrap_or_default());
        } else if i < self.selected || self.selected >= self.tabs.len() {
            self.selected = self.selected.saturating_sub(1);
        }
        self.renaming = None;
    }

    fn reopen_tab(&mut self) {
        let Some(saved) = self.closed.pop() else { return };
        let Some(profile) = self.profiles.iter().find(|p| p.id == saved.profile).cloned() else { return };
        // A new id: the closed tab's shell and messages were the old one's.
        let again = SavedTab { id: uuid::Uuid::new_v4().to_string(), unread: false, ..saved };
        if self.open_tab(profile, Some(&again)) {
            self.selected = self.tabs.len() - 1;
            self.tabs[self.selected].pending_command = resume_line(&again);
        }
    }

    pub(crate) fn toggle_unread(&mut self, i: usize) {
        if let Some(tab) = self.tabs.get_mut(i) {
            tab.set_unread(!tab.is_unread());
        }
    }

    /// Going to a tab reads it; the one agterm opens on keeps its mark.
    pub(crate) fn note_visit(&mut self) {
        let Some(tab) = self.tabs.get_mut(self.selected) else { return };
        if self.visited.as_deref() == Some(&tab.id) {
            return;
        }
        if self.visited.replace(tab.id.clone()).is_some() && tab.unread {
            tab.set_unread(false);
        }
    }

    pub(crate) fn select_id(&mut self, id: &str) {
        if let Some(i) = self.tabs.iter().position(|t| t.id == id) {
            self.selected = i;
        }
    }

    pub(crate) fn move_tab(&mut self, from: usize, to: usize) {
        if from >= self.tabs.len() || to >= self.tabs.len() || from == to {
            return;
        }
        let selected = self.tabs.get(self.selected).map(|t| t.id.clone()).unwrap_or_default();
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        self.select_id(&selected);
    }

    /// The split the selected tab is in.
    pub(crate) fn visible_split(&self) -> Option<&Node> {
        let id = &self.tabs.get(self.selected)?.id;
        self.splits.iter().find(|s| s.contains(id))
    }

    /// Whether you can see tab `id` now, alone or in a split.
    pub(crate) fn is_visible(&self, id: &str) -> bool {
        self.tabs.get(self.selected).is_some_and(|t| t.id == id) || self.visible_split().is_some_and(|s| s.contains(id))
    }

    /// A new shell like the selected tab's, in its folder, beside or below it.
    fn split(&mut self, axis: Axis) {
        let Some(tab) = self.tabs.get(self.selected) else { return };
        let (id, profile, cwd) = (tab.id.clone(), tab.profile.clone(), tab.cwd.clone());
        if self.open_tab(profile.clone(), Some(&fresh(&profile, cwd))) {
            let (last, next) = (self.tabs.len() - 1, self.selected + 1);
            let new = self.tabs[last].id.clone();
            self.move_tab(last, next);
            self.join(&id, &new, axis);
            self.select_id(&new);
        }
    }

    fn show_beside(&mut self, i: usize) {
        let (Some(here), Some(other)) = (self.tabs.get(self.selected).map(|t| t.id.clone()), self.tabs.get(i).map(|t| t.id.clone())) else { return };
        if here != other {
            self.remove_pane(&other);
            self.join(&here, &other, Axis::Columns);
        }
    }

    fn join(&mut self, id: &str, new: &str, axis: Axis) {
        match self.splits.iter().position(|s| s.contains(id)) {
            Some(i) => {
                let node = self.splits.remove(i);
                self.splits.insert(i, node.splitting(id, new, axis));
            }
            None => self.splits.push(Node::Pane(id.to_string()).splitting(id, new, axis)),
        }
    }

    fn remove_pane(&mut self, id: &str) {
        let splits = std::mem::take(&mut self.splits).into_iter().filter_map(|s| s.removing(id));
        self.splits = splits.filter(|s| s.panes().len() > 1).collect();
    }

    /// The selected tab's agent as a chat, or its terminal again.
    fn toggle_chat(&mut self) {
        if let Some(tab) = self.tabs.get_mut(self.selected).filter(|t| t.can_chat()) {
            tab.toggle_chat();
            self.search = None;
        }
    }

    /// Off the UI thread: it reads the conversation, then asks this window for the tab.
    fn hand_off(&mut self, to: &'static str) {
        let Some(kind) = crate::agents::ALL.iter().find(|k| k.id == to) else { return };
        let Some((tab, path)) = self.tabs.get(self.selected).map(|t| (t.info(), t.facts.path.clone())) else { return };
        let (hub, problem, repaint) = (self.services.hub.clone(), self.handoff_problem.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            *problem.lock().unwrap() = crate::handoff::start(&hub, &tab, path, kind).err();
            repaint();
        });
    }

    /// Every pane of the current split back in a tab of its own.
    fn unsplit(&mut self) {
        if let Some(id) = self.tabs.get(self.selected).map(|t| t.id.clone()) {
            self.splits.retain(|s| !s.contains(&id));
        }
    }

    fn focus_pane(&mut self, direction: Direction) {
        let next = self.tabs.get(self.selected).and_then(|t| self.visible_split()?.neighbor(&t.id, direction));
        if let Some(id) = next {
            self.select_id(&id);
        }
    }

    fn scroll(&self, by: ScrollBy) {
        if let Some(tab) = self.tabs.get(self.selected) {
            tab.term.scroll_view(match by {
                ScrollBy::PageUp => Scroll::PageUp,
                ScrollBy::PageDown => Scroll::PageDown,
                ScrollBy::Top => Scroll::Top,
                ScrollBy::Bottom => Scroll::Bottom,
            });
        }
    }

    /// Everything the palette offers: open tabs' names come after the commands.
    pub(crate) fn finder_items(&self) -> Vec<Item> {
        let item = |title: &str, hint: &str, command: Command| Item { title: title.into(), hint: hint.into(), command };
        let mut items = vec![
            item("New tab", "Ctrl+T", Command::NewTab),
            item("Close tab", "Ctrl+W", Command::CloseTab),
            item("Rename tab", "double-click", Command::RenameTab),
            item(if self.tabs.get(self.selected).is_some_and(Tab::is_unread) { "Mark tab as read" } else { "Mark tab as unread" }, "Ctrl+Shift+U", Command::ToggleUnread),
            item("Split right", "Alt+Shift+=", Command::Split(Axis::Columns)),
            item("Split down", "Alt+Shift+-", Command::Split(Axis::Rows)),
            item("Find in this tab", "Ctrl+Shift+F", Command::Find),
            item(if self.settings.show_changes { "Hide changes" } else { "Show changes" }, "Ctrl+Shift+E", Command::Changes),
            item(if self.settings.tabs_on_left { "Tabs along the top" } else { "Tabs on the left" }, "", Command::TabsOnLeft),
            item("Commit changes", "this repo", Command::Commit),
            item("New worktree tab", "Ctrl+Shift+N", Command::NewWorktree),
            item("Project memory", "this repo", Command::Memory),
            item("Usage", "last 30 days", Command::Usage),
            item("Settings", "Ctrl+,", Command::Settings),
            item(if self.settings.theme == ThemeId::Ink { "Use the light theme (Paper)" } else { "Use the dark theme (Ink)" }, "theme", Command::SwitchTheme),
            item("Check for updates", "", Command::CheckForUpdates),
            item("Quit and end all tabs", "", Command::QuitAndEnd),
        ];
        if !self.closed.is_empty() {
            items.insert(2, item("Reopen closed tab", "Ctrl+Shift+T", Command::ReopenTab));
        }
        if let Some(tab) = self.tabs.get(self.selected).filter(|t| t.can_chat()) {
            items.insert(2, item(if tab.chat.is_some() { "Show the terminal" } else { "Show as a chat" }, "Ctrl+`", Command::Chat));
        }
        if self.tabs.get(self.selected).and_then(|t| t.cwd.as_deref()).is_some_and(worktree::is_managed) {
            items.push(item("Remove this worktree", "", Command::RemoveWorktree));
        }
        if self.can_write_command() {
            items.insert(2, item("Write a command", "Ctrl+Shift+K", Command::WriteCommand));
        }
        if self.visible_split().is_some() {
            items.push(item("Unsplit: a tab for each pane", "", Command::Unsplit));
        }
        items.extend(self.tabs.iter().enumerate().filter(|(i, _)| *i != self.selected).map(|(i, t)| {
            let what = t.agent.map(|a| format!("{a} · {}", t.status.label())).unwrap_or_else(|| "tab".into());
            Item { title: format!("Go to {}", t.title()), hint: what, command: Command::GoTo(i) }
        }));
        if let Some(now) = self.tabs.get(self.selected).and_then(|t| t.agent) {
            let others = self.agents.iter().filter(|a| a.id != now && crate::agterm_mcp::prompt_args(a.id, "").is_some());
            items.extend(others.map(|a| Item { title: format!("Hand off to {}", a.title), hint: "new tab".into(), command: Command::HandOff(a.id) }));
        }
        items.extend(self.agents.iter().map(|a| Item { title: format!("New tab with {}", a.title), hint: "agent".into(), command: Command::NewAgentTab(a.commands[0]) }));
        items.extend(self.profiles.iter().map(|p| Item { title: format!("New {} tab", p.name), hint: "profile".into(), command: Command::NewTabWith(p.id.clone()) }));
        items
    }
}

fn fresh(profile: &Profile, cwd: Option<String>) -> SavedTab {
    SavedTab { id: uuid::Uuid::new_v4().to_string(), profile: profile.id.clone(), name: None, title: None, cwd, agent: None, conversation: None, chat: false, unread: false }
}
