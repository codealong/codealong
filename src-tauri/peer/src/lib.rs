//! What Codealong on one device says to Codealong on another. The Mac app's engine (src-tauri)
//! and apps that only watch, such as the phone app (codealong-ios), build on the same code, so
//! the two sides can't drift apart:
//!
//! - `proto`: the messages, and each side's proof that it holds its device key.
//! - `digits`: the six digits two devices show as one asks to link with the other.
//! - `sharing`: the smaller public view of one project for other people.
//! - `feed`: a device's worktrees and sessions as it sends them, and the copy another keeps.
//! - `net`: link codes, and reaching a device anywhere through iroh by its key.
//! - `wire`: a connection, whatever carries it.
//! - `client`: a device that only watches: it links, keeps feeds and asks, and answers nothing.
//!
//! What they say, as plain data (the worktrees and sessions in `model` and `lane`, the requests
//! in `api`, and `bots`, `glance`, `load`, `pr`, `schedules`, `side`, `terminal` and `usage`), is
//! codealong-peer-types (`types/`), re-exported here under the same names: a crate that needs
//! only the data depends on that alone, without iroh or tokio.

// The engine's checkout: reading it has cargo rebuild this crate whenever another checkout built
// it into the shared build directory last (see .cargo/config.toml). Other apps that
// build on the crate don't set it.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub use codealong_peer_types::{api, bots, calls, ears, glance, lane, load, model, pr, schedules, side, terminal, usage};

pub mod client;
pub mod dashboards;
pub mod digits;
pub mod feed;
#[cfg(test)]
#[path = "../types/src/fixtures.rs"]
pub(crate) mod fixtures;
pub mod net;
pub mod proto;
pub mod replication;
pub mod sharing;
pub mod wire;
