//! This computer's live tabs, for a paired Mac that shows them as its own. agterm's built-in worker
//! has them; agterm-worker.exe has none and leaves these messages unanswered, as older ones do.

use crate::exec::Event;
use serde_json::{Map, Value};
use std::sync::mpsc::SyncSender;

/// The `hello` version both ends speak (`SessionWire.protocolVersion`).
pub const PROTOCOL: u32 = 1;

pub trait Tabs: Send + Sync {
    /// The build named in `hello`.
    fn build(&self) -> String;
    /// Answers a question about the tabs; may block.
    fn call(&self, method: &str, params: &Map<String, Value>) -> Result<Value, String>;
    /// Shows tab `id`: its details, then its screen and output on `events`.
    fn attach(&self, id: &str, events: SyncSender<Event>) -> Result<(Value, Box<dyn Attached>), String>;
}

/// A tab shown on a connection; dropping it leaves the tab running.
pub trait Attached: Send {
    fn input(&self, bytes: Vec<u8>);
    /// `{cols, rows, width, height}`, the last two the whole view in pixels.
    fn resize(&self, size: &Value);
    fn end(&self);
}
