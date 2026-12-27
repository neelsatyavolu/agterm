//! Keyboard: agterm's shortcuts (Ctrl on Windows, Cmd on macOS), and everything else to the
//! terminal. egui turns Ctrl+C / Ctrl+V / Ctrl+X into Copy, Paste and Cut events; Ctrl+C copies
//! when there is a selection (or with Shift) and otherwise interrupts, as in Windows Terminal.

use crate::term::backend::Terminal;
use crate::panes::{Axis, Direction};
use crate::term::input;
use alacritty_terminal::term::TermMode;
use egui::{Event, Key, Modifiers};

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    NewTab,
    NewTabWith(String),
    /// Starts this agent in a new tab in the current folder.
    NewAgentTab(&'static str),
    ReopenTab,
    /// Another agent, by id, carries on this tab's conversation in a new tab.
    HandOff(&'static str),
    RenameTab,
    /// Marks this tab to come back to, or takes the mark off.
    ToggleUnread,
    MoveTab(isize),
    Split(Axis),
    Unsplit,
    FocusPane(Direction),
    /// Shows this tab beside the selected one.
    ShowBeside(usize),
    Finder,
    Find,
    /// Describe a command to have it written.
    WriteCommand,
    /// Shows or hides the changes panel.
    Changes,
    TabsOnLeft,
    Scroll(ScrollBy),
    SwitchTheme,
    CheckForUpdates,
    CloseTab,
    NextTab,
    PrevTab,
    /// By shortcut number: 8 is the last tab.
    SelectTab(usize),
    GoTo(usize),
    Copy(String),
    FontBigger,
    FontSmaller,
    FontReset,
    /// The agent as a chat, or its terminal.
    Chat,
    Settings,
    /// Commit what's changed in this tab's repo.
    Commit,
    /// A branch in a folder and tab of its own; or that folder removed.
    NewWorktree,
    RemoveWorktree,
    /// What agents saved for this tab's repo.
    Memory,
    /// Tokens and cost over the last 30 days.
    Usage,
    /// Quits and ends every tab, even when they're set to keep running.
    QuitAndEnd,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScrollBy {
    PageUp,
    PageDown,
    Top,
    Bottom,
}

/// The shortcut for a key press, if it is one. `m.command` is Ctrl on Windows, Cmd on macOS.
pub fn shortcut(key: Key, m: Modifiers) -> Option<Command> {
    if m.ctrl && key == Key::Tab {
        return Some(if m.shift { Command::PrevTab } else { Command::NextTab });
    }
    if m.alt && m.shift && !m.ctrl {
        // Windows Terminal's keys for splitting.
        return match key {
            Key::Equals | Key::Plus => Some(Command::Split(Axis::Columns)),
            Key::Minus => Some(Command::Split(Axis::Rows)),
            _ => None,
        };
    }
    if m.shift && !m.command && !m.alt {
        return match key {
            Key::PageUp => Some(Command::Scroll(ScrollBy::PageUp)),
            Key::PageDown => Some(Command::Scroll(ScrollBy::PageDown)),
            _ => None,
        };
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
        Key::T => Some(Command::ReopenTab),
        Key::P if m.shift => Some(Command::Finder),
        Key::Backtick => Some(Command::Chat),
        Key::E if m.shift => Some(Command::Changes),
        Key::F if m.shift => Some(Command::Find),
        Key::U if m.shift => Some(Command::ToggleUnread),
        // Not Ctrl+K, which deletes to the end of the line in bash and zsh.
        Key::N if m.shift => Some(Command::NewWorktree),
        Key::K if m.shift => Some(Command::WriteCommand),
        Key::PageUp if m.shift => Some(Command::MoveTab(-1)),
        Key::PageDown if m.shift => Some(Command::MoveTab(1)),
        Key::Home if m.shift => Some(Command::Scroll(ScrollBy::Top)),
        Key::End if m.shift => Some(Command::Scroll(ScrollBy::Bottom)),
        Key::Equals | Key::Plus => Some(Command::FontBigger),
        Key::Minus => Some(Command::FontSmaller),
        Key::Num0 => Some(Command::FontReset),
        Key::Comma => Some(Command::Settings),
        _ if !m.shift => digit.map(Command::SelectTab),
        _ => None,
    }
}

/// Alt+arrow moves between panes; without a split it belongs to the program in the tab.
fn pane_key(key: Key, m: Modifiers) -> Option<Command> {
    if !m.alt || m.shift || m.ctrl {
        return None;
    }
    let direction = match key {
        Key::ArrowLeft => Direction::Left,
        Key::ArrowRight => Direction::Right,
        Key::ArrowUp => Direction::Up,
        Key::ArrowDown => Direction::Down,
        _ => return None,
    };
    Some(Command::FocusPane(direction))
}

/// Handles this frame's input; returns the shortcuts for the app. `to_terminal` is false while
/// a text field (rename, settings) has the keyboard.
pub fn handle(ctx: &egui::Context, term: Option<&Terminal>, to_terminal: bool, split: bool) -> Vec<Command> {
    let (events, held) = ctx.input(|i| (i.events.clone(), i.modifiers));
    let mut commands = Vec::new();
    let app_cursor = term.is_some_and(|t| t.mode().contains(TermMode::APP_CURSOR));
    let bracketed = term.is_some_and(|t| t.mode().contains(TermMode::BRACKETED_PASTE));
    for event in events {
        match event {
            Event::Key { key, pressed: true, modifiers, .. } => {
                if let Some(c) = shortcut(key, modifiers).or_else(|| pane_key(key, modifiers).filter(|_| split)) {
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
            Event::Ime(egui::ImeEvent::Preedit(text)) => {
                let text = if to_terminal { text } else { String::new() };
                ctx.data_mut(|d| d.insert_temp(crate::term::render::composing_id(), text));
            }
            Event::Ime(egui::ImeEvent::Disabled) => ctx.data_mut(|d| d.insert_temp(crate::term::render::composing_id(), String::new())),
            Event::Ime(egui::ImeEvent::Commit(text)) if to_terminal => {
                ctx.data_mut(|d| d.insert_temp(crate::term::render::composing_id(), String::new()));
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
        assert_eq!(shortcut(Key::T, cmd(true)), Some(Command::ReopenTab));
        assert_eq!(shortcut(Key::P, cmd(true)), Some(Command::Finder));
        assert_eq!(shortcut(Key::P, cmd(false)), None, "Ctrl+P is the shell's");
        assert_eq!(shortcut(Key::Minus, Modifiers { alt: true, shift: true, ..Default::default() }), Some(Command::Split(Axis::Rows)));
        assert_eq!(pane_key(Key::ArrowLeft, Modifiers::ALT), Some(Command::FocusPane(Direction::Left)));
        assert_eq!(shortcut(Key::A, cmd(false)), None);
        assert_eq!(shortcut(Key::T, Modifiers::NONE), None);
    }
}
