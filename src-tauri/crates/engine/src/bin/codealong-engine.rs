//! Headless Codealong binary (`--snapshot`, `serve`, and the `codealong` CLI), built from
//! `codealong-engine` alone with zero Tauri, GTK, WebKit, or frontend `dist/` dependencies.
//! `scripts/engine.sh` and `.github/workflows/checks.yml` build this instead of the desktop app.

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

fn main() {
    // What this build is, read here and not in the libraries, so a relaunch at a new commit
    // compiles only the binary again (build_info.rs `set_built`). First, before anything asks.
    codealong_engine::build_info::set_built(option_env!("CODEALONG_RELEASE").is_some(), option_env!("CODEALONG_COMMIT"), option_env!("CODEALONG_PREVIEW_STATE"));
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--snapshot") {
        std::process::exit(codealong_engine::snapshot::cli(&args));
    }
    if args.get(1).map(String::as_str) == Some("serve") && args.len() == 2 {
        std::process::exit(codealong_engine::serve::run());
    }
    std::process::exit(codealong_engine::cli::main(&args));
}
