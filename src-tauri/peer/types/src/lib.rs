//! What Codealong on one device says to Codealong on another, as plain data: serde types and
//! the rules that go with them, and nothing that connects. codealong-peer (the folder above)
//! carries them, over the tailnet or iroh, and re-exports each module under the same name, so
//! `codealong_peer::model` and the rest read as before, on the Macs and on the phone.
//!
//! - `model`: the worktrees and sessions themselves, as the board shows them.
//! - `lane`: worktrees (lanes) and their git, PR, cleanup, preview and device state.
//! - `usage`: an account's plan usage: its limits, how close each is, and who it's signed in as.
//! - `load`: how busy a machine is, and how much room its disk has.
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
//! - `calls`: talking with a session or a bot out loud, as the window or phone it's made from is told
//!   of it.
//! - `ears`: a listening whose session is on one Mac, heard by another's microphone and audio.
//!
//! `fixtures` is the tests' own: the sessions, lanes and scratch folders they build on, which
//! codealong-peer's and the engine's tests compile too.

// The engine's checkout: reading it has cargo rebuild this crate whenever another checkout built
// it into the shared build directory last (see .cargo/config.toml). Other apps that
// build on the crate don't set it.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod api;
pub mod bots;
pub mod calls;
pub mod ears;
#[cfg(test)]
pub(crate) mod fixtures;
pub mod glance;
pub mod lane;
pub mod load;
pub mod model;
pub mod pr;
pub mod schedules;
pub mod side;
pub mod terminal;
pub mod usage;
