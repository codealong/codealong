//! The engine owns every cache. It reacts to file changes (FSEvents), runs git on a small
//! worker pool and GitHub in the background, and publishes a fresh board after each change.
//!
//! One thread does all of it (`Engine::run`, kept going through a panic by engine/guard.rs).
//! Everything else reaches it by a message (`Msg`), sent through a `Handle`, and reads the board
//! it publishes. What it holds is the fields of `Engine`, here; what it does with them is in
//! parts by what they're about, a file each under engine/, most of them further `impl Engine`
//! blocks:
//!
//! - `engine/handle.rs`: `Handle`, what everything else talks to the engine through.
//! - `engine/open.rs`: opening things where they live, as a click does (`open_here`,
//!   `open_link`), over a board read once.
//! - `engine/pass.rs`: an engine for one pass, for `--snapshot` and the command with no server.
//! - `engine/trouble.rs`: what goes wrong in the background (`Trouble`), and the board's
//!   notices.
//! - `engine/readers.rs`: the harnesses' readers as the engine drives them, and the process
//!   table they look at.
//! - `engine/reposcan.rs`: the repo scan: checkouts and their worktrees as seeds for lanes,
//!   and the reads macOS may hold.
//! - `engine/gitruns.rs`: git in the worktrees: the workers, the queue, what comes back.
//! - `engine/reload.rs`: what a change to config.toml has read again (`Reload`), and an
//!   account's folder as it appears.
//! - `engine/watch.rs`: the file watcher, and what a batch of changed paths calls for
//!   (`apply_fs`).
//! - `engine/records.rs`: what sessions' records show besides the sessions: who worked in a
//!   worktree nobody runs in, and the PRs, pushes, pages and Chrome tabs.
//! - `engine/polls.rs`: what's read in the background on a clock of its own: usage, team
//!   files, the accounts' settings, the terminals of starts.
//! - `engine/seen.rs`: state.json, what's done to sessions' marks (`on_raise`, `on_label`),
//!   and the marks forgotten once they're spent.
//! - `engine/todofile.rs`: todos.json as the engine holds and changes it.
//! - `engine/jevasks.rs`: what's asked of the decision models, and what's done with their
//!   answers.
//! - `engine/emblems.rs`: giving sessions and schedules their emblems.
//! - `engine/sessions.rs`: the board's sessions: what the records say with all the engine
//!   knows laid over it, a stage at a time (`laid_over`).
//! - `engine/publish.rs`: composing the board and publishing it (`compose`, `publish`,
//!   `board_hash`).
//! - `engine/guard.rs`: the thread under a guard, and what a fall of it comes to.
//! - This file: `Msg`; the `Engine`, its fields and its making (`start`, `Engine::new`); the
//!   first scan, and what's read again when config.toml changes or after a fall (`full_scan`,
//!   `reload`, `pick_up`); the loop (`run`) and its tick; config.toml (`load_config`) and the
//!   files of Codealong's own that are only read (`load_reviews`, `load_previews`…); and the
//!   marks that ask for a board (`mark_dirty`, `publish_for`).
//!
//! A part starts with `use super::*`, so the imports below serve them all, and what it makes
//! `pub` is named from here by the `pub use` lines. A method this file or another part calls
//! is `pub(super)`. The fields stay on `Engine`, whichever part works on them.
//!
//! Before adding to it:
//!
//! - A subsystem is a struct of its own with `on_*` methods the engine calls, as `GhPoll`
//!   (ghpoll.rs) is, its rules tested on made-up clocks: not more fields on `Engine` and another
//!   arm's worth of logic in `run`. src/conventions.test.ts holds this file and each part to
//!   what one reading holds, so new work goes in a module of its own, or in the part it's
//!   about.
//! - Work the engine waits on from another thread goes through `throttle::background`, which
//!   tells whoever started it that it's over however it ends (with nothing when it fell over or
//!   never started): the mark set for it is taken off there. A mark that only the work's own
//!   last line clears stays for good after a panic, and what waits on it never runs again.
//! - The model's rules (a session's status, a worktree's bay, the headlines) are board's, pure
//!   functions with tests: the engine gathers what they need and calls them. A status set
//!   after them here is counted by src/conventions.test.ts, and there should be no more.
//! - What goes wrong in the background is a `Trouble`, said as a notice until it goes right
//!   again. What Codealong does to a session is a request in actions.rs.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::board::{self, LaneSeed, ELSEWHERE};
use crate::chrome;
use crate::autoreview;
use crate::artifacts;
use crate::chrometabs;
use crate::prlinks;
use crate::teamfile;
use crate::training;
use crate::previews;
use crate::reusable;
use crate::origins;
use crate::suggestions;
use crate::tags;
use crate::config::{self, AccountCfg, Config, Theme};
use crate::detect;
use crate::editors;
use crate::ghpoll::{self, GhPoll, Now};
use crate::git;
use crate::harness;
use crate::github::{self, PrRaw};
use crate::held::{Held, HELD_WAIT};
use crate::jev;
use crate::todojev;
use crate::launch;
use crate::model::*;
use crate::perf;
use crate::procs;
use crate::repos::{self, Checkout};
use crate::search;
use crate::setup;
use crate::state::SeenState;
use crate::throttle::{self, Drops, GitQueue, Verdict};
use crate::todos::{self, TodoOp, TodoStore};
use crate::attachments;
use crate::usage;
use crate::util::{expand, file_name, home, mtime_ms, now_ms, parallel_map, tilde, DAY_MS};

const PUBLISH_EVERY: Duration = Duration::from_millis(300);
/// Claude usage is read this often; Codex usage updates with every Codex turn. Every 2 minutes,
/// three of four Claude accounts here failed at once and stayed failed through `USAGE_BACKOFF`
/// (2026-12-15), and limits counted over hours and weeks don't move enough to need it sooner.
const USAGE_EVERY: Duration = Duration::from_secs(5 * 60);
/// After the usage endpoint says to slow down.
const USAGE_BACKOFF: Duration = Duration::from_secs(10 * 60);
/// Reads out this long are said on the board: a slow disk is back by then.
const HELD_WARN_AFTER: Duration = Duration::from_secs(10);
/// Reads that land within this of each other are used by one scan.
const LANDED_QUIET: Duration = Duration::from_millis(150);

/// What `Msg::AttachBot` asks the engine to do with a session's explicit bot attachment.
pub enum BotAttachOp {
    Attach(String),
    Restore(crate::state::BotAttachPrev),
}

pub enum Msg {
    Fs(Vec<PathBuf>),
    /// The watcher dropped events under these folders, the ones it watches: what changed there
    /// isn't known (`Engine::on_dropped`).
    Dropped(Vec<PathBuf>),
    /// Git's word on a worktree, or none when its run fell over: the run is over either way.
    GitDone(PathBuf, Option<GitInfo>),
    /// A checkout-level git ref query finished (default-branch ahead/behind, remote commit match,
    /// or ref snapshot), or none when its run fell over (`engine/gitruns.rs`).
    CheckoutGitDone(PathBuf, Option<CheckoutResult>),
    /// Something GitHub was asked in the background came back (ghpoll.rs).
    Github(ghpoll::Event),
    /// What a repo's merged PRs came to, by its deployments (deploys.rs).
    Deploys(crate::deploys::Found),
    /// GitHub organization avatars fetched in the background (orgavatars.rs).
    OrgAvatars(Option<Vec<(String, crate::orgavatars::Outcome)>>),
    /// A repo cloned in the background for a PR that waits on your review, or not, or none when
    /// its work fell over (clones.rs).
    Cloned(crate::clones::ToClone, Option<crate::clones::Cloned>),
    RefreshGithub,
    /// A PR changed on GitHub at your hand: PRs are read again in full now.
    PrChanged,
    /// A PR you merged from Codealong, by its slug on the board and its number. The reply is the
    /// time of the board that shows it, published at once.
    Merged(String, u64, Sender<i64>),
    /// A PR you reviewed from Codealong, by its slug on the board and its number, with the
    /// verdict and the commit it was of where that isn't the PR's head (a draft's). The reply is
    /// the time of the board that shows it, published at once.
    Approved(String, u64, github::Verdict, Option<String>, Sender<i64>),
    /// Sessions marked seen, as of then (when it's taken, with none). With a reply, the time of
    /// the board that shows it, published at once.
    MarkSeen(Vec<String>, Option<i64>, Option<Sender<i64>>),
    /// Sessions to mark unread, and where to say when the board shows it.
    MarkUnread(Vec<String>, Option<Sender<i64>>),
    /// A session whose own agent marked the turn it's taking seen, with why (its time is the
    /// engine's). The reply is the time of the board that shows it, published at once.
    AgentSeen(String, AgentSeen, Sender<i64>),
    /// Sessions snoozed until then, or woken now with none. The reply is the time of the board
    /// that shows it, published at once.
    Snooze(Vec<String>, Option<i64>, Option<crate::model::SnoozeWake>, Sender<i64>),
    /// Sessions that need you set aside until their side conversations answer. The reply is the
    /// time of the board that shows it, published at once.
    Aside(Vec<String>, Sender<i64>),
    /// Reviews asked of you snoozed until then, by PR key, or woken now with none. The reply is
    /// the time of the board that shows it, published at once.
    SnoozeReviews(Vec<String>, Option<i64>, Option<crate::model::SnoozeWake>, Sender<i64>),
    /// Sessions quieted, or made heard again. The reply is the time of the board that shows it,
    /// published at once.
    Quiet(Vec<String>, bool, Sender<i64>),
    /// When a session was last seen (`SeenState::seen_at`).
    SeenAt(String, Sender<i64>),
    /// Labels put on sessions, by name or id, and taken off. The reply is the time of the board
    /// that shows it, published at once, or why it couldn't be done.
    Label(Vec<String>, Vec<String>, Vec<String>, Sender<std::result::Result<i64, String>>),
    /// Sessions put ahead of the rest, moved to the top, having paged you, on urgent work or Loud
    /// (`Raised::kind`), or with false, taken back; and who by and why (its time is the engine's).
    /// The reply is the time of the board that shows it, published at once, or why an agent's was
    /// turned down.
    Raise(Vec<String>, bool, Raised, Sender<Result<i64, String>>),
    /// How a session's page went, the one put ahead at that time, or none where it was called off or
    /// you answered it (`SeenState::page_went`).
    PageWent(String, i64, Option<crate::model::PageWent>),
    /// A session to move to another place once it's free, or to stay where it runs with none
    /// (placemove.rs). The reply is the time of the board that shows it.
    MoveWhenFree(String, Option<crate::start::Place>, Sender<i64>),
    /// Arms or disarms marking a session done once its current turn finishes without follow-up
    /// work (agentdone.rs). When `reply` is `Some`, sends the time of the board that shows it;
    /// `None` is fire-and-forget for callers running inside `emit` on the engine thread.
    SetDoneAfter(String, Option<crate::state::DoneAfterEntry>, Option<Sender<i64>>),
    /// Disarms `done_after` and records why a session stayed open for follow-up, or clears that
    /// note with none (agentdone.rs).
    SetDoneAfterKept(String, Option<crate::model::DoneAfterKept>),
    Pin(Vec<String>, bool, Sender<i64>),
    /// Helpers made sessions of your own. The reply is the time of the board that shows it,
    /// published at once.
    Own(Vec<String>, Sender<i64>),
    /// Explicit bot-helper ownership change (`SeenState::bot_helpers`): attach a session under a
    /// bot (returning the board time and prior marks for rollback) or restore prior marks on a
    /// failed wake/handoff write.
    AttachBot(String, BotAttachOp, Sender<(i64, crate::state::BotAttachPrev)>),
    /// A helper you sent a message to, or one an agent sent a message to (`SeenState::talking`).
    Talking(String, bool),
    /// The setup wizard was finished or skipped (setup.rs).
    SetupDone,
    /// suggestions.json just changed at a request here: the board is published again at once.
    /// The reply is the time of the board that shows it.
    Suggested(Sender<i64>),
    /// Lane path → session keys whose logs mention it, from the scan of that number
    /// (`Visitors::begin`).
    Visitors(u64, HashMap<PathBuf, Vec<String>>),
    /// Session key → the PRs its records show it made or changed, each with its first mark's
    /// time, and the branches they show it pushed to (prlinks.rs).
    PrMarks(prlinks::Marks, prlinks::Pushes),
    /// Session key → the pages on the web its records show it made or showed you, the latest
    /// first (artifacts.rs).
    Artifacts(artifacts::Made),
    /// Session key → the Chrome tabs its records show it drove, their profiles looked up, and
    /// Chrome's profiles (chrometabs.rs).
    ChromeUse(HashMap<String, chrometabs::Use>, Vec<chrome::Profile>),
    /// Calling session key → Aside session IDs found in its records (aside/child.rs).
    AsideLinks(HashMap<String, Vec<String>>),
    /// What a session's `codealong browser mcp` sent (devtools.rs): its key, which one sent it,
    /// and the pages it drove.
    BrowserPages(String, String, Vec<crate::devtools::Page>),
    /// The profile folder a session's Chrome tabs are in, looked up for the tab group it had
    /// then, and Chrome's profiles.
    ChromeProfile(String, Option<i64>, Option<String>, Vec<chrome::Profile>),
    RefreshUsage,
    /// How something Codealong does by itself in the background went (`Handle::went`): why it
    /// didn't work if it didn't, and which didn't if it was several.
    Went(Trouble, Option<String>),
    /// An internal supervisor/mutex fault for a named background automation (`Handle::automation_fault`),
    /// tracked apart from operational `Trouble` notices so recovery never clears delivery errors.
    AutomationFault(String, Option<String>),
    /// The PRs another of your devices runs a session on (nudges.rs `running_elsewhere`), and the
    /// ones a session is actively working on there (board/prs.rs `working_elsewhere`).
    RunningElsewhere(std::collections::BTreeSet<String>, std::collections::BTreeSet<String>),
    LinkedHelpers(Vec<(String, bool, i64)>),
    /// Your other machines that share automations, as their feeds said (shared.rs).
    Machines(crate::shared::Machines),
    /// Sessions started in tmux while the screen was locked shown in your terminal once it
    /// wasn't (launch.rs `show_unlocked`): which weren't and why if any, and whether the screen
    /// was locked again before they all were.
    ShownUnlocked(Option<String>, bool),
    /// A job of the automatic reviews went (autoreview.rs), and why it didn't if it didn't:
    /// reviews.json is read again at once.
    Reviewed(Option<autoreview::Said>),
    /// pr-links.json was changed from a window: read now, without waiting for the watcher.
    PrLinksChanged,
    /// The usage read that began then (ms) is over: what it read, or none when it fell over or
    /// never started.
    UsageDone(i64, Option<Vec<Usage>>),
    /// The tick's process table, listed off this thread (`list_processes`), or none when the
    /// listing fell over or never started.
    Processes(Option<procs::Listed>),
    /// The read of repos' team files is over (teamfile.rs): what it read, or none when it fell
    /// over or never started.
    TeamFiles(Option<Vec<teamfile::Answer>>),
    /// The read of the accounts' data settings is over (training.rs): what it read, or none when
    /// it fell over or never started.
    TrainingRead(Option<Vec<training::Training>>),
    /// The read of the boundary members' sign-ins is over (signin.rs): what it read, or none when
    /// it stopped partway.
    SignInsRead(Option<Vec<crate::signin::SignIn>>),
    /// One account's data setting, read again after Codealong turned training off, for the
    /// account the turn-off began on (`accountpoll::identity`).
    TrainingOne(String, training::Training),
    /// The background read of accounts' local privacy settings (config files + batched login-shell
    /// env) finished.
    LocalPrivacyRead(Option<Vec<training::LocalPrivacy>>),
    /// One account's local privacy settings, read again after Codealong fixed them, for the
    /// account the fix began on (`accountpoll::identity`).
    LocalPrivacyOne(String, training::LocalPrivacy),
    /// `[privacy] level` was changed in Settings: apply immediately without waiting for the config
    /// watcher.
    SetPrivacyLevel(config::PrivacyLevel),
    /// The read of the accounts' limit resets is over (resets.rs): what it read, or none when it
    /// fell over or never started.
    ResetsRead(Option<Vec<crate::resets::Resets>>),
    /// One account's resets, read again after Codealong used one, for the account the use began
    /// on (`accountpoll::identity`).
    ResetsOne(String, crate::resets::Resets),
    /// What's to become of an account's reset that's about to expire changed (expiring.rs): you
    /// said to let it go, or Codealong used it.
    ExpiringChanged,
    /// The read of the accounts' command lines is over (cliversion.rs): what it read, or none when
    /// it fell over or never started.
    CliVersionsRead(Option<Vec<crate::cliversion::CliVersion>>),
    /// One account's command line, read again after Codealong updated it, for the account it was
    /// read for (`accountpoll::identity`).
    CliVersionOne(String, crate::cliversion::CliVersion),
    /// The read of the accounts' MCP servers is over (mcp.rs): what it read, or none when it fell
    /// over or never started.
    McpRead(Option<Vec<crate::mcp::Mcp>>),
    /// Marks one account's MCP servers due for reread on the engine's bounded `AccountPoll`
    /// after Codealong updated its MCP config (e.g. `setup_chrome`).
    RereadMcp(String),
    /// The background read of accounts' defaults (mode, model, effort, start place) finished.
    AccountDefaultsRead(Option<Vec<crate::model::AccountDefaults>>),
    /// One account's defaults, read again right after Codealong changed one (`set_account_default`).
    AccountDefaultsOne(String, crate::model::AccountDefaults),
    /// The read of the terminals of starts that wait for their session is over (starting.rs
    /// `read`): what each showed, or none when it fell over or never started.
    Screens(Option<Vec<crate::starting::Found>>),
    /// The poll of `[apps.session_target]`'s socket for hosted sessions is over
    /// (`session_target::query_sessions`), or none when it fell over or never started.
    TargetSessions(Option<crate::session_target::PollResult>),
    /// What the terminal of the start made then waited on was just answered (starting.rs
    /// `answer`): it's read again at the next look.
    StartAnswered(i64),
    /// A session's emblem was drawn, or why it wasn't (emblems.rs `draw`): the kept picture's
    /// name and what it shows.
    EmblemDrawn(String, std::result::Result<(String, String), String>),
    /// A picture picked for a bot in its settings is its face (calls.rs `bot_op`), by its id.
    BotFace(String, crate::emblems::DrawnFace),
    /// A session is given an emblem by hand, or with none has the one Codealong gives it back
    /// (`codealong session emblem`, emblems.rs `Store::give`), or with no change at all is only
    /// asked about; answered with the time of the board that shows it and whether its emblem is
    /// one given by hand.
    GiveEmblem(String, Option<Option<crate::emblems::Given>>, std::sync::mpsc::Sender<(i64, bool)>),
    /// A session's emblem is to be drawn now, as asked in words or with none (`codealong session
    /// emblem --draw`): answered once it's drawn and shown, or with why it wasn't.
    DrawGiven(String, Option<String>, std::sync::mpsc::Sender<std::result::Result<i64, String>>),
    /// That drawing, done: the session, the words, what was drawn or why not, and who waits.
    GivenDrawn(String, Option<String>, std::result::Result<(String, String), String>, std::sync::mpsc::Sender<std::result::Result<i64, String>>),
    /// A harness's reader has something new that it read off this thread (`harness::Wake`).
    Read,
    /// The full pinned list, in order.
    SetPinned(Vec<String>),
    /// The full list of pinned worktrees (lane ids), in order.
    SetPinnedWorktrees(Vec<String>),
    /// The full list of pinned PRs (`owner/name#number`), in order.
    SetPinnedPrs(Vec<String>),
    /// Sessions archived (true) or unarchived from Codealong; Codex has already done its part,
    /// but for the ones in the set, which it wouldn't archive just then (`Adapter::archive`).
    /// The reply is the time of the board that shows them, published at once.
    SetArchived(Vec<String>, bool, HashSet<String>, Sender<i64>),
    /// Sessions just archived by Mark as done, which keeps what was made for them a while
    /// (`SeenState::mark_done`): Done until that's gone. The reply is the time of the board that
    /// shows them, published at once. True when the session that started them did it, not you.
    MarkDone(Vec<String>, bool, Sender<i64>),
    /// Which sessions marked done have a worktree the sweep hasn't removed yet, and why it keeps
    /// it (`worktree_sweep::Waiting`): they're Done past their days until it has.
    DoneWaiting(crate::worktree_sweep::Waiting),
    /// A session of this harness was deleted where it keeps it (actions/done.rs `Leave::Delete`):
    /// its reader reads its archive again, which still held it.
    Deleted(Harness),
    /// The theme, already saved to config.toml.
    SetTheme(Theme),
    /// The board windows' zoom, already saved to config.toml.
    SetZoom(u32),
    /// Sent every second while the perf log is on, to be run as it's read: how late that is is
    /// the engine's lag (`perf::watch_engine`).
    Ping(perf::Probe),
    /// A change to a todo or to the labels, with the version a phone edited when it sent one.
    /// The reply is the time of the board that shows it.
    Todo(TodoOp, Option<todos::Expected>, Sender<std::result::Result<i64, String>>),
    /// A session started from todos (one, or several on one prompt): its worktree (none for a
    /// new one), and the session's key when Codealong chose its ID, or the start to wait for.
    TodoStarted { ids: Vec<String>, lane: Option<String>, session: Option<String>, pending: Option<todos::PendingStart> },
    /// A decision model's answer to a question the engine asked (`ask_jev`), by the id it was
    /// asked under.
    JevDone(String, std::result::Result<serde_json::Value, String>),
    /// "Looks done" was wrong for this todo, for now.
    DismissTodoHint(String),
    /// A session Codealong runs changed in a way the board shows (acp.rs).
    Hosted,
    /// A side conversation was asked, answered, ended, closed or forgotten (side.rs `glances`).
    Sides,
    /// A terminal of Codealong's own opened, closed or changed in a way the board lists
    /// (terminals.rs `glances`).
    Terminals,
    /// A listening started, ended, or has something new to say of itself (listen.rs `glances`).
    Listenings,
    /// What teammates' agents ask you about PRs changed (sharing/network/requests.rs `open`).
    TeamAsks,
    /// A read of a folder's files came back after the scan that asked for it went on (held.rs).
    Landed,
    /// A background repo scan finished (`engine/reposcan.rs`), or none when it fell over or its
    /// thread couldn't start.
    Repos(u64, Option<Box<RepoScan>>),
    /// The servers listening in worktrees changed (previews.rs).
    Servers(Vec<previews::Server>),
    /// A worktree's preview URL was set or cleared; the reply is the time of the board that
    /// shows it.
    Previews(Sender<i64>),
    /// A worktree was marked reusable or not; the reply is the time of the board that shows it.
    Reusable(Sender<i64>),
    /// Files a window's change just wrote (a session renamed in its harness's record), read now
    /// rather than when the watcher says. The reply is the time of the board that shows it,
    /// published at once.
    Reread(Vec<PathBuf>, Sender<i64>),
    /// A PR the board doesn't list, as GitHub has it, to match to worktrees and sessions for a
    /// link to it (`board::pr_card`): the repo as the link names it, the PR, and who `gh` is.
    PrCard(String, PrRaw, Option<String>, Sender<PrItem>),
    /// Starts or advances a move handover `(from -> copy)` under the Engine's single leg owner:
    /// persists or updates the durable leg FIRST, drains its chain in order, publishes, and tells
    /// synchronous `Handle::hand_over` whether it owns running `archive_in_harness` (`HandOverStart`).
    BeginHandOver { from: String, copy: String, leg_id: Option<u64>, was_pinned: bool, reply: Sender<handover::HandOverStart> },
    /// Verifies that `op_id` is still the active durable `ArchiveIntent` for `key`.
    VerifyArchiveOp { key: String, op_id: u64, reply: Sender<bool> },
    /// Finishes executing one durable `ArchiveIntent` (shared by synchronous
    /// `Handle::hand_over_leg` and background `throttle::background` recovery workers).
    FinishArchiveOp { key: String, op_id: u64, outcome: handover::ArchiveOpOutcome, publish_now: bool, reply: Option<Sender<i64>> },
    /// Releases an in-flight archive-op claim when a worker panics or fails to start.
    ReleaseArchiveOp { key: String, op_id: u64 },
}

/// The board before the first scan has finished: loading, with the theme, zoom, glass, shortcuts
/// and experiments config.toml has, so windows open in them. The app's copy starts from it too, until
/// the server's first board comes (view.rs).
pub fn starting_board() -> Board {
    let cfg = config::current().unwrap_or_default();
    starting_board_from(&cfg)
}

fn starting_board_from(cfg: &Config) -> Board {
    let shortcuts = cfg.shortcuts_in_use();
    Board {
        loading: true,
        github_prs_loading: true,
        theme: cfg.appearance.theme,
        zoom: cfg.appearance.zoom,
        glass: cfg.appearance.glass,
        show_keys: cfg.appearance.show_keys,
        tools: cfg.appearance.tools,
        experimental: cfg.experimental.clone(),
        quick_shortcut: shortcuts.quick_panel,
        chat_shortcut: shortcuts.chat,
        waiting_shortcut: shortcuts.waiting,
        improve_shortcut: shortcuts.improve,
        main_window_shortcut: shortcuts.main_window,
        talk_shortcut: shortcuts.talk,
        talk_orchestrator_shortcut: shortcuts.talk_orchestrator,
        listen_shortcut: shortcuts.listen,
        ..Default::default()
    }
}

pub fn start(emit: impl Fn(&Arc<Board>) + Send + 'static) -> Handle {
    let (tx, rx) = channel();
    let published = Arc::new(RwLock::new(Published {
        board: Arc::new(starting_board()),
        archived: Arc::default(),
        done_after: Arc::default(),
    }));
    let terminal_use = crate::stale::lists_tabs().then(|| Arc::new(Mutex::new(crate::stale::Uses::load())));
    let handle = Handle {
        tx: tx.clone(),
        published: published.clone(),
        terminal_use: terminal_use.clone(),
        elsewhere: Arc::default(),
        #[cfg(test)]
        in_memory: false,
    };
    let ping = tx.clone();
    perf::watch_engine(move |probe| ping.send(Msg::Ping(probe)).is_ok());
    std::thread::Builder::new()
        .name(perf::ENGINE_THREAD.into())
        .spawn(move || {
            // Every change waits on this thread to reach the windows, and its own work is small
            // (a few percent of a core). In the utility class it waited behind the agents' builds:
            // at a load of 30 to 130 on ten cores, 15 to 40 s, while composing a board took 66 ms
            // (2026-10-20). Git, the heavy part, keeps to its own utility threads.
            crate::os::system::user_initiated_thread();
            crate::detect::never_wait_for_shell();
            let back = tx.clone();
            // The engine's making is watched too: a panic in it (a thread it starts that the OS
            // has no room for) left the socket answering a board that never loads. There's no
            // engine to carry on with, so it's the host's to act on at once.
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                let mut engine = Engine::new(Box::new(emit), tx, published);
                engine.terminal_use = terminal_use;
                engine.github.keep_heads_in(github::heads_file());
                engine.git_kept = gitkept::GitKept::in_cache();
                engine.servers = previews::watch(move |servers| back.send(Msg::Servers(servers)).is_ok());
                engine
            }));
            match made {
                Ok(mut engine) => guard::run_guarded(&mut engine, &rx),
                Err(panic) => guard::give_up(&format!("it couldn't be made: {}", crate::carryon::panic_words(panic.as_ref())), false),
            }
        })
        .expect("engine thread");
    handle
}

/// What's done about a fall of the engine's thread: its first scan and its loop run under
/// `guard::run_guarded`, and a host says what an engine that can't get going comes to with
/// `when_spent`.
mod guard;
pub use guard::when_spent;

// The engine's parts, a file a subject (the header maps them). Each starts with `use super::*`,
// so the imports above serve them all; what a part makes `pub` is named from here, and what
// this file or another part calls of one is `pub(super)`.
mod emblems;
mod gitkept;
mod gitruns;
mod handle;
mod handover;
pub(crate) use handover::{escalates_permissions, escalates_permissions_detailed, Escalation, SourceBypass};
mod jevasks;
mod open;
mod pass;
mod polls;
mod publish;
mod readers;
mod records;
mod reload;
mod reposcan;
mod seen;
mod sessions;
mod todofile;
mod trouble;
mod watch;
use gitruns::*;
pub use gitruns::CheckoutResult;
pub(crate) use sessions::resolve_helper_parent;
use reload::Reload;
pub use handle::*;
pub use open::*;
pub use pass::*;
use records::*;
pub(crate) use reposcan::*;
pub use reposcan::RepoScan;
pub use trouble::*;
// What only tests outside its part name.
#[cfg(test)]
#[cfg(test)]
pub(crate) use publish::board_hash;
#[cfg(test)]
use watch::is_noise;

/// One consistent published generation of the live `Board` and its extracted `ArchivedIndex`,
/// swapped atomically under a single `RwLock` so readers inspecting both live and archived
/// sessions never observe a session missing from both during archive/unarchive transitions.
#[derive(Clone, Default)]
pub(super) struct Published {
    pub board: Arc<Board>,
    pub archived: Arc<crate::archived::ArchivedIndex>,
    pub done_after: Arc<HashMap<String, crate::state::DoneAfterEntry>>,
}

struct Engine {
    emit: Box<dyn Fn(&Arc<Board>) + Send>,
    tx: Sender<Msg>,
    published: Arc<RwLock<Published>>,
    /// Hash and monotonic revision of `archived`, bumped only when archived sessions change.
    last_archived_hash: u64,
    archived_rev: u64,
    cfg: Config,
    /// config.toml as last read or written (`None` when there was none or it didn't read), so an
    /// edit the watcher didn't hear can be told from what's loaded.
    config_text: Option<String>,
    /// What's going wrong in the background, each with why, until it goes right again.
    troubles: BTreeMap<Trouble, String>,
    /// Internal supervisor/mutex faults keyed by automation name (`automate::Supervisor`, `serve.rs`),
    /// kept apart from `troubles` so supervisor recovery never clears a worker's delivery notice.
    automation_faults: BTreeMap<String, String>,
    /// How often the engine's thread has fallen over and been carried on (`run_guarded`).
    fell: u32,
    /// A board has gone out since this was last asked (`run_guarded` asks at each fall): what
    /// tells an engine doing its work from one that can't get going.
    passed: bool,
    /// The first scan has gone through, once: this engine worked, whatever became of it after.
    got_going: bool,
    /// config.toml as read is applied whole, with everything that hangs off the settings read
    /// again where it needed to be: false from when `load_config` starts until what called it
    /// is done (`full_scan`, `reload`, `read_again`), and so after a fall partway through,
    /// when what's applied is neither the old settings nor the new.
    config_settled: bool,
    seen: SeenState,
    /// state.json is there but doesn't read: the engine runs on what it has in memory (a first
    /// run's state at launch) and writes nothing over the file until it's fixed or deleted.
    state_unreadable: bool,
    /// Todos and labels, as in todos.json.
    todos: TodoStore,
    /// todos.json as last read or written, so the watcher can tell someone else's edit from ours.
    todos_text: String,
    /// todos.json is there but doesn't read as a todo list: nothing is written over it, and
    /// changes are turned away, until it's fixed or deleted.
    todos_unreadable: bool,
    checkouts: Vec<(String, Checkout)>,
    seeds: Vec<LaneSeed>,
    /// `<main>/.git/worktrees/<name>` → the linked worktree's path.
    gitdir_to_lane: HashMap<PathBuf, PathBuf>,
    ignores: HashMap<PathBuf, Gitignore>,
    /// Each harness's sessions as its files last said (`harness::Reader`), in the adapters' order.
    readers: Vec<Box<dyn harness::Reader>>,
    /// The repo scan's reads of files in folders it doesn't own, which macOS can hold.
    reads: RepoReads,
    /// Coordinates off-thread repo rescans (`engine/reposcan.rs`).
    reposcan: RepoScanner,
    /// When a held read last landed: the repos are read again once they stop landing.
    landed_at: Option<Instant>,
    /// Worktrees whose files the last scan couldn't read. Git would wait on them too, so it
    /// runs there once a scan has read them.
    held_worktrees: HashSet<PathBuf>,
    /// Hash of the last published board, to skip publishing when nothing changed.
    last_hash: u64,
    /// The last published board's number (`Board::rev`).
    rev: u64,
    /// What asked for a publish since the last, for the perf log to say when one changed
    /// nothing. Kept only while the log is on.
    asked_by: BTreeSet<String>,
    /// Sessions from other lanes whose logs show they worked in a worktree.
    visitors: Visitors,
    /// What to look for in logs: (lane path, text that identifies it, when it was made).
    needles: Vec<(PathBuf, String, i64)>,
    /// Session key → the PRs its records show it made or changed, each with its first mark's time.
    pr_marks: prlinks::Marks,
    /// Session key → the branches its records show it pushed to, each push with its time.
    pr_pushes: prlinks::Pushes,
    /// Session key → the pages on the web its records show it made or showed you, the latest
    /// first (artifacts.rs).
    artifacts: artifacts::Made,
    /// The records read whole for those, the PRs and the Chrome tabs (`scan_pr_marks`,
    /// `read_found_logs`): from then on only their new lines are.
    logs_read: HashSet<PathBuf>,
    /// Session key → the Chrome tabs its records show it drove (chrometabs.rs).
    chrome_use: HashMap<String, chrometabs::Use>,
    /// Session key → the pages it drove through Chrome DevTools MCP, as browser-pages.json keeps
    /// them (devtools.rs).
    browser_pages: crate::devtools::Store,
    /// Calling session key → Aside session IDs referenced by its records (aside/child.rs).
    aside_links: HashMap<String, Vec<String>>,
    /// A headless run's key → the session that started it (`with_run_origins`), found while its
    /// process runs and kept after, while it's on the board, and written to origins.json once
    /// its process has ended (`keep_run_origins`). Learned as the board is composed, which only
    /// reads the engine, so behind a lock.
    run_origins: Mutex<HashMap<String, String>>,
    /// An Aside session's key → the coding session that started it (`aside::child::link`), kept
    /// across ticks after the `aside` CLI process exits and written to origins.json when idle.
    helper_origins: Mutex<HashMap<String, String>>,
    /// Chrome's profiles, as of the last lookup of a session's.
    chrome_profiles: Vec<chrome::Profile>,
    /// Session key → the tab group its profile was last looked up for, and when.
    chrome_lookups: HashMap<String, (Option<i64>, Instant)>,
    /// Links to PRs made or taken away by hand (`pr-links.json`).
    pr_store: prlinks::LinkStore,
    /// Where the automatic reviews stand (`reviews.json`), for the PRs' cards; autoreview.rs
    /// keeps the file.
    reviews: autoreview::Store,
    /// Identity, size and mtime of `reviews.json` when `load_reviews` last read it, so
    /// `full_scan`'s post-watch check skips re-parsing it when nothing wrote it meanwhile.
    reviews_stamp: Option<ReviewsStamp>,
    /// Why an automatic review couldn't be started or posted, until a later one goes.
    review_warning: Option<autoreview::Said>,
    /// The schedules (`schedules.json`) and what's happened to them (`schedule-runs.json`), as
    /// last read, for the Schedules view; the scheduler (schedules/runner.rs) keeps the runs.
    schedules: crate::schedules::File,
    schedule_runs: crate::schedules::Runs,
    /// Session keys kept loaded past `WINDOW_MS` by unfinished `To::Session` schedules, refreshed
    /// whenever schedules or their runs reload (`load_schedules`).
    scheduled_targets: HashSet<String>,
    /// The bots (`bots.json`), as last read: the scheduler runs them as schedules of their own.
    bots: crate::bots::File,
    /// Each bot's open asks to you, oldest first, by the bot's id (bots/voice.rs `open_asks`),
    /// read again as its conversation changes (engine/watch.rs): puts the bot's session in Needs you.
    bot_asks: HashMap<String, Vec<crate::bots::voice::OpenAsk>>,
    /// Each bot's sessions, by number, whose last turn you didn't start (bots/voice.rs `silent`),
    /// by the bot's id, read with its asks: what such a turn's last words ask isn't asked of you.
    bot_silent: HashMap<String, HashSet<u32>>,
    /// When you last wrote to or answered each bot, and how often you do (bots/voice.rs `wrote`), by
    /// the bot's id: ends a bot's snooze when you take it up, even across session rotation, and has
    /// the quick panel offer a prompt to the ones you write to.
    bot_wrote: HashMap<String, codealong_peer::bots::BotWrote>,
    /// Why one of those files doesn't read, while it doesn't.
    schedules_problem: Option<String>,
    /// Worktrees' preview URLs (`previews.json`) and the servers in their folders.
    previews: board::Previews,
    /// Worktrees marked reusable or not by hand (`worktrees.json`), by path.
    reusable: HashMap<String, bool>,
    /// The PRs another of your devices runs a session on (`Handle::peer_lanes`).
    running_elsewhere: std::collections::BTreeSet<String>,
    /// Reporting helpers on linked workers, as parent, waiting on user and since.
    linked_helpers: Vec<(String, bool, i64)>,
    /// The PRs a session on another online device is actively working on (`Handle::peer_lanes`).
    working_elsewhere: std::collections::BTreeSet<String>,
    /// PRs (`prlinks::pr_key`) merged through Codealong's own merge box (`Msg::Merged`), with when,
    /// so merge nudges don't mistake your click for the agent merging it.
    merged_here: HashMap<String, i64>,
    /// Your machines that share automations (`Handle::peer_machines`).
    machines: std::sync::Arc<crate::shared::Machines>,
    /// The files changed in the background whose last change couldn't be made, by name with
    /// why (`store::problems`), as of the last board.
    store_warnings: Vec<(String, String)>,
    /// The thread that finds servers, told which worktrees to look in; none in a snapshot.
    servers: Option<previews::Watcher>,
    git: HashMap<PathBuf, GitInfo>,
    git_jobs: Sender<GitJob>,
    /// Which worktrees git runs in, and which wait their turn (see throttle.rs).
    git_queue: GitQueue<PathBuf>,
    /// Per-checkout ref state and checkout-level git job coordination (`engine/gitruns.rs`).
    checkout_refs: CheckoutRefs,
    /// What events the watcher dropped call for (throttle.rs `Drops`).
    drops: Drops<PathBuf>,
    /// What git said of the idle worktrees, for the next server (engine/gitkept.rs).
    git_kept: gitkept::GitKept,
    /// Checkout root → default branch ref (`origin/main`).
    default_branch: HashMap<PathBuf, Option<String>>,
    lane_base: HashMap<PathBuf, Option<String>>,
    /// Lane path → the main checkout it belongs to.
    lane_checkout: HashMap<PathBuf, PathBuf>,
    /// The checkouts of Codealong's source the scan found, in a project or not: each one's main
    /// checkout and identity (`github.com/owner/name`).
    codealong_sources: Vec<(PathBuf, Option<String>)>,
    /// GitHub as the engine has it: the PRs read, when it's asked again, and what it calls each
    /// repo now (ghpoll.rs).
    github: GhPoll,
    /// Which merged PRs are deployed, by their repos' deployments (deploys.rs).
    deploys: crate::deploys::Deploys,
    /// Cached GitHub organization avatars for projects (orgavatars.rs).
    org_avatars: crate::orgavatars::OrgAvatars,
    /// The repos cloned for PRs that wait on your review in repos with no checkout here
    /// (clones.rs).
    clones: crate::clones::Clones,
    /// An engine for one pass (`--snapshot`, the command without the app): it's gone before
    /// what it would ask in the background comes back.
    passing: bool,
    /// The file watcher's streams (engine/watch.rs).
    streams: Vec<watch::WatchStream>,
    /// Account folders that didn't exist at the last watch: a new account before sign-in.
    missing_homes: Vec<PathBuf>,
    /// Usage by account for the harnesses whose usage is asked for in the background
    /// (`Adapter::polls_usage`), from the last read.
    usage: HashMap<String, Usage>,
    /// When the latest read of each account that isn't signed in began, for those that latest read
    /// found so (`SignedOut::read_out`).
    signed_out_reads: HashMap<String, i64>,
    usage_inflight: bool,
    usage_last: Option<Instant>,
    usage_backoff: bool,
    /// The processes last listed (`list_processes`), for every look the readers take, so none
    /// of them runs `ps` on this thread. None until the first scan lists them.
    processes: Option<Arc<procs::Listed>>,
    /// A tick's process table is being listed.
    processes_inflight: bool,
    /// When to look for sessions that wait for a tab of your terminal (`launch::show_unlocked`).
    tab_looks: launch::TabLooks,
    /// How busy this machine is (load.rs), read every half a minute.
    load: crate::load::Reading,
    /// When each terminal tab was last used, a redraw of every tab not counted, for Close stale
    /// terminals (`stale::Uses`), shared with the handle. Only the app's engine keeps it and
    /// writes it; a snapshot's or a test's has none.
    terminal_use: Option<Arc<Mutex<crate::stale::Uses>>>,
    /// Each repo's team settings, `.codealong/config.toml` on its branches (teamfile.rs).
    team_files: teamfile::TeamFiles,
    /// Whether each account's provider may train on it (training.rs).
    training: training::TrainingPoll,
    /// Cached local privacy settings per account, read off this thread (training.rs).
    local_privacy: training::LocalPrivacyPoll,
    /// Metadata stamp of accounts' local privacy files so hand-edits schedule a background reread.
    privacy_stamp: training::LocalStamp,
    /// The limit resets each account holds (resets.rs).
    resets: crate::resets::ResetPoll,
    /// Whether each account's command line is the newest there is (cliversion.rs).
    cli_versions: crate::cliversion::CliPoll,
    /// The boundary groups' members' sign-ins (signin.rs).
    sign_ins: crate::signin::SignInPoll,
    /// The MCP servers each account's agents have (mcp.rs).
    mcp: crate::mcp::McpPoll,
    /// Cached default mode, model, effort and start place per account (`account_defaults.rs`).
    account_defaults: crate::accountpoll::AccountPoll<crate::model::AccountDefaults>,
    /// Metadata stamp of accounts' native settings files so external edits schedule a reread.
    defaults_stamp: BTreeMap<String, Vec<crate::account_defaults::FileStamp>>,
    /// What the terminals of starts waiting for their session show (starting.rs).
    screens: crate::starting::Screens,
    /// Polls `[apps.session_target]`'s socket for native sessions hosted by that app.
    target_poll: crate::session_target::TargetPoll,
    dirty: bool,
    /// Only git results changed since the last publish; they go out in batches.
    dirty_git: bool,
    loading: bool,
    last_publish: Option<Instant>,
    perf: perf::Counters,
    /// Questions for decision models go to their own thread (decisions.rs); answers come back as
    /// `Msg::JevDone`.
    jev_jobs: Sender<crate::decisions::Job>,
    /// Ids asked and not answered yet, so nothing is asked twice at once.
    jev_pending: HashSet<String>,
    /// What Jev was asked about todos and said (todojev.rs), kept in jev-todos.json.
    jev_todos: todojev::Memory,
    /// Todo id → the signature its "looks done" question was asked at and what it's based on,
    /// while it's out.
    jev_done_asking: HashMap<String, (String, String)>,
    /// Session key → the todo ids its link question's options stand for, while it's out.
    jev_link_asking: HashMap<String, Vec<String>>,
    /// jev-todos.json has been read: the first look reads it.
    jev_todos_loaded: bool,
    /// When a todo question last failed (no key, TypeSafe down): nothing more is asked for a while.
    jev_todos_failed: Option<Instant>,
    /// Jev's reads of sessions, by the moment each was asked about (insights.rs).
    insights: crate::insights::Store,
    /// Turns that just ended, waiting with what's working for Jev's read of their reply.
    read_holds: crate::insights::ReadHolds,
    /// A session's key → when a board last had it waiting on you (`with_stalled_turns`), as the
    /// board is composed, which only reads the engine, so behind a lock.
    waited_on_you: Mutex<HashMap<String, i64>>,
    /// The sessions marked done whose worktree the sweep hasn't removed yet (worktree_sweep.rs),
    /// for what's kept of them (`board::apply_done`).
    done_waiting: crate::worktree_sweep::Waiting,
    /// Tracks retry backoff, in-flight archive workers, and unpersisted-move flush pacing for
    /// move handovers (`engine/handover.rs`).
    handovers: handover::HandoverTracker,
    /// Each session's emblem: the emoji Jev picked or the picture drawn for it (emblems.rs).
    emblems: crate::emblems::Store,
}

impl Engine {
    fn new(emit: Box<dyn Fn(&Arc<Board>) + Send>, tx: Sender<Msg>, published: Arc<RwLock<Published>>) -> Engine {
        let git_jobs = spawn_git_workers(tx.clone());
        let reads = RepoReads::new(&tx);
        let back = tx.clone();
        let github = GhPoll::new(Arc::new(move |event| {
            let _ = back.send(Msg::Github(event));
        }));
        let back = tx.clone();
        let deploys = crate::deploys::Deploys::new(Arc::new(move |found| {
            let _ = back.send(Msg::Deploys(found));
        }));
        let back = tx.clone();
        let jev_jobs = crate::decisions::worker(move |id, answer| {
            let _ = back.send(Msg::JevDone(id, answer));
        });
        let back = Mutex::new(tx.clone());
        let wake: harness::Wake = Arc::new(move || {
            if let Ok(back) = back.lock() {
                let _ = back.send(Msg::Read);
            }
        });
        Engine {
            emit,
            tx,
            published,
            last_archived_hash: 0,
            archived_rev: 0,
            cfg: Config::default(),
            config_text: None,
            troubles: BTreeMap::new(),
            automation_faults: BTreeMap::new(),
            fell: 0,
            passed: false,
            got_going: false,
            config_settled: false,
            seen: SeenState::default(),
            state_unreadable: false,
            todos: TodoStore::default(),
            todos_text: String::new(),
            todos_unreadable: false,
            checkouts: Vec::new(),
            seeds: Vec::new(),
            gitdir_to_lane: HashMap::new(),
            ignores: HashMap::new(),
            readers: harness::readers(&wake),
            reads,
            reposcan: RepoScanner::default(),
            landed_at: None,
            held_worktrees: HashSet::new(),
            last_hash: 0,
            rev: 0,
            asked_by: BTreeSet::new(),
            visitors: Visitors::default(),
            needles: Vec::new(),
            pr_marks: HashMap::new(),
            pr_pushes: HashMap::new(),
            artifacts: HashMap::new(),
            logs_read: HashSet::new(),
            chrome_use: HashMap::new(),
            browser_pages: if crate::os::in_tests() { Default::default() } else { crate::devtools::load() },
            aside_links: HashMap::new(),
            run_origins: Mutex::default(),
            helper_origins: Mutex::default(),
            chrome_profiles: Vec::new(),
            chrome_lookups: HashMap::new(),
            pr_store: prlinks::LinkStore::default(),
            reviews: autoreview::Store::default(),
            reviews_stamp: None,
            review_warning: None,
            schedules: crate::schedules::File::default(),
            schedule_runs: crate::schedules::Runs::default(),
            scheduled_targets: HashSet::new(),
            bots: crate::bots::File::default(),
            bot_asks: HashMap::new(),
            bot_silent: HashMap::new(),
            bot_wrote: HashMap::new(),
            schedules_problem: None,
            previews: board::Previews::default(),
            reusable: HashMap::new(),
            running_elsewhere: Default::default(),
            linked_helpers: Vec::new(),
            working_elsewhere: Default::default(),
            merged_here: HashMap::new(),
            machines: Default::default(),
            store_warnings: Vec::new(),
            servers: None,
            git: HashMap::new(),
            git_jobs,
            git_queue: GitQueue::default(),
            checkout_refs: CheckoutRefs::default(),
            drops: Drops::default(),
            git_kept: gitkept::GitKept::default(),
            default_branch: HashMap::new(),
            lane_base: HashMap::new(),
            lane_checkout: HashMap::new(),
            codealong_sources: Vec::new(),
            github,
            deploys,
            org_avatars: crate::orgavatars::OrgAvatars::new(if crate::os::in_tests() { PathBuf::new() } else { config::cache_dir().join("org-avatars") }),
            clones: crate::clones::Clones::default(),
            passing: false,
            streams: Vec::new(),
            missing_homes: Vec::new(),
            usage: HashMap::new(),
            signed_out_reads: HashMap::new(),
            usage_inflight: false,
            usage_last: None,
            usage_backoff: false,
            processes: None,
            processes_inflight: false,
            tab_looks: launch::TabLooks::default(),
            load: crate::load::Reading::default(),
            terminal_use: None,
            team_files: teamfile::TeamFiles::default(),
            training: training::TrainingPoll::default(),
            local_privacy: training::LocalPrivacyPoll::default(),
            privacy_stamp: training::LocalStamp::default(),
            resets: crate::resets::ResetPoll::default(),
            cli_versions: crate::cliversion::CliPoll::default(),
            sign_ins: crate::signin::SignInPoll::default(),
            mcp: crate::mcp::McpPoll::default(),
            account_defaults: crate::accountpoll::AccountPoll::default(),
            defaults_stamp: BTreeMap::new(),
            screens: crate::starting::Screens::default(),
            target_poll: crate::session_target::TargetPoll::default(),
            dirty: false,
            loading: true,
            dirty_git: false,
            last_publish: None,
            perf: perf::Counters::default(),
            jev_jobs,
            jev_pending: HashSet::new(),
            jev_todos: todojev::Memory::default(),
            jev_done_asking: HashMap::new(),
            jev_link_asking: HashMap::new(),
            jev_todos_loaded: false,
            jev_todos_failed: None,
            insights: crate::insights::Store::load(),
            read_holds: crate::insights::ReadHolds::default(),
            waited_on_you: Mutex::default(),
            done_waiting: crate::worktree_sweep::waiting_now(),
            handovers: handover::HandoverTracker::default(),
            emblems: crate::emblems::Store::load(),
        }
    }

    fn full_scan(&mut self) {
        self.load_config();
        crate::session_target::load_cached();
        self.load_state();
        self.migrate_queue_merges();
        // From the first board on, and for `keep_last_good` should the first read be turned away.
        self.usage = usage::kept(&self.cfg.accounts, now_ms());
        self.remember_accounts();
        self.save_state();
        self.load_todos();
        // Before `scan_sessions`: active `To::Session` targets stay loaded past `WINDOW_MS`.
        self.load_schedules();
        // Only after reading every source of kept images. An unreadable file would make its
        // pictures look unused.
        if let (false, None, Some(pictures)) = (self.todos_unreadable, self.trouble(Trouble::Config), self.emblems.pictures()) {
            let icons = self.cfg.projects.iter().filter_map(|p| p.icon.as_ref()).flat_map(|i| i.files()).map(|name| format!("{}{name}", attachments::IMAGES));
            let texts: Vec<String> = self.todos.todos.iter().map(|t| t.description.clone()).chain(pictures).chain(icons).collect();
            let _ = std::thread::Builder::new().name("codealong-attachments".into()).spawn(move || {
                attachments::collect_garbage(&texts.iter().map(String::as_str).collect::<Vec<_>>());
            });
        }
        self.scan_sessions();
        self.load_repos();
        // Before the first board: it says which sessions are automatic reviews (`with_origins`),
        // which their rounds carry on after a restart and reconnect.rs mustn't. Checked again
        // below once the watcher runs, and re-read only if the file changed meanwhile.
        self.load_reviews();
        self.loading = false;
        self.publish_for("first board");
        self.queue_git_at_launch();
        self.github.poll(&self.seeds, true, Now::real());
        self.fetch_usage();
        self.read_target_sessions();
        self.poll_readers();
        self.watch();
        // The scan read config.toml and todos.json before the watcher started, and can take
        // minutes on a busy Mac: an edit made meanwhile is read now, as the watcher would have,
        // rather than when the file next changes.
        if config::read_text().ok().flatten() != self.config_text {
            self.reload_with(true);
        }
        self.reload_todos();
        self.refresh_visitors(false);
        self.load_pr_links();
        self.reload_reviews_if_changed();
        self.reload_schedules();
        self.scan_pr_marks(false);
        self.load_previews();
        self.load_reusable();
        self.config_settled = true;
    }

    /// What depends on config.toml, read again as far as the change calls for (`Reload::of`),
    /// which it returns: when only what's shown changed, a new board is enough, and only a change
    /// to which accounts are read scans the sessions again. Reading usage again for nothing would
    /// also ask Claude's usage endpoint, which turns away calls that come often.
    fn reload(&mut self) -> Reload {
        self.reload_with(false)
    }

    fn reload_with(&mut self, sync: bool) -> Reload {
        let before = self.cfg.clone();
        self.load_config();
        let migrated = self.migrate_queue_merges();
        if self.remember_accounts() || migrated {
            self.save_state();
        }
        let again = Reload::of(&before, &self.cfg, &crate::util::home());
        if before.apps.session_target != self.cfg.apps.session_target {
            self.target_poll.reset();
            self.read_target_sessions();
        }
        if before.accounts != self.cfg.accounts || before.harnesses != self.cfg.harnesses {
            self.account_defaults.keep_only(&self.cfg.accounts);
            self.refresh_account_defaults();
        }
        match again {
            Reload::Board => {
                self.mark_dirty("config");
                self.config_settled = true;
            }
            again => self.read_again(again, sync, false),
        }
        again
    }

    /// What hangs off the settings, read again as far as `again` says: the sessions and their
    /// records, what's kept of each account and its usage, and the repos, git, GitHub and what's
    /// watched.
    fn read_again(&mut self, again: Reload, sync: bool, visitors_again: bool) {
        if again >= Reload::Sessions {
            self.scan_sessions();
            // The readers read their records' ends again, the lines before passed over: every
            // record is read whole again, off the engine's thread, an account's added since among
            // them.
            self.scan_pr_marks(false);
        }
        if again >= Reload::Accounts {
            self.usage.retain(|name, _| self.cfg.accounts.iter().any(|a| &a.name == name));
            // An account's folder may be another's now: what an earlier read found is no word on it.
            self.signed_out_reads.clear();
            self.usage_inflight = false;
            self.training.keep_only(&self.cfg.accounts);
            self.local_privacy.keep_only(&self.cfg.accounts);
            self.resets.keep_only(&self.cfg.accounts);
            self.cli_versions.keep_only(&self.cfg.accounts);
            self.mcp.keep_only(&self.cfg.accounts);
            self.account_defaults.keep_only(&self.cfg.accounts);
            self.refresh_account_defaults();
            self.fetch_usage();
        }
        if sync {
            self.load_repos();
            self.queue_git_all();
            self.github.poll(&self.seeds, true, Now::real());
            self.watch();
        } else {
            // Keep the current watcher through the off-thread scan; `on_repos` updates it once
            // with both the new accounts and the new repos when the scan lands.
            self.rescan_repos_with(AfterScan { git_all: true, github_poll: true, visitors_again, discard_inflight: true, ..AfterScan::default() });
        }
        self.mark_dirty("config");
        self.config_settled = true;
    }

    /// After the thread fell over (`run_guarded`): whatever it had in hand is gone (the changed
    /// paths it hadn't read yet, a scan half done), so everything a change could have told it is
    /// read again from where it is.
    ///
    /// Codealong's own files go through `apply_fs` as if each had just changed (state.json, the
    /// todos, the PR links, the reviews, the schedules, the previews, the reusable worktrees),
    /// so an edit the lost batch held is applied by what applies it any other time. config.toml
    /// comes after them, by itself: an edit to it, or one whose applying the fall cut short
    /// (`config_settled`), is applied whole and everything that hangs off the settings read
    /// again, GitHub and usage with it. Otherwise the sessions are scanned and their records
    /// read whole again (unless a state.json mended in the lost batch has just had that done),
    /// the repos read again and the watcher set anew, and git runs in every worktree; GitHub
    /// and usage keep their own times, as their endpoints turn away calls that come often. The
    /// search for whose work an orphan worktree is starts over in the background whatever the
    /// orphans are: a line that tied a session to one may be behind the readers now.
    fn pick_up(&mut self) {
        let unread = self.state_unreadable;
        self.apply_fs(vec![crate::state::path(), todos::path(), prlinks::path(), autoreview::path(), crate::schedules::path(), crate::schedules::runs_path(), crate::schedules::looks_path(), crate::bots::path(), previews::path(), reusable::path()]);
        let scanned = unread && !self.state_unreadable;
        if !self.config_settled || config::read_text().ok().flatten() != self.config_text {
            self.load_config();
            if self.remember_accounts() {
                self.save_state();
            }
            self.read_again(Reload::Sessions, false, true);
        } else {
            if !scanned {
                self.scan_sessions();
                self.scan_pr_marks(false);
            }
            // Off-thread like any runtime rescan so a scan already in flight when the thread fell
            // over never races on `self.reads`; git for all worktrees, re-watching and the fresh
            // visitors search run when it lands.
            self.rescan_repos_with(AfterScan { git_all: true, visitors_again: true, ..AfterScan::default() });
        }
        self.mark_dirty("fell over");
    }

    /// Convenience read of the last published board's `generated_at`.
    fn published_at(&self) -> i64 {
        self.published.read().map(|p| p.board.generated_at).unwrap_or(0)
    }

    /// Notes a fall for the board: how many there have been since the process started, and what
    /// the last one said.
    fn fell_over(&mut self, why: &str) {
        self.fell += 1;
        self.set_trouble(Trouble::Engine, Some(format!("Codealong stopped partway through its work ({why}) and carried on from what it had. What's shown may be behind for a moment; if this comes back, quitting Codealong and its server starts it afresh.")));
    }

    fn run(&mut self, rx: &Receiver<Msg>) {
        let mut pending: Vec<PathBuf> = Vec::new();
        let mut dropped: Vec<PathBuf> = Vec::new();
        let mut first_event: Option<Instant> = None;
        let mut last_event: Option<Instant> = None;
        let mut last_tick = Instant::now();
        let mut last_heartbeat = Instant::now();
        let mut last_databases = Instant::now();
        loop {
            let now = Instant::now();
            let mut wait = if !pending.is_empty() || !dropped.is_empty() || self.dirty || self.landed_at.is_some() { Duration::from_millis(50) } else { Duration::from_secs(2) };
            // Wake for a git batch that's due, or a held git run.
            if self.dirty_git {
                let due = self.last_publish.map(|t| (t + throttle::GIT_PUBLISH_EVERY).saturating_duration_since(now)).unwrap_or_default();
                wait = wait.min(due.max(Duration::from_millis(10)));
            }
            for at in [self.git_queue.next_due(), self.drops.next_due(), self.read_holds.next_due()].into_iter().flatten() {
                wait = wait.min(at.saturating_duration_since(now).max(Duration::from_millis(10)));
            }
            match rx.recv_timeout(wait) {
                Ok(Msg::Fs(paths)) => {
                    let now = Instant::now();
                    first_event.get_or_insert(now);
                    last_event = Some(now);
                    pending.extend(paths);
                }
                // In the same batch as the events around them: a drop comes with a burst.
                Ok(Msg::Dropped(paths)) => {
                    let now = Instant::now();
                    first_event.get_or_insert(now);
                    last_event = Some(now);
                    dropped.extend(paths);
                }
                Ok(Msg::GitDone(path, info)) => self.on_git(path, info),
                Ok(Msg::CheckoutGitDone(root, res)) => self.on_checkout_git(root, res),
                Ok(Msg::Github(event)) => self.on_github(event),
                Ok(Msg::Deploys(found)) => self.on_deploys(found),
                Ok(Msg::OrgAvatars(results)) => self.on_org_avatars(results),
                Ok(Msg::Cloned(c, went)) => self.on_cloned(c, went),
                Ok(Msg::RefreshGithub) => self.github.poll(&self.seeds, false, Now::real()),
                Ok(Msg::PrChanged) => self.github.on_changed(&self.seeds, Now::real()),
                Ok(Msg::Merged(slug, number, reply)) => {
                    let now = now_ms();
                    self.merged_here.retain(|_, at| now - *at < 15 * 60_000);
                    self.merged_here.insert(prlinks::pr_key(&format!("{slug}#{number}")), now);
                    let changed = self.github.on_merged(slug, number, &self.seeds, Now::real());
                    self.dirty_if(changed, "merged");
                    // Now rather than on the next tick: the window shows it merged meanwhile.
                    self.publish_for("merged");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Approved(slug, number, verdict, commit, reply)) => {
                    let changed = self.github.on_approved(slug, number, verdict, commit, &self.seeds, Now::real());
                    self.dirty_if(changed, "approved");
                    // Now rather than on the next tick: the button waits for it.
                    self.publish_for("approved");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Visitors(scan, found)) => {
                    let changed = self.visitors.scanned(scan, found);
                    self.dirty_if(changed, "visitors");
                }
                Ok(Msg::PrMarks(found, pushed)) => {
                    // Marks and pushes read from new lines while the scan ran are kept.
                    for (key, prs) in found {
                        let have = self.pr_marks.entry(key).or_default();
                        for (pr, at) in prs {
                            prlinks::add_mark(have, pr, at);
                        }
                    }
                    for (key, pushes) in pushed {
                        let have = self.pr_pushes.entry(key).or_default();
                        for (branch, at) in pushes {
                            prlinks::add_push(have, branch, at);
                        }
                    }
                    self.mark_dirty("PR marks scan");
                }
                Ok(Msg::Artifacts(found)) => {
                    // Lines read as they were written while the scan ran are kept, or taken
                    // over by what the scan read after them.
                    for (key, made) in found {
                        let have = self.artifacts.entry(key).or_default();
                        for a in made {
                            artifacts::add(have, a);
                        }
                    }
                    self.mark_dirty("artifacts scan");
                }
                Ok(Msg::ChromeUse(found, profiles)) => self.take_chrome_use(found, profiles),
                Ok(Msg::AsideLinks(found)) => self.take_aside_links(found),
                Ok(Msg::BrowserPages(key, instance, pages)) => self.take_browser_pages(&key, &instance, pages),
                Ok(Msg::ChromeProfile(key, group, dir, profiles)) => {
                    self.chrome_profiles = profiles;
                    if let Some(u) = self.chrome_use.get_mut(&key).filter(|u| u.group == group) {
                        if dir.is_some() && u.profile != dir {
                            u.profile = dir;
                            self.mark_dirty("Chrome profile");
                        }
                    }
                }
                Ok(Msg::RefreshUsage) => {
                    self.fetch_usage();
                    self.training.on_refresh();
                    self.read_training();
                    self.refresh_local_privacy();
                    self.resets.on_refresh();
                    self.read_resets();
                    self.cli_versions.on_refresh();
                    self.read_cli_versions();
                    self.mcp.on_refresh();
                    self.refresh_account_defaults();
                    self.read_mcp();
                    self.org_avatars.on_refresh();
                    self.refresh_org_avatars();
                }
                Ok(Msg::Went(what, why)) => {
                    if self.trouble(what) != why.as_ref() {
                        self.set_trouble(what, why);
                        self.mark_dirty("a background job went");
                    }
                }
                Ok(Msg::AutomationFault(name, why)) => {
                    if self.automation_fault(&name) != why.as_ref() {
                        self.set_automation_fault(name, why);
                        self.mark_dirty("an automation fault changed");
                    }
                }
                Ok(Msg::PrLinksChanged) => {
                    self.load_pr_links();
                    self.mark_dirty("PR links");
                }
                // Another device's board comes often; only what it runs or works on for PRs is looked at.
                Ok(Msg::RunningElsewhere(prs, working)) if prs != self.running_elsewhere || working != self.working_elsewhere => {
                    self.running_elsewhere = prs;
                    self.working_elsewhere = working;
                    self.mark_dirty("running elsewhere");
                }
                Ok(Msg::RunningElsewhere(_, _)) => {}
                Ok(Msg::LinkedHelpers(active)) => {
                    if self.linked_helpers != active {
                        self.linked_helpers = active;
                        self.mark_dirty("linked helpers");
                    }
                }
                Ok(Msg::Machines(m)) if m != *self.machines => {
                    // Kept either way; a board is composed only for more than the times, which the
                    // next one has (the heartbeat's at most 30 s on).
                    let moved = !m.same_but_times(&self.machines);
                    self.machines = std::sync::Arc::new(m);
                    self.dirty_if(moved, "machines");
                }
                Ok(Msg::Machines(_)) => {}
                Ok(Msg::ShownUnlocked(why, deferred)) => {
                    self.tab_looks.on_looked(deferred);
                    self.set_trouble(Trouble::Unlocked, why);
                    self.mark_dirty("unlocked");
                }
                Ok(Msg::Reviewed(why)) => {
                    self.review_warning = why;
                    self.load_reviews();
                    self.mark_dirty("reviews");
                }
                Ok(Msg::Hosted) => self.mark_dirty("hosted sessions"),
                Ok(Msg::Read) => self.on_read(),
                Ok(Msg::Sides) => self.mark_dirty("side conversations"),
                Ok(Msg::Terminals) => self.mark_dirty("Codealong's terminals"),
                Ok(Msg::Listenings) => self.mark_dirty("listenings"),
                Ok(Msg::TeamAsks) => self.mark_dirty("questions about PRs"),
                Ok(Msg::BeginHandOver { from, copy, leg_id, was_pinned, reply }) => self.on_begin_hand_over(&from, &copy, leg_id, was_pinned, reply),
                Ok(Msg::VerifyArchiveOp { key, op_id, reply }) => {
                    let _ = reply.send(self.on_verify_archive_op(&key, op_id));
                }
                Ok(Msg::FinishArchiveOp { key, op_id, outcome, publish_now, reply }) => self.on_finish_archive_op(&key, op_id, outcome, publish_now, reply),
                Ok(Msg::ReleaseArchiveOp { key, op_id }) => self.on_release_archive_op(&key, op_id),
                Ok(Msg::SetArchived(keys, archived, only_here, reply)) => {
                    let _ = self.on_set_archived_with(&mut handover::LiveHandoverIo, &keys, archived, &only_here);
                    // A harness with an archive of its own reads what's in it now.
                    let look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
                    let harnesses: HashSet<_> = keys.iter().filter_map(|k| k.split(':').next().and_then(harness::named)).map(|a| a.harness()).collect();
                    for r in self.readers.iter_mut().filter(|r| harnesses.contains(&r.harness())) {
                        r.archives_changed(&harness::accounts_of(&self.cfg, r.harness()), &look);
                    }
                    // Now rather than on the next tick: the window shows it already, and waits for it.
                    self.publish_for("archived");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::MarkDone(keys, by_starter, reply)) => self.on_mark_done(&keys, by_starter, reply),
                Ok(Msg::DoneWaiting(waiting)) => self.on_done_waiting(waiting),
                Ok(Msg::Deleted(h)) => self.on_deleted(h),
                Ok(Msg::SetPinned(keys)) => {
                    self.seen.set_pinned(keys);
                    self.save_state();
                    self.mark_dirty("pins");
                }
                Ok(Msg::SetPinnedWorktrees(ids)) => {
                    self.seen.set_pinned_worktrees(ids);
                    self.save_state();
                    self.mark_dirty("pinned worktrees");
                }
                Ok(Msg::SetPinnedPrs(keys)) => {
                    self.seen.set_pinned_prs(keys);
                    self.save_state();
                    self.mark_dirty("pinned PRs");
                }
                Ok(Msg::SetTheme(theme)) => {
                    // Published now, not on the next tick: the app's appearance follows the board.
                    self.cfg.appearance.theme = theme;
                    self.publish_for("theme");
                }
                Ok(Msg::SetZoom(zoom)) => {
                    self.cfg.appearance.zoom = zoom;
                    self.publish_for("zoom");
                }
                Ok(Msg::Ping(probe)) => probe(),
                Ok(Msg::Todo(op, expected, reply)) => {
                    let _ = reply.send(self.change_todos(op, expected));
                }
                Ok(Msg::JevDone(id, answer)) => self.on_jev(id, answer),
                Ok(Msg::DismissTodoHint(id)) => self.dismiss_todo_hint(id),
                // A prompt answered lands many reads at once; they're used together.
                Ok(Msg::Landed) => self.landed_at = Some(Instant::now()),
                Ok(Msg::Repos(id, scan)) => self.on_repos(id, scan),
                Ok(Msg::Servers(servers)) => {
                    let changed = previews::visible_servers_changed(&self.previews.servers, &servers, &self.previews.set);
                    self.previews.servers = servers;
                    self.dirty_if(changed, "preview servers");
                }
                Ok(Msg::Previews(reply)) => {
                    self.load_previews();
                    // Now rather than on the next tick: the window waits for it.
                    self.publish_for("previews");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Reusable(reply)) => {
                    self.load_reusable();
                    self.publish_for("reusable");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::PrCard(slug, raw, login, reply)) => {
                    let item = match self.published.read() {
                        Ok(p) => self.pr_card(&p.board.lanes, &slug, &raw, login.as_deref()),
                        Err(_) => self.pr_card(&[], &slug, &raw, login.as_deref()),
                    };
                    let _ = reply.send(item);
                }
                Ok(Msg::Reread(paths, reply)) => {
                    self.apply_fs(paths);
                    self.finish_reads();
                    // Now rather than on the next tick: the window shows it already, and waits for it.
                    self.publish_for("reread");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::TodoStarted { ids, lane, session, pending }) => self.todos_started(ids, lane, session, pending),
                Ok(Msg::UsageDone(began, list)) => self.on_usage(began, list),
                Ok(Msg::Processes(listed)) => self.on_processes(listed),
                Ok(Msg::TeamFiles(answers)) => {
                    let changed = self.team_files.on_read(answers);
                    self.dirty_if(changed, "team files");
                }
                Ok(Msg::TrainingRead(list)) => {
                    let changed = self.training.on_read(list);
                    self.dirty_if(changed, "training");
                }
                Ok(Msg::SignInsRead(list)) => {
                    let changed = self.sign_ins.on_read(list);
                    self.dirty_if(changed, "sign-ins");
                }
                Ok(Msg::TrainingOne(asked_as, t)) => {
                    let changed = self.training.on_changed(&asked_as, t);
                    self.dirty_if(changed, "training");
                }
                Ok(Msg::LocalPrivacyRead(list)) => {
                    let changed = self.local_privacy.on_read(list);
                    self.dirty_if(changed, "local privacy");
                }
                Ok(Msg::LocalPrivacyOne(asked_as, local)) => {
                    let changed = self.local_privacy.on_changed(&asked_as, local);
                    self.privacy_stamp = training::local_stamp(&self.cfg.accounts);
                    self.dirty_if(changed, "local privacy");
                }
                Ok(Msg::SetPrivacyLevel(level)) => {
                    if self.cfg.privacy.level != level {
                        self.cfg.privacy.level = level;
                        self.mark_dirty("privacy");
                    }
                }
                Ok(Msg::ResetsRead(list)) => {
                    let changed = self.resets.on_read(list);
                    self.dirty_if(changed, "limit resets");
                }
                Ok(Msg::ResetsOne(asked_as, r)) => {
                    let changed = self.resets.on_changed(&asked_as, r);
                    self.dirty_if(changed, "limit resets");
                }
                Ok(Msg::ExpiringChanged) => self.dirty_if(true, "limit resets"),
                Ok(Msg::CliVersionsRead(list)) => {
                    let changed = self.cli_versions.on_read(list);
                    self.dirty_if(changed, "command lines");
                }
                Ok(Msg::CliVersionOne(asked_as, v)) => {
                    let changed = self.cli_versions.on_changed(&asked_as, v);
                    self.dirty_if(changed, "command lines");
                }
                Ok(Msg::McpRead(list)) => {
                    let changed = self.mcp.on_read(list);
                    self.dirty_if(changed, "MCP");
                }
                Ok(Msg::AccountDefaultsRead(list)) => self.on_account_defaults_read(list),
                Ok(Msg::AccountDefaultsOne(asked_as, d)) => self.on_account_defaults_one(&asked_as, d),
                Ok(Msg::RereadMcp(name)) => {
                    self.mcp.reread(&name);
                    self.read_mcp();
                }
                Ok(Msg::Screens(found)) => self.on_screens(found),
                Ok(Msg::TargetSessions(found)) => self.on_target_sessions(found),
                Ok(Msg::StartAnswered(at)) => self.screens.again(at),
                Ok(Msg::EmblemDrawn(key, drawn)) => self.on_emblem_drawn(&key, drawn),
                Ok(Msg::BotFace(id, face)) => self.on_bot_face(&id, face),
                Ok(Msg::GiveEmblem(key, change, reply)) => {
                    if let Some(given) = change {
                        self.on_give_emblem(&key, given);
                    }
                    let _ = reply.send((self.published_at(), self.emblems.given(&key).is_some()));
                }
                Ok(Msg::DrawGiven(key, words, reply)) => self.draw_given(key, words, reply),
                Ok(Msg::GivenDrawn(key, words, drawn, reply)) => self.on_given_drawn(&key, words, drawn, reply),
                Ok(Msg::MarkSeen(keys, at, reply)) => {
                    self.on_mark_seen(keys, at, now_ms());
                    self.save_state();
                    self.publish_for("taken up");
                    if let Some(reply) = reply {
                        let _ = reply.send(self.published_at());
                    }
                }
                Ok(Msg::MarkUnread(keys, reply)) => {
                    let now = now_ms();
                    for k in keys {
                        self.seen.mark_unread(&k, now);
                    }
                    self.save_state();
                    self.publish_for("marked unread");
                    if let Some(reply) = reply {
                        let _ = reply.send(self.published_at());
                    }
                }
                Ok(Msg::AgentSeen(key, seen, reply)) => {
                    self.seen.mark_agent_seen(&key, AgentSeen { at: now_ms(), ..seen });
                    self.save_state();
                    self.publish_for("agent seen");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Snooze(keys, until, wake, reply)) => {
                    self.on_snooze(keys, until, wake, now_ms());
                    self.save_state();
                    // Now rather than on the next tick: the window shows it already, and waits for it.
                    self.publish_for("seen");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Aside(keys, reply)) => {
                    let now = now_ms();
                    for k in keys {
                        self.seen.set_aside(&k, now);
                    }
                    self.save_state();
                    self.publish_for("set aside");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::SnoozeReviews(keys, until, wake, reply)) => {
                    let now = now_ms();
                    for k in keys {
                        match until {
                            Some(until) if until > now => self.seen.snooze_review_with_wake(&k, now, until, wake),
                            _ => self.seen.wake_review(&k, now),
                        }
                    }
                    self.save_state();
                    self.publish_for("snoozed");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Suggested(reply)) => {
                    self.publish_for("suggested");
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Quiet(keys, quiet, reply)) => {
                    let mut changed = false;
                    for k in keys {
                        changed |= self.seen.set_quiet(&k, quiet);
                    }
                    if changed {
                        self.save_state();
                        self.publish_for("quiet");
                    }
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::SeenAt(key, reply)) => {
                    let _ = reply.send(self.seen.seen_at(&key));
                }
                Ok(Msg::Label(keys, add, remove, reply)) => {
                    let answer = self.on_label(&keys, &add, &remove);
                    if answer == Ok(true) {
                        self.save_state();
                        self.publish_for("label");
                    }
                    let _ = reply.send(answer.map(|_| self.published_at()));
                }
                Ok(Msg::Raise(keys, raised, by, reply)) => {
                    let answer = self.on_raise(&keys, raised, by, now_ms());
                    if answer == Ok(true) {
                        self.save_state();
                        self.publish_for("raised");
                    }
                    let _ = reply.send(answer.map(|_| self.published_at()));
                }
                Ok(Msg::PageWent(key, at, went)) => {
                    self.seen.page_went(&key, at, went);
                    self.save_state();
                    self.publish_for("page went");
                }
                Ok(Msg::MoveWhenFree(key, place, reply)) => self.on_move_when_free(&key, place, reply),
                Ok(Msg::SetDoneAfter(key, entry, reply)) => self.on_set_done_after(&key, entry, reply),
                Ok(Msg::SetDoneAfterKept(key, kept)) => self.on_set_done_after_kept(&key, kept),
                Ok(Msg::Pin(keys, pinned, reply)) => {
                    let keys: Vec<String> = self.published.read().map(|p| board::pinnable(&p.board.lanes, &keys, pinned).into_iter().cloned().collect()).unwrap_or_default();
                    let mut changed = false;
                    // In reverse, so sessions pinned together keep the order they were asked in.
                    for k in keys.iter().rev() {
                        changed |= self.seen.pin(k, pinned);
                    }
                    if changed {
                        self.save_state();
                        self.publish_for("pinned");
                    }
                    let _ = reply.send(self.published_at());
                }
                Ok(Msg::Own(keys, reply)) => self.make_own(keys, reply),
                Ok(Msg::AttachBot(key, op, reply)) => self.attach_bot(key, op, reply),
                Ok(Msg::Talking(key, yours)) => {
                    // Only an automatic PR review's is kept: a helper of a session or bot stays its
                    // owner's when you reply to it (ownership is explicit via Make it my own),
                    // whereas a PR review has no parent session to relay your reply and would
                    // otherwise be closed by reviewdone. An agent's message or next review round
                    // clears it for any.
                    let review = self.published.read().is_ok_and(|p| p.board.session(&key).is_some_and(|(_, s)| s.helper.as_ref().is_some_and(|h| h.pr.is_some() && !h.report)));
                    if (review || !yours) && self.seen.set_talking(&key, yours) {
                        self.save_state();
                        self.publish_for("talking");
                    }
                }
                Ok(Msg::SetupDone) => {
                    if !self.seen.setup_done {
                        self.seen.setup_done = true;
                        self.save_state();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if !pending.is_empty() || !dropped.is_empty() {
                let quiet = last_event.map(|t| t.elapsed() >= Duration::from_millis(150)).unwrap_or(true);
                let overdue = first_event.map(|t| t.elapsed() >= Duration::from_millis(600)).unwrap_or(false);
                if quiet || overdue {
                    let mut batch = std::mem::take(&mut pending);
                    first_event = None;
                    let t = Instant::now();
                    batch.extend(self.on_dropped(std::mem::take(&mut dropped)));
                    if !batch.is_empty() {
                        let n = batch.len();
                        let at = perf::batch_at(&batch);
                        self.apply_fs(batch);
                        self.perf.fs(n, t.elapsed(), at);
                    }
                }
            }
            if self.read_holds.on_tick(Instant::now()) {
                self.mark_dirty("Jev's read took too long");
            }
            if self.landed_at.is_some_and(|t| t.elapsed() >= LANDED_QUIET) {
                self.landed_at = None;
                self.rescan_repos();
            }
            for path in self.git_queue.due(Instant::now()) {
                self.send_git(path);
            }
            for path in self.drops.due(Instant::now()) {
                self.queue_git(path);
            }
            // What the watcher brought goes out before the readers look about: at a high load
            // their glance and tick take a while, and a session's new line would wait for them.
            if throttle::publish_now(self.dirty, self.dirty_git, self.last_publish.map(|t| t.elapsed()), PUBLISH_EVERY) {
                self.publish();
            }
            if last_databases.elapsed() >= DATABASES_EVERY {
                last_databases = Instant::now();
                self.glance_readers();
            }
            if last_tick.elapsed() >= Duration::from_secs(10) {
                last_tick = Instant::now();
                self.tick();
            }
            if last_heartbeat.elapsed() >= Duration::from_secs(30) {
                // Codex turns go stale with time alone; republishing picks that up.
                last_heartbeat = Instant::now();
                self.mark_dirty("heartbeat");
            }
            if throttle::publish_now(self.dirty, self.dirty_git, self.last_publish.map(|t| t.elapsed()), PUBLISH_EVERY) {
                self.publish();
            }
        }
    }

    fn load_config(&mut self) {
        self.config_settled = false;
        let text = config::read_text();
        self.config_text = text.as_ref().ok().cloned().flatten();
        match text.and_then(|t| t.map(|t| config::load_text(&t)).transpose()) {
            Ok(Some(cfg)) => {
                // A sound that isn't there reads fine and would only be silent, and a queue that
                // names what isn't a kind is gone by without it, so they're said here, as Settings
                // says them when it saves.
                self.set_trouble(
                    Trouble::Config,
                    crate::settings::check_sounds(&cfg.sounds)
                        .and_then(|()| config::check_queue(&cfg.queue))
                        .and_then(|()| config::check_boundaries(&cfg))
                        .and_then(|()| config::check_browser(&cfg))
                        .err(),
                );
                self.cfg = cfg;
            }
            Ok(None) => {
                let cfg = first_run_config();
                match config::write(&cfg) {
                    Ok(text) => self.config_text = Some(text),
                    Err(e) => self.set_trouble(Trouble::Config, Some(format!("Couldn't save config.toml: {e}"))),
                }
                self.cfg = cfg;
            }
            Err(e) => {
                self.set_trouble(Trouble::Config, Some(format!("{e:#}. Codealong is using the last good settings.")));
                if self.cfg.accounts.is_empty() {
                    self.cfg.accounts = detect::first_run_accounts();
                }
            }
        }
        // What the app's commands act on, so they go by what the board shows (`config::current`).
        // A one-pass engine (`--snapshot`, the command without the app) leaves the file to them,
        // so a mistake in it is said, not covered over.
        if !self.passing && !crate::os::in_tests() {
            config::running_on(&self.cfg);
            crate::install::follow_settings(&self.cfg);
            harness::schedule_chrome_profile_sync(self.cfg.accounts.clone());
        }
        self.previews.chrome_profiles = self.cfg.projects.iter().filter_map(|p| Some((p.name.clone(), p.chrome_profile.clone()?))).collect();
        perf::set_enabled(self.cfg.debug.perf_log);
        search::configure(search::Scope { accounts: harness::all_accounts(&self.cfg), days: self.cfg.search.days });
    }

    /// Every folder config.toml lists is known from then on, so an account you take out isn't
    /// suggested again, whether Settings or an editor took it out. True when one was new.
    fn remember_accounts(&mut self) -> bool {
        let keys: Vec<String> = self.cfg.accounts.iter().map(|a| detect::folder_key(&a.home)).collect();
        self.seen.know_accounts(keys)
    }

    /// One-time migration for config files written before `"merges"` became its own kind in
    /// `[queue] order`: inserts `"merges"` right after `"reviews"` so ready-to-merge PRs keep
    /// waiting on you after updating, without undoing a later toggle off. True when `seen` changed.
    fn migrate_queue_merges(&mut self) -> bool {
        if self.passing || self.state_unreadable || crate::os::in_tests() || self.seen.queue_merges_split || self.config_text.is_none() {
            return false;
        }
        match config::migrate_queue_merges(&mut self.seen.queue_merges_split) {
            Ok(changed) => {
                if changed {
                    self.load_config();
                }
                self.seen.queue_merges_split
            }
            Err(e) => {
                eprintln!("Couldn't migrate [queue] order for merges: {e:#}");
                false
            }
        }
    }

    fn load_previews(&mut self) {
        if let Some(store) = self.read_or_warn(Trouble::Previews, previews::load()) {
            self.previews.set = store.previews;
        }
    }

    fn load_reusable(&mut self) {
        if let Some(store) = self.read_or_warn(Trouble::Reusable, reusable::load()) {
            self.reusable = store.by_path();
        }
    }

    /// Notes what asked for a publish, for the perf log's word on one that changed nothing.
    fn asked(&mut self, what: impl FnOnce() -> String) {
        if perf::enabled() {
            self.asked_by.insert(what());
        }
    }

    /// Has the board composed again, saying why: every mark names its cause, so a publish that
    /// changed nothing says in the perf log what asked for it (`publish`).
    fn mark_dirty(&mut self, why: &'static str) {
        self.dirty = true;
        self.asked(|| why.into());
    }

    /// `mark_dirty` when `changed`.
    fn dirty_if(&mut self, changed: bool, why: &'static str) {
        if changed {
            self.mark_dirty(why);
        }
    }

    /// Publishes now rather than on the next tick (a window waits for it, or shows it already),
    /// saying why as `mark_dirty` does.
    fn publish_for(&mut self, why: &'static str) {
        self.asked(|| why.into());
        self.publish();
    }

    /// Takes in what GitHub was asked in the background (ghpoll.rs).
    fn on_github(&mut self, event: ghpoll::Event) {
        // The repos to clone are known once the search has answered and what GitHub calls the
        // repos here has been asked (`GhPoll::names_known`).
        let searched = matches!(event, ghpoll::Event::Requested(..) | ghpoll::Event::RepoNames(..));
        // Even if the first poll failed, finishing it clears `Board::github_prs_loading` so peers
        // stop holding their cached startup PR list.
        let first_end = matches!(event, ghpoll::Event::PollEnded) && !self.github.ended_once() && self.seeds.iter().any(|s| s.repo_slug.is_some());
        let unreached_before = crate::autoreview::unreached_ready(&self.reviews, self.github.at());
        let changed = self.github.on_event(event, &self.seeds, Now::real());
        let unreached_after = crate::autoreview::unreached_ready(&self.reviews, self.github.at());
        if changed || first_end || unreached_after != unreached_before {
            self.mark_dirty("github");
        }
        if searched {
            self.clone_covered();
        }
    }

    /// Takes in what a repo's merged PRs came to, by its deployments (deploys.rs).
    fn on_deploys(&mut self, found: crate::deploys::Found) {
        if self.deploys.on_found(found, Instant::now()) {
            self.mark_dirty("deploys");
        }
    }

    fn tick(&mut self) {
        let t = Instant::now();
        self.tick_readers();
        self.keep_git();
        // What processes came or went is looked at once they're listed (`on_processes`).
        self.list_processes();
        self.poll_readers();
        // A PR a session just made in a repo whose PRs aren't read is asked about now, not at the
        // next poll, so it shows with its session at once.
        let links = self.pr_links();
        // And the PRs of yours another machine owns, which this one may review for it. The
        // sessions that are Done are in the archive, and their PRs' news brings one back.
        let now = crate::util::now_ms();
        let worked = self
            .published
            .read()
            .map(|p| {
                let done: HashSet<&str> = p.archived.iter().filter(|(_, s)| board::is_done(s, now)).map(|(_, s)| s.key.as_str()).collect();
                board::read_by_number(&links, &p.board.lanes, &done, &self.machines)
            })
            .unwrap_or_default();
        if self.github.set_marked(worked) {
            self.github.poll(&self.seeds, false, Now::real());
        }
        self.github.tick(&self.seeds, Now::real());
        self.refresh_org_avatars();
        // A worktree with commits on no remote can go once GitHub says a merged PR ends at its HEAD.
        self.github.ask_heads(&board::heads_on_no_remote(&self.seeds, &self.git, &self.heads_now()), Now::real());
        self.deploys.ask(crate::deploys::wanted(self.github.prs(), self.github.deploys(), &self.seeds), Instant::now());
        let every = if self.usage_backoff { USAGE_BACKOFF } else { USAGE_EVERY };
        if self.usage_last.map(|t| t.elapsed() >= every).unwrap_or(true) {
            self.fetch_usage();
        }
        self.read_team_files();
        self.read_training();
        self.read_local_privacy();
        self.read_resets();
        self.read_cli_versions();
        self.read_sign_ins();
        self.read_mcp();
        self.read_account_defaults();
        self.read_screens();
        self.read_target_sessions();
        if self.load.on_tick(now_ms(), crate::os::system::system) {
            self.mark_dirty("load");
        }
        // Sessions that started in tmux while the screen was locked open in your terminal once
        // it isn't, those started while Codealong was closed too (`launch::TabLooks`).
        if crate::os::is_macos() && self.tab_looks.on_tick(launch::screen_locked(), launch::take_marked()) {
            let tx = self.tx.clone();
            let (terminal, new_terminal, lanes) = self.published.read().map(|p| (p.board.apps.terminal_id.clone(), p.board.apps.new_terminal, p.board.lanes.clone())).unwrap_or_default();
            throttle::background("codealong-show-unlocked", move || launch::show_unlocked(&terminal, new_terminal, &lanes), move |looked| {
                let looked = looked.unwrap_or_default();
                let why = (!looked.failed.is_empty()).then(|| format!("{} It still runs in tmux; Show in opens it.", looked.failed.join("; ")));
                let _ = tx.send(Msg::ShownUnlocked(why, looked.deferred));
            });
        }
        self.read_homes_that_appeared();
        // Reads still out after a while are said on the board (held_warning).
        if !self.reads.out_for(HELD_WARN_AFTER).is_empty() {
            self.mark_dirty("reads held");
        }
        self.retry_reposcan();
        // A run whose command stopped waiting on it is no longer shown on its session, nor a run
        // of yours whose session was told what it printed, or that couldn't be.
        if crate::terminal::forget_unwaited(now_ms()) | crate::terminal::forget_told(now_ms()) {
            self.mark_dirty("terminal runs");
        }
        perf::took(|| "engine tick".into(), t.elapsed());
    }

    /// Marks helpers as your own sessions and revokes any bot-scoped boundary overrides for them.
    fn make_own(&mut self, keys: Vec<String>, reply: Sender<i64>) {
        let mut changed = false;
        for k in keys {
            if self.seen.make_own(&k) {
                changed = true;
                crate::letout::revoke_for_bot_detach(&k);
            }
        }
        if changed {
            self.save_state();
            self.publish_for("made own");
        }
        let _ = reply.send(self.published_at());
    }

    /// Applies or rolls back an explicit bot-helper attachment (`SeenState::bot_helpers`).
    fn attach_bot(&mut self, key: String, op: BotAttachOp, reply: Sender<(i64, crate::state::BotAttachPrev)>) {
        let prev = self.seen.bot_attach_prev(&key);
        let changed = match op {
            BotAttachOp::Attach(bot_id) => self.seen.attach_bot(&key, &bot_id),
            BotAttachOp::Restore(old) => self.seen.restore_bot_attach(&key, &old),
        };
        if changed {
            self.save_state();
            self.publish_for("attached to bot");
        }
        let _ = reply.send((self.published_at(), prev));
    }

    /// schedules.json, schedule-runs.json and bots.json as they are now. One that doesn't read
    /// leaves what was read before, and says why.
    pub(super) fn load_schedules(&mut self) -> bool {
        let file = crate::schedules::load().map(|f| self.schedules = f);
        let runs = crate::schedules::load_runs().map(|r| self.schedule_runs = r);
        let bots = crate::bots::load().map(|b| self.bots = b);
        if bots.is_ok() {
            let live: HashSet<&str> = self.bots.bots.iter().map(|b| b.id.as_str()).collect();
            crate::letout::prune_bots(&live);
            if self.seen.prune_bot_helpers(&live) {
                self.save_state();
            }
        }
        self.load_bot_asks();
        self.schedules_problem = file.and(runs).and(bots).err().map(crate::util::words);
        self.refresh_scheduled_targets()
    }

    /// Each bot's open asks to you, and which of its sessions' last turns weren't yours, from its
    /// conversation (`bot_asks`, `bot_silent`). Returns true when the open asks or when you last
    /// wrote to any bot changed.
    fn load_bot_asks(&mut self) -> bool {
        use crate::bots::voice;
        let support = config::support_dir();
        let logs: Vec<_> = self.bots.bots.iter().map(|b| (b.id.clone(), voice::read_in(&support, &b.id))).collect();
        let bot_asks: HashMap<_, _> = logs.iter().map(|(id, log)| (id.clone(), voice::open_asks(log))).filter(|(_, open)| !open.is_empty()).collect();
        let bot_wrote: HashMap<_, _> = logs.iter().filter_map(|(id, log)| Some((id.clone(), voice::wrote(log)?))).collect();
        let changed = bot_asks != self.bot_asks || bot_wrote != self.bot_wrote;
        self.bot_silent = logs.iter().map(|(id, log)| (id.clone(), voice::silent(log))).collect();
        self.bot_asks = bot_asks;
        self.bot_wrote = bot_wrote;
        changed
    }

    /// reviews.json as autoreview.rs last saved it, for the PRs' cards. One that doesn't read
    /// shows no reviews; autoreview.rs says why (store.rs `load_whole`).
    fn load_reviews(&mut self) {
        let path = autoreview::path();
        self.reviews_stamp = reviews_stamp(&path);
        self.reviews = crate::store::read_or_default(&path);
    }

    /// Re-reads reviews.json only when the file changed since `load_reviews` read it.
    fn reload_reviews_if_changed(&mut self) {
        if reviews_stamp(&autoreview::path()) != self.reviews_stamp {
            self.load_reviews();
            self.mark_dirty("reviews file");
        }
    }

    fn load_pr_links(&mut self) {
        if let Some(store) = self.read_or_warn(Trouble::PrLinks, prlinks::load()) {
            self.pr_store = store;
        }
    }
}

/// Identity, size and modified time of `reviews.json`, so `full_scan` skips re-parsing a
/// multi-megabyte file after `watch()` when nothing wrote it meanwhile.
type ReviewsStamp = ((u64, u64), u64, Option<std::time::SystemTime>);

fn reviews_stamp(path: &Path) -> Option<ReviewsStamp> {
    let file = std::fs::File::open(path).ok()?;
    let id = crate::os::files::id(&file)?;
    let meta = file.metadata().ok()?;
    Some((id, meta.len(), meta.modified().ok()))
}

/// How often the harness databases are looked at for changes (`glance_readers`).
const DATABASES_EVERY: Duration = Duration::from_millis(1500);

/// How long the tick's `ps` may take. Off the engine's thread, so a slow one only puts off the
/// readers' look at the processes; seen at 3 to 7 s at a load of 400 to 700.
const PS_WAIT: Duration = Duration::from_secs(20);

/// First run: the accounts in use or signed in, a project per GitHub owner your agents worked
/// in, the folders their repos are in to search, and an editor that's installed. The setup
/// wizard then has you confirm them (setup.rs).
fn first_run_config() -> Config {
    let accounts = detect::first_run_accounts();
    let mut per_repo = setup::worked_repos(&accounts);
    let mut defaults = Config::default();
    let scan = setup::scan_folders(per_repo.keys().map(PathBuf::as_path), &crate::util::home());
    if !scan.is_empty() {
        defaults.scan = scan.iter().map(|p| crate::util::tilde(p)).collect();
    }
    if let Some(editor) = setup::first_editor() {
        defaults.apps.editor = editor;
    }
    per_repo.retain(|_, n| *n >= 2);
    let mut loaded = Held::new("checkout", repos::load_checkout, || {}).read(per_repo.keys().cloned(), HELD_WAIT);
    let mut owners: BTreeMap<String, usize> = BTreeMap::new();
    for (root, n) in per_repo {
        if let Some((owner, _)) = loaded.remove(&root).flatten().and_then(|c| c.github) {
            *owners.entry(owner).or_default() += n;
        }
    }
    Config { accounts, projects: config::suggest_projects(&owners, github::display_name), ..defaults }
}

#[cfg(test)]
mod tests {
    /// The first scan reads config.toml before the watcher starts, and can take minutes, so an
    /// edit made meanwhile is read once the watcher is up. A scan reads and writes under the
    /// home folder (config.toml, state.json), so it runs in a copy of this test binary with an
    /// empty home of its own.
    #[test]
    fn a_config_edit_during_the_first_scan_is_read() {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-first-scan-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::tests::a_config_edit_during_the_first_scan_is_read", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");

        // No accounts and nothing to scan, so the scan stays in this home.
        let off = Config { scan: vec![], ..Config::default() };
        config::write(&off).unwrap();
        let on = config::render(&Config { devices: crate::config::DevicesCfg { enabled: true, ..Default::default() }, ..off });
        // The scan's first board goes out before the watcher starts: devices are turned on then.
        let edited = AtomicBool::new(false);
        let emit = move |_: &Arc<Board>| {
            if !edited.swap(true, Ordering::SeqCst) {
                std::fs::write(config::config_path(), &on).unwrap();
            }
        };
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(emit), tx, Arc::default());
        engine.full_scan();
        assert!(engine.cfg.devices.enabled);
        assert!(engine.compose().devices.enabled);
        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// `full_scan` reads reviews.json before the first board and checks it again once the
    /// watcher runs: an unchanged file isn't parsed a second time, while one written before the
    /// watcher starts is still picked up. Runs in a copy of this test binary with an empty home.
    #[test]
    fn full_scan_reloads_reviews_only_when_reviews_file_changed() {
        use super::*;
        use std::sync::atomic::{AtomicBool, Ordering};

        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-reviews-scan-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["engine::tests::full_scan_reloads_reviews_only_when_reviews_file_changed", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(home(), PathBuf::from(own), "never the real home folder");

        let off = Config { scan: vec![], ..Config::default() };
        config::write(&off).unwrap();
        let path = autoreview::path();
        let initial = serde_json::json!({"prs": {"o/r#1": {"rounds": []}}});
        crate::store::save(&path, &initial).unwrap();

        // Unchanged file: `reload_reviews_if_changed` skips re-reading.
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.load_reviews();
        assert!(engine.reviews.prs.contains_key("o/r#1"));
        engine.reviews.prs.clear();
        engine.dirty = false;
        engine.reload_reviews_if_changed();
        assert!(engine.reviews.prs.is_empty(), "unchanged reviews.json must not be re-read");
        assert!(!engine.dirty);

        // Updated file: atomic save changes inode/mtime and triggers reload + dirty.
        let updated = serde_json::json!({"prs": {"o/r#2": {"rounds": []}}});
        crate::store::save(&path, &updated).unwrap();
        engine.reload_reviews_if_changed();
        assert!(engine.reviews.prs.contains_key("o/r#2"));
        assert!(engine.dirty);

        // File written during `full_scan` (after first board, before `watch()`): picked up.
        crate::store::save(&path, &initial).unwrap();
        let edited = AtomicBool::new(false);
        let during_scan = serde_json::json!({"prs": {"o/r#3": {"rounds": []}}});
        let emit = move |_: &Arc<Board>| {
            if !edited.swap(true, Ordering::SeqCst) {
                crate::store::save(&autoreview::path(), &during_scan).unwrap();
            }
        };
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(emit), tx, Arc::default());
        engine.full_scan();
        assert!(engine.reviews.prs.contains_key("o/r#3"), "reviews written before watch() must be reloaded");

        // File removed: cleared on next check.
        std::fs::remove_file(&path).unwrap();
        engine.reload_reviews_if_changed();
        assert!(engine.reviews.prs.is_empty());
        assert!(engine.reviews_stamp.is_none());

        std::fs::write(home().join("ran"), "").unwrap();
    }

    /// What the engine's thread spends on this Mac's real data: composing the board, hashing it,
    /// each reader's tick and glance, and a big batch from the file watcher. `CODEALONG_BENCH_FS` names folders whose files go in
    /// that batch (as many as there are, up to 30,000), as a build or an install writes them.
    /// `CODEALONG_BENCH_RUNS` says how many times each is timed (20), more for a profile.
    ///
    ///   cd src-tauri && CODEALONG_BENCH_FS=~/projects/app/dist cargo test --lib bench_engine_on_real_data -- --ignored --nocapture
    #[test]
    #[ignore = "reads this Mac's sessions and repos; run by hand"]
    fn bench_engine_on_real_data() {
        use super::*;
        let mut e = snapshot_engine(false, false);
        let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
        let runs: usize = std::env::var("CODEALONG_BENCH_RUNS").ok().and_then(|n| n.parse().ok()).unwrap_or(20);
        let (mut compose, mut sessions, mut hash) = (0.0, 0.0, 0.0);
        for _ in 0..runs {
            let t = Instant::now();
            let _ = e.build_sessions(now_ms());
            sessions += ms(t);
            let t = Instant::now();
            let mut board = e.compose();
            compose += ms(t);
            let t = Instant::now();
            let _ = board_hash(&mut board);
            hash += ms(t);
        }
        let n = runs as f64;
        eprintln!("compose {:.1} ms (of which building sessions {:.1} ms), hash {:.1} ms, over {runs} runs", compose / n, sessions / n, hash / n);
        // Each reader's part of the tick, its look at the processes (listed once, as the engine
        // lists them, off its thread), its glance, and its reading every session afresh, as a
        // glance does for an account whose database changed.
        let t = Instant::now();
        let listed = procs::list(PS_WAIT);
        eprintln!("ps {:.1} ms, {} processes (off the engine's thread)", ms(t), listed.lines.len());
        e.processes = Some(Arc::new(listed));
        for r in &mut e.readers {
            let accounts = harness::accounts_of(&e.cfg, r.harness());
            let (mut tick, mut processes, mut glance) = (0.0, 0.0, 0.0);
            for _ in 0..runs {
                let look = Engine::look(&e.seen, &e.processes, &e.scheduled_targets);
                let t = Instant::now();
                r.tick(&accounts, &look);
                tick += ms(t);
                let t = Instant::now();
                r.processes(&accounts, &look);
                processes += ms(t);
                let t = Instant::now();
                r.glance(&accounts, &look);
                glance += ms(t);
            }
            let t = Instant::now();
            r.scan(&accounts, &Engine::look(&e.seen, &e.processes, &e.scheduled_targets));
            eprintln!("{:<12} tick {:.1} ms, processes {:.1} ms, glance {:.1} ms, reading every session {:.1} ms", r.harness().config(), tick / n, processes / n, glance / n, ms(t));
        }
        let t = Instant::now();
        e.watch();
        eprintln!("watching every folder {:.1} ms", ms(t));
        let Ok(dirs) = std::env::var("CODEALONG_BENCH_FS") else { return };
        let mut paths = Vec::new();
        for dir in std::env::split_paths(&dirs) {
            let mut stack = vec![dir];
            while let Some(d) = stack.pop() {
                let Ok(entries) = std::fs::read_dir(&d) else { continue };
                for entry in entries.flatten() {
                    let p = entry.path();
                    if entry.file_type().is_ok_and(|t| t.is_dir()) {
                        stack.push(p.clone());
                    }
                    if !is_noise(&p) && paths.len() < 30_000 {
                        paths.push(p);
                    }
                }
            }
        }
        let batches = runs.max(1);
        let t = Instant::now();
        for _ in 0..batches {
            e.apply_fs(paths.clone());
        }
        eprintln!("fs batch of {} paths {:.1} ms, over {batches} runs", paths.len(), ms(t) / batches as f64);
    }

    #[test]
    fn starting_board_reads_all_appearance_and_shortcut_fields_from_one_config() {
        use super::*;
        let mut cfg = Config::default();
        cfg.appearance.theme = config::Theme::Dark;
        cfg.appearance.zoom = 110;
        cfg.appearance.glass = false;
        cfg.appearance.show_keys = true;
        cfg.experimental.voice = true;
        cfg.shortcuts.quick_panel = "Ctrl+Shift+K".into();
        let b = starting_board_from(&cfg);
        assert!(b.loading);
        assert_eq!(b.theme, config::Theme::Dark);
        assert_eq!(b.zoom, 110);
        assert!(!b.glass);
        assert!(b.show_keys);
        assert!(b.experimental.voice);
        assert_eq!(b.quick_shortcut, "Ctrl+Shift+K");
    }
}
