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
pub mod exec;
pub mod launch;
pub mod mcp;
pub mod memory;
pub mod node;
pub mod procs;
pub mod claude;
pub mod shims;
pub mod wsl;
pub mod answer;
pub mod handlers;
pub mod hub;
pub mod teams;
pub mod gitinfo;
pub mod persist;
pub mod ui;
