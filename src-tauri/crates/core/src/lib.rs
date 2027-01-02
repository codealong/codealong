//! Codealong's settings and the terminals it starts sessions in, below the engine: `config.toml`
//! as it's read, written and checked on its own (`config`), the terminals and what each is sent
//! for a start, a send or a key (`launch`), and what those need that needs nothing above them:
//! API prices (`prices`), the timing log (`perf`), the global shortcut (`shortcut`), the editors a
//! folder opens in (`editors`), files handed to agents (`attachments`) and boundary groups'
//! routing (`boundary`). With them, the words a session is sent in: the lines that say who a
//! message is from, written and read (`marks`), what Codealong tells it of its helpers and of its
//! pull request's review, written and read too (`news`), and what a send comes to (`sent`); how
//! much of a long text its conversation shows (`clip`), who asks for what's done to a session
//! (`from`), which limits a session spends (`spending`), what a running session is switched to
//! (`switch`), and the board's rules that need nothing above them (`board`). Nothing here names
//! the engine: what a save's check or a terminal's show needs of it, the engine hands in
//! (`config::parse_with`, `launch::show_own_terminals_by`). The engine's lib.rs re-exports each
//! settings module under its own name, so its `crate::config` is this one, and the engine's
//! modules that had what the others hold re-export it where it was (send.rs, glance.rs,
//! helpers.rs, autoreview.rs, transcript.rs, harness.rs, start.rs, board.rs).

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

// What the modules here name as `crate::…`, as the engine's lib.rs and model.rs have them.
use codealong_model::{config_types, zoom_scale};
use codealong_sys::{os, procs, store, throttle, util, APP_VERSION};
use codealong_terminals as terminals;
mod model {
    pub use codealong_model::board::*;
    pub use codealong_model::core::*;
}

// The tests' sessions, lanes and scratch folders are codealong-peer-types', compiled here too: one
// crate's tests can't see another's test-only code.
#[cfg(test)]
#[path = "../../../peer/types/src/fixtures.rs"]
mod fixtures;

pub mod attachments;
pub mod board;
pub mod boundary;
pub mod clip;
pub mod config;
pub mod editors;
pub mod from;
pub mod launch;
pub mod marks;
pub mod news;
pub mod perf;
pub mod prices;
pub mod sent;
pub mod shortcut;
pub mod spending;
pub mod switch;
