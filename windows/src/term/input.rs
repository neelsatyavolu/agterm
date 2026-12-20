//! Keys to the bytes a terminal program expects (xterm sequences).

use egui::{Key, Modifiers};

/// The xterm modifier parameter: 1 + shift + 2·alt + 4·ctrl.
fn modifier_param(m: Modifiers) -> u8 {
    1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8
}

fn letter(key: Key) -> Option<u8> {
    let name = key.name();
    (name.len() == 1 && name.as_bytes()[0].is_ascii_alphabetic()).then(|| name.as_bytes()[0].to_ascii_lowercase())
}

/// `CSI <n> ~` keys (Insert, Delete, PageUp/Down, F5–F12).
fn tilde(n: u8, m: Modifiers) -> Vec<u8> {
    let p = modifier_param(m);
    if p == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{p}~") }.into_bytes()
}

/// Arrows, Home, End, F1–F4: `ESC [ X`, `ESC O X` in application cursor mode, `ESC [1;p X` modified.
fn cursor(c: char, m: Modifiers, app_cursor: bool, ss3: bool) -> Vec<u8> {
    let p = modifier_param(m);
    if p != 1 {
        format!("\x1b[1;{p}{c}")
    } else if app_cursor || ss3 {
        format!("\x1bO{c}")
    } else {
        format!("\x1b[{c}")
    }
    .into_bytes()
}

/// The bytes for a key press, or None when the key types text (that comes as a Text event) or
/// means nothing to a terminal. `m.ctrl` is the real Ctrl key on every platform.
pub fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let esc = |b: &[u8]| if m.alt { [&[0x1b], b].concat() } else { b.to_vec() };
    if m.ctrl && !m.alt {
        if let Some(l) = letter(key) {
            return Some(vec![l - b'a' + 1]);
        }
        let control = match key {
            Key::Space | Key::Num2 => Some(0x00),
            Key::OpenBracket => Some(0x1b),
            Key::Backslash => Some(0x1c),
            Key::CloseBracket => Some(0x1d),
            Key::Num6 => Some(0x1e),
            Key::Minus | Key::Slash => Some(0x1f),
            _ => None,
        };
        if let Some(b) = control {
            return Some(vec![b]);
        }
    }
    if m.alt && !m.ctrl {
        if let Some(l) = letter(key) {
            return Some(vec![0x1b, if m.shift { l.to_ascii_uppercase() } else { l }]);
        }
    }
    let bytes = match key {
        Key::Enter => esc(b"\r"),
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => esc(b"\t"),
        Key::Backspace if m.ctrl => esc(&[0x08]),
        Key::Backspace => esc(&[0x7f]),
        Key::Escape => vec![0x1b],
        Key::ArrowUp => cursor('A', m, app_cursor, false),
        Key::ArrowDown => cursor('B', m, app_cursor, false),
        Key::ArrowRight => cursor('C', m, app_cursor, false),
        Key::ArrowLeft => cursor('D', m, app_cursor, false),
        Key::Home => cursor('H', m, app_cursor, false),
        Key::End => cursor('F', m, app_cursor, false),
        Key::F1 => cursor('P', m, false, true),
        Key::F2 => cursor('Q', m, false, true),
        Key::F3 => cursor('R', m, false, true),
        Key::F4 => cursor('S', m, false, true),
        Key::Insert => tilde(2, m),
        Key::Delete => tilde(3, m),
        Key::PageUp => tilde(5, m),
        Key::PageDown => tilde(6, m),
        Key::F5 => tilde(15, m),
        Key::F6 => tilde(17, m),
        Key::F7 => tilde(18, m),
        Key::F8 => tilde(19, m),
        Key::F9 => tilde(20, m),
        Key::F10 => tilde(21, m),
        Key::F11 => tilde(23, m),
        Key::F12 => tilde(24, m),
        _ => return None,
    };
    Some(bytes)
}

/// Pasted text: line breaks as Enter, wrapped in bracketed-paste marks when the program asked
/// for them (with any marks inside the text removed, so a paste can't end the bracket early).
pub fn paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let normalized = text.replace("\r\n", "\n").replace('\n', "\r");
    if !bracketed {
        return normalized.into_bytes();
    }
    let inner = normalized.replace("\x1b[201~", "").replace("\x1b[200~", "");
    format!("\x1b[200~{inner}\x1b[201~").into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Modifiers = Modifiers::NONE;
    fn ctrl() -> Modifiers {
        Modifiers { ctrl: true, ..Default::default() }
    }

    #[test]
    fn control_letters_and_specials() {
        assert_eq!(key_bytes(Key::C, ctrl(), false), Some(vec![3]));
        assert_eq!(key_bytes(Key::U, ctrl(), false), Some(vec![0x15]));
        assert_eq!(key_bytes(Key::Space, ctrl(), false), Some(vec![0]));
        assert_eq!(key_bytes(Key::A, NONE, false), None);
        let alt = Modifiers { alt: true, ..Default::default() };
        assert_eq!(key_bytes(Key::B, alt, false), Some(b"\x1bb".to_vec()));
    }

    #[test]
    fn arrows_follow_cursor_mode_and_modifiers() {
        assert_eq!(key_bytes(Key::ArrowUp, NONE, false), Some(b"\x1b[A".to_vec()));
        assert_eq!(key_bytes(Key::ArrowUp, NONE, true), Some(b"\x1bOA".to_vec()));
        assert_eq!(key_bytes(Key::ArrowLeft, ctrl(), false), Some(b"\x1b[1;5D".to_vec()));
        let shift = Modifiers { shift: true, ..Default::default() };
        assert_eq!(key_bytes(Key::Tab, shift, false), Some(b"\x1b[Z".to_vec()));
        assert_eq!(key_bytes(Key::Delete, NONE, false), Some(b"\x1b[3~".to_vec()));
        assert_eq!(key_bytes(Key::F1, NONE, false), Some(b"\x1bOP".to_vec()));
        assert_eq!(key_bytes(Key::Enter, NONE, false), Some(b"\r".to_vec()));
        assert_eq!(key_bytes(Key::Backspace, NONE, false), Some(vec![0x7f]));
    }

    #[test]
    fn paste_is_bracketed_and_cannot_escape() {
        assert_eq!(paste_bytes("a\r\nb", false), b"a\rb".to_vec());
        assert_eq!(paste_bytes("x\x1b[201~y", true), b"\x1b[200~xy\x1b[201~".to_vec());
    }
}
