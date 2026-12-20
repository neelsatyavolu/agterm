//! agterm for Windows: a terminal for coding agents. The pure logic lives in small modules with
//! unit tests; `ui` is the egui app and `term` the terminal.

pub mod agents;
pub mod board;
pub mod iso;
pub mod paths;
pub mod profiles;
pub mod prompt;
pub mod rpc;
pub mod status;
pub mod term;
pub mod theme;
pub mod wire;
