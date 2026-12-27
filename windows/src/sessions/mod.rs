//! Tabs that keep running after agterm quits. Their shells belong to a helper, `agterm.exe
//! --sessions`, that the window connects to over a local pipe (a Unix socket on macOS).
//!
//! Each connection starts with one JSON line saying what it's for, answered with one JSON line:
//! `open` starts a shell or finds the running one, `output` then carries frames from the shell,
//! `input` frames to it, `list` and `end` are single calls. Reading and writing use separate
//! connections because a Windows pipe can block one while the other waits.
//!
//! The helper outlives updates: every agterm must work with the helpers already shipped, so only
//! add ops, optional fields and frame tags, and skip the ones you don't know.

pub mod client;
pub mod server;
pub mod snapshot;

use interprocess::local_socket::{prelude::*, GenericFilePath, Stream};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Error, Read, Write};

pub const PROTOCOL: u32 = 1;
/// The argument that makes agterm.exe the helper.
pub const ARGUMENT: &str = "--sessions";

/// Frames to the window: bytes for the terminal, and the shell's end.
pub const OUTPUT: u8 = 1;
pub const EXITED: u8 = 2;
/// The tab's new size, as JSON: another window may have given it one.
pub const SIZE: u8 = 3;
/// Frames to the shell: typed bytes, and a new size.
pub const INPUT: u8 = 1;
pub const RESIZE: u8 = 2;

const MAX_LINE: u64 = 1024 * 1024;
const MAX_FRAME: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub cols: u16,
    pub lines: u16,
    /// A cell in pixels.
    pub width: u16,
    pub height: u16,
}

/// What a shell is started with. `env` is its whole environment: the helper's own is as old as it is.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Shell {
    pub program: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Request {
    pub op: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub shell: Option<Shell>,
    #[serde(default)]
    pub size: Size,
    /// Names an `output` connection, so `leave` can end it while the shell is quiet.
    #[serde(default)]
    pub viewer: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Reply {
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub protocol: u32,
    #[serde(default)]
    pub pid: u32,
    /// The shell was already running.
    #[serde(default)]
    pub existing: bool,
    #[serde(default)]
    pub size: Size,
    #[serde(default)]
    pub sessions: Vec<String>,
    /// The helper restores the previous viewer's grid when an input stream closes.
    #[serde(default)]
    pub restores_grid: bool,
}

pub fn write_line(stream: &mut impl Write, value: &impl Serialize) -> std::io::Result<()> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    stream.write_all(&line)?;
    stream.flush()
}

pub fn read_line<T: for<'a> Deserialize<'a>>(reader: &mut impl BufRead) -> std::io::Result<T> {
    let mut line = Vec::new();
    reader.take(MAX_LINE).read_until(b'\n', &mut line)?;
    Ok(serde_json::from_slice(&line)?)
}

pub fn write_frame(stream: &mut impl Write, tag: u8, data: &[u8]) -> std::io::Result<()> {
    let mut frame = Vec::with_capacity(5 + data.len());
    frame.push(tag);
    frame.extend((data.len() as u32).to_le_bytes());
    frame.extend(data);
    stream.write_all(&frame)?;
    stream.flush()
}

pub fn read_frame(reader: &mut impl Read) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0; 5];
    reader.read_exact(&mut head)?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX_FRAME {
        return Err(Error::other("a frame is too long"));
    }
    let mut data = vec![0; len];
    reader.read_exact(&mut data)?;
    Ok((head[0], data))
}

/// Opens a connection to the helper at `name` for `request`.
pub fn connect(name: &str, request: &Request) -> std::io::Result<(BufReader<Stream>, Reply)> {
    let mut stream = Stream::connect(name.to_fs_name::<GenericFilePath>()?)?;
    write_line(&mut stream, request)?;
    let mut reader = BufReader::new(stream);
    let reply: Reply = read_line(&mut reader)?;
    match reply.error {
        Some(error) => Err(Error::other(error)),
        None => Ok((reader, reply)),
    }
}

/// Runs the helper when agterm was started as one; the exit status if so.
pub fn run_if_asked(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some(ARGUMENT) {
        return None;
    }
    // Not agterm's folder or a project's: a process's folder can't be moved or deleted on Windows.
    let _ = std::env::set_current_dir(std::env::temp_dir());
    match server::Server::start(&crate::paths::sessions_socket()) {
        Ok(server) => {
            server.wait_until_idle();
            Some(0)
        }
        Err(e) => {
            eprintln!("agterm sessions: {e}");
            Some(1)
        }
    }
}
