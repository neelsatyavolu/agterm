//! The egui app.

pub mod app;
pub mod commands;
mod cd_list;
pub mod changes;
pub mod chat;
mod chat_menu;
pub mod chat_rows;
pub mod command_bar;
pub mod commit_view;
pub mod computers;
pub mod facts;
pub mod finder;
pub mod memory_view;
mod selftest_sheets;
pub mod sheet;
mod sidebar;
pub mod usage_view;
pub mod worktree_view;
pub mod icons;
pub mod keys;
pub mod link_view;
pub mod markdown;
pub mod poller;
pub mod search;
pub mod selftest;
pub mod selftest_chat;
pub mod selftest_git;
pub mod selftest_persist;
pub mod selftest_script;
pub mod selftest_teams;
mod drops;
pub mod services;
mod signin_view;
pub mod settings;
pub mod style;
pub mod tab;
pub mod tabbar;
pub mod tasks;

use crate::term::backend::Terminal;
use crate::term::input;
use alacritty_terminal::term::TermMode;

/// Right-click without a selection pastes, as in Windows Terminal.
pub fn clipboard_paste(_ctx: &egui::Context, term: &Terminal) {
    let text = arboard::Clipboard::new().and_then(|mut c| c.get_text());
    if let Ok(text) = text {
        paste(term, &text);
    }
}

pub fn paste(term: &Terminal, text: &str) {
    term.type_bytes(input::paste_bytes(text, term.mode().contains(TermMode::BRACKETED_PASTE)));
}
