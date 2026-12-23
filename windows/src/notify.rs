//! Windows notifications when an agent finishes or needs you; clicking one brings up its tab.
//! Other systems (development) print them instead.

use std::sync::{Arc, Mutex};

/// How Windows names agterm in notifications and its settings; made known in the registry below,
/// since agterm has no installer to do it.
#[cfg(windows)]
const APP_ID: &str = "co.xanom.agterm";

pub struct Notifier {
    clicked: Arc<Mutex<Vec<String>>>,
    #[cfg_attr(not(windows), allow(dead_code))]
    repaint: Arc<dyn Fn() + Send + Sync>,
}

impl Notifier {
    pub fn new(repaint: Arc<dyn Fn() + Send + Sync>) -> Notifier {
        #[cfg(windows)]
        std::thread::spawn(register);
        Notifier { clicked: Arc::default(), repaint }
    }

    /// Tabs whose notification was clicked since the last call.
    pub fn take_clicked(&self) -> Vec<String> {
        std::mem::take(&mut self.clicked.lock().unwrap())
    }

    #[cfg(windows)]
    pub fn show(&self, title: &str, body: &str, tab_id: &str, sound: bool) -> Result<(), String> {
        use tauri_winrt_notification::{Sound, Toast};
        let (clicked, repaint, tab) = (self.clicked.clone(), self.repaint.clone(), tab_id.to_string());
        Toast::new(APP_ID)
            .title(title)
            .text1(body)
            .sound(sound.then_some(Sound::Default))
            .on_activated(move |_| {
                clicked.lock().unwrap().push(tab.clone());
                repaint();
                Ok(())
            })
            .show()
            .map_err(|e| format!("Windows didn't show the notification: {e}"))
    }

    #[cfg(not(windows))]
    pub fn show(&self, title: &str, body: &str, _tab_id: &str, _sound: bool) -> Result<(), String> {
        println!("notification: {title}: {body}");
        Ok(())
    }
}

#[cfg(windows)]
fn register() {
    let key = format!(r"HKCU\Software\Classes\AppUserModelId\{APP_ID}");
    let icon = crate::paths::data_dir().join("icon.png");
    let _ = std::fs::create_dir_all(crate::paths::data_dir());
    let _ = std::fs::write(&icon, include_bytes!("../assets/icon-256.png"));
    for (name, value) in [("DisplayName", "agterm".to_string()), ("IconUri", icon.display().to_string())] {
        let mut reg = std::process::Command::new("reg");
        let _ = crate::node::hidden(&mut reg).args(["add", &key, "/v", name, "/t", "REG_SZ", "/d", &value, "/f"]).output();
    }
}
