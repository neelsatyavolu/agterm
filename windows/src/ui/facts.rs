//! What takes longer to find out about a tab, on its own thread: which conversation it's in, what
//! that has cost, and how many lines changed since its agent started.

use crate::changes::{Baseline, Repo};
use crate::conversations::{same_folder, Finder, PiReport, Running};
use crate::usage::{Meter, Usage};
use crate::{claude, open_code, prices, records};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const EVERY: Duration = Duration::from_secs(2);
/// Quiet tabs are looked at this often: you may have changed files yourself.
const QUIET: Duration = Duration::from_secs(15);
/// WSL's files are slow to reach from here, so its conversations are read this often.
const WSL_EVERY: Duration = Duration::from_secs(8);

/// Agents that keep their conversations in a database.
const DATABASES: [&str; 3] = ["opencode", "kilo", "agy"];

#[derive(Clone, Debug, Default)]
pub struct Watch {
    pub tab_id: String,
    pub agent: Option<&'static str>,
    pub cwd: Option<String>,
    pub distro: Option<String>,
    /// Claude's, from its own record.
    pub conversation: Option<String>,
    pub running: Option<Running>,
    pub home: PathBuf,
    pub last_output: Option<Instant>,
    /// When Return was last pressed in it.
    pub returns: Vec<u64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub conversation: Option<String>,
    /// Its file (Grok: its folder).
    pub path: Option<PathBuf>,
    pub usage: Option<Usage>,
    pub added: usize,
    pub removed: usize,
    /// Where the agent's changes are counted from.
    pub start: Option<(Repo, Baseline)>,
}

#[derive(Default)]
pub struct FactFinder {
    pub watch: Mutex<Vec<Watch>>,
    pub found: Mutex<HashMap<String, Facts>>,
}

/// What the thread remembers about a tab between looks.
struct Seen {
    agent: &'static str,
    started: u64,
    looked: Option<Instant>,
    read: Option<Instant>,
}

impl FactFinder {
    pub fn start(repaint: Arc<dyn Fn() + Send + Sync>) -> Arc<FactFinder> {
        prices::keep_current();
        let finder = Arc::new(FactFinder::default());
        let me = finder.clone();
        std::thread::Builder::new().name("tab-facts".into()).spawn(move || {
            let (mut seen, mut conversations, mut meter) = (HashMap::new(), Finder::default(), Meter::default());
            loop {
                let watch = me.watch.lock().unwrap().clone();
                if me.look(&watch, &mut seen, &mut conversations, &mut meter) {
                    repaint();
                }
                std::thread::sleep(EVERY);
            }
        }).expect("facts thread");
        finder
    }

    /// True when something changed.
    fn look(&self, watch: &[Watch], seen: &mut HashMap<String, Seen>, conversations: &mut Finder, meter: &mut Meter) -> bool {
        let before = self.found.lock().unwrap().clone();
        let mut found: HashMap<String, Facts> = HashMap::new();
        let mut open: Vec<PathBuf> = Vec::new();
        for w in watch {
            let Some(agent) = w.agent else {
                seen.remove(&w.tab_id);
                continue;
            };
            let started = w.running.as_ref().map_or(0, |r| r.start);
            let same = seen.get(&w.tab_id).is_some_and(|s| s.agent == agent && s.started == started);
            let mut facts = before.get(&w.tab_id).cloned().filter(|_| same).unwrap_or_default();
            if !same {
                seen.insert(w.tab_id.clone(), Seen { agent, started, looked: None, read: None });
                facts.start = w.cwd.as_deref().and_then(|cwd| Repo::find(cwd, w.distro.as_deref()).ok()).map(|repo| { let start = repo.baseline(); (repo, start) });
            }
            let looked = seen.get(&w.tab_id).and_then(|s| s.looked);
            let due = looked.is_none_or(|at| at.elapsed() > QUIET || w.last_output.is_some_and(|o| o > at));
            if due {
                if let Some(state) = seen.get_mut(&w.tab_id) {
                    state.looked = Some(Instant::now());
                }
                // Conversations say what their agent changed; git also sees other tabs' work.
                let counted = matches!(agent, "claude" | "codex") || facts.usage.as_ref().is_some_and(|u| u.lines.is_some());
                if let Some((repo, start)) = facts.start.as_ref().filter(|_| !counted) {
                    (facts.added, facts.removed) = repo.since(start);
                }
            }
            let read = seen.get(&w.tab_id).and_then(|s| s.read);
            if w.distro.is_none() || (due && read.is_none_or(|at| at.elapsed() > WSL_EVERY)) {
                if let Some(state) = seen.get_mut(&w.tab_id) {
                    state.read = Some(Instant::now());
                }
                let taken: HashSet<String> = found.values().chain(before.iter().filter(|(id, _)| **id != w.tab_id).map(|(_, f)| f)).filter_map(|f| f.conversation.clone()).collect();
                let running = w.running.as_ref().map(|mine| {
                    let rivals = watch.iter().filter(|o| o.tab_id != w.tab_id && o.agent == w.agent && o.distro == w.distro);
                    let rivals = rivals.filter_map(|o| o.running.as_ref().filter(|r| same_folder(&r.cwd, &mine.cwd)).map(|r| r.with_start(&o.returns)));
                    Running { returns: mine.with_start(&w.returns), rivals: rivals.collect(), ..mine.clone() }
                });
                let pi = running.as_ref().filter(|_| agent == "pi").and_then(|r| {
                    let record = crate::paths::pi_record(&w.tab_id, w.distro.as_ref().map(|_| w.home.as_path()));
                    PiReport::read(&record, r)
                });
                let file = match (&w.conversation, &running) {
                    _ if pi.is_some() => pi.as_ref().and_then(|report| report.conversation(w.distro.as_deref())).map(|c| (c.id, c.path)),
                    (Some(id), _) if agent == "claude" => claude::transcript(&w.home, id).map(|p| (id.clone(), p)),
                    (_, Some(running)) if DATABASES.contains(&agent) => match agent {
                        "agy" => records::antigravity(&w.home, running, &taken),
                        _ => open_code::find(agent, &w.home, running, &taken),
                    }.map(|c| (c.id, c.path)),
                    (_, Some(running)) => conversations.find(agent, &w.home, running, &taken).map(|c| (c.id, c.path)),
                    _ => None,
                };
                if let Some((id, path)) = file {
                    let usage = if DATABASES.contains(&agent) { meter.stored(agent, &path, &id) } else { meter.read(agent, &path) };
                    if facts.conversation.as_ref() != Some(&id) {
                        (facts.added, facts.removed) = (0, 0);
                    }
                    if let Some((added, removed)) = usage.as_ref().and_then(|u| u.lines) {
                        (facts.added, facts.removed) = (added as usize, removed as usize);
                    }
                    // Busy for a moment: what it read last still holds.
                    facts.usage = usage.or(facts.usage.take().filter(|_| facts.conversation.as_ref() == Some(&id)));
                    (facts.conversation, facts.path) = (Some(id), Some(path));
                } else if pi.is_some() {
                    // A new or in-memory session must not keep showing the old conversation.
                    facts.conversation = None;
                    facts.path = None;
                    facts.usage = None;
                    (facts.added, facts.removed) = (0, 0);
                }
                if let Some(report) = pi {
                    let usage = facts.usage.get_or_insert_default();
                    if report.model.is_some() {
                        usage.model = report.model;
                    }
                    usage.context = report.used.zip(report.window).filter(|(_, limit)| *limit > 0);
                }
            }
            open.extend(facts.path.clone());
            found.insert(w.tab_id.clone(), facts);
        }
        meter.keep(&open);
        seen.retain(|id, _| watch.iter().any(|w| &w.tab_id == id));
        let changed = before != found;
        *self.found.lock().unwrap() = found;
        changed
    }
}
