//! This PC's tabs shown on a paired Mac as if they were its own (docs/pc-tabs.md). The worker
//! (`agterm.exe --worker`) answers the Mac: it asks the window what tabs there are, over the same
//! local socket agents use, and passes a tab's screen straight from the sessions helper. Nothing
//! here runs on a timer unless a Mac is looking.

use crate::hub::{Hub, TabInfo, UiRequest};
use crate::sessions::{self, connect, read_frame, write_frame, Request, Size, EXITED, INPUT, OUTPUT, RESIZE, SIZE};
use crate::{iso, model_name, paths, rpc, wire};
use agterm_worker::exec::Event;
use agterm_worker::tabs::{Attached, Tabs};
use agterm_worker::wire::Message;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

type Params = Map<String, Value>;

/// How long `window.tabs` waits for something to change, and how often it looks meanwhile.
const HOLD: Duration = Duration::from_secs(25);
const LOOK: Duration = Duration::from_millis(300);
/// How long the window may take to start when a Mac opens this PC with agterm closed.
const WINDOW_START: Duration = Duration::from_secs(15);

// MARK: In the window

/// Answers the calls the worker makes for a Mac; None for any other method.
pub fn serve(hub: &Hub, method: &str, p: &Params) -> Option<Result<Value, String>> {
    let text = |k: &str| p.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let tab = || text("tab_id").filter(|id| hub.tab(id).is_some()).ok_or_else(|| "That tab just closed.".to_string());
    let asked = |request: Result<UiRequest, String>| request.and_then(|r| hub.ask_ui(r)).map(|id| json!({ "tab_id": id }));
    Some(match method {
        "window.tabs" => Ok(changed(hub, p.get("after").and_then(Value::as_str))),
        "window.new" => asked(Ok(UiRequest::New { like: text("like"), profile: text("profile"), command: text("command") })),
        "window.close" => tab().and_then(|tab_id| close(hub, tab_id, p.get("force") == Some(&json!(true)))),
        "window.seen" => asked(tab().map(|tab_id| UiRequest::Seen { tab_id })),
        _ => return None,
    })
}

/// Closes a tab, or says a program is running in it, so the Mac asks you first. As when you close it
/// here, programs in WSL are only known when they're agents.
fn close(hub: &Hub, tab_id: String, force: bool) -> Result<Value, String> {
    let running = hub.tab(&tab_id).is_some_and(|t| t.agent.is_some() || t.pids.first().is_some_and(|shell| crate::procs::has_children(*shell)));
    if running && !force {
        return Ok(json!({ "tab_id": tab_id, "running": true }));
    }
    hub.ask_ui(UiRequest::Close { tab_id }).map(|id| json!({ "tab_id": id }))
}

/// The tabs, once they differ from the ones stamped `after`; or as they are after a while.
fn changed(hub: &Hub, after: Option<&str>) -> Value {
    let deadline = Instant::now() + HOLD;
    loop {
        let tabs: Vec<Value> = hub.tabs().iter().map(row).collect();
        let stamp: String = Sha256::digest(json!(tabs).to_string()).iter().take(8).map(|b| format!("{b:02x}")).collect();
        if after != Some(stamp.as_str()) || Instant::now() >= deadline {
            let choices = hub.choices.lock().unwrap();
            return json!({ "stamp": stamp, "tabs": tabs, "shells": choices["shells"], "agents": choices["agents"] });
        }
        std::thread::sleep(LOOK);
    }
}

fn row(tab: &TabInfo) -> Value {
    let usage = tab.usage.as_ref();
    json!({
        "tab_id": tab.tab_id, "title": tab.title, "shell": tab.shell, "cwd": tab.cwd, "branch": tab.branch,
        "agent": tab.agent, "status": tab.status.unwrap_or(wire::Status::Idle).wire(), "need": tab.need, "unread": tab.unread,
        "model": usage.and_then(|u| u.model.as_deref()).and_then(model_name::short),
        "tokens": usage.map(|u| u.tokens), "cost_usd": usage.map(|u| u.cost), "cost_is_partial": usage.map(|u| u.partial),
        "added": tab.lines.map(|l| l.0), "removed": tab.lines.map(|l| l.1),
    })
}

// MARK: In the worker

pub struct PcTabs;

impl PcTabs {
    fn window_is_up() -> Result<bool, String> {
        rpc::available(&paths::team_socket())
    }

    /// Opens agterm's window, as you would from the Start menu.
    fn start_window() -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        std::process::Command::new(exe).spawn().map_err(|e| format!("couldn't start agterm: {e}"))?;
        let deadline = Instant::now() + WINDOW_START;
        while !Self::window_is_up()? {
            if Instant::now() > deadline {
                return Err("agterm didn't open on this PC.".into());
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        Ok(())
    }
}

impl Tabs for PcTabs {
    fn build(&self) -> String {
        crate::VERSION.into()
    }

    /// Only this file's calls: a Mac has no business with the rest of the local socket. With
    /// `start`, agterm is opened first if it's closed.
    fn call(&self, method: &str, params: &Params) -> Result<Value, String> {
        if !matches!(method, "window.tabs" | "window.new" | "window.close" | "window.seen") {
            return Err(format!("This agterm doesn't know {method}."));
        }
        if !Self::window_is_up()? {
            if params.get("start") != Some(&json!(true)) {
                return Err("agterm isn't open on this PC.".into());
            }
            Self::start_window()?;
        }
        rpc::call(&paths::team_socket(), method, Value::Object(params.clone()))
    }

    fn attach(&self, id: &str, events: SyncSender<Event>) -> Result<(Value, Box<dyn Attached>), String> {
        let (info, view) = View::open(paths::sessions_socket(), id, events)?;
        Ok((info, Box::new(view)))
    }
}

enum ToTab {
    Input(Vec<u8>),
    Resize(Size),
}

/// One tab on a Mac's screen. Letting go gives the tab back the size it had, if the Mac's is
/// still the one it has.
struct View {
    helper: String,
    id: String,
    viewer: String,
    to_tab: Sender<ToTab>,
    restores_grid: bool,
    sizes: Arc<Mutex<Sizes>>,
    left: Arc<AtomicBool>,
}

#[derive(Default)]
struct Sizes {
    before: Size,
    mine: Option<Size>,
    pending: std::collections::VecDeque<Size>,
}

fn grid(size: &Size) -> Message {
    Message::Resize(json!({"cols": size.cols, "rows": size.lines, "width": 0, "height": 0}))
}

impl Sizes {
    /// A drag can send another resize before the last echo comes back.
    fn changed(&mut self, size: &Size) -> bool {
        if let Some(index) = self.pending.iter().position(|s| s == size) {
            self.pending.drain(..=index);
            if self.mine.is_some() {
                return false;
            }
            // A peer resize reached the Mac while its own resize was in flight.
            // Forward each echo so it draws at the actual grid again.
            if self.pending.is_empty() {
                self.mine = Some(size.clone());
            }
            return true;
        }
        self.before = size.clone();
        self.mine = None;
        true
    }
}

impl View {
    fn open(helper: String, id: &str, events: SyncSender<Event>) -> Result<(Value, View), String> {
        let viewer = uuid::Uuid::new_v4().to_string();
        let request = |op: &str| Request { op: op.into(), id: id.into(), viewer: viewer.clone(), ..Request::default() };
        let (output, reply) = connect(&helper, &request("output")).map_err(|e| e.to_string())?;
        let (input, connected) = connect(&helper, &request("input")).map_err(|e| e.to_string())?;
        let sizes = Arc::new(Mutex::new(Sizes { before: reply.size.clone(), ..Sizes::default() }));
        let left = Arc::new(AtomicBool::new(false));
        let info = json!({"id": id, "pid": reply.pid, "cwd": "", "startedAt": iso::format(iso::now()), "attached": true});

        let (again, socket, shown, gone, name) = (request("output"), helper.clone(), sizes.clone(), left.clone(), id.to_string());
        std::thread::spawn(move || {
            // The snapshot wraps at the PC's columns, even before the Mac types.
            if events.send(Event::Message(grid(&reply.size))).is_err() {
                return;
            }
            let mut output = output;
            loop {
                let frame = read_frame(&mut output);
                if gone.load(Ordering::SeqCst) {
                    return;
                }
                let message = match frame {
                    Ok((OUTPUT, bytes)) => Message::Output(bytes),
                    Ok((SIZE, size)) => {
                        let Ok(size) = serde_json::from_slice::<Size>(&size) else { continue };
                        let mut sizes = shown.lock().unwrap();
                        if !sizes.changed(&size) {
                            continue;
                        }
                        grid(&size)
                    }
                    Ok((EXITED, _)) => break,
                    Ok(_) => continue,
                    // Too far behind: the helper let go, and a new look starts from a fresh screen.
                    Err(_) => match connect(&socket, &again) {
                        Ok((stream, reply)) => {
                            output = stream;
                            let mut sizes = shown.lock().unwrap();
                            sizes.pending.clear();
                            if sizes.mine.as_ref() == Some(&reply.size) {
                                continue;
                            }
                            sizes.changed(&reply.size);
                            grid(&reply.size)
                        }
                        Err(_) => break,
                    },
                };
                if events.send(Event::Message(message)).is_err() {
                    return;
                }
            }
            let _ = events.send(Event::Message(Message::Ended(name)));
        });

        let (to_tab, typed) = channel();
        std::thread::spawn(move || {
            let mut stream = input.into_inner();
            while let Ok(message) = typed.recv() {
                let sent = match message {
                    ToTab::Input(bytes) => write_frame(&mut stream, INPUT, &bytes),
                    ToTab::Resize(size) => write_frame(&mut stream, RESIZE, &serde_json::to_vec(&size).unwrap_or_default()),
                };
                if sent.is_err() {
                    return;
                }
            }
        });
        Ok((info, View { helper, id: id.into(), viewer, to_tab, restores_grid: connected.restores_grid, sizes, left }))
    }

    fn ask(&self, op: &str) -> bool {
        let request = Request { op: op.into(), id: self.id.clone(), viewer: self.viewer.clone(), ..Request::default() };
        sessions::connect(&self.helper, &request).is_ok()
    }
}

impl Attached for View {
    fn input(&self, bytes: Vec<u8>) {
        let _ = self.to_tab.send(ToTab::Input(bytes));
    }

    fn resize(&self, size: &Value) {
        let n = |k: &str| size[k].as_u64().unwrap_or(0).min(u16::MAX.into()) as u16;
        let (cols, lines) = (n("cols"), n("rows"));
        if cols < 2 || lines < 1 {
            return;
        }
        // The Mac sends its view in pixels; the helper wants one cell's.
        let size = Size { cols, lines, width: n("width") / cols, height: n("height") / lines };
        let mut sizes = self.sizes.lock().unwrap();
        if sizes.mine.as_ref().unwrap_or(&sizes.before) == &size {
            return;
        }
        // Old helpers don't echo changes.
        if sizes.pending.len() == 64 {
            sizes.pending.pop_front();
        }
        sizes.pending.push_back(size.clone());
        sizes.mine = Some(size.clone());
        let _ = self.to_tab.send(ToTab::Resize(size));
    }

    fn end(&self) {
        self.ask("end");
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.left.store(true, Ordering::SeqCst);
        let sizes = self.sizes.lock().unwrap();
        let restore = !self.restores_grid && sizes.mine.is_some();
        if restore {
            let _ = self.to_tab.send(ToTab::Resize(sizes.before.clone()));
        }
        let before = sizes.before.clone();
        drop(sizes);
        // Helpers before 1.7 don't know `leave`, and only drop a connection when the tab next prints
        // something. Nudge only a grid we're restoring, never a tab we just watched.
        if !self.ask("leave") && restore && before.lines > 2 {
            for lines in [before.lines - 1, before.lines] {
                let _ = self.to_tab.send(ToTab::Resize(Size { lines, ..before.clone() }));
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::sessions::client::{next, FromShell, Link};
    use crate::sessions::{server::Server, Shell};
    use std::sync::mpsc::{sync_channel, Receiver};

    fn until(events: &Receiver<Event>, mut done: impl FnMut(&Message) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(Event::Message(m)) if done(&m) => return,
                Ok(_) => {}
                Err(_) => panic!("it never came"),
            }
        }
    }

    fn size_of(from: &Receiver<FromShell>) -> Size {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            match next(from, Some(deadline)) {
                Ok(Some(FromShell::Size(size))) => return size,
                Ok(Some(FromShell::Output(_))) => {}
                _ => panic!("no size came"),
            }
        }
    }

    #[test]
    fn a_peer_resize_in_flight_makes_the_following_echo_visible() {
        let peer = Size { cols: 90, lines: 22, width: 8, height: 16 };
        let first = Size { cols: 120, ..peer.clone() };
        let last = Size { cols: 125, ..peer.clone() };
        let mut sizes = Sizes {
            mine: Some(last.clone()),
            pending: [first.clone(), last.clone()].into(),
            ..Sizes::default()
        };
        assert!(sizes.changed(&peer));
        assert!(sizes.changed(&first));
        assert!(sizes.changed(&last));
        assert_eq!(sizes.before, peer, "leaving must still restore the peer's grid");
        assert_eq!(sizes.mine, Some(last));
    }

    #[test]
    fn a_tab_with_a_program_running_stays_until_forced() {
        let hub = Hub::default();
        let mut child = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        hub.update(vec![TabInfo { tab_id: "a".into(), pids: vec![std::process::id()], ..Default::default() }], Default::default());
        let p = json!({"tab_id": "a"});
        let answer = serve(&hub, "window.close", p.as_object().unwrap()).unwrap().unwrap();
        assert_eq!(answer, json!({"tab_id": "a", "running": true}));
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn two_macs_leave_the_pc_at_its_own_size() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s").to_string_lossy().into_owned();
        let _server = Server::start(&name).unwrap();
        let shell = Shell { program: "/bin/sh".into(), env: std::env::vars().collect(), ..Shell::default() };
        let own = Size { cols: 90, lines: 20, width: 8, height: 16 };
        let (window, from_shell) = Link::open(name.clone(), "t", shell, own.clone()).unwrap();
        for reverse in [true, false] {
            let (tx, a) = sync_channel(32);
            let (_, first) = View::open(name.clone(), "t", tx).unwrap();
            first.resize(&json!({"cols":120, "rows":30}));
            assert_eq!(size_of(&from_shell).cols, 120);
            let (tx, _b) = sync_channel(32);
            let (_, second) = View::open(name.clone(), "t", tx).unwrap();
            second.resize(&json!({"cols":160, "rows":40}));
            assert_eq!(size_of(&from_shell).cols, 160);
            until(&a, |m| matches!(m, Message::Resize(s) if s["cols"] == 160));
            if reverse {
                drop(second);
                assert_eq!(size_of(&from_shell).cols, 120);
                until(&a, |m| matches!(m, Message::Resize(s) if s["cols"] == 120));
                drop(first);
            } else {
                drop(first);
                // Wait until the helper has processed the first disconnect.
                std::thread::sleep(Duration::from_millis(50));
                drop(second);
            }
            assert_eq!(size_of(&from_shell), own);
        }
        window.end();
    }

    #[test]
    fn a_mac_shares_a_tab_with_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let name = dir.path().join("s").to_string_lossy().into_owned();
        let _server = Server::start(&name).unwrap();
        let shell = Shell { program: "/bin/sh".into(), env: std::env::vars().collect(), ..Shell::default() };
        let own = Size { cols: 90, lines: 20, width: 8, height: 16 };
        let (window, from_shell) = Link::open(name.clone(), "t", shell, own.clone()).unwrap();
        window.writer()(b"echo before-$((40+2))\r".to_vec());
        std::thread::sleep(Duration::from_millis(400));

        let (events_tx, events) = sync_channel(16);
        let (info, view) = View::open(name.clone(), "t", events_tx).unwrap();
        assert_eq!(info["id"], "t");
        assert!(matches!(events.recv_timeout(Duration::from_secs(3)), Ok(Event::Message(Message::Resize(s)))
            if s["cols"] == 90 && s["rows"] == 20), "the snapshot needs the PC grid before any output");
        let mut seen = String::new();
        until(&events, |m| {
            if let Message::Output(b) = m { seen += &String::from_utf8_lossy(b); }
            seen.contains("before-42")
        });

        view.resize(&json!({"cols": 60, "rows": 10, "width": 600, "height": 200}));
        assert_eq!(size_of(&from_shell), Size { cols: 60, lines: 10, width: 10, height: 20 }, "the window hears of the Mac's size");
        view.input(b"stty size\r".to_vec());
        seen.clear();
        until(&events, |m| {
            if let Message::Output(b) = m { seen += &String::from_utf8_lossy(b); }
            seen.contains("10 60")
        });

        let own = Size { cols: 105, lines: 25, ..own };
        window.resize(own.clone());
        until(&events, |m| matches!(m, Message::Resize(s) if s["cols"] == 105));
        assert_eq!(size_of(&from_shell), own);
        view.resize(&json!({"cols": 61, "rows": 10, "width": 610, "height": 200}));
        assert_eq!(size_of(&from_shell).cols, 61);

        drop(view);
        assert_eq!(size_of(&from_shell), own, "leaving gives the size back");
        let ended = Instant::now();
        while let Ok(event) = events.recv_timeout(Duration::from_secs(5)) {
            drop(event);
        }
        assert!(ended.elapsed() < Duration::from_secs(4), "a quiet tab's connection ends when the Mac leaves");
        window.end();
    }

    #[test]
    fn the_list_waits_for_a_change() {
        let hub = Hub::new();
        let tab = |status| TabInfo { tab_id: "a".into(), title: "T".into(), status: Some(status), ..TabInfo::default() };
        hub.update(vec![tab(wire::Status::Working)], Default::default());
        let first = changed(&hub, None);
        assert_eq!(first["tabs"][0]["status"], "working");
        let later = hub.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            later.update(vec![tab(wire::Status::Done)], Default::default());
        });
        let started = Instant::now();
        let second = changed(&hub, first["stamp"].as_str());
        assert_eq!(second["tabs"][0]["status"], "done");
        assert!(started.elapsed() >= Duration::from_millis(400));
    }

    #[test]
    fn a_mac_cant_reach_other_calls() {
        assert!(PcTabs.call("tabs.type", &Params::new()).is_err());
    }
}
