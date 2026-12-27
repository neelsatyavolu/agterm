//! The window's side: finds or starts the helper, and follows one tab's shell.

use super::{connect, read_frame, server::Server, write_frame, Reply, Request, Shell, Size, EXITED, SIZE, INPUT, OUTPUT, RESIZE};
use crate::paths;
use std::sync::mpsc::{channel, sync_channel, Receiver, RecvError, RecvTimeoutError, Sender, SyncSender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const START_TIMEOUT: Duration = Duration::from_secs(6);
/// Pieces of output (64 KB at most) waiting to be drawn; past that the helper holds the rest.
const MAX_WAITING: usize = 64;

/// The socket of the helper this agterm uses.
static HELPER: OnceLock<String> = OnceLock::new();

fn is_there(name: &str) -> bool {
    connect(name, &Request { op: "list".into(), ..Request::default() }).is_ok()
}

fn start_helper() -> std::io::Result<()> {
    let mut command = std::process::Command::new(std::env::current_exe()?);
    command.arg(super::ARGUMENT).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Its own group, without a console: closing agterm or a terminal it was started from leaves it alone.
        const DETACHED_PROCESS: u32 = 0x0000_0008;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map(drop)
}

/// The running helper's socket, starting one if needed. When it can't start, the shells run in
/// agterm itself, on a socket of their own: tabs work, and end with the window.
pub fn helper() -> std::io::Result<String> {
    if let Some(name) = HELPER.get().filter(|name| is_there(name)) {
        return Ok(name.clone());
    }
    let name = paths::sessions_socket();
    if !is_there(&name) {
        let deadline = Instant::now() + START_TIMEOUT;
        let started = start_helper();
        while started.is_ok() && !is_there(&name) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(30));
        }
        if !is_there(&name) {
            let own = format!("{name}-{}", std::process::id());
            Server::start(&own)?;
            return Ok(HELPER.get_or_init(|| own).clone());
        }
    }
    let _ = HELPER.set(name.clone());
    Ok(name)
}

/// The tabs whose shells are running.
pub fn running() -> Vec<String> {
    let name = HELPER.get().cloned().unwrap_or_else(paths::sessions_socket);
    connect(&name, &Request { op: "list".into(), ..Request::default() }).map(|(_, reply)| reply.sessions).unwrap_or_default()
}

/// What the terminal gets from its shell.
pub enum FromShell {
    Output(Vec<u8>),
    /// The size the shell has now.
    Size(Size),
    /// Output reconnected. Its snapshot is drawn at this size.
    SnapshotSize(Size),
    Exited,
}

enum ToShell {
    Input(Vec<u8>),
    Resize(Size),
}

/// One tab's shell in the helper.
pub struct Link {
    helper: String,
    id: String,
    pub pid: u32,
    /// It was already running when this window connected.
    pub existing: bool,
    pub size: Size,
    to_shell: Sender<ToShell>,
    /// When Return last went to the shell, in seconds since the epoch, oldest first.
    pub returns: Arc<Mutex<Vec<u64>>>,
}

impl Link {
    pub fn open(helper: String, id: &str, shell: Shell, size: Size) -> std::io::Result<(Link, Receiver<FromShell>)> {
        let request = |op: &str| Request { op: op.into(), id: id.into(), ..Request::default() };
        let (_, opened) = connect(&helper, &Request { shell: Some(shell), size, ..request("open") })?;
        let (output, Reply { size, .. }) = connect(&helper, &request("output"))?;
        let (input, _) = connect(&helper, &request("input"))?;
        let (from_shell, received) = sync_channel(MAX_WAITING);
        let (to_shell, typed) = channel();
        let (socket, again) = (helper.clone(), request("output"));
        std::thread::spawn(move || follow(output, &socket, &again, &from_shell));
        std::thread::spawn(move || {
            let mut stream = input.into_inner();
            while let Ok(message) = typed.recv() {
                let sent = match message {
                    ToShell::Input(bytes) => write_frame(&mut stream, INPUT, &bytes),
                    ToShell::Resize(size) => write_frame(&mut stream, RESIZE, &serde_json::to_vec(&size).unwrap_or_default()),
                };
                if sent.is_err() {
                    return;
                }
            }
        });
        Ok((Link { helper, id: id.into(), pid: opened.pid, existing: opened.existing, size, to_shell, returns: Arc::default() }, received))
    }

    pub fn resize(&self, size: Size) {
        let _ = self.to_shell.send(ToShell::Resize(size));
    }

    pub fn writer(&self) -> impl Fn(Vec<u8>) + Clone + Send + 'static {
        let (to_shell, returns) = (self.to_shell.clone(), self.returns.clone());
        move |bytes: Vec<u8>| {
            if bytes.contains(&b'\r') {
                let mut returns = returns.lock().unwrap();
                let extra = returns.len().saturating_sub(63);
                returns.drain(..extra);
                returns.push(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()));
            }
            drop(to_shell.send(ToShell::Input(bytes)))
        }
    }

    /// Ends the shell and what runs in it, off the UI thread.
    pub fn end(&self) {
        let (helper, id) = (self.helper.clone(), self.id.clone());
        std::thread::spawn(move || connect(&helper, &Request { op: "end".into(), id, ..Request::default() }).is_ok());
    }
}

/// Ends the shells of `ids`, waiting for each: agterm is about to quit.
pub fn end_all(ids: &[String]) {
    let Some(helper) = HELPER.get() else { return };
    for id in ids {
        let _ = connect(helper, &Request { op: "end".into(), id: id.clone(), ..Request::default() });
    }
}

/// Passes the shell's output on. A window that fell too far behind was let go: it connects again.
fn follow(mut output: std::io::BufReader<interprocess::local_socket::Stream>, helper: &str, again: &Request, to: &SyncSender<FromShell>) {
    loop {
        match read_frame(&mut output) {
            Ok((OUTPUT, bytes)) => {
                if to.send(FromShell::Output(bytes)).is_err() {
                    return;
                }
            }
            Ok((SIZE, size)) => {
                if serde_json::from_slice(&size).is_ok_and(|size| to.send(FromShell::Size(size)).is_err()) {
                    return;
                }
            }
            Ok((EXITED, _)) => break,
            Ok(_) => {}
            Err(_) => match connect(helper, again) {
                Ok((stream, reply)) => {
                    if to.send(FromShell::SnapshotSize(reply.size)).is_err() {
                        return;
                    }
                    output = stream;
                }
                Err(_) => break,
            },
        }
    }
    let _ = to.send(FromShell::Exited);
}

/// Waits for the shell until `deadline`; None when it passes first. An error once it's gone.
pub fn next(from: &Receiver<FromShell>, deadline: Option<Instant>) -> Result<Option<FromShell>, RecvError> {
    match deadline {
        None => from.recv().map(Some),
        Some(at) => match from.recv_timeout(at.saturating_duration_since(Instant::now())) {
            Ok(event) => Ok(Some(event)),
            Err(RecvTimeoutError::Timeout) => Ok(None),
            Err(RecvTimeoutError::Disconnected) => Err(RecvError),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn text(from: &Receiver<FromShell>, until: &str) -> String {
        let (mut seen, deadline) = (String::new(), Instant::now() + Duration::from_secs(20));
        while !seen.contains(until) {
            match next(from, Some(deadline)) {
                Ok(Some(FromShell::Output(bytes))) => seen += &String::from_utf8_lossy(&bytes),
                _ => panic!("no {until:?} in {seen:?}"),
            }
        }
        seen
    }

    #[cfg(unix)]
    #[test]
    fn a_reconnected_window_gets_the_grid_before_the_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s.sock").to_string_lossy().into_owned();
        let _server = Server::start(&name).unwrap();
        let shell = Shell { program: "/bin/sh".into(), env: std::env::vars().collect(), ..Shell::default() };
        let size = Size { cols: 108, lines: 35, width: 8, height: 16 };
        let (link, _from) = Link::open(name.clone(), "t", shell, size.clone()).unwrap();
        // A one-shot connection closes after the reply, forcing follow to reconnect.
        let (closed, _) = connect(&name, &Request { op: "list".into(), ..Request::default() }).unwrap();
        let again = Request { op: "output".into(), id: "t".into(), ..Request::default() };
        let (tx, rx) = sync_channel(MAX_WAITING);
        std::thread::spawn(move || follow(closed, &name, &again, &tx));
        let timeout = Duration::from_secs(5);
        assert!(matches!(rx.recv_timeout(timeout), Ok(FromShell::SnapshotSize(actual)) if actual == size));
        assert!(matches!(rx.recv_timeout(timeout), Ok(FromShell::Output(_))));
        link.end();
    }

    /// A window that stops drawing holds a bounded amount of output, and still gets the end of it.
    #[cfg(unix)]
    #[test]
    fn a_flood_waits_for_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s.sock").to_string_lossy().into_owned();
        let _server = Server::start(&name).unwrap();
        let shell = Shell { program: "/bin/sh".into(), args: vec!["-c".into(), "yes 'a line of output' | head -c 40000000; echo THE-END; sleep 20".into()], env: std::env::vars().collect(), ..Shell::default() };
        let (link, from) = Link::open(name, "t", shell, Size { cols: 90, lines: 20, width: 8, height: 16 }).unwrap();
        std::thread::sleep(Duration::from_secs(3));
        let (mut end, deadline) = (Vec::new(), Instant::now() + Duration::from_secs(20));
        while !String::from_utf8_lossy(&end).contains("THE-END") {
            match next(&from, Some(deadline)) {
                Ok(Some(FromShell::Output(bytes))) => end.extend(bytes),
                Ok(Some(FromShell::SnapshotSize(size))) => assert_eq!(size, link.size),
                _ => panic!("the end never came"),
            }
            // Only the last piece matters, with room for a split one.
            end.drain(..end.len().saturating_sub(70_000));
        }
        link.end();
    }

    /// Programs only report changes, so a window that connects later is told what they last said;
    /// the helper answers when they ask whether agterm supports it.
    #[cfg(unix)]
    #[test]
    fn a_window_hears_what_a_program_said_before_it_came() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s.sock").to_string_lossy().into_owned();
        let _server = Server::start(&name).unwrap();
        let script = r"stty raw -echo min 20; printf '\033]7501;?\033\\'; dd bs=200 count=1 2>/dev/null | tr '\033' '^' ; printf '\033]7501;state=blocked:kind=question\007ASKED'; sleep 20";
        let shell = Shell { program: "/bin/sh".into(), args: vec!["-c".into(), script.into()], env: std::env::vars().collect(), ..Shell::default() };
        let size = Size { cols: 90, lines: 20, width: 8, height: 16 };
        let (first, from) = Link::open(name.clone(), "t", shell.clone(), size.clone()).unwrap();
        assert!(text(&from, "ASKED").contains("^]7501;?:states=idle"));
        drop((first, from));
        let (again, from) = Link::open(name, "t", shell, size).unwrap();
        text(&from, "]7501;state=blocked:kind=question");
        again.end();
    }

    #[test]
    fn a_shell_outlives_its_window() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { format!(r"\\.\pipe\agterm-test-{}", uuid::Uuid::new_v4()) } else { dir.path().join("s.sock").to_string_lossy().into_owned() };
        let _server = Server::start(&name).unwrap();
        let env: HashMap<String, String> = std::env::vars().collect();
        let shell = if cfg!(windows) {
            Shell { program: "cmd.exe".into(), env, ..Shell::default() }
        } else {
            Shell { program: "/bin/sh".into(), env, ..Shell::default() }
        };
        let size = Size { cols: 90, lines: 20, width: 8, height: 16 };
        let (first, from) = Link::open(name.clone(), "t", shell.clone(), size.clone()).unwrap();
        assert!(!first.existing);
        first.writer()(b"echo one-$((40+2))\r".to_vec());
        text(&from, if cfg!(windows) { "one-$" } else { "one-42" });
        first.resize(Size { cols: 70, ..size.clone() });
        std::thread::sleep(Duration::from_millis(300));
        let pid = first.pid;
        drop((first, from));

        let (again, from) = Link::open(name.clone(), "t", shell, size).unwrap();
        assert!(again.existing);
        assert_eq!((again.pid, again.size.cols), (pid, 70));
        text(&from, if cfg!(windows) { "one-$" } else { "one-42" });
        again.writer()(b"exit\r".to_vec());
        let deadline = Instant::now() + Duration::from_secs(20);
        while !matches!(next(&from, Some(deadline)), Ok(Some(FromShell::Exited))) {
            assert!(Instant::now() < deadline, "the shell never ended");
        }
        let left = connect(&name, &Request { op: "list".into(), ..Request::default() }).unwrap().1.sessions;
        assert!(left.is_empty());
    }
}
