//! One tab's terminal: alacritty_terminal's emulator on a PTY (ConPTY on Windows) with its
//! reader thread, plus what the app watches (title, output times, exit, the shell's pid).

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::{test::TermSize, Config, Term, TermMode};
use alacritty_terminal::tty;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

pub const SCROLLBACK: usize = 10_000;

#[derive(Clone)]
pub struct Proxy {
    events: Sender<Event>,
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl EventListener for Proxy {
    fn send_event(&self, event: Event) {
        let _ = self.events.send(event);
        (self.repaint)();
    }
}

/// What a tab's shell is started with.
pub struct Spawn {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
}

/// Something the app has to act on, drained each frame.
pub enum Happening {
    Clipboard(String),
    Bell,
}

pub struct Terminal {
    pub term: Arc<FairMutex<Term<Proxy>>>,
    sender: EventLoopSender,
    events: Receiver<Event>,
    pub pid: u32,
    pub title: Option<String>,
    pub exited: bool,
    pub last_output: Option<Instant>,
    pub cols: usize,
    pub lines: usize,
    cell: (u16, u16),
}

impl Terminal {
    pub fn spawn(spawn: Spawn, id: u64, repaint: Arc<dyn Fn() + Send + Sync>) -> std::io::Result<Terminal> {
        let (cols, lines) = (100, 30);
        let options = tty::Options {
            shell: Some(tty::Shell::new(spawn.program, spawn.args)),
            working_directory: spawn.cwd,
            drain_on_exit: true,
            env: spawn.env,
            #[cfg(windows)]
            escape_args: true,
        };
        let size = WindowSize { num_lines: lines as u16, num_cols: cols as u16, cell_width: 8, cell_height: 16 };
        let pty = tty::new(&options, size, id)?;
        #[cfg(unix)]
        let pid = pty.child().id();
        #[cfg(windows)]
        let pid = pty.child_watcher().pid().map(|p| p.get()).unwrap_or(0);
        let (tx, rx) = channel();
        let proxy = Proxy { events: tx, repaint };
        let config = Config { scrolling_history: SCROLLBACK, ..Config::default() };
        let term = Arc::new(FairMutex::new(Term::new(config, &TermSize::new(cols, lines), proxy.clone())));
        let event_loop = EventLoop::new(term.clone(), proxy, pty, true, false)?;
        let sender = event_loop.channel();
        event_loop.spawn();
        Ok(Terminal { term, sender, events: rx, pid, title: None, exited: false, last_output: None, cols, lines, cell: (8, 16) })
    }

    /// Writes bytes to the program, as if typed.
    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self.sender.send(Msg::Input(bytes.into()));
    }

    /// A handle other threads can type into this tab with.
    pub fn writer(&self) -> Arc<dyn Fn(Vec<u8>) + Send + Sync> {
        let sender = self.sender.clone();
        Arc::new(move |bytes: Vec<u8>| {
            let _ = sender.send(Msg::Input(bytes.into()));
        })
    }

    /// A handle other threads can read, type into and paste into this tab with.
    pub fn link(&self) -> crate::hub::Link {
        let (reading, asking) = (self.term.clone(), self.term.clone());
        crate::hub::Link {
            write: self.writer(),
            read: Arc::new(move |lines| recent_text(&reading.lock(), lines)),
            bracketed: Arc::new(move || asking.lock().mode().contains(TermMode::BRACKETED_PASTE)),
        }
    }

    /// Typing scrolls back to the bottom and clears a selection, as other terminals do.
    pub fn type_bytes(&self, bytes: Vec<u8>) {
        {
            let mut term = self.term.lock();
            term.scroll_display(Scroll::Bottom);
            term.selection = None;
        }
        self.write(bytes);
    }

    /// Handles the emulator's events; returns what the app must act on.
    pub fn drain(&mut self) -> Vec<Happening> {
        let mut out = Vec::new();
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Wakeup => self.last_output = Some(Instant::now()),
                Event::Title(title) => self.title = Some(title),
                Event::ResetTitle => self.title = None,
                Event::PtyWrite(text) => self.write(text.into_bytes()),
                Event::ClipboardStore(_, text) => out.push(Happening::Clipboard(text)),
                Event::ColorRequest(index, format) => {
                    let color = self.term.lock().colors()[index];
                    if let Some(c) = color {
                        self.write(format(c).into_bytes());
                    }
                }
                Event::TextAreaSizeRequest(format) => {
                    let size = WindowSize { num_lines: self.lines as u16, num_cols: self.cols as u16,
                                            cell_width: self.cell.0, cell_height: self.cell.1 };
                    self.write(format(size).into_bytes());
                }
                Event::Bell => out.push(Happening::Bell),
                Event::Exit | Event::ChildExit(_) => self.exited = true,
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
        let size = WindowSize { num_lines: lines as u16, num_cols: cols as u16, cell_width: cell.0, cell_height: cell.1 };
        let _ = self.sender.send(Msg::Resize(size));
        self.term.lock().resize(TermSize::new(cols, lines));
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

    /// A viewport cell (line from the top of the screen) as a grid point.
    pub fn point(&self, line: usize, col: usize) -> Point {
        let offset = self.term.lock().grid().display_offset() as i32;
        Point::new(Line(line as i32 - offset), Column(col.min(self.cols.saturating_sub(1))))
    }

    pub fn start_selection(&self, kind: SelectionType, point: Point, side: Side) {
        self.term.lock().selection = Some(Selection::new(kind, point, side));
    }

    pub fn update_selection(&self, point: Point, side: Side) {
        if let Some(selection) = self.term.lock().selection.as_mut() {
            selection.update(point, side);
        }
    }

    pub fn clear_selection(&self) {
        self.term.lock().selection = None;
    }

    pub fn selected_text(&self) -> Option<String> {
        self.term.lock().selection_to_string().filter(|s| !s.is_empty())
    }

    /// The screen's text, one string per line, for spotting prompts.
    pub fn screen_lines(&self) -> Vec<String> {
        let term = self.term.lock();
        let grid = term.grid();
        (0..grid.screen_lines())
            .map(|l| {
                let row = &grid[Line(l as i32)];
                (0..grid.columns()).map(|c| row[Column(c)].c).collect::<String>().trim_end().to_string()
            })
            .collect()
    }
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
    use alacritty_terminal::vte::ansi::Processor;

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
