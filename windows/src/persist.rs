//! Settings and open tabs, saved to state.json in agterm's data folder and restored at launch.

use crate::theme::ThemeId;
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const DEFAULT_FONT_SIZE: f32 = 13.0;
pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 32.0;

fn yes() -> bool {
    true
}

fn default_font_size() -> f32 {
    DEFAULT_FONT_SIZE
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub theme: ThemeId,
    #[serde(default = "default_font_size")]
    pub font_size: f32,
    /// The profile Ctrl+T opens; the first one when unset or gone.
    #[serde(default)]
    pub default_profile: Option<String>,
    /// Settings → "Connect my other machines": on by default when signed in.
    #[serde(default = "yes")]
    pub connect_machines: bool,
    /// Notify when an agent needs you, when one finishes, and with a sound.
    #[serde(default = "yes")]
    pub notify_attention: bool,
    #[serde(default = "yes")]
    pub notify_complete: bool,
    #[serde(default = "yes")]
    pub notify_sound: bool,
    /// Tabs keep running when agterm quits (sessions/).
    #[serde(default = "yes")]
    pub keep_running: bool,
    /// The PC doesn't idle to sleep while an agent works.
    #[serde(default)]
    pub keep_awake: bool,
    /// Agents that start without permission prompts (permissions.rs).
    #[serde(default)]
    pub skip_permissions: Vec<String>,
    /// The team whose agents yours share with, when you're in several.
    #[serde(default)]
    pub team: Option<String>,
    /// The changes panel is open.
    #[serde(default)]
    pub show_changes: bool,
    /// Tabs down the left side instead of along the top.
    #[serde(default)]
    pub tabs_on_left: bool,
    /// Look for updates once a day.
    #[serde(default = "yes")]
    pub check_updates: bool,
    /// "Let my other computers use this PC" (worker.rs).
    #[serde(default)]
    pub run_tasks: bool,
    /// The "Connect your computers" window was shown once.
    #[serde(default)]
    pub sign_in_shown: bool,
    /// Computers paired by clicking Allow: the server's id for each, and its paired name.
    #[serde(default)]
    pub linked: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub teams_name: Option<String>,
    #[serde(default)]
    pub teams_email: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: ThemeId::Ink,
            font_size: DEFAULT_FONT_SIZE,
            default_profile: None,
            connect_machines: true,
            notify_attention: true,
            notify_complete: true,
            notify_sound: true,
            keep_running: true,
            keep_awake: false,
            skip_permissions: Vec::new(),
            team: None,
            show_changes: false,
            tabs_on_left: false,
            check_updates: true,
            run_tasks: false,
            sign_in_shown: false,
            linked: Default::default(),
            teams_name: None,
            teams_email: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SavedTab {
    pub id: String,
    pub profile: String,
    /// The name given by renaming the tab.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    /// Where the tab was, when known (a Linux path for WSL tabs).
    #[serde(default)]
    pub cwd: Option<String>,
    /// The agent it was running and that agent's conversation, to resume it.
    #[serde(default)]
    pub agent: Option<String>,
    #[serde(default)]
    pub conversation: Option<String>,
    /// Shown as a chat.
    #[serde(default)]
    pub chat: bool,
    /// Marked unread, to come back to.
    #[serde(default)]
    pub unread: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub tabs: Vec<SavedTab>,
    #[serde(default)]
    pub selected: usize,
    /// Tabs shown side by side.
    #[serde(default)]
    pub splits: Vec<crate::panes::Node>,
}

/// The saved state; a missing or unreadable file starts fresh.
pub fn load(path: &Path) -> State {
    let mut state: State = std::fs::read(path).ok().and_then(|d| serde_json::from_slice(&d).ok()).unwrap_or_default();
    state.settings.font_size = state.settings.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    state
}

pub fn save(path: &Path, state: &State) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(state)?)?;
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        assert_eq!(load(&path), State::default());
        let state = State {
            settings: Settings { theme: ThemeId::Paper, font_size: 15.0, ..Default::default() },
            tabs: vec![SavedTab { id: "t".into(), profile: "wsl:Ubuntu".into(), name: Some("api".into()), title: None, cwd: Some("/home/me".into()), agent: Some("claude".into()), conversation: None, chat: false, unread: true }],
            selected: 0,
            splits: vec![],
        };
        save(&path, &state).unwrap();
        assert_eq!(load(&path), state);
    }

    #[test]
    fn tolerates_old_and_odd_files() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, r#"{"settings":{"theme":"paper","font_size":99}}"#).unwrap();
        let state = load(&path);
        assert_eq!(state.settings.theme, ThemeId::Paper);
        assert_eq!(state.settings.font_size, MAX_FONT_SIZE);
        assert!(state.settings.connect_machines);
        std::fs::write(&path, "garbage").unwrap();
        assert_eq!(load(&path), State::default());
    }
}
