use codealong_lib::Start;

fn main() {
    // What this build is, read here and not in the libraries, so a relaunch at a new commit
    // compiles only the binary again (build_info.rs `set_built`). First, before anything asks.
    codealong_engine::build_info::set_built(option_env!("CODEALONG_RELEASE").is_some(), option_env!("CODEALONG_COMMIT"), None);
    let args: Vec<String> = std::env::args().collect();
    let start = Start::of(&args);
    codealong_lib::take_console(start);
    std::process::exit(match start {
        Start::Snapshot => codealong_lib::snapshot_cli(&args),
        Start::Server => codealong_lib::serve_main(),
        Start::Command => codealong_lib::cli_main(&args),
        Start::App => return codealong_lib::run(),
    });
}
