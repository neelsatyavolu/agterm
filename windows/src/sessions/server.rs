//! The helper: owns each tab's shell and keeps a terminal of its own for it, so a window can
//! connect at any time and see what was there. Its terminals also answer programs' questions
//! (where's the cursor?), with or without a window.

use super::{read_frame, read_line, snapshot, write_frame, write_line, Reply, Request, Shell, Size, EXITED, INPUT, OUTPUT, PROTOCOL, RESIZE, SIZE};
use crate::program::{self, ProgramStatus, Scanner};
use crate::term::backend::SCROLLBACK;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::term::{test::TermSize, Config, Term};
use alacritty_terminal::vte::ansi::Processor;
use interprocess::local_socket::{prelude::*, Stream};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use std::collections::HashMap;
use std::io::{BufReader, Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// A window this far behind is disconnected; it connects again and gets a snapshot instead.
const MAX_BEHIND: usize = 16 * 1024 * 1024;
/// A snapshot goes in pieces: a frame has a size limit, and a long styled scrollback can pass it.
const SNAPSHOT_PIECE: usize = 64 * 1024;
/// How long the helper stays with nothing to do.
const IDLE: Duration = Duration::from_secs(20);
/// Output still on its way when the shell ends.
const LAST_OUTPUT: Duration = Duration::from_millis(150);

/// Takes what the helper's terminal says: answers for the program, and the title.
#[derive(Clone)]
struct Listener {
    input: Sender<Vec<u8>>,
    title: Arc<Mutex<Option<String>>>,
    size: Arc<Mutex<Size>>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(text) => drop(self.input.send(text.into_bytes())),
            Event::TextAreaSizeRequest(format) => {
                let size = self.size.lock().unwrap().clone();
                let size = WindowSize { num_lines: size.lines, num_cols: size.cols, cell_width: size.width, cell_height: size.height };
                let _ = self.input.send(format(size).into_bytes());
            }
            Event::Title(title) => *self.title.lock().unwrap() = Some(title),
            Event::ResetTitle => *self.title.lock().unwrap() = None,
            _ => {}
        }
    }
}

/// A tag and its data.
type Frame = (u8, Vec<u8>);

struct Window {
    frames: Sender<Frame>,
    behind: Arc<AtomicUsize>,
    /// How far behind it may fall: a long scrollback at the start doesn't count against it.
    most: usize,
    viewer: String,
}

struct Screen {
    term: Term<Listener>,
    parser: Processor,
    /// The end of the output so far, when it's half a sequence.
    unfinished: Vec<u8>,
    windows: Vec<Window>,
    /// What the program says it's doing (OSC 7501), for a window that connects later.
    reports: Scanner,
    program: ProgramStatus,
}

struct Session {
    pid: u32,
    input: Sender<Vec<u8>>,
    screen: Mutex<Screen>,
    /// PC first, then the Macs that typed since, most recent last.
    grids: Mutex<Vec<(String, Size)>>,
    title: Arc<Mutex<Option<String>>>,
    size: Arc<Mutex<Size>>,
    /// Gone once the shell has ended; dropping it closes the Windows console.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

fn pty_size(size: &Size) -> PtySize {
    PtySize { rows: size.lines, cols: size.cols, pixel_width: size.width.saturating_mul(size.cols), pixel_height: size.height.saturating_mul(size.lines) }
}

impl Session {
    fn start(shell: &Shell, size: Size, ended: impl FnOnce() + Send + 'static) -> Result<Arc<Session>, String> {
        let pair = native_pty_system().openpty(pty_size(&size)).map_err(|e| e.to_string())?;
        let mut command = CommandBuilder::new(&shell.program);
        command.args(&shell.args);
        command.env_clear();
        shell.env.iter().for_each(|(k, v)| command.env(k, v));
        if let Some(cwd) = &shell.cwd {
            command.cwd(cwd);
        }
        let mut child = pair.slave.spawn_command(command).map_err(|e| format!("{e:#}"))?;
        drop(pair.slave);
        let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
        let (input, typed) = channel();
        let (title, size) = (Arc::new(Mutex::new(None)), Arc::new(Mutex::new(size)));
        let listener = Listener { input: input.clone(), title: title.clone(), size: size.clone() };
        let grid = { let s = size.lock().unwrap(); TermSize::new(s.cols as usize, s.lines as usize) };
        let term = Term::new(Config { scrolling_history: SCROLLBACK, ..Config::default() }, &grid, listener);
        let initial = size.lock().unwrap().clone();
        let session = Arc::new(Session {
            pid: child.process_id().unwrap_or(0),
            input,
            screen: Mutex::new(Screen { term, parser: Processor::new(), unfinished: Vec::new(), windows: Vec::new(), reports: Scanner::default(), program: ProgramStatus::default() }),
            title,
            grids: Mutex::new(vec![(String::new(), initial)]),
            size,
            master: Mutex::new(Some(pair.master)),
            killer: Mutex::new(child.clone_killer()),
        });
        std::thread::spawn(move || type_into(writer, typed));
        let reading = session.clone();
        std::thread::spawn(move || reading.read(reader));
        let waiting = session.clone();
        std::thread::spawn(move || {
            let _ = child.wait();
            std::thread::sleep(LAST_OUTPUT);
            // Taken out first: closing the console waits for its last output to be read.
            let master = waiting.master.lock().unwrap().take();
            drop(master);
            ended();
            waiting.screen.lock().unwrap().windows.drain(..).for_each(|w| drop(w.frames.send((EXITED, Vec::new()))));
        });
        Ok(session)
    }

    fn read(&self, mut reader: Box<dyn Read + Send>) {
        let mut buffer = vec![0; 64 * 1024];
        while let Ok(n @ 1..) = reader.read(&mut buffer) {
            let bytes = &buffer[..n];
            let mut screen = self.screen.lock().unwrap();
            let Screen { term, parser, unfinished, windows, reports, program } = &mut *screen;
            parser.advance(term, bytes);
            reports.feed(bytes, |body| {
                if program::is_query(body) {
                    let _ = self.input.send(program::QUERY_REPLY.into());
                } else {
                    program.apply(body, Instant::now());
                }
            });
            unfinished.extend(bytes);
            unfinished.drain(..unfinished.len() - snapshot::unfinished(unfinished));
            windows.retain(|w| w.behind.fetch_add(n, Ordering::Relaxed) < w.most && w.frames.send((OUTPUT, bytes.to_vec())).is_ok());
        }
    }

    /// A new window: what's on the screen now, then everything after it.
    fn watch(&self, viewer: String) -> (Receiver<Frame>, Arc<AtomicUsize>, Size) {
        let (frames, receiver) = channel();
        let behind = Arc::new(AtomicUsize::new(0));
        let mut screen = self.screen.lock().unwrap();
        let Screen { term, parser, unfinished, windows, program, .. } = &mut *screen;
        // Output held back until a program finishes drawing belongs in the snapshot.
        parser.stop_sync(term);
        let mut first = snapshot::draw(term, self.title.lock().unwrap().as_deref());
        first.extend(program.replay());
        first.extend(unfinished.iter());
        behind.fetch_add(first.len(), Ordering::Relaxed);
        first.chunks(SNAPSHOT_PIECE).for_each(|piece| drop(frames.send((OUTPUT, piece.to_vec()))));
        windows.push(Window { frames, behind: behind.clone(), most: MAX_BEHIND + first.len(), viewer });
        (receiver, behind, self.size.lock().unwrap().clone())
    }

    fn resize(&self, viewer: &str, size: Size) {
        if size.cols < 2 || size.lines < 1 {
            return;
        }
        let mut grids = self.grids.lock().unwrap();
        if viewer.is_empty() {
            grids.clear();
        } else {
            grids.retain(|(id, _)| id != viewer);
        }
        grids.push((viewer.into(), size.clone()));
        self.apply_size(size);
    }

    fn forget_viewer(&self, viewer: &str) {
        if !viewer.is_empty() {
            let mut grids = self.grids.lock().unwrap();
            grids.retain(|(id, _)| id != viewer);
            self.apply_size(grids.last().unwrap().1.clone());
        }
    }

    fn apply_size(&self, size: Size) {
        // Serialize competing windows. Queue the new dimensions before ConPTY redraws,
        // but let output drain while resize itself is blocking.
        let master = self.master.lock().unwrap();
        if *self.size.lock().unwrap() == size {
            return;
        }
        {
            let mut screen = self.screen.lock().unwrap();
            screen.term.resize(TermSize::new(size.cols as usize, size.lines as usize));
            let told = serde_json::to_vec(&size).unwrap_or_default();
            *self.size.lock().unwrap() = size.clone();
            for window in &screen.windows {
                window.behind.fetch_add(told.len(), Ordering::Relaxed);
                let _ = window.frames.send((SIZE, told.clone()));
            }
        }
        if let Some(master) = master.as_ref() {
            let _ = master.resize(pty_size(&size));
        }
    }
}

/// On its own thread: a program that isn't reading must not hold up its output.
fn type_into(mut writer: Box<dyn Write + Send>, typed: Receiver<Vec<u8>>) {
    while let Ok(bytes) = typed.recv() {
        if writer.write_all(&bytes).and_then(|()| writer.flush()).is_err() {
            return;
        }
    }
}

pub struct Server {
    sessions: Mutex<HashMap<String, Arc<Session>>>,
    connections: AtomicUsize,
    last_used: Mutex<Instant>,
}

impl Server {
    /// Listens on `name`; fails when another helper has it.
    pub fn start(name: &str) -> std::io::Result<Arc<Server>> {
        #[cfg(unix)]
        {
            if let Some(dir) = std::path::Path::new(name).parent() {
                std::fs::create_dir_all(dir)?;
            }
            if Stream::connect(name.to_fs_name::<interprocess::local_socket::GenericFilePath>()?).is_ok() {
                return Err(std::io::ErrorKind::AddrInUse.into());
            }
        }
        let listener = crate::pipe::listen(name)?;
        let server = Arc::new(Server { sessions: Mutex::default(), connections: AtomicUsize::new(0), last_used: Mutex::new(Instant::now()) });
        let accepting = server.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let server = accepting.clone();
                std::thread::spawn(move || {
                    server.connections.fetch_add(1, Ordering::SeqCst);
                    let _ = server.answer(stream);
                    *server.last_used.lock().unwrap() = Instant::now();
                    server.connections.fetch_sub(1, Ordering::SeqCst);
                });
            }
        });
        Ok(server)
    }

    /// Returns once no shell is running and no window has been connected for a while.
    pub fn wait_until_idle(&self) {
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if !self.sessions.lock().unwrap().is_empty() || self.connections.load(Ordering::SeqCst) > 0 {
                *self.last_used.lock().unwrap() = Instant::now();
            } else if self.last_used.lock().unwrap().elapsed() > IDLE {
                return;
            }
        }
    }

    fn answer(self: &Arc<Self>, stream: Stream) -> std::io::Result<()> {
        let mut reader = BufReader::new(stream);
        let request: Request = read_line(&mut reader)?;
        let found = self.sessions.lock().unwrap().get(&request.id).cloned();
        let ok = Reply { protocol: PROTOCOL, ..Reply::default() };
        let failed = |error: &str| Reply { error: Some(error.into()), protocol: PROTOCOL, ..Reply::default() };
        match (request.op.as_str(), found) {
            ("list", _) => {
                let sessions = self.sessions.lock().unwrap().keys().cloned().collect();
                write_line(reader.get_mut(), &Reply { sessions, ..ok })
            }
            ("open", _) => {
                let reply = self.open(request).unwrap_or_else(|e| failed(&e));
                write_line(reader.get_mut(), &reply)
            }
            ("end", Some(session)) => {
                let _ = session.killer.lock().unwrap().kill();
                crate::procs::kill_tree(session.pid);
                write_line(reader.get_mut(), &ok)
            }
            ("output", Some(session)) => {
                let (frames, behind, size) = session.watch(request.viewer);
                write_line(reader.get_mut(), &Reply { size, pid: session.pid, ..ok })?;
                while let Ok((tag, data)) = frames.recv() {
                    write_frame(reader.get_mut(), tag, &data)?;
                    behind.fetch_sub(data.len(), Ordering::Relaxed);
                }
                Ok(())
            }
            // Its connection ends once its frames have no sender.
            ("leave", Some(session)) => {
                session.screen.lock().unwrap().windows.retain(|w| w.viewer.is_empty() || w.viewer != request.viewer);
                write_line(reader.get_mut(), &ok)
            }
            ("input", Some(session)) => {
                write_line(reader.get_mut(), &Reply { restores_grid: true, ..ok })?;
                while let Ok(frame) = read_frame(&mut reader) {
                    match frame {
                        (INPUT, bytes) => drop(session.input.send(bytes)),
                        (RESIZE, size) => serde_json::from_slice(&size).map(|size| session.resize(&request.viewer, size)).unwrap_or(()),
                        _ => {}
                    }
                }
                session.forget_viewer(&request.viewer);
                Ok(())
            }
            ("end" | "output" | "input" | "leave", None) => write_line(reader.get_mut(), &failed("That tab isn't running.")),
            (op, _) => write_line(reader.get_mut(), &failed(&format!("This agterm helper doesn't know {op}."))),
        }
    }

    fn open(self: &Arc<Self>, request: Request) -> Result<Reply, String> {
        let mut sessions = self.sessions.lock().unwrap();
        if let Some(session) = sessions.get(&request.id) {
            return Ok(Reply { protocol: PROTOCOL, pid: session.pid, existing: true, ..Reply::default() });
        }
        let shell = request.shell.ok_or("No shell to start.")?;
        let (server, id) = (self.clone(), request.id.clone());
        let session = Session::start(&shell, request.size, move || drop(server.sessions.lock().unwrap().remove(&id)))?;
        let pid = session.pid;
        sessions.insert(request.id, session);
        Ok(Reply { protocol: PROTOCOL, pid, ..Reply::default() })
    }
}
