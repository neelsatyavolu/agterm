//! Passes the repo's VERSION on as AGTERM_VERSION, and embeds the app icon and version in
//! agterm.exe when building for Windows.

/// The Ed25519 key updates are signed with: SUPublicEDKey in scripts/bundle.sh, the Mac app's own.
const UPDATE_KEY: &str = "9PP4QvxMnBnPLbBlDqNSB3pBnCVE93Nv1d9lPayHwzM=";
const UPDATE_FEED: &str = "https://github.com/neelsatyavolu/agterm/releases/latest/download/agterm-windows.json";

/// `name` from the build's environment (test builds of the updater), else `usual`.
fn setting(name: &str, usual: &str) {
    println!("cargo:rerun-if-env-changed={name}");
    let value = std::env::var(name).ok().filter(|v| !v.is_empty()).unwrap_or_else(|| usual.to_string());
    println!("cargo:rustc-env={name}={value}");
}

fn main() {
    setting("AGTERM_UPDATE_KEY", UPDATE_KEY);
    setting("AGTERM_UPDATE_FEED", UPDATE_FEED);
    println!("cargo:rerun-if-changed=assets/agterm.ico");
    println!("cargo:rerun-if-changed=../VERSION");
    println!("cargo:rerun-if-env-changed=AGTERM_VERSION");
    // AGTERM_VERSION overrides the file, for trying the updater with a build that calls itself older.
    let version = std::env::var("AGTERM_VERSION").ok().filter(|v| !v.is_empty())
        .or_else(|| std::fs::read_to_string("../VERSION").ok())
        .map(|v| v.trim().to_string())
        .expect("../VERSION");
    println!("cargo:rustc-env=AGTERM_VERSION={version}");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/agterm.ico");
        res.set("FileVersion", &version).set("ProductVersion", &version).set("ProductName", "agterm");
        if let Ok(windres) = std::env::var("WINDRES") {
            res.set_windres_path(&windres);
        }
        if let Err(e) = res.compile() {
            println!("cargo:warning=couldn't embed the icon: {e}");
        }
    }
}
