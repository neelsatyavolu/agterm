//! A terminal's contents as the bytes that draw it again: scrollback, screen, cursor and modes.
//! A window that connects to a running tab gets this first, then the shell's output as it comes.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Processor};
use std::fmt::Write;

/// `term` is left as it was; it's mutable because the normal screen under a full-screen
/// program can only be read by switching to it.
pub fn draw<T: EventListener>(term: &mut Term<T>, title: Option<&str>) -> Vec<u8> {
    let mut out = String::from("\x1bc");
    if let Some(title) = title {
        let _ = write!(out, "\x1b]2;{title}\x07");
    }
    let mode = *term.mode();
    if mode.contains(TermMode::ALT_SCREEN) {
        let full_screen = grid(term);
        term.swap_alt();
        out += &grid(term);
        term.swap_alt();
        // Switching back cleared the full-screen program's screen: draw it again here too.
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(term, full_screen.as_bytes());
        out += "\x1b[?1049h";
        out += &full_screen;
    } else {
        out += &grid(term);
    }
    out += &modes(mode);
    let style = term.cursor_style();
    let shape = match style.shape {
        CursorShape::Underline => 4,
        CursorShape::Beam => 6,
        _ => 2,
    };
    let _ = write!(out, "\x1b[{} q", shape - u8::from(style.blinking));
    out.into_bytes()
}

fn modes(mode: TermMode) -> String {
    let private = [
        (TermMode::APP_CURSOR, 1), (TermMode::MOUSE_REPORT_CLICK, 1000), (TermMode::MOUSE_DRAG, 1002), (TermMode::MOUSE_MOTION, 1003),
        (TermMode::FOCUS_IN_OUT, 1004), (TermMode::UTF8_MOUSE, 1005), (TermMode::SGR_MOUSE, 1006), (TermMode::BRACKETED_PASTE, 2004),
    ];
    let mut out: String = private.iter().filter(|(flag, _)| mode.contains(*flag)).map(|(_, n)| format!("\x1b[?{n}h")).collect();
    // On unless turned off.
    for (flag, n) in [(TermMode::SHOW_CURSOR, 25), (TermMode::LINE_WRAP, 7), (TermMode::ALTERNATE_SCROLL, 1007)] {
        if !mode.contains(flag) {
            let _ = write!(out, "\x1b[?{n}l");
        }
    }
    if mode.contains(TermMode::APP_KEYPAD) {
        out += "\x1b=";
    }
    if mode.contains(TermMode::INSERT) {
        out += "\x1b[4h";
    }
    out
}

/// Every row of the current screen (its scrollback first), then the cursor and its colors.
fn grid<T>(term: &Term<T>) -> String {
    let grid = term.grid();
    let (columns, bottom) = (grid.columns(), grid.screen_lines() as i32 - 1);
    let mut out = String::from("\x1b[H");
    let mut pen = String::new();
    let mut wrapped = false;
    for line in -(grid.history_size() as i32)..=bottom {
        let row = &grid[Line(line)];
        let wraps = row[Column(columns - 1)].flags.contains(Flags::WRAPLINE);
        let used = if wraps { columns } else { (0..columns).rev().find(|c| !is_blank(&row[Column(*c)])).map_or(0, |c| c + 1) };
        // The row after a wrapped one is only reached by printing into it.
        for column in 0..used.max(usize::from(wrapped)) {
            put(&mut out, &mut pen, &row[Column(column)]);
        }
        wrapped = wraps && line < bottom;
        if line < bottom && !wraps {
            if !pen.is_empty() {
                out += "\x1b[0m";
                pen.clear();
            }
            out += "\r\n";
        }
    }
    let cursor = &grid.cursor;
    let _ = write!(out, "\x1b[{};{}H\x1b[0m{}", cursor.point.line.0 + 1, cursor.point.column.0 + 1, colors(&cursor.template));
    out
}

fn is_blank(cell: &Cell) -> bool {
    (cell.c == ' ' || cell.c == '\0') && cell.bg == Color::Named(NamedColor::Background)
        && !cell.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT | Flags::WIDE_CHAR_SPACER)
}

fn put(out: &mut String, pen: &mut String, cell: &Cell) {
    if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
        return;
    }
    let link = cell.hyperlink();
    let wanted = colors(cell) + &link.map(|l| format!("\x1b]8;id={};{}\x1b\\", l.id(), l.uri())).unwrap_or_default();
    if *pen != wanted {
        if pen.contains("\x1b]8;") {
            *out += "\x1b]8;;\x1b\\";
        }
        *out += "\x1b[0m";
        *out += &wanted;
        *pen = wanted;
    }
    out.push(if cell.c < ' ' { ' ' } else { cell.c });
    out.extend(cell.zerowidth().unwrap_or_default());
}

/// The escape codes for a cell's colors and style; empty for plain text.
fn colors(cell: &Cell) -> String {
    let styles = [
        (Flags::BOLD, "1"), (Flags::DIM, "2"), (Flags::ITALIC, "3"), (Flags::UNDERLINE, "4"), (Flags::DOUBLE_UNDERLINE, "4:2"),
        (Flags::UNDERCURL, "4:3"), (Flags::DOTTED_UNDERLINE, "4:4"), (Flags::DASHED_UNDERLINE, "4:5"), (Flags::INVERSE, "7"),
        (Flags::HIDDEN, "8"), (Flags::STRIKEOUT, "9"),
    ];
    let mut codes: Vec<String> = styles.iter().filter(|(flag, _)| cell.flags.contains(*flag)).map(|(_, code)| code.to_string()).collect();
    codes.extend(color(cell.fg, 30, 90, 38));
    codes.extend(color(cell.bg, 40, 100, 48));
    codes.extend(cell.underline_color().and_then(|c| color(c, 0, 0, 58)));
    if codes.is_empty() { String::new() } else { format!("\x1b[{}m", codes.join(";")) }
}

fn color(color: Color, base: usize, bright: usize, extended: usize) -> Option<String> {
    match color {
        Color::Named(name) => match name as usize {
            n @ 0..=7 if base > 0 => Some((base + n).to_string()),
            n @ 8..=15 if base > 0 => Some((bright + n - 8).to_string()),
            _ => None,
        },
        Color::Indexed(n) => Some(format!("{extended};5;{n}")),
        Color::Spec(c) => Some(format!("{extended};2;{};{};{}", c.r, c.g, c.b)),
    }
}

/// How many bytes at the end of `bytes` are the start of an escape sequence or character that
/// hasn't fully arrived. A window that connects now needs them to understand what follows.
pub fn unfinished(bytes: &[u8]) -> usize {
    if let Some(at) = bytes.iter().rposition(|b| *b == 0x1b) {
        let rest = &bytes[at + 1..];
        let finished = match rest.first() {
            None => false,
            Some(b'[') => rest[1..].iter().any(|b| (0x40..=0x7e).contains(b)),
            Some(b']') => rest.contains(&0x07),
            Some(b'P' | b'_' | b'^' | b'X') => false,
            Some(_) => rest.iter().any(|b| (0x30..=0x7e).contains(b)),
        };
        if !finished {
            return bytes.len() - at;
        }
    }
    let start = bytes.len().saturating_sub(3);
    let lead = bytes[start..].iter().rposition(|b| *b >= 0xc0);
    lead.map(|i| &bytes[start + i..]).filter(|c| c.len() < match c[0] { 0xf0.. => 4, 0xe0.. => 3, _ => 2 }).map_or(0, <[u8]>::len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::event::VoidListener;
    use alacritty_terminal::term::{test::TermSize, Config};

    fn term(bytes: &[u8]) -> Term<VoidListener> {
        let mut term = Term::new(Config::default(), &TermSize::new(20, 6), VoidListener);
        Processor::<alacritty_terminal::vte::ansi::StdSyncHandler>::new().advance(&mut term, bytes);
        term
    }

    /// Everything the snapshot has to bring back.
    fn state(term: &Term<VoidListener>) -> (Vec<Vec<Cell>>, i32, usize, TermMode) {
        let grid = term.grid();
        let clean = |cell: &Cell| if is_blank(cell) { Cell { flags: cell.flags & Flags::WRAPLINE, ..Cell::default() } } else { cell.clone() };
        let rows = (-(grid.history_size() as i32)..grid.screen_lines() as i32).map(|l| (0..grid.columns()).map(|c| clean(&grid[Line(l)][Column(c)])).collect());
        (rows.collect(), grid.cursor.point.line.0, grid.cursor.point.column.0, *term.mode())
    }

    #[test]
    fn draws_the_same_terminal_again() {
        let many: String = (0..40).map(|i| format!("line {i}\r\n")).collect();
        let cases: Vec<Vec<u8>> = vec![
            b"plain\r\n\x1b[1;31mred\x1b[0m \x1b[38;5;200mpink\x1b[48;2;1;2;3m on blue\x1b[0m".to_vec(),
            many.into_bytes(),
            b"a line that is longer than twenty columns wraps around\r\n\r\nend\x1b[3;4H".to_vec(),
            "wide 漢字漢字漢字漢字漢字 and é e\u{301}".as_bytes().to_vec(),
            b"12345678901234567890\r\n12345678901234567890x\x1b[K".to_vec(),
            b"\x1b[4:3mcurl\x1b[0m \x1b[7minverse   \x1b[0m\x1b[?2004h\x1b[?1h\x1b[?1002h\x1b[?1006h\x1b[?25l".to_vec(),
            b"\x1b]8;;https://agterm.dev\x1b\\link\x1b]8;;\x1b\\ after".to_vec(),
        ];
        for case in cases {
            let mut first = term(&case);
            let again = term(&draw(&mut first, Some("t")));
            let (a, b) = (state(&first), state(&again));
            assert_eq!(a.0.len(), b.0.len(), "rows of {:?}", String::from_utf8_lossy(&case));
            for (x, y) in a.0.iter().flatten().zip(b.0.iter().flatten()) {
                assert_eq!((x.c, x.fg, x.bg, x.flags, x.hyperlink().map(|l| l.uri().to_string())), (y.c, y.fg, y.bg, y.flags, y.hyperlink().map(|l| l.uri().to_string())), "in {:?}", String::from_utf8_lossy(&case));
            }
            assert_eq!((a.1, a.2, a.3), (b.1, b.2, b.3), "cursor and modes of {:?}", String::from_utf8_lossy(&case));
        }
    }

    #[test]
    fn keeps_the_normal_screen_under_a_full_screen_program() {
        let mut first = term(b"before\r\n$ vim\x1b[?1049h\x1b[2J\x1b[Hfull \x1b[32mscreen\x1b[0m");
        let mut again = term(&draw(&mut first, None));
        for t in [&mut first, &mut again] {
            assert!(t.mode().contains(TermMode::ALT_SCREEN));
            assert_eq!(crate::term::backend::recent_text(t, 5), "full screen");
            t.swap_alt();
            assert_eq!(crate::term::backend::recent_text(t, 5), "before\n$ vim");
        }
    }

    #[test]
    fn finds_a_sequence_cut_in_half() {
        for (bytes, left) in [(&b"abc"[..], 0), (b"a\x1b", 1), (b"a\x1b[38;5", 6), (b"a\x1b[31mred", 0), (b"\x1b]0;tit", 7), (b"\x1b]0;t\x07x", 0),
                              ("é".as_bytes(), 0), (&"漢".as_bytes()[..2], 2), (b"\x1b(B", 0), (b"\x1b]8;;x\x1b\\y", 0)] {
            assert_eq!(unfinished(bytes), left, "{:?}", String::from_utf8_lossy(bytes));
        }
    }
}
