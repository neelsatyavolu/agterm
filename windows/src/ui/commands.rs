//! What shortcuts, menus and the command palette do: tabs, splits and the palette's list.

use super::app::App;
use super::finder::{Finder, Item};
use super::memory_view::{self, MemoryView};
use super::usage_view::{Outcome, UsageView};
use super::keys::{Command, ScrollBy};
use super::search::Search;
use super::tab::{resume_line, Tab};
use crate::panes::{self, Axis, Direction, Node};
use crate::persist::{SavedTab, DEFAULT_FONT_SIZE, MAX_FONT_SIZE, MIN_FONT_SIZE};
use crate::profiles::Profile;
use crate::theme::{palette, ThemeId};
use alacritty_terminal::grid::Scroll;

/// How many closed tabs can be reopened, as in the Mac app.
const CLOSED_KEPT: usize = 10;

impl App {
    pub(crate) fn run(&mut self, ctx: &egui::Context, command: Command) {
        let n = self.tabs.len();
        match command {
            Command::NewTab => { let _ = self.new_tab(None); }
            Command::NewTabWith(profile) => { let _ = self.new_tab(Some(&profile)); }
            Command::NewAgentTab(program) => self.new_agent_tab(program),
            Command::CloseTab => self.close_tab(self.selected),
            Command::ReopenTab => self.reopen_tab(),
            Command::RenameTab => self.renaming = self.tabs.get(self.selected).map(|t| (self.selected, t.title())),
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
            Command::Changes => self.settings.show_changes = !self.settings.show_changes,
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
            Command::Memory => self.open_memory(),
            Command::Usage => self.open_usage(),
            Command::Settings => self.settings_open = !self.settings_open,
            Command::NextTab | Command::PrevTab | Command::MoveTab(_) => {}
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

    /// The Project Memory and Usage windows.
    pub(crate) fn sheets(&mut self, ctx: &egui::Context) {
        let p = palette(self.settings.theme);
        if self.memory.as_mut().is_some_and(|view| !view.show(ctx, p)) {
            self.memory = None;
        }
        match self.usage.as_mut().map(|view| view.show(ctx, p, &self.scanner)) {
            Some(Outcome::Closed) => self.usage = None,
            Some(Outcome::ReadAgain) => self.read_usage(),
            Some(Outcome::Open) | None => {}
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
        let again = SavedTab { id: uuid::Uuid::new_v4().to_string(), ..saved };
        if self.open_tab(profile, Some(&again)) {
            self.selected = self.tabs.len() - 1;
            self.tabs[self.selected].pending_command = resume_line(&again);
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
            item("Split right", "Alt+Shift+=", Command::Split(Axis::Columns)),
            item("Split down", "Alt+Shift+-", Command::Split(Axis::Rows)),
            item("Find in this tab", "Ctrl+Shift+F", Command::Find),
            item(if self.settings.show_changes { "Hide changes" } else { "Show changes" }, "Ctrl+Shift+E", Command::Changes),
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
    SavedTab { id: uuid::Uuid::new_v4().to_string(), profile: profile.id.clone(), name: None, title: None, cwd, agent: None, conversation: None, chat: false }
}
