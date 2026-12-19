//! What Codealong on one device says to Codealong on another. The Mac app's engine (src-tauri)
//! and apps that only watch, such as the phone app (codealong-ios), build on the same code, so
//! the two sides can't drift apart:
//!
//! - `proto`: the messages, and each side's proof that it holds its device key.
//! - `sharing`: the smaller public view of one project for other people.
//! - `feed`: a device's worktrees and sessions as it sends them, and the copy another keeps.
//! - `model`: the worktrees and sessions themselves, as the board shows them.
//! - `lane`: worktrees (lanes) and their git, PR, cleanup, preview and device state.
//! - `usage`: an account's plan usage: its limits, how close each is, and who it's signed in as.
//! - `load`: how busy a machine is, and how much room its disk has.
//! - `net`: link codes, and reaching a device anywhere through iroh by its key.
//! - `wire`: a connection, whatever carries it.
//! - `api`: what devices ask each other for, and what comes back.
//! - `glance`: what a message Codealong sent a session by itself comes to, in a line, for its card
//!   in the session's conversation.
//! - `pr`: pull requests as one device tells another of them: its PR list, a PR's detail and its
//!   merge box.
//! - `schedules`: the schedules your machines share, as each tells the others of its copies, so
//!   one of them runs each, or every one does.
//! - `side`: side conversations (`Side`, `SideTurn`, `SideKept`) as devices share and keep them.
//! - `bots`: a Mac's bots as another device lists them (`BotCard`), and their conversations
//!   (`BotConversation`, `BotEntry`).
//! - `terminal`: Codealong's own terminals as another device shows them and types into them: a
//!   session's terminals, their screens as frames of what changed, and what's typed.
//! - `client`: a device that only watches: it links, keeps feeds and asks, and answers nothing.
//!
//! `fixtures` is the tests' own: the sessions, lanes and scratch folders they build on, which the
//! engine's tests compile too.

// The engine's checkout: reading it has cargo rebuild this crate whenever another checkout built
// it into the shared build directory last (see .cargo/config.toml). Other apps that
// build on the crate don't set it.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod api;
pub mod bots;
pub mod client;
pub mod dashboards;
pub mod feed;
pub mod glance;
pub mod lane;
pub mod load;
#[cfg(test)]
pub(crate) mod fixtures;
pub mod model;
pub mod net;
pub mod pr;
pub mod proto;
pub mod replication;
pub mod schedules;
pub mod sharing;
pub mod side;
pub mod terminal;
pub mod usage;
pub mod wire;
