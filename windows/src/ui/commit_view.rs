//! Commit (changes panel, command palette): the files, a message the fast model drafts for you to
//! change, then Commit or Commit & Push; Push alone when only commits are waiting.

use super::sheet::{self, small};
use crate::changes::{commit::Status, pull};
use crate::theme::Palette;
use eframe::egui::{self, FontFamily, FontId, Key, Modifiers, RichText, Ui};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

const SHOWN: usize = 8;

type Repaint = Arc<dyn Fn() + Send + Sync>;

enum Event {
    Read(Result<Status, String>),
    Drafted(Result<String, String>),
    /// Finished; the pull request's address when one was asked for.
    Done(Option<String>),
    /// What went wrong, whether the commit was made before it, and how things are now.
    Failed(String, bool, Option<Status>),
}

#[derive(Clone, Copy, PartialEq)]
enum Busy {
    No,
    Reading,
    Drafting,
    Working(&'static str),
}

/// What follows the commit.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Stop,
    Push,
    /// Push, then open the pull request.
    PullRequest,
}

pub struct CommitView {
    status: Option<Status>,
    message: String,
    problem: Option<String>,
    busy: Busy,
    events: Receiver<Event>,
    sender: std::sync::mpsc::Sender<Event>,
    repaint: Repaint,
    /// Off in the self-test, which mustn't run a model.
    drafts: bool,
}

impl CommitView {
    pub fn open(cwd: String, distro: Option<String>, drafts: bool, repaint: Repaint) -> CommitView {
        let (sender, events) = channel();
        let view = CommitView { status: None, message: String::new(), problem: None, busy: Busy::Reading, events, sender, repaint, drafts };
        view.start(move || Event::Read(Status::read(&cwd, distro.as_deref())));
        view
    }

    /// Self-test only.
    pub fn write(&mut self, message: &str) {
        self.message = message.into();
    }

    fn start(&self, work: impl FnOnce() -> Event + Send + 'static) {
        let (sender, repaint) = (self.sender.clone(), self.repaint.clone());
        std::thread::spawn(move || {
            let _ = sender.send(work());
            repaint();
        });
    }

    /// Takes in what finished; true once the steps are done and the window can close.
    fn settle(&mut self, ctx: &egui::Context) -> bool {
        while let Ok(event) = self.events.try_recv() {
            // A draft that comes late says nothing about the commit you started meanwhile.
            if !matches!((&event, self.busy), (Event::Drafted(_), Busy::Working(_))) {
                self.busy = Busy::No;
            }
            match event {
                Event::Read(Ok(status)) => {
                    if self.drafts && !status.changes.is_empty() {
                        let from = status.clone();
                        self.start(move || Event::Drafted(from.draft()));
                        self.busy = Busy::Drafting;
                    }
                    self.status = Some(status);
                }
                // What you typed meanwhile stays.
                Event::Drafted(Ok(text)) if self.message.trim().is_empty() => self.message = text,
                Event::Drafted(Err(problem)) if self.message.trim().is_empty() && self.busy == Busy::No => self.problem = Some(format!("No draft: {problem}")),
                Event::Drafted(_) => {}
                Event::Done(url) => {
                    if let Some(url) = url {
                        ctx.open_url(egui::OpenUrl::new_tab(url));
                    }
                    return true;
                }
                Event::Read(Err(problem)) => self.problem = Some(problem),
                Event::Failed(problem, committed, now) => {
                    self.problem = Some(problem);
                    // Edits made since belong in a commit of their own, not under this message.
                    if committed {
                        self.message.clear();
                    }
                    self.status = now.or(self.status.take());
                }
            }
        }
        false
    }

    fn perform(&mut self, commit: bool, then: Then) {
        let Some(status) = self.status.clone() else { return };
        let message = self.message.trim().to_string();
        self.problem = None;
        self.busy = Busy::Working(if commit { "Committing…" } else if then == Then::Push { "Pushing…" } else { "Opening the pull request…" });
        self.start(move || {
            if let Err(problem) = if commit { status.commit(&message) } else { Ok(()) } {
                return Event::Failed(problem, false, status.again().ok());
            }
            let done = if commit { "Committed, but" } else { "It" };
            if let Err(problem) = if then == Then::Stop { Ok(()) } else { status.push() } {
                return Event::Failed(format!("{done} couldn't be pushed: {problem}"), commit, status.again().ok());
            }
            let Some(base) = status.target.as_ref().filter(|_| then == Then::PullRequest) else { return Event::Done(None) };
            match pull::open(&status.repo, &status.branch, base) {
                Ok(url) => Event::Done(Some(url)),
                Err(problem) => Event::Failed(format!("Pushed, but the pull request couldn't be opened: {problem}"), commit, status.again().ok()),
            }
        });
    }

    /// False once it's closed.
    pub fn show(&mut self, ctx: &egui::Context, p: &Palette) -> bool {
        if self.settle(ctx) {
            return false;
        }
        let working = matches!(self.busy, Busy::Working(_));
        let commit = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        if commit && self.can_commit() {
            self.perform(true, Then::Stop);
        }
        let title = match &self.status {
            Some(s) if s.changes.is_empty() => format!("Push {}", s.branch),
            Some(s) => format!("Commit on {}", s.branch),
            None => "Commit".into(),
        };
        // It stays until git is done, so its result is seen.
        sheet::show_titled(ctx, p, "commit", &title, 640.0, |_| {}, |ui| self.body(ui, p)) || working
    }

    fn can_commit(&self) -> bool {
        let ready = matches!(self.busy, Busy::No | Busy::Drafting);
        ready && !self.message.trim().is_empty() && self.status.as_ref().is_some_and(|s| !s.changes.is_empty())
    }

    fn body(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(status) = self.status.clone() else {
            small(ui, self.problem.as_deref().unwrap_or("Reading the changes…"), p.fg2());
            return;
        };
        if status.changes.is_empty() {
            small(ui, waiting(&status), p.fg2());
        } else {
            files(ui, p, &status.changes);
            ui.add_space(8.0);
            let hint = if self.busy == Busy::Drafting { "Writing a message…" } else { "Describe the change" };
            let field = egui::TextEdit::multiline(&mut self.message).hint_text(RichText::new(hint).color(p.fg3())).desired_rows(5).desired_width(f32::INFINITY);
            ui.add(field.font(FontId::new(13.0, FontFamily::Name("mono".into()))).background_color(p.chrome().color()).margin(egui::Margin::same(8)));
        }
        if let Some(problem) = &self.problem {
            small(ui, problem, p.warn().color());
        }
        ui.add_space(6.0);
        self.buttons(ui, p, &status);
    }

    fn buttons(&mut self, ui: &mut Ui, p: &Palette, status: &Status) {
        sheet::buttons(ui, |ui| {
            let can = self.can_commit();
            let to = format!("To {} on {}", status.branch, status.remote.as_deref().unwrap_or_default());
            if status.changes.is_empty() {
                let waiting = status.remote.is_some() && status.ahead != Some(0) && self.busy == Busy::No;
                if ui.add_enabled(waiting, egui::Button::new("Push")).on_hover_text(&to).clicked() {
                    self.perform(false, Then::Push);
                }
                if let Some(base) = status.target.as_ref().filter(|_| status.remote.is_some()) {
                    let can = self.busy == Busy::No;
                    if ui.add_enabled(can, egui::Button::new("Pull request")).on_hover_text(format!("Push, then open one into {base}")).clicked() {
                        self.perform(false, Then::PullRequest);
                    }
                }
            } else {
                if ui.add_enabled(can, egui::Button::new("Commit")).on_hover_text("Ctrl+Enter").clicked() {
                    self.perform(true, Then::Stop);
                }
                if status.remote.is_some() && ui.add_enabled(can, egui::Button::new("Commit & Push")).on_hover_text(&to).clicked() {
                    self.perform(true, Then::Push);
                }
                if let Some(base) = status.target.as_ref().filter(|_| status.remote.is_some()) {
                    if ui.add_enabled(can, egui::Button::new("Commit, Push & Open PR")).on_hover_text(format!("A pull request into {base}, with the GitHub CLI")).clicked() {
                        self.perform(true, Then::PullRequest);
                    }
                }
            }
            if let Busy::Working(what) = self.busy {
                ui.label(RichText::new(what).size(12.0).color(p.fg3()));
            }
        });
    }
}

fn waiting(status: &Status) -> String {
    match (status.ahead, &status.remote) {
        (_, None) => "Nothing to commit, and there's no remote this branch pushes to.".into(),
        (None, _) => format!("Nothing to commit. {} isn't on the remote yet.", status.branch),
        (Some(0), _) => "Nothing to commit or push.".into(),
        (Some(1), _) => "Nothing to commit. 1 commit isn't pushed yet.".into(),
        (Some(n), _) => format!("Nothing to commit. {n} commits aren't pushed yet."),
    }
}

/// "?? notes.txt" in words: "new  notes.txt".
fn files(ui: &mut Ui, p: &Palette, changes: &[String]) {
    let font = FontId::new(12.0, FontFamily::Name("mono".into()));
    for line in changes.iter().take(SHOWN) {
        let (code, path) = line.split_at(line.len().min(3));
        let word = match code.trim().chars().next() {
            Some('?' | 'A') => "new",
            Some('D') => "deleted",
            Some('R') => "renamed",
            Some('U') => "conflict",
            _ => "changed",
        };
        ui.add(egui::Label::new(RichText::new(format!("{word:<9}{path}")).font(font.clone()).color(p.fg2())).truncate());
    }
    if changes.len() > SHOWN {
        small(ui, format!("and {} more", changes.len() - SHOWN), p.fg3());
    }
}
