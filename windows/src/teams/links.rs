//! Pairing with another of your computers without a code (docs/my-machines.md): one asks through
//! agterm Teams, you click Allow on the other, and its pairing code comes back sealed so only the
//! one that asked can read it (`link_seal`). After that nothing goes through the server.

use super::machines::Machines;
use crate::worker;
use agterm_worker::link_seal::{match_code, seal, Asker};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long the other computer has to answer, as the server allows.
const TIMEOUT: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_secs(2);
/// How long the listed computers stay fresh while Settings shows them.
const FRESH: Duration = Duration::from_secs(30);
const WORKER_START: Duration = Duration::from_secs(20);

#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub system: String,
}

/// This PC asks another computer.
#[derive(Clone, Debug, PartialEq)]
pub enum Asking {
    Waiting { id: u64, name: String, code: String },
    Failed { name: String, error: String },
    /// Its pairing code, for the window to save.
    Paired { computer: Computer, code: String },
}

/// Another computer asks to use this PC.
pub struct Request {
    pub name: String,
    pub code: String,
    pub until: Instant,
    reply: SyncSender<bool>,
}

impl Request {
    pub fn answer(&self, allowed: bool) {
        let _ = self.reply.try_send(allowed);
    }
}

#[derive(Default)]
pub struct Links {
    computers: Mutex<Vec<Computer>>,
    looked: Mutex<Option<Instant>>,
    looking: AtomicBool,
    pub asking: Mutex<Option<Asking>>,
    /// Oldest first; the window shows one at a time.
    pub requests: Mutex<Vec<Request>>,
}

impl Links {
    pub fn computers(&self) -> Vec<Computer> {
        self.computers.lock().unwrap().clone()
    }

    #[doc(hidden)]
    pub fn set_computers(&self, list: Vec<Computer>) {
        *self.looked.lock().unwrap() = Some(Instant::now() + Duration::from_secs(3600));
        *self.computers.lock().unwrap() = list;
    }

    pub fn add_request(&self, name: &str, key: &str) -> std::sync::mpsc::Receiver<bool> {
        let (reply, answer) = sync_channel(1);
        self.requests.lock().unwrap().push(Request { name: name.into(), code: match_code(key), until: Instant::now() + TIMEOUT, reply });
        answer
    }

    fn is_waiting(&self, asked: u64) -> bool {
        matches!(&*self.asking.lock().unwrap(), Some(Asking::Waiting { id, .. }) if *id == asked)
    }

    /// Replaces `asked`'s wait, unless it was cancelled.
    fn finish(&self, asked: u64, state: Asking) {
        let mut asking = self.asking.lock().unwrap();
        if matches!(&*asking, Some(Asking::Waiting { id, .. }) if *id == asked) {
            *asking = Some(state);
        }
    }
}

impl Machines {
    /// Looks up your other computers in the background, unless that was just done.
    pub fn refresh_computers(self: &Arc<Self>, repaint: Arc<dyn Fn() + Send + Sync>) {
        let fresh = self.links.looked.lock().unwrap().is_some_and(|t| t.checked_duration_since(Instant::now()).is_some() || t.elapsed() < FRESH);
        if fresh || self.links.looking.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        std::thread::spawn(move || {
            let list = me.call("GET", "/api/me/computers", None).ok();
            *me.links.computers.lock().unwrap() =
                list.and_then(|d| serde_json::from_value(d["computers"].clone()).ok()).unwrap_or_default();
            *me.links.looked.lock().unwrap() = Some(Instant::now());
            me.links.looking.store(false, Ordering::SeqCst);
            repaint();
        });
    }

    /// Asks `computer` for its pairing code; `links.asking` says how it's going.
    pub fn ask_to_link(self: &Arc<Self>, computer: Computer, repaint: Arc<dyn Fn() + Send + Sync>) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let failed = |error: String| Asking::Failed { name: computer.name.clone(), error };
        let asker = match Asker::new().and_then(|a| Ok((a.public_key()?, a))) {
            Ok(asker) => asker,
            Err(e) => return *self.links.asking.lock().unwrap() = Some(failed(e.to_string())),
        };
        let (key, asker) = asker;
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        *self.links.asking.lock().unwrap() = Some(Asking::Waiting { id, name: computer.name.clone(), code: match_code(&key) });
        let me = self.clone();
        std::thread::spawn(move || {
            let result = me.pairing_code_from(&computer, id, &key).and_then(|sealed| {
                asker.open(&sealed).ok_or_else(|| "Its answer couldn't be read. Update agterm on both computers and try again.".into())
            });
            let state = match result {
                Ok(code) => Asking::Paired { computer, code },
                Err(error) => Asking::Failed { name: computer.name, error },
            };
            me.links.finish(id, state);
            repaint();
        });
    }

    fn pairing_code_from(&self, computer: &Computer, asked: u64, key: &str) -> Result<String, String> {
        let created = self.call("POST", &format!("/api/me/computers/{}/link", computer.id), Some(&json!({"key": key})))?;
        let path = format!("/api/me/session-requests/{}", created["id"].as_str().ok_or("agterm Teams didn't return a request id.")?);
        let started = Instant::now();
        while started.elapsed() < TIMEOUT && self.links.is_waiting(asked) {
            std::thread::sleep(POLL);
            let state = self.call("GET", &path, None)?;
            match state["status"].as_str() {
                Some("answered") => return Ok(state["answer"].as_str().unwrap_or("").to_string()),
                Some("failed") => return Err(state["error"].as_str().unwrap_or("It didn't allow the connection.").to_string()),
                _ => {}
            }
        }
        Err(format!("Nobody clicked Allow on {}. Try again when you're at it.", computer.name))
    }

    /// Another computer asks to use this PC: waits for you to answer in the window, then for the
    /// worker it turned on, and seals the pairing code to `key`.
    pub(super) fn allow_link(&self, from: &str, key: &str) -> Result<String, String> {
        let answer = self.links.add_request(from, key);
        self.hub.wake();
        match answer.recv_timeout(TIMEOUT) {
            Ok(true) => {}
            Ok(false) => return Err(format!("It wasn't allowed on {}.", super::account::computer_name())),
            Err(_) => return Err("Nobody answered in time.".into()),
        }
        let started = Instant::now();
        while !worker::is_running() {
            if started.elapsed() > WORKER_START {
                return Err("agterm on that PC couldn't start answering other computers. Look in its Settings, Computers.".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        seal(&worker::pairing_code()?, key).ok_or_else(|| "The other computer sent a key this one can't read.".into())
    }
}

type Linked = std::collections::BTreeMap<String, String>;

/// Your computers that aren't paired yet. Pairings are kept by name, and two computers can have the
/// same one: `linked` has the paired name of each computer connected through your account, by its
/// id. Same rules as `LinkedNames.swift`.
pub fn unpaired(computers: &[Computer], paired: &[String], linked: &Linked) -> Vec<Computer> {
    let is_paired = |c: &Computer| {
        if linked.get(&c.id).is_some_and(|name| paired.contains(name)) {
            return true;
        }
        // Paired, unless that name belongs to another computer that is here too.
        paired.iter().find(|name| name.eq_ignore_ascii_case(&c.name))
            .is_some_and(|name| !computers.iter().any(|o| o.id != c.id && linked.get(&o.id) == Some(name)))
    };
    computers.iter().filter(|c| !is_paired(c)).cloned().collect()
}

/// Whether `name` is the pairing of a computer other than `id`.
pub fn is_anothers(name: &str, id: &str, linked: &Linked) -> bool {
    linked.get(id).is_none_or(|n| n != name) && linked.values().any(|n| n == name)
}

/// What the other computers list this one as.
pub fn describe() -> Value {
    json!({"system": "windows"})
}

#[cfg(test)]
mod tests {
    use super::*;

    fn computer(id: &str, name: &str) -> Computer {
        Computer { id: id.into(), name: name.into(), system: "mac".into() }
    }

    #[test]
    fn paired_computers_are_not_offered_again() {
        let all = [computer("mm-1", "Studio"), computer("mm-2", "Air"), computer("mm-3", "Old name")];
        let linked = std::collections::BTreeMap::from([("mm-3".to_string(), "New name".to_string())]);
        let left = unpaired(&all, &["studio".into(), "New name".into()], &linked);
        assert_eq!(left, [computer("mm-2", "Air")]);
        assert_eq!(unpaired(&all, &[], &linked).len(), 3, "removed ones come back");
    }

    #[test]
    fn a_cancelled_question_stays_cancelled() {
        let links = Links::default();
        let waiting = |id| Asking::Waiting { id, name: "A".into(), code: "C".into() };
        *links.asking.lock().unwrap() = Some(waiting(1));
        links.finish(1, Asking::Failed { name: "A".into(), error: "e".into() });
        assert!(matches!(*links.asking.lock().unwrap(), Some(Asking::Failed { .. })));
        *links.asking.lock().unwrap() = Some(waiting(2));
        links.finish(1, Asking::Paired { computer: computer("mm-1", "A"), code: "x".into() });
        assert_eq!(*links.asking.lock().unwrap(), Some(waiting(2)));
        *links.asking.lock().unwrap() = None;
        links.finish(2, Asking::Paired { computer: computer("mm-1", "A"), code: "x".into() });
        assert_eq!(*links.asking.lock().unwrap(), None);
    }

    /// The PC's half of `scripts/link-check.sh`, against its local server: says yes to one
    /// computer, then asks the Mac there.
    #[test]
    #[ignore = "needs the script's server"]
    fn links_with_a_mac() {
        use super::super::account::Account;
        let machines = Machines::new(Account::load(None, None), crate::hub::Hub::new(), None, true);
        machines.start();
        let deadline = Instant::now() + Duration::from_secs(60);
        while machines.links.requests.lock().unwrap().is_empty() {
            assert!(Instant::now() < deadline, "nobody asked");
            std::thread::sleep(Duration::from_millis(100));
        }
        let request = machines.links.requests.lock().unwrap().remove(0);
        println!("link: pc: {} asked with {}", request.name, request.code);
        request.answer(true);
        let quiet: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        machines.refresh_computers(quiet.clone());
        let mac = loop {
            assert!(Instant::now() < deadline, "the Mac isn't listed");
            if let Some(mac) = machines.links.computers().into_iter().find(|c| c.name == "check-mac") {
                break mac;
            }
            std::thread::sleep(Duration::from_millis(100));
        };
        assert_eq!(mac.system, "mac");
        machines.ask_to_link(mac, quiet);
        let code = loop {
            assert!(Instant::now() < deadline, "the Mac didn't answer");
            let asking = machines.links.asking.lock().unwrap().clone();
            match asking {
                Some(Asking::Paired { code, .. }) => break code,
                Some(Asking::Failed { error, .. }) => panic!("{error}"),
                _ => std::thread::sleep(Duration::from_millis(100)),
            }
        };
        assert_eq!(agterm_worker::config::parse_code(&code).unwrap().name, "check-mac");
        println!("link: pc: the Mac's code arrived: ok");
    }

    #[test]
    fn two_computers_with_one_name() {
        let all = [computer("mm-1", "Mac"), computer("mm-2", "Mac")];
        let linked = std::collections::BTreeMap::from([("mm-1".to_string(), "Mac".to_string())]);
        assert_eq!(unpaired(&all, &["Mac".into()], &linked), [computer("mm-2", "Mac")]);
        assert!(is_anothers("Mac", "mm-2", &linked) && !is_anothers("Mac", "mm-1", &linked));
        assert!(unpaired(&[computer("mm-9", "Mac")], &["Mac".into()], &linked).is_empty(), "signed in again");
    }

    #[test]
    fn a_request_is_answered_once() {
        let links = Links::default();
        let answer = links.add_request("Mac", "key");
        let request = links.requests.lock().unwrap().remove(0);
        assert_eq!(request.code, match_code("key"));
        request.answer(true);
        request.answer(false);
        assert_eq!(answer.recv(), Ok(true));
    }
}
