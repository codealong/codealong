// Recompile build-script-build itself whenever another checkout builds into shared target dir.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

fn main() {
    checkout_note();
    engine_id();
}

/// A development binary run straight from the target directory has no Cargo environment and
/// may be started anywhere. Leave its source location outside the binary. A different checkout
/// gets a separate note even under the same OUT_DIR, so it can't redirect an earlier build.
fn checkout_note() {
    let checkout = std::env::var("CODEALONG_CHECKOUT").unwrap_or_else(|_| {
        // Cargo invoked from outside the repo with --manifest-path misses .cargo/config.toml.
        std::env::current_dir().unwrap().ancestors().nth(3).unwrap().display().to_string()
    });
    if !std::path::Path::new(&checkout).is_absolute() {
        println!("cargo:rustc-env=CODEALONG_CHECKOUT_NOTE=");
        return;
    }
    // OUT_DIR itself can go through a worktree (…/worktree/../codealong-target, or a link).
    let out = dunce::canonicalize(std::env::var_os("OUT_DIR").unwrap()).expect("resolve cargo's output folder");
    let note = write_checkout(&out, &checkout);
    println!("cargo:rustc-env=CODEALONG_CHECKOUT_NOTE={}", note.display());
}

pub(crate) fn write_checkout(out: &std::path::Path, checkout: &str) -> std::path::PathBuf {
    use sha2::{Digest, Sha256};
    let hash: String = Sha256::digest(checkout).iter().map(|b| format!("{b:02x}")).collect();
    let path = out.join(format!("checkout-{hash}"));
    if std::fs::read(&path).as_deref().ok() != Some(checkout.as_bytes()) {
        std::fs::write(&path, checkout).expect("write checkout note");
    }
    path
}

/// `CODEALONG_ENGINE`: a hash of what the headless engine is built from — every workspace member
/// but the desktop app's own package (`src-tauri/` itself, `"."` among `members`), each with its
/// `src/`, manifest and build script, the root manifest's `[workspace…]` tables the members
/// inherit from, and the workspace lockfile — deliberately excluding the Tauri desktop shell and
/// frontend pages. An app keeps the running `codealong serve` when this hash matches (serve.rs),
/// so edits to the windows or Tauri shell leave hosted agents running across a relaunch. The
/// members are read from the workspace's manifest rather than listed here, so a crate added to the
/// workspace counts without anyone remembering to name it (build_info.rs holds this to `cargo
/// metadata`). The hasher's keys are fixed, so identical sources hash identically on the same
/// compiler.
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

    let workspace = Path::new("../..");
    let manifest = workspace.join("Cargo.toml");
    // The members come from it, so a member added or taken away runs this again.
    println!("cargo:rerun-if-changed={}", manifest.display());
    let manifest = std::fs::read_to_string(&manifest).expect("read src-tauri/Cargo.toml");
    let mut files = Vec::new();
    for input in engine_inputs(workspace, &manifest) {
        println!("cargo:rerun-if-changed={}", input.display());
        if input.is_dir() {
            walk(&input, &mut files);
        } else {
            files.push(input);
        }
    }
    // Another checkout building into the shared folder is another engine (see .cargo/config.toml).
    println!("cargo:rerun-if-env-changed=CODEALONG_CHECKOUT");
    files.sort();
    #[allow(deprecated)]
    let mut h = std::hash::SipHasher::new();
    for file in &files {
        file.to_string_lossy().hash(&mut h);
        std::fs::read(file).unwrap_or_default().hash(&mut h);
    }
    workspace_tables(&manifest).hash(&mut h);
    println!("cargo:rustc-env=CODEALONG_ENGINE={:016x}", h.finish());
}

/// The folders and files `engine_id` hashes, besides the root manifest's workspace tables: each
/// headless member's `src/`, `Cargo.toml` and `build.rs` (when it has one; cargo would run this
/// again on every build for a missing one), and `Cargo.lock`. This and the two below are
/// `pub(crate)` for build_info.rs's tests, which compile this file as a module of theirs.
pub(crate) fn engine_inputs(workspace: &std::path::Path, manifest: &str) -> Vec<std::path::PathBuf> {
    let mut inputs = vec![workspace.join("Cargo.lock")];
    for member in workspace_members(manifest) {
        // The desktop app's own package: what's here is the windows and the Tauri shell.
        if member == "." {
            continue;
        }
        let dir = workspace.join(&member);
        assert!(dir.join("Cargo.toml").is_file(), "workspace member {member:?} has no Cargo.toml (engine_id reads members one by one, not globs)");
        inputs.extend([dir.join("src"), dir.join("Cargo.toml")]);
        let build = dir.join("build.rs");
        if build.is_file() {
            inputs.push(build);
        }
    }
    inputs
}

/// The folders `[workspace] members` lists in the root manifest, as written.
pub(crate) fn workspace_members(manifest: &str) -> Vec<String> {
    let mut table = "";
    let mut list = None::<String>;
    for line in manifest.lines() {
        // No member's folder has a `#` in it, so one starts a comment.
        let line = line.split('#').next().unwrap_or_default().trim();
        if let Some(list) = list.as_mut() {
            list.push_str(line);
        } else if line.starts_with('[') {
            table = line;
        } else if table == "[workspace]" {
            let value = line.strip_prefix("members").and_then(|rest| rest.trim_start().strip_prefix('='));
            list = value.map(str::to_owned);
        }
        if list.as_ref().is_some_and(|list| list.contains(']')) {
            break;
        }
    }
    let list = list.expect("find `members` in src-tauri/Cargo.toml's [workspace]");
    let list = list.split(']').next().unwrap_or_default();
    // Its strings, in either of TOML's quotes.
    let mut members = Vec::new();
    let mut rest = list;
    while let Some(open) = rest.find(['"', '\'']) {
        let quote = rest.as_bytes()[open] as char;
        let after = &rest[open + 1..];
        let close = after.find(quote).expect("a closed string in `members`");
        members.push(after[..close].to_owned());
        rest = &after[close + 1..];
    }
    members
}

/// The root manifest's `[workspace]` and `[workspace.…]` tables (dependencies, package fields,
/// lints), which members inherit from, without the desktop package's own tables.
pub(crate) fn workspace_tables(manifest: &str) -> String {
    let mut ours = false;
    let mut out = String::new();
    for line in manifest.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            let name = trimmed.trim_start_matches('[').trim_start();
            ours = name.strip_prefix("workspace").is_some_and(|rest| rest.trim_start().starts_with([']', '.']));
        }
        if ours {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}
