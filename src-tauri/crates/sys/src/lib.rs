//! Headless OS abstractions, process/PTY/JSON-RPC helpers, atomic file store, HTTP/JSON utilities
//! and screen geometry shared by Codealong's engine and desktop app. Keeps zero Tauri, Tokio,
//! SQLite or iroh dependencies so it compiles once and tests fast in isolation.

// The engine's checkout: reading it has cargo rebuild this crate whenever another checkout built
// it into the shared build directory last (see .cargo/config.toml).
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

/// Codealong's app version (read from `src-tauri/tauri.conf.json` by `build.rs` so HTTP User-Agent
/// and JSON-RPC `clientInfo` stay in step with `scripts/version.sh`).
pub const APP_VERSION: &str = env!("CODEALONG_VERSION");

pub mod carryon;
#[cfg(test)]
pub(crate) mod fixtures;
pub mod geometry;
pub mod http;
pub mod jsonedit;
pub mod os;
pub mod procs;
pub mod proctable;
pub mod programs;
pub mod rpc;
pub mod store;
pub mod tailer;
pub mod throttle;
pub mod util;
pub mod version;
