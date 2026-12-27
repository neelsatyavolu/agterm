//! agterm for Windows: a terminal for coding agents.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn size_from_env() -> [f32; 2] {
    std::env::var("AGTERM_SELFTEST_SIZE")
        .ok()
        .and_then(|s| {
            let (w, h) = s.split_once('x')?;
            Some([w.parse().ok()?, h.parse().ok()?])
        })
        .unwrap_or([1200.0, 760.0])
}

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(status) = agterm_win::worker::run_if_asked(&args) {
        std::process::exit(status);
    }
    // A self-test keeps its own state unless told otherwise, so it never touches your tabs.
    if let Some(dir) = std::env::var_os("AGTERM_SELFTEST").filter(|d| !d.is_empty()) {
        if std::env::var_os("AGTERM_STATE_DIR").is_none() {
            std::env::set_var("AGTERM_STATE_DIR", std::path::Path::new(&dir).join("state"));
        }
        if std::env::var_os("AGTERM_CHAT_LIVE").is_some() {
            // A real agent would answer the stand-in's messages; nothing listens here.
            std::env::set_var("AGTERM_TEAMS_URL", "http://127.0.0.1:9");
        } else if std::env::var_os("AGTERM_PERSIST_CHECK").is_none() {
            agterm_win::ui::selftest_teams::StandIn::start();
        }
    }
    if let Some(status) = agterm_win::sessions::run_if_asked(&args) {
        std::process::exit(status);
    }
    agterm_win::update::wait_for_old_version(&args);
    let folder = agterm_win::instance::folder(&args);
    let Some(_only) = agterm_win::instance::claim(folder.as_deref()) else { return Ok(()) };
    agterm_win::worker::set_up_folder();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon-256.png")).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("agterm")
        .with_inner_size(size_from_env())
        .with_min_inner_size([520.0, 320.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("agterm", options, Box::new(|cc| Ok(Box::new(agterm_win::ui::app::App::new(cc, folder)))))
}
