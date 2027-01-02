//! Schedules as the board and schedules.json have them, and what the Schedules view shows of each:
//! the engine's schedules/ keeps them and runs them.

use codealong_peer_types::api::{Place, ScheduleAsk};
use serde::{Deserialize, Serialize};

/// A schedule, as schedules.json has it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[serde(default, rename_all = "camelCase")]
pub struct Schedule {
    pub id: String,
    pub name: String,
    /// It doesn't run until it's resumed; Run now still runs it.
    pub paused: bool,
    pub when: When,
    /// A command run before each run, in the run's folder: the run goes ahead only when it
    /// succeeds and prints something, which goes to the agent with the rest. Empty for none.
    pub only_if: String,
    pub run: Run,
    /// The sessions it starts are quiet (board.rs `apply_quiet`): a turn they end is idle rather
    /// than Your turn, and they wait on you only when they need you.
    pub quiet: bool,
    /// What a run does while the last one's session is still at work or waiting on you.
    pub overlap: Overlap,
    /// What a time missed while the Mac slept or Codealong was closed does once it's back.
    pub catch_up: CatchUp,
    /// The most runs a day; none for no limit.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_day: Option<u32>,
    /// Each run is told of a notes file in the schedule's folder, to read first and add to, so
    /// a new session each time still knows what the last ones found.
    pub notes: bool,
    pub created_at: i64,
    pub updated_at: i64,
    /// The session whose agent made it with `codealong schedule add`; none when you did. What
    /// it sends goes as Codealong's, not as yours.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub created_by: Option<String>,
    /// Which of your machines run it.
    #[serde(skip_serializing_if = "RunsOn::is_this")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub runs_on: RunsOn,
    /// When it was last resumed, or changed to run at other times or on something else
    /// (`starts_afresh`), kept through later changes: what passed before then isn't run, on every
    /// machine that has a copy (machines.rs `merged`), however late it hears.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resumed_at: Option<i64>,
    /// The repo its folder is a checkout of, for your other machines, which run it in a checkout of
    /// their own wherever that is (`place`): as the worktree picked says it, on the machine where
    /// its folder was picked (`checkout_for`), and passed on as it is by the others.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checkout: Option<Checkout>,
    /// Its folder was picked where its worktree had no repo another machine could tell (none on
    /// GitHub, or on no branch): it goes by its folder alone, and no later save says a repo for it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub folder_only: bool,
    /// Then stop: after its first run that goes (a session started or sent to, or a run waiting
    /// for its session's turn to end), it's finished, whatever it runs on: a follow-up that goes
    /// once a deploy is out, or once its Only if holds. Run now doesn't count, so it can be tried.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub once: bool,
    /// When it finished (`once`), as the scheduler noted its run: nothing runs it from then but Run
    /// now, on any of your machines (it's written with `updated_at`, so their copies take it). Kept
    /// through saves until it's said to run at other times or on something else, or not just once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// It's an orchestrator: it keeps watch over a project's sessions, or every project's without
    /// one of its own, and its session is listed first in their Sessions (orchestrate.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub orchestrates: Option<Orchestrates>,
    /// An agent's session added a shell command of its, changed one, or moved them to another folder,
    /// and you haven't allowed it: nothing runs it meanwhile, its looks and Run now among it, on any
    /// of your machines. None for one you allowed or made yourself, and for one from before
    /// schedules asked. Worked out as it's saved, by who saves it, never taken from what's sent
    /// (schedules/asks.rs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command_ask: Option<CommandAsk>,
    /// It's a bot's (bots.rs `schedule`), by the bot's slug: never written, made from bots.json
    /// for the scheduler, which tells a bot's session what a bot's is (bots/prompt.rs).
    #[serde(skip)]
    pub bot: Option<String>,
    /// Set only on the scheduler's copy, for a bot and every schedule that wakes it.
    #[serde(skip)]
    pub bot_archived: bool,
}

/// An agent's ask to have a schedule run the shell commands it has: a watch's, its check's (*Only
/// if*) and its own (the engine's schedules/asks.rs). One ask for all of them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleCommandAsk"))]
#[serde(default, rename_all = "camelCase")]
pub struct CommandAsk {
    /// What an answer names: other commands are another ask.
    pub id: String,
    /// The session whose agent asked, by its key.
    pub session: String,
    pub at: i64,
    /// When you said no; none while it waits for you.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denied_at: Option<i64>,
}

/// A checkout of a repo, as a schedule's folder is one: the repo's main checkout, or a worktree of
/// it on a branch.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleCheckout"))]
#[serde(default, rename_all = "camelCase")]
pub struct Checkout {
    /// On GitHub, `owner/name`.
    pub repo: String,
    /// A linked worktree's branch; none for the main checkout.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
}

impl Checkout {
    /// The checkout a worktree is: none for one with no GitHub repo, or a linked one on no branch,
    /// which no other machine could tell from another.
    pub fn of(lane: &crate::core::Lane) -> Option<Checkout> {
        let repo = lane.repo_slug_now.clone().or_else(|| lane.repo_slug.clone())?;
        match lane.origin {
            crate::core::Origin::Main => Some(Checkout { repo, branch: None }),
            _ => lane.branch.clone().map(|b| Checkout { repo, branch: Some(b) }),
        }
    }

    /// Whether a worktree is a checkout of `repo`, by the name it has now or the one its remote says
    /// (a repo renamed on GitHub).
    pub fn of_repo(lane: &crate::core::Lane, repo: &str) -> bool {
        [lane.repo_slug_now.as_deref(), lane.repo_slug.as_deref()].into_iter().flatten().any(|r| r.eq_ignore_ascii_case(repo))
    }

    /// Whether a worktree is this checkout.
    pub fn is(&self, lane: &crate::core::Lane) -> bool {
        Checkout::of_repo(lane, &self.repo) && match &self.branch {
            None => lane.origin == crate::core::Origin::Main,
            Some(b) => lane.origin != crate::core::Origin::Main && lane.branch.as_deref() == Some(b.as_str()),
        }
    }
}

/// Which of your machines run a schedule (`[devices]`, Settings › Devices).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleRunsOn"))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum RunsOn {
    /// This machine alone: the one it was made on, or made this machine's.
    #[default]
    This,
    /// One of them each time: the one it prefers (a device key) while it's around and can run it,
    /// else the next that can, first choices before backups (`[devices] automations`).
    One {
        #[serde(default, skip_serializing_if = "String::is_empty")]
        #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
        prefer: String,
    },
    /// Each of them, on its own.
    Every,
}

impl RunsOn {
    pub fn is_this(&self) -> bool {
        *self == RunsOn::This
    }

    /// Your machines share it: each keeps a copy.
    pub fn shared(&self) -> bool {
        !self.is_this()
    }
}

/// When a schedule runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleWhen"))]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum When {
    /// At the times a rule names (rule.rs): `weekdays 9:00`, `every 2h`.
    Time { rule: String },
    /// When a command it runs `every` so often prints something it hasn't before.
    Watch {
        command: String,
        every: String,
        #[serde(default)]
        mode: WatchMode,
    },
    /// When something happens on the board.
    Event {
        event: Event,
        /// Only in this repo (`owner/name`); empty for any.
        #[serde(default)]
        repo: String,
        /// For a todo: only one with this label; empty for any.
        #[serde(default)]
        label: String,
        /// For a PR: only one of yours.
        #[serde(default)]
        mine: bool,
    },
    /// Only when it's fired: `codealong schedule fire` from a script, or Run now.
    Fired,
    /// When an account its sessions start on has much of its weekly limit left (its monthly one
    /// where that's all it has, never the 5-hour one) as that limit is about to reset: once for
    /// each account each time its limit comes round, a new session on that account
    /// (the engine's schedules/spare.rs).
    Spare {
        /// At least this much of the limit left, in percent.
        #[serde(default = "spare_left")]
        left: u8,
        /// Up to this long before the reset (`8h`).
        #[serde(default = "spare_before")]
        before: String,
    },
}

impl Default for When {
    fn default() -> When {
        When::Fired
    }
}

impl When {
    /// A new schedule on spare usage, as it starts: 30% left, up to 8 hours before the reset.
    pub fn spare() -> When {
        When::Spare { left: spare_left(), before: spare_before() }
    }
}

fn spare_left() -> u8 {
    30
}

fn spare_before() -> String {
    "8h".to_string()
}

/// What a watch's output is: each line one thing, run for once (a list of deploys, messages),
/// or the whole of it one value, run for whenever it changes (the latest deploy's id).
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleWatchMode"))]
#[serde(rename_all = "kebab-case")]
pub enum WatchMode {
    #[default]
    Lines,
    Value,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleEvent"))]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    /// A PR the board lists merges.
    PrMerged,
    /// An open PR's checks start failing at a commit.
    ChecksFailed,
    /// A todo is ready to start: not started, and waiting on nothing.
    TodoReady,
    /// Something an orchestrator keeps watch over needs a look (orchestrate.rs `found`).
    Changes,
}

/// What a schedule does when it runs.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields = nullable))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleRun"))]
#[serde(default, rename_all = "camelCase")]
pub struct Run {
    pub to: To,
    /// For `To::Session`: the session it sends to, by key.
    pub session: String,
    /// Where a new session starts: a worktree, or a repo's checkout (`~/` for home); empty for a
    /// chat of its own, in no project.
    pub folder: String,
    /// In a new worktree its agent makes (`claude --worktree`), where the account's harness can.
    pub worktree: bool,
    /// An account, a routing group, or empty for Auto: picked again at each start.
    pub account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Where a new session runs; none for out of sight (the harness's background service, else
    /// Codealong, else a terminal behind your windows), as a helper starts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
    pub prompt: String,
    /// For `To::Command`: the shell command run through your login shell in its folder, with no
    /// agent session.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub command: String,
    /// For `To::Thread`: once its session started this long ago (`1d`, `12h`), the next run
    /// starts a new one, so a session kept going for weeks doesn't carry all of them. Empty
    /// for never.
    pub fresh_after: String,
    /// For `To::Bot`: the bot it wakes, by its id (bots.rs).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bot: String,
}

/// Who a run goes to.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleTo"))]
#[serde(rename_all = "kebab-case")]
pub enum To {
    /// A new session each time.
    #[default]
    New,
    /// The schedule's own session: the first run starts it, the rest are sent to it. Once it's
    /// archived (Mark as done), the next run starts a new one.
    Thread,
    /// A session that's already there (`Run::session`).
    Session,
    /// A shell command, with no agent session (`Run::command`).
    Command,
    /// A bot (`Run::bot`): its prompt goes to the bot's session, as what this schedule wants of it
    /// now, or starts one (bots.rs).
    Bot,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleOverlap"))]
#[serde(rename_all = "kebab-case")]
pub enum Overlap {
    /// A run due while the last one's session works or waits on you is skipped; one for a
    /// session it sends to waits for its turn to end.
    #[default]
    Skip,
    /// Another session starts beside it.
    Allow,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleCatchUp"))]
#[serde(rename_all = "kebab-case")]
pub enum CatchUp {
    /// The latest time missed runs once, late, when the Mac or Codealong is back (within a week).
    #[default]
    Once,
    /// Missed times are skipped.
    Skip,
}

/// A run waiting on its session.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleQueued"))]
#[serde(default, rename_all = "camelCase")]
pub struct Queued {
    pub at: i64,
    /// Why each run that's waiting came due.
    pub why: Vec<String>,
    /// The file each one's findings are in, as a prompt refers to it.
    pub files: Vec<String>,
    /// The todos they're for, which a new session is linked to and told of.
    pub todos: Vec<String>,
    /// For a bot: what was sent to it, each whole, as its session is told it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub messages: Vec<String>,
    /// For a bot: some of what waits is Codealong's, not yours (`Fired::codealong`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub codealong: bool,
    /// Sent now, from under its session's box (`Op::SendWaiting`): it goes into the session's turn
    /// at the scheduler's next look, however busy the session is, as Send now on a message of yours.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub now: bool,
}

/// A watch's latest check.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleCheck"))]
#[serde(default, rename_all = "camelCase")]
pub struct Check {
    pub at: i64,
    pub ok: bool,
    /// Why it failed, or what it found.
    pub said: String,
    /// Checks failed in a row.
    pub failures: u32,
    /// When the first of those was, while they fail.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub since: Option<i64>,
}

impl Check {
    /// A look that failed, for `why`, after `last`.
    pub fn failed(at: i64, why: String, last: Option<&Check>) -> Check {
        let last = last.filter(|c| !c.ok);
        // One noted before looks said since when: its own time is the earliest known.
        Check { at, ok: false, said: why, failures: last.map_or(0, |c| c.failures) + 1, since: Some(last.map_or(at, |c| c.since.unwrap_or(c.at))) }
    }
}

/// One run of a schedule, or one that didn't go.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleRunRecord"))]
#[serde(default, rename_all = "camelCase")]
pub struct RunRecord {
    pub at: i64,
    /// The time on its rule it was for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<i64>,
    /// How many of its times this stands for, when several in a row were skipped for the same reason
    /// (schedules/mod.rs `fold`), and when the first of them was. The rest is the latest's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub times: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<i64>,
    /// Why it ran, in a few words: "9:00", "2 new lines from its watch", "PR #12 merged".
    pub why: String,
    pub outcome: Outcome,
    /// What else there is to say: why it was skipped or failed, where it went.
    pub said: String,
    /// The session it started or sent to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// A start whose session isn't known yet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<Pending>,
    /// What the session it started is to be called, until it's been named (runner.rs `Job::Name`):
    /// once, so a name you or its agent give it later stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The machine it ran on, when that's another of yours: as the Schedules view shows it, never
    /// kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub machine: Option<String>,
    /// For a session started to take over the one a schedule kept going: why that one was taken
    /// over from, noted once the new one shows (`took_over`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ends: Option<Ended>,
    /// With `ends` Stale: that one had grown past the context cap (`PastSession::full`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub full: bool,
    /// What waited a day for its session to take it, and was dropped (runner.rs `deliver_queued`),
    /// which a notice tells you of until it runs again (`dropped_notices`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub dropped: bool,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleOutcome"))]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    /// A new session started.
    #[default]
    Started,
    /// Sent to a session that was running.
    Sent,
    /// A session that had stopped went on with it.
    Resumed,
    /// Its command ran and succeeded (`To::Command`).
    Ran,
    /// Waiting for its session's turn to end.
    Queued,
    Skipped,
    /// Its time passed while the Mac slept or Codealong was closed.
    Missed,
    Failed,
}

/// A start whose session its harness names itself, looked for among the next sessions of its
/// account in its worktree.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SchedulePending"))]
#[serde(default, rename_all = "camelCase")]
pub struct Pending {
    pub lane: String,
    pub account: String,
    pub at: i64,
}

/// A schedule in schedules.json this version of Codealong can't read (the engine's
/// schedules/unread.rs): kept as it is and not run, as the Schedules view and `codealong schedule`
/// list it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(default, rename_all = "camelCase")]
pub struct UnreadSchedule {
    /// Where it is in schedules.json, from 1, for one whose id doesn't read.
    pub entry: usize,
    /// Its id and its name, where they read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Why it doesn't read, in a sentence.
    pub why: String,
    /// The bot it wakes, by id, where that reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bot: Option<String>,
}

/// A schedule as the Schedules view shows it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleItem"))]
#[serde(default, rename_all = "camelCase")]
pub struct Item {
    #[serde(flatten)]
    pub schedule: Schedule,
    /// When it runs, in a few words.
    pub when_words: String,
    /// Why it can't run as it is, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub problem: Option<String>,
    /// When it runs next, for a time or a watch's check; for one on spare usage, its next chance
    /// (the engine's spare.rs `next_chance`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_at: Option<i64>,
    /// It wakes a bot whose schedules are paused (`To::Bot`, `Bot::paused`): its runs are skipped,
    /// and an orchestrator's keeps watch over nothing (orchestrate.rs `on_in`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub bot_paused: bool,
    /// The session it keeps going, as its next run finds it (`runner::target`): followed to where
    /// it moved, and none once it's archived, when the next run starts a new one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued: Option<Queued>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
    /// Its latest runs, the newest first.
    pub runs: Vec<RunRecord>,
    /// Runs asked for that haven't gone yet.
    pub asked: usize,
    /// Where it runs, for one your machines share: "On Mini", "Here, in Mini's place".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_on_words: Option<String>,
    /// Why this machine can't run it, for one your machines share that another can.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub here: Option<String>,
    /// The folder it runs in here, when that's another than its own: this machine's checkout of its
    /// repo, which is somewhere else (`place`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs_in: Option<String>,
    /// The worktree it runs in here, by its id (`place`): what the Schedules view groups it under,
    /// its folder read as this machine has it (`~` your home, a link followed), which the view
    /// can't do itself.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// When it finished, for the Schedules view's Finished: one that runs once and has (`once`),
    /// or one whose times are over, a `once <date>` time run or missed (`spent`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<i64>,
    /// The shell commands of its you haven't allowed, and when and where they would run
    /// (`Schedule::command_ask`), as the ask's card shows them.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub asks: Option<ScheduleAsk>,
    /// The session its ask to run its shell commands shows on (`Schedule::command_ask`), while it
    /// waits for you: none where no session is left to show it, and it's answered here alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub asks_on: Option<String>,
    /// What its sessions show beside their titles (emblems.rs), which the engine fills in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emblem: Option<crate::core::Emblem>,
}

/// What an orchestrator keeps watch over.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(default, rename_all = "camelCase")]
pub struct Orchestrates {
    /// The project, by its name in config.toml; none for All projects: every project without an
    /// orchestrator of its own, and the sessions in none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// From before orchestrators woke a bot: it may message sessions (`session send`, a steer, a
    /// resume with a prompt). What a bot that keeps watch may do is its bot's (`Bot::may`), which
    /// this became (`adopt_in`); a session of an orchestrator from then still goes by it (`refused`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub send: bool,
    /// From before orchestrators woke a bot: it may start sessions (`codealong start`, a helper,
    /// a fork), as `send` is.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub start: bool,
}

impl Orchestrates {
    pub fn of(project: Option<&str>) -> Orchestrates {
        Orchestrates { project: project.map(str::trim).filter(|p| !p.is_empty()).map(str::to_string), ..Orchestrates::default() }
    }

    /// Whether it's the same as another, the project's name whatever its case.
    pub fn same(&self, other: &Orchestrates) -> bool {
        match (&self.project, &other.project) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (None, None) => true,
            _ => false,
        }
    }

    /// What it keeps watch over, in a word or two: the project's name, or All projects.
    pub fn words(&self) -> String {
        self.project.clone().unwrap_or_else(|| ALL.to_string())
    }
}

/// All projects, as the project switcher says it.
pub const ALL: &str = "All projects";

/// A session a schedule kept going (a bot's) before another took over from it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "SchedulePastSession"))]
#[serde(default, rename_all = "camelCase")]
pub struct PastSession {
    pub key: String,
    /// Its number among them, the first being 1.
    pub n: u32,
    /// When it took over, and when another took over from it.
    pub from: i64,
    pub to: i64,
    pub ended: Ended,
    /// Taken over from because its context had grown past what a bot's session goes on with
    /// (`bots::CONTEXT_CAP`), `ended` saying Stale: a reason beside `ended` rather than one of its
    /// own, which a build from before it would fail to read the runs over, a bot's tools among them
    /// that a session started then still runs (cli/mcp.rs `speaker`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub full: bool,
    /// What it kept watch over (`Track::watched`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub watched: Vec<Option<String>>,
}

/// Why a session a schedule kept going was taken over from.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "ScheduleEnded"))]
#[serde(rename_all = "kebab-case")]
pub enum Ended {
    /// It had gone on as long as its schedule lets one (`Run::fresh_after`), or its context had
    /// grown past the cap (`PastSession::full`).
    Stale,
    /// It was started afresh (`Op::Fresh`).
    Fresh,
    /// It was marked done, or archived.
    Done,
    /// It left the board; and a reason a later build gives that this one doesn't know, so the
    /// runs it's kept with still read.
    #[default]
    #[serde(other)]
    Gone,
}

/// How its session's prompt opens, by which a thread of an orchestrator's is known after its
/// schedule moved on to another (decisions.rs `projects_of`).
pub const PROMPT_OPENS: &str = "You're Codealong's orchestrator for";
