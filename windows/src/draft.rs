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

/// Has text that isn't a placeholder.
fn is_written(cells: &[(char, bool)]) -> bool {
    cells.iter().any(|(c, dim)| !is_blank(*c) && !dim)
}

fn starts_with_rule(row: &Row) -> bool {
    row.iter().find(|(c, _)| !is_blank(*c)).is_some_and(|(c, _)| "─━╭┌".contains(*c))
}

impl Screen {
    /// Pi has no prompt glyph. Only a blank line at column zero between
    /// the two editor rules is safe for starting a message.
    pub fn pi_editor(&self) -> InputBox {
        let rule = |row: &Row| row.len() >= 5 && row.iter().all(|(c, _)| *c == '─');
        let Some(row) = self.rows.get(self.y) else { return InputBox::Unknown };
        if self.y == 0 || rule(row) || !self.rows.get(self.y + 1).is_some_and(rule) {
            return InputBox::Unknown;
        }
        if !rule(&self.rows[self.y - 1]) {
            // After pasting, a wrapped message may span several rows.
            // Pi inserts an up arrow and a row count when the first lines scroll away.
            let top = |r: &Row| rule(r) || r.iter().take(5).map(|c| c.0).eq("─── ↑".chars());
            return if self.rows[..self.y].iter().any(top) { InputBox::Draft } else { InputBox::Unknown };
        }
        if self.x != 0 || row.iter().any(|(c, _)| !matches!(c, ' ' | '\0')) { InputBox::Draft } else { InputBox::Empty }
    }

    /// What's in `agent`'s box.
    pub fn read(&self, agent: &str) -> InputBox {
        match agent {
            "omp" => self.omp_box(),
            "opencode" => self.open_code_box(),
            _ => self.input_box(),
        }
    }

    // omp's box, which has a shape you choose; a hint can fill the right half of an empty one:
    //
    //     ──────────────        ╭── π > model ──╮
    //     ❯        ⇧⇥ hint      ╰─     ⇧⇥ hint ─╯
    //     ──────────────
    fn omp_box(&self) -> InputBox {
        let Some(row) = self.rows.get(self.y) else { return InputBox::Unknown };
        let starts = |mark: &str| mark.chars().zip(row.iter()).filter(|(m, (c, _))| m == c).count() == mark.chars().count();
        let start = if starts("╰─ ") { 3 } else if starts("❯") { 2 } else { 0 };
        // Further down a draft of several lines, or in a list or question of its own.
        if start == 0 || self.y == 0 || self.rows[self.y - 1].first().is_some_and(|c| c.0 == '│') {
            return InputBox::CutOff;
        }
        if self.x > start || !row.iter().skip(start).take(12).all(|(c, _)| is_blank(*c)) {
            return InputBox::Draft;
        }
        let below = self.rows.get(self.y + 1);
        let ends = below.is_none_or(|r| r.iter().all(|(c, _)| is_blank(*c)) || start == 2 && starts_with_rule(r));
        if ends { InputBox::Empty } else { InputBox::Draft }
    }

    // OpenCode's box has no prompt mark; its placeholder is only grey:
    //
    //     ┃  Ask anything... "Fix broken tests"
    //     ┃
    //     ┃  Build · model
    //     ╹▀▀▀▀▀
    fn open_code_box(&self) -> InputBox {
        let border = |row: &Row| row.iter().position(|(c, _)| !matches!(c, ' ' | '\0')).filter(|at| row[*at].0 == '┃');
        let Some(edge) = self.rows.get(self.y).and_then(border) else { return InputBox::Unknown };
        let end = self.rows[self.y..].iter().find(|r| border(r) != Some(edge));
        if end.and_then(|r| r.get(edge)).is_none_or(|(c, _)| *c != '╹') {
            return InputBox::Unknown;
        }
        let text = |y: usize| self.rows[y].iter().skip(edge + 1).map(|(c, _)| *c).collect::<String>().trim_matches(is_blank).to_string();
        if self.x != edge + 3 || self.y == 0 || !text(self.y - 1).is_empty() {
            return InputBox::Draft;
        }
        let written = text(self.y);
        if written.starts_with("Ask anything") || written.is_empty() && text(self.y + 1).is_empty() { InputBox::Empty } else { InputBox::Draft }
    }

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
            if y != self.y || self.x > first + 2 || is_written(&row[first + 1..]) || self.is_written_below(y) {
                return InputBox::Draft;
            }
            return InputBox::Empty;
        }
        InputBox::Unknown
    }

    /// A draft can start with an empty line and have the cursor on it: look on, to the box's bottom
    /// line, or in Codex's box, which has none, to the first empty line.
    fn is_written_below(&self, y: usize) -> bool {
        let bordered = y > 0 && starts_with_rule(&self.rows[y - 1]);
        for row in &self.rows[y + 1..] {
            match row.iter().find(|(c, _)| !is_blank(*c)) {
                None if bordered => {}
                None => return false,
                Some((c, _)) if "─━╭┌╰└".contains(*c) => return false,
                Some(_) if is_written(row) => return true,
                Some(_) => {}
            }
        }
        false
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

    #[test]
    fn omps_and_open_codes_boxes() {
        let omp = |lines: &[&str], x, y| screen(lines, x, y).read("omp");
        assert_eq!(omp(&["────────", "❯             ⇧⇥ to change", "────────"], 2, 1), InputBox::Empty);
        assert_eq!(omp(&["────────", "❯ hello", "────────"], 7, 1), InputBox::Draft);
        assert_eq!(omp(&["╭── π ──╮", "╰─               ⇧⇥ hint ─╯", ""], 3, 1), InputBox::Empty);
        assert_eq!(omp(&["╭── π ──╮", "╰─ hello         ⇧⇥ hint ─╯", ""], 8, 1), InputBox::Draft);
        assert_eq!(omp(&["│ one", "╰─ two"], 6, 1), InputBox::CutOff);
        let oc = |lines: &[&str], x, y| screen(&[lines, &["  ┃  Build · model", "  ╹▀▀▀"]].concat(), x, y).read("opencode");
        assert_eq!(oc(&["  ┃", "  ┃", "  ┃"], 5, 1), InputBox::Empty);
        assert_eq!(oc(&["  ┃", "  ┃  Ask anything... \"Fix\"", "  ┃"], 5, 1), InputBox::Empty);
        assert_eq!(oc(&["  ┃", "  ┃  hello", "  ┃"], 5, 1), InputBox::Draft);
        assert_eq!(oc(&["  ┃", "  ┃  hello", "  ┃  you"], 5, 2), InputBox::Draft);
        assert_eq!(oc(&["  Search", "  ┃", "  ┃"], 5, 0), InputBox::Unknown);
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
    fn a_draft_under_an_empty_first_line() {
        assert_eq!(read(&["────", "❯ ", "", "  unfinished", "────"], 2, 1), InputBox::Draft);
        assert_eq!(read(&["", "› ", "  unfinished", "", "  ? for shortcuts"], 2, 1), InputBox::Draft);
        assert_eq!(read(&["", "› ~Ask Codex", "", "  ? for shortcuts"], 2, 1), InputBox::Empty);
        assert_eq!(read(&["  ╭───╮", "  │ ❯  │", "  ╰───╯", "  shift+tab mode"], 6, 1), InputBox::Empty);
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
