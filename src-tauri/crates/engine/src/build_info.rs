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
