//! Reading git's diffs. A port of `Sources/AgTermCore/Review/GitDiff.swift`.

#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileChange {
    pub path: String,
    /// The name before a rename.
    pub old_path: Option<String>,
    pub added: usize,
    pub removed: usize,
    pub binary: bool,
    /// Not known to git yet; shown as all added.
    pub untracked: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Hunk,
    Context,
    Added,
    Removed,
    Note,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub kind: Kind,
    pub text: String,
    /// Its number in the file: the new one, or the old one for a removed line.
    pub number: Option<usize>,
}

/// One file's diff, cut at a line limit so a huge file can't stall the panel.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Document {
    pub lines: Vec<Line>,
    pub truncated: bool,
}

pub fn note(text: &str) -> Document {
    Document { lines: vec![Line { kind: Kind::Note, text: text.into(), number: None }], truncated: false }
}

/// `git diff --numstat -z -M`: `added\tremoved\tpath\0`, or for a rename
/// `added\tremoved\t\0old\0new\0`. Binary files say `-` for both counts.
pub fn parse_numstat(output: &str) -> Vec<FileChange> {
    let mut files = Vec::new();
    let mut tokens = output.split('\0');
    while let Some(token) = tokens.next() {
        let parts: Vec<&str> = token.splitn(3, '\t').collect();
        let [added, removed, path] = parts[..] else { continue };
        let change = FileChange { added: added.parse().unwrap_or(0), removed: removed.parse().unwrap_or(0), binary: added == "-", ..FileChange::default() };
        if path.is_empty() {
            let (Some(old), Some(new)) = (tokens.next(), tokens.next()) else { break };
            files.push(FileChange { path: new.into(), old_path: Some(old.into()), ..change });
        } else {
            files.push(FileChange { path: path.into(), ..change });
        }
    }
    files
}

/// `@@ -12,7 +12,8 @@` → (12, 12).
fn hunk_starts(header: &str) -> (usize, usize) {
    let start = |marker: char| {
        let word = header.split(' ').find(|w| w.starts_with(marker)).unwrap_or("");
        word.trim_start_matches(marker).split(',').next().and_then(|n| n.parse().ok()).unwrap_or(0)
    };
    (start('-'), start('+'))
}

/// A unified diff as numbered lines, without the file headers.
pub fn parse_patch(patch: &str, max_lines: usize) -> Document {
    let (mut lines, mut old, mut new, mut in_hunk) = (Vec::new(), 0, 0, false);
    for raw in patch.split('\n') {
        if raw.starts_with("diff --git ") {
            in_hunk = false;
            continue;
        }
        if !in_hunk && raw.starts_with("Binary files ") {
            return note("Binary file");
        }
        if raw.starts_with("@@") {
            (old, new) = hunk_starts(raw);
            in_hunk = true;
        } else if !in_hunk || raw.is_empty() {
            continue;
        }
        if lines.len() >= max_lines {
            return Document { lines, truncated: true };
        }
        let rest = raw.get(1..).unwrap_or("").trim_end_matches('\r').to_string();
        lines.push(match raw.as_bytes()[0] {
            b'@' => Line { kind: Kind::Hunk, text: raw.trim_end_matches('\r').into(), number: None },
            b'+' => Line { kind: Kind::Added, text: rest, number: Some(new) },
            b'-' => Line { kind: Kind::Removed, text: rest, number: Some(old) },
            b'\\' => Line { kind: Kind::Note, text: rest.trim().into(), number: None },
            _ => Line { kind: Kind::Context, text: rest, number: Some(new) },
        });
        old += usize::from(matches!(raw.as_bytes()[0], b'-' | b' '));
        new += usize::from(matches!(raw.as_bytes()[0], b'+' | b' '));
    }
    Document { lines, truncated: false }
}

/// A file git doesn't track yet, as one hunk of added lines.
pub fn new_file(content: &str, max_lines: usize) -> Document {
    let count = content.lines().count();
    let head = Line { kind: Kind::Hunk, text: format!("New file, {count} line{}", if count == 1 { "" } else { "s" }), number: None };
    let added = content.lines().enumerate().map(|(i, l)| Line { kind: Kind::Added, text: l.into(), number: Some(i + 1) });
    Document { lines: std::iter::once(head).chain(added).take(max_lines).collect(), truncated: count >= max_lines }
}

pub fn count_lines(data: &[u8]) -> usize {
    if data.is_empty() || data.contains(&0) {
        return 0;
    }
    data.iter().filter(|b| **b == b'\n').count() + usize::from(data.last() != Some(&b'\n'))
}

/// The branch a feature branch is compared with: origin's default, else a local main or master.
pub fn default_branch(origin_head: Option<&str>, locals: &[&str]) -> Option<String> {
    let origin = origin_head.and_then(|h| h.trim().strip_prefix("refs/remotes/")).filter(|h| !h.is_empty());
    origin.map(String::from).or_else(|| ["main", "master"].into_iter().find(|b| locals.contains(b)).map(String::from))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numstat_with_renames_and_binaries() {
        let files = parse_numstat("3\t1\tsrc/a b.rs\0-\t-\tlogo.png\x000\t0\t\0old.rs\0new.rs\0");
        assert_eq!(files.len(), 3);
        assert_eq!((files[0].path.as_str(), files[0].added, files[0].removed), ("src/a b.rs", 3, 1));
        assert!(files[1].binary);
        assert_eq!((files[2].path.as_str(), files[2].old_path.as_deref()), ("new.rs", Some("old.rs")));
    }

    #[test]
    fn numbers_a_patch() {
        let patch = "diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -10,3 +10,3 @@ fn main\n same\n-old\r\n+new\r\n end\n\\ No newline at end of file\n";
        let doc = parse_patch(patch, 100);
        let rows: Vec<_> = doc.lines.iter().map(|l| (l.kind, l.text.as_str(), l.number)).collect();
        assert_eq!(rows[1..], [(Kind::Context, "same", Some(10)), (Kind::Removed, "old", Some(11)), (Kind::Added, "new", Some(11)), (Kind::Context, "end", Some(12)), (Kind::Note, "No newline at end of file", None)]);
        assert!(parse_patch(patch, 2).truncated);
    }

    #[test]
    fn counts_and_picks_branches() {
        assert_eq!((count_lines(b"a\nb"), count_lines(b"a\n"), count_lines(b""), count_lines(b"a\0\n")), (2, 1, 0, 0));
        assert_eq!(default_branch(Some("refs/remotes/origin/dev\n"), &["main"]).as_deref(), Some("origin/dev"));
        assert_eq!(default_branch(None, &["master"]).as_deref(), Some("master"));
        assert_eq!(default_branch(None, &[]), None);
        assert_eq!(new_file("a\nb\n", 10).lines.len(), 3);
    }
}
