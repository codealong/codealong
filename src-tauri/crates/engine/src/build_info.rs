//! Build-time metadata shared between the headless engine and the desktop app: link scheme,
//! checkout identity, release-build flag, and the git commit a Codealong Dev build came from.

/// The scheme of Codealong's own links (`codealong://session/<key>`, src/codealongLinks.ts), which
/// the app's Info.plist claims.
pub const LINK_SCHEME: &str = "codealong";

/// The checkout this engine was built from: `.cargo/config.toml` sets `CODEALONG_CHECKOUT` to
/// the folder it's in. Every checkout builds into one shared directory, and the workspace's crates
/// to the same files from each, which cargo would take for fresh by their times alone. Cargo also
/// rebuilds a crate when an environment variable it read has changed, so reading this one here
/// (and in codealong-sys, codealong-peer and codealong-vt) rebuilds them whenever another checkout
/// built them last. It's `None` in a build that didn't go through that config.
pub const CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

/// Whether this build is a signed release that updates itself (`CODEALONG_RELEASE` set by
/// `scripts/release.sh` / `scripts/installers.sh`).
pub fn is_release_build() -> bool {
    option_env!("CODEALONG_RELEASE").is_some()
}

/// The commit a development build was built from: `scripts/relaunch.sh` sets `CODEALONG_COMMIT`
/// when the checkout is clean.
pub fn built_commit() -> Option<&'static str> {
    option_env!("CODEALONG_COMMIT").map(str::trim).filter(|c| !c.is_empty())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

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
        let engine_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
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
}
