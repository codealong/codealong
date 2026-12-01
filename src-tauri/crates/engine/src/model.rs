//! The board as the UI sees it. Field names serialize in camelCase to match `src/types.ts`.
//! Worktrees, sessions and plan usage go to your other devices too, so they're defined in
//! codealong-peer (peer/src/model.rs) and used from here; this file has the rest.

use serde::{Deserialize, Serialize};

use crate::config_types::Theme;
pub use codealong_peer::model::*;

/// The app-wide mark: attention wins over unread results, then running sessions.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LogoStatus {
    Error,
    Needs,
    Unread,
    Working,
    #[default]
    Idle,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RepoSummary {
    pub name: String,
    pub lanes: usize,
    pub folder: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProjectSummary {
    pub name: String,
    pub lanes: usize,
    pub repos: Vec<RepoSummary>,
    /// Cached GitHub organization avatar as a `data:image/…` URL, when the project belongs to one org.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppNames {
    pub terminal: String,
    pub terminal_id: String,
    pub editor: String,
    pub editor_id: String,
    /// The editors installed here, in menu order: the Open in menus list the ones besides
    /// `editor_id`, and a folder opens in one with the target `l|editor|<id>`.
    #[serde(default)]
    pub editors: Vec<crate::config_types::Profile>,
    /// The editor a PR's changed file opens in as a diff (editors.rs `diff_editor`): yours when it
    /// can, else the first installed that can; none when none can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diff_editor: Option<crate::config_types::Profile>,
    /// `[apps] new_terminal`: where a terminal Codealong opens goes.
    pub new_terminal: crate::config_types::NewTerminal,
    /// `[apps] run_in`: where a session's new terminals and the commands run from it open.
    #[serde(default)]
    pub run_in: crate::config_types::RunIn,
}

/// A configured account and whether it's ready, for the Accounts dialog.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    pub name: String,
    pub harness: String,
    pub home: String,
    pub command: Option<String>,
    /// Where its sessions start unless you pick another (config.toml's `start`).
    pub start: Option<String>,
    /// config.toml's `acp`, `monthly`, `per_token` and `usage_cap`, named as there: Settings saves the
    /// accounts whole, so it hands back what it was given.
    pub acp: Option<String>,
    pub monthly: Option<f64>,
    #[serde(rename = "per_token")]
    pub per_token: bool,
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "usage_cap")]
    pub usage_cap: Option<u8>,
    /// Turned off (config.toml's `disabled`): Codealong starts nothing on it.
    pub disabled: bool,
    /// config.toml's `chrome_profile`, named as there: the Chrome profile the pages its sessions
    /// make open in.
    #[serde(default, skip_serializing_if = "Option::is_none", rename = "chrome_profile")]
    pub chrome_profile: Option<String>,
    /// Its harness records the pages its sessions make (`Adapter::artifact_needles`), so a Chrome
    /// profile set for it has something to open: Settings offers one only then.
    #[serde(default)]
    pub makes_pages: bool,
    /// Its harness can give a new account what you made in this one's folder
    /// (`Adapter::copy_settings`): Settings offers this account to copy from then.
    #[serde(default)]
    pub copies_settings: bool,
    pub folder_exists: bool,
    pub signed_in: bool,
    pub email: Option<String>,
    /// What Settings says of its sign-in in place of the email (`Adapter::sign_in_note`).
    pub sign_in_note: Option<String>,
    /// Its command line's program when it isn't on this Mac (`Adapter::missing_cli`): Settings
    /// offers a session that installs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_cli: Option<String>,
}

/// Something in the background that isn't working: a file that doesn't read, GitHub not
/// answering. It's said in the windows until it's put right or you dismiss it. What goes wrong
/// with something you just did is never one of these: the window you did it in says so.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    /// What it's about (`config`, `github`, `watch`, `todos`, `pr-links`, `previews`,
    /// `reusable`, `held`, `limits`), one of each at most. A window knows one it has dismissed by this
    /// and its title.
    pub key: String,
    /// A few words, for where there's room for no more.
    pub title: String,
    /// The whole of it.
    pub text: String,
    /// When what it tells of ends, where that's known: the hour of a rate limit.
    #[serde(default)]
    pub until: Option<i64>,
    /// The PR (`owner/name#number`) whose review didn't start or wasn't posted, which the notice
    /// offers to try again (autoreview.rs `again`).
    #[serde(default)]
    pub review_again: Option<String>,
    /// The account whose sign-in was turned down, which the notice offers to sign in
    /// (`board::signed_out_notices`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sign_in: Option<String>,
    /// What a terminal shows that the notice is about, to be drawn as it's laid out: the screen a
    /// start that never made its session waits on (origins.rs `stuck_notices`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub generated_at: i64,
    /// Which of the engine's published boards it is, counted from 1 at launch; 0 for one never
    /// published (a `--snapshot`). What the windows are sent of a board changes the one before it
    /// by this number (windowfeed.rs).
    #[serde(default)]
    pub rev: u64,
    /// Shared by every window and the Dock, independent of view and project filters.
    #[serde(default)]
    pub logo_status: LogoStatus,
    pub apps: AppNames,
    pub projects: Vec<ProjectSummary>,
    pub lanes: Vec<Lane>,
    /// What isn't working in the background, for the windows to say until it's put right.
    pub notices: Vec<Notice>,
    /// True until the first full scan has finished.
    pub loading: bool,
    /// When PRs were last loaded from GitHub.
    pub github_at: Option<i64>,
    /// GitHub's first poll has ended: until then, the PRs here, and the reviews asked of you
    /// among them, are only what's come so far (`GhPoll::polled`, sounds.rs, and the PRs
    /// view's boardLists.ts `prsRead`).
    #[serde(default)]
    pub github_polled: bool,
    /// When each repo's PRs here were last as GitHub had them, by slug (`GhPoll::current`): a
    /// repo whose read fails, or is still on its way, keeps its earlier time, and one polled but
    /// never read has none.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub github_current: std::collections::BTreeMap<String, Option<i64>>,
    pub usage: Vec<Usage>,
    /// Whether each account's provider may train on what it sends (training.rs), for the
    /// accounts read so far, in config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    pub training: Vec<crate::training::Training>,
    /// The limit resets each account holds (resets.rs), for the accounts read so far, in config
    /// order. This Mac's own: not sent to other devices.
    #[serde(default)]
    pub resets: Vec<crate::resets::Resets>,
    /// Where each boundary group member's sign-in stands (signin.rs), for the accounts read so
    /// far, in config order. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<crate::signin::SignIn>,
    /// The MCP servers each account's agents have (mcp.rs), for the accounts read so far, in
    /// config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    pub mcp: Vec<crate::mcp::Mcp>,
    /// The side conversations asked here (side.rs `glances`), kept and open, by the key of the
    /// session or PR they're about, the latest started first. This Mac's own: not sent to other
    /// devices.
    #[serde(default)]
    pub sides: std::collections::BTreeMap<String, Vec<crate::side::Glance>>,
    /// The starts a session's agent asked for whose sessions aren't here yet (starting.rs
    /// `by_session`), by the key of the session that asked, the latest first. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub starting: std::collections::BTreeMap<String, Vec<crate::starting::Starting>>,
    /// Codealong's own terminals (terminals.rs), by the key of the session each is for, in the
    /// order they were opened. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub terminals: std::collections::BTreeMap<String, Vec<crate::terminals::Glance>>,
    /// The sessions that are listening (listen.rs `glances`), by session key. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub listenings: std::collections::BTreeMap<String, crate::listen::Glance>,
    /// The meeting in your calendar that's about to start or just has, on offer to take its notes
    /// (meetings.rs `on_offer`). This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<crate::meetings::Offer>,
    /// The meeting the windows count down to before it's offered (meetings.rs
    /// `counting_down`). This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting_soon: Option<crate::ear::Meeting>,
    /// Pinned session keys, in order.
    pub pinned: Vec<String>,
    /// Pinned worktrees (lane ids), in order.
    pub pinned_worktrees: Vec<String>,
    /// Pinned PRs (`owner/name#number`), in order.
    #[serde(default)]
    pub pinned_prs: Vec<String>,
    /// Every PR in the repos the projects cover, newest activity first.
    pub prs: Vec<PrItem>,
    /// Who `gh` is signed in as.
    pub github_login: Option<String>,
    /// How busy this machine is (load.rs), which your other machines are told too (peers.rs);
    /// none until it's first read.
    #[serde(default)]
    pub load: Option<Load>,
    /// Light, dark, or following macOS, from config.toml.
    pub theme: Theme,
    /// How big the board's windows draw, in percent, from config.toml (zoom.rs).
    #[serde(default)]
    pub zoom: u32,
    /// Whether the board's windows show what's behind them through macOS's glass, from
    /// config.toml's `[appearance] glass` (glass.rs, `src/glass.ts`).
    #[serde(default)]
    pub glass: bool,
    /// Whether keyboard shortcuts show all the time, from config.toml's `[appearance] show_keys`
    /// (`src/keysShown.ts`), on by default; off, they show while ⌘ or ⌃ is held. An older
    /// engine's board that doesn't say is read as on.
    #[serde(default = "crate::config_types::default_show_keys")]
    pub show_keys: bool,
    /// Whether a session the quick panel starts in the background or in Codealong is shown in the
    /// main window as it starts, from config.toml's `[sessions] show_started` (src/newSession.ts).
    #[serde(default)]
    pub show_started: bool,
    /// How tool calls appear in conversations, from config.toml's `[appearance] tools`
    /// (`src/toolDisplay.ts`).
    #[serde(default)]
    pub tools: crate::config_types::ToolDisplay,
    /// True while `[debug] perf_log` is on, so windows report their timings too.
    pub perf_log: bool,
    /// Every todo, in your order.
    pub todos: Vec<crate::todos::Todo>,
    /// todos.json didn't read the last time it was read: `todos` is what it held before, or
    /// none since the app started. Until the first scan ends (`loading`) there are none either.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub todos_unreadable: bool,
    /// Today on this Mac's clock, as a due date is written (`2026-11-18`): which todos are due
    /// goes by it (barfeed.rs `todo_lists`), and the board changing as the day turns is what
    /// brings them in on a board that's otherwise quiet.
    #[serde(default)]
    pub today: String,
    /// The todos that wait on you, due and ready to start, as of `today` (barfeed.rs
    /// `todo_queue`): the bar's feed, the main window's Todo panel and the waiting window go
    /// through them. None from an engine that didn't say.
    #[serde(default)]
    pub todo_queue: crate::barfeed::TodoQueue,
    /// The next time, epoch milliseconds, a todo's standing in what waits on you changes by the
    /// clock alone: a snooze ending (todos.rs `todo_clock`). It changes as that time passes, so
    /// the board does, and a quiet board still brings the change to the bar. None with nothing
    /// ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_clock: Option<i64>,
    /// Todo labels, in your order.
    pub labels: Vec<crate::todos::Label>,
    /// The quick panel's shortcut, from config.toml; empty when it's off.
    pub quick_shortcut: String,
    /// The shortcut that opens the quick panel set to a chat in no project, from config.toml;
    /// empty when it's off.
    #[serde(default)]
    pub chat_shortcut: String,
    /// The shortcut that goes through what waits on you, from config.toml; empty when it's off.
    pub waiting_shortcut: String,
    /// Improve Codealong's shortcut, from config.toml; empty when it's off.
    #[serde(default)]
    pub improve_shortcut: String,
    /// The shortcut that brings the board's window forward, from config.toml; empty when it's off.
    #[serde(default)]
    pub main_window_shortcut: String,
    /// The shortcuts held to talk, to the session you're looking at and to your orchestrator,
    /// from config.toml; empty when they're off, as they are until `experimental.voice` is on.
    #[serde(default)]
    pub talk_shortcut: String,
    #[serde(default)]
    pub talk_orchestrator_shortcut: String,
    /// The shortcut that opens the quick panel set to listen to a meeting, from config.toml;
    /// empty when it's off, as it is until `experimental.voice` is on.
    #[serde(default)]
    pub listen_shortcut: String,
    /// Where a session that improves Codealong goes: its project and worktree, or its source in
    /// no project yet (improve.rs).
    #[serde(default)]
    pub improve: crate::improve_model::Improve,
    /// What Codealong asks decision models, from `[decisions]` in config.toml. Missing from an
    /// engine from before it (which sent `jev`): all off.
    #[serde(default)]
    pub decisions: crate::config_types::DecisionsCfg,
    /// `[queue]` from config.toml as the windows go by it (config.rs `QueueCfg::settled`): what
    /// waits on you in the order the queue goes to it, and how many days ahead of its due date a
    /// todo comes due (barfeed.rs `todo_lists`). An older engine's board that doesn't say is read
    /// as the default.
    #[serde(default)]
    pub queue: crate::config_types::QueueCfg,
    /// The experiments turned on, from `[experimental]` in config.toml: boards, for the main
    /// window's Board view and Add to board.
    #[serde(default)]
    pub experimental: crate::config_types::ExperimentalCfg,
    /// `[reviews]` from config.toml: whether PRs that wait on your review are reviewed without
    /// being asked (autoreview.rs), on which account, and whether each review is posted.
    #[serde(default)]
    pub reviews: crate::config_types::ReviewsCfg,
    /// Open todos whose work Jev says looks done, by todo id (todojev.rs).
    pub todo_hints: std::collections::BTreeMap<String, TodoHint>,
    /// `[devices]` from config.toml: your other devices (peers.rs), which follows it from here.
    #[serde(default)]
    pub devices: crate::config_types::DevicesCfg,
    /// `[[projects]]` as config.toml has them, for putting other devices' worktrees into this
    /// device's projects (peers.rs). The windows get the projects as `projects`.
    #[serde(skip)]
    pub project_rules: Vec<crate::config_types::ProjectCfg>,
    /// `[limits] when_hit`: whether a session a usage limit stopped is moved by itself
    /// (limits.rs) or only offered a move.
    #[serde(default)]
    pub when_limited: crate::config_types::WhenLimited,
    /// Session automation settings on this device, for scheduling work from this board.
    #[serde(default)]
    pub sessions: crate::config_types::SessionsCfg,
    /// `[pull_requests] nudge_about`: what a PR whose nudge is on tells its session about
    /// (nudges.rs), which its card says.
    #[serde(default)]
    pub nudge_about: crate::config_types::NudgeAbout,
    /// What becomes of each nudged PR's news while its primary session, on this Mac, isn't running,
    /// by the PR's key (nudges.rs `stopped_primaries`): what the nudger goes by, and the PR's card
    /// says.
    #[serde(default)]
    pub pr_stopped: std::collections::BTreeMap<String, crate::nudges::Stopped>,
    /// Your `[repos."github.com/…"]` tables from config.toml, by key: your settings for particular
    /// repos' pull requests.
    #[serde(default)]
    pub repos: std::collections::BTreeMap<String, crate::config_types::RepoCfg>,
    /// The team settings read from repos' `.codealong/config.toml` (teamfile.rs), by repo and
    /// branch, each with what it offers you.
    #[serde(default)]
    pub team_files: Vec<crate::teamfile::TeamFile>,
    /// Each repo's settings where they differ from yours everywhere, for what acts on its pull
    /// requests (autoreview.rs, nudges.rs). Not sent: the windows have `repos` and `team_files`.
    #[serde(skip)]
    pub repo_settings: crate::teamfile::RepoSettings,
    /// The schedules (schedules.rs), with what happened to each, for the Schedules view. This
    /// machine's own: not sent to other devices, which have their own copies of the ones they share
    /// (`shared_schedules`).
    #[serde(default)]
    pub schedules: Vec<crate::schedules::Item>,
    /// schedules.json or schedule-runs.json doesn't read: why, for the Schedules view, which shows
    /// what they held before. Nothing writes over them meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedules_problem: Option<String>,
    /// Your machines that share automations, as their feeds said (shared.rs), for the scheduler:
    /// which of them runs a schedule they share (schedules/machines.rs). Not the windows'.
    #[serde(skip)]
    pub machines: std::sync::Arc<crate::shared::Machines>,
    /// The schedules this machine shares with your others, as its feed tells them (peerfeed.rs).
    #[serde(skip)]
    pub shared_schedules: codealong_peer::schedules::Shared,
    /// Count of archived own sessions per project, for displaying Archived section totals while
    /// archived sessions stay off `lanes` and load on demand via `archived_sessions`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, usize>>", optional))]
    pub archived_counts: std::collections::BTreeMap<String, usize>,
    /// Monotonically bumps when the on-demand archived session index changes (archiving,
    /// unarchiving, renaming, or relabelling an archived session), so open Archived views refresh
    /// without re-querying on every live session tick.
    #[serde(default)]
    pub archived_rev: u64,
    /// PRs (`prlinks::pr_key`) merged recently through Codealong's own merge box (`Engine::merged_here`),
    /// so the nudger knows you merged them rather than the PR's session. Not sent to windows.
    #[serde(skip)]
    pub merged_here: std::collections::HashSet<String>,
}


impl Board {
    pub fn automation_blocked(&self, key: &str) -> bool {
        self.session(key).is_some_and(|(_, s)| self.sessions.blocks(s))
    }

    /// A session and the lane it's listed under as its own, else one it visits (`board::home`).
    /// Its home lane and session for `key`: prefers a lane where the session lives (`visitor.is_none()`),
    /// falling back to any visiting copy.
    pub fn session(&self, key: &str) -> Option<(&Lane, &Session)> {
        home(&self.lanes, key)
    }
}

/// The lane and session for `key`: prefers the lane where the session lives (`visitor.is_none()`),
/// falling back to any visiting copy.
pub fn home<'a>(lanes: &'a [Lane], key: &str) -> Option<(&'a Lane, &'a Session)> {
    let find = |own: bool| lanes.iter().find_map(|l| l.sessions.iter().find(|s| s.key == key && (!own || s.visitor.is_none())).map(|s| (l, s)));
    find(true).or_else(|| find(false))
}

/// Why a todo looks done: how sure Jev is, and what showed it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TodoHint {
    pub p: f64,
    pub why: String,
}

/// A PR in the PRs view, with the worktrees and sessions that worked on it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrItem {
    /// `owner/name#number`.
    pub key: String,
    pub repo_slug: String,
    pub repo: String,
    pub project: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub author: Option<String>,
    /// You opened it.
    pub mine: bool,
    /// Your review is requested.
    pub review_requested: bool,
    /// Who asked for it, when GitHub says; often not the author.
    #[serde(default)]
    pub requested_by: Option<String>,
    /// When your review was last asked for, when GitHub says: what the review waits on you since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested_at: Option<i64>,
    /// Whose reviews it still waits on besides yours (`review_requested`), as its review requests
    /// list them: people by their login, teams by their name. Only an open PR's, and only one the
    /// board reads (github.rs `asked_of_whom`); its card says them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reviewers_asked: Vec<String>,
    /// You snoozed your review from Codealong until then (`board::apply_review_snoozes`): it's
    /// out of Review requested, the floating bar's reviews and the mark until the time comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    /// What wakes the PR's snooze early before `snoozed_until`, when snoozed until an event.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_wake: Option<SnoozeWake>,
    /// Its primary session is told of what happens on it (nudges.rs): turned on for this PR, from
    /// its card or menu or by `codealong pr nudge`, or for every PR of yours by `[pull_requests]
    /// nudge_by_default` unless turned off for this one. Said only while it's open.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nudge: bool,
    /// The nudge is on through `[pull_requests] nudge_by_default`, not turned on for this PR.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub nudge_by_default: bool,
    /// Watched, from its card or by `codealong pr watch`: its nudge tells of everything, whatever
    /// `[pull_requests] nudge_about` says (nudges.rs `about_of`), and wakes its primary session for
    /// it. Starting a watch picks that session as the PR's primary, and it's said only while one
    /// picked is: archived, a session isn't listed and the next takes over, which never asked to
    /// watch. Said after it ended too, so that its ending is told.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub watched: bool,
    /// Your review of it goes ahead of the sessions that need you in what waits on you, as
    /// `[pull_requests] reviews_first` goes for its repo (config.rs `pull_requests_for`). Said only
    /// while it's on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub review_first: bool,
    /// It's yours, GitHub would merge it now and you may (`PrRaw::writes`), and nothing else
    /// brings it to you: no session of it is at work, and its primary session doesn't wait on you
    /// with Merge and done on its strip. board.rs `pr_item` says whether it's yours to merge, and
    /// `merge_waits` keeps it only for the rest. It waits on you to merge it as a review does, until you
    /// merge it or snooze it (`snoozed_until`). Said only while that's so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub waits_to_merge: bool,
    /// Its primary session did none of the PR's work itself (board.rs `pr_item`): it took the PR
    /// over from a helper it started, or was picked, by hand, by a watch, or as the copy a primary
    /// was resumed as. It's told of what happens on the PR, but the PR isn't its work: merging it
    /// doesn't make that session done, nor finished, its own work elsewhere isn't the PR's, and
    /// Codealong's review of a PR of yours isn't handed to it. Said only while that's so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub taken_over: bool,
    /// The session that's the PR's own, of `sessions`, by key: the one picked as its primary,
    /// else the one that pushed to its branch most, the one that opened it winning a tie, else
    /// the one that started first (board.rs `pr_primary`). Only it is nudged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<String>,
    /// Why `primary` is the one it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_by: Option<PrimaryBy>,
    pub head: String,
    pub base: Option<String>,
    pub checks: Checks,
    pub merge: Merge,
    pub additions: u64,
    pub deletions: u64,
    pub changed_files: u64,
    pub created_at: i64,
    pub updated_at: i64,
    pub merged_at: Option<i64>,
    pub closed_at: Option<i64>,
    /// Worktrees that hold the PR: the ones whose heading in Sessions shows it.
    pub lanes: Vec<String>,
    /// The sessions that worked on the PR, each with the worktree it's listed under: archived
    /// ones too, which are never its primary (board.rs `pr_primary`).
    pub sessions: Vec<PrSession>,
    /// The commit its branch is at, when GitHub says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_oid: Option<String>,
    /// Which harness wrote the PR when its head commit or description says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authored_by: Option<Harness>,
    /// Its labels on GitHub, in the order of their names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<PrLabel>,
    /// Where Codealong's own review of it stands, once it's had one (autoreview.rs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_review: Option<AutoReview>,
    /// The review you last submitted on it, once you have (github.rs `last_review_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_review: Option<LastReview>,
    /// It's approved only by approvals of an earlier commit (github.rs `stale_approval_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale_approval: Option<StaleApproval>,
    /// Whose move it is, where that says more than its review state (`board::turn_of`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<Turn>,
    /// What this machine's automatic reviews of it come to (autoreview.rs `shared_review`), as its
    /// feed tells your other machines (peerfeed.rs), which weigh it as this one does.
    #[serde(skip)]
    pub shared_review: codealong_peer::pr::SharedReview,
}

/// Whose move an open PR is, where its review state doesn't say: GitHub keeps a request for
/// changes until its reviewer approves or dismisses it, whatever comes after (`board::turn_of`).
/// A PR's card tells your other devices of it in this shape, so it's codealong-peer's.
pub use codealong_peer::pr::{Turn, TurnKind};

/// The review you last submitted on a PR, as GitHub has it (`viewerLatestReview`, which leaves a
/// draft out): what it said and the commit it was of, which tells a PR whose review is asked of
/// you again after you gave it from one you've reviewed as it is.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LastReview {
    pub state: LastReviewState,
    /// The commit it was of; none where GitHub doesn't say.
    pub commit: Option<String>,
    pub at: Option<i64>,
}

/// What your last review of a PR said. One GitHub dismissed (by hand, or by new commits where the
/// repo dismisses stale approvals) no longer says which it was.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LastReviewState {
    Approved,
    Changes,
    Commented,
    Dismissed,
}

impl From<crate::config_types::Verdict> for LastReviewState {
    fn from(v: crate::config_types::Verdict) -> Self {
        match v {
            crate::config_types::Verdict::Approve => LastReviewState::Approved,
            crate::config_types::Verdict::RequestChanges => LastReviewState::Changes,
            crate::config_types::Verdict::Comment => LastReviewState::Commented,
        }
    }
}

/// Where a round of Codealong's automatic review of a PR stands (autoreview.rs).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ReviewStage {
    /// Its commit is to be reviewed, and no session has started on it yet: it's waiting for its
    /// branch to hold still, or for another review to finish. Only ever shown, never kept.
    Queued,
    /// Its session is reviewing it.
    Reviewing,
    /// Reviewed, and posted on the PR as a comment.
    Posted,
    /// Reviewed, and put in a draft review on your account, for you to finish.
    Drafted,
    /// Reviewed, and left in its session: config.toml says not to post.
    Kept,
    /// Its agent said it couldn't review it.
    Skipped,
    /// It didn't get done.
    Failed,
}

/// Codealong's automatic review of a PR, for its card: the latest round.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AutoReview {
    pub stage: ReviewStage,
    /// The commit it reviews, as GitHub names it.
    pub head: String,
    /// The reviewer's part in it, with its session.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub parts: Vec<ReviewPart>,
    /// When the round began, or ended once it has.
    pub at: i64,
    /// The latest review it posted, by its link: this round's, else an earlier one's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    /// Why it was skipped or didn't get done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How many rounds the PR has had, this one with them.
    pub rounds: usize,
    /// The PR has new commits since this round's: another follows while it waits on your review.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub behind: bool,
    /// Its review of the PR's commit isn't done yet, so the PR is held out of what waits on you
    /// (`PrItem::waits_on_review`) until it is: you review it once the agent has.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds: bool,
    /// It's a review of a PR of yours (`[reviews.own]`), which goes back to the session that
    /// opened it rather than to GitHub.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub own: bool,
    /// The session this round's review was sent to, and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at: Option<i64>,
    /// The session it goes back to, which can be sent it now: it runs here and doesn't wait on
    /// you, for the Review tab's Send.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sendable: Option<String>,
    /// What this round's agent would do with the PR, which its windows suggest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggests: Option<crate::config_types::Verdict>,
    /// The commit the agent's latest written review approved, when that review approves someone
    /// else's PR that still waits on your review (`autoreview::wants`): what's asked of you is a
    /// sign-off once it's of the PR's commit (prStatus.ts `agentApproves`), and one of an earlier
    /// commit says what the agent made of it while the commits since are reviewed, which hold the
    /// PR out of what waits on you as any new commits do (autoreview.rs `apply`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approves: Option<String>,
    /// What its review was submitted as yours as (`[reviews] submit`), and when.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted: Option<crate::config_types::Verdict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitted_at: Option<i64>,
    /// The machine whose review this is, when it's another of yours: your machines review a PR
    /// on one of them (autoreview.rs `reviewer_of`), and the others show its round.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// The sessions its earlier rounds asked that no round goes to again, another having the
    /// reviewer's place since (autoreview.rs `Tracked::replaced`): they're done with
    /// (reviewdone.rs). The engine's own, which no window is sent.
    #[serde(skip)]
    pub replaced: Vec<String>,
}

/// Where the reviewer's part in a round stands (autoreview.rs).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PartState {
    /// Its session is reviewing.
    Reviewing,
    /// Its review is written.
    Done,
    /// Its agent said it couldn't review it.
    Skipped,
    /// It didn't get done.
    Failed,
}

/// The reviewer's part in a round, for a PR's card.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ReviewPart {
    /// The reviewer, by its account and model (`claude opus`), or `auto`.
    pub who: String,
    /// Its session, once known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    pub state: PartState,
    /// Why it was skipped or didn't get done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl PrItem {
    /// It's open, your review is asked for, you haven't snoozed it, and Codealong's agent isn't
    /// still reviewing it (`AutoReview::holds`): what the floating bar lists and the mark says
    /// needs you.
    pub fn waits_on_review(&self) -> bool {
        self.review_requested && self.state.is_open() && self.snoozed_until.is_none() && !self.auto_review.as_ref().is_some_and(|a| a.holds)
    }

    /// It waits on you to merge it (`waits_to_merge`), and you haven't snoozed it: the floating
    /// bar lists it in its own pill and the queue goes to it in its own kind (`merges`).
    pub fn waits_on_merge(&self) -> bool {
        self.waits_to_merge && self.state.is_open() && self.snoozed_until.is_none()
    }
}

/// A session that worked on a PR.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrSession {
    pub key: String,
    /// The lane it's listed under: its own, or the worktree it made or worked in.
    pub lane: String,
    /// How often its records show it pushed to the PR's branch before the PR ended.
    #[serde(default)]
    pub pushes: u32,
    /// One on another of your machines is the PR's primary session there, which that machine's
    /// nudges tell, and this is why (peerfeed.rs `pr_sessions_for_windows`). This machine's own is
    /// the PR's `primary`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary: Option<PrimaryBy>,
}

/// Why a PR's primary session is the one it is (board.rs `pr_primary`). A PR's card tells your
/// other machines of it in this shape, so it's codealong-peer's.
pub use codealong_peer::pr::PrimaryBy;
