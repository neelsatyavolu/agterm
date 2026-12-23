//! Checks that tabs outlive the window: AGTERM_PERSIST_CHECK=leave starts a tab per profile, sets
//! a variable in each shell and quits; AGTERM_PERSIST_CHECK=return, with the same AGTERM_SELFTEST
//! folder, comes back to them, asks each shell for its variable and writes persist.json.

use super::app::App;
use serde_json::json;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct PersistCheck {
    dir: PathBuf,
    returning: bool,
    stage: usize,
    stage_at: Instant,
}

impl PersistCheck {
    pub fn from_env() -> Option<PersistCheck> {
        let returning = match std::env::var("AGTERM_PERSIST_CHECK").ok()?.as_str() {
            "leave" => false,
            "return" => true,
            _ => return None,
        };
        let dir = std::env::var_os("AGTERM_SELFTEST").map(PathBuf::from)?;
        Some(PersistCheck { dir, returning, stage: 0, stage_at: Instant::now() })
    }

    fn after(&self, seconds: u64) -> bool {
        self.stage_at.elapsed() >= Duration::from_secs(seconds)
    }

    pub fn step(&mut self, app: &mut App, ctx: &egui::Context) {
        ctx.request_repaint_after(Duration::from_millis(100));
        let stage = self.stage;
        match (self.returning, stage) {
            (false, 0) => {
                // The first launch opened one tab by itself.
                let wanted: Vec<String> = app.profiles.iter().filter(|p| p.wsl_distro().is_none()).map(|p| p.id.clone()).collect();
                let open = app.tabs.first().map(|t| t.profile.id.clone());
                wanted.iter().filter(|id| Some(*id) != open.as_ref()).for_each(|id| { let _ = app.new_tab(Some(id)); });
                self.stage += 1;
            }
            (_, 1) if self.after(4) => {
                for tab in &app.tabs {
                    tab.term.type_bytes(self.line(&tab.profile.id).into_bytes());
                }
                self.stage += 1;
            }
            (true, 0) => self.stage += 1,
            (_, 2) if self.after(3) => {
                let tabs: Vec<_> = app.tabs.iter().map(|t| json!({"profile": t.profile.id, "resumed": t.term.resumed, "pid": t.term.pid, "text": crate::term::backend::recent_text(&t.term.term.lock(), 40).lines().collect::<Vec<_>>()})).collect();
                let name = if self.returning { "persist.json" } else { "persist-before.json" };
                let _ = std::fs::write(self.dir.join(name), serde_json::to_vec_pretty(&tabs).unwrap_or_default());
                println!("persist: wrote {name}");
                app.end_tabs = self.returning;
                self.stage += 1;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
        if self.stage != stage {
            self.stage_at = Instant::now();
        }
    }

    fn line(&self, profile: &str) -> String {
        let line = match (self.returning, profile) {
            (false, "cmd") => "set KEPT=yes-%AGTERM_TAB_ID:~0,4%",
            (true, "cmd") => "echo kept=%KEPT%",
            (false, "shell") => "KEPT=yes-$$",
            (true, "shell") => "echo kept=$KEPT",
            (false, _) => "$KEPT = \"yes-$PID\"",
            (true, _) => "\"kept=$KEPT\"",
        };
        format!("{line}\r")
    }
}
