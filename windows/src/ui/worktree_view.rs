//! New worktree tab and Remove this worktree (command palette).

use super::sheet::{self, small};
use crate::agents::AgentKind;
use crate::agterm_mcp::prompt_args;
use crate::changes::worktree::{self, Made, Removal};
use crate::theme::Palette;
use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, Ui};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

type Repaint = Arc<dyn Fn() + Send + Sync>;

/// The tab's folder and distro.
#[derive(Clone)]
pub struct Source {
    pub cwd: String,
    pub distro: Option<String>,
}

/// What runs in the new tab: an agent, with its first task when there is one, or just the shell.
#[derive(Clone, Default)]
pub struct Start {
    pub agent: Option<&'static AgentKind>,
    pub task: String,
}

enum Step {
    New { branch: String, start: Start },
    Reading(Receiver<Result<Removal, String>>),
    Remove(Removal),
    Making(Receiver<Result<Made, String>>, Start),
    Removing(Receiver<Result<(), String>>),
    /// Nothing to do here but say why.
    Stuck,
}

pub struct WorktreeView {
    source: Source,
    step: Step,
    problem: Option<String>,
    /// The folder whose removal just started.
    leaving: Option<Removal>,
    repaint: Repaint,
}

pub enum Outcome {
    Open,
    Closed,
    /// Open a tab in this folder and start this there.
    Made(Made, Start),
    /// This folder is being removed: close the tabs in it, which would hold on to it.
    Removing(Removal),
}

fn run<T: Send + 'static>(repaint: &Repaint, work: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
    let (sender, receiver) = channel();
    let repaint = repaint.clone();
    std::thread::spawn(move || {
        let _ = sender.send(work());
        repaint();
    });
    receiver
}

impl WorktreeView {
    pub fn new_tab(source: Source, agent: Option<&'static AgentKind>, repaint: Repaint) -> WorktreeView {
        let branch = worktree::suggested(crate::iso::now() as usize);
        WorktreeView { source, step: Step::New { branch, start: Start { agent, task: String::new() } }, problem: None, leaving: None, repaint }
    }

    pub fn remove(source: Source, repaint: Repaint) -> WorktreeView {
        let from = source.clone();
        let reading = run(&repaint, move || worktree::removal(&from.cwd, from.distro.as_deref()));
        WorktreeView { source, step: Step::Reading(reading), problem: None, leaving: None, repaint }
    }

    fn settle(&mut self) -> Option<Outcome> {
        let failed = match &self.step {
            Step::Reading(from) => match from.try_recv().ok()? {
                Ok(removal) => {
                    self.step = Step::Remove(removal);
                    return None;
                }
                Err(problem) => problem,
            },
            Step::Making(from, start) => match from.try_recv().ok()? {
                Ok(made) => return Some(Outcome::Made(made, start.clone())),
                Err(problem) => problem,
            },
            Step::Removing(from) => match from.try_recv().ok()? {
                Ok(()) => return Some(Outcome::Closed),
                Err(problem) => problem,
            },
            _ => return None,
        };
        self.problem = Some(failed);
        self.step = Step::Stuck;
        None
    }

    pub fn show(&mut self, ctx: &egui::Context, p: &Palette, agents: &[&'static AgentKind]) -> Outcome {
        if let Some(outcome) = self.settle() {
            return outcome;
        }
        let enter = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let busy = matches!(self.step, Step::Making(..) | Step::Removing(..));
        let title = if matches!(self.step, Step::New { .. } | Step::Making(..)) { "New worktree tab" } else { "Remove this worktree" };
        let open = sheet::show_titled(ctx, p, "worktree", title, sheet::FORM, |_| {}, |ui| {
            if let Some(problem) = &self.problem {
                small(ui, problem, p.warn().color());
            }
            self.body(ui, p, agents, enter);
        });
        if let Some(removal) = self.leaving.take() {
            return Outcome::Removing(removal);
        }
        if open || busy { Outcome::Open } else { Outcome::Closed }
    }

    fn body(&mut self, ui: &mut Ui, p: &Palette, agents: &[&'static AgentKind], enter: bool) {
        let next = match &mut self.step {
            Step::New { branch, start } => new_form(ui, p, branch, start, agents, enter).then(|| {
                let (from, name, start) = (self.source.clone(), worktree::branch_name(branch), start.clone());
                Step::Making(run(&self.repaint, move || worktree::create(&from.cwd, from.distro.as_deref(), &name)), start)
            }),
            Step::Remove(removal) => remove_form(ui, p, removal).then(|| {
                let removal = removal.clone();
                self.leaving = Some(removal.clone());
                Step::Removing(run(&self.repaint, move || removal.perform()))
            }),
            Step::Reading(_) => { small(ui, "Reading the worktree…", p.fg2()); None }
            Step::Making(..) => { small(ui, "Making the worktree…", p.fg2()); None }
            Step::Removing(..) => { small(ui, "Removing it…", p.fg2()); None }
            Step::Stuck => None,
        };
        if let Some(step) = next {
            self.step = step;
        }
    }
}

fn field(ui: &mut Ui, p: &Palette, label: &str, body: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(egui::Vec2::new(64.0, 26.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(64.0);
            ui.label(RichText::new(label).color(p.fg2()));
        });
        body(ui);
    });
}

fn new_form(ui: &mut Ui, p: &Palette, branch: &mut String, start: &mut Start, agents: &[&'static AgentKind], enter: bool) -> bool {
    small(ui, "A new branch in a folder of its own, so an agent there and one here don't change the same files. It starts from this tab's commit, with its .env files copied.", p.fg2());
    ui.add_space(8.0);
    field(ui, p, "Branch", |ui| { ui.add(egui::TextEdit::singleline(branch).desired_width(320.0).background_color(p.chrome().color())); });
    field(ui, p, "Start", |ui| {
        egui::ComboBox::from_id_salt("worktree-agent").width(180.0).selected_text(start.agent.map_or("Just a shell", |a| a.title)).show_ui(ui, |ui| {
            for choice in agents.iter().map(|a| Some(*a)).chain([None]) {
                if ui.selectable_label(start.agent.map(|a| a.id) == choice.map(|a| a.id), choice.map_or("Just a shell", |a| a.title)).clicked() {
                    start.agent = choice;
                }
            }
        });
    });
    if start.agent.is_some_and(|a| prompt_args(a.id, "").is_some()) {
        field(ui, p, "Task", |ui| { ui.add(egui::TextEdit::singleline(&mut start.task).hint_text(RichText::new("What it should do first (optional)").color(p.fg3())).desired_width(f32::INFINITY).background_color(p.chrome().color())); });
    }
    let name = worktree::branch_name(branch);
    small(ui, if name == *branch { String::new() } else if name.is_empty() { "Type a branch name.".into() } else { format!("The branch will be {name}.") }, p.fg3());
    confirm(ui, "Create", !name.is_empty()) || (enter && !name.is_empty())
}

fn remove_form(ui: &mut Ui, p: &Palette, removal: &Removal) -> bool {
    let count = |n: usize, one: &str, more: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {more}") };
    small(ui, format!("Deletes {} and closes the tabs in it.", removal.folder), p.fg2());
    if removal.uncommitted > 0 {
        small(ui, format!("{} not committed will be lost.", count(removal.uncommitted, "changed file", "changed files")), p.warn().color());
    }
    small(ui, "Ignored files in it, such as .env, go too.", p.fg2());
    let branch = match removal.unmerged {
        _ if removal.branch.is_empty() => String::new(),
        Some(0) if removal.uncommitted == 0 => format!("The branch {} has nothing of its own, so it goes too.", removal.branch),
        Some(n) if n > 0 => format!("The branch {} stays: it has {} not merged.", removal.branch, count(n, "commit", "commits")),
        _ => format!("The branch {} stays.", removal.branch),
    };
    small(ui, branch, p.fg2());
    confirm(ui, "Remove", true)
}

fn confirm(ui: &mut Ui, label: &str, can: bool) -> bool {
    ui.add_space(6.0);
    sheet::buttons(ui, |ui| ui.add_enabled(can, egui::Button::new(label)).clicked())
}
