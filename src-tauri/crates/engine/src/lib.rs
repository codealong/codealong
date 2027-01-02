//! Headless engine for Codealong: harness readers, board rules, automations, GitHub/device sync,
//! HTTP/RPC server (`serve`), command-line interface (`cli`), and headless snapshots (`snapshot`).
//!
//! Deliberately depends on `codealong-sys`, `codealong-peer`, and `codealong-vt` with zero Tauri,
//! WebKit, GTK, tray-icon, or platform windowing dependencies. The Tauri desktop shell
//! (`src-tauri/src/`) builds on top of this crate as a thin view layer.

// Cargo rebuilds a crate when an environment variable it reads changes; reading CODEALONG_CHECKOUT
// here ensures checkouts sharing CARGO_TARGET_DIR rebuild cleanly when another checkout built last.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub use codealong_core::{attachments, config, editors, launch, perf, shortcut};
use codealong_core::{boundary, prices};
pub use codealong_github::prmerge;
pub use codealong_model::{config_types, zoom_scale};
pub use codealong_peer::{api, net as irohnet, proto as peerproto};
pub use codealong_sys::{carryon, geometry, http, jsonedit, os, procs, proctable, programs, rpc, store, tailer, throttle, util, version, APP_VERSION};
pub use codealong_terminals as terminals;
pub use codealong_terminals::runner as terminal_runner;

mod accountpoll;
mod paging;
mod acp;
mod acp_answers;
mod adapters;
mod actions;
mod analytics;
mod agentdone;
mod agentmove;
mod antigravity;
pub mod archived;
pub mod asknotify;
mod artifacts;
mod aside;
mod automate;
mod autoreview;
mod autosnooze;
pub mod barfeed;
mod began;
pub mod board;
pub mod boards;
pub mod dashboards;
pub mod bots;
pub mod build_info;
mod bysession;
mod caller;
pub mod call;
pub mod calls;
mod changes;
mod chatter;
pub mod chrome;
mod chrometabs;
mod devtools;
pub mod claude;
mod cleanup;
pub mod cli;
pub mod cliversion;
mod clones;
pub mod codex;
mod cursor;
mod cycle;
mod decisions;
mod detect;
mod devicekey;
mod delegation;
mod dismissed;
pub mod ear;
mod echo;
pub mod emblems;
pub mod engine;
mod exhausted;
mod expiring;
pub mod experiments;
// The tests' sessions, lanes and scratch folders are codealong-peer's, compiled here too: one
// crate's tests can't see another's test-only code.
#[cfg(test)]
#[path = "../../../peer/types/src/fixtures.rs"]
mod fixtures;
// A made-up Mac for the browser checks to run against (`--snapshot --fixture`): in debug builds,
// which is what the checks run (scripts/engine.sh), and not in the app people install.
#[cfg(debug_assertions)]
pub mod fixture;
mod deploys;
mod ghpoll;
mod git;
mod github;
mod glance;
mod handoff;
pub mod harness;
mod held;
mod helpers;
mod hibernate;
mod hygiene;
mod idle;
pub mod improve_model;
mod incognito;
mod insights;
pub mod install;
mod jev;
mod job_sweep;
pub mod farear;
pub mod ledger;
mod letout;
mod limits;
pub mod listen;
pub mod load;
pub mod mcp;
mod meetings;
pub mod model;
mod newfolder;
mod nudges;
mod open_http;
mod opencode;
mod orgavatars;
mod origins;
mod outbox;
mod passon;
pub mod placemove;
pub mod peerfeed;
pub mod sharing;
pub mod peers;
mod phonepush;
mod pranswers;
mod prasks;
pub mod prdiff;
mod presented;
mod previews;
mod prlinks;
mod prpictures;
pub mod pulse;
mod providerflags;
mod reading;
mod reconnect;
pub mod remote_terminals;
mod repos;
mod rerequest;
pub mod resets;
pub mod retention;
mod reusable;
mod reviewdone;
mod route;
mod routelog;
pub mod rule;
mod runcode;
pub mod schedules;
mod search;
mod send;
pub mod sentfile;
pub mod serve;
pub mod server;
pub mod session_env;
pub mod session_target;
pub mod settings;
mod setup;
mod shared;
pub mod shown;
mod side;
pub mod signin;
pub mod signinrun;
mod skills;
pub mod snapshot;
mod snoozewhen;
pub mod sounds;
mod stale;
mod stance;
pub mod start;
pub mod starting;
mod starts;
mod state;
mod stops;
mod suggestions;
mod tags;
mod tailnet;
pub mod teamfile;
mod terminal;
mod todojev;
pub mod todos;
mod traffic;
pub mod training;
mod transcript;
pub mod transcript_archive;
mod turns;
mod unread;
mod usage;
pub mod views;
mod wakeask;
pub mod windowfeed;
mod worktree;
mod worktree_sweep;
