//! Keyboard: agterm's shortcuts (Ctrl on Windows, Cmd on macOS), and everything else to the
//! terminal. egui turns Ctrl+C / Ctrl+V / Ctrl+X into Copy, Paste and Cut events; Ctrl+C copies
//! when there is a selection (or with Shift) and otherwise interrupts, as in Windows Terminal.

use crate::term::backend::Terminal;
use crate::term::input;
use alacritty_terminal::term::TermMode;
use egui::{Event, Key, Modifiers};

#[derive(Debug, PartialEq)]
pub enum Command {
    NewTab,
    CloseTab,
    NextTab,
    PrevTab,
    SelectTab(usize),
    Copy(String),
    FontBigger,
    FontSmaller,
    FontReset,
    Settings,
}

/// The shortcut for a key press, if it is one. `m.command` is Ctrl on Windows, Cmd on macOS.
pub fn shortcut(key: Key, m: Modifiers) -> Option<Command> {
    if m.ctrl && key == Key::Tab {
        return Some(if m.shift { Command::PrevTab } else { Command::NextTab });
    }
    if !m.command || m.alt {
        return None;
    }
    let digit = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9]
        .iter()
        .position(|k| *k == key);
    match key {
        Key::T if !m.shift => Some(Command::NewTab),
        Key::W if !m.shift => Some(Command::CloseTab),
        Key::Equals | Key::Plus => Some(Command::FontBigger),
        Key::Minus => Some(Command::FontSmaller),
        Key::Num0 => Some(Command::FontReset),
        Key::Comma => Some(Command::Settings),
        _ if !m.shift => digit.map(Command::SelectTab),
        _ => None,
    }
}

/// Handles this frame's input; returns the shortcuts for the app. `to_terminal` is false while
/// a text field (rename, settings) has the keyboard.
pub fn handle(ctx: &egui::Context, term: Option<&Terminal>, to_terminal: bool) -> Vec<Command> {
    let (events, held) = ctx.input(|i| (i.events.clone(), i.modifiers));
    let mut commands = Vec::new();
    let app_cursor = term.is_some_and(|t| t.mode().contains(TermMode::APP_CURSOR));
    let bracketed = term.is_some_and(|t| t.mode().contains(TermMode::BRACKETED_PASTE));
    for event in events {
        match event {
            Event::Key { key, pressed: true, modifiers, .. } => {
                if let Some(c) = shortcut(key, modifiers) {
                    commands.push(c);
                } else if let (true, Some(t)) = (to_terminal, term) {
                    if let Some(bytes) = input::key_bytes(key, modifiers, app_cursor) {
                        t.type_bytes(bytes);
                    }
                }
            }
            // Ctrl+letter arrives as a Key event; AltGr (Ctrl+Alt) text is typed.
            Event::Text(text) if to_terminal && (held.alt || !held.ctrl) && !held.mac_cmd => {
                if let Some(t) = term {
                    t.type_bytes(text.into_bytes());
                }
            }
            Event::Copy if to_terminal => {
                let Some(t) = term else { continue };
                match t.selected_text() {
                    Some(text) => {
                        commands.push(Command::Copy(text));
                        t.clear_selection();
                    }
                    None if held.shift || cfg!(target_os = "macos") => {}
                    None => t.type_bytes(vec![0x03]),
                }
            }
            Event::Cut if to_terminal => {
                if let Some(t) = term {
                    t.type_bytes(vec![0x18]);
                }
            }
            Event::Paste(text) if to_terminal => {
                if let Some(t) = term {
                    t.type_bytes(input::paste_bytes(&text, bracketed));
                }
            }
            _ => {}
        }
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(shift: bool) -> Modifiers {
        Modifiers { ctrl: true, command: true, shift, ..Default::default() }
    }

    #[test]
    fn shortcuts() {
        assert_eq!(shortcut(Key::T, cmd(false)), Some(Command::NewTab));
        assert_eq!(shortcut(Key::W, cmd(false)), Some(Command::CloseTab));
        assert_eq!(shortcut(Key::Tab, cmd(true)), Some(Command::PrevTab));
        assert_eq!(shortcut(Key::Num3, cmd(false)), Some(Command::SelectTab(2)));
        assert_eq!(shortcut(Key::Equals, cmd(false)), Some(Command::FontBigger));
        assert_eq!(shortcut(Key::A, cmd(false)), None);
        assert_eq!(shortcut(Key::T, Modifiers::NONE), None);
    }
}
