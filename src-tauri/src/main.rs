fn main() {
    // What this build is, read here and not in the libraries, so a relaunch at a new commit
    // compiles only the binary again (build_info.rs `set_built`). First, before anything asks.
    codealong_engine::build_info::set_built(option_env!("CODEALONG_RELEASE").is_some(), option_env!("CODEALONG_COMMIT"), None);
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--snapshot") {
        std::process::exit(codealong_lib::snapshot_cli(&args));
    }
    // The server, which launchd runs (serve.rs).
    if args.get(1).map(String::as_str) == Some("serve") && args.len() == 2 {
        std::process::exit(codealong_lib::serve_main());
    }
    // A subcommand of the `codealong` command, or one of its global flags, runs it. Anything else
    // starts the app: Finder and `open` pass arguments of their own, which must not turn into a
    // command line.
    if codealong_lib::is_cli(&args) {
        std::process::exit(codealong_lib::cli_main(&args));
    }
    codealong_lib::run();
}
