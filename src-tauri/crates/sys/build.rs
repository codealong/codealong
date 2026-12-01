// Recompile build-script-build itself whenever another checkout builds into shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

fn main() {
    println!("cargo:rerun-if-env-changed=CODEALONG_CHECKOUT");
    // Expose Codealong's app version (from src-tauri/tauri.conf.json, which scripts/version.sh
    // updates on every release) so HTTP User-Agent and JSON-RPC clientInfo match the app version
    // rather than this internal crate's version.
    let conf = std::path::Path::new("../../tauri.conf.json");
    println!("cargo:rerun-if-changed={}", conf.display());
    let text = std::fs::read_to_string(conf).expect("read src-tauri/tauri.conf.json");
    let version = text
        .lines()
        .find_map(|line| {
            let trimmed = line.trim();
            let rest = trimmed.strip_prefix("\"version\"")?;
            let after_colon = rest.trim_start().strip_prefix(':')?.trim_start();
            let start = after_colon.strip_prefix('"')?;
            let end = start.find('"')?;
            Some(&start[..end])
        })
        .expect("find \"version\" in src-tauri/tauri.conf.json");
    println!("cargo:rustc-env=CODEALONG_VERSION={version}");
}
