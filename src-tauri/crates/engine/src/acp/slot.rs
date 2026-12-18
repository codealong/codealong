//! What acp asks of the engine above it (`Above`), and the one place it's looked up (`above`).
//!
//! acp is to go down into a crate of its own below the engine, which can't name the engine's
//! modules: what it needs of the harnesses' adapters, of a bot, and of the readers of Codealong's
//! own messages is asked here instead, and answered only in `&'static dyn Acp` (harness/acp.rs,
//! acp's own) and plain data, never an `Adapter`. The engine answers in acp_answers.rs, outside
//! acp.
//!
//! The answers come in at link time, not at startup: the engine defines one function,
//! `codealong_acp_engine_slot`, with `fill_acp_slot!`, and `above` calls it through an `extern`
//! declaration. A value the server set as it started would be empty in the engine's unit tests,
//! which run acp without a server and would each have to set it; the function is in every binary
//! that links the engine, its test binary included.
//!
//! What fails when:
//! - None defined: the link, with "undefined symbol `codealong_acp_engine_slot`", in any binary
//!   that can reach `above` (one that never does is linked without it).
//! - Two defined: nothing. Which archive member the linker loads first wins, silently or with
//!   a "duplicate symbol" warning (checked on macOS with ld64, 2026-12-17). So
//!   src/conventions.test.ts holds `fill_acp_slot!` to once outside tests, in the engine, and
//!   the symbol's name to this file.
//!
//! A stand-in for acp's own tests is a `fill_acp_slot!` inside a `#[cfg(test)]` module of the
//! crate the tests are in, never behind a feature: a crate's tests turn on its dependencies'
//! `in-tests`, so a stand-in behind one would be a second definition in the engine's test
//! binary, which nothing catches. A dependency's `cfg(test)` code is never built into another
//! crate's binary. The Linux link is CI's; on Windows this hasn't been linked yet.

use std::path::Path;

use crate::config::{AccountCfg, Config};
use crate::glance::Glance;
use crate::harness::Acp;
use crate::model::{Harness, SessionMode};
use crate::start::Place;
use codealong_model::bots::BotTools;

/// What acp asks of the engine: about a harness's adapter, an account, a bot's session and what
/// one of Codealong's own messages says.
pub trait Above: Sync {
    /// A harness's ACP adapter, and what's particular to it (`Adapter::acp`); None where it has
    /// none.
    fn acp(&self, harness: Harness) -> Option<&'static dyn Acp>;

    /// Every harness's ACP adapter, in the order the app lists the harnesses.
    fn acps(&self) -> Vec<&'static dyn Acp>;

    /// Whether a harness's sessions pick an effort apart from their model (`Adapter::efforts`
    /// isn't empty). One that doesn't, Antigravity, has it in the model's id.
    fn picks_effort(&self, harness: Harness) -> bool;

    /// One of a harness's modes, by the id its ACP agent gives it, named as its own windows name
    /// it (`Adapter::mode`). None for one it doesn't know.
    fn mode(&self, harness: Harness, id: &str) -> Option<SessionMode>;

    /// Whether a harness's agent asks questions without waiting on them (`Adapter::asks_aside`).
    fn asks_aside(&self, harness: Harness) -> bool;

    /// Where an account can start a session, the usual place first (`Adapter::places`); None
    /// where it can't, or where its harness isn't one Codealong knows.
    fn places(&self, account: &AccountCfg, home: &Path) -> Option<Vec<Place>>;

    /// A harness's accounts: config.toml's, and those an integration manages
    /// (`harness::accounts_of`).
    fn accounts_of(&self, cfg: &Config, harness: Harness) -> Vec<AccountCfg>;

    /// The tools a bot's session is given, by the session's key (bots/tools.rs `tools_for`).
    fn bot_tools(&self, key: &str) -> Option<BotTools>;

    /// What a message from Codealong is about, past the line that says so, as its card reads it:
    /// one message, not a batch of them (glance.rs `of_single`).
    fn glance(&self, text: &str) -> Glance;

    /// Whether a message from Codealong is its notice that a review of your pull request is held
    /// back (autoreview's `is_held_notice`), which doesn't take a queued review's place.
    fn is_held_notice(&self, text: &str) -> bool;

    /// The pull request's URL and the short head an own-PR review handed back is of (autoreview's
    /// `review_ref`); None for a held notice, any other message, or one without them.
    fn review_ref(&self, text: &str) -> Option<(String, String)>;

    /// Text Codealong sends by itself, after the line that says so, which names what the text is
    /// about as its card reads it (glance.rs `by_codealong`).
    fn by_codealong(&self, text: &str) -> String;
}

unsafe extern "Rust" {
    /// The engine's answers, which `fill_acp_slot!` defines once, in the engine.
    safe fn codealong_acp_engine_slot() -> &'static dyn Above;
}

/// What acp asks of the engine, wherever in acp it's asked.
pub fn above() -> &'static dyn Above {
    codealong_acp_engine_slot()
}

/// Defines the function `above` calls, answering with `$answers` (a constant whose type
/// implements `Above`): once in the engine, or as a stand-in in a `#[cfg(test)]` module.
#[macro_export]
macro_rules! fill_acp_slot {
    ($answers:expr) => {
        #[unsafe(no_mangle)]
        fn codealong_acp_engine_slot() -> &'static dyn $crate::acp::slot::Above {
            static ANSWERS: &dyn $crate::acp::slot::Above = &$answers;
            ANSWERS
        }
    };
}
