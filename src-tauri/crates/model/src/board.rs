//! The board as the UI sees it. Field names serialize in camelCase to match `src/types.ts`.
//! Core model types (summaries, accounts, notices, PR items, automatic reviews, and peer types)
//! are core.rs's; this file holds the full desktop `Board` envelope aggregating the engine's
//! feature snapshots, whose types are this crate's too (a module an area). The engine's model.rs
//! re-exports both.

use serde::{Deserialize, Serialize};

use crate::config_types::Theme;
use crate::core::*;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub generated_at: i64,
    /// Which of the engine's published boards it is, counted from 1 at launch; 0 for one never
    /// published (a `--snapshot`). What the windows are sent of a board changes the one before it
    /// by this number (windowfeed.rs).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    /// True while the engine is still starting or waiting for its first GitHub poll to end so
    /// peer feeds hold off on publishing an empty or partial PR list (not sent to windows).
    #[serde(skip)]
    pub github_prs_loading: bool,
    /// When each repo's PRs here were last as GitHub had them, by slug (`GhPoll::current`): a
    /// repo whose read fails, or is still on its way, keeps its earlier time, and one polled but
    /// never read has none.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub github_current: std::collections::BTreeMap<String, Option<i64>>,
    pub usage: Vec<Usage>,
    /// Whether each account's provider may train on what it sends (training.rs), for the
    /// accounts read so far, in config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub training: Vec<crate::training::Training>,
    /// The limit resets each account holds (resets.rs), for the accounts read so far, in config
    /// order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub resets: Vec<crate::resets::Resets>,
    /// Whether each account's command line is the newest there is (cliversion.rs), for the accounts
    /// read so far, in config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub cli_versions: Vec<crate::cliversion::CliVersion>,
    /// Where each boundary group member's sign-in stands (signin.rs), for the accounts read so
    /// far, in config order. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<crate::signin::SignIn>,
    /// The MCP servers each account's agents have (mcp.rs), for the accounts read so far, in
    /// config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub mcp: Vec<crate::mcp::Mcp>,
    /// Default mode, model, effort and start place for each configured account
    /// (`account_defaults.rs`), in config order. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub account_defaults: Vec<crate::core::AccountDefaults>,
    /// The side conversations asked here (side.rs `glances`), kept and open, by the key of the
    /// session or PR they're about, the latest started first. This Mac's own: not sent to other
    /// devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub sides: std::collections::BTreeMap<String, Vec<crate::side::Glance>>,
    /// The starts a session's agent asked for whose sessions aren't here yet (starting.rs
    /// `by_session`), by the key of the session that asked, the latest first. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub starting: std::collections::BTreeMap<String, Vec<crate::starting::Starting>>,
    /// Codealong's own terminals (terminals.rs), by the key of the session each is for, in the
    /// order they were opened. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub terminals: std::collections::BTreeMap<String, Vec<crate::terminals::Glance>>,
    /// The sessions that are listening (listen.rs `glances`), by session key. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub todo_queue: crate::barfeed::TodoQueue,
    /// The next time, epoch milliseconds, a todo's standing in what waits on you changes by the
    /// clock alone: a snooze ending (todos.rs `todo_clock`). It changes as that time passes, so
    /// the board does, and a quiet board still brings the change to the bar. None with nothing
    /// ahead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub todo_clock: Option<i64>,
    /// Todo labels, in your order.
    pub labels: Vec<Label>,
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub queue: crate::config_types::QueueCfg,
    /// The experiments turned on, from `[experimental]` in config.toml: boards, for the main
    /// window's Board view and Add to board.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub experimental: crate::config_types::ExperimentalCfg,
    /// `[reviews]` from config.toml: whether PRs that wait on your review are reviewed without
    /// being asked (autoreview.rs), on which account, and whether each review is posted.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub nudge_about: crate::config_types::NudgeAbout,
    /// What becomes of each nudged PR's news while its primary session, on this Mac, isn't running,
    /// by the PR's key (nudges.rs `stopped_primaries`): what the nudger goes by, and the PR's card
    /// says.
    #[serde(default)]
    pub pr_stopped: std::collections::BTreeMap<String, crate::nudges::Stopped>,
    /// The bot each PR is with, by the PR's key as the board has it: the one that asks you about it
    /// (engine bots/owner.rs). None for a PR that's no bot's, as a merged one is unless it's handed
    /// over still.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub pr_bots: std::collections::BTreeMap<String, crate::bots::PrBot>,
    /// Your `[repos."github.com/…"]` tables from config.toml, by key: your settings for particular
    /// repos' pull requests.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub repos: std::collections::BTreeMap<String, crate::config_types::RepoCfg>,
    /// The team settings read from repos' `.codealong/config.toml` (teamfile.rs), by repo and
    /// branch, each with what it offers you.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub team_files: Vec<crate::teamfile::TeamFile>,
    /// Each repo's settings where they differ from yours everywhere, for what acts on its pull
    /// requests (autoreview.rs, nudges.rs). Not sent: the windows have `repos` and `team_files`.
    #[serde(skip)]
    pub repo_settings: crate::teamfile::RepoSettings,
    /// The schedules (schedules.rs), with what happened to each, for the Schedules view. This
    /// machine's own: not sent to other devices, which have their own copies of the ones they share
    /// (`shared_schedules`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub schedules: Vec<crate::schedules::Item>,
    /// schedules.json or schedule-runs.json doesn't read: why, for the Schedules view, which shows
    /// what they held before. Nothing writes over them meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedules_problem: Option<String>,
    /// The schedules in schedules.json this version can't read: kept as they are, and not run
    /// (schedules/unread.rs).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub unread_schedules: Vec<crate::schedules::UnreadSchedule>,
    /// The bots (bots.rs), with their sessions and what came of what was sent to them, for Sessions,
    /// Schedules and the quick panel. This machine's own: a bot runs on the machine it's on.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bots: Vec<crate::bots::Item>,
    /// Your machines that share automations, as their feeds said (shared.rs), for the scheduler:
    /// which of them runs a schedule they share (schedules/machines.rs). Not the windows'.
    #[serde(skip)]
    pub machines: std::sync::Arc<crate::shared::Machines>,
    /// The schedules this machine shares with your others, as its feed tells them (peerfeed.rs).
    #[serde(skip)]
    pub shared_schedules: codealong_peer_types::schedules::Shared,
    /// Count of archived own sessions per project, for displaying Archived section totals while
    /// archived sessions stay off `lanes` and load on demand via `archived_sessions`.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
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
    /// Clones only the board's lightweight header fields, leaving its five largest collections
    /// (`lanes`, `prs`, `schedules`, `todos`, `bots`) empty so incremental delta reconstruction
    /// (`windowfeed::apply_push_with_notices`) never deep-clones those collections just to discard
    /// them. The exhaustive struct literal ensures any newly added `Board` field is a compile error.
    pub fn clone_header(&self) -> Self {
        Board {
            generated_at: self.generated_at,
            rev: self.rev,
            logo_status: self.logo_status,
            apps: self.apps.clone(),
            projects: self.projects.clone(),
            lanes: Vec::new(),
            notices: self.notices.clone(),
            loading: self.loading,
            github_at: self.github_at,
            github_polled: self.github_polled,
            github_prs_loading: self.github_prs_loading,
            github_current: self.github_current.clone(),
            usage: self.usage.clone(),
            training: self.training.clone(),
            resets: self.resets.clone(),
            cli_versions: self.cli_versions.clone(),
            sign_ins: self.sign_ins.clone(),
            mcp: self.mcp.clone(),
            account_defaults: self.account_defaults.clone(),
            sides: self.sides.clone(),
            starting: self.starting.clone(),
            terminals: self.terminals.clone(),
            listenings: self.listenings.clone(),
            meeting: self.meeting.clone(),
            meeting_soon: self.meeting_soon.clone(),
            pinned: self.pinned.clone(),
            pinned_worktrees: self.pinned_worktrees.clone(),
            pinned_prs: self.pinned_prs.clone(),
            prs: Vec::new(),
            github_login: self.github_login.clone(),
            load: self.load.clone(),
            theme: self.theme,
            zoom: self.zoom,
            glass: self.glass,
            show_keys: self.show_keys,
            show_started: self.show_started,
            tools: self.tools,
            perf_log: self.perf_log,
            todos: Vec::new(),
            todos_unreadable: self.todos_unreadable,
            today: self.today.clone(),
            todo_queue: self.todo_queue.clone(),
            todo_clock: self.todo_clock,
            labels: self.labels.clone(),
            quick_shortcut: self.quick_shortcut.clone(),
            chat_shortcut: self.chat_shortcut.clone(),
            waiting_shortcut: self.waiting_shortcut.clone(),
            improve_shortcut: self.improve_shortcut.clone(),
            main_window_shortcut: self.main_window_shortcut.clone(),
            talk_shortcut: self.talk_shortcut.clone(),
            talk_orchestrator_shortcut: self.talk_orchestrator_shortcut.clone(),
            listen_shortcut: self.listen_shortcut.clone(),
            improve: self.improve.clone(),
            decisions: self.decisions.clone(),
            queue: self.queue.clone(),
            experimental: self.experimental.clone(),
            reviews: self.reviews.clone(),
            todo_hints: self.todo_hints.clone(),
            devices: self.devices.clone(),
            project_rules: self.project_rules.clone(),
            when_limited: self.when_limited,
            sessions: self.sessions.clone(),
            nudge_about: self.nudge_about.clone(),
            pr_stopped: self.pr_stopped.clone(),
            pr_bots: self.pr_bots.clone(),
            repos: self.repos.clone(),
            team_files: self.team_files.clone(),
            repo_settings: self.repo_settings.clone(),
            schedules: Vec::new(),
            schedules_problem: self.schedules_problem.clone(),
            unread_schedules: self.unread_schedules.clone(),
            bots: Vec::new(),
            machines: std::sync::Arc::clone(&self.machines),
            shared_schedules: self.shared_schedules.clone(),
            archived_counts: self.archived_counts.clone(),
            archived_rev: self.archived_rev,
            merged_here: self.merged_here.clone(),
        }
    }

    pub fn automation_blocked(&self, key: &str) -> bool {
        self.session(key).is_some_and(|(_, s)| self.sessions.blocks(s))
    }

    /// Its home lane and session for `key`: prefers a lane where the session lives (`visitor.is_none()`),
    /// falling back to any visiting copy.
    pub fn session(&self, key: &str) -> Option<(&Lane, &Session)> {
        home(&self.lanes, key)
    }
}

/// Clones a `Lane`'s lightweight metadata without cloning `sessions`, avoiding a redundant copy
/// of every session when reconstructing deltas (`windowfeed.rs`) or building `ArchivedIndex`
/// (`archived.rs`). The exhaustive struct literal ensures any newly added `Lane` field is a compile error.
pub fn clone_lane_header(lane: &Lane) -> Lane {
    Lane {
        id: lane.id.clone(),
        project: lane.project.clone(),
        repo: lane.repo.clone(),
        repo_slug: lane.repo_slug.clone(),
        repo_slug_now: lane.repo_slug_now.clone(),
        path: lane.path.clone(),
        callsign: lane.callsign.clone(),
        origin: lane.origin,
        branch: lane.branch.clone(),
        detached: lane.detached.clone(),
        bay: lane.bay,
        glyph: lane.glyph,
        parked: lane.parked,
        hidden: lane.hidden,
        headline: lane.headline.clone(),
        detail: lane.detail.clone(),
        sessions: Vec::new(),
        pr: lane.pr.clone(),
        git: lane.git.clone(),
        last_activity: lane.last_activity,
        looks_finished: lane.looks_finished,
        targets: lane.targets.clone(),
        default_target: lane.default_target.clone(),
        device: lane.device.clone(),
        teammate: lane.teammate.clone(),
        preview: lane.preview.clone(),
        reuse: lane.reuse.clone(),
        looks_reusable: lane.looks_reusable,
        starts_chats: lane.starts_chats,
        chats: lane.chats,
        codealong: lane.codealong,
        cleanup: lane.cleanup.clone(),
    }
}

/// "All projects" in the panel: every lane but the hidden ones.
pub const ALL_PROJECTS: &str = "All projects";
