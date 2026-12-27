//! `AGTERM_SELFTEST=<dir>`: opens tabs for the profiles in AGTERM_SELFTEST_PROFILES (ids, comma
//! separated; default: every native profile; name a WSL distro to test in it), types a few checks into
//! each, calls agterm's socket, screenshots every tab and each part of the window (`scenes`), writes
//! report.json and quits. It uses a private state folder unless AGTERM_STATE_DIR is set.

use super::app::App;
use super::selftest_chat;
use super::keys::Command;
use super::settings::Page;
use crate::panes::Axis;
use crate::rpc;
use crate::teams::links::{Asking, Computer};
use crate::theme::ThemeId;
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct SelfTest {
    dir: PathBuf,
    started: Instant,
    stage: usize,
    stage_at: Instant,
    shot: usize,
    pending_shots: usize,
    rpc: Arc<Mutex<Value>>,
    /// The MCP check's output once it has finished.
    mcp_check: Option<Arc<Mutex<Option<String>>>>,
    pub theme: Option<ThemeId>,
    scenes: VecDeque<Scene>,
    scene: &'static str,
}

/// A screenshot's name, and what puts the window in the state it shows.
type Scene = (&'static str, fn(&mut App, &egui::Context));

fn settings_page(app: &mut App, page: Page) {
    app.finder = None;
    app.settings_open = true;
    app.settings_page = page;
}

fn scenes() -> VecDeque<Scene> {
    if std::env::var_os("AGTERM_CHAT_LIVE").is_some() {
        return VecDeque::from([("chat-live-ink", selftest_chat::ask_live as fn(&mut App, &egui::Context))]);
    }
    if std::env::var_os("AGTERM_CD_CHECK").is_some() {
        return VecDeque::from([
            ("cd-tab-ink", (|app, ctx| app.run(ctx, Command::NewTab)) as fn(&mut App, &egui::Context)),
            ("cd-ink", |app, _| app.presses.push(egui::Event::Text("cd sho".into()))),
            ("cd-paper", |app, _| app.settings.theme = ThemeId::Paper),
            ("cd-chosen-paper", |app, _| app.presses.extend([selftest_chat::press(egui::Key::ArrowDown), selftest_chat::press(egui::Key::Tab)])),
            ("cd-there-paper", |app, _| app.presses.push(selftest_chat::press(egui::Key::Enter))),
            ("cd-again-ink", |app, _| { app.settings.theme = ThemeId::Ink; app.presses.push(egui::Event::Text("cd s".into())); }),
            ("cd-hidden-ink", |app, _| app.presses.push(selftest_chat::press(egui::Key::Escape))),
        ]);
    }
    if std::env::var_os("AGTERM_CHAT_FILE").is_some() {
        return VecDeque::from([
            ("chat-file-ink", (|app, _| selftest_chat::show_file(app, ThemeId::Ink)) as fn(&mut App, &egui::Context)),
            ("chat-file-open-paper", |app, _| { selftest_chat::show_file(app, ThemeId::Paper); app.tabs[0].chat.iter_mut().for_each(|c| { c.open_all(); c.to_start = true; }); }),
        ]);
    }
    VecDeque::from([
        ("tab-1-paper", (|app, _| { app.selected = 0; app.settings.theme = ThemeId::Paper; }) as fn(&mut App, &egui::Context)),
        ("composing-paper", |app, _| app.presses.push(egui::Event::Ime(egui::ImeEvent::Preedit("nihongo にほんご 中文 한국어".into())))),
        ("chat-ink", |app, _| {
            app.presses.push(egui::Event::Ime(egui::ImeEvent::Preedit(String::new())));
            selftest_chat::show(app, ThemeId::Ink, false, false);
        }),
        ("chat-start-ink", |app, _| selftest_chat::show(app, ThemeId::Ink, false, true)),
        ("chat-start-open-paper", |app, _| selftest_chat::show(app, ThemeId::Paper, true, true)),
        ("chat-open-paper", |app, _| selftest_chat::show(app, ThemeId::Paper, true, false)),
        // Answers the card with its key, then sends a message to the second tab's agent. Both terminals echo what they get.
        ("chat-answered-ink", |app, _| { selftest_chat::show(app, ThemeId::Ink, false, false); app.presses.push(egui::Event::Text("3".into())); }),
        ("chat-models-ink", |app, ctx| {
            selftest_chat::show(app, ThemeId::Ink, true, false);
            ctx.memory_mut(|m| m.open_popup(super::chat::model_menu_id(&app.tabs[0].id)));
        }),
        ("chat-commands-ink", |app, ctx| selftest_chat::type_in(app, ctx, ThemeId::Ink, "/re")),
        ("chat-files-paper", |app, ctx| selftest_chat::type_in(app, ctx, ThemeId::Paper, "look at @")),
        ("chat-file-chosen-ink", |app, ctx| selftest_chat::choose_second(app, ctx)),
        ("chat-dropped-ink", |app, ctx| selftest_chat::drop_file(app, ctx)),
        ("chat-refused-ink", |app, ctx| selftest_chat::send_to(app, ctx, 0, "while it asks")),
        ("chat-sent-ink", |app, ctx| selftest_chat::send(app, ctx)),
        ("chat-wsl-ink", |app, _| selftest_chat::show_wsl(app)),
        ("changes-paper", |app, ctx| { app.selected = 0; app.tabs[1].chat = None; app.tabs[0].chat = None; app.run(ctx, Command::Changes) }),
        ("changes-uncommitted-ink", |app, _| { app.settings.theme = ThemeId::Ink; app.changes.pick(crate::changes::Scope::Uncommitted); }),
        ("changes-branch-ink", |app, _| app.changes.pick(crate::changes::Scope::Branch)),
        ("changes-none-paper", |app, _| { app.settings.theme = ThemeId::Paper; app.selected = 1; }),
        ("tabs-left-paper", |app, _| { app.selected = 0; app.settings.tabs_on_left = true; super::selftest_sheets::spent(app); }),
        ("tabs-left-ink", |app, _| { app.settings.theme = ThemeId::Ink; app.settings.show_changes = false; }),
        ("tabs-left-second-ink", |app, _| app.selected = 1),
        ("settings-appearance-left-ink", |app, _| settings_page(app, Page::Appearance)),
        ("settings-general-paper", |app, _| { app.settings.tabs_on_left = false; app.settings.theme = ThemeId::Paper; app.selected = 0; settings_page(app, Page::General); }),
        ("settings-appearance-paper", |app, _| settings_page(app, Page::Appearance)),
        ("settings-agents-ink", |app, _| { app.settings.theme = ThemeId::Ink; settings_page(app, Page::Agents); }),
        ("settings-teams-ink", |app, _| settings_page(app, Page::Teams)),
        ("settings-teams-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("settings-computers-ink", |app, _| {
            let pairing = agterm_worker::config::Pairing { addresses: vec![], host: "studio.local".into(), name: "Mac Studio".into(), port: 47820, secret: agterm_worker::crypto::new_secret(), system: String::new() };
            app.computers.borrow_mut().add(&agterm_worker::config::code(&pairing));
            app.settings.theme = ThemeId::Ink;
            settings_page(app, Page::Computers);
        }),
        ("settings-computers-paper", |app, _| app.settings.theme = ThemeId::Paper),
        // Starts the worker in this run's own folder and port; `finish` stops it.
        ("settings-tasks-on-ink", |app, _| { app.settings.run_tasks = true; app.services.tasks.turn(true); }),
        ("settings-update-ink", |app, _| {
            settings_page(app, Page::General);
            let notes = "- Added: agterm for Windows updates itself.\n- Fixed: a long message from another agent arrives in one piece.";
            app.services.updater.set(crate::update::State::Available(crate::update::feed::Release {
                version: "9.9.9".into(), url: String::new(), size: 1, sha256: String::new(), notes: notes.into(),
            }));
        }),
        ("sign-in-ink", |app, _| {
            app.settings_open = false;
            app.settings.theme = ThemeId::Ink;
            app.sign_in = true;
        }),
        ("sign-in-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("link-allow-ink", |app, _| {
            app.sign_in = false;
            app.settings.theme = ThemeId::Ink;
            drop(app.services.machines.links.add_request("Neel's MacBook Pro", "self-test"));
        }),
        ("link-allow-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("link-waiting-ink", |app, _| {
            app.settings.theme = ThemeId::Ink;
            let links = &app.services.machines.links;
            links.requests.lock().unwrap().clear();
            *links.asking.lock().unwrap() = Some(Asking::Waiting { id: 0, name: "Neel's MacBook Pro".into(), code: "K7QF-2MXA".into() });
        }),
        ("link-failed-paper", |app, _| {
            app.settings.theme = ThemeId::Paper;
            *app.services.machines.links.asking.lock().unwrap() = Some(Asking::Failed { name: "Neel's MacBook Pro".into(), error: "It wasn't allowed on Neel's MacBook Pro.".into() });
        }),
        ("link-computers-ink", |app, _| {
            app.settings.theme = ThemeId::Ink;
            let links = &app.services.machines.links;
            *links.asking.lock().unwrap() = None;
            links.set_computers(vec![Computer { id: "mm-1".into(), name: "Neel's MacBook Pro".into(), system: "mac".into() }]);
            settings_page(app, Page::Computers);
        }),
        ("memory-ink", |app, _| {
            app.settings_open = false;
            app.settings.theme = ThemeId::Ink;
            app.memory = Some(super::selftest_sheets::memory());
        }),
        ("memory-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("usage-paper", |app, _| {
            app.memory = None;
            app.scanner.set(super::selftest_sheets::report());
            app.usage = Some(super::usage_view::UsageView { period: 7 });
        }),
        ("usage-ink", |app, _| app.settings.theme = ThemeId::Ink),
        ("command-ink", |app, _| {
            app.usage = None;
            app.command_bar = Some(super::command_bar::CommandBar::written(&app.tabs[app.selected].id, "the five biggest files here", "Get-ChildItem -Recurse -File | Sort-Object Length -Descending | Select-Object -First 5 FullName, Length"));
        }),
        ("command-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("commit-paper", |app, ctx| {
            app.command_bar = None;
            app.run(ctx, Command::Commit);
            if let Some(view) = &mut app.commit {
                view.write("fix: stop the login page redirecting to itself\n\n?to= could point back at /login, which bounced forever.");
            }
        }),
        ("commit-ink", |app, _| app.settings.theme = ThemeId::Ink),
        ("worktree-ink", |app, ctx| {
            app.commit = None;
            app.run(ctx, Command::NewWorktree);
        }),
        ("worktree-paper", |app, _| app.settings.theme = ThemeId::Paper),
        ("closing-ink", |app, ctx| {
            app.worktree = None;
            app.settings.theme = ThemeId::Ink;
            app.run(ctx, Command::CloseTab);
        }),
        ("finder-ink", |app, ctx| { app.closing = None; app.settings.theme = ThemeId::Ink; app.run(ctx, Command::Finder); }),
        ("finder-paper", |app, _| {
            app.settings.theme = ThemeId::Paper;
            if let Some(f) = &mut app.finder { f.query = "split".into(); }
        }),
        ("search-paper", |app, ctx| {
            app.finder = None;
            app.run(ctx, Command::Find);
            if let Some(s) = &mut app.search { s.query = "e".into(); }
        }),
        ("split-ink", |app, ctx| {
            app.search = None;
            app.settings.theme = ThemeId::Ink;
            app.run(ctx, Command::Split(Axis::Columns));
            app.run(ctx, Command::Split(Axis::Rows));
        }),
        ("many-tabs-paper", |app, ctx| {
            app.settings.theme = ThemeId::Paper;
            app.run(ctx, Command::CloseTab);
            for _ in 0..7 { app.run(ctx, Command::NewTab); }
        }),
        ("unread-top-paper", |app, _| { let n = app.tabs.len(); app.toggle_unread(n - 2); app.toggle_unread(n - 1); }),
        ("unread-left-ink", |app, _| { app.settings.theme = ThemeId::Ink; app.settings.tabs_on_left = true; }),
        // Left and come back to: read. The one never gone to keeps its mark.
        ("unread-away-ink", |app, _| app.selected -= 2),
        ("unread-back-ink", |app, _| app.selected += 2),
        ("reopened-ink", |app, ctx| {
            app.settings.tabs_on_left = false;
            app.settings.theme = ThemeId::Ink;
            app.run(ctx, Command::ReopenTab);
            app.services.problems.push("This is how a problem shows: couldn't start Ubuntu: the distro is being updated".into());
        }),
    ])
}

impl SelfTest {
    pub fn from_env() -> Option<SelfTest> {
        let dir = PathBuf::from(std::env::var_os("AGTERM_SELFTEST").filter(|d| !d.is_empty())?);
        let _ = std::fs::create_dir_all(&dir);
        let now = Instant::now();
        Some(SelfTest { dir, started: now, stage: 0, stage_at: now, shot: 0, pending_shots: 0, rpc: Arc::new(Mutex::new(json!({}))), mcp_check: None, theme: Some(ThemeId::Ink), scenes: scenes(), scene: "" })
    }

    fn wait(&self, secs: f32) -> bool {
        self.stage_at.elapsed() >= Duration::from_secs_f32(secs)
    }

    fn next(&mut self) {
        self.stage += 1;
        self.stage_at = Instant::now();
    }

    pub fn step(&mut self, app: &mut App, ctx: &egui::Context) {
        self.save_screenshots(ctx);
        ctx.request_repaint_after(Duration::from_millis(100));
        if self.started.elapsed() > Duration::from_secs(if std::env::var_os("AGTERM_CHAT_LIVE").is_some() { 60 } else { 240 }) {
            self.finish(app, ctx, "timed out");
            return;
        }
        let tabs = app.tabs.len();
        match self.stage {
            0 => {
                super::selftest_script::make_repo(&self.dir);
                let wanted = std::env::var("AGTERM_SELFTEST_PROFILES").ok();
                let ids: Vec<String> = match wanted {
                    Some(list) => list.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
                    // WSL distros only by name: they may be in use.
                    None => app.profiles.iter().filter(|p| p.wsl_distro().is_none()).map(|p| p.id.clone()).collect(),
                };
                for id in ids {
                    app.new_tab(Some(&id));
                }
                self.next();
            }
            1 if self.wait(4.0) => {
                for (i, tab) in app.tabs.iter().enumerate() {
                    let script = super::selftest_script::commands(&tab.profile, i, &self.dir);
                    tab.term.type_bytes(script.into_bytes());
                }
                self.next();
            }
            2 if self.wait(10.0) => {
                let (socket, rpc) = (app.services.setup.socket.clone(), self.rpc.clone());
                let caller = app.tabs.first().map(|t| t.id.clone()).unwrap_or_default();
                // A message from the first tab to the last one, typed into it as consult does.
                let to = app.tabs.last().filter(|_| app.tabs.len() > 1).map(|t| t.id.clone());
                std::thread::spawn(move || {
                    let send = to.map(|to| rpc::call(&socket, "sessions.send", json!({"to": to, "text": "selftest message", "callerThreadId": caller})));
                    let list = rpc::call(&socket, "sessions.list", json!({"callerThreadId": caller}));
                    let post = rpc::call(&socket, "board.post", json!({"project": "selftest", "kind": "note", "text": "self-test note"}));
                    let read = rpc::call(&socket, "board.read", json!({"project": "selftest"}));
                    let status = rpc::call(&socket, "team.status", json!({}));
                    let show = |r: Result<Value, String>| r.unwrap_or_else(|e| json!({"error": e}));
                    *rpc.lock().unwrap() = json!({"sessions.list": show(list), "board.post": show(post), "board.read": show(read), "team.status": show(status), "sessions.send": send.map(show)});
                });
                self.start_mcp_check(app);
                self.next();
            }
            3 if self.mcp_check.as_ref().is_some_and(|c| c.lock().unwrap().is_none()) => {}
            // One screenshot per tab, then the first tab in Paper, then Settings.
            3 if self.wait(1.0) && self.pending_shots == 0 => {
                if self.shot < tabs {
                    app.selected = self.shot;
                    self.stage_at = Instant::now();
                    self.stage = 4;
                } else {
                    self.stage = 5;
                }
            }
            4 if self.wait(1.0) => {
                let name = format!("tab-{}-{}-ink.png", self.shot + 1, app.tabs[self.shot].profile.id.replace([':', ' ', '\\', '/'], "-"));
                self.request(ctx, name);
                self.shot += 1;
                self.stage = 3;
                self.stage_at = Instant::now();
            }
            5 if self.pending_shots == 0 => match self.scenes.pop_front() {
                Some((name, set_up)) => {
                    set_up(app, ctx);
                    self.scene = name;
                    self.next();
                }
                None => self.finish(app, ctx, "ok"),
            },
            6 if app.services.tasks.state().busy || (app.settings.show_changes && !app.changes.is_loaded()) || selftest_chat::is_loading(app) => {}
            6 if self.wait(0.8) => {
                self.request(ctx, format!("{}.png", self.scene));
                self.stage = 5;
            }
            _ => {}
        }
    }

    /// With AGTERM_MCP_CHECK=<scripts/mcp-check.mjs>, drives the MCP server as an agent in the first tab would.
    fn start_mcp_check(&mut self, app: &App) {
        let Some(script) = std::env::var_os("AGTERM_MCP_CHECK").filter(|s| !s.is_empty()) else { return };
        let (Some(node), Some(bundle), Some(tab)) = (app.services.node.clone(), crate::paths::mcp_bundle(), app.tabs.first().map(|t| t.id.clone())) else { return };
        let (socket, result) = (app.services.setup.socket.clone(), Arc::new(Mutex::new(None)));
        self.mcp_check = Some(result.clone());
        std::thread::spawn(move || {
            let out = crate::node::hidden(&mut std::process::Command::new(node)).arg(script).arg(bundle).arg(socket).arg(tab).output();
            let text = out.map(|o| format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))).unwrap_or_else(|e| e.to_string());
            *result.lock().unwrap() = Some(text);
        });
    }

    fn request(&mut self, ctx: &egui::Context, name: String) {
        self.pending_shots += 1;
        ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::new(name)));
    }

    fn save_screenshots(&mut self, ctx: &egui::Context) {
        let shots: Vec<(String, Arc<egui::ColorImage>)> = ctx.input(|i| {
            i.raw.events.iter().filter_map(|e| match e {
                egui::Event::Screenshot { image, user_data, .. } => {
                    let name = user_data.data.as_ref()?.downcast_ref::<String>()?.clone();
                    Some((name, image.clone()))
                }
                _ => None,
            }).collect()
        });
        for (name, image) in shots {
            self.pending_shots = self.pending_shots.saturating_sub(1);
            let [w, h] = image.size;
            let bytes: Vec<u8> = image.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(img) = image::RgbaImage::from_raw(w as u32, h as u32, bytes) {
                if let Err(e) = img.save(self.dir.join(&name)) {
                    eprintln!("selftest: couldn't save {name}: {e}");
                }
            }
            println!("selftest: screenshot {name} {w}x{h}");
        }
    }

    fn finish(&mut self, app: &mut App, ctx: &egui::Context, result: &str) {
        let tabs: Vec<Value> = app.tabs.iter().map(|t| json!({
            "changed": [t.facts.added, t.facts.removed], "usage": t.facts.usage.as_ref().map(|u| json!({"tokens": u.tokens, "cost": u.cost_text(), "model": u.model})),
            "id": t.id, "profile": t.profile.id, "title": t.title(), "cwd": t.cwd, "agent": t.agent,
            "status": t.status.wire(), "conversation": t.conversation, "branch": t.branch, "shell_pid": t.term.pid,
            "processes": t.pids.len(), "screen": t.term.screen_lines().into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
        })).collect();
        let tasks = app.services.tasks.state();
        let report = json!({
            "result": result,
            "seconds": self.started.elapsed().as_secs_f32(),
            "os": std::env::consts::OS,
            "profiles": app.profiles.iter().map(|p| json!({"id": p.id, "name": p.name})).collect::<Vec<_>>(),
            "tabs": tabs,
            "socket": app.services.setup.socket,
            "rpc": *self.rpc.lock().unwrap(),
            "node": app.services.node.as_ref().map(|n| n.display().to_string()),
            "version": crate::VERSION,
            "mcp_bundle": app.services.bundle,
            "mcp_check": self.mcp_check.as_ref().and_then(|c| c.lock().unwrap().clone()).map(|t| t.lines().map(String::from).collect::<Vec<_>>()),
            "wsl_node": *app.services.machines.wsl_node.lock().unwrap(),
            "bin": std::fs::read_dir(&app.services.setup.bin).map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect::<Vec<_>>()).unwrap_or_default(),
            "tasks": {"running": tasks.running, "code": tasks.code.is_some(), "error": tasks.error},
            "wsl_mcp": std::fs::read_to_string(self.dir.join("wsl-fake").join("result.txt")).ok(),
            "teams_calls": super::selftest_teams::STAND_IN.get().map(|s| s.calls()),
            "chat": selftest_chat::typed(app),
            "git_check": super::selftest_git::check(app.tabs.iter().find_map(|t| t.profile.wsl_distro())),
            "problems": app.services.problems,
        });
        crate::worker::disable();
        let _ = std::fs::write(self.dir.join("report.json"), serde_json::to_vec_pretty(&report).unwrap_or_default());
        println!("selftest: {result}, report in {}", self.dir.join("report.json").display());
        self.stage = usize::MAX;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
