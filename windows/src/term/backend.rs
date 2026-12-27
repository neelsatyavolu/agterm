//! One tab's terminal: alacritty_terminal's emulator fed by the tab's shell in the sessions
//! helper, plus what the app watches (title, output times, exit, the shell's pid).

use alacritty_terminal::event::{Event, EventListener};
use crate::program::{self, ProgramStatus, Scanner};
use crate::sessions::client::{self, FromShell, Link};
use crate::sessions::{Shell, Size};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{test::TermSize, Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor, StdSyncHandler};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const SCROLLBACK: usize = 10_000;

#[derive(Clone)]
pub struct Proxy {
    events: Sender<Event>,
    repaint: Arc<dyn Fn() + Send + Sync>,
    seen: Arc<Seen>,
}

/// What the thread that draws the output shares with the window.
struct Seen {
    /// A tab that isn't on screen doesn't redraw the window with each of its spinner's steps: the
    /// window looks at every tab twice a second anyway.
    on_screen: AtomicBool,
    last_output: Mutex<Option<Instant>>,
}

impl Proxy {
    fn new(events: Sender<Event>, repaint: Arc<dyn Fn() + Send + Sync>) -> Proxy {
        Proxy { events, repaint, seen: Arc::new(Seen { on_screen: AtomicBool::new(true), last_output: Mutex::default() }) }
    }

    fn output(&self) {
        *self.seen.last_output.lock().unwrap() = Some(Instant::now());
        self.redraw();
    }

    fn redraw(&self) {
        if self.seen.on_screen.load(Ordering::Relaxed) {
            (self.repaint)();
        }
    }
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let urgent = matches!(event, Event::Exit | Event::Bell | Event::ClipboardStore(..));
        let _ = self.events.send(event);
        if urgent {
            (self.repaint)();
        } else {
            self.redraw();
        }
    }
}

/// Something the app has to act on, drained each frame.
pub enum Happening {
    Clipboard(String),
    Bell,
}

/// The size this window wants a tab to have, and the one another window (a paired Mac) gave it.
#[derive(Default)]
struct Fit {
    own: Size,
    taken: Option<Size>,
    pending: std::collections::VecDeque<Size>,
}

impl Fit {
    /// Switch immediately on the first local keystroke. Further keys can arrive
    /// before the helper echoes the resize and shouldn't request it again.
    fn take_back(&mut self, term: &FairMutex<Term<Proxy>>) -> Option<Size> {
        self.taken.take()?;
        self.request(term)
    }

    fn request(&mut self, term: &FairMutex<Term<Proxy>>) -> Option<Size> {
        if self.taken.is_some() {
            return None;
        }
        // Older helpers never echo sizes.
        if self.pending.len() == 64 {
            self.pending.pop_front();
        }
        self.pending.push_back(self.own.clone());
        term.lock().resize(TermSize::new(self.own.cols as usize, self.own.lines as usize));
        Some(self.own.clone())
    }

    /// A local drag can be several sizes ahead of the helper. Its echoes must
    /// not hand control to another window. A snapshot needs its exact grid,
    /// even mid-drag when a newer request is still on its way to the helper.
    fn changed(&mut self, term: &FairMutex<Term<Proxy>>, size: Size, snapshot: bool) -> bool {
        let echo = self.pending.iter().position(|pending| pending == &size);
        if let Some(index) = echo {
            self.pending.drain(..=index);
            if !snapshot && !self.pending.is_empty() && self.taken.is_none() {
                return false;
            }
        } else if snapshot {
            self.pending.clear();
        }
        let mine = (size.cols, size.lines) == (self.own.cols, self.own.lines) || (echo.is_some() && self.taken.is_none());
        let grid = TermSize::new(size.cols as usize, size.lines as usize);
        self.taken = (!mine).then_some(size);
        let mut term = term.lock();
        if term.columns() == grid.columns() && term.screen_lines() == grid.screen_lines() {
            return false;
        }
        term.resize(grid);
        true
    }
}

pub struct Terminal {
    fit: Arc<Mutex<Fit>>,
    pub term: Arc<FairMutex<Term<Proxy>>>,
    link: Link,
    events: Receiver<Event>,
    pub pid: u32,
    /// The shell was already running: this window came back to it.
    pub resumed: bool,
    pub title: Option<String>,
    /// What the program says it's doing (OSC 7501).
    pub program: Arc<Mutex<ProgramStatus>>,
    pub exited: bool,
    seen: Arc<Seen>,
    pub last_output: Option<Instant>,
    /// When you (or a peer's message) last typed into it, and when it was last resized: output
    /// right after either is an echo or a redraw, not work.
    pub last_input: Arc<Mutex<Option<Instant>>>,
    /// While set, your keys wait here instead of reaching the program: another agent's message is
    /// being typed (`Hub::deliver`).
    held: Arc<Mutex<Option<Vec<u8>>>>,
    pub last_resize: Option<Instant>,
    pub cols: usize,
    pub lines: usize,
    cell: (u16, u16),
}

impl Terminal {
    pub fn open(id: &str, shell: Shell, repaint: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Terminal> {
        let first = Size { cols: 100, lines: 30, width: 8, height: 16 };
        let (link, from_shell) = Link::open(client::helper()?, id, shell, first)?;
        let (cols, lines, cell) = (link.size.cols as usize, link.size.lines as usize, (link.size.width, link.size.height));
        let (tx, rx) = channel();
        let proxy = Proxy::new(tx, repaint);
        let seen = proxy.seen.clone();
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &TermSize::new(cols, lines), proxy.clone())));
        let shown = term.clone();
        let program = Arc::new(Mutex::new(ProgramStatus::default()));
        let said = program.clone();
        let fit = Arc::new(Mutex::new(Fit { own: link.size.clone(), ..Fit::default() }));
        let fitted = fit.clone();
        std::thread::spawn(move || show_output(&shown, &proxy, &from_shell, &said, &fitted));
        Ok(Terminal { fit, term, pid: link.pid, resumed: link.existing, link, events: rx, title: None, program, exited: false, seen, last_output: None, last_input: Arc::default(), held: Arc::default(), last_resize: None, cols, lines, cell })
    }

    /// Writes bytes to the program, as if typed.
    pub fn write(&self, bytes: Vec<u8>) {
        self.link.writer()(bytes);
    }

    /// When Return was last pressed in it, in seconds since the epoch.
    pub fn returns(&self) -> Vec<u64> {
        self.link.returns.lock().unwrap().clone()
    }

    /// A handle other threads can type into this tab with.
    pub fn writer(&self) -> Arc<dyn Fn(Vec<u8>) + Send + Sync> {
        let writer = Mutex::new(self.link.writer());
        Arc::new(move |bytes: Vec<u8>| writer.lock().unwrap()(bytes))
    }

    /// Ends the shell. Dropping the terminal only disconnects from it.
    pub fn end(&self) {
        self.link.end();
    }

    /// A handle other threads can read, type into and paste into this tab with.
    pub fn link(&self) -> crate::hub::Link {
        let (reading, pasting, asking, seeing) = (self.term.clone(), self.term.clone(), self.term.clone(), self.term.clone());
        let (held, releasing, writer) = (self.held.clone(), self.held.clone(), self.writer());
        crate::hub::Link {
            write: self.writer(),
            read: Arc::new(move |lines| recent_text(&reading.lock(), lines)),
            bracketed: Arc::new(move || pasting.lock().mode().contains(TermMode::BRACKETED_PASTE)),
            asking: Arc::new(move || crate::prompt::is_visible(&screen_lines(&asking.lock()))),
            screen: Arc::new(move || live_screen(&seeing.lock())),
            hold: Arc::new(move || {
                held.lock().unwrap().get_or_insert_default();
            }),
            release: Arc::new(move |discard| {
                // Under the lock, so nothing typed now overtakes what waited.
                let mut held = releasing.lock().unwrap();
                let bytes = held.take().unwrap_or_default();
                if !discard && !bytes.is_empty() {
                    writer(bytes);
                }
            }),
        }
    }

    /// Typing scrolls back to the bottom and clears a selection, as other terminals do.
    pub fn type_bytes(&self, bytes: Vec<u8>) {
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        *self.last_input.lock().unwrap() = Some(Instant::now());
        if let Some(size) = self.fit.lock().unwrap().take_back(&self.term) {
            self.link.resize(size);
        }
        let mut held = self.held.lock().unwrap();
        match held.as_mut() {
            Some(waiting) => waiting.extend(bytes),
            None => self.write(bytes),
        }
    }

    /// Whether the window shows this tab, and so redraws as soon as it prints something.
    pub fn set_on_screen(&self, on: bool) {
        self.seen.on_screen.store(on, Ordering::Relaxed);
    }

    /// Handles the emulator's events; returns what the app must act on.
    pub fn drain(&mut self) -> Vec<Happening> {
        let mut out = Vec::new();
        self.last_output = *self.seen.last_output.lock().unwrap();
        while let Ok(event) = self.events.try_recv() {
            // The helper's own terminal answers what programs ask, so this one doesn't.
            match event {
                Event::Title(title) => self.title = Some(title),
                Event::ResetTitle => self.title = None,
                Event::Bell => out.push(Happening::Bell),
                Event::Exit => self.exited = true,
                _ => {}
            }
        }
        out
    }

    /// Fits the grid to `cols` × `lines` cells of `cell` pixels.
    pub fn resize(&mut self, cols: usize, lines: usize, cell: (u16, u16)) -> bool {
        let (cols, lines) = (cols.max(2), lines.max(1));
        if cols == self.cols && lines == self.lines && cell == self.cell {
            return false;
        }
        self.cols = cols;
        self.lines = lines;
        self.cell = cell;
        self.last_resize = Some(Instant::now());
        let mut fit = self.fit.lock().unwrap();
        fit.own = Size { cols: cols as u16, lines: lines as u16, width: cell.0, height: cell.1 };
        // Shown at another computer's size until you type here.
        if let Some(size) = fit.request(&self.term) {
            self.link.resize(size);
        }
        true
    }

    pub fn mode(&self) -> TermMode {
        *self.term.lock().mode()
    }

    pub fn scroll(&self, lines: i32) {
        let mut term = self.term.lock();
        if term.mode().contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            // Full-screen programs get arrow keys instead, as in other terminals.
            let key = if lines > 0 { b"\x1bOA" } else { b"\x1bOB" };
            drop(term);
            self.write(key.repeat(lines.unsigned_abs() as usize));
            return;
        }
        term.scroll_display(Scroll::Delta(lines));
    }

    pub fn scroll_view(&self, to: Scroll) {
        self.term.lock().scroll_display(to);
    }

    /// The web address under a viewport cell.
    pub fn link_at(&self, line: usize, col: usize) -> Option<String> {
        let term = self.term.lock();
        let point = viewport_point(&term, line, col);
        if let Some(link) = term.grid()[point].hyperlink() {
            return Some(link.uri().to_string());
        }
        let (start, end) = (term.line_search_left(point), term.line_search_right(point));
        let (mut text, mut at) = (String::new(), 0);
        for cell in term.grid().iter_from(Point::new(start.line, start.column)) {
            if cell.point == point {
                at = text.len();
            }
            text.push(cell.c);
            if cell.point >= end {
                break;
            }
        }
        // iter_from starts after its point, so the first cell is read on its own.
        let first = term.grid()[start].c;
        url_around(&format!("{first}{text}"), if point == start { 0 } else { at + first.len_utf8() })
    }

    pub fn start_selection(&self, kind: SelectionType, line: usize, col: usize, side: Side) {
        let mut term = self.term.lock();
        term.selection = Some(Selection::new(kind, viewport_point(&term, line, col), side));
    }

    pub fn update_selection(&self, line: usize, col: usize, side: Side) {
        let mut term = self.term.lock();
        let point = viewport_point(&term, line, col);
        if let Some(selection) = term.selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    /// The cursor's line up to the cursor; None in a full-screen program or while scrolled back.
    pub fn before_cursor(&self) -> Option<String> {
        let term = self.term.lock();
        let grid = term.grid();
        if term.mode().contains(TermMode::ALT_SCREEN) || grid.display_offset() != 0 {
            return None;
        }
        let row = &grid[grid.cursor.point.line];
        Some((0..grid.cursor.point.column.0).map(|c| &row[Column(c)]).filter(|c| !c.flags.contains(Flags::WIDE_CHAR_SPACER)).map(|c| c.c).collect())
    }

    /// The screen's text, one string per line, for spotting prompts.
    pub fn screen_lines(&self) -> Vec<String> {
        screen_lines(&self.term.lock())
    }
}

/// A paired window can resize the grid between painting and hit testing.
fn viewport_point(term: &Term<Proxy>, line: usize, col: usize) -> Point {
    let grid = term.grid();
    let line = line.min(grid.screen_lines() - 1) as i32 - grid.display_offset() as i32;
    Point::new(Line(line), Column(col.min(grid.columns() - 1)))
}

fn screen_lines(term: &Term<Proxy>) -> Vec<String> {
    let grid = term.grid();
    (0..grid.screen_lines())
        .map(|l| {
            let row = &grid[Line(l as i32)];
            (0..grid.columns()).map(|c| row[Column(c)].c).collect::<String>().trim_end().to_string()
        })
        .collect()
}

/// The live screen, wherever you've scrolled to, for `draft`.
fn live_screen(term: &Term<Proxy>) -> crate::draft::Screen {
    let grid = term.grid();
    // Placeholder text is dim, or grey in Antigravity.
    let cell = |l: usize, c: usize| {
        let cell = &grid[Line(l as i32)][Column(c)];
        (cell.c, cell.flags.contains(Flags::DIM) || matches!(cell.fg, Color::Named(NamedColor::BrightBlack) | Color::Indexed(8)))
    };
    let rows = (0..grid.screen_lines()).map(|l| (0..grid.columns()).map(|c| cell(l, c)).collect()).collect();
    crate::draft::Screen { rows, x: grid.cursor.point.column.0, y: grid.cursor.point.line.0.max(0) as usize }
}

/// Draws the shell's output into the terminal until it ends.
fn show_output(term: &FairMutex<Term<Proxy>>, proxy: &Proxy, from_shell: &Receiver<FromShell>, program: &Mutex<ProgramStatus>, fit: &Mutex<Fit>) {
    let mut reports = Scanner::default();
    let mut parser: Processor<StdSyncHandler> = Processor::new();
    loop {
        // Programs can hold their output back while they draw; not past the parser's deadline.
        let deadline = parser.sync_timeout().sync_timeout();
        match client::next(from_shell, deadline) {
            Ok(Some(FromShell::Output(bytes))) => {
                parser.advance(&mut *term.lock(), &bytes);
                // The helper answers whether agterm supports them.
                reports.feed(&bytes, |body| {
                    if !program::is_query(body) {
                        program.lock().unwrap().apply(body, Instant::now());
                    }
                });
            }
            Ok(Some(FromShell::Size(size))) => {
                if !fit.lock().unwrap().changed(term, size, false) {
                    continue;
                }
            }
            Ok(Some(FromShell::SnapshotSize(size))) => {
                fit.lock().unwrap().changed(term, size, true);
            }
            Ok(None) => parser.stop_sync(&mut *term.lock()),
            Ok(Some(FromShell::Exited)) | Err(_) => return proxy.send_event(Event::Exit),
        }
        proxy.output();
    }
}

/// The http(s) address in `text` that covers byte `at`, without punctuation that ends a sentence.
fn url_around(text: &str, at: usize) -> Option<String> {
    let starts = text.match_indices("http://").chain(text.match_indices("https://")).map(|(i, _)| i);
    starts.filter(|s| *s <= at).max().and_then(|start| {
        let rest = &text[start..];
        let end = rest.find(|c: char| c.is_whitespace() || c == '\0' || "\"'<>`│".contains(c)).unwrap_or(rest.len());
        let url = rest[..end].trim_end_matches(['.', ',', ';', ':', ')', ']', '!', '?']);
        (at < start + url.len()).then(|| url.to_string())
    })
}

/// The last `count` lines with text, scrollback included, blank lines after them left out.
pub fn recent_text<T>(term: &Term<T>, count: usize) -> String {
    let grid = term.grid();
    let row = |line: i32| {
        let row = &grid[Line(line)];
        let cells = (0..grid.columns()).map(|c| &row[Column(c)]).filter(|c| !c.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER));
        cells.map(|c| if c.c == '\0' { ' ' } else { c.c }).collect::<String>().trim_end().to_string()
    };
    let top = -(grid.history_size() as i32);
    let mut lines = Vec::new();
    for line in (top..grid.screen_lines() as i32).rev() {
        let text = row(line);
        if !(lines.is_empty() && text.is_empty()) {
            lines.push(text);
        }
        if lines.len() == count {
            break;
        }
    }
    lines.reverse();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;

    #[test]
    fn a_hidden_tab_redraws_the_window_only_for_what_cant_wait() {
        let (events, received) = channel();
        let redraws = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = redraws.clone();
        let proxy = Proxy::new(events, Arc::new(move || _ = count.fetch_add(1, Ordering::Relaxed)));
        proxy.output();
        assert_eq!(redraws.load(Ordering::Relaxed), 1);
        proxy.seen.on_screen.store(false, Ordering::Relaxed);
        *proxy.seen.last_output.lock().unwrap() = None;
        proxy.output();
        proxy.send_event(Event::Title("⠋ Fix login".into()));
        assert_eq!(redraws.load(Ordering::Relaxed), 1);
        assert!(proxy.seen.last_output.lock().unwrap().is_some());
        proxy.send_event(Event::Exit);
        assert_eq!(redraws.load(Ordering::Relaxed), 2);
        assert_eq!(received.try_iter().count(), 2);
    }

    #[test]
    fn local_typing_reclaims_the_grid_once_before_the_resize_echo() {
        let proxy = Proxy::new(channel().0, Arc::new(|| {}));
        let term = FairMutex::new(Term::new(Config::default(), &TermSize::new(160, 50), proxy));
        let own = Size { cols: 80, lines: 24, width: 8, height: 16 };
        let mut fit = Fit { own: own.clone(), taken: Some(Size { cols: 160, lines: 50, ..own.clone() }), ..Fit::default() };
        assert_eq!(viewport_point(&term.lock(), 49, 159), Point::new(Line(49), Column(159)));
        assert_eq!(fit.take_back(&term), Some(own));
        assert_eq!(fit.take_back(&term), None);
        assert_eq!(viewport_point(&term.lock(), 49, 159), Point::new(Line(23), Column(79)));
    }

    #[test]
    fn delayed_echoes_do_not_interrupt_a_window_drag() {
        let proxy = Proxy::new(channel().0, Arc::new(|| {}));
        let term = FairMutex::new(Term::new(Config::default(), &TermSize::new(80, 24), proxy));
        let mut fit = Fit { own: Size { cols: 90, lines: 24, width: 8, height: 16 }, ..Fit::default() };
        let first = fit.request(&term).unwrap();
        fit.own.cols = 100;
        let second = fit.request(&term).unwrap();
        assert!(!fit.changed(&term, first.clone(), false));
        fit.own.cols = 110;
        let third = fit.request(&term).unwrap();
        assert!(!fit.changed(&term, second, false));
        assert_eq!(term.lock().columns(), 110);
        assert!(fit.changed(&term, first, true), "a snapshot is authoritative");
        assert_eq!(term.lock().columns(), 90);
        assert!(fit.pending.is_empty());
        assert!(fit.request(&term).is_none());
        assert!(fit.changed(&term, third, false));
        assert!(fit.taken.is_none());
    }

    #[test]
    fn reconnect_during_a_drag_draws_the_snapshot_then_the_latest_grid() {
        let proxy = Proxy::new(channel().0, Arc::new(|| {}));
        let term = FairMutex::new(Term::new(Config::default(), &TermSize::new(80, 24), proxy));
        let mut fit = Fit { own: Size { cols: 90, lines: 24, width: 8, height: 16 }, ..Fit::default() };
        let first = fit.request(&term).unwrap();
        fit.own.cols = 100;
        let second = fit.request(&term).unwrap();
        assert!(fit.changed(&term, first, true));
        assert_eq!(term.lock().columns(), 90);
        assert!(fit.taken.is_none());
        assert!(fit.changed(&term, second, false));
        assert_eq!(term.lock().columns(), 100);
        fit.own.cols = 110;
        assert!(fit.request(&term).is_some());
    }

    #[test]
    fn finds_the_address_under_the_mouse() {
        let text = "see https://agterm.dev/x?a=1, or (http://localhost:3000).";
        assert_eq!(url_around(text, 10).as_deref(), Some("https://agterm.dev/x?a=1"));
        assert_eq!(url_around(text, 40).as_deref(), Some("http://localhost:3000"));
        assert_eq!(url_around(text, 0), None);
        assert_eq!(url_around(text, 30), None);
    }

    #[test]
    fn recent_text_reads_scrollback_and_skips_the_empty_bottom() {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 5), VoidListener);
        let mut parser: Processor = Processor::new();
        parser.advance(&mut term, b"one\r\ntwo\r\n");
        assert_eq!(recent_text(&term, 1), "two");
        parser.advance(&mut term, (3..12).map(|i| format!("line {i}\r\n")).collect::<String>().as_bytes());
        assert_eq!(recent_text(&term, 3), "line 9\nline 10\nline 11");
        assert!(recent_text(&term, 100).starts_with("one\ntwo\nline 3"));
    }
}
