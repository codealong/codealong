//! What the windows ask of the engine, answered by the server (serve.rs): every command of a
//! window's that reads or changes what the engine, your other devices or Codealong's files hold.
//! A window invokes one by its name as it always has, the app hands it to the server over its
//! socket (`server::Request::Call`, lib.rs `forward`), and the server runs it here. What a window
//! does on its own screen (its windows, opening a file or a link, the floating bar's feed) is the
//! app's own, in lib.rs.
//!
//! Each call takes its arguments as a Tauri command does, by their names in camelCase, missing
//! ones left out as `None`, and its answer goes back as the command's would: its `Ok` as JSON,
//! its `Err` as the words the window shows. `calls!` makes the table from the functions.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use serde_json::Value;

pub use crate::actions::Pulled;
use crate::sharing::network::files as shared_files;
use crate::util::{self, words};
use crate::{acp, actions, analytics, api, archived, autoreview, boards, config, cpu, dashboards, detect, engine, experiments, github, harness, idle, improve_model as improve, install, ledger, model, newfolder, peers, prasks, prlinks, prmerge, pulse, resets, route, routelog, runcode, schedules, search, send, session_target, setup, side, skills, stale, start, starting, store, terminals, todojev, todos, training, transcript, transcript_archive, views, zoom_scale as zoom};

mod archive_checks;
use archive_checks::check_archive_add_folder;
mod bots;
#[cfg(test)]
use bots::{attach_bot_session_in, put_away_there};
mod retention;
use retention::check_settings_change;
mod terminal;
mod who;
pub use crate::actions::Caller;
pub use crate::agentmove::MovedAnswer;
pub use who::NOT_CONNECTED;
pub(crate) use who::may_attach;
use who::{app_only, app_only_asked, ask_as_window, ask_device_as_window, by_app, caller_session, team_caller, theirs, user_only, windows_own, yours_to_call};

/// What a call runs with: the server's engine, your other devices, the automatic reviewer, and
/// who invoked the call.
#[derive(Clone)]
pub struct Ctx {
    pub engine: engine::Handle,
    pub peers: peers::Peers,
    pub reviews: Arc<Mutex<autoreview::Reviewer>>,
    pub caller: Caller,
}

impl Ctx {
    /// The same for a request of another device, which needs no reviewer.
    fn asker(&self) -> actions::Asker<'_> {
        actions::Asker { engine: &self.engine, peers: &self.peers, caller: &self.caller }
    }
}

/// The newest page of a conversation on the device `short`, as that device answered a window:
/// kept here once it's shown, and while the device can't be asked, the one kept before
/// (peers/kept.rs). Codealong's own windows alone are handed that one, or have one kept.
pub(crate) fn newest_there(c: &Ctx, short: &str, talk: peers::Talk, answer: Result<Value, String>) -> Result<Value, String> {
    match answer {
        Ok(page) => {
            if by_app(c) {
                c.peers.keep_page(short, talk, &page);
            }
            Ok(page)
        }
        Err(why) => c.peers.kept_page(short, talk).filter(|_| by_app(c)).ok_or(why),
    }
}

/// Teammates' shared worktrees for a call that weighs them beside the rest it does: for one of
/// Codealong's own windows alone (`by_app`), as the answer names them by the windows' keys. Anyone
/// else gets the rest. What an agent may read of them is `team_session_index`.
fn teammates_for(c: &Ctx, running: impl FnOnce() -> Vec<crate::sharing::team::TeamSessions>) -> Vec<crate::model::Lane> {
    if !by_app(c) { return Vec::new(); }
    crate::sharing::teamlanes::lanes(&running()).lanes
}

fn open_hosted_session_with(c: &Ctx, cfg: &config::Config, key: &str) -> Result<(), String> {
    user_only(c, "Only your user can open a session in another app.")?;
    let (board, archived) = c.engine.snapshot();
    let s = board
        .session(key)
        .map(|(_, s)| s)
        .or_else(|| archived.get(key).map(|(_, s)| s))
        .ok_or_else(|| "That session is gone.".to_string())?;
    session_target::open_hosted(cfg, s)
}

fn note_hosted_session_with(c: &Ctx, cfg: &config::Config, receipt: &session_target::HostedReceipt) -> Result<(), String> {
    user_only(c, "Only your user can note a session started in another app.")?;
    let Some(target) = cfg.apps.session_target.as_ref() else {
        return Ok(());
    };
    if session_target::record_receipt(target, &cfg.accounts, receipt) {
        c.engine.target_hosted_changed();
    }
    Ok(())
}

/// Metadata for one `calls!` handler, for generating `src/wire/commands.ts`.
#[cfg(feature = "ts-bindings")]
pub struct CallMeta {
    pub name: &'static str,
    pub args: Vec<(&'static str, String, bool)>,
    pub result: String,
}

/// Makes each function, `NAMES`, and `call`, which reads a call's arguments into the function's
/// parameters and writes its answer out.
macro_rules! calls {
    ($( $(#[$meta:meta])* fn $name:ident($c:ident $(, $arg:ident: $ty:ty)* $(,)?) -> Result<$ok:ty, String> $body:block )*) => {
        // Not every call needs what it runs with.
        $( $(#[$meta])* #[allow(unused_variables)] fn $name($c: &Ctx $(, $arg: $ty)*) -> Result<$ok, String> $body )*

        /// Every call, by the name a window invokes it by.
        pub const NAMES: &[&str] = &[$(stringify!($name)),*];

        /// Runs call `name` with the arguments a window sent; None for one there's no call for.
        pub fn call(c: &Ctx, name: &str, args: Value) -> Option<Result<Value, String>> {
            match name {
                $( stringify!($name) => Some((move || {
                    #[derive(serde::Deserialize)]
                    #[serde(rename_all = "camelCase")]
                    struct Args { $( $arg: $ty, )* }
                    let Args { $($arg),* } = serde_json::from_value(args).map_err(|e| format!("{}'s arguments didn't read: {e}", stringify!($name)))?;
                    let answer = $name(c $(, $arg)*)?;
                    serde_json::to_value(answer).map_err(|e| e.to_string())
                })()), )*
                _ => None,
            }
        }

        /// TypeScript metadata for every `calls!` handler, collecting all referenced wire types.
        #[cfg(feature = "ts-bindings")]
        pub fn manifest(cfg: &ts_rs::Config, v: &mut impl ts_rs::TypeVisitor) -> Vec<CallMeta> {
            vec![
                $( {
                    #[allow(unused_mut)]
                    let mut args = Vec::new();
                    $(
                        // `lib.rs::forward` injects `windowLabel` automatically; callers never pass it.
                        if stringify!($arg) != "window_label" {
                            <$ty as ts_rs::TS>::visit_generics(v);
                            <$ty as ts_rs::TS>::visit_dependencies(v);
                            v.visit::<$ty>();
                            args.push((stringify!($arg), <$ty as ts_rs::TS>::name(cfg), <$ty as ts_rs::TS>::IS_OPTION));
                        }
                    )*
                    <$ok as ts_rs::TS>::visit_generics(v);
                    <$ok as ts_rs::TS>::visit_dependencies(v);
                    v.visit::<$ok>();
                    let raw_ok = <$ok as ts_rs::TS>::name(cfg);
                    let result = if raw_ok == "null" { "void".to_string() } else { raw_ok };
                    CallMeta { name: stringify!($name), args, result }
                } ),*
            ]
        }
    };
}

/// The process, worktree and prompt's opening of the start made `at`, as its line under its
/// session has them.
fn started(c: &Ctx, at: i64) -> Result<(Option<u32>, String, Option<String>), String> {
    c.engine.read(|b| starting::find(b, at).map(|s| (s.pid, s.lane.clone(), s.opens.clone()))).ok_or_else(|| "It has made its session, or was stopped.".to_string())
}

/// The time of the board that shows a change, out of what an action answered.
fn shown_at(v: Value) -> Option<i64> {
    v.as_i64()
}

/// What marking a session done came to (`actions.rs` `done`), for the window that asked: the
/// cross-device `api::Done` outcome plus the board timestamp that shows it on this device.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DoneOutcome {
    #[serde(flatten)]
    pub inner: api::Done,
    /// The time of the board that shows it archived here; none when nothing moved yet or the
    /// session is on another device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// Result of `session_answer`: plain message for ordinary approvals and remote answers, or
/// `MovedAnswer` when confirming a local move request so the window knows whether and which copy
/// to follow.
#[derive(serde::Serialize, serde::Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(untagged)]
pub enum AnswerResult {
    Said(String),
    Moved(MovedAnswer),
}

/// What the merge box's act did, for the window that asked.
#[derive(serde::Serialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct MergeDone {
    /// What it couldn't do after (a branch that stayed).
    note: Option<String>,
    /// The time of the first board that shows the PR merged, for a merge.
    shown_at: Option<i64>,
    /// Merge and done…: what marking its session done said (actions.rs `done`), or why that
    /// wasn't done (`done_error`).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    done: Option<DoneOutcome>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    done_error: Option<String>,
}

/// Refusal message when a non-window caller attempts to change an account's default permission mode.
const ACCOUNT_MODE_IS_ITS_USERS: &str = "Only your user can change an account’s default permission mode, in Codealong.";

calls! {
    /// What sessions used and cost in the last `days` days, for the Analytics window (ledger.rs), for
    /// one account or all. Asking reads what's new in the background too, for the next time.
    fn token_report(c, days: u32, account: Option<String>) -> Result<ledger::Report, String> {
        ledger::nudge();
        ledger::report(days, account.as_deref()).map_err(words)
    }

    /// Your part in the work over the last `days` days, for the Analytics window's Your part and
    /// Sessions (analytics.rs), for one account or all; empty while the experiment is off.
    fn analytics_report(c, days: u32, account: Option<String>) -> Result<analytics::Analytics, String> {
        analytics::report(Some(&c.engine.board()), days, account.as_deref()).map_err(words)
    }

    /// The same reports for one linked computer. The window matches subscriptions across the
    /// usage feeds and asks each computer under its own account name.
    fn device_report(c, device: String, days: u32, account: Option<String>, analytics: bool) -> Result<analytics::DeviceReport, String> {
        app_only(c, "Read linked computers in the Analytics window.")?;
        actions::typed(actions::ask_device(&c.peers, api::LEDGER_REPORT, &device, actions::params::LedgerReport { days, account, analytics })?)
    }

    /// Experiments report and leaderboard (experiments/report.rs), for the Analytics window's
    /// Experiments tab; empty while `[experimental] experiments` is off.
    fn experiment_report(c, experiment: Option<String>) -> Result<experiments::report::Report, String> {
        let cfg = config::current().map_err(words)?;
        experiments::report::build(&cfg, experiment.as_deref()).map_err(words)
    }

    /// The heartbeat at the foot of the main window (pulse.rs): the last couple of minutes' model
    /// calls on every account. Asking keeps the ledger reading calls as they're written for a
    /// while.
    fn pulse(c) -> Result<pulse::Pulse, String> {
        pulse::read(util::now_ms()).map_err(words)
    }

    /// What the heartbeat's card says of the last hour and day (pulse.rs), its busiest session
    /// named as the board names it.
    fn pulse_card(c) -> Result<pulse::Card, String> {
        let board = c.engine.board();
        let mut card = pulse::card(util::now_ms(), &board.usage).map_err(words)?;
        if let Some(b) = card.busiest.as_mut() {
            b.title = board.session(&b.key).map(|(_, s)| s.title.clone());
        }
        Ok(card)
    }

    /// What uses this machine's CPU over the last minute (cpu.rs): each session, and what isn't any
    /// session's. None until the server has looked twice. An agent is told how much the sessions it
    /// may know of use, and not what they run.
    fn cpu_use(c) -> Result<Option<cpu::CpuUse>, String> {
        let asker = caller_session(c)?;
        let (board, archived) = c.engine.snapshot();
        Ok(cpu::now().map(|u| u.told(&board, &archived, asker.as_deref())))
    }

    /// Another machine's heartbeat, for its card (src/ui/MachineChip.tsx), as `pulse` reads this one's.
    fn device_pulse(c, device: String) -> Result<pulse::Pulse, String> {
        app_only(c, "See another machine's heartbeat on its card in Codealong.")?;
        actions::typed(actions::ask_device(&c.peers, api::MACHINE_PULSE, &device, serde_json::json!({}))?)
    }

    /// What the same card says of that machine's last hour and day, as `pulse_card` says of this one's.
    fn device_pulse_card(c, device: String) -> Result<pulse::Card, String> {
        app_only(c, "See another machine's heartbeat on its card in Codealong.")?;
        actions::typed(actions::ask_device(&c.peers, api::MACHINE_PULSE_CARD, &device, serde_json::json!({}))?)
    }

    /// What one session used and cost, by model, for its panel.
    fn session_tokens(c, key: String) -> Result<ledger::SessionSpent, String> {
        ledger::session(&key).map_err(words)
    }

    /// On-demand cursor-paginated query over archived sessions kept off the live `Board`
    /// (`archived.rs`). Supports project filtering, query/transcript-hit search, agent/label
    /// facets, device filtering, explicit key/origin-family hydration (Canvas, PR links,
    /// schedules, open detail), Quick cross-project ranking, and keyset pagination across this
    /// machine and linked devices.
    fn archived_sessions(c, query: archived::ArchivedQuery) -> Result<archived::ArchivedPage, String> {
        if query.is_local_only() {
            return Ok(c.engine.archived().query(&query));
        }
        let local = archived::local_query(&query).map(|lq| c.engine.archived().query(&lq));
        let remote = c.peers.archived_sessions(&query)?;
        if remote.is_empty() {
            return Ok(local.unwrap_or_default());
        }
        let mut pages = Vec::with_capacity(remote.len() + 1);
        if let Some(local_page) = local {
            pages.push(local_page);
        }
        pages.extend(remote);
        Ok(archived::merge_query_pages(&query, pages))
    }

    /// What "Close idle sessions" would close, sessions quiet for `after_ms` or longer, and with
    /// `archive` what it would only archive (idle.rs).
    fn idle_sessions(c, after_ms: i64, archive: bool) -> Result<idle::Plan, String> {
        let (board, archived) = c.engine.snapshot();
        Ok(idle::plan_now_in(&board, &archived, after_ms, archive))
    }

    /// Closes these sessions, each checked again first, and with `archive` archives them.
    fn close_idle_sessions(c, keys: Vec<String>, after_ms: i64, archive: bool) -> Result<Vec<idle::Outcome>, String> {
        idle::close_on(&c.engine, &keys, after_ms, archive)
    }

    /// What "Close stale terminals" would close: the terminal tabs unused for `after_ms` or longer
    /// (stale.rs).
    fn stale_terminals(c, after_ms: i64) -> Result<stale::Plan, String> {
        let (board, archived) = c.engine.snapshot();
        Ok(stale::plan_now_in(&board, &archived, c.engine.terminal_use(), after_ms))
    }

    /// Closes these tabs, each looked at again first.
    fn close_stale_terminals(c, keys: Vec<String>, after_ms: i64) -> Result<Vec<stale::Outcome>, String> {
        let (board, archived) = c.engine.snapshot();
        Ok(stale::close_in(&board, &archived, c.engine.terminal_use(), &keys, after_ms))
    }

    /// Closes one session from its menu: its terminal tab, or a background job stopped (idle.rs).
    /// Returns what happened, in a sentence.
    fn close_session(c, key: String) -> Result<String, String> {
        actions::run(&c.engine, &c.peers, actions::CLOSE, &key, serde_json::json!({})).map(|v| v.as_str().unwrap_or_default().to_string())
    }

    /// Done with a session: it ends as far as Codealong can end it, and is marked seen and
    /// archived (`actions::done`). `stop` ends work under way too; `end_helpers` and
    /// `keep_helpers` are what you chose for its helpers whose work isn't over; `clean_up` is
    /// Archive's, which removes the worktree made for it now rather than in a few days. Returns
    /// whether it was done, what happened in a sentence, and the time of the board that shows it.
    fn session_done(c, key: String, stop: bool, end_helpers: Vec<String>, keep_helpers: Vec<String>, clean_up: bool) -> Result<DoneOutcome, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_DONE, &key, actions::params::Done { stop, end_helpers, keep_helpers, clean_up, ..Default::default() })?)
    }

    /// Deletes a session for good (`actions::delete`), with any chosen helpers (`delete_helpers`)
    /// and unfinished ones to make your own (`keep_helpers`). Returns what happened, as `session_done` does.
    fn session_delete(c, key: String, stop: bool, delete_helpers: Option<Vec<String>>, keep_helpers: Option<Vec<String>>) -> Result<DoneOutcome, String> {
        app_only(c, "Deleting a session is its user's to do, in Codealong's windows: it can't be undone.")?;
        actions::typed(actions::run(&c.engine, &c.peers, actions::DELETE, &key, actions::params::Delete { stop, delete_helpers: delete_helpers.unwrap_or_default(), keep_helpers: keep_helpers.unwrap_or_default() })?)
    }

    /// Marks sessions seen, each on the device it's on: its status changes there, and so on every
    /// device. Returns the time of the board that shows the sessions on this device seen (none
    /// when they're all on other devices, whose feeds show it as they come in).
    fn mark_seen(c, keys: Vec<String>) -> Result<Option<i64>, String> {
        Ok(actions::run_keys(&c.engine, &c.peers, api::MARK_SEEN, keys, actions::params::Keys::default()).and_then(shown_at))
    }

    /// Marks sessions unread, each on the device it's on: each is Your turn again until it's seen
    /// or prompted. Returns the time of the board that shows it, as `mark_seen` does.
    fn mark_unread(c, keys: Vec<String>) -> Result<Option<i64>, String> {
        Ok(actions::run_keys(&c.engine, &c.peers, api::MARK_UNREAD, keys, actions::params::Keys::default()).and_then(shown_at))
    }

    /// Snoozes sessions until `until` (ms since the epoch), or wakes them with none, each on the
    /// device it's on; with `wake` (or legacy `room`), wakes early when that event happens,
    /// `until` at the latest. Returns the time of the board that shows it once every device has
    /// answered: one that didn't snooze its sessions is the error.
    fn snooze_sessions(c, keys: Vec<String>, until: Option<i64>, room: Option<bool>, wake: Option<crate::model::SnoozeWake>) -> Result<Option<i64>, String> {
        let wake = wake.or_else(|| room.unwrap_or(false).then_some(crate::model::SnoozeWake::Room));
        let room = wake == Some(crate::model::SnoozeWake::Room);
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_SNOOZE, keys, actions::params::Snooze { keys: Vec::new(), until, room, wake }).map(|v| v.and_then(shown_at))
    }

    /// Sets sessions that need you aside until their side conversations answer, each on the device
    /// it's on, where its side conversation runs. Returns the time of the board that shows it once
    /// every device has answered.
    fn aside_sessions(c, keys: Vec<String>) -> Result<Option<i64>, String> {
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_ASIDE, keys, actions::params::Keys::default()).map(|v| v.and_then(shown_at))
    }

    /// Quiets sessions, or makes them heard again with `quiet` false, each on the device it's on.
    fn quiet_sessions(c, keys: Vec<String>, quiet: bool) -> Result<Option<i64>, String> {
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_QUIET, keys, actions::params::Quiet { keys: Vec::new(), quiet }).map(|v| v.and_then(shown_at))
    }

    /// Puts labels on sessions, by name (a new one is made) or id, and takes others off, each on
    /// the device it's on, whose labels they are.
    fn label_sessions(c, keys: Vec<String>, add: Vec<String>, remove: Vec<String>) -> Result<Option<i64>, String> {
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_LABEL, keys, actions::params::Label { keys: Vec::new(), add, remove }).map(|v| v.and_then(shown_at))
    }

    /// Moves sessions to the top of what waits on you, or back to their places with `raised`
    /// false, each on the device it's on.
    fn raise_sessions(c, keys: Vec<String>, raised: bool) -> Result<Option<i64>, String> {
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_RAISE, keys, actions::params::Raise { raised, ..Default::default() }).map(|v| v.and_then(shown_at))
    }

    /// Says the work of sessions is urgent, or clears it with `urgent` false, each on the device
    /// it's on.
    fn urgent_sessions(c, keys: Vec<String>, urgent: bool) -> Result<Option<i64>, String> {
        windows_own(c, api::SESSION_URGENT, &Value::Null)?;
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_URGENT, keys, actions::params::Urgent { keys: Vec::new(), urgent }).map(|v| v.and_then(shown_at))
    }

    /// Makes sessions Loud, or takes that off with `loud` false, each on the device it's on. Yours
    /// alone to say: in a window, or your own terminal.
    fn loud_sessions(c, keys: Vec<String>, loud: bool) -> Result<Option<i64>, String> {
        user_only(c, actions::ONLY_YOU_MAKE_LOUD)?;
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_LOUD, keys, actions::params::Loud { keys: Vec::new(), loud }).map(|v| v.and_then(shown_at))
    }

    /// Makes helpers sessions of your own, for good, each on the device it's on.
    fn own_sessions(c, keys: Vec<String>) -> Result<Option<i64>, String> {
        actions::run_keys_heard(&c.engine, &c.peers, api::SESSION_OWN, keys, actions::params::Own { keys: Vec::new() }).map(|v| v.and_then(shown_at))
    }

    /// Snoozes your review of PRs (`owner/name#number`) until `until`, or wakes them with none;
    /// with `wake`, wakes early when that event happens, `until` at the latest.
    fn snooze_reviews(c, keys: Vec<String>, until: Option<i64>, wake: Option<crate::model::SnoozeWake>) -> Result<Option<i64>, String> {
        Ok(c.engine.snooze_reviews(keys, until, wake))
    }

    /// Turns telling a PR's primary session what happens on it on or off for the PR
    /// `owner/name#number` (nudges.rs), in pr-links.json, which the engine then reads at once.
    fn set_pr_nudge(c, key: String, on: bool) -> Result<(), String> {
        prlinks::change(|store| store.set_nudge(&key, on)).map_err(words)?;
        c.engine.pr_links_changed();
        Ok(())
    }

    /// Starts or stops watching the PR `owner/name#number`, from its card: its nudge then tells of
    /// everything (prlinks.rs `set_watch`), and the session it's for, its primary now, is picked as
    /// such, so that the watch ends with it (`PrItem::watched`).
    fn set_pr_watch(c, key: String, on: bool) -> Result<(), String> {
        let primary = c.engine.board().prs.iter().find(|p| p.key == key).and_then(|p| p.primary.clone()).filter(|_| on);
        if on && primary.is_none() {
            return Err(format!("{key} has no session here to tell, so nothing would watch it."));
        }
        prlinks::change(|store| {
            let watch = store.set_watch(&key, on);
            let picked = primary.as_ref().is_some_and(|s| store.set_primary(&key, s, util::now_ms()));
            watch || picked
        })
        .map_err(words)?;
        c.engine.pr_links_changed();
        Ok(())
    }

    /// Makes a session the PR's primary one, the one a nudge tells, from the PR's menu.
    fn set_pr_primary(c, key: String, session: String) -> Result<(), String> {
        prlinks::change(|store| store.set_primary(&key, &session, util::now_ms())).map_err(words)?;
        c.engine.pr_links_changed();
        Ok(())
    }

    /// Brings the configured `[apps.session_target]` app forward to a hosted session
    /// (`session_target::open_hosted`), running on the server so it always reads the live
    /// hosted-session registry rather than a stale client-process cache.
    fn open_hosted_session(c, key: String) -> Result<(), String> {
        let cfg = config::current().map_err(words)?;
        open_hosted_session_with(c, &cfg, &key)
    }

    /// Records a native session returned in a `[apps.session_target]` launch receipt in the
    /// server's hosted-session registry so the server remains the sole writer of the cache and
    /// republishes the board before the next poll.
    fn note_hosted_session(c, receipt: session_target::HostedReceipt) -> Result<(), String> {
        let cfg = config::current().map_err(words)?;
        note_hosted_session_with(c, &cfg, &receipt)
    }

    fn refresh(c) -> Result<(), String> {
        c.engine.refresh_github();
        Ok(())
    }

    fn refresh_usage(c) -> Result<(), String> {
        c.engine.refresh_usage();
        Ok(())
    }

    fn set_pinned(c, keys: Vec<String>) -> Result<(), String> {
        c.engine.set_pinned(keys);
        Ok(())
    }

    /// Sets a worktree's preview URL, and the Chrome profile it opens in over its project's, or
    /// clears them with no URL. Returns the time of the board that shows it.
    fn set_preview(c, lane_id: String, url: Option<String>, port: Option<u16>, chrome_profile: Option<String>) -> Result<Option<i64>, String> {
        // The sheet gives all of it: no URL takes the preview away, and no profile is its project's.
        let change = match url {
            Some(url) => actions::params::Preview { url: Some(url), port: Some(port), chrome_profile: Some(chrome_profile), ..Default::default() },
            None => actions::params::Preview { clear: true, ..Default::default() },
        };
        actions::run(&c.engine, &c.peers, actions::PREVIEW, &lane_id, change).map(|v| v["at"].as_i64())
    }

    /// Marks a worktree reusable or not (reusable.rs). Returns the time of the board that shows it.
    fn set_reusable(c, lane_id: String, on: bool) -> Result<Option<i64>, String> {
        actions::run(&c.engine, &c.peers, actions::REUSABLE, &lane_id, actions::params::Reusable { on }).map(|v| v["at"].as_i64())
    }

    /// Removes a worktree when nothing in it would be lost, or with `dry_run` says whether it can
    /// go and what would run (cleanup.rs), on the device it's on.
    fn remove_worktree(c, lane_id: String, dry_run: bool) -> Result<api::Removal, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::WORKTREE_REMOVE, &lane_id, api::params::Remove { dry_run, ..Default::default() })?)
    }

    /// Delete worktree: removes a worktree with what only it has, and its branch, once you've
    /// been shown that (`seen`, the stamp of what a dry run said it would lose), or with `dry_run`
    /// says what it would lose and what would run (cleanup.rs `discard`), on the device it's on.
    fn delete_worktree(c, lane_id: String, dry_run: bool, seen: String) -> Result<api::Removal, String> {
        actions::typed(ask_as_window(c, api::WORKTREE_REMOVE, &lane_id, api::params::Remove { dry_run, discard: true, seen, ..Default::default() })?)
    }

    fn set_pinned_worktrees(c, ids: Vec<String>) -> Result<(), String> {
        c.engine.set_pinned_worktrees(ids);
        Ok(())
    }

    fn set_pinned_prs(c, keys: Vec<String>) -> Result<(), String> {
        c.engine.set_pinned_prs(keys);
        Ok(())
    }

    /// Where what's typed in the quick panel should go, from Jev (route.rs), and whether a
    /// teammate may be on it already.
    fn route_quick(c, project: String, text: String) -> Result<route::Route, String> {
        actions::routed(&c.engine, &actions::From::Here, &teammates_for(c, crate::sharing::network::running_sessions), &project, &text)
    }

    /// Keeps what you did with what you typed in the quick panel, beside what Jev suggested for it
    /// (routelog.rs).
    fn note_route(c, note: routelog::Note) -> Result<(), String> {
        routelog::note(note, util::now_ms()).map_err(words)
    }

    /// Sessions whose prompts and replies have every word (search.rs), for the quick panel
    /// (defaults to `search::TYPED_LIMIT`; the CLI and legacy socket search pass `CLI_LIMIT`).
    fn search_text(c, words: Vec<String>, limit: Option<u32>) -> Result<search::Found, String> {
        actions::typed(actions::run_on(&c.engine, &c.peers, api::SEARCH, None, actions::params::Search { words, limit })?)
    }

    /// A page of a session's conversation, from its own record (transcript.rs): the newest when
    /// `before` is none, else what came before it.
    fn session_page(c, key: String, before: Option<u64>) -> Result<transcript::WirePage, String> {
        // A teammate's is read from them, as its team shares it.
        if let Some(k) = crate::sharing::teamlanes::Key::parse(&key) {
            team_caller(c)?;
            return crate::sharing::network::page_by_key(&c.engine, &k, before).map(|p| crate::sharing::teamlanes::page(p, None)).map_err(words);
        }
        let page = actions::run(&c.engine, &c.peers, api::SESSION_PAGE, &key, actions::params::Page { before, ..Default::default() });
        actions::typed(match crate::peerfeed::split_remote(&key) {
            Some((device, own)) if before.is_none() => newest_there(c, device, peers::Talk::Session(own), page)?,
            _ => page?,
        })
    }

    /// Full output of a single clipped tool item at `(cursor, n)`, read on demand when expanded.
    fn session_tool_output(c, key: String, cursor: u64, n: u32) -> Result<api::ToolOutput, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_TOOL_OUTPUT, &key, actions::params::ToolOutput { cursor, n, ..Default::default() })?)
    }

    /// The terminal tab a session shown in a window runs in, for Improve Codealong to picture
    /// (improve.rs `capture`): None when it isn't live in one whose tabs' windows can be found.
    /// The app's own question, about this Mac's screen, so no other device asks it.
    fn improve_tab(c, key: String) -> Result<Option<improve::Tab>, String> {
        improve::tab_of(&c.engine.board(), &key, improve::TAB_FIND_WAIT).map_err(words)
    }

    /// What a session waiting on you wants to do, when it's a tool call Codealong can answer for
    /// it (`harness::Adapter::pending`).
    fn session_pending(c, key: String) -> Result<Option<api::Pending>, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_PENDING, &key, actions::params::Session::default())?)
    }

    /// The skills a session in each of `folders` could be asked to run by name, and each of
    /// `accounts`' own (skills.rs), for the quick panel's `/` list. This machine's only.
    fn skills(c, folders: Vec<String>, accounts: Vec<String>) -> Result<skills::Listed, String> {
        let cfg = config::current().map_err(words)?;
        Ok(skills::list(&folders, &accounts, &cfg))
    }

    /// The skills a session could be asked to run by name, for its reply box's `/` list, read on
    /// the device it runs on (`api::SESSION_SKILLS`).
    fn session_skills(c, key: String) -> Result<skills::Listed, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_SKILLS, &key, actions::params::Session::default())?)
    }

    /// How a message sent to a session would reach it, for its box's placeholder (send.rs `way_in`).
    fn session_way(c, key: String) -> Result<Option<api::Way>, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_WAY, &key, actions::params::Session::default())?)
    }

    /// How a command of yours led by `!` would reach a session to run in its own shell, for what
    /// ⌥⏎ does in its box (send.rs `shell_way_in`); null where it can't. Only this Mac's
    /// sessions are asked: a remote session runs `!` on its Mac on ⏎ when that Mac takes runs,
    /// or takes `!` as a message otherwise.
    fn session_shell_way(c, key: String) -> Result<Option<api::Way>, String> {
        let cfg = config::current().map_err(words)?;
        send::shell_way_in(&c.engine.board(), &cfg, &key).map_err(words)
    }

    /// Allows or denies the tool call `id` a session waits on, if it's still the one waiting; or,
    /// with `answers`, answers the questions it asks. A deny with `message` tells it what to do
    /// instead. Only Codealong's own windows let a call through or answer a question: anything
    /// else that asks, an agent's session or a process it left running, may only deny, as the
    /// command may (actions.rs `deny_only`), or it could let its own calls through, or another
    /// session's.
    fn session_answer(c, key: String, id: String, answer: harness::Answer, answers: Option<Value>, message: Option<String>) -> Result<AnswerResult, String> {
        let params = actions::params::Answer { id, answer: Some(answer), answers, message, ..Default::default() };
        let got = ask_as_window(c, api::SESSION_ANSWER, &key, params)?;
        if let Ok(moved) = serde_json::from_value::<MovedAnswer>(got.clone()) {
            return Ok(AnswerResult::Moved(moved));
        }
        Ok(AnswerResult::Said(got.as_str().unwrap_or_default().to_string()))
    }

    /// What a session said and did after `after`, as it goes on.
    fn session_newer(c, key: String, after: u64) -> Result<transcript::WirePage, String> {
        if let Some(k) = crate::sharing::teamlanes::Key::parse(&key) {
            team_caller(c)?;
            return crate::sharing::network::page_by_key(&c.engine, &k, None).map(|p| crate::sharing::teamlanes::page(p, Some(after))).map_err(words);
        }
        let newer = actions::run(&c.engine, &c.peers, api::SESSION_NEWER, &key, actions::params::Newer { after, ..Default::default() })?;
        if let Some((device, own)) = crate::peerfeed::split_remote(&key) {
            c.peers.grow_page(device, own, after, &newer);
        }
        actions::typed(newer)
    }

    /// The reply a session is writing that its record doesn't have yet (actions.rs `stream`), for
    /// a panel that opens mid-turn, known by the key the window has for it.
    fn session_stream(c, key: String) -> Result<Option<acp::Stream>, String> {
        let Ok(got) = actions::run(&c.engine, &c.peers, api::SESSION_STREAM, &key, actions::params::Session::default()) else { return Ok(None) };
        Ok(serde_json::from_value::<acp::Stream>(got).ok().map(|s| acp::Stream { key, ..s }))
    }

    /// Stops the turn a session is taking, here or on another device, and says what happened.
    fn session_cancel(c, key: String) -> Result<String, String> {
        let said = actions::run(&c.engine, &c.peers, api::SESSION_CANCEL, &key, actions::params::Session::default())?;
        // Devices before stops reached every harness answered with nothing.
        Ok(said.as_str().unwrap_or("Stopped.").to_string())
    }

    /// Sends a message a session's harness holds until its turn ends (`id`, one of
    /// `Session::queued`) into the turn it's taking now, and says what happened.
    fn session_steer(c, key: String, id: String) -> Result<String, String> {
        let said = actions::run(&c.engine, &c.peers, api::SESSION_STEER, &key, actions::params::Steer { id, ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// The last of what a command a session left running in the background printed, read
    /// where it runs.
    fn session_task_output(c, key: String, id: String) -> Result<String, String> {
        let said = actions::run(&c.engine, &c.peers, api::SESSION_TASK_OUTPUT, &key, actions::params::Task { id, ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// Stops a command a session left running in the background, and says how it went.
    fn session_task_stop(c, key: String, id: String) -> Result<String, String> {
        let said = actions::run(&c.engine, &c.peers, api::SESSION_TASK_STOP, &key, actions::params::Task { id, ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// Takes a message a session's harness holds until its turn ends out of what it holds.
    fn session_unqueue(c, key: String, id: String) -> Result<api::Unqueued, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_UNQUEUE, &key, actions::params::Steer { id, ..Default::default() })?)
    }

    /// Discards a message held in Codealong's outbox while a session waits on its user. Only
    /// Codealong's own windows ask it (`app_only`), as the command may not: what's held for a
    /// session waiting on its user is that user's to drop. Another device's × comes as a device's
    /// request.
    fn session_discard_held(c, key: String, id: String) -> Result<String, String> {
        app_only(c, actions::HELD_IS_ITS_USERS)?;
        let said = actions::run(&c.engine, &c.peers, api::SESSION_DISCARD_HELD, &key, actions::params::DiscardHeld { id, ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// Answers an open question (`pending_id`) with a message held in Codealong's outbox (`held_id`).
    /// Only Codealong's own windows ask it (`app_only`), as the command may not: answering a
    /// question is its user's to do. Another device's Use as answer comes as a device's request.
    fn session_use_held(c, key: String, pending_id: String, held_id: String, pending_instance: Option<i64>) -> Result<String, String> {
        app_only(c, actions::HELD_IS_ITS_USERS)?;
        let said = actions::run(&c.engine, &c.peers, api::SESSION_USE_HELD, &key, actions::params::UseHeld { pending_id, pending_instance, held_id, ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// Acknowledges returned queued message ids already restored into the session's reply box.
    fn session_ack_returned(c, key: String, ids: Vec<String>) -> Result<(), String> {
        actions::run(&c.engine, &c.peers, api::SESSION_ACK_RETURNED, &key, actions::params::AckReturned { ids, ..Default::default() })?;
        Ok(())
    }

    /// Arms or disarms marking a session done once its current turn finishes without follow-up
    /// work (`api::SESSION_DONE_AFTER`, agentdone.rs).
    fn set_session_done_after(c, key: String, armed: bool) -> Result<String, String> {
        actions::typed(ask_as_window(c, api::SESSION_DONE_AFTER, &key, actions::params::DoneAfter { armed, ..Default::default() })?)
    }

    /// Sends a prompt to a session that's already going, where it runs (send.rs); `now` sends it
    /// into the turn it's taking at once (Send now). `done_after` arms marking it done once the
    /// turn started by this prompt finishes without follow-up work. Only Codealong's windows call
    /// this (`app_only`), so what it sends is what you typed; the command's message says which
    /// session it's from, as `codealong session send`.
    fn send_to_session(c, key: String, text: String, now: Option<bool>, done_after: Option<bool>) -> Result<api::Sent, String> {
        app_only(c, "Writing to a session as yourself is for Codealong's windows: use `codealong session send` from a terminal or session.")?;
        if let Some(id) = c.peers.bot_for_session(&key) {
            return actions::linked::remote_send(&c.asker(), id, text, now.unwrap_or(false));
        }
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_SEND, &key, actions::params::Send { text, now: now.unwrap_or(false), done_after: done_after.unwrap_or(false), ..Default::default() })?)
    }

    /// Goes on with a session that isn't running where `resume` says (`start::resume`), on
    /// `prompt` when there's one, answering how it went as a send does. `done_after` arms marking
    /// it done once the turn started by this prompt finishes without follow-up work.
    fn resume_session(c, key: String, resume: start::ResumeIn, prompt: Option<String>, done_after: Option<bool>) -> Result<api::Sent, String> {
        actions::typed(ask_as_window(c, api::SESSION_RESUME, &key, actions::params::Resume { resume, prompt: prompt.unwrap_or_default(), done_after: done_after.unwrap_or(false), ..Default::default() })?)
    }

    /// Moves a session to another place (`start::switch_place`): releasing Codealong or closing
    /// its terminal/background job and resuming it at `place`. One that's busy moves once it's
    /// free with `later` (placemove.rs), or with `stop`, now, its turn stopped first.
    fn switch_session_place(c, key: String, place: start::Place, later: Option<bool>, stop: Option<bool>) -> Result<api::Sent, String> {
        let p = actions::params::Place { place, later: later.unwrap_or(false), stop: stop.unwrap_or(false) };
        actions::typed(ask_as_window(c, actions::SWITCH_PLACE, &key, p)?)
    }

    /// Switches a running session to another of its account's models, for that session alone.
    fn switch_session_model(c, key: String, model: String) -> Result<String, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_MODEL, &key, actions::params::Model { model, ..Default::default() })?)
    }

    /// Switches a running session to another of its account's effort levels.
    fn switch_session_effort(c, key: String, effort: String) -> Result<String, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_EFFORT, &key, actions::params::Effort { effort, ..Default::default() })?)
    }

    /// Switches a session Codealong runs to another of the modes its agent offers.
    fn switch_session_mode(c, key: String, mode: String) -> Result<api::ModeSwitched, String> {
        actions::typed(ask_as_window(c, api::SESSION_MODE, &key, actions::params::Mode { mode, ..Default::default() })?)
    }

    /// Turns Codealong's automatic acceptance of tool-call permission requests on or off for a
    /// hosted session (`api::SESSION_ACCEPT_ALL`). Only Codealong's own windows ask it (`app_only`),
    /// as the command may not.
    fn set_session_accept_all(c, key: String, on: bool) -> Result<String, String> {
        app_only(c, actions::ACCEPT_ALL_IS_ITS_USERS)?;
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_ACCEPT_ALL, &key, actions::params::AcceptAll { on, ..Default::default() })?)
    }

    /// What Jev suggests for a todo being written: its project, labels and the todos it waits on
    /// (todojev.rs).
    fn suggest_todo(c, id: Option<String>, title: String, description: String, project: String) -> Result<todojev::Suggested, String> {
        todojev::suggest(&c.engine.board(), id.as_deref(), &title, &description, &project).map_err(words)
    }

    /// "Looks done" was wrong for this todo, until something linked to it moves on.
    fn dismiss_todo_hint(c, id: String) -> Result<(), String> {
        c.engine.dismiss_todo_hint(id);
        Ok(())
    }

    /// Which decision-model providers have an API key, by provider (`decisions::PROVIDERS`), for
    /// Settings. Reads no secret.
    fn decision_keys(c) -> Result<BTreeMap<String, bool>, String> {
        Ok(crate::decisions::PROVIDERS.iter().map(|p| (p.to_string(), crate::decisions::has_key(p))).collect())
    }

    /// Saves a provider's API key in the keychain, or removes it when it's empty.
    fn set_decision_key(c, provider: String, key: String) -> Result<(), String> {
        if key.trim().is_empty() { crate::decisions::delete_key(&provider) } else { crate::decisions::save_key(&provider, &key) }.map_err(words)
    }

    /// One small call to a provider's model, for Settings' Test button.
    fn test_decider(c, provider: String, model: String) -> Result<String, String> {
        crate::decisions::check(&provider, &model).map_err(words)
    }

    /// What Codealong's requests to decision models used each of the last `days` days, by
    /// feature and by model.
    fn jev_usage(c, days: u32) -> Result<ledger::JevReport, String> {
        ledger::jev_report(days).map_err(words)
    }

    /// A PR's description, reviews and changed files.
    fn pr_detail(c, repo: String, number: u64) -> Result<github::PrDetail, String> {
        github::detail(&repo, number).map_err(words)
    }

    /// A picture a PR's description shows from a file in a repo on GitHub (`url`), which a window
    /// couldn't load itself: read as `gh` is signed in, and kept here under the name it answers
    /// (prpictures.rs).
    fn pr_picture(c, url: String) -> Result<String, String> {
        crate::prpictures::keep(&url).map_err(words)
    }

    /// What changed on a PR's branch from commit `from` to `to`, for its Changes tab.
    fn pr_since(c, repo: String, from: String, to: String) -> Result<github::Since, String> {
        github::since(&repo, &from, &to).map_err(words)
    }

    /// A PR the board doesn't list, for a link to it in a conversation: what GitHub says of it,
    /// with the worktrees and sessions here that worked on it.
    fn pr_card(c, repo: String, number: u64) -> Result<model::PrItem, String> {
        c.engine.pr_card(&repo, number).map_err(words)
    }

    /// A commit's page on GitHub, or why it has none yet (git.rs `commit_page`).
    fn commit_page(c, folder: String, repo: String, sha: String) -> Result<String, String> {
        let here = c.engine.board().lanes.iter().any(|l| l.device.is_none() && l.path == folder);
        crate::git::commit_page(here.then(|| std::path::Path::new(&folder)), &repo, &sha, github::has_commit)
    }

    /// Which of a PR's comments ask for a change, by comment id, from the decision model that may
    /// read its project (prasks.rs). Empty while `[decisions] pull_requests` is off, while the
    /// project keeps its text from every model, or with no key for the model.
    fn pr_comment_asks(c, title: String, project: Option<String>, comments: Vec<prasks::CommentIn>) -> Result<HashMap<String, f64>, String> {
        let cfg = config::current().map_err(words)?;
        let Some(decider) = crate::decisions::for_project(&cfg, project.as_deref()).filter(|_| cfg.decisions.pull_requests) else {
            return Ok(Default::default());
        };
        if !crate::decisions::has_key(&decider.models[0].provider) {
            return Ok(Default::default());
        }
        prasks::asks(&decider, &title, &comments).map_err(words)
    }

    /// Reviews a PR as you: approves it, comments on it or asks for changes, with `body` as the
    /// review's text, submitting your draft review of it when you have one (github.rs `review`).
    /// With `agents`, it's the agent's review that's submitted (autoreview.rs `submit_now`).
    fn review_pr(c, repo: String, number: u64, verdict: github::Verdict, body: String, agents: Option<bool>) -> Result<github::Reviewed, String> {
        if agents == Some(true) {
            return autoreview::submit_now(&c.engine, &c.reviews, &format!("{repo}#{number}"), verdict, &body);
        }
        let done = github::review(&repo, number, verdict, &body).map_err(words)?;
        c.engine.approved(&repo, number, verdict, done.commit.clone());
        Ok(done)
    }

    // Posts `text`, your `answers` (by question) to what a PR asks you as the window showed them, as
    // your comment on it (pranswers.rs): your click's alone, as it speaks for you on GitHub.
    fn answer_pr(c, pr: String, answers: std::collections::BTreeMap<String, String>, text: String) -> Result<(), String> {
        app_only(c, "Only your click in Codealong's own window answers a pull request as you.")?;
        let questions: Vec<String> = answers.keys().cloned().collect();
        crate::pranswers::answer(&c.engine, &pr, &questions, &answers, &text).map_err(words)
    }

    // Puts questions a PR asks you away: dismissed, or, with `answers`, answered by a review you gave
    // with them (none in it for words of your own). Yours to do, never an agent's.
    fn settle_pr_questions(c, pr: String, questions: Vec<String>, answers: Option<std::collections::BTreeMap<String, String>>) -> Result<(), String> {
        app_only(c, "Only your click in Codealong's own window puts a pull request's questions away.")?;
        crate::pranswers::put_away(&c.engine, &pr, &questions, answers.as_ref()).map_err(words)
    }

    /// Your review of a PR on GitHub, for its Review tab (github.rs `your_review`).
    fn pr_draft(c, repo: String, number: u64) -> Result<github::YourReview, String> {
        github::your_review(&repo, number).map_err(words)
    }

    /// Gives your draft review of a PR the text `text`.
    fn edit_draft(c, repo: String, number: u64, text: String) -> Result<(), String> {
        github::edit_draft(&repo, number, &text).map_err(words)
    }

    /// Gives a comment of your draft review the text `body`.
    fn edit_draft_comment(c, id: String, body: String) -> Result<(), String> {
        github::edit_draft_comment(&id, &body).map_err(words)
    }

    /// Takes a comment out of your draft review.
    fn drop_draft_comment(c, id: String) -> Result<(), String> {
        github::drop_draft_comment(&id).map_err(words)
    }

    /// What a PR's merge box offers you, as GitHub's has it (prmerge.rs).
    fn merge_box(c, repo: String, number: u64) -> Result<prmerge::MergeBox, String> {
        prmerge::merge_box(&repo, number).map_err(words)
    }

    /// Does what the merge box asked to a PR as you, and returns once GitHub has done it. With
    /// `done` (Merge and done…), the session that key names is marked done once GitHub has merged
    /// the PR, here rather than by the window, which may have closed by then, its helpers as you
    /// chose (`end_helpers`, `keep_helpers`). Only Codealong's own window asks it (`app_only`): an
    /// agent's session or another process here doesn't merge through Codealong, and another device
    /// asks with `api::PR_MERGE`, which needs remote control.
    fn merge_pr(c, repo: String, number: u64, id: String, op: prmerge::Op, done: Option<String>, end_helpers: Option<Vec<String>>, keep_helpers: Option<Vec<String>>) -> Result<MergeDone, String> {
        app_only(c, "A PR's merge box acts only for your click in Codealong's own window.")?;
        let acted = prmerge::act(number, &id, &op).map_err(words)?;
        let shown_at = if acted.merged {
            c.engine.merged(&repo, number)
        } else {
            c.engine.pr_changed();
            None
        };
        let (done, done_error) = match done {
            Some(key) if acted.merged => match actions::run(&c.engine, &c.peers, api::SESSION_DONE, &key, actions::params::Done { stop: true, end_helpers: end_helpers.unwrap_or_default(), keep_helpers: keep_helpers.unwrap_or_default(), ..Default::default() }).and_then(actions::typed) {
                Ok(answer) => (Some(answer), None),
                Err(e) => (None, Some(e)),
            },
            Some(_) => (None, Some(format!("GitHub didn't say #{number} merged, so its session is left as it was."))),
            None => (None, None),
        };
        Ok(MergeDone { note: acted.note, shown_at, done, done_error })
    }

    /// The reviews Codealong's agent wrote of a PR, the latest first (autoreview.rs `written`).
    fn pr_agent_reviews(c, key: String) -> Result<Vec<autoreview::WrittenReview>, String> {
        Ok(autoreview::written(&store::read_or_default(&autoreview::path()), &key))
    }

    /// Hands a PR of yours' latest review to its primary session now (autoreview.rs `send_now`).
    fn send_agent_review(c, key: String) -> Result<(), String> {
        autoreview::send_now(&c.engine, &c.reviews, &key)
    }

    /// Starts a review of a PR now, as Review with… asks (autoreview.rs `review_now`).
    fn review_pr_now(c, key: String, account: Option<String>) -> Result<(), String> {
        autoreview::review_now(&c.engine, &c.reviews, &key, account.as_deref())
    }

    /// Tries a PR's review that didn't get done again (autoreview.rs `again`). Says what it did.
    fn review_pr_again(c, key: String) -> Result<String, String> {
        autoreview::again(&c.engine, &c.reviews, &key)
    }

    /// What a new terminal's shell takes as a command's first word (runcode.rs `commands`).
    fn shell_commands(c) -> Result<Vec<String>, String> {
        Ok(runcode::commands())
    }

    /// Archives or unarchives a session; returns the time of the board that shows it.
    fn archive_session(c, key: String, archived: bool) -> Result<Option<i64>, String> {
        actions::run(&c.engine, &c.peers, api::SESSION_ARCHIVE, &key, actions::params::Archive { archived, ..Default::default() }).map(shown_at)
    }

    /// Names a session where its harness keeps its name, so the harness shows it too.
    fn rename_session(c, key: String, name: String) -> Result<Option<i64>, String> {
        actions::run(&c.engine, &c.peers, api::SESSION_RENAME, &key, actions::params::Rename { name, ..Default::default() }).map(shown_at)
    }

    /// Takes away the replies suggested for a session, on the device it's on.
    fn dismiss_suggestions(c, key: String) -> Result<Option<i64>, String> {
        actions::run(&c.engine, &c.peers, api::SESSION_SUGGEST, &key, actions::params::Suggest::default()).map(shown_at)
    }

    fn get_accounts(c) -> Result<Vec<model::AccountInfo>, String> {
        c.engine.accounts().map_err(words)
    }

    fn save_accounts(c, accounts: Vec<config::AccountCfg>) -> Result<(), String> {
        c.engine.save_accounts(accounts).map_err(words)
    }

    /// Sets or clears `[harnesses.<harness>] effort` in config.toml without rewriting `[[accounts]]`.
    fn set_harness_effort(c, harness: String, effort: Option<String>) -> Result<(), String> {
        config::save_harness_effort_with(&harness, effort.as_deref(), crate::harness::efforts_of).map_err(words)
    }

    /// Saves one account default (mode, model, effort, or start place) into the harness's native
    /// config or Codealong's config.toml and returns the refreshed defaults and path written.
    /// Changing an account's default permission mode is limited to Codealong's own windows
    /// (`app_only`) so an agent or local process cannot persistently disable approvals.
    fn set_account_default(c, account: String, change: model::AccountDefaultChange) -> Result<model::AccountDefaultSaved, String> {
        if matches!(change, model::AccountDefaultChange::Mode(_)) {
            app_only(c, ACCOUNT_MODE_IS_ITS_USERS)?;
        }
        c.engine.set_account_default(&account, change).map_err(words)
    }

    /// The usage bar's chips dragged into another order: the accounts' order in config.toml.
    fn order_accounts(c, accounts: Vec<String>) -> Result<(), String> {
        config::save_account_order(&accounts).map_err(words)
    }

    /// Where a start from the quick panel opened becomes `start` for its accounts in config.toml.
    fn keep_start_place(c, accounts: Vec<String>, place: start::Place) -> Result<(), String> {
        start::keep_place(&accounts, place).map_err(words)
    }

    /// The quick panel's switch for whether a session it starts in the background or in Codealong
    /// is shown in the main window as it starts: `[sessions] show_started` in config.toml.
    fn keep_show_started(c, on: bool) -> Result<(), String> {
        config::save_show_started_with(on, crate::settings::check_config).map_err(words)
    }

    /// What the setup wizard offers (setup.rs).
    fn setup_view(c) -> Result<setup::View, String> {
        setup::view_once_read().map_err(words)
    }

    /// Whether the main window shows the setup wizard by itself: a first run's, until it's
    /// finished or skipped.
    fn setup_needed(c) -> Result<bool, String> {
        Ok(setup::needed())
    }

    /// The setup wizard was finished or skipped: it shows again only from the app menu.
    fn finish_setup(c) -> Result<(), String> {
        c.engine.finish_setup();
        Ok(())
    }

    /// Accounts on this Mac that config.toml doesn't list, for Settings › Accounts.
    fn found_accounts(c) -> Result<Vec<detect::Found>, String> {
        detect::unlisted().map_err(words)
    }

    /// The settings as parsed and config.toml as written, for Settings.
    fn get_config(c) -> Result<crate::settings::ConfigView, String> {
        Ok(crate::settings::view())
    }

    /// Saves every setting from the Settings form, in place in config.toml.
    fn save_config(c, config: config::Config) -> Result<(), String> {
        let current = config::current().map_err(words)?;
        check_settings_change(c, &current, &config)?;
        c.engine.save_config(&config).map_err(words)
    }

    /// Keeps conversations that long, by your click in Settings (retention.rs), or says what that
    /// would delete now.
    fn keep_conversations(c, days: u32, days_for: BTreeMap<String, u32>, ask: retention::KeepAsk) -> Result<retention::KeepAnswer, String> {
        retention::keep(c, days, days_for, ask)
    }

    /// Takes what a repo's team suggests in its `.codealong/config.toml` on `branch`, writing it
    /// into your settings for that repo. A person's to say: it can let agents ask teammates.
    fn take_team_settings(c, repo: String, branch: String) -> Result<(), String> {
        team_caller(c)?;
        c.engine.take_team_settings(&repo, &branch).map_err(words)
    }

    /// What a folder typed in the quick panel's worktree menu is (newfolder.rs).
    fn look_folder(c, typed: String) -> Result<newfolder::Look, String> {
        Ok(newfolder::look(&c.engine, &typed))
    }

    /// Makes a folder typed in the worktree menu, puts it in a project, and answers its worktree
    /// once the board has it (newfolder.rs).
    fn add_folder(c, typed: String, project: Option<String>) -> Result<String, String> {
        let current = config::current().map_err(words)?;
        check_archive_add_folder(c, &current, &typed, project.as_deref())?;
        newfolder::add(&c.engine, &typed, project.as_deref()).map_err(words)
    }

    /// Saves config.toml as typed in Settings, once it parses.
    fn save_config_text(c, text: String) -> Result<(), String> {
        let current = config::current().map_err(words)?;
        check_settings_change(c, &current, &config::from_text(&text).map_err(words)?)?;
        c.engine.save_config_text(&text).map_err(words)
    }

    fn sign_in(c, name: String) -> Result<(), String> {
        c.engine.sign_in(&name).map_err(words)
    }

    /// Answers what the terminal of a start that hasn't made its session waits on with one of the
    /// choices its line showed (starting.rs `answer`): what the screen `asked`, and the choice's
    /// `number` and words (`said`), so a screen that moved on since isn't answered blind. Only
    /// Codealong's own windows answer it (`app_only`): a choice there can trust a folder or its
    /// hooks, which an agent mustn't do for itself.
    fn start_answer(c, at: i64, asked: String, number: u8, said: String) -> Result<(), String> {
        app_only(c, "A start's screen is answered only by your click in Codealong's own window, or in its tab.")?;
        let (pid, lane, _) = started(c, at)?;
        let pid = pid.ok_or("Codealong hasn't found its terminal. Answer it in its tab.")?;
        starting::answer(pid, std::path::Path::new(&lane), &asked, number, &said).map_err(words)?;
        c.engine.start_answered(at);
        Ok(())
    }

    /// Stops a start that hasn't made its session: closes its tab where that was found, and
    /// stops waiting for it (starting.rs `stop`).
    fn start_stop(c, at: i64) -> Result<(), String> {
        let (pid, lane, opens) = started(c, at)?;
        starting::stop(at, pid, std::path::Path::new(&lane), opens.as_deref()).map_err(words)
    }

    /// Turns training off for an account at its provider (training.rs).
    fn stop_training(c, name: String) -> Result<training::Training, String> {
        c.engine.stop_training(&name).map_err(words)
    }

    /// Fixes all fixable privacy settings for an account up to its effective privacy level.
    fn fix_privacy(c, name: String) -> Result<training::Training, String> {
        c.engine.fix_privacy(&name).map_err(words)
    }

    /// Sets `[privacy] level` in config.toml without rewriting unrelated sections.
    fn set_privacy_level(c, level: config::PrivacyLevel) -> Result<(), String> {
        c.engine.set_privacy_level(level).map_err(words)
    }

    /// Brings an account's command line up to date (cliversion.rs), and says how that went.
    fn update_cli(c, name: String) -> Result<String, String> {
        c.engine.update_cli(&name).map_err(words)
    }

    /// Per-target and per-project transcript archive status for Settings and `codealong archive status`.
    fn archive_status(c) -> Result<transcript_archive::ArchiveOverview, String> {
        let cfg = config::current().map_err(words)?;
        let (board, archived) = c.engine.snapshot();
        Ok(transcript_archive::overview(&cfg, &board, Some(&archived)))
    }

    /// Builds a session's scrubbed archive manifest locally without uploading (CLI `archive inspect`).
    fn archive_inspect(c, session: String) -> Result<transcript_archive::InspectReport, String> {
        user_only(c, "Only your user can inspect transcript archive bundles.")?;
        let cfg = config::current().map_err(words)?;
        let (board, archived) = c.engine.snapshot();
        transcript_archive::inspect_session(&cfg, &board, Some(&archived), &session).map_err(words)
    }

    /// Tests connectivity and write permissions for a named transcript archive target.
    fn archive_test(c, target: String) -> Result<String, String> {
        user_only(c, "Only your user can test transcript archive targets.")?;
        let cfg = config::current().map_err(words)?;
        transcript_archive::test_target(&cfg, &target).map_err(words)
    }

    /// Runs an on-demand transcript archive pass (live or dry-run).
    fn archive_run(c, project: Option<String>, session: Option<String>, dry_run: Option<bool>, backfill: Option<bool>, force: Option<bool>) -> Result<transcript_archive::ArchiveRunSummary, String> {
        user_only(c, "Only your user can trigger transcript archiving.")?;
        let opts = transcript_archive::RunOptions {
            project,
            session_key: session,
            dry_run: dry_run.unwrap_or(false),
            ignore_idle: backfill.unwrap_or(false),
            force: force.unwrap_or(false),
        };
        transcript_archive::run_locked(&opts, || {
            let cfg = config::current()?;
            let (board, archived) = c.engine.snapshot();
            Ok((cfg, board, Some(archived)))
        })
        .map_err(words)
    }

    /// Saves S3 access credentials for a transcript archive target into the OS secret store.
    fn archive_set_s3_credentials(c, target: String, access_key_id: String, secret_access_key: String, session_token: Option<String>) -> Result<(), String> {
        user_only(c, "Only your user can store transcript archive credentials.")?;
        let cfg = config::current().map_err(words)?;
        transcript_archive::save_s3_credentials(&cfg, &target, &access_key_id, &secret_access_key, session_token.as_deref()).map_err(words)
    }

    /// Removes stored S3 access credentials for a transcript archive target from the OS secret store.
    fn archive_delete_s3_credentials(c, target: String) -> Result<(), String> {
        user_only(c, "Only your user can remove transcript archive credentials.")?;
        let cfg = config::current().map_err(words)?;
        transcript_archive::delete_s3_credentials(&cfg, &target).map_err(words)
    }

    /// Runs a one-click Chrome setup action for an account from Settings › Accounts.
    fn setup_chrome(c, name: String, kind: model::ChromeSetupKind) -> Result<String, String> {
        c.engine.setup_chrome(&name, kind).map_err(words)
    }

    /// Uses one of an account's limit resets, `credit` when it names one (resets.rs).
    fn use_reset(c, name: String, credit: Option<String>) -> Result<resets::ResetUsed, String> {
        c.engine.use_reset(&name, credit.as_deref()).map_err(words)
    }

    /// Lets one of an account's limit resets expire unused, or with `on` false has Codealong use it
    /// before then after all (expiring.rs).
    fn let_reset_expire(c, name: String, credit: String, on: bool) -> Result<(), String> {
        c.engine.let_reset_expire(&name, &credit, on).map_err(words)
    }

    /// The `codealong` command link and the skill per account, for Settings › Agents.
    fn agents_status(c) -> Result<install::AgentsStatus, String> {
        Ok(install::status())
    }

    /// Links the command and copies the skill for the named accounts, then reports the new state.
    fn install_agents(c, command: bool, accounts: Vec<String>) -> Result<install::AgentsStatus, String> {
        install::install(command, &accounts).map_err(words)
    }

    /// A new account takes what you made yourself in another of the same harness (its
    /// settings, instructions, skills…), as Settings › Accounts adds it
    /// (`Adapter::copy_settings`), before Codealong goes into it.
    fn copy_account_settings(c, from: String, to: String) -> Result<(), String> {
        let cfg = config::current().map_err(words)?;
        let find = |name: &str| cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| format!("No account is called {name}."));
        let (from, to) = (find(&from)?, find(&to)?);
        if from.harness != to.harness {
            return Err(format!("{} and {} aren't accounts of the same agent.", from.name, to.name));
        }
        let adapter = harness::of(to).ok_or_else(|| format!("Codealong doesn't know {}'s agent.", to.name))?;
        adapter.copy_settings(from, to).map_err(words)
    }

    /// Project membership and discussions are for the person in the app. They never use the
    /// ordinary device request table, even on a machine with remote control turned on.
    fn person_identity(c, action: crate::sharing::account::PersonAction) -> Result<crate::sharing::account::PersonStatus, String> {
        team_caller(c)?;
        crate::sharing::account::act(action).map_err(words)
    }

    fn person_vault(c, action: crate::sharing::account::vault::VaultAction) -> Result<crate::sharing::account::vault::VaultReply, String> {
        team_caller(c)?;
        crate::sharing::account::vault::act(action).map_err(words)
    }

    fn team_counts(c) -> Result<BTreeMap<String, usize>, String> {
        team_caller(c)?;
        crate::sharing::network::counts(&c.engine).map_err(words)
    }

    // A caller may check for overlapping work without opening a team room.
    // Keep team_caller on the full index, messages, transcripts and settings.
    fn team_session_index(c) -> Result<Vec<crate::sharing::team::TeamSessionSummary>, String> {
        if matches!(c.caller, Caller::Unverified) { return Err("Couldn't verify caller process.".into()); }
        crate::sharing::network::sessions(&c.engine, None).map(crate::sharing::team::summaries).map_err(words)
    }

    // No caller-supplied post, resource handles or change to publication. An agent can
    // only point a teammate at an existing session under the publisher’s explicit grant.
    fn team_session_link(c, key: String, to: String, send: Option<String>) -> Result<crate::sharing::network::links::SessionLink, String> {
        let caller = caller_session(c)?;
        crate::sharing::network::links::request(&c.engine, caller.as_deref(), &key, &to, send.as_deref()).map_err(words)
    }

    // An agent's question to a teammate about a PR, in its own words or as a `card` of several with
    // answers to pick, where its user lets agents ask (sharing/network/requests.rs).
    fn team_ask(c, pr: String, to: String, text: String, card: Option<serde_json::Value>) -> Result<crate::sharing::network::requests::Asked, String> {
        use crate::sharing::network::{cards, requests};
        let caller = caller_session(c)?;
        let what = match &card {
            Some(v) => requests::What::Card(cards::from_json(v).map_err(words)?),
            None => requests::What::Words(text),
        };
        requests::ask(&c.engine, caller.as_deref(), &pr, &to, what).map_err(words)
    }

    // Puts away what teammates' agents asked you: yours to do, never an agent's.
    fn team_asks_done(c, ids: Vec<String>) -> Result<(), String> {
        team_caller(c)?;
        crate::sharing::network::requests::done(&c.engine, ids).map_err(words)
    }

    // Your bot's draft of a reply to one of them, kept for you to post: `botasks::answering` has
    // which session may.
    fn team_ask_draft(c, ask: String, text: String, note: String, session: Option<String>) -> Result<crate::sharing::network::drafts::Drafted, String> {
        crate::sharing::network::drafts::draft(&c.engine, caller_session(c)?.as_deref(), session.as_deref(), &ask, &text, &note).map_err(words)
    }

    // Posts such a reply on the PR as you, in the words the window showed: your click's alone, as
    // it speaks for you on GitHub.
    fn team_ask_reply(c, id: String, pr: String, text: String) -> Result<(), String> {
        app_only(c, "Only your click in Codealong's own window posts a reply as you.")?;
        crate::sharing::network::drafts::reply(&c.engine, &id, &pr, &text).map_err(words)
    }

    // A bot's session answering what a teammate asked it: `botasks::answering` has which may.
    fn team_bot_reply(c, ask: String, text: String, session: Option<String>) -> Result<crate::sharing::network::botasks::Answered, String> {
        crate::sharing::network::botasks::reply(&c.engine, caller_session(c)?.as_deref(), session.as_deref(), &ask, &text).map_err(words)
    }

    /// Your teams and the bots they share (sharing/teambots.rs): who has a copy, and what they all know.
    fn team_bots(c) -> Result<crate::sharing::teambots::TeamBots, String> {
        team_caller(c).and_then(|_| crate::sharing::network::copies::list(&c.engine).map_err(words))
    }

    /// A change to them, yours to make but what a copy's own session adds to their memory.
    fn team_bot_op(c, op: crate::sharing::network::copies::Op) -> Result<Option<crate::bots::Bot>, String> {
        if !op.by_a_copy() { team_caller(c)?; }
        crate::sharing::network::copies::apply(&c.engine, op, caller_session(c)?.as_deref()).map_err(words)
    }

    /// Teammates' shared work beside yours (sharing/teamlanes.rs): each person, and their shared
    /// worktrees as lanes, for one project or every one.
    fn team_lanes(c, project: Option<String>) -> Result<crate::sharing::teamlanes::TeamLanes, String> {
        team_caller(c)?;
        let feeds = crate::sharing::network::sessions(&c.engine, project.as_deref()).map_err(words)?;
        Ok(crate::sharing::teamlanes::lanes(&feeds))
    }

    /// The teammate's session an agent names by its id in `sessions team` (`teammate:…`), as a bot
    /// does in what it says to you, for the window to show and to message its person about.
    fn team_named(c, id: String) -> Result<Option<crate::sharing::teamlanes::ToldTeammate>, String> {
        team_caller(c)?;
        let feeds = crate::sharing::network::sessions(&c.engine, None).map_err(words)?;
        Ok(crate::sharing::teamlanes::named(&feeds, &id))
    }

    fn team_view(c, project: String, room: Option<String>, presence: Option<codealong_peer::sharing::TeamPresence>) -> Result<Option<crate::sharing::team::TeamView>, String> {
        team_caller(c)?;
        crate::sharing::network::view(&c.engine, &project, room.as_deref(), presence).map_err(words)
    }

    fn team_change(c, project: String, room: Option<String>, change: crate::sharing::team::TeamChange) -> Result<Option<String>, String> {
        team_caller(c)?;
        crate::sharing::network::change(&c.engine, &project, room, change).map_err(words)
    }

    fn team_preview(c, project: String, options: crate::sharing::PublishOptions) -> Result<crate::sharing::network::SharePreview, String> {
        team_caller(c)?;
        crate::sharing::network::preview(&c.engine, &project, options).map_err(words)
    }

    /// Your other devices as Settings › Devices and the views show them (peers.rs).
    fn devices(c) -> Result<peers::DevicesView, String> {
        Ok(c.peers.view())
    }

    /// Gives a linked device a color; none goes back to the one its key picks.
    fn set_device_color(c, key: String, color: Option<String>) -> Result<(), String> {
        c.peers.set_color(&key, color)
    }

    /// Asks one of your devices on your tailnet to link; returns the code both show, or none when
    /// that linked them, since it still had this device.
    fn link_device(c, key: String) -> Result<Option<String>, String> {
        c.peers.link(&key)
    }

    /// Your answer to a device asking to link. Only you say yes, in Codealong or with `codealong
    /// devices answer` in your own terminal (`user_only`): a linked device can act on your sessions.
    /// Anyone may say no.
    fn answer_link(c, key: String, accept: bool) -> Result<(), String> {
        if accept {
            user_only(c, "Only your user links a device: in Codealong, or with `codealong devices answer` in their own terminal.")?;
        }
        c.peers.answer_link(&key, accept)
    }

    fn unlink_device(c, key: String) -> Result<(), String> {
        c.peers.unlink(&key)
    }

    /// A link code for a device that isn't on your tailnet.
    fn device_link_code(c) -> Result<String, String> {
        c.peers.link_code()
    }

    /// Links with the device that made this link code; returns its name.
    fn link_with_code(c, code: String) -> Result<String, String> {
        c.peers.link_with_code(&code)
    }

    /// What was said in sessions on your other devices, searched on each of them.
    fn search_devices(c, words: Vec<String>) -> Result<Vec<peers::DeviceFound>, String> {
        let words = search::tidy(&words);
        Ok(if words.is_empty() { Vec::new() } else { c.peers.search(&words) })
    }

    /// Where each account can start a session, for the new-session sheet.
    fn start_options(c) -> Result<start::StartOptions, String> {
        actions::typed(actions::run_on(&c.engine, &c.peers, api::START_OPTIONS, None, serde_json::json!({}))?)
    }

    /// Starts signing one of another device's accounts in, there, for you here: what to do in
    /// your browser comes back (signinrun.rs).
    fn device_sign_in(c, device: String, account: String) -> Result<api::SignInRun, String> {
        actions::typed(ask_device_as_window(c, api::ACCOUNT_SIGN_IN, &device, actions::params::AccountSignIn { account })?)
    }

    /// Hands a sign-in running on another device the code its page gave you.
    fn device_sign_in_code(c, device: String, id: String, code: String) -> Result<api::SignInRun, String> {
        actions::typed(ask_device_as_window(c, api::ACCOUNT_SIGN_IN_CODE, &device, actions::params::SignInStep { id, code })?)
    }

    /// Where a sign-in running on another device stands.
    fn device_sign_in_state(c, device: String, id: String) -> Result<api::SignInRun, String> {
        actions::typed(ask_device_as_window(c, api::ACCOUNT_SIGN_IN_STATE, &device, actions::params::SignInStep { id, code: String::new() })?)
    }

    /// Stops a sign-in running on another device.
    fn device_sign_in_cancel(c, device: String, id: String) -> Result<(), String> {
        ask_device_as_window(c, api::ACCOUNT_SIGN_IN_CANCEL, &device, actions::params::SignInStep { id, code: String::new() }).map(|_| ())
    }

    /// Where each account on another device can start a session, asked of that device.
    fn device_start_options(c, device: String) -> Result<start::StartOptions, String> {
        let mut options = actions::typed(actions::run_on(&c.engine, &c.peers, api::START_OPTIONS, Some(&device), serde_json::json!({}))?)?;
        start::ask_picks(&mut options, |asked| actions::run_on(&c.engine, &c.peers, api::START_PICK, Some(&device), asked.clone()).and_then(actions::typed).ok());
        Ok(options)
    }

    /// Starts a session in a worktree: in the terminal, in the Claude or Codex app, in the
    /// background or in Codealong. A start from todos links each of them to the session. The app
    /// brings what it started in forward (lib.rs `start_session`).
    fn start_session(c, spec: start::StartSpec) -> Result<start::Started, String> {
        let lane = spec.lane_id.clone();
        actions::typed(actions::run(&c.engine, &c.peers, api::START, &lane, actions::params::Start { spec })?)
    }

    /// A start from the quick panel, kept for how your past starts weigh a new one (starts.rs).
    /// When `spec.from` names a local or linked bot (`bot:<id>` or `@<device>:bot:<id>`) with
    /// `spec.helper && spec.report`, starts a reporting helper under that bot instead of a standalone
    /// session and queues a non-waking notice on the bot. With `allow_boundary = true`, lets a local
    /// bot read the newly started helper across its boundary (`letout.rs`).
    fn start_from_quick(c, spec: start::StartSpec, allow_boundary: Option<bool>) -> Result<start::Started, String> {
        bots::start_from_quick(c, spec, allow_boundary)
    }

    /// Moves or hands off a session to another account (`handoff::execute`), or, with `lane`, to
    /// that worktree (`start::move_to_folder`).
    fn move_session(
        c,
        key: String,
        account: Option<String>,
        lane: Option<String>,
        model: Option<String>,
        effort: Option<String>,
        place: Option<start::Place>,
        prompt: Option<String>,
        keep: Option<bool>,
    ) -> Result<start::Started, String> {
        let got = ask_as_window(
            c,
            actions::MOVE,
            &key,
            actions::params::Move {
                account: account.unwrap_or_default(),
                lane: lane.unwrap_or_default(),
                model,
                effort,
                place,
                prompt: prompt.unwrap_or_default(),
                keep: keep.unwrap_or(false),
            },
        )?;
        serde_json::from_value(got).map_err(|e| e.to_string())
    }

    /// Runs a command you ran for a session in Codealong's terminal (reusing the session's idle
    /// runner unless `fresh`) or a new tab of your terminal in `folder`, and has the session told
    /// what it printed once it ends (actions.rs `run_command`).
    fn run_command(c, key: String, folder: String, text: String, block: bool, fresh: Option<bool>) -> Result<String, String> {
        let said = ask_as_window(c, api::SESSION_RUN, &key, actions::params::RunCommand { text, folder, block, fresh: fresh.unwrap_or(false), ..Default::default() })?;
        Ok(said.as_str().unwrap_or_default().to_string())
    }

    /// Opens a copy in Codealong. A prompt goes with it only when there's no history yet.
    fn fork_conversation(c, key: String, point: api::ForkPoint, prompt: Option<String>) -> Result<start::Started, String> {
        let params = actions::params::Fork { point: Some(point), prompt: prompt.unwrap_or_default(), ..Default::default() };
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_FORK, &key, params)?)
    }

    /// Forks a session: into a new terminal in its folder, or, `background`, into a copy that
    /// goes on without a window, on `prompt` when there's one. With `from`, a prompt's cursor, the
    /// copy goes up to just before that prompt and starts on `prompt` in its place. With `side`,
    /// the id of one of its side conversations, the copy is told what was said there first.
    fn fork_session(c, key: String, background: Option<bool>, prompt: Option<String>, from: Option<u64>, side: Option<String>) -> Result<start::Started, String> {
        let got = if let Some(cursor) = from {
            actions::run(&c.engine, &c.peers, api::SESSION_EDIT, &key, actions::params::Edit { cursor, prompt: prompt.unwrap_or_default(), ..Default::default() })?
        } else if background == Some(true) {
            actions::run(&c.engine, &c.peers, api::SESSION_FORK, &key, actions::params::Fork { prompt: prompt.unwrap_or_default(), side, ..Default::default() })?
        } else {
            actions::run(&c.engine, &c.peers, actions::FORK_TERMINAL, &key, serde_json::json!({}))?
        };
        serde_json::from_value(got).map_err(|e| e.to_string())
    }

    /// Asks something about a session on the side (side.rs). Returns the side conversation with
    /// the question in it; the answer comes as `side` events. With `now`, steers into or
    /// interrupts the active turn instead of queueing behind it.
    fn side_ask(c, key: String, text: String, from: Option<String>, seen: Option<bool>, now: Option<bool>) -> Result<api::Side, String> {
        actions::typed(ask_as_window(c, api::SIDE_ASK, &key, actions::params::Side { text, from, seen: seen.unwrap_or(false), now: now.unwrap_or(false), ..Default::default() })?)
    }

    /// Stops a session's running side conversation turn, returning any drained queued questions.
    fn side_stop(c, key: String, from: Option<String>) -> Result<Vec<String>, String> {
        actions::typed(ask_as_window(c, api::SIDE_STOP, &key, actions::params::SideStop { from, ..Default::default() })?)
    }

    /// Removes one queued question (`id`) from a session's side conversation, returning its text.
    fn side_unqueue(c, key: String, id: String) -> Result<String, String> {
        actions::typed(ask_as_window(c, api::SIDE_UNQUEUE, &key, actions::params::SideTurnAct { id, ..Default::default() })?)
    }

    /// Sends one queued question (`id`) immediately in a session's running side conversation.
    fn side_steer(c, key: String, id: String) -> Result<api::Side, String> {
        actions::typed(ask_as_window(c, api::SIDE_STEER, &key, actions::params::SideTurnAct { id, ..Default::default() })?)
    }

    /// A session's side conversation, for a window that starts showing the session.
    fn side_get(c, key: String) -> Result<Option<api::Side>, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SIDE_GET, &key, actions::params::Session::default())?)
    }

    /// The side conversations kept for a session, the latest first.
    fn side_past(c, key: String) -> Result<Vec<api::SideKept>, String> {
        actions::typed(actions::run(&c.engine, &c.peers, api::SIDE_PAST, &key, actions::params::Session::default())?)
    }

    /// Forgets one of a session's kept side conversations, on its device.
    fn side_forget(c, key: String, id: String) -> Result<(), String> {
        ask_as_window(c, api::SIDE_FORGET, &key, actions::params::SideForget { id, ..Default::default() }).map(|_| ())
    }

    /// The terminals of Codealong's own under a session: this Mac's as the board lists them, or
    /// another Mac's as it does, by their ids here (remote_terminals.rs).
    fn session_terminals(c, key: String) -> Result<Vec<terminals::Glance>, String> {
        terminal::list(c, key)
    }

    /// Opens a terminal of Codealong's own (terminals.rs) in `folder` (or its parent folder when
    /// `folder` names a file): a shell, or `command` run in one. For a session when `key` is
    /// non-empty, or standalone (`""`, shown in a window of its own). `size` and `theme` are the
    /// window's, which it measured. For a session on another Mac, a shell there in the folder it
    /// works in, in that Mac's colors.
    fn terminal_open(c, key: String, folder: String, command: Option<String>, size: Option<terminals::Size>, theme: Option<terminals::Theme>) -> Result<terminals::Glance, String> {
        terminal::open(c, key, folder, command, size, theme)
    }

    /// A window shows a terminal (`on`), and is sent its frames while it says so again every few
    /// seconds; or stops showing it.
    /// Each of these is for a terminal here, or one on another Mac by its id here
    /// (remote_terminals.rs), which that Mac is asked for.
    fn terminal_watch(c, id: String, on: bool, window_label: Option<String>) -> Result<(), String> {
        terminal::watch(c, id, on, window_label)
    }

    /// What a window typed or did with the mouse in a terminal, in order.
    fn terminal_input(c, id: String, inputs: Vec<terminals::Input>) -> Result<(), String> {
        terminal::input(c, id, inputs)
    }

    /// Pastes into a terminal. False when the text could run commands as it's pasted (a line
    /// break where the program doesn't bracket pastes) and `force` wasn't given.
    fn terminal_paste(c, id: String, text: String, force: bool) -> Result<bool, String> {
        terminal::paste(c, id, text, force)
    }

    fn terminal_resize(c, id: String, size: terminals::Size) -> Result<(), String> {
        terminal::resize(c, id, size)
    }

    /// A window's colors, for a terminal it shows. Another Mac's terminal keeps its own windows'.
    fn terminal_theme(c, id: String, theme: terminals::Theme) -> Result<(), String> {
        terminal::theme(c, id, theme)
    }

    /// The text selected in a terminal.
    fn terminal_copy(c, id: String) -> Result<Option<String>, String> {
        terminal::copy(c, id)
    }

    /// Everything a terminal holds as text, scrollback included.
    fn terminal_text(c, id: String) -> Result<String, String> {
        terminal::text(c, id)
    }

    /// Closes a terminal, hanging up on what runs in it.
    fn terminal_close(c, id: String) -> Result<(), String> {
        terminal::close(c, id)
    }

    /// Closes a session's side conversation (side.rs `close`); what was said is kept to read.
    fn side_close(c, key: String) -> Result<(), String> {
        ask_as_window(c, api::SIDE_CLOSE, &key, serde_json::json!({})).map(|_| ())
    }

    /// Asks about a PR (`key`) in a conversation of its own on `account` (side.rs `ask_pr`).
    fn pr_side_ask(c, key: String, account: String, model: Option<String>, effort: Option<String>, text: String, from: Option<String>) -> Result<side::Side, String> {
        windows_own(c, api::SIDE_ASK, &Value::Null)?;
        let on = side::RunsOn { model: model.as_deref(), effort: effort.as_deref() };
        side::ask_pr(&c.engine.board(), &*config::current().map_err(words)?, &key, &account, on, &text, from.as_deref()).map_err(words)
    }

    /// Closes a PR's conversation; what was said is kept to read.
    fn pr_side_close(c, key: String) -> Result<(), String> {
        windows_own(c, api::SIDE_CLOSE, &Value::Null)?;
        side::close(&key);
        Ok(())
    }

    /// A project's boards, its own first, without their canvases (boards.rs).
    fn boards_list(c, project: String) -> Result<Vec<boards::BoardDoc>, String> {
        boards::list(&project).map_err(words)
    }

    /// A change to a board. Every window reads its project's boards again (useBoards.ts), but the
    /// one that made it (`window_label`), which has it.
    fn board_op(c, op: boards::BoardOp, window_label: Option<String>) -> Result<boards::Applied, String> {
        let applied = boards::apply(op, util::now_ms()).map_err(words)?;
        boards::changed(&applied, window_label.as_deref());
        Ok(applied)
    }

    /// A project's dashboards as the sidebar lists them, its own first (dashboards/).
    fn dashboards_list(c, project: String) -> Result<Vec<dashboards::Listed>, String> {
        let now = util::now_ms();
        let mut list = dashboards::list(&project, now);
        // Teammates' are for a person to read: an agent is told only which of these a team has.
        crate::sharing::network::dashboards::list(&project, &mut list, team_caller(c).is_ok(), now);
        list.extend(c.peers.remote_dashboard_list(&project, now));
        Ok(list)
    }

    /// One dashboard, whole.
    fn dashboard_get(c, id: String) -> Result<dashboards::Dashboard, String> {
        if crate::sharing::network::dashboards::is_copy(&id) { return team_caller(c).and_then(|_| crate::sharing::network::dashboards::get(&id).map_err(words)); }
        if id.starts_with('@') {
            return c.peers.remote_dashboard(&id).ok_or_else(|| "This dashboard is no longer shared.".into());
        }
        dashboards::get(&id).map_err(words)
    }

    /// A change to a dashboard. Every window of its project reads it again (useDashboards.ts),
    /// but the one that made it (`window_label`), which has it.
    fn dashboard_op(c, op: dashboards::Op, window_label: Option<String>) -> Result<dashboards::Applied, String> {
        let mut applied = dashboards::apply(op, util::now_ms()).map_err(words)?;
        crate::sharing::network::dashboards::settle(&mut applied);
        c.peers.dashboard_changed();
        dashboards::changed(&applied, window_label.as_deref());
        Ok(applied)
    }

    /// Who on its project's team would have a dashboard, and what of it: what you're shown before
    /// you share it (`team_change`, `TeamChange::Dashboard`).
    fn dashboard_sharing(c, id: String) -> Result<crate::sharing::network::dashboards::Sharing, String> {
        team_caller(c).and_then(|_| crate::sharing::network::dashboards::sharing(&c.engine, &id).map_err(words))
    }

    /// A custom section's page as its writer gave it, for the app's `codealong-dash://` scheme.
    fn dashboard_template(c, id: String, section: String) -> Result<String, String> {
        dashboards::template(&id, &section).map_err(words)
    }

    /// A board's canvas as a window last saved it, or null.
    fn canvas_load(c, board: String) -> Result<Value, String> {
        boards::canvas(&board).map_err(words)
    }

    /// Saves a board's canvas. Another window showing the board reads it again (useCanvas.ts).
    fn canvas_save(c, board: String, doc: Value, window_label: Option<String>) -> Result<(), String> {
        boards::save_canvas(&board, doc).map_err(words)?;
        views::emit("canvas-saved", &serde_json::json!({ "board": board, "from": window_label }));
        Ok(())
    }

    /// Has a session listen (listen.rs) to what `ask` names, or with `on` false ends its
    /// listening: the listening as it is now.
    fn listen(c, key: String, on: bool, ask: Option<crate::listen::Ask>) -> Result<crate::listen::Listening, String> {
        actions::typed(ask_as_window(c, actions::LISTEN, &key, actions::params::Listen { on, ask: ask.unwrap_or_default(), ..Default::default() })?)
    }

    /// Where a session's listening stands (listen.rs `tail`): the listening, what its session
    /// hasn't been told yet and its notes, for a window that starts showing it. Nothing for a
    /// session that never listened.
    fn listening(c, key: String) -> Result<Option<crate::listen::Tail>, String> {
        // A session on another Mac that hears with this one's ear: as that Mac has it (farear.rs).
        if crate::peerfeed::split_remote(&key).is_some() {
            let tail: Option<crate::listen::Tail> = actions::typed(actions::run(&c.engine, &c.peers, codealong_peer::api::LISTENING_TAIL, &key, Value::Null)?)?;
            return Ok(tail.map(|mut t| {
                t.listening.session = key.clone();
                t
            }));
        }
        Ok(crate::listen::tail(&key))
    }

    /// What this Mac can hear with (ear.rs `status`), and the apps that record or play now, for
    /// the window that sets a listening up. Nothing here asks the person for anything.
    fn hearing(c) -> Result<crate::listen::HearingStatus, String> {
        actions::typed(actions::run(&c.engine, &c.peers, actions::HEARING, "", Value::Null)?)
    }

    /// Takes the meeting on offer (meetings.rs), by its id, with a session that listens as
    /// `role`, or with `take` false passes on it. It answers once the session is hearing.
    fn meeting(c, id: String, take: bool, role: Option<crate::listen::Role>) -> Result<Option<crate::listen::Listening>, String> {
        actions::typed(ask_as_window(c, actions::MEETING, "", actions::params::Meeting { id, take, role: role.unwrap_or_default() })?)
    }

    /// Listen now (meetings.rs `now`): Codealong hears a meeting from this moment, with a session
    /// started for it in `lane` (a chat of its own when that's empty). `meeting` is the one in
    /// your calendar it is, when it's one; `ask` what to hear and make of it. It answers once the
    /// session has the listening.
    fn listen_now(c, meeting: Option<String>, lane: Option<String>, ask: Option<crate::listen::Ask>) -> Result<crate::listen::Listening, String> {
        actions::typed(ask_as_window(c, actions::LISTEN_NOW, "", actions::params::ListenNow { meeting, lane: lane.unwrap_or_default(), ask: ask.unwrap_or_default() })?)
    }

    /// Who a call to `with`, a session's key or a bot's stand-in, here or on another of your Macs,
    /// would be with (call.rs `plan`).
    fn call_plan(c, with: String) -> Result<crate::call::Plan, String> {
        yours_to_call(c)?;
        actions::typed(actions::run(&c.engine, &c.peers, codealong_peer::api::CALL_PLAN, &with, Value::Null)?)
    }

    /// Calls `with` from the window whose WebRTC `offer` it is: its voice's answer (call.rs `start`).
    fn call_start(c, with: String, offer: String) -> Result<crate::call::Answered, String> {
        yours_to_call(c)?;
        let ask = actions::params::CallStart { key: with.clone(), offer };
        actions::typed(actions::run(&c.engine, &c.peers, codealong_peer::api::CALL_START, &with, ask)?)
    }

    /// A call's window says it's still there, every few seconds: whether the call is still on.
    fn call_alive(c, id: String) -> Result<bool, String> {
        yours_to_call(c).map(|_| crate::call::alive(&id))
    }

    /// On a talk with the queue: stops something it's about to do or has it done now, by the act's id, or
    /// goes to a row, by its key (call/queue.rs).
    fn call_queue(c, ask: actions::params::CallQueue) -> Result<(), String> {
        yours_to_call(c)?;
        crate::call::queue::asked_of(&c.engine, &ask).map_err(words)
    }

    /// Hangs up.
    fn call_end(c, id: String) -> Result<(), String> {
        yours_to_call(c).map(|_| crate::call::hang_up(&id))
    }

    /// Your meetings, the latest first (meetings.rs `yours`): the folders that say which meeting
    /// they are, the ones taken and the ones a session was asked to listen to.
    fn meetings_kept(c) -> Result<Vec<crate::meetings::Kept>, String> {
        let cfg = config::current().map_err(words)?;
        Ok(crate::meetings::yours(&cfg))
    }

    /// The meetings in the day ahead (meetings.rs `ahead`), the first to start first, with whether
    /// each can be taken now: none while meetings aren't offered.
    fn meetings_ahead(c) -> Result<Vec<crate::meetings::Ahead>, String> {
        let cfg = config::current().map_err(words)?;
        Ok(crate::meetings::ahead(&cfg))
    }

    /// A kept meeting's notes and transcript (meetings.rs `files`), by its folder.
    fn meeting_files(c, folder: String) -> Result<crate::meetings::Files, String> {
        let cfg = config::current().map_err(words)?;
        crate::meetings::files(&crate::meetings::roots(&cfg), &folder).map_err(words)
    }

    /// Has macOS ask whether Codealong may read your calendar, when it hasn't yet, and says where
    /// the calendar stands (meetings.rs `Status`). It waits on your answer.
    fn calendar_access(c) -> Result<crate::meetings::Status, String> {
        actions::typed(ask_as_window(c, actions::CALENDAR, "", Value::Null)?)
    }

    /// The session to talk to as your orchestrator (board.rs `orchestrator`): its key and title,
    /// or nothing when none runs.
    fn orchestrator(c) -> Result<Option<(String, String)>, String> {
        Ok(c.engine.read(|b| crate::board::orchestrator(&b.lanes).map(|s| (s.key.clone(), s.title.clone()))))
    }

    /// The schedules the harnesses keep themselves (schedules/harnesses.rs), for the Schedules view.
    fn harness_schedules(c) -> Result<Vec<schedules::harnesses::Kept>, String> {
        let cfg = config::current().map_err(words)?;
        Ok(schedules::harnesses::list(&cfg, &c.engine.board(), util::now_ms()))
    }

    /// Preview or request a change of home from the owning machine.
    fn bot_home(c, choice: crate::bots::home::Choice) -> Result<crate::bots::home::Plan, String> {
        user_only(c, "Only you can move a bot, in Bot settings or your own terminal.")?;
        crate::bots::home::request(&c.engine, &c.peers, choice).map_err(words)
    }

    fn bot_move_status(c, bot: String) -> Result<Option<crate::bots::home::PendingMove>, String> {
        user_only(c, "Check a move in Bot settings.")?;
        crate::bots::home::pending(&c.peers, &bot).map_err(words)
    }

    fn cancel_bot_move(c, bot: String, ticket: Option<String>) -> Result<String, String> {
        user_only(c, "Only you can cancel a bot move, in Bot settings or your own terminal.")?;
        crate::bots::home::cancel(&config::support_dir(), &bot, ticket.as_deref()).map_err(words)
    }

    /// A linked bot's wake schedules, after applying an optional edit at home.
    fn bot_schedules(c, bot: String, save: Option<schedules::Schedule>) -> Result<Vec<schedules::Schedule>, String> {
        user_only(c, "Open linked schedules in the bot’s window.")?;
        crate::bots::home::remote_schedules(&c.peers, &bot, save).map_err(words)
    }

    /// A linked bot's settings, read from its home machine after applying an optional edit there
    /// (bots/home.rs `edit_bot` says what may change from here).
    fn bot_settings(c, bot: String, save: Option<crate::bots::Bot>) -> Result<crate::bots::Bot, String> {
        app_only(c, "Change a linked bot in its Bot settings.")?;
        crate::bots::home::remote_settings(&c.peers, &bot, save).map_err(words)
    }

    /// A linked bot's notes, read from its home machine. A bot's here are a file the app reads.
    fn bot_notes(c, bot: String) -> Result<crate::bots::home::Notes, String> {
        app_only(c, "Read a linked bot's notes in its Bot settings.")?;
        crate::bots::home::remote_notes(&c.peers, &bot).map_err(words)
    }

    /// A change to the schedules (schedules/mod.rs `Op`): what it came to. One an agent's session
    /// makes is its own, whichever way it asks: a shell command it gives a schedule waits for you
    /// (schedules/asks.rs), and only Codealong's windows allow it. `by` is the session the command
    /// found it runs in, for one the board doesn't show yet.
    fn schedule_op(c, op: schedules::Op, by: Option<String>) -> Result<schedules::OpResult, String> {
        let by = caller_session(c)?.or(by);
        if let schedules::Op::Answer { ask, allow } = &op {
            app_only(c, "A schedule's commands are allowed or denied in Codealong's windows.")?;
            return schedules::asks::answer_in_panel(&c.engine, ask, *allow).map(schedules::OpResult::Schedule);
        }
        let cfg = config::current().map_err(words)?;
        let board = c.engine.board();
        schedules::apply_op(op, by.as_deref(), Some(&board), &cfg, util::now_ms(), &schedules::rule::Local).map_err(words)
    }

    /// The emoji Bot settings offers a bot as it's named, likeliest first, those your other bots
    /// wear last (emblems.rs `suggest_for_bot`).
    fn bot_emoji(c, bot: crate::bots::Bot) -> Result<Vec<String>, String> {
        let cfg = config::current().map_err(words)?;
        let board = c.engine.board();
        let taken: Vec<String> = board.bots.iter().filter(|b| b.bot.id != bot.id).map(|b| b.bot.emoji.clone()).filter(|e| !e.is_empty()).collect();
        crate::emblems::suggest_for_bot(&cfg, &board, &bot, &taken).map_err(words)
    }

    /// What a new bot that keeps watch over a project (or over All projects, with none) is made
    /// as, for Bot settings to fill in as it's picked: an orchestrator's name, face, standing prompt
    /// and how it goes on (orchestrate.rs `bot`), letting it do nothing more than read, tag and
    /// suggest until it's let.
    fn bot_template(c, project: Option<String>) -> Result<crate::bots::Bot, String> {
        let cfg = config::current().map_err(words)?;
        let scope = crate::schedules::orchestrate::Orchestrates::of(crate::schedules::orchestrate::spelled(&cfg, project.as_deref()).as_deref());
        let bots = crate::bots::load().map_err(words)?;
        Ok(crate::schedules::orchestrate::bot(&scope, "", None, crate::bots::May::default(), &bots))
    }

    /// A session asks for a new project icon. Only the supplied description goes to the
    /// drawing account, picked inside the session's boundary where it has one. The caller installs
    /// the result if the old icon is still current.
    fn draw_project_icon(c, words: String) -> Result<String, String> {
        let (cfg, key, now) = (config::current().map_err(util::words)?, caller_session(c)?, util::now_ms());
        let account = crate::boundary::drawing_account_for_session_with(&cfg, key.as_deref(), |a| harness::of(a).is_some_and(|h| h.draws()), |a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies())?;
        let prompt = crate::emblems::project_prompt(&words)?;
        crate::emblems::draw_by_hand(account, &prompt, crate::emblems::PICTURE_PX).map(|(picture, _)| picture).map_err(util::words)
    }

    /// Draws a bot's face now, as Bot settings asks (Picture, Draw) and `bot edit --draw`: what an
    /// account allowed to draw for the bot's boundary makes of its name and standing prompt, and of
    /// what you ask for (`ask`), else of the words it was drawn as last (`Bot::drawn_as`). The
    /// picture's to pick, and is its face once the bot is saved with it (`bot_op`'s `face`). Takes
    /// as long as the drawing does, one drawn by hand at a time (`emblems::draw_by_hand`).
    fn draw_bot_face(c, bot: crate::bots::Bot, ask: Option<String>) -> Result<crate::emblems::DrawnFace, String> {
        let (cfg, now) = (config::current().map_err(words)?, util::now_ms());
        let account = crate::harness::drawing_account_for_target(&cfg, &bot.account, |a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies())
            .cloned()
            .ok_or_else(|| if crate::harness::drawing_account(&cfg).is_none() { "No account can draw: add a Codex or Antigravity account in Settings › Accounts." } else { "No qualifying drawing account is allowed inside this bot's boundary." })?;
        let board = c.engine.board();
        // Apart from the other bots' pictures.
        let taken: Vec<String> = board.bots.iter().filter(|i| i.bot.id != bot.id).filter_map(|i| i.face.as_ref().filter(|f| f.picture.is_some()).map(|f| f.name.clone())).collect();
        let prompt = crate::emblems::bot_face_prompt(&bot, &taken, &cfg.emblems.prompt, ask.as_deref());
        let (picture, name) = crate::emblems::draw_by_hand(&account, &prompt, crate::emblems::FACE_PX).map_err(words)?;
        Ok(crate::emblems::DrawnFace { picture, name, asked: crate::emblems::bot_face_words(&bot, ask.as_deref()) })
    }

    /// Works out a new bot from what you say it should take care of (bots/draft.rs), for New bot's
    /// page to fill in: nothing is made of it. Takes as long as an account takes to write it, some
    /// seconds, and a turn of its usage, so only your windows ask.
    fn draft_bot(c, ask: crate::bots::draft::Ask) -> Result<crate::bots::draft::Draft, String> {
        app_only(c, "A bot is worked out from your words in Codealong's New bot. `codealong bot add` makes one.")?;
        let cfg = config::current().map_err(words)?;
        crate::bots::draft::draft(&cfg, &c.engine.board(), &ask).map_err(words)
    }

    /// A change to the bots (bots/mod.rs `Op`): what it came to. A bot saved with a picture drawn
    /// in its settings (`face`), or given it by `bot edit --picture` or `--draw`, wears it, and
    /// keeps the words it was drawn as: it's kept as its face before the bot is saved, a new bot
    /// given its id first, so the bots read back never ask for another to be drawn.
    fn bot_op(c, op: crate::bots::Op, face: Option<crate::emblems::DrawnFace>) -> Result<crate::bots::OpResult, String> {
        bots::bot_op(c, op, face)
    }

    /// Sends a user message to a bot (local or linked), picking at send time between live session
    /// delivery (for steering and immediate feedback) and `Op::Send` (for stopped, missing,
    /// prompt-held or outgrown bots). Only Codealong's windows call this.
    fn send_to_bot(c, id: String, text: String, now: Option<bool>) -> Result<api::Sent, String> {
        bots::send_to_bot(c, id, text, now.unwrap_or(false))
    }

    /// Your click on the choice of a bot's ask that merges a PR (bots/merge.rs `pick_in`), the ask
    /// as shown at `head`: Codealong merges it, or puts it in its queue, under your GitHub sign-in
    /// when GitHub says it may, and says what came of it; a refusal is the error. Refused to an
    /// agent's session, which never merges, and to a bot on another machine.
    fn bot_merge(c, bot: String, ask: String, head: String) -> Result<crate::bots::merge::Picked, String> {
        bots::bot_merge(c, bot, ask, head)
    }

    /// Your click on the choice of a bot's ask that archives idle sessions (bots/archive.rs
    /// `pick_in`): re-checks each selected session on the live board, archives the ones still idle
    /// and unchanged in one batch, records your answer, and tells the bot. Refused to agents and
    /// to bots on other machines.
    fn bot_archive(c, bot: String, ask: String, keys: Vec<String>) -> Result<crate::bots::archive::Picked, String> {
        bots::bot_archive(c, bot, ask, keys)
    }

    /// A page of a bot's conversation (bots/voice.rs): its last `limit` entries, or those before
    /// the `before`th.
    fn bot_conversation(c, bot: String, before: Option<u32>, limit: u32) -> Result<crate::bots::voice::Conversation, String> {
        bots::bot_conversation(c, bot, before, limit)
    }

    /// Checks which boundary groups keep `session` (Put under bot) or a new session on `account`
    /// (Start under bot) from `bot` (bots/mod.rs `attach_boundary_groups`).
    fn bot_boundary_check(c, bot: String, session: Option<String>, account: Option<String>) -> Result<crate::bots::BotBoundaryCheck, String> {
        bots::bot_boundary_check(c, bot, session, account)
    }

    /// Puts an existing local session under a bot as its helper (`SeenState::bot_helpers`),
    /// reporting its turns to the bot as they finish, and optionally wakes the bot with a handoff
    /// message (and an optional note) or queues the handoff for its next wake. With
    /// `allow_boundary = true`, also lets the bot (across rotations) read that session across its
    /// boundary (`letout.rs`). User-only: enforced against caller identity here as well as in the CLI.
    fn attach_bot_session(
        c,
        bot: String,
        session: String,
        note: Option<String>,
        wake: Option<bool>,
        allow_boundary: Option<bool>,
    ) -> Result<Option<i64>, String> {
        bots::attach_bot_session(c, bot, session, note, wake, allow_boundary)
    }

    /// A change to a todo or to the labels. Returns the time of the first board that shows it.
    fn todo_op(c, op: todos::TodoOp) -> Result<i64, String> {
        c.engine.todo(op)
    }

    /// Saves the theme to config.toml. Every window follows, through the board.
    fn set_theme(c, theme: config::Theme) -> Result<(), String> {
        c.engine.set_theme(theme).map_err(words)
    }

    /// Zooms every board window a step (zoom.rs), saved to config.toml; answers the zoom.
    fn zoom(c, step: zoom::Step) -> Result<u32, String> {
        c.engine.zoom(step).map_err(words)
    }

    /// Fetches an image a session on another device refers to, or the picture beside a teammate's
    /// (`device`, its key), and keeps it here for the windows to show (actions.rs `fetched_image`,
    /// lib.rs `serve_image`).
    fn image_from(c, device: String, path: String) -> Result<(), String> {
        if let Some(k) = theirs(c, &device)? {
            return actions::fetched_image(&k.owner, &path, || crate::sharing::network::picture(&c.engine, &k).map_err(words));
        }
        actions::image_from(&c.engine, &c.peers, &device, &path)
    }

    /// Fetches a picture a session on another machine, yours or a teammate's, shows in the item at `(cursor, n)`, by the
    /// path the item writes, and keeps it here: its name in the images folder, which a window
    /// shows as a kept image (actions.rs `picture_from`).
    fn session_picture(c, key: String, cursor: u64, n: u32, path: String) -> Result<String, String> {
        theirs(c, &key)?;
        actions::picture_from(&c.engine, &c.peers, &key, (cursor, n), &path)
    }

    /// The files and folders a session presented to you (`codealong present`, a harness's own
    /// tool), each call's with what it said of them, on whichever machine it is (presented.rs). A
    /// teammate's that isn't shared with its files is refused, as the rest here are.
    fn session_files(c, key: String) -> Result<api::SessionFiles, String> {
        if let Some(k) = theirs(c, &key)? { return shared_files::all(&c.engine, &k); }
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_FILES, &key, actions::params::Session::default())?)
    }

    /// What each file a session on another machine names is there; none for one that isn't. This
    /// machine's own are the app's to look up (`file_look`).
    fn session_file_stat(c, key: String, files: Vec<api::FileAt>) -> Result<Vec<Option<api::FileEntry>>, String> {
        if let Some(k) = theirs(c, &key)? { return shared_files::look(&c.engine, &k, files); }
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_FILE_STAT, &key, actions::params::FileStat { files, ..Default::default() })?)
    }

    /// What's in a folder a session on another machine names; `asked` says you clicked to show
    /// one macOS asks about there first.
    fn session_folder(c, key: String, at: api::FileAt, asked: bool) -> Result<api::FolderList, String> {
        app_only_asked(c, asked)?;
        if let Some(k) = theirs(c, &key)? { return shared_files::folder(&c.engine, &k, at); }
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_FOLDER_LIST, &key, actions::params::FolderList { at, asked, ..Default::default() })?)
    }

    /// All that's under such a folder, by name, for the filter over it.
    fn session_folder_tree(c, key: String, at: api::FileAt, asked: bool) -> Result<api::FolderTree, String> {
        app_only_asked(c, asked)?;
        if let Some(k) = theirs(c, &key)? { return shared_files::tree(&c.engine, &k, at); }
        actions::typed(actions::run(&c.engine, &c.peers, api::SESSION_FOLDER_TREE, &key, actions::params::FolderList { at, asked, ..Default::default() })?)
    }

    /// Brings the next part of a file a session on another machine names, kept here as it comes
    /// (actions/files.rs `pull`): how much has, and where it is once it's whole.
    fn session_file_pull(c, key: String, at: api::FileAt, asked: bool) -> Result<Pulled, String> {
        app_only_asked(c, asked)?;
        theirs(c, &key)?;
        actions::pull(&c.engine, &c.peers, &key, &at, asked)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> (Ctx, crate::fixtures::Scratch) {
        let dir = crate::fixtures::scratch("calls");
        let hooks = peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        (Ctx { engine: engine::Handle::over(model::Board::default()), peers: peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default(), caller: Caller::User }, dir)
    }

    #[test]
    fn a_project_icon_description_stays_inside_the_callers_boundary() {
        let cfg = config::from_text(
            "[[accounts]]\nname = 'other'\nharness = 'codex'\nhome = '~/.other'\n\n[[accounts]]\nname = 'atlas'\nharness = 'codex'\nhome = '~/.atlas'\n\n[[boundaries]]\nname = 'team'\naccounts = ['atlas']\n",
        )
        .unwrap();
        let draws = |a: &config::AccountCfg| a.harness == "codex";
        let inside = Some("agent:atlas:one");
        // Inside boundary, picks the qualifying member `atlas` (never `other`); fails if `atlas` doesn't qualify.
        assert_eq!(crate::boundary::drawing_account_for_session_with(&cfg, inside, draws, |_| true).unwrap().name, "atlas");
        assert!(crate::boundary::drawing_account_for_session_with(&cfg, inside, draws, |_| false).is_err());
        // Outside boundary or a human caller uses global drawing account (`other`).
        assert_eq!(crate::boundary::drawing_account_for_session_with(&cfg, Some("agent:free:two"), draws, |_| false).unwrap().name, "other");
        assert_eq!(crate::boundary::drawing_account_for_session_with(&cfg, None, draws, |_| false).unwrap().name, "other");
        assert!(crate::boundary::drawing_account_for_session_with(&cfg, Some("unknown"), draws, |_| true).is_err());
    }

    #[test]
    fn a_call_reads_its_arguments_as_a_window_sends_them() {
        let (c, _dir) = ctx();
        // camelCase, as Tauri reads a command's; a missing Option is None.
        let plan = call(&c, "idle_sessions", serde_json::json!({ "afterMs": 60_000, "archive": false })).unwrap().unwrap();
        assert!(plan.is_object(), "{plan}");
        let err = call(&c, "idle_sessions", serde_json::json!({ "archive": false })).unwrap().unwrap_err();
        assert!(err.contains("idle_sessions") && err.contains("afterMs"), "{err}");
        // Arguments it doesn't take, such as the window it came from, are left alone.
        assert_eq!(call(&c, "decision_keys", serde_json::json!({ "windowLabel": "main" })).map(|r| r.is_ok()), Some(true));
        assert!(call(&c, "no_such_call", serde_json::json!({})).is_none());
    }

    #[test]
    fn only_a_window_is_told_of_teammates_as_it_routes_what_you_type() {
        use codealong_peer::sharing::{SharedSession, SharedWorktree};
        let (mut c, _dir) = ctx();
        let running = || vec![crate::sharing::team::TeamSessions {
            project: "P".into(), room: "r".into(), owner: "o".into(), person: "p".into(), name: "Sam".into(), offline: false,
            worktrees: vec![SharedWorktree { id: "w".into(), repo: "northwind/shop".into(), branch: None, pr: None,
                sessions: vec![SharedSession { id: "s".into(), title: Some("Checkout retry".into()), status: model::Status::Working, at: 1, parent: None, conversation: false, emblem: None }] }],
            prs: None,
        }];
        assert_eq!(teammates_for(&c, running)[0].sessions[0].key, "team:r:o:s");
        // An agent, a process that can't be told, and one that's no window of Codealong's: nobody.
        for actor in [Caller::Agent("some session".into()), Caller::Unverified, Caller::Pid(std::process::id())] {
            c.caller = actor;
            assert!(teammates_for(&c, running).is_empty(), "{:?}", c.caller);
        }
    }

    #[test]
    fn team_changes_and_private_mail_are_for_people() {
        let (mut c, _dir) = ctx();
        for actor in [Caller::Unverified, Caller::Agent("some session".into())] {
            c.caller = actor;
            assert!(person_identity(&c, crate::sharing::account::PersonAction::View).is_err());
            assert!(person_vault(&c, crate::sharing::account::vault::VaultAction::Accounts).err().is_some_and(|message| message.contains("Only a person")));
            assert!(team_counts(&c).is_err());
            assert!(team_lanes(&c, None).is_err());
            assert!(team_named(&c, "teammate:0".into()).is_err());
            // A teammate's conversation is read only for a person, whatever call asks for it.
            assert!(session_page(&c, "team:r:o:s".into(), None).is_err());
            assert!(session_newer(&c, "team:r:o:s".into(), 0).is_err());
            if matches!(c.caller, Caller::Unverified) {
                assert!(team_session_index(&c).is_err());
                assert!(team_session_link(&c, "key".into(), "Sam".into(), None).unwrap_err().contains("verify"));
            }
            assert!(team_view(&c, "P".into(), None, None).is_err());
            assert!(team_preview(&c, "P".into(), Default::default()).is_err());
            assert!(take_team_settings(&c, "northwind/web".into(), "main".into()).unwrap_err().contains("Only a person"));
            assert!(team_change(&c, "P".into(), None, crate::sharing::team::TeamChange::Leave).is_err());
        }
    }

    #[test]
    fn every_name_is_one_call() {
        let mut names = NAMES.to_vec();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), NAMES.len());
    }

    #[test]
    fn typed_call_outcomes_match_wire_json_shapes() {
        // DoneOutcome flattens api::Done and keeps optional board timestamp `at`.
        let with_at: DoneOutcome = serde_json::from_value(serde_json::json!({ "done": true, "message": "Done.", "noted": false, "at": 42 })).unwrap();
        assert_eq!(serde_json::to_value(&with_at).unwrap(), serde_json::json!({ "done": true, "message": "Done.", "noted": false, "at": 42 }));
        let without_at: DoneOutcome = serde_json::from_value(serde_json::json!({ "done": false, "message": "Busy.", "at": null })).unwrap();
        assert_eq!(without_at.at, None);
        assert_eq!(serde_json::to_value(&without_at).unwrap(), serde_json::json!({ "done": false, "message": "Busy.", "noted": false }));

        // listen::HearingStatus carries status, apps, and calendar at top level.
        let hearing = crate::listen::HearingStatus::default();
        let hearing_json = serde_json::to_value(&hearing).unwrap();
        assert!(hearing_json.get("status").is_some() && hearing_json.get("apps").is_some() && hearing_json.get("calendar").is_some(), "{hearing_json}");
        assert_eq!(serde_json::from_value::<crate::listen::HearingStatus>(hearing_json).unwrap(), hearing);

        // schedules::OpResult serializes untagged, matching every variant's legacy wire shape.
        let removed = serde_json::to_value(schedules::OpResult::Removed { removed: "s1".into() }).unwrap();
        assert_eq!(removed, serde_json::json!({ "removed": "s1" }));
        let sched = schedules::Schedule { id: "s1".into(), name: "Daily".into(), ..schedules::Schedule::default() };
        let saved = serde_json::to_value(schedules::OpResult::Schedule(sched.clone())).unwrap();
        assert_eq!(saved["id"], "s1");
        assert_eq!(saved["name"], "Daily");
        let orch = serde_json::to_value(schedules::OpResult::Orchestrated { schedule: sched, added: true }).unwrap();
        assert_eq!(orch["added"], true);
        assert_eq!(orch["schedule"]["id"], "s1");
        let fired = serde_json::to_value(schedules::OpResult::Fired(schedules::Fired { id: "f1".into(), schedule: "s1".into(), at: 9, ..schedules::Fired::default() })).unwrap();
        assert_eq!((&fired["id"], &fired["schedule"]), (&serde_json::json!("f1"), &serde_json::json!("s1")));

        // skills::Listed reads older remote payloads missing newer fields like `uses`/`lastUsed`.
        let listed: skills::Listed = serde_json::from_value(serde_json::json!({
            "folders": [{ "folder": "/repo", "skills": [{ "name": "review", "description": "Review", "typed": true, "byModel": false, "written": { "claude": "/review" } }] }],
            "accounts": []
        }))
        .unwrap();
        assert_eq!(listed.folders[0].skills[0].name, "review");
        assert_eq!(listed.folders[0].skills[0].uses, 0);
    }

    #[test]
    fn terminal_open_accepts_archived_sessions_and_standalone_keys() {
        let dir = crate::fixtures::scratch("calls-term");
        let file = dir.join("notes.md");
        std::fs::write(&file, "# notes").unwrap();
        let archived = model::Session { archived: true, live: false, ..crate::fixtures::session("claude:claude:arch-1") };
        let board = model::Board { lanes: vec![crate::fixtures::lane("/r", vec![archived])], ..model::Board::default() };
        let handle = engine::Handle::for_tests_extracted(board);
        assert!(handle.read(|b| b.session("claude:claude:arch-1").is_none()), "archived session extracted off live board");
        let hooks = peers::Hooks { snapshot: Box::new(Default::default), answer: Box::new(|_, _, _| Err("no".into())), emit: Box::new(|_| {}), side: Box::new(|_| {}) };
        let c = Ctx { engine: handle, peers: peers::Peers::new(dir.to_path_buf(), hooks), reviews: Default::default(), caller: Caller::User };

        // Unknown session keys are still rejected.
        let unknown = call(&c, "terminal_open", serde_json::json!({ "key": "claude:claude:missing", "folder": dir.to_string_lossy() })).unwrap().unwrap_err();
        assert_eq!(unknown, "Codealong doesn't list that session.");

        // An extracted archived session and an empty standalone key both bypass the unknown-session
        // check (missing path reports the path error without touching the global `views::show` table).
        let gone = call(&c, "terminal_open", serde_json::json!({ "key": "claude:claude:arch-1", "folder": dir.join("gone.md").to_string_lossy() })).unwrap().unwrap_err();
        assert_eq!(gone, "gone.md isn't on this machine any more.");
        let standalone_gone = call(&c, "terminal_open", serde_json::json!({ "key": "", "folder": dir.join("gone.md").to_string_lossy() })).unwrap().unwrap_err();
        assert_eq!(standalone_gone, "gone.md isn't on this machine any more.");

        // On platforms with embedded terminals, an archived session key opens a terminal cleanly
        // and resolves a file path to its parent folder (non-empty key never calls `views::show`).
        if crate::os::current() != crate::os::Os::Windows {
            let opened: terminals::Glance = serde_json::from_value(
                call(&c, "terminal_open", serde_json::json!({ "key": "claude:claude:arch-1", "folder": file.to_string_lossy() })).unwrap().unwrap(),
            )
            .unwrap();
            assert_eq!(opened.session, "claude:claude:arch-1");
            assert_eq!(std::path::Path::new(&opened.folder), dir.as_path());
            let _ = terminals::close(&opened.id);
        }
    }

    /// An agent's archive or delete of a linked bot is refused before it's sent, not told so after:
    /// your own gets as far as the machine, which isn't connected here.
    #[test]
    fn a_linked_bot_is_archived_or_deleted_only_for_its_user() {
        let ctx = |caller: Caller| Ctx { engine: engine::Handle::for_tests(), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let ops = [
            crate::bots::Op::Archive { id: "@k3str3l0:b-1".into(), archived: true },
            crate::bots::Op::Remove { id: "@k3str3l0:b-1".into(), with_schedules: true, shown: Some(Vec::new()) },
        ];
        for op in ops {
            let refused = put_away_there(&ctx(Caller::Agent("claude:claude:x".into())), &op).unwrap().unwrap_err();
            assert!(refused.contains("Only your user"), "{refused}");
            assert!(put_away_there(&ctx(Caller::Unverified), &op).unwrap().is_err());
            let asked = put_away_there(&ctx(Caller::User), &op).unwrap().unwrap_err();
            assert!(!asked.contains("Only your user"), "{asked}");
        }
        assert!(put_away_there(&ctx(Caller::User), &crate::bots::Op::Archive { id: "b-1".into(), archived: true }).is_none(), "one here is this machine's own");
    }

    #[test]
    fn attach_bot_session_rejects_agents_rolls_back_on_queue_error_and_queues_quiet_attach() {
        let dir = crate::fixtures::scratch("calls-attach-bot");
        let cfg: config::Config = toml::from_str("[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = \"/tmp/c\"\n").unwrap();
        let bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), account: "claude".into(), ..Default::default() },
            ..Default::default()
        };
        let sess = model::Session { title: "Fix CI".into(), ..crate::fixtures::session("claude:claude:fix") };
        let board = model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![sess.clone()])], bots: vec![bot], ..model::Board::default() };
        let (handle, seen) = engine::Handle::for_tests_attaching(board);
        // Mark the session as user's own before attempting attach so rollback verifies `own` is restored too.
        seen.lock().unwrap().make_own(&sess.key);

        let make_ctx = |caller: Caller| Ctx {
            engine: handle.clone(),
            peers: peers::Peers::for_tests(),
            reviews: Default::default(),
            caller,
        };

        // 1. An agent caller or an unverified socket caller (missing peer PID) is refused at the
        // server without changing ownership or schedule-runs.json.
        let agent_ctx = make_ctx(Caller::Agent("claude:claude:attacker".into()));
        let err = attach_bot_session_in(&agent_ctx, &dir, &cfg, "b-1", &sess.key, Some("Take over"), true, false, 100).unwrap_err();
        assert!(err.contains("Only your user"), "{err}");
        let unverified_ctx = make_ctx(Caller::Unverified);
        let err = attach_bot_session_in(&unverified_ctx, &dir, &cfg, "b-1", &sess.key, Some("Take over"), true, false, 100).unwrap_err();
        assert!(err.contains("Couldn't verify caller process"), "{err}");
        assert_eq!(seen.lock().unwrap().bot_helper(&sess.key), None);
        assert!(seen.lock().unwrap().is_own(&sess.key));
        assert!(handle.board().bots[0].attached.is_empty());
        assert!(schedules::load_runs_in(&dir).unwrap().fired.is_empty());

        // 2. If writing schedule-runs.json fails (e.g., support path is a regular file, not a dir),
        // ownership and `own` are rolled back atomically so retrying the same note succeeds cleanly.
        let bad_support = dir.join("not-a-dir");
        std::fs::write(&bad_support, "blocker").unwrap();
        let user_ctx = make_ctx(Caller::User);
        assert!(attach_bot_session_in(&user_ctx, &bad_support, &cfg, "b-1", &sess.key, Some("Watch CI"), true, false, 100).is_err());
        assert_eq!(seen.lock().unwrap().bot_helper(&sess.key), None, "rollback removes bot attachment");
        assert!(seen.lock().unwrap().is_own(&sess.key), "rollback restores prior own mark");
        assert!(handle.board().bots[0].attached.is_empty(), "board no longer exposes messaging trust");

        // Retrying the same note immediately against a valid support dir succeeds (not "already under").
        let wake_dir = dir.join("wake");
        std::fs::create_dir_all(&wake_dir).unwrap();
        attach_bot_session_in(&user_ctx, &wake_dir, &cfg, "b-1", &sess.key, Some("Watch CI"), true, false, 200).unwrap();
        assert_eq!(seen.lock().unwrap().bot_helper(&sess.key), Some("b-1"));
        assert!(!seen.lock().unwrap().is_own(&sess.key));
        assert_eq!(handle.board().bots[0].attached, vec![sess.key.clone()]);
        assert_eq!(schedules::load_runs_in(&wake_dir).unwrap().fired.len(), 1);

        // 3. Quiet attach (`wake = false`) after detaching leaves runs.fired empty (bot stays asleep)
        // and stores a next_wake notice for the next scheduled wake.
        let _ = handle.restore_bot_attach(sess.key.clone(), crate::state::BotAttachPrev { bot: None, own: true, talking: false });
        let quiet_dir = dir.join("quiet");
        std::fs::create_dir_all(&quiet_dir).unwrap();
        attach_bot_session_in(&user_ctx, &quiet_dir, &cfg, "b-1", &sess.key, Some("Watch on Monday"), false, false, 300).unwrap();
        assert_eq!(seen.lock().unwrap().bot_helper(&sess.key), Some("b-1"));
        let runs = schedules::load_runs_in(&quiet_dir).unwrap();
        assert!(runs.fired.is_empty(), "quiet attach must not wake the bot");
        assert_eq!(runs.of["b-1"].next_wake.len(), 1);
        assert_eq!(runs.of["b-1"].next_wake[0].key, sess.key);
        assert!(runs.of["b-1"].next_wake[0].text.contains("Watch on Monday"));
    }

    #[test]
    fn attach_bot_session_boundary_keep_and_override_with_rollback_and_reattach() {
        let dir = crate::fixtures::scratch("calls-attach-bot-boundary");
        let cfg: config::Config = toml::from_str(
            r#"
[[accounts]]
name = "claude"
harness = "claude"
home = "/tmp/c"
[[accounts]]
name = "claude-work2"
harness = "claude"
home = "/tmp/w"
[[boundaries]]
name = "work"
accounts = ["claude-work2"]
require_commercial = false
"#,
        )
        .unwrap();
        let personal = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-personal".into(), slug: "personal".into(), name: "Personal".into(), account: "claude".into(), ..Default::default() },
            ..Default::default()
        };
        let other_bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-other".into(), slug: "other".into(), name: "Other".into(), account: "claude".into(), ..Default::default() },
            ..Default::default()
        };
        let work_bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-work".into(), slug: "work".into(), name: "Work".into(), account: "claude-work2".into(), ..Default::default() },
            ..Default::default()
        };
        let mut sess = model::Session { title: "Personal finances".into(), account: "claude-work2".into(), ..crate::fixtures::session("claude:claude-work2:fin") };
        sess.account = "claude-work2".into();
        let board = model::Board { lanes: vec![crate::fixtures::lane("/r/finances", vec![sess.clone()])], bots: vec![personal, other_bot, work_bot], ..model::Board::default() };

        // Preflight check reports `work` for outside bot, empty for inside bot (both session and account modes).
        assert_eq!(bots::bot_boundary_check_in(&board, &cfg, "b-personal", Some(&sess.key), None, 100).boundaries, vec!["work"]);
        assert!(bots::bot_boundary_check_in(&board, &cfg, "b-work", Some(&sess.key), None, 100).boundaries.is_empty());
        assert_eq!(bots::bot_boundary_check_in(&board, &cfg, "b-personal", None, Some("claude-work2"), 100).boundaries, vec!["work"]);
        assert!(bots::bot_boundary_check_in(&board, &cfg, "b-work", None, Some("claude-work2"), 100).boundaries.is_empty());

        let (handle, _seen) = engine::Handle::for_tests_attaching(board);
        let ctx_for = |caller: Caller| Ctx { engine: handle.clone(), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let user_ctx = ctx_for(Caller::User);
        let agent_ctx = ctx_for(Caller::Agent("claude:claude:agent".into()));

        // Agent caller cannot grant a boundary override.
        let agent_dir = dir.join("agent");
        std::fs::create_dir_all(&agent_dir).unwrap();
        assert!(attach_bot_session_in(&agent_ctx, &agent_dir, &cfg, "b-personal", &sess.key, None, true, true, 100).is_err());
        assert!(!agent_dir.join("let-out.json").exists());

        // 1. Keeping inside boundary (`allow_boundary = false`) attaches without writing any letout grant.
        let keep_dir = dir.join("keep");
        std::fs::create_dir_all(&keep_dir).unwrap();
        attach_bot_session_in(&user_ctx, &keep_dir, &cfg, "b-personal", &sess.key, None, true, false, 100).unwrap();
        assert!(!keep_dir.join("let-out.json").exists(), "no boundary grant when not overridden");
        let fired = &schedules::load_runs_in(&keep_dir).unwrap().fired[0];
        assert!(fired.text.contains("runs inside the boundary work"), "{}", fired.text);

        // 2. Allowing across boundary (`allow_boundary = true`) persists `bot:b-personal` grant and
        // tells the bot it can read the transcript.
        let _ = handle.restore_bot_attach(sess.key.clone(), crate::state::BotAttachPrev { bot: None, own: false, talking: false });
        let allow_dir = dir.join("allow");
        std::fs::create_dir_all(&allow_dir).unwrap();
        attach_bot_session_in(&user_ctx, &allow_dir, &cfg, "b-personal", &sess.key, None, true, true, 200).unwrap();
        let kept: crate::letout::Store = serde_json::from_str(&std::fs::read_to_string(allow_dir.join("let-out.json")).unwrap()).unwrap();
        assert!(kept.lets_in("bot:b-personal", &sess.key, "work"));
        let fired = &schedules::load_runs_in(&allow_dir).unwrap().fired[0];
        assert!(fired.text.contains("let you read this session across the boundary work"), "{}", fired.text);

        // 3. Re-attaching to another bot without override revokes the previous bot's grant, even
        // when prior ownership lived in origins.json (started under bot A via quick panel) rather
        // than SeenState::bot_helpers (`prev.bot == None`).
        let origins_dir = dir.join("from-origins");
        std::fs::create_dir_all(&origins_dir).unwrap();
        let _ = handle.restore_bot_attach(sess.key.clone(), crate::state::BotAttachPrev { bot: None, own: false, talking: false });
        crate::letout::grant_bot_in(&origins_dir, "b-personal", &sess.key, &["work".into()], 250).unwrap();
        attach_bot_session_in(&user_ctx, &origins_dir, &cfg, "b-other", &sess.key, None, false, false, 260).unwrap();
        let kept: crate::letout::Store = serde_json::from_str(&std::fs::read_to_string(origins_dir.join("let-out.json")).unwrap()).unwrap();
        assert!(!kept.lets("bot:b-personal", &sess.key), "quick-panel bot A grant revoked on attach to bot B");
        assert!(!kept.lets("bot:b-other", &sess.key));

        // Re-attaching from bot_helpers (b-personal -> b-other) also revokes b-personal's grant.
        let _ = handle.restore_bot_attach(sess.key.clone(), crate::state::BotAttachPrev { bot: Some("b-personal".into()), own: false, talking: false });
        attach_bot_session_in(&user_ctx, &allow_dir, &cfg, "b-other", &sess.key, None, false, false, 300).unwrap();
        let kept: crate::letout::Store = serde_json::from_str(&std::fs::read_to_string(allow_dir.join("let-out.json")).unwrap()).unwrap();
        assert!(!kept.lets("bot:b-personal", &sess.key), "old bot's grant revoked on re-attach");
        assert!(!kept.lets("bot:b-other", &sess.key));

        // 4. Rollback on queue write failure removes any newly added bot grant.
        let _ = handle.restore_bot_attach(sess.key.clone(), crate::state::BotAttachPrev { bot: None, own: false, talking: false });
        let fail_dir = dir.join("fail");
        std::fs::create_dir_all(&fail_dir).unwrap();
        // Make schedule-runs.json a directory so post_attached fails after grant_bot_in succeeds.
        std::fs::create_dir_all(fail_dir.join("schedule-runs.json")).unwrap();
        assert!(attach_bot_session_in(&user_ctx, &fail_dir, &cfg, "b-personal", &sess.key, None, true, true, 400).is_err());
        let rolled: crate::letout::Store = serde_json::from_str(&std::fs::read_to_string(fail_dir.join("let-out.json")).unwrap()).unwrap();
        assert!(!rolled.lets("bot:b-personal", &sess.key), "rollback removes newly added grant");
    }

    /// Only Codealong's own windows let what a session waits on through, or answer its questions:
    /// anything else that asks the server (an agent's session, a script, a process an agent left
    /// running, a caller whose process can't be told) may only deny, as the command may, and is
    /// refused in the command's words before the session is looked for. A deny goes on from
    /// anywhere, as it did.
    #[test]
    fn only_codealongs_own_window_lets_a_call_through_or_answers_one() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let ask = |c: &Ctx, answer: &str, answers: Value, message: Option<&str>| {
            let args = serde_json::json!({ "key": "claude:claude:gone", "id": "ask-1", "answer": answer, "answers": answers, "message": message });
            call(c, "session_answer", args).expect("a call the server knows").unwrap_err()
        };
        let picked = serde_json::json!({ "Which color?": "Red" });
        let lets_through = [("allow", Value::Null), ("always", Value::Null), ("deny", picked.clone())];
        let only_deny = actions::deny_only(&serde_json::json!({ "answer": "allow" })).unwrap_err();
        let not_saying = actions::deny_only(&serde_json::json!({ "answer": "deny", "message": "Do it this way" })).unwrap_err();
        let looked_for = ask(&ctx(model::Board::default(), Caller::User), "deny", Value::Null, None);
        assert_ne!(looked_for, only_deny);

        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let others = [
            // This test's own process, connected as no app's view: a script, or a process an agent
            // left running where its session can't be told from it.
            ctx(model::Board::default(), Caller::Pid(std::process::id())),
            // An agent's session.
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
        ];
        for c in &others {
            for (answer, answers) in &lets_through {
                assert_eq!(ask(c, answer, answers.clone(), None), only_deny, "{answer} from {:?}", c.caller);
            }
            assert_eq!(ask(c, "deny", Value::Null, Some("Do it this way")), not_saying, "{:?}", c.caller);
            assert_eq!(ask(c, "deny", Value::Null, None), looked_for, "{:?}", c.caller);
        }
        let unverified = ctx(model::Board::default(), Caller::Unverified);
        for (answer, answers) in &lets_through {
            assert_eq!(ask(&unverified, answer, answers.clone(), None), "Couldn't verify caller process.");
        }
        assert_eq!(ask(&unverified, "deny", Value::Null, None), looked_for);

        // Codealong's own window: an app connected to the server as its view, which the server saw
        // is this build's app (views.rs `seen_as_app`), here this test's runner, whose process is
        // there as an app's is.
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
        std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window: true, ..Default::default() }, Vec::new));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let window = ctx(model::Board::default(), Caller::Pid(app));
        for (answer, answers) in &lets_through {
            assert_eq!(ask(&window, answer, answers.clone(), None), looked_for, "{answer} from the window");
        }
        assert_eq!(ask(&window, "deny", Value::Null, Some("Do it this way")), looked_for);
        drop(client);
        crate::views::test_gone(app);
    }

    /// A start's screen (trusting a folder, or its hooks) is answered only by Codealong's own
    /// windows, and a device is linked only by its user, in Codealong or their own terminal; no
    /// is said to a link from anywhere. Each refused before anything is looked for.
    #[test]
    fn a_starts_screen_is_answered_in_codealong_and_a_link_is_made_by_its_user() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let start = |c: &Ctx| call(c, "start_answer", serde_json::json!({ "at": 1, "asked": "Trust this folder?", "number": 1, "said": "Trust and continue" })).expect("a call the server knows").unwrap_err();
        let link = |c: &Ctx, accept: bool| call(c, "answer_link", serde_json::json!({ "key": "k", "accept": accept })).expect("a call the server knows").unwrap_err();
        let gone = "It has made its session, or was stopped.";
        let not_asking = "That device isn't asking any more.";
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let by_agent = [
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
        ];
        // This test's own process, connected as no app's view: your own terminal, or a script.
        let terminal = ctx(model::Board::default(), Caller::Pid(std::process::id()));
        let unverified = ctx(model::Board::default(), Caller::Unverified);

        for c in by_agent.iter().chain([&terminal]) {
            assert!(start(c).contains("only by your click in Codealong's own window"), "{:?}", c.caller);
        }
        assert!(start(&unverified).contains("Couldn't verify caller process"));
        for c in by_agent.iter().chain([&terminal, &unverified]) {
            assert_eq!(link(c, false), not_asking, "no, from {:?}", c.caller);
        }
        for c in &by_agent {
            assert!(link(c, true).contains("Only your user links a device"), "{:?}", c.caller);
        }
        assert!(link(&unverified, true).contains("Couldn't verify caller process"));
        assert_eq!(link(&terminal, true), not_asking, "yes, from your own terminal");

        // Codealong's own window, which the server saw is this build's app (views.rs `seen_as_app`).
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
        std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window: true, ..Default::default() }, Vec::new));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let window = ctx(model::Board::default(), Caller::Pid(app));
        assert_eq!(start(&window), gone);
        assert_eq!(link(&window, true), not_asking);
        drop(client);
        crate::views::test_gone(app);
    }

    #[test]
    fn no_agent_makes_a_session_loud_and_one_elsewhere_is_asked_of_its_machine() {
        let ctx = |caller: Caller| Ctx { engine: engine::Handle::over(model::Board::default()), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let made = |c: &Ctx, key: &str| call(c, "loud_sessions", serde_json::json!({ "keys": [key], "loud": true })).expect("a call the server knows");
        assert_eq!(made(&ctx(Caller::Agent("claude:claude:agent".into())), "claude:claude:gone").unwrap_err(), actions::ONLY_YOU_MAKE_LOUD);
        assert_eq!(made(&ctx(Caller::Unverified), "claude:claude:gone").unwrap_err(), "Couldn't verify caller process.");
        // Your own terminal's word goes to the machine the session is on, which isn't linked here.
        assert!(made(&ctx(Caller::Pid(std::process::id())), "@a1b2c3d4e5:claude:claude:abc").unwrap_err().contains("isn't linked"));
    }

    /// A held message is used as an answer only from Codealong's own windows: an agent's session,
    /// a process that isn't a window and a view the server didn't see as this build's app are
    /// refused in the command's words, before anything is looked for.
    #[test]
    fn a_held_message_answers_a_question_only_from_codealongs_window() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let used = |c: &Ctx| call(c, "session_use_held", serde_json::json!({ "key": "claude:claude:gone", "pendingId": "ask-1", "heldId": "h1", "pendingInstance": null })).expect("a call the server knows").unwrap_err();
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let refused = [
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
            // This test's own process, connected as no app's view.
            ctx(model::Board::default(), Caller::Pid(std::process::id())),
        ];
        for c in &refused {
            assert_eq!(used(c), actions::HELD_IS_ITS_USERS, "{:?}", c.caller);
        }
        let connected = |window: bool| {
            let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
            std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client
        };
        // A view the server didn't see as this build's app (views.rs `seen_as_app`).
        let unseen = connected(false);
        assert_eq!(used(&ctx(model::Board::default(), Caller::Pid(app))), actions::HELD_IS_ITS_USERS);
        drop(unseen);
        crate::views::test_gone(app);
        // Codealong's own window gets past it, to the session it names.
        let window = connected(true);
        assert_ne!(used(&ctx(model::Board::default(), Caller::Pid(app))), actions::HELD_IS_ITS_USERS);
        drop(window);
        crate::views::test_gone(app);
    }

    /// Accept all is toggled only from Codealong's own windows: an agent's session, a local
    /// process that isn't a window, and an unverified view are all refused before anything runs.
    #[test]
    fn accept_all_is_toggled_only_from_codealongs_window() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let toggled = |c: &Ctx| call(c, "set_session_accept_all", serde_json::json!({ "key": "antigravity:antigravity:gone", "on": true })).expect("a call the server knows").unwrap_err();
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let refused = [
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
            ctx(model::Board::default(), Caller::Pid(std::process::id())),
        ];
        for c in &refused {
            assert_eq!(toggled(c), actions::ACCEPT_ALL_IS_ITS_USERS, "{:?}", c.caller);
        }
        assert_eq!(toggled(&ctx(model::Board::default(), Caller::Unverified)), "Couldn't verify caller process.");
        let connected = |window: bool| {
            let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
            std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client
        };
        let unseen = connected(false);
        assert_eq!(toggled(&ctx(model::Board::default(), Caller::Pid(app))), actions::ACCEPT_ALL_IS_ITS_USERS);
        drop(unseen);
        crate::views::test_gone(app);
        let window = connected(true);
        assert_ne!(toggled(&ctx(model::Board::default(), Caller::Pid(app))), actions::ACCEPT_ALL_IS_ITS_USERS);
        drop(window);
        crate::views::test_gone(app);
    }

    /// Changing an account's default permission mode is limited to Codealong's own windows: an
    /// agent's session, a local process that isn't a window, and an unverified caller are all
    /// refused before anything is written to disk.
    #[test]
    fn account_default_mode_is_changed_only_from_codealongs_window() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let set_mode = |c: &Ctx| {
            call(c, "set_account_default", serde_json::json!({ "account": "missing", "change": { "field": "mode", "value": "bypassPermissions" } }))
                .expect("a call the server knows")
                .unwrap_err()
        };
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let refused = [
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
            ctx(model::Board::default(), Caller::Pid(std::process::id())),
        ];
        for c in &refused {
            assert_eq!(set_mode(c), ACCOUNT_MODE_IS_ITS_USERS, "{:?}", c.caller);
        }
        assert_eq!(set_mode(&ctx(model::Board::default(), Caller::Unverified)), "Couldn't verify caller process.");
        let connected = |window: bool| {
            let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
            std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client
        };
        let unseen = connected(false);
        assert_eq!(set_mode(&ctx(model::Board::default(), Caller::Pid(app))), ACCOUNT_MODE_IS_ITS_USERS);
        drop(unseen);
        crate::views::test_gone(app);
        let window = connected(true);
        assert_ne!(set_mode(&ctx(model::Board::default(), Caller::Pid(app))), ACCOUNT_MODE_IS_ITS_USERS);
        drop(window);
        crate::views::test_gone(app);
    }

    /// A held message is dropped only from Codealong's own windows: an agent's session, a process
    /// that isn't a window and a view the server didn't see as this build's app are refused in the
    /// command's words, before anything is looked for.
    #[test]
    fn a_held_message_is_dropped_only_from_codealongs_window() {
        let _t = crate::views::test_turn();
        let ctx = |board: model::Board, caller: Caller| Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller };
        let dropped = |c: &Ctx| call(c, "session_discard_held", serde_json::json!({ "key": "claude:claude:gone", "id": "h1" })).expect("a call the server knows");
        let refusal = Err(actions::HELD_IS_ITS_USERS.to_string());
        let mut agent = crate::fixtures::session("claude:claude:agent");
        agent.live = true;
        agent.pid = Some(std::process::id());
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let refused = [
            ctx(model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }, Caller::Pid(std::process::id())),
            ctx(model::Board::default(), Caller::Agent("claude:claude:agent".into())),
            // This test's own process, connected as no app's view.
            ctx(model::Board::default(), Caller::Pid(std::process::id())),
        ];
        for c in &refused {
            assert_eq!(dropped(c), refusal, "{:?}", c.caller);
        }
        let connected = |window: bool| {
            let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
            std::thread::spawn(move || crate::views::serve(server, crate::views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
            let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !crate::views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            client
        };
        // A view the server didn't see as this build's app (views.rs `seen_as_app`).
        let unseen = connected(false);
        assert_eq!(dropped(&ctx(model::Board::default(), Caller::Pid(app))), refusal);
        drop(unseen);
        crate::views::test_gone(app);
        // Codealong's own window gets past it, to the session it names.
        let window = connected(true);
        assert_ne!(dropped(&ctx(model::Board::default(), Caller::Pid(app))), refusal);
        drop(window);
        crate::views::test_gone(app);
    }

    /// `note_hosted_session` and `open_hosted_session` run on the server so receipts immediately
    /// enter the live registry and opening always reads the latest server-side conversation id
    /// (including after a later poll updates it), while rejecting agent callers.
    #[test]
    #[cfg(unix)]
    fn hosted_session_calls_record_receipts_and_open_with_latest_id() {
        use std::io::{BufRead, BufReader, Write};

        let dir = crate::fixtures::scratch("calls-hosted-session");
        let sock = dir.join("start.sock");
        let cfg = config::load_text(&format!(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#, sock.display())).unwrap();

        let mut s = model::Session::new(model::Harness::Claude, "work", "s-live");
        crate::board::apply_host_app(&mut s, model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, true);
        let board = model::Board { lanes: vec![crate::fixtures::lane("/work", vec![s.clone()])], ..Default::default() };
        let user_ctx = Ctx { engine: engine::Handle::over(board.clone()), peers: peers::Peers::for_tests(), reviews: Default::default(), caller: Caller::User };
        let agent_ctx = Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller: Caller::Agent("claude:work:agent".into()) };

        let receipt = session_target::HostedReceipt { key: s.key.clone(), id: Some("thr-1".into()), openable: true };
        assert!(note_hosted_session_with(&agent_ctx, &cfg, &receipt).is_err());
        assert!(open_hosted_session_with(&agent_ctx, &cfg, &s.key).is_err());

        note_hosted_session_with(&user_ctx, &cfg, &receipt).unwrap();

        let listener = crate::os::sock::UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let mut ids = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                let req: serde_json::Value = serde_json::from_str(&line).unwrap();
                ids.push(req["id"].as_str().unwrap().to_string());
                stream.write_all(b"{\"ok\":true}\n").unwrap();
            }
            ids
        });

        open_hosted_session_with(&user_ctx, &cfg, &s.key).unwrap();

        // A later poll updates the conversation id; the next open uses the updated id immediately.
        let mut updated = BTreeMap::new();
        updated.insert(s.key.clone(), session_target::HostedEntry { id: Some("thr-2".into()), openable: true, live: true });
        assert!(session_target::apply_poll_result(&session_target::PollResult {
            socket: sock.to_string_lossy().into_owned(),
            outcome: session_target::PollOutcome::Sessions(updated),
        }));
        open_hosted_session_with(&user_ctx, &cfg, &s.key).unwrap();

        assert_eq!(server.join().unwrap(), vec!["thr-1", "thr-2"]);
    }

    #[test]
    fn archive_policy_changes_in_save_config_require_user_caller() {
        let base = config::Config::default();
        let mut enrolled = base.clone();
        enrolled.transcript_archive.targets.push(config::ArchiveTargetCfg {
            name: "r2".into(),
            provider: config::ArchiveProvider::Local,
            bucket: "/tmp/archive".into(),
            prefix: "v1".into(),
            endpoint: None,
            region: None,
            path_style: false,
            auth: None,
            impersonate_service_account: None,
            gcloud_account: None,
            aws_profile: None,
            credentials_file: None,
            project_id: None,
        });
        let text = config::render(&enrolled);

        let user_ctx = Ctx { engine: engine::Handle::over(model::Board::default()), peers: peers::Peers::for_tests(), reviews: Default::default(), caller: Caller::User };
        let agent_ctx = Ctx { engine: engine::Handle::over(model::Board::default()), peers: peers::Peers::for_tests(), reviews: Default::default(), caller: Caller::Agent("claude:c:s1".into()) };
        let unverified_ctx = Ctx { engine: engine::Handle::over(model::Board::default()), peers: peers::Peers::for_tests(), reviews: Default::default(), caller: Caller::Unverified };

        assert!(check_settings_change(&user_ctx, &base, &enrolled).is_ok());
        assert!(check_settings_change(&user_ctx, &base, &config::from_text(&text).unwrap()).is_ok());
        assert!(check_settings_change(&agent_ctx, &base, &enrolled).is_err());
        assert!(check_settings_change(&agent_ctx, &base, &config::from_text(&text).unwrap()).is_err());
        assert!(check_settings_change(&unverified_ctx, &base, &enrolled).is_err());
        assert!(check_settings_change(&unverified_ctx, &base, &config::from_text(&text).unwrap()).is_err());
        // Non-archive config edits are unaffected.
        let mut non_archive = base.clone();
        non_archive.appearance.zoom = 110;
        assert!(check_settings_change(&agent_ctx, &base, &non_archive).is_ok());
        assert!(check_settings_change(&agent_ctx, &base, &non_archive).is_ok());

        // How long conversations are kept is your user's to say, an account's own days too.
        for change in [|s: &mut config::SessionsCfg| s.keep_conversations = 14, |s: &mut config::SessionsCfg| { s.keep_conversations_for.insert("codex".into(), 14); }] {
            let mut kept = base.clone();
            change(&mut kept.sessions);
            assert!(check_settings_change(&agent_ctx, &base, &kept).is_err());
            assert!(check_settings_change(&unverified_ctx, &base, &kept).is_err());
            assert!(check_settings_change(&user_ctx, &base, &kept).is_ok());
        }

        // Changing boundary routing membership while any project is enrolled requires user caller.
        let mut with_proj = enrolled.clone();
        with_proj.projects.push(config::ProjectCfg {
            name: "Demo".into(),
            repos: vec![],
            folders: vec![],
            chrome_profile: None,
            default: None,
            decisions: None,
            routing_prompt: None,
            default_bot: None,
            icon: None,
            env: Default::default(),
            archive: Some(config::ProjectArchiveCfg { target: "r2".into(), ..Default::default() }),
        });
        with_proj.boundaries.push(config::BoundaryCfg {
            name: "work".into(),
            accounts: vec!["claude-work".into()],
            ..config::BoundaryCfg::default()
        });
        let mut weakened_boundary = with_proj.clone();
        weakened_boundary.boundaries[0].accounts.clear();
        assert!(check_settings_change(&agent_ctx, &with_proj, &weakened_boundary).is_err());
        assert!(check_settings_change(&user_ctx, &with_proj, &weakened_boundary).is_ok());

        // Adding a folder into an enrolled project requires user caller.
        assert!(check_archive_add_folder(&agent_ctx, &with_proj, "/tmp/sensitive", Some("Demo")).is_err());
        assert!(check_archive_add_folder(&user_ctx, &with_proj, "/tmp/sensitive", Some("Demo")).is_ok());
    }
}
