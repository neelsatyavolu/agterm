//! agterm for Windows: a terminal for coding agents. The pure logic lives in small modules with
//! unit tests; `ui` is the egui app and `term` the terminal.

/// agterm's version (the repo's VERSION file, set by build.rs).
pub const VERSION: &str = env!("AGTERM_VERSION");

pub mod agents;
pub mod agterm_mcp;
pub mod digest;
pub mod draft;
pub mod tabs_api;
pub mod awake;
pub mod board;
pub mod instance;
pub mod changes;
pub mod chat;
pub mod context;
pub mod conversations;
pub mod iso;
pub mod prices;
pub mod quick;
pub mod spending;
pub mod usage;
pub mod paths;
pub mod pipe;
pub mod profiles;
pub mod program;
pub mod prompt;
pub mod remote;
pub mod rpc;
pub mod status;
pub mod term;
pub mod theme;
pub mod wire;
pub mod worker;
pub mod exec;
pub mod fuzzy;
pub mod launch;
pub mod mcp;
pub mod memory;
pub mod model_name;
pub mod node;
pub mod notify;
pub mod panes;
pub mod procs;
pub mod claude;
pub mod sessions;
pub mod shims;
pub mod wsl;
pub mod answer;
pub mod handlers;
pub mod handoff;
pub mod hub;
pub mod teams;
pub mod gitinfo;
pub mod permissions;
pub mod persist;
pub mod ui;
pub mod update;
