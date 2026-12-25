//! What Claude Code and Codex used over the last 30 days, by day, model and project: read from
//! their conversation files for the Usage window (the Mac's `UsageScanner` and `UsageReport`).

use crate::usage::{Log, Meter, Turn};
use crate::{iso, prices};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub const DAYS: usize = 30;
const DAY: i64 = 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Totals {
    pub input: u64,
    pub output: u64,
    pub cache: u64,
    pub cost: f64,
    /// Some turns have no price, so `cost` is too low.
    pub partial: bool,
    /// Conversations, not counting subagents.
    pub sessions: usize,
}

impl Totals {
    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache
    }

    fn add(&mut self, turn: &Turn) {
        let [input, output, read, write, hour] = turn.counts;
        self.input += input;
        self.output += output;
        self.cache += read + write + hour;
        match prices::cost(&turn.model, turn.counts, turn.service) {
            Some(cost) => self.cost += cost,
            None => self.partial = true,
        }
    }
}

/// One stretch of time: its totals, then models and projects, the most expensive first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub totals: Totals,
    pub models: Vec<(String, Totals)>,
    pub projects: Vec<(String, Totals)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// Oldest first, today last: `DAYS` of them.
    pub days: Vec<Totals>,
    /// Today's date, in days since 1970.
    pub today: i64,
    summaries: HashMap<usize, Summary>,
    /// Codex's plan limits, as `usage::limits` gives them.
    pub limits: Option<Value>,
}

/// The periods the window offers, in days.
pub const PERIODS: [(usize, &str); 3] = [(1, "Today"), (7, "7 days"), (30, "30 days")];

impl Report {
    pub fn summary(&self, days: usize) -> Summary {
        self.summaries.get(&days).cloned().unwrap_or_default()
    }
}

/// A conversation file that may have turns to count.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub agent: &'static str,
    pub path: PathBuf,
    pub subagent: bool,
}

/// The last part of a folder's path, Windows' or WSL's.
fn project_name(folder: Option<&str>) -> String {
    folder.and_then(|f| f.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next()).filter(|n| !n.is_empty()).unwrap_or("Other").to_string()
}

fn ranked(groups: HashMap<String, Totals>) -> Vec<(String, Totals)> {
    let mut rows: Vec<_> = groups.into_iter().collect();
    rows.sort_by(|(a, x), (b, y)| y.cost.total_cmp(&x.cost).then(y.tokens().cmp(&x.tokens())).then(a.cmp(b)));
    rows
}

/// `offset` is the local clock's, in seconds ahead of UTC. A turn found in several files counts once.
pub fn build(logs: &[(Source, Log)], now: i64, offset: i64) -> Report {
    let today = (now + offset).div_euclid(DAY);
    let mut seen = HashSet::new();
    let mut turns = Vec::new();
    for (source, log) in logs {
        let project = project_name(log.folder.as_deref());
        for turn in &log.turns {
            let age = today - (turn.at + offset).div_euclid(DAY);
            if (0..DAYS as i64).contains(&age) && seen.insert((source.agent, turn.id.as_str())) {
                turns.push((age as usize, source, project.clone(), turn));
            }
        }
    }
    let mut report = Report { days: vec![Totals::default(); DAYS], today, ..Default::default() };
    for (age, _, _, turn) in &turns {
        report.days[DAYS - 1 - age].add(turn);
    }
    for (days, _) in PERIODS {
        let (mut summary, mut models, mut projects) = (Summary::default(), HashMap::<_, Totals>::new(), HashMap::<_, Totals>::new());
        let mut sessions = HashSet::new();
        for (_, source, project, turn) in turns.iter().filter(|(age, ..)| *age < days) {
            summary.totals.add(turn);
            models.entry(turn.model.clone()).or_default().add(turn);
            projects.entry(project.clone()).or_default().add(turn);
            if !source.subagent {
                sessions.insert(&source.path);
            }
        }
        summary.totals.sessions = sessions.len();
        (summary.models, summary.projects) = (ranked(models), ranked(projects));
        report.summaries.insert(days, summary);
    }
    report
}

fn walk(dir: &Path, since: SystemTime, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        // Follows links: a forked Claude session links its subagents' files.
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        if meta.is_dir() {
            // A linked folder could lead back up.
            if entry.file_type().is_ok_and(|t| !t.is_symlink()) {
                walk(&path, since, found);
            }
        } else if path.extension().is_some_and(|e| e == "jsonl") && meta.modified().is_ok_and(|m| m >= since) {
            found.push(path);
        }
    }
}

/// The conversation files under these home folders written to in the last 30 days.
fn sources(homes: &[PathBuf]) -> Vec<Source> {
    let since = SystemTime::now() - Duration::from_secs((DAYS as i64 * DAY) as u64);
    let mut all = Vec::new();
    for home in homes {
        for (agent, folder) in [("claude", ".claude/projects"), ("codex", ".codex/sessions")] {
            let mut found = Vec::new();
            walk(&home.join(folder), since, &mut found);
            found.sort();
            all.extend(found.into_iter().map(|path| Source { agent, subagent: path.components().any(|c| c.as_os_str() == "subagents"), path }));
        }
    }
    all
}

/// Reads those files on several threads, each from where the last scan left it.
pub fn scan(homes: &[PathBuf], meters: &mut Vec<Meter>) -> Report {
    let sources = sources(homes);
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get().div_ceil(2)).min(8);
    meters.resize_with(threads.max(meters.len()), Meter::default);
    let count = meters.len();
    let logs: Vec<(Source, Log)> = std::thread::scope(|scope| {
        let work: Vec<_> = meters.iter_mut().enumerate().map(|(lane, meter)| {
            // A file stays with one meter, so the next scan goes on from its place.
            let mine: Vec<Source> = sources.iter().filter(|s| lane_of(&s.path, count) == lane).cloned().collect();
            scope.spawn(move || mine.into_iter().filter_map(|s| Some((s.clone(), meter.log(s.agent, &s.path)?))).collect::<Vec<_>>())
        }).collect();
        work.into_iter().flat_map(|w| w.join().unwrap_or_default()).collect()
    });
    let limits = meters.iter().filter_map(Meter::limits).max_by_key(|l| l["checked_at"].as_str().map(String::from));
    Report { limits, ..build(&logs, iso::now(), iso::local_offset()) }
}

fn lane_of(path: &Path, lanes: usize) -> usize {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    (hasher.finish() % lanes as u64) as usize
}

/// "38k", "1.2M", "0".
pub fn tokens_text(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..1_000_000 => format!("{}k", (count + 500) / 1_000),
        1_000_000..1_000_000_000 => format!("{:.1}M", count as f64 / 1e6),
        _ => format!("{:.1}B", count as f64 / 1e9),
    }
}

/// "$1.24", "$1.24+" when some turns have no price, "–" when none has.
pub fn cost_text(totals: &Totals) -> String {
    match (totals.cost > 0.0, totals.partial) {
        (false, true) => "–".into(),
        (_, partial) => format!("${:.2}{}", totals.cost, if partial { "+" } else { "" }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(path: &str, subagent: bool) -> Source {
        Source { agent: "claude", path: path.into(), subagent }
    }

    fn turn(id: &str, at: i64, model: &str, input: u64) -> Turn {
        Turn { id: id.into(), at, model: model.into(), counts: [input, 0, 0, 0, 0], ..Turn::default() }
    }

    #[test]
    fn groups_by_local_day_model_and_project_and_counts_a_shared_turn_once() {
        let now = 20_000 * DAY + 3_600; // 1 AM UTC, still yesterday seven hours behind
        let log = |folder: &str, turns| Log { folder: Some(folder.into()), turns };
        let logs = [
            (source("a", false), log("C:\\code\\shop", vec![turn("1", now - 60, "claude-opus-5", 1_000_000), turn("2", now - 2 * DAY, "mystery", 500)])),
            (source("fork", false), log("/home/me/shop", vec![turn("1", now - 60, "claude-opus-5", 1_000_000)])),
            (source("sub", true), log("/home/me/api/", vec![turn("3", now - 60, "claude-opus-5", 2_000_000), turn("4", now - 40 * DAY, "claude-opus-5", 9)])),
        ];
        let report = build(&logs, now, -7 * 3_600);
        assert_eq!((report.today, report.days.len()), (19_999, DAYS));
        assert_eq!(report.days[DAYS - 1].tokens(), 3_000_000);
        assert_eq!(report.days[DAYS - 3].tokens(), 500);
        let today = report.summary(1);
        assert_eq!((today.totals.sessions, today.projects.len()), (1, 2));
        assert_eq!(today.projects[0].0, "api");
        let week = report.summary(7);
        assert!(week.totals.partial && week.models[0].0 == "claude-opus-5" && week.models[1].0 == "mystery");
        assert_eq!(cost_text(&week.models[1].1), "–");
    }

    #[test]
    fn reads_the_files_of_the_last_month() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join(".claude/projects/p/s/subagents");
        std::fs::create_dir_all(&dir).unwrap();
        let line = |id: &str| format!("{}\n", serde_json::json!({"type": "assistant", "cwd": "/x/shop", "timestamp": iso::format(iso::now()), "message": {"id": id, "model": "claude-opus-5", "usage": {"input_tokens": 10, "output_tokens": 5}}}));
        std::fs::write(home.path().join(".claude/projects/p/s.jsonl"), line("a")).unwrap();
        std::fs::write(dir.join("agent-1.jsonl"), line("b")).unwrap();
        let old = std::fs::File::create(dir.join("old.jsonl")).unwrap();
        old.set_modified(SystemTime::now() - Duration::from_secs(40 * DAY as u64)).unwrap();
        let mut meters = Vec::new();
        let first = scan(&[home.path().into()], &mut meters).summary(1);
        assert_eq!((first.totals.tokens(), first.totals.sessions, first.projects[0].0.as_str()), (30, 1, "shop"));
        std::fs::write(home.path().join(".claude/projects/p/s.jsonl"), line("a") + &line("c")).unwrap();
        assert_eq!(scan(&[home.path().into()], &mut meters).summary(1).totals.tokens(), 45);
    }

    #[test]
    fn short_figures() {
        assert_eq!([0, 999, 38_400, 1_240_000, 3_100_000_000].map(tokens_text), ["0", "999", "38k", "1.2M", "3.1B"]);
    }
}
