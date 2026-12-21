//! agterm-exec: the agent wrapper agterm puts first on PATH in its tabs (see `exec.rs`).

fn main() {
    let mut args = std::env::args();
    let argv0 = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| args.next().unwrap_or_default());
    let rest: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(agterm_win::exec::run(&argv0, rest));
}
