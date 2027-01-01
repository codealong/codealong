//! Build-time metadata shared between the headless engine and the desktop app: link scheme,
//! checkout identity, release-build flag, and the git commit a Codealong Dev build came from.

/// The scheme of Codealong's own links (`codealong://session/<key>`, src/codealongLinks.ts), which
/// the app's Info.plist claims.
pub const LINK_SCHEME: &str = "codealong";

/// Only a bare development binary needs the build script's note. Check the name against
/// the contents before following it to a folder with hooks to install.
pub(crate) fn development_checkout() -> Option<std::path::PathBuf> {
    if is_release_build() || crate::os::in_tests() {
        return None;
    }
    read_checkout(std::path::Path::new(env!("CODEALONG_CHECKOUT_NOTE")))
}

fn read_checkout(note: &std::path::Path) -> Option<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    let folder = std::fs::read_to_string(note).ok()?;
    let name = format!("checkout-{}", data_encoding::HEXLOWER.encode(&Sha256::digest(&folder)));
    (note.file_name()? == name.as_str()).then(|| folder.into())
}

/// What the binary running was built as, which its `main` says first thing (`set_built`): only
/// the binaries' entry points (src-tauri/src/main.rs, bin/codealong-engine.rs) read
/// `CODEALONG_RELEASE` and `CODEALONG_COMMIT` at compile time. Read in this library, every
/// relaunch at a new commit compiled all of it, and the desktop library after it, again; read
/// there, only the binaries are. src/conventions.test.ts holds every other file to that. Unset,
/// as in tests, a build is no release and has no commit.
static BUILT: std::sync::OnceLock<Built> = std::sync::OnceLock::new();

struct Built {
    release: bool,
    commit: Option<&'static str>,
    preview: Option<&'static str>,
}

/// Says what this build is, from the entry point before anything asks: whether `CODEALONG_RELEASE`
/// was set, `CODEALONG_COMMIT` and the preview's source digest. Only the first call counts.
pub fn set_built(release: bool, commit: Option<&'static str>, preview: Option<&'static str>) {
    let _ = BUILT.set(Built { release, commit: commit_of(commit), preview });
}

/// scripts/engine.sh checks the copy it got after Cargo released its lock.
pub(crate) fn preview_state() -> Option<&'static str> {
    BUILT.get().and_then(|b| b.preview)
}

/// A commit as relaunch.sh hands it over: empty when the checkout had uncommitted changes.
fn commit_of(commit: Option<&'static str>) -> Option<&'static str> {
    commit.map(str::trim).filter(|c| !c.is_empty())
}

/// Whether this build is a signed release that updates itself (`CODEALONG_RELEASE` set by
/// `scripts/release.sh` / `scripts/installers.sh`).
pub fn is_release_build() -> bool {
    BUILT.get().is_some_and(|b| b.release)
}

/// The commit a development build was built from: `scripts/relaunch.sh` sets `CODEALONG_COMMIT`
/// when the checkout is clean.
pub fn built_commit() -> Option<&'static str> {
    BUILT.get().and_then(|b| b.commit)
}

/// What the engine was built from (build.rs): a hash of the Rust that goes into it, so two builds
/// that differ only in their windows have the same.
pub const ENGINE: &str = env!("CODEALONG_ENGINE");

/// Whether a process that says it runs `exe`, built with `engine`, is this build.
pub fn same_build(engine: Option<&str>, exe: Option<&str>) -> bool {
    engine == Some(ENGINE) && exe.map(std::path::PathBuf::from) == crate::procs::this_binary()
}

#[cfg(test)]
mod built_tests {
    #[test]
    fn another_build_cannot_redirect_an_earlier_binary_to_its_checkout() {
        use super::build_script::write_checkout;
        let dir = crate::fixtures::scratch("checkout-notes");
        let a = write_checkout(&dir, "first checkout");
        let b = write_checkout(&dir, "second checkout");
        assert_eq!(super::read_checkout(&a), Some("first checkout".into()));
        assert_eq!(super::read_checkout(&b), Some("second checkout".into()));
        std::fs::copy(b, &a).unwrap();
        assert_eq!(super::read_checkout(&a), None);
    }

    #[test]
    fn a_commit_is_none_when_relaunch_hands_over_an_empty_one() {
        assert_eq!(super::commit_of(Some("1a2b3c4\n")), Some("1a2b3c4"));
        assert_eq!(super::commit_of(Some("")), None);
        assert_eq!(super::commit_of(Some("  ")), None);
        assert_eq!(super::commit_of(None), None);
    }

    #[test]
    fn a_build_nothing_has_described_is_no_release_with_no_commit() {
        // No test sets it: the engine's tests, and a library user that never does, get this.
        assert!(!super::is_release_build());
        assert_eq!(super::built_commit(), None);
        assert_eq!(super::preview_state(), None);
    }
}

/// The engine's build script, so the tests can check what `engine_id` hashes.
#[cfg(test)]
#[path = "../build.rs"]
#[allow(dead_code)]
mod build_script;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    fn extract_quoted_paths(src: &str) -> Vec<&str> {
        let mut out = Vec::new();
        // Check `Path::new("...")` and every string literal inside `for dir in [...]` / `for file in [...]`.
        for line in src.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.split("Path::new(\"").nth(1) {
                if let Some(p) = rest.split('"').next() {
                    out.push(p);
                }
            }
        }
        for marker in ["for dir in [", "for file in ["] {
            if let Some(rest) = src.split(marker).nth(1) {
                if let Some(list) = rest.split(']').next() {
                    for part in list.split('"').skip(1).step_by(2) {
                        out.push(part);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn build_script_rerun_paths_all_exist() {
        let engine_dir = crate::fixtures::manifest_dir();
        let engine_paths = extract_quoted_paths(include_str!("../build.rs"));
        assert!(!engine_paths.is_empty(), "expected rerun paths in crates/engine/build.rs");
        for rel in engine_paths {
            assert!(engine_dir.join(rel).exists(), "missing rerun-if-changed path in crates/engine/build.rs: {rel}");
        }

        let sys_dir = engine_dir.join("../sys");
        let sys_paths = extract_quoted_paths(include_str!("../../sys/build.rs"));
        assert!(!sys_paths.is_empty(), "expected rerun paths in crates/sys/build.rs");
        for rel in sys_paths {
            assert!(sys_dir.join(rel).exists(), "missing rerun-if-changed path in crates/sys/build.rs: {rel}");
        }
    }

    #[derive(serde::Deserialize)]
    struct Metadata {
        workspace_root: PathBuf,
        packages: Vec<Package>,
    }

    #[derive(serde::Deserialize)]
    struct Package {
        manifest_path: PathBuf,
    }

    /// The folder of every package of the workspace but the desktop app's own, as cargo itself
    /// has them: a path dependency inside the workspace is a member without being listed.
    fn headless_members(workspace: &Path) -> BTreeSet<PathBuf> {
        let out = std::process::Command::new(env!("CARGO"))
            .args(["metadata", "--no-deps", "--offline", "--format-version", "1", "--manifest-path"])
            .arg(workspace.join("Cargo.toml"))
            .output()
            .expect("run cargo metadata");
        assert!(out.status.success(), "cargo metadata failed: {}", String::from_utf8_lossy(&out.stderr));
        let metadata: Metadata = serde_json::from_slice(&out.stdout).expect("cargo metadata's JSON");
        let root = dunce::canonicalize(&metadata.workspace_root).unwrap();
        let dirs = metadata.packages.iter().map(|p| dunce::canonicalize(p.manifest_path.parent().unwrap()).unwrap());
        dirs.filter(|dir| *dir != root).collect()
    }

    /// A crate added to the workspace goes into `CODEALONG_ENGINE` without anyone naming it, or a
    /// relaunch would keep a server built without its changes and nothing would say so; and the
    /// desktop app's own package stays out, so a relaunch that changed only it keeps the server.
    #[test]
    fn engine_id_hashes_every_headless_workspace_member() {
        let workspace = crate::fixtures::manifest_dir().join("../..");
        let manifest = std::fs::read_to_string(workspace.join("Cargo.toml")).unwrap();
        let inputs = super::build_script::engine_inputs(&workspace, &manifest);
        let inputs: BTreeSet<PathBuf> = inputs.iter().map(|p| dunce::canonicalize(p).unwrap()).collect();
        let members = headless_members(&workspace);
        assert!(members.len() > 1, "cargo metadata found no headless members: {members:?}");
        for dir in &members {
            let build = dir.join("build.rs");
            for wanted in [dir.join("src"), dir.join("Cargo.toml")].into_iter().chain(build.is_file().then_some(build)) {
                assert!(inputs.contains(&wanted), "engine_id (crates/engine/build.rs) doesn't hash {}", wanted.display());
            }
        }
        let root = dunce::canonicalize(&workspace).unwrap();
        assert!(inputs.contains(&root.join("Cargo.lock")));
        for desktop in ["src", "Cargo.toml", "build.rs"] {
            assert!(!inputs.contains(&root.join(desktop)), "engine_id hashes the desktop app's {desktop}");
        }
    }

    #[test]
    fn workspace_members_reads_the_list_however_its_written() {
        use super::build_script::workspace_members;
        let one_line = "[package]\nname = \"app\"\n\n[workspace]\nmembers = [\".\", \"crates/sys\", 'peer']\ndefault-members = [\"crates/sys\"]\n";
        assert_eq!(workspace_members(one_line), [".", "crates/sys", "peer"]);
        let lines = "[workspace.metadata.x]\nmembers = [\"not-a-member\"]\n\n[workspace]\nresolver = \"2\"\nmembers = [ # the app first\n    \".\",\n    # headless\n    \"crates/engine\",\n    \"vt\", # its own crate\n]\n";
        assert_eq!(workspace_members(lines), [".", "crates/engine", "vt"]);
    }

    #[test]
    fn workspace_tables_leave_out_the_desktop_packages_own() {
        let manifest = "[package]\nname = \"app\"\n[workspace]\nmembers = [\".\"]\n[dependencies]\ntauri = \"2\"\n[workspace.dependencies]\nserde = \"1\"\n[workspaces]\nx = 1\n[profile.dev]\ndebug = 1\n";
        let tables = super::build_script::workspace_tables(manifest);
        assert_eq!(tables, "[workspace]\nmembers = [\".\"]\n[workspace.dependencies]\nserde = \"1\"\n");
    }
}
