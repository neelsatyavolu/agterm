//! What is in an agent's input box, read off its screen, and the keys that put a draft away and
//! bring it back, so a message from another agent never goes out with something you were still
//! writing. Ported from `Sources/AgTermCore/InputBox.swift`, which shows the shapes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputBox {
    Empty,
    Draft,
    /// Something is there, but its first line isn't on screen or the box is in another mode (`!`).
    CutOff,
    /// No input box at the cursor.
    Unknown,
}

/// One screen row: each column's character and whether it is dim, as placeholder text is.
pub type Row = Vec<(char, bool)>;

/// The live screen and its cursor's column and row.
#[derive(Clone, Default)]
pub struct Screen {
    pub rows: Vec<Row>,
    pub x: usize,
    pub y: usize,
}

fn is_blank(c: char) -> bool {
    c.is_whitespace() || "\0│┃║|".contains(c)
}

fn starts_with_rule(row: &Row) -> bool {
    row.iter().find(|(c, _)| !is_blank(*c)).is_some_and(|(c, _)| "─━╭┌".contains(*c))
}

impl Screen {
    pub fn input_box(&self) -> InputBox {
        for y in (0..=self.y).rev() {
            let Some(row) = self.rows.get(y) else { return InputBox::Unknown };
            let Some(first) = row.iter().position(|(c, _)| !is_blank(*c)) else { continue };
            if "─━╭┌".contains(row[first].0) {
                return if y == self.y { InputBox::Unknown } else { InputBox::CutOff };
            }
            // Antigravity's `>` also quotes text, so it only counts right under the box's top line.
            let antigravity = row[first].0 == '>' && y > 0 && starts_with_rule(&self.rows[y - 1]);
            if !"❯›".contains(row[first].0) && !antigravity {
                continue;
            }
            let written = y != self.y || self.x > first + 2 || row[first + 1..].iter().any(|(c, dim)| !is_blank(*c) && !dim);
            return if written { InputBox::Draft } else { InputBox::Empty };
        }
        InputBox::Unknown
    }

    /// The agent already holds a draft you put away yourself; putting another away could replace it.
    pub fn has_stash(&self) -> bool {
        self.rows.iter().any(|row| {
            let text: String = row.iter().map(|(c, _)| c).collect();
            let text = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
            text.ends_with("· draft stashed") || text == "draft stashed" || text.contains("─ Stashed ─")
        })
    }
}

/// The keys that put a whole draft away, then those that bring it back after the message (none
/// when the agent does that by itself). Claude Code and Grok stash with ⌃S. Codex keeps what ⌃C
/// clears in its history, second to the message just sent; on an empty box ⌃C would interrupt it.
pub fn keys(agent: &str) -> Option<(&'static [u8], &'static [&'static [u8]])> {
    match agent {
        "claude" | "grok" => Some((b"\x13", &[])),
        "codex" => Some((b"\x03", &[b"\x1b[A", b"\x1b[A"])),
        _ => None,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// `~` starts dim text.
    pub fn screen(lines: &[&str], x: usize, y: usize) -> Screen {
        let row = |line: &&str| {
            let (plain, dim) = line.split_once('~').unwrap_or((line, ""));
            plain.chars().map(|c| (c, false)).chain(dim.chars().map(|c| (c, true))).collect()
        };
        Screen { rows: lines.iter().map(row).collect(), x, y }
    }

    fn read(lines: &[&str], x: usize, y: usize) -> InputBox {
        screen(lines, x, y).input_box()
    }

    #[test]
    fn empty_boxes() {
        assert_eq!(read(&["────", "❯\u{a0}~Try \"fix lint errors\"", "────"], 2, 1), InputBox::Empty);
        assert_eq!(read(&["────", "❯", "────"], 2, 1), InputBox::Empty);
        assert_eq!(read(&["", "› ~Ask Codex to do anything"], 2, 1), InputBox::Empty);
        assert_eq!(read(&["  ╭────╮", "  │ ❯  │", "  ╰────╯"], 6, 1), InputBox::Empty);
    }

    #[test]
    fn drafts() {
        assert_eq!(read(&["────", "❯\u{a0}draft one", "  draft two", "────"], 8, 2), InputBox::Draft);
        assert_eq!(read(&["› hello"], 2, 0), InputBox::Draft);
        assert_eq!(read(&["❯\u{a0}  "], 4, 0), InputBox::Draft);
        assert_eq!(read(&["❯", "  two"], 4, 1), InputBox::Draft);
    }

    #[test]
    fn antigravitys_box() {
        assert_eq!(read(&["────", "> ~Auto mode: edits", "────"], 2, 1), InputBox::Empty);
        assert_eq!(read(&["────", "> one", "> quoted", "────"], 5, 2), InputBox::Draft);
        assert_eq!(read(&["a reply", "> quoted"], 2, 1), InputBox::Unknown);
    }

    #[test]
    fn cut_off_or_not_a_box() {
        assert_eq!(read(&["────", "  row 28", "  row 29", "────"], 8, 2), InputBox::CutOff);
        assert_eq!(read(&["────", "! ls", "────"], 4, 1), InputBox::CutOff);
        assert_eq!(read(&["some output", "more"], 0, 1), InputBox::Unknown);
        assert_eq!(read(&[], 0, 5), InputBox::Unknown);
    }

    #[test]
    fn spots_a_draft_already_put_away() {
        assert!(screen(&["   ◐ medium · /effort · draft stashed", "❯ new"], 0, 0).has_stash());
        assert!(screen(&["  ╭───── Stashed ─╮"], 0, 0).has_stash());
        assert!(!screen(&["❯ I stashed the changes"], 0, 0).has_stash());
    }
}
