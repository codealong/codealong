// Recompile build-script-build itself whenever another checkout builds into shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

fn main() {
    app_version();
    engine_id();
}

/// Expose Codealong's app version (from `src-tauri/tauri.conf.json`, updated by `scripts/version.sh`)
/// so compile-time `concat!` strings match the app version rather than this internal crate's version.
fn app_version() {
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

/// `CODEALONG_ENGINE`: a hash of what the headless engine is built from — `codealong-engine`,
/// `codealong-sys`, `codealong-peer`, `codealong-vt` and the workspace lockfile — deliberately
/// excluding the Tauri desktop shell and frontend pages. An app keeps the running `codealong serve`
/// when this hash matches (serve.rs), so edits to the windows or Tauri shell leave hosted agents
/// running across a relaunch. The hasher's keys are fixed, so identical sources hash identically on
/// the same compiler.
fn engine_id() {
    use std::hash::{Hash, Hasher};
    use std::path::{Path, PathBuf};

    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.push(path);
            }
        }
    }

    let mut files = Vec::new();
    for dir in ["src", "../sys/src", "../model/src", "../github/src", "../terminals/src", "../../peer/src", "../../vt/src"] {
        println!("cargo:rerun-if-changed={dir}");
        walk(Path::new(dir), &mut files);
    }
    for file in [
        "Cargo.toml",
        "build.rs",
        "../sys/Cargo.toml",
        "../sys/build.rs",
        "../model/Cargo.toml",
        "../model/build.rs",
        "../github/Cargo.toml",
        "../github/build.rs",
        "../terminals/Cargo.toml",
        "../terminals/build.rs",
        "../../peer/Cargo.toml",
        "../../vt/Cargo.toml",
        "../../Cargo.lock",
    ] {
        println!("cargo:rerun-if-changed={file}");
        files.push(PathBuf::from(file));
    }
    // Another checkout building into the shared folder is another engine (build_info::CHECKOUT).
    println!("cargo:rerun-if-env-changed=CODEALONG_CHECKOUT");
    files.sort();
    #[allow(deprecated)]
    let mut h = std::hash::SipHasher::new();
    for file in &files {
        file.to_string_lossy().hash(&mut h);
        std::fs::read(file).unwrap_or_default().hash(&mut h);
    }
    println!("cargo:rustc-env=CODEALONG_ENGINE={:016x}", h.finish());
}
