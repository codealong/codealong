//! The board as the UI sees it. Field names serialize in camelCase to match `src/types.ts`.
//! Core model types (summaries, accounts, notices, PR items, automatic reviews, and peer types)
//! live in `codealong-model` and are re-exported here; this file holds the full desktop `Board`
//! envelope aggregating engine feature snapshots.

use serde::{Deserialize, Serialize};

use crate::config_types::Theme;
pub use codealong_model::core::*;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub generated_at: i64,
    /// Which of the engine's published boards it is, counted from 1 at launch; 0 for one never
    /// published (a `--snapshot`). What the windows are sent of a board changes the one before it
    /// by this number (windowfeed.rs).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<u64>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<crate::training::Training>>", optional))]
    pub training: Vec<crate::training::Training>,
    /// The limit resets each account holds (resets.rs), for the accounts read so far, in config
    /// order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<crate::resets::Resets>>", optional))]
    pub resets: Vec<crate::resets::Resets>,
    /// Where each boundary group member's sign-in stands (signin.rs), for the accounts read so
    /// far, in config order. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sign_ins: Vec<crate::signin::SignIn>,
    /// The MCP servers each account's agents have (mcp.rs), for the accounts read so far, in
    /// config order. This Mac's own: not sent to other devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<crate::mcp::Mcp>>", optional))]
    pub mcp: Vec<crate::mcp::Mcp>,
    /// The side conversations asked here (side.rs `glances`), kept and open, by the key of the
    /// session or PR they're about, the latest started first. This Mac's own: not sent to other
    /// devices.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, Vec<crate::side::Glance>>>", optional))]
    pub sides: std::collections::BTreeMap<String, Vec<crate::side::Glance>>,
    /// The starts a session's agent asked for whose sessions aren't here yet (starting.rs
    /// `by_session`), by the key of the session that asked, the latest first. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, Vec<crate::starting::Starting>>>", optional))]
    pub starting: std::collections::BTreeMap<String, Vec<crate::starting::Starting>>,
    /// Codealong's own terminals (terminals.rs), by the key of the session each is for, in the
    /// order they were opened. This Mac's own: not sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, Vec<crate::terminals::Glance>>>", optional))]
    pub terminals: std::collections::BTreeMap<String, Vec<crate::terminals::Glance>>,
    /// The sessions that are listening (listen.rs `glances`), by session key. This Mac's own: not
    /// sent to other devices.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, crate::listen::Glance>>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<crate::barfeed::TodoQueue>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<String>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<crate::config_types::QueueCfg>", optional))]
    pub queue: crate::config_types::QueueCfg,
    /// The experiments turned on, from `[experimental]` in config.toml: boards, for the main
    /// window's Board view and Add to board.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<crate::config_types::ExperimentalCfg>", optional))]
    pub experimental: crate::config_types::ExperimentalCfg,
    /// `[reviews]` from config.toml: whether PRs that wait on your review are reviewed without
    /// being asked (autoreview.rs), on which account, and whether each review is posted.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<crate::config_types::ReviewsCfg>", optional))]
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
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<crate::config_types::NudgeAbout>", optional))]
    pub nudge_about: crate::config_types::NudgeAbout,
    /// What becomes of each nudged PR's news while its primary session, on this Mac, isn't running,
    /// by the PR's key (nudges.rs `stopped_primaries`): what the nudger goes by, and the PR's card
    /// says.
    #[serde(default)]
    pub pr_stopped: std::collections::BTreeMap<String, crate::nudges::Stopped>,
    /// Your `[repos."github.com/…"]` tables from config.toml, by key: your settings for particular
    /// repos' pull requests.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<std::collections::BTreeMap<String, crate::config_types::RepoCfg>>", optional))]
    pub repos: std::collections::BTreeMap<String, crate::config_types::RepoCfg>,
    /// The team settings read from repos' `.codealong/config.toml` (teamfile.rs), by repo and
    /// branch, each with what it offers you.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<crate::teamfile::TeamFile>>", optional))]
    pub team_files: Vec<crate::teamfile::TeamFile>,
    /// Each repo's settings where they differ from yours everywhere, for what acts on its pull
    /// requests (autoreview.rs, nudges.rs). Not sent: the windows have `repos` and `team_files`.
    #[serde(skip)]
    pub repo_settings: crate::teamfile::RepoSettings,
    /// The schedules (schedules.rs), with what happened to each, for the Schedules view. This
    /// machine's own: not sent to other devices, which have their own copies of the ones they share
    /// (`shared_schedules`).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<Vec<crate::schedules::Item>>", optional))]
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
    /// Clones only the board's lightweight header fields, leaving its four largest collections
    /// (`lanes`, `prs`, `schedules`, `todos`) empty so incremental delta reconstruction
    /// (`windowfeed::apply_push_with_notices`) never deep-clones those collections just to discard
    /// them. Exhaustive destructuring ensures any newly added `Board` field is preserved.
    pub fn clone_header(&self) -> Self {
        let Board {
            generated_at,
            rev,
            logo_status,
            apps,
            projects,
            lanes: _,
            notices,
            loading,
            github_at,
            github_polled,
            github_current,
            usage,
            training,
            resets,
            sign_ins,
            mcp,
            sides,
            starting,
            terminals,
            listenings,
            meeting,
            meeting_soon,
            pinned,
            pinned_worktrees,
            pinned_prs,
            prs: _,
            github_login,
            load,
            theme,
            zoom,
            glass,
            show_keys,
            show_started,
            tools,
            perf_log,
            todos: _,
            todos_unreadable,
            today,
            todo_queue,
            todo_clock,
            labels,
            quick_shortcut,
            chat_shortcut,
            waiting_shortcut,
            improve_shortcut,
            main_window_shortcut,
            talk_shortcut,
            talk_orchestrator_shortcut,
            listen_shortcut,
            improve,
            decisions,
            queue,
            experimental,
            reviews,
            todo_hints,
            devices,
            project_rules,
            when_limited,
            sessions,
            nudge_about,
            pr_stopped,
            repos,
            team_files,
            repo_settings,
            schedules: _,
            schedules_problem,
            machines,
            shared_schedules,
            archived_counts,
            archived_rev,
            merged_here,
        } = self;
        Board {
            generated_at: *generated_at,
            rev: *rev,
            logo_status: *logo_status,
            apps: apps.clone(),
            projects: projects.clone(),
            lanes: Vec::new(),
            notices: notices.clone(),
            loading: *loading,
            github_at: *github_at,
            github_polled: *github_polled,
            github_current: github_current.clone(),
            usage: usage.clone(),
            training: training.clone(),
            resets: resets.clone(),
            sign_ins: sign_ins.clone(),
            mcp: mcp.clone(),
            sides: sides.clone(),
            starting: starting.clone(),
            terminals: terminals.clone(),
            listenings: listenings.clone(),
            meeting: meeting.clone(),
            meeting_soon: meeting_soon.clone(),
            pinned: pinned.clone(),
            pinned_worktrees: pinned_worktrees.clone(),
            pinned_prs: pinned_prs.clone(),
            prs: Vec::new(),
            github_login: github_login.clone(),
            load: load.clone(),
            theme: *theme,
            zoom: *zoom,
            glass: *glass,
            show_keys: *show_keys,
            show_started: *show_started,
            tools: *tools,
            perf_log: *perf_log,
            todos: Vec::new(),
            todos_unreadable: *todos_unreadable,
            today: today.clone(),
            todo_queue: todo_queue.clone(),
            todo_clock: *todo_clock,
            labels: labels.clone(),
            quick_shortcut: quick_shortcut.clone(),
            chat_shortcut: chat_shortcut.clone(),
            waiting_shortcut: waiting_shortcut.clone(),
            improve_shortcut: improve_shortcut.clone(),
            main_window_shortcut: main_window_shortcut.clone(),
            talk_shortcut: talk_shortcut.clone(),
            talk_orchestrator_shortcut: talk_orchestrator_shortcut.clone(),
            listen_shortcut: listen_shortcut.clone(),
            improve: improve.clone(),
            decisions: decisions.clone(),
            queue: queue.clone(),
            experimental: experimental.clone(),
            reviews: reviews.clone(),
            todo_hints: todo_hints.clone(),
            devices: devices.clone(),
            project_rules: project_rules.clone(),
            when_limited: *when_limited,
            sessions: sessions.clone(),
            nudge_about: nudge_about.clone(),
            pr_stopped: pr_stopped.clone(),
            repos: repos.clone(),
            team_files: team_files.clone(),
            repo_settings: repo_settings.clone(),
            schedules: Vec::new(),
            schedules_problem: schedules_problem.clone(),
            machines: std::sync::Arc::clone(machines),
            shared_schedules: shared_schedules.clone(),
            archived_counts: archived_counts.clone(),
            archived_rev: *archived_rev,
            merged_here: merged_here.clone(),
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
/// (`archived.rs`). Exhaustive destructuring ensures any newly added `Lane` field is preserved.
pub fn clone_lane_header(lane: &Lane) -> Lane {
    let Lane {
        id,
        project,
        repo,
        repo_slug,
        repo_slug_now,
        path,
        callsign,
        origin,
        branch,
        detached,
        bay,
        glyph,
        parked,
        hidden,
        headline,
        detail,
        sessions: _,
        pr,
        git,
        last_activity,
        looks_finished,
        targets,
        default_target,
        device,
        preview,
        reuse,
        looks_reusable,
        starts_chats,
        chats,
        codealong,
        cleanup,
    } = lane;
    Lane {
        id: id.clone(),
        project: project.clone(),
        repo: repo.clone(),
        repo_slug: repo_slug.clone(),
        repo_slug_now: repo_slug_now.clone(),
        path: path.clone(),
        callsign: callsign.clone(),
        origin: *origin,
        branch: branch.clone(),
        detached: detached.clone(),
        bay: *bay,
        glyph: *glyph,
        parked: *parked,
        hidden: *hidden,
        headline: headline.clone(),
        detail: detail.clone(),
        sessions: Vec::new(),
        pr: pr.clone(),
        git: git.clone(),
        last_activity: *last_activity,
        looks_finished: *looks_finished,
        targets: targets.clone(),
        default_target: default_target.clone(),
        device: device.clone(),
        preview: preview.clone(),
        reuse: reuse.clone(),
        looks_reusable: *looks_reusable,
        starts_chats: *starts_chats,
        chats: *chats,
        codealong: *codealong,
        cleanup: cleanup.clone(),
    }
}
