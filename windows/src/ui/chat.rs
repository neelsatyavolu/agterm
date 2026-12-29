//! A tab's agent as a chat, as in the Mac app: its conversation, a card when it asks something, and
//! a composer that types into its terminal. The agent keeps running in the terminal underneath.

use super::chat_menu::{Menu, Picked, Place};
use super::chat_rows::{self, Opened};
use super::markdown::{self, font};
use crate::chat::{self, read::Feed, Block};
use crate::prompt::{self, Prompt};
use crate::theme::{Palette, Rgb};
use crate::usage::Usage;
use crate::wire::Status;
use egui::{Align, CursorIcon, Event, Key, Layout, Margin, Modifiers, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_millis(500);
const SCREEN_EVERY: Duration = Duration::from_millis(250);
/// The widest a line of text gets.
const MEASURE: f32 = 900.0;
const EXCERPT: usize = 8;

#[derive(Default)]
struct Shared {
    feed: Feed,
    source: Option<(String, PathBuf)>,
    built: Option<(u64, bool)>,
    blocks: Arc<Vec<Block>>,
    problem: bool,
}

/// What the agent waits for you to answer.
#[derive(Clone, Debug, PartialEq)]
enum Card {
    Question(Prompt),
    /// Something else to answer: the end of its screen, driven with the arrow keys.
    Screen(Vec<String>),
}

/// The tab being shown.
pub struct Subject<'a> {
    pub tab: &'a str,
    pub agent: &'a str,
    pub path: Option<&'a Path>,
    /// Its name in a database that holds them all (OpenCode).
    pub conversation: Option<&'a str>,
    pub cwd: &'a str,
    /// The home folder the agent runs with, and its WSL distro.
    pub home: &'a Path,
    pub distro: Option<&'a str>,
    pub status: Status,
    pub usage: Option<&'a Usage>,
    pub arrows: fn(Key) -> Vec<u8>,
    pub size: f32,
    pub focused: bool,
}

/// What to do for the chat.
pub enum Out {
    /// A message for the agent.
    /// `written`: you wrote it, so it goes back in the box when it can't be delivered.
    Say { text: String, written: bool },
    /// Keys for its terminal.
    Press(Vec<u8>),
    ShowTerminal,
}

#[derive(Default)]
pub struct Chat {
    pub draft: String,
    /// Messages that couldn't be delivered, on their way back to the box.
    pub unsent: Arc<Mutex<Vec<String>>>,
    /// A conversation to show in place of the agent's (self-test).
    pub fixture: Option<(String, PathBuf)>,
    /// What went wrong with the last message.
    pub problem: Arc<Mutex<Option<String>>>,
    shared: Arc<Mutex<Shared>>,
    loading: Arc<AtomicBool>,
    loaded: Option<Instant>,
    opened: Opened,
    blocks: Arc<Vec<Block>>,
    /// Each block's height as last drawn at `width`; blocks out of view only take up their space.
    heights: Vec<Option<f32>>,
    width: f32,
    working_since: Option<Instant>,
    screen_at: Option<Instant>,
    card: Option<Card>,
    mode: Option<String>,
    to_end: bool,
    /// Enter came in the same frame as text: it's pressed once the text is in the message.
    enter_next: bool,
    pub menu: Menu,
    /// Shows the start (self-test).
    pub to_start: bool,
}

pub fn composer_id(tab: &str) -> egui::Id {
    egui::Id::new(("agterm-composer", tab))
}

impl Chat {
    pub fn is_loaded(&self) -> bool {
        !self.blocks.is_empty()
    }

    pub fn has_reply(&self, word: &str) -> bool {
        self.blocks.iter().any(|b| matches!(b, Block::Row(chat::Row::Reply(text)) if text.contains(word)))
    }

    pub fn open_all(&mut self) {
        self.opened.all = true;
        self.heights.clear();
    }

    /// Reads what the conversation gained, on a thread.
    fn load(&mut self, s: &Subject, live: bool, repaint: &Arc<dyn Fn() + Send + Sync>) {
        let source = self.fixture.clone().or_else(|| s.path.map(|p| (s.agent.to_string(), p.to_path_buf())));
        let Some(source) = source.filter(|_| self.loaded.is_none_or(|t| t.elapsed() >= EVERY)) else { return };
        if self.loading.swap(true, Ordering::SeqCst) {
            return;
        }
        self.loaded = Some(Instant::now());
        let (shared, loading, repaint, cwd) = (self.shared.clone(), self.loading.clone(), repaint.clone(), s.cwd.to_string());
        let conversation = s.conversation.unwrap_or_default().to_string();
        std::thread::spawn(move || {
            // The feed is out of the lock while it's read: a file in WSL can take a moment.
            let mut feed = std::mem::take(&mut shared.lock().unwrap().feed);
            let read = if source.0 == "opencode" { feed.read_open_code(&source.1, &conversation, &cwd) } else { feed.read(&source.0, &source.1, &cwd) };
            let built = Some((feed.version, live));
            let old = { let s = shared.lock().unwrap(); (s.built, s.source.clone()) };
            let changed = old != (built, Some(source.clone()));
            let blocks = changed.then(|| Arc::new(chat::fold(&feed.entries, live)));
            let mut s = shared.lock().unwrap();
            s.feed = feed;
            s.problem = read.is_none();
            (s.built, s.source) = (built, Some(source));
            if let Some(blocks) = blocks {
                s.blocks = blocks;
                repaint();
            }
            drop(s);
            loading.store(false, Ordering::SeqCst);
        });
    }

    /// Takes over newly read blocks; the ones that stayed the same keep their heights.
    fn take_blocks(&mut self) {
        let new = self.shared.lock().unwrap().blocks.clone();
        if Arc::ptr_eq(&new, &self.blocks) {
            return;
        }
        let same = self.blocks.iter().zip(new.iter()).take_while(|(a, b)| a == b).count();
        self.heights.truncate(same);
        self.blocks = new;
    }

    fn read_screen(&mut self, s: &Subject, lines: &impl Fn() -> Vec<String>) {
        if self.screen_at.is_some_and(|t| t.elapsed() < SCREEN_EVERY) {
            return;
        }
        self.screen_at = Some(Instant::now());
        let lines = lines();
        self.mode = prompt::mode(&lines);
        self.card = match prompt::read(&lines) {
            Some(prompt) => Some(Card::Question(prompt)),
            None if s.status == Status::NeedsYou || prompt::is_visible(&lines) => {
                let text: Vec<String> = lines.iter().map(|l| l.trim_end().to_string()).filter(|l| !l.is_empty()).collect();
                Some(Card::Screen(text[text.len().saturating_sub(EXCERPT)..].to_vec())).filter(|_| !text.is_empty())
            }
            None => None,
        };
    }

    pub fn show(&mut self, ui: &mut Ui, area: Rect, s: Subject, lines: impl Fn() -> Vec<String>, p: &Palette, repaint: &Arc<dyn Fn() + Send + Sync>) -> Vec<Out> {
        let working = s.status == Status::Working;
        self.working_since = working.then(|| self.working_since.unwrap_or_else(Instant::now));
        self.take_back_unsent();
        self.read_screen(&s, &lines);
        self.load(&s, working || self.card.is_some(), repaint);
        self.take_blocks();
        ui.ctx().request_repaint_after(EVERY);
        let mut out = Vec::new();
        let mut enter = s.focused && self.take_enter(ui);
        if s.focused {
            enter = self.menu_keys(ui, &s, enter, repaint);
            self.keys(ui, &s, enter, &mut out);
        }
        if enter {
            self.send(&mut out, &lines);
        }
        let mut child = ui.new_child(UiBuilder::new().max_rect(area).id_salt(("chat", s.tab)));
        child.set_clip_rect(area);
        child.painter().rect_filled(area, 0.0, p.bg.color());
        let bottom = egui::Frame::NONE.fill(p.bg.color()).inner_margin(Margin { left: 16, right: 16, top: 8, bottom: 14 });
        egui::TopBottomPanel::bottom(egui::Id::new(("chat-bottom", s.tab))).frame(bottom).show_separator_line(true).show_inside(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            if let Some(card) = self.card.clone() {
                self.card(ui, &card, &s, &mut out, p);
            }
            self.status_line(ui, &s, &mut out, p);
            if self.menu.is_open() {
                if let Some(Picked::Fill(text) | Picked::Send(text)) = self.menu.show(ui, s.size, p) {
                    self.fill(ui.ctx(), &s, text);
                }
            }
            self.composer(ui, &s, p);
        });
        egui::CentralPanel::default().frame(egui::Frame::NONE).show_inside(&mut child, |ui| self.transcript(ui, &s, p));
        out
    }

    /// Whether Enter was pressed, after any text typed before it has reached the message.
    fn take_enter(&mut self, ui: &Ui) -> bool {
        let typed = ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Text(_) | Event::Paste(_) | Event::Ime(_))));
        let pressed = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let now = std::mem::take(&mut self.enter_next) || (pressed && !typed);
        self.enter_next = pressed && typed;
        if self.enter_next {
            ui.ctx().request_repaint();
        }
        now
    }

    /// Keys for the `/` and `@` menu; whether Enter still sends the message.
    fn menu_keys(&mut self, ui: &Ui, s: &Subject, enter: bool, repaint: &Arc<dyn Fn() + Send + Sync>) -> bool {
        let caret = egui::TextEdit::load_state(ui.ctx(), composer_id(s.tab)).and_then(|t| t.cursor.char_range()).map(|r| r.primary.index);
        let place = Place { agent: s.agent.into(), cwd: s.cwd.into(), home: s.home.into(), distro: s.distro.map(String::from) };
        self.menu.update(&self.draft, caret.unwrap_or(self.draft.chars().count()), &place, repaint);
        let was_open = self.menu.is_open();
        match self.menu.keys(ui, enter, &self.draft) {
            Some(Picked::Fill(text)) => self.fill(ui.ctx(), s, text),
            Some(Picked::Send(text)) => {
                self.draft = text;
                return true;
            }
            None => return enter && !was_open,
        }
        false
    }

    /// Puts text in the message box with the caret at its end.
    fn fill(&mut self, ctx: &egui::Context, s: &Subject, text: String) {
        let end = text.chars().count();
        self.draft = text;
        self.put_caret(ctx, s.tab, end);
    }

    /// Adds text to the message at the caret.
    pub fn insert(&mut self, ctx: &egui::Context, tab: &str, text: &str) {
        let caret = egui::TextEdit::load_state(ctx, composer_id(tab)).and_then(|t| t.cursor.char_range()).map(|r| r.primary.index);
        let caret = caret.unwrap_or(usize::MAX).min(self.draft.chars().count());
        let at = self.draft.char_indices().nth(caret).map_or(self.draft.len(), |(i, _)| i);
        self.draft.insert_str(at, text);
        self.put_caret(ctx, tab, caret + text.chars().count());
    }

    /// Puts undelivered messages back, above what you've written since.
    fn take_back_unsent(&mut self) {
        let unsent = std::mem::take(&mut *self.unsent.lock().unwrap());
        if !unsent.is_empty() {
            let written = std::mem::take(&mut self.draft);
            self.draft = unsent.into_iter().chain((!written.is_empty()).then_some(written)).collect::<Vec<_>>().join("\n\n");
        }
    }

    fn put_caret(&self, ctx: &egui::Context, tab: &str, at: usize) {
        let end = egui::text::CCursor::new(at);
        let id = composer_id(tab);
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ctx, id);
        ctx.request_repaint();
    }

    /// Sends the message, unless the agent is asking something: Enter there would pick an answer.
    fn send(&mut self, out: &mut Vec<Out>, lines: &impl Fn() -> Vec<String>) {
        if self.draft.trim().is_empty() {
            return;
        }
        let asking = prompt::is_visible(&lines());
        *self.problem.lock().unwrap() = asking.then(|| "answer the question first".to_string());
        if !asking {
            out.push(Out::Say { text: std::mem::take(&mut self.draft).trim_end().to_string(), written: true });
            self.to_end = true;
        }
    }

    /// Keys that answer or stop the agent rather than going into the message.
    fn keys(&mut self, ui: &Ui, s: &Subject, enter: bool, out: &mut Vec<Out>) {
        let take = |key| ui.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        // The agent's own key for its permission mode; plain Tab does nothing in the box.
        if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::Tab)) {
            out.push(Out::Press(b"\x1b[Z".to_vec()));
        }
        take(Key::Tab);
        if take(Key::Escape) {
            let stop: &[u8] = if s.agent == "grok" && s.status == Status::Working { b"\x03" } else { b"\x1b" };
            out.push(Out::Press(stop.to_vec()));
        }
        if !self.draft.is_empty() {
            return;
        }
        if self.card.is_some() {
            if enter {
                out.push(Out::Press(b"\r".to_vec()));
            }
            for key in [Key::ArrowUp, Key::ArrowDown] {
                if take(key) {
                    out.push(Out::Press((s.arrows)(key)));
                }
            }
        }
        if let Some(Card::Question(prompt)) = &self.card {
            let typed = ui.input_mut(|i| {
                let at = i.events.iter().position(|e| matches!(e, Event::Text(t) if prompt.choices.iter().any(|c| &c.key == t)))?;
                Some(i.events.remove(at))
            });
            if let Some(Event::Text(key)) = typed {
                out.push(Out::Press(key.into_bytes()));
            }
        }
        if out.iter().any(|o| matches!(o, Out::Press(_))) {
            self.screen_at = None;
        }
    }

    fn transcript(&mut self, ui: &mut Ui, s: &Subject, p: &Palette) {
        if self.blocks.is_empty() {
            let reading = self.shared.lock().unwrap().problem;
            let text = if reading { "This conversation's file couldn't be read. The terminal still shows it.".to_string() } else { format!("Waiting for {}'s first reply", s.agent) };
            ui.centered_and_justified(|ui| ui.label(markdown::plain(&text, s.size, p.fg3())));
            return;
        }
        if self.width != ui.available_width() {
            self.width = ui.available_width();
            self.heights.clear();
        }
        let blocks = self.blocks.clone();
        self.heights.resize(blocks.len(), None);
        let mut scroll = egui::ScrollArea::vertical().id_salt("transcript").auto_shrink(false).stick_to_bottom(true);
        if self.to_start {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        scroll.show(ui, |ui| {
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 0.0);
            ui.add_space(10.0);
            for (i, block) in blocks.iter().enumerate() {
                let top = ui.next_widget_position().y;
                if let Some(height) = self.heights[i].filter(|h| top + h < ui.clip_rect().top() || top > ui.clip_rect().bottom()) {
                    ui.add_space(height);
                    continue;
                }
                ui.push_id(i, |ui| chat_rows::block(ui, i, block, &mut self.opened, s.size, MEASURE, p));
                self.heights[i] = Some((ui.next_widget_position().y - top).max(0.0));
            }
            ui.add_space(14.0);
            if std::mem::take(&mut self.to_end) {
                ui.scroll_to_cursor(Some(Align::BOTTOM));
            }
        });
    }

    fn card(&mut self, ui: &mut Ui, card: &Card, s: &Subject, out: &mut Vec<Out>, p: &Palette) {
        let ground = p.bg.mixed(p.warn(), 0.07);
        let frame = egui::Frame::NONE.fill(ground.color()).stroke(Stroke::new(1.0, p.warn().over(p.bg, 0.45))).corner_radius(6.0).inner_margin(Margin::symmetric(14, 11));
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 5.0);
            let mut press = |keys: Vec<u8>| out.push(Out::Press(keys));
            match card {
                Card::Question(prompt) => {
                    if let Some(question) = &prompt.question {
                        ui.label(egui::RichText::new(question).font(font(s.size, true)).color(p.fg.color()));
                    }
                    for line in &prompt.about {
                        ui.add(egui::Label::new(markdown::plain(line, s.size * 0.93, p.fg2())).wrap());
                    }
                    ui.add_space(2.0);
                    for choice in &prompt.choices {
                        if answer(ui, &choice.key, &choice.label, choice.selected, s.size, ground, p) {
                            press(choice.key.clone().into_bytes());
                        }
                    }
                }
                Card::Screen(lines) => {
                    ui.add(egui::Label::new(markdown::plain(&lines.join("\n"), s.size * 0.93, p.fg.color())).truncate());
                    ui.horizontal_wrapped(|ui| {
                        for (label, keys) in [("↑", (s.arrows)(Key::ArrowUp)), ("↓", (s.arrows)(Key::ArrowDown)), ("Enter", b"\r".to_vec()), ("Esc", b"\x1b".to_vec())] {
                            if ui.button(egui::RichText::new(label).font(font(s.size * 0.93, false))).clicked() {
                                press(keys);
                            }
                        }
                    });
                }
            }
        });
        if !out.is_empty() {
            self.screen_at = None;
        }
    }

    fn status_line(&mut self, ui: &mut Ui, s: &Subject, out: &mut Vec<Out>, p: &Palette) {
        let size = 11.5;
        let (dot, text, hint) = match s.status {
            _ if self.card.is_some() => (p.warn(), "needs you".to_string(), "press a number, or Esc to cancel"),
            Status::Working => {
                let seconds = self.working_since.map_or(0, |t| t.elapsed().as_secs() as i64);
                (p.accent, format!("working {}", chat::duration(seconds)), "Esc to stop")
            }
            Status::Done => (p.ok, "done".into(), ""),
            Status::NeedsYou => (p.warn(), "needs you".into(), ""),
            Status::Idle => (p.fg.mixed(p.bg, 0.5), "ready".into(), ""),
        };
        let small = |text: &str, color| markdown::plain(text, size, color);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            let (rect, _) = ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, dot.color());
            ui.label(small(&text, p.fg2()));
            let problem = self.problem.lock().unwrap().clone();
            if let Some(problem) = &problem {
                ui.label(small(problem, p.danger.color()));
            }
            // On a narrow pane the terminal link and the state matter most.
            let room = ui.available_width();
            if !hint.is_empty() && room > 330.0 {
                ui.label(small(hint, p.fg3()));
            }
            if let Some(mode) = self.mode.as_ref().filter(|_| room > 480.0) {
                ui.label(small(mode, p.fg3())).on_hover_text("Shift+Tab changes it");
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let link = ui.add(egui::Label::new(small("Ctrl+` terminal", p.fg3())).sense(Sense::click())).on_hover_cursor(CursorIcon::PointingHand);
                if link.clicked() {
                    out.push(Out::ShowTerminal);
                }
                if let Some(usage) = s.usage.filter(|_| room > 620.0) {
                    // The plan's limits only where the line has room for them.
                    let details = usage.room_text().into_iter().take(if room > 900.0 { 3 } else { 1 });
                    let parts = usage.cost_text().into_iter().chain(details).collect::<Vec<_>>().join(" · ");
                    if !parts.is_empty() {
                        ui.label(small(&parts, p.fg3()));
                    }
                }
                if room > 480.0 {
                    model_menu(ui, s, out, p);
                }
            });
        });
    }

    fn composer(&mut self, ui: &mut Ui, s: &Subject, p: &Palette) {
        let id = composer_id(s.tab);
        let line = Stroke::new(1.0, if s.focused { p.fg.over(p.bg, 0.28) } else { p.border() });
        egui::Frame::NONE.fill(p.fg.over(p.bg, 0.035)).stroke(line).corner_radius(6.0).inner_margin(Margin::symmetric(12, 9)).show(ui, |ui| {
            egui::ScrollArea::vertical().id_salt("composer").max_height(s.size * 1.5 * 9.0).auto_shrink([false, true]).show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.label(egui::RichText::new("›").font(font(s.size, true)).color(p.accent.color()));
                    let hint = if ui.available_width() > 480.0 { format!("Message {}   Enter to send · / for commands · @ for files", s.agent) } else { format!("Message {}", s.agent) };
                    egui::TextEdit::multiline(&mut self.draft)
                        .id(id)
                        .frame(false)
                        .margin(Margin::ZERO)
                        .font(font(s.size, false))
                        .text_color(p.fg.color())
                        .hint_text(egui::RichText::new(hint).font(font(s.size, false)).color(p.fg3()))
                        .return_key(egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Enter))
                        .lock_focus(true)
                        .desired_rows(1)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                });
            });
        });
    }
}

pub fn model_menu_id(tab: &str) -> egui::Id {
    egui::Id::new(("agterm-model-menu", tab))
}

/// The model in use; clicking it lists the agent's models and effort levels.
fn model_menu(ui: &mut Ui, s: &Subject, out: &mut Vec<Out>, p: &Palette) {
    let name = s.usage.and_then(|u| u.model.as_deref()).unwrap_or("model");
    let label = egui::Label::new(markdown::plain(&format!("{name} ▾"), 11.5, p.fg2())).sense(Sense::click());
    let chip = ui.add(label).on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Model and effort");
    let popup = model_menu_id(s.tab);
    if chip.clicked() {
        ui.memory_mut(|m| m.toggle_popup(popup));
    }
    egui::popup_above_or_below_widget(ui, popup, &chip, egui::AboveOrBelow::Above, egui::PopupCloseBehavior::CloseOnClick, |ui| {
        ui.set_min_width(190.0);
        let efforts = chat::controls::efforts(s.agent);
        for (heading, choices) in [("Model", chat::controls::models(s.agent, s.home)), ("Effort", efforts)] {
            if choices.is_empty() {
                continue;
            }
            ui.label(egui::RichText::new(heading).size(11.0).color(p.fg3()));
            for choice in choices {
                if super::tabbar::menu_item(ui, &choice.title, "") {
                    out.push(Out::Say { text: choice.command, written: false });
                }
            }
        }
    });
}

/// One answer as a row you can click.
fn answer(ui: &mut Ui, key: &str, label: &str, selected: bool, size: f32, ground: Rgb, p: &Palette) -> bool {
    let galley = ui.fonts(|f| {
        let mut job = markdown::plain(label, size * 0.96, p.fg.color());
        job.wrap.max_width = (ui.available_width() - 44.0).max(60.0);
        f.layout_job(job)
    });
    let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), galley.size().y + 9.0), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let strength = if response.hovered() { 0.14 } else if selected { 0.10 } else { 0.05 };
    ui.painter().rect_filled(rect, 4.0, p.fg.over(ground, strength));
    ui.painter().text(rect.left_center() + Vec2::new(12.0, 0.0), egui::Align2::LEFT_CENTER, key, font(size * 0.96, true), p.warn().color());
    ui.painter().galley(rect.left_top() + Vec2::new(32.0, 4.5), galley, p.fg.color());
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_undelivered_message_comes_back() {
        let mut chat = Chat { draft: "and run the tests".into(), ..Chat::default() };
        chat.unsent.lock().unwrap().push("fix the login".into());
        chat.take_back_unsent();
        assert_eq!(chat.draft, "fix the login\n\nand run the tests");
        chat.take_back_unsent();
        assert_eq!(chat.draft, "fix the login\n\nand run the tests");
    }
}
