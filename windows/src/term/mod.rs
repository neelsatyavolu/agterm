//! The terminal: alacritty_terminal's emulator, drawn with egui.
//!
//! egui_term 0.1.0 was the first choice, but it can't set a tab's environment (agterm needs
//! AGTERM_TAB_ID, PATH and WSLENV per tab), doesn't expose the shell's pid (needed to find the
//! agent in the tab), clones the whole grid with its scrollback on every frame, and only takes
//! keys while the mouse is over it. So agterm drives alacritty_terminal directly.

pub mod backend;
pub mod colors;
pub mod input;
mod mouse;
pub mod render;
