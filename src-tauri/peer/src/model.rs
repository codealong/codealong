//! The worktrees and sessions a board shows, as every device sees them: the engine composes them
//! (board.rs), and a device's feed carries them to the devices it's linked with (feed.rs). Field
//! names serialize in camelCase to match `src/types.ts`. The board itself, and what only the Mac
//! app shows, are in the engine's model.rs.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

// An account's plan usage is a module of its own (usage.rs); the board and the feed name it here.
pub use crate::usage::{Meter, Severity, SignedInAs, Usage};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Harness {
    Claude,
    Codex,
    Opencode,
    Antigravity,
    Cursor,
    Aside,
}

impl Harness {
    /// The harness an account's config names; anything unknown reads as Claude Code, which
    /// `config::check_accounts` never lets be saved.
    pub fn from_config(s: &str) -> Harness {
        match s {
            "codex" => Harness::Codex,
            "opencode" => Harness::Opencode,
            "antigravity" => Harness::Antigravity,
            "cursor" => Harness::Cursor,
            "aside" => Harness::Aside,
            _ => Harness::Claude,
        }
    }

    /// Its name in config.toml and in a session's key (`from_config` reads it back).
    pub fn config(self) -> &'static str {
        match self {
            Harness::Claude => "claude",
            Harness::Codex => "codex",
            Harness::Opencode => "opencode",
            Harness::Antigravity => "antigravity",
            Harness::Cursor => "cursor",
            Harness::Aside => "aside",
        }
    }

    /// The harness as the UI names it.
    pub fn word(self) -> &'static str {
        match self {
            Harness::Claude => "Claude Code",
            Harness::Codex => "Codex",
            Harness::Opencode => "OpenCode",
            Harness::Antigravity => "Antigravity",
            Harness::Cursor => "Cursor",
            Harness::Aside => "Aside",
        }
    }
}

/// Where a session runs: the configured terminal app, or the harness's own app.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Surface {
    Cli,
    App,
}

/// Session states, in priority order.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Needs,
    Error,
    Working,
    Unread,
    Idle,
    Stopped,
}

/// Where a session runs, which is what can end it, close it or type into it (`Session::runs`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Runs {
    /// It isn't running.
    Nowhere,
    /// Codealong runs it itself, over the Agent Client Protocol: in no terminal.
    Hosted,
    /// A background job of its harness, which the harness stops (`Session::attach_command`).
    Job,
    /// In its harness's own app.
    App,
    /// In a terminal, as this process.
    Tab(u32),
    /// In a terminal no process was found for.
    NoTab,
}

/// Why a session needs you: the one answer to what it waits on, which a headline, a row's label
/// and whether typing would answer a prompt all go by (`Session::need`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Need {
    /// It waits for you to allow something it wants to do.
    Approval,
    /// It asked you a question through its harness and holds its turn for the answer.
    Question,
    /// Its turn ended and its reply asks you something: what you type is the answer.
    Reply,
    /// It holds another session's message until you deliver or deny it.
    Message,
    /// It says it's busy, but nothing has happened for a long while (`Session::stalled_since`).
    Stuck,
    /// A command it runs in a terminal of Codealong's waits for you to type something there: what
    /// you'd type in its box goes to the session, not the command.
    Input,
    /// A helper its agent started waits in its terminal on a screen of its own before it starts
    /// (Codex's review of a repo's hooks), which you answer from the helper's line under it: what
    /// you'd type in its box goes to the session.
    Start,
    /// A device of a later build said something this one doesn't know.
    #[serde(other)]
    Other,
}

/// How a session's excerpt starts while it waits on your answer to a question it asked.
pub const ASKS_YOU: &str = "Asks you";
/// How a session's excerpt starts while it holds another session's message for you to allow.
pub const HELD_MESSAGE: &str = "Held message from ";
/// How a session's excerpt starts while a command it runs waits for you to type something, what
/// the command asks after it.
pub const TERMINAL_ASKS: &str = "Waiting for input · ";
/// How a session's excerpt starts while a helper its agent started waits on you before it starts,
/// its harness and what its terminal shows after it.
pub const START_WAITS: &str = "Its helper waits · ";

/// Board bays, in board order.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Bay {
    Needs,
    Working,
    Unread,
    Review,
    Idle,
    Merged,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum Origin {
    Main,
    Script,
    Codex,
    /// In a `.claude/worktrees/` folder: made by `claude -w` or the Claude app.
    ClaudeApp,
    /// Inside a Claude session's scratchpad: made by that session.
    Scratchpad,
    Temp,
    Folder,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum PrState {
    Draft,
    Open,
    Approved,
    Changes,
    Merged,
    Closed,
}

impl PrState {
    pub fn is_open(self) -> bool {
        matches!(self, PrState::Draft | PrState::Open | PrState::Approved | PrState::Changes)
    }
}

/// Whether GitHub would merge an open PR now, as its merge box says (`mergeStateStatus`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Merge {
    /// Nothing stands in the way: the reviews the repo requires, passing checks, no conflicts.
    Clean,
    /// The branch conflicts with its base.
    Conflicts,
    /// The repo wants the branch up to date with its base, and it's behind.
    Behind,
    /// Held back by a review or check the repo requires, a rule, or being a draft.
    Blocked,
    /// It could merge, but checks that aren't required didn't pass.
    Unstable,
    /// GitHub hasn't worked it out yet (asking starts that), or the PR is merged or closed.
    #[default]
    Unknown,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Session {
    /// `claude:claude2:<id>`, `codex:codex:<id>`, `opencode:opencode:<id>`,
    /// `antigravity:antigravity:<id>` or `cursor:cursor:<id>`.
    pub key: String,
    pub id: String,
    pub short_id: String,
    pub harness: Harness,
    /// The account name as you type it: claude, claude2, codex, opencode, antigravity.
    pub account: String,
    pub surface: Surface,
    pub status: Status,
    /// A process is running this session right now.
    pub live: bool,
    pub pid: Option<u32>,
    pub title: String,
    /// Where it was started. Resuming and attaching happen here.
    pub cwd: String,
    /// Where its latest commands ran and edits landed, oldest first. It decides the session's
    /// lane (`board::session_seed`), so the UI doesn't need it.
    #[serde(skip)]
    pub work: Vec<String>,
    /// The end of its last reply, for Jev (jev.rs): where a question for you or a summary is.
    #[serde(skip)]
    pub reply_tail: Option<String>,
    /// The first prompt you gave it, for Jev.
    #[serde(skip)]
    pub first_prompt: Option<String>,
    /// The latest prompt you gave it, on one line, for Jev: what its last reply answers. None
    /// where its harness doesn't keep it (Antigravity, Cursor).
    #[serde(skip)]
    pub last_prompt: Option<String>,
    /// The first line of its last reply, for Jev: where a status line says how far the work got.
    #[serde(skip)]
    pub reply_head: Option<String>,
    /// The registry name, which Claude Code also puts in the terminal title.
    pub name: Option<String>,
    pub started_at: Option<i64>,
    /// When the current status began (turn start while Working).
    pub status_since: Option<i64>,
    pub last_activity: i64,
    /// When you last sent it a prompt, or when it started if its log doesn't say. Unlike its
    /// last activity this holds still while it works, so lists sort by it.
    pub last_prompt_at: i64,
    /// When its last turn ended, while it has said nothing since: no prompt, message or reply.
    /// Its harness may go busy by itself meanwhile, which isn't a turn (Claude Code compacting a
    /// conversation left idle); a turn says something first. For the engine's rules
    /// (`board::moved_on`). None where its harness doesn't say.
    #[serde(skip)]
    pub turn_ended: Option<i64>,
    /// When anything last came into it from outside its agent: a prompt, another session's
    /// message, a background task's report, a scheduled wakeup, as a turn starts or while one
    /// runs. Later than `last_prompt_at` when one of the others came last. For the engine's rules
    /// (`board::agent_seen_spent`). None where its harness doesn't say more than `last_prompt_at`.
    #[serde(skip)]
    pub input_at: Option<i64>,
    /// What the session is doing or asking. Backtick spans render as code.
    pub excerpt: Option<String>,
    pub resume_command: Option<String>,
    /// The Claude app is signed into this session's account (`~/.claude`), so it can open it.
    pub app_account: bool,
    /// The target that opens this session where it lives (focus, resume, Claude app, Codex,
    /// Antigravity).
    pub open_target: String,
    /// Why a session from another lane shows here: "made this worktree" or "worked here".
    /// Visitors don't count toward this lane's bay.
    pub visitor: Option<String>,
    /// This session's own one sentence, for rows in the agent bays.
    pub headline: String,
    pub detail: Option<String>,
    /// The branch it worked on: Claude's latest `gitBranch`, Codex's thread metadata. None where
    /// it's listed in another checkout than its folder's, whose branch those name (board.rs
    /// `compose`): its lane's is the one.
    pub branch: Option<String>,
    /// That branch where `branch` is None for it: its folder's, whose PR it may have worked on
    /// before it moved (board.rs `pr_item`). The UI goes by its lane's.
    #[serde(skip)]
    pub folder_branch: Option<String>,
    /// Synthesized from Codealong's own `origins` move note (`claude::Reader::closed_copies`)
    /// before the harness wrote a transcript or registry entry of its own; not independent launch
    /// evidence for `origins::reconcile_launching_moves`.
    #[serde(skip)]
    pub synthetic_copy: bool,
    /// Archived: from Codealong, in Codex, in OpenCode, or in the Claude app. Kept last in its
    /// lane and left out of the lane's status.
    pub archived: bool,
    /// A background job has no terminal tab; this opens it in a new one (`claude attach <job>`).
    pub attach_command: Option<String>,
    /// While it runs, the id its harness's app reaches it by as it goes on where it is: a Claude
    /// Code session's Remote Control session (`session_…`), which the Claude app shows and
    /// sends to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_control: Option<String>,
    /// The terminal app a live session's process runs in, by its name (Ghostty, Rex…), which is
    /// where Show in takes it whatever terminal config.toml names for new ones. None when it runs
    /// in none Codealong knows as an app (tmux, a background job), or isn't running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<String>,
    /// The session whose record holds this one's conversation until it writes its own: a
    /// Claude Code conversation moved to the background goes on in a job that writes nothing
    /// until its next prompt (`board::claude_moves`). Its panel reads again when this changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continues: Option<String>,
    /// The session it came from, when its harness or Codealong wrote that down: a fork of it,
    /// or started by it. A headless run's is the session whose command ran it, when Codealong
    /// saw it running (`board::run_started_by`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SessionOrigin>,
    /// The session it moved to and goes on as, by its key, while the board has that one: a move
    /// to another account or harness, followed on where that one moved too (the engine's
    /// origins.rs `Store::moved_to`), not a handoff that kept it open. It's neither sent to nor
    /// resumed (send.rs `ensure_not_moved`), and moves no further.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_to: Option<String>,
    /// Set when the session says it's busy but nothing has happened for a long while: it's stuck
    /// mid-turn, usually on a command waiting for input. When it went quiet.
    pub stalled_since: Option<i64>,
    /// Why it needs you, as `Session::need` reads it from what the session says of itself: stamped
    /// on every session a window is given (`Session::settle_need`), so nothing but that function
    /// tells one need from another by the words of an excerpt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub need: Option<Need>,
    /// Set on a session whose turn ended with a command left running in the background (Claude
    /// Code's registry status `shell`, a task `agy` runs on): the command, or empty when it
    /// couldn't be read. A working one
    /// is waiting on it (a CI watch, a build), and the windows draw it with a clock instead of the
    /// spinner of a turn that's running.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    /// Set on a Claude session whose turn ended with subagents or workflows it started in the
    /// background still running, which its harness says keep it busy: what each is for, oldest
    /// first ("" where its call didn't say). A working one waits on them, each waking it as it
    /// ends, and the windows draw it as they draw `background`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// The commands its agent started in the background, as its harness's own list has them
    /// (Claude Code's `/tasks`, Codex's `/ps`): the ones still running, then the ones that ended a
    /// little while ago, oldest first in each. Only what the harness started: a server a command
    /// left behind as it exited isn't among them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tasks: Vec<BackgroundTask>,
    /// Set while its agent waits on a command you allowed in your terminal (`codealong terminal
    /// run`), or while a command you ran for it goes (`RunningIn::yours`): where it runs and what.
    /// Working, the windows say that at the end of its conversation, in place of a turn's word or
    /// the command it waits with in the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<RunningIn>,
    /// When the latest of the messages it holds came, by its harness's word: one typed while it
    /// takes a turn waits in its harness's queue until the turn ends, and its record has it only
    /// then (Antigravity's terminal UI). A window shows a message it sent there as queued, not as
    /// one that may not have reached it. None when it holds none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queued_at: Option<i64>,
    /// The messages it holds, in the order they'll go, where its harness or Codealong says what
    /// they are (the Codex app's follow-up queue, Claude Code's queue, hosted ACP sessions): a
    /// window shows them at the end of its conversation, whoever sent them, until they go in.
    /// Empty where it holds none or its harness doesn't say.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queued: Vec<QueuedMessage>,
    /// Queued user messages that weren't sent because the running turn stopped or failed (hosted
    /// ACP sessions): each window puts them back into the session's reply box once, by id, so
    /// nothing the user queued is silently discarded. Empty once the next turn begins.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub returned_queued: Vec<QueuedMessage>,
    /// Fingerprint of the messages Codealong's outbox holds while this session waits on you to
    /// answer a prompt (outbox.rs): changes on any add, discard, reorder, or same-count
    /// replacement so windows refresh `session_pending` without putting held text on every board.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held_stamp: Option<String>,
    /// How its turn ended, as Jev read it (insights.rs, when `[decisions] sessions` is on) or as an
    /// agent tagged it (`codealong session tag`, tags.rs): `by` names the agent's session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub insight: Option<SessionInsight>,
    /// Its work is done and nothing is left for you, and why (`board::finished_of`): what the
    /// engine knows of it (its PRs merged, its todos done, what its status line says) with the
    /// read of its last reply. It stays Your turn until you've seen it, after the turns that
    /// want something of you. None while it isn't, and from Macs before 2026-11-10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished: Option<Finished>,
    /// Needs you only because its last reply asks you something (`board::apply_insight`): its
    /// turn ended and it sits at its prompt, so what you type is the answer. A session waiting on
    /// a permission prompt isn't one: what's typed there would answer the prompt.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub asks: bool,
    /// Codealong runs it itself, over the Agent Client Protocol (acp.rs): its panel sends to it
    /// and answers what it asks, and opening it shows the panel.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hosted: bool,
    /// Its turn is running and Codealong can stop it (`harness::stoppable`): a Stop sends its
    /// harness what its own Stop sends, or presses Escape in its terminal.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stoppable: bool,
    /// Its turn is running and what you send can reach the agent in that turn at once, rather
    /// than once the step it's on ends (`harness::steerable`): its reply box's Send now, Claude
    /// Code's send-now key and Codex's steer.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub steerable: bool,
    /// Snoozed from Codealong until then (`board::apply_snooze`): the floating bar and the mark
    /// leave it out of Needs you and Your turn until the time comes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snoozed_until: Option<i64>,
    /// Snoozed until its account has room again (`board::room_back`): it's back sooner than
    /// `snoozed_until`, the latest, once the usage limit that stopped it is over.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub snoozed_for_room: bool,
    /// What wakes a snooze early before `snoozed_until` (`SnoozeWake`), when snoozed until an
    /// event: room returning on its account, pending CI checks finishing, new activity on its PR,
    /// or its running turn ending. `snoozed_until` is the latest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub snoozed_wake: Option<SnoozeWake>,
    /// Quieted from Codealong (`board::apply_quiet`): a turn it ends is idle rather than Your
    /// turn, so it waits on you only when it needs you (asks you something, waits on a call to
    /// allow, stops with an error). It stays quiet until you turn that off. The status already
    /// says it, so Macs before 2026-10-09, which don't send this, and devices that don't read it
    /// still leave its turns out.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub quiet: bool,
    /// Moved to the top of what waits on you from Codealong (Move to top, `codealong session
    /// raise`; `board::apply_raise`): every queue goes to it first, until you take it up. None
    /// from Macs before 2026-10-29, whose queues go by status and wait alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub raised: Option<Raised>,
    /// Its own agent said the turn it just ended needs nothing from you (`codealong session seen
    /// me`; `board::apply_agent_seen`): idle rather than Your turn, until you look at it or another
    /// turn of its starts. None from Macs before 2026-10-30, which show such a turn as Your turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub agent_seen: Option<AgentSeen>,
    /// What a side conversation answered that you haven't seen (`board::apply_side_answer`): a
    /// session whose turn you'd seen is Your turn for it, and a window shows it above the box as
    /// it comes to the session. None from Macs before 2026-10-30.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub side_answer: Option<SideAnswer>,
    /// When you set it aside for its side conversation (`board::apply_aside`): it still needs you,
    /// but you'll answer once the side conversation has, so until then it's in no queue, on no
    /// pill and off the mark, listed with what's working. None once the side conversation has
    /// answered, and from Macs before 2026-11-10, which show it as needing you.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aside: Option<i64>,
    /// When Codealong asked Jev to read the reply its turn just ended on, while it waits a moment
    /// for that read (`board::apply_read_wait`): Your turn still, but listed with what's working,
    /// in no queue, on no pill and off the mark, so it goes straight to where the read puts it
    /// rather than to Your turn and then Needs you. A few seconds at most. None from Macs before
    /// 2026-12-04, which list it as Your turn meanwhile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reading: Option<i64>,
    /// Active reporting helpers this session waits on (`board::apply_waiting_helpers`,
    /// `codealong start --helper --report`): its own turn may have ended, so its status stays its
    /// own while the windows list and draw it as waiting on them and keep it from reading as
    /// finished. None when no reporting helpers are active, and from Macs before 2026-12-08.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub waiting_helpers: Option<WaitingHelpers>,
    /// Replies another session suggested you send it (`codealong session suggest`), shown above
    /// its box to send with a click, while they still answer where it stands
    /// (`board::suggestions_hold`). None from Macs before 2026-10-09.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub suggestions: Option<Suggestions>,
    /// Labels you put on it, from the labels todos wear on its device, in the order you put them
    /// (`board::apply_labels`), each with its name and color so another device shows it as that
    /// one does. Unlike its `insight`, which is a read of one turn, they stay until you take them
    /// off. None from Macs before 2026-11-09.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<Label>,
    /// Its place among the sessions pinned on the device it's on, the first 0, in what that device
    /// tells the others (peerfeed.rs `snapshot`); none when it isn't pinned. The device's own
    /// windows go by the board's list (`Board::pinned`). None from Macs before 2026-10-13.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pin: Option<u32>,
    /// It worked in a reusable worktree before that worktree last took new work
    /// (`board::earlier`): kept in the lane's list after its current sessions, and out of the
    /// lane's status.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub earlier: bool,
    /// The Chrome tabs it drives through Claude in Chrome (chrometabs.rs), to bring back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome: Option<ChromeTabs>,
    /// Browser tabs this session is working in or opened (Claude in Chrome), shown as chips in
    /// its header to jump to a tab or reopen its page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub browser_tabs: Vec<BrowserTab>,
    /// Its last turn ended on its account's usage limit, and nothing has been said since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<SessionLimit>,
    /// Its last turn ended because its harness couldn't reach its API, and nothing has been said
    /// since: the Mac slept, the network dropped or the connection was refused, and the harness
    /// gave up retrying. None from Macs before 2026-10-08.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub connection_lost: Option<ConnectionLost>,
    /// Its last turn ended on an error from its harness's API, and nothing has been said since:
    /// what the harness said went wrong. A lost connection (`connection_lost`) is one too, its
    /// words here; a usage limit's refusal is `limit` instead. None from Macs before 2026-11-11.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_error: Option<ApiError>,
    /// Its last turn ended because its account's sign-in was turned down (expired, revoked or
    /// signed out), and nothing has been said since. Not an `api_error`: trying again doesn't
    /// mend it, a sign-in does. None from Macs before 2026-11-17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub signed_out: Option<SignedOut>,
    /// Its last turn was cut off: what ran it ended partway through (its terminal closed, the
    /// Mac restarted, it was killed), and nothing has gone on since. When the turn last did
    /// something. None from Macs before 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub cut_off: Option<i64>,
    /// A provider refusal or content-policy error was recorded in this conversation. Kept
    /// across later turns; absent on older peers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flagged: bool,
    /// The model it's on, as its harness names it (`claude-opus-5-5`, `gpt-5.5`): the one its
    /// latest reply came from, or one it was switched to since. None where the harness doesn't
    /// say, and from Macs before 2026-10-06.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reasoning effort it's on, as its harness names the level (`high`, `xhigh`, `max`):
    /// the one its latest reply was made at, or one it was set to since. None where the harness
    /// doesn't say, and from Macs before 2026-10-14.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// How it goes about what would need your say (`SessionMode`): Claude Code's manual, plan or
    /// bypass permissions, Codex's Default or Full Access, as its harness last wrote it. None
    /// where the harness doesn't say, and from Macs before 2026-10-13.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub mode: Option<SessionMode>,
    /// The modes it can be switched to here, each with its `id`, in the order its agent offers
    /// them: for a session Codealong runs, whose agent takes a switch (acp.rs `overlay`), and for
    /// one in a terminal Codealong presses keys in whose harness steps through its modes with
    /// Shift+Tab there, in that order (cycle.rs); none for any other, whose mode is changed
    /// where it runs. Empty from Macs before 2026-10-14, and the second kind from Macs before
    /// 2026-10-22.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modes: Vec<SessionMode>,
    /// How much of its model's context window its conversation fills now, as its latest call
    /// sent it. None where the harness doesn't say, before its first reply, and from Macs before
    /// 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<ContextUse>,
    /// The worktree its harness made for it and holds (Claude Code's `--worktree` or
    /// `EnterWorktree`), which the harness removes as the session exits its own way, or asks
    /// whether to keep when anything in it would be lost. Mark as done ends it that way
    /// (`idle::ending`), so the harness cleans up after it. None where it has none, where its
    /// harness doesn't say, and from Macs before 2026-10-07.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_worktree: Option<String>,
    /// It works for an agent, not for you: started by another session's agent with `codealong
    /// start --helper`, or by an automatic review of a PR. A turn it ends is idle rather than
    /// Your turn, and while it doesn't need you it's out of its worktree's status, the bar and
    /// the mark, listed under what it helps (`Session::helping`). None from Macs before
    /// 2026-10-10, whose helpers show as sessions of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<Helper>,
    /// The remote start this helper fulfilled, even when its harness picked the session key later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<String>,
    /// The orchestrator whose session it is: it keeps watch over a project's sessions, or every
    /// project's without one of its own, for you (the engine's schedules/orchestrate.rs), and is
    /// listed first in their Sessions rather than among them. None for every other session, and
    /// from Macs before 2026-11-16.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orchestrator: Option<Orchestrator>,
    /// The bot whose session it is, now or before (the engine's bots.rs): a bot keeps one session
    /// going at a time, which is listed under it first in Sessions, and its earlier ones are
    /// archived, listed only under the bot. None for every other session, and from Macs before
    /// 2026-12-04.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bot: Option<SessionBot>,
    /// What it has kept watch over for a bot, each a project or None for All projects: what it
    /// said of each stays under that project's word on decision models, its watch moved or
    /// gone, or its bot deleted. Only its own Mac goes by it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub watched: Vec<Option<String>>,
    /// A run of its harness that nobody is at: a script or an agent ran it on a prompt and reads
    /// what comes back itself (`claude -p`, `codex exec`), often hundreds at a time. A turn it
    /// ends is idle rather than Your turn, an error and all; while it doesn't need you it's out
    /// of its worktree's status, the bar and the mark (`Session::unattended`), and counted on the
    /// row of the session that started it (its `origin`) rather than listed. `codealong sessions`
    /// and `changes` leave it out unless asked. False where its harness doesn't say (OpenCode,
    /// Antigravity, Cursor), for a session Codealong runs itself, and from Macs before
    /// 2026-10-13.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub headless: bool,
    /// Hearing a meeting now, on its own Mac (listen.rs; set with its rule,
    /// `board::apply_listening`). Its turns come and go every few seconds while it does and none
    /// waits on you, so the windows show this where its status is. False from Macs before
    /// 2026-11-10.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub listening: bool,
    /// The pages on the web it made or showed you (`Artifact`), the one it last published,
    /// updated or opened first. Empty where its harness makes none, and from Macs before
    /// 2026-10-12.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub artifacts: Vec<Artifact>,
    /// The color its harness gives it, as that names it (Claude Code's `/color`: red, blue,
    /// green, yellow, purple, orange, pink or cyan), which a picture drawn for its emblem is
    /// mostly in.
    #[serde(skip)]
    pub color: Option<String>,
    /// Whether the harness's own record or process currently has an open turn (even when `status`
    /// is shown as `Status::Needs` for an ACP form or a Codex `asks_aside` question).
    #[serde(skip)]
    pub turn_open: bool,
    /// Codealong runs it, and the last turn it ran was stopped or ended on an error, with none
    /// begun since: what waited for that turn wasn't sent by itself, and a PR's news waits for a
    /// later turn to end (nudges.rs). For the engine's rules.
    #[serde(skip)]
    pub ended_short: bool,
    /// When the harness's latest turn started (e.g. Codex `task_started`), which advances even
    /// when `last_prompt_at` does not (`codex/rollout.rs`).
    #[serde(skip)]
    pub turn_started_at: Option<i64>,
    /// A small picture beside its title, to tell it apart and remember it by (emblems.rs, when
    /// `[emblems]` is on). None until it has one, and from Macs before 2026-10-27, whose emblems
    /// were icons on colors.
    #[serde(default, skip_serializing_if = "Option::is_none", deserialize_with = "emblem_or_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub emblem: Option<Emblem>,
    /// Other non-helper sessions this session has been actively messaging back and forth with
    /// recently (chatter.rs): shown so split ownership and peer loops are visible at a glance.
    /// Empty when there is no recent peer chatter, and from Macs before 2026-11-24.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub peers: Vec<PeerTalk>,
}

/// Recent peer-to-peer message activity between this session and another non-helper session
/// (`Session::peers`, chatter.rs).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PeerTalk {
    /// The other session's key on its device.
    pub key: String,
    /// The other session's title.
    pub title: String,
    /// Messages exchanged in both directions within the recent window.
    pub count: u32,
    /// Direction changes (back-and-forth flips) within the recent window.
    pub flips: u32,
    /// When the latest message went (epoch ms).
    pub last_at: i64,
}

/// A session's emblem: something you can name that stands for what it works on, an emoji Jev
/// picked or a picture an account drew (emblems.rs), different from the ones of the sessions
/// beside it where it can be.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Emblem {
    /// The emoji, when it's one, or when it has one beside its picture, shown in place of a
    /// picture that doesn't load.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// The picture, when it's one: a kept image's name (`<hash>.png`), which a window loads from
    /// the Mac the session is on and another device asks that Mac for (`api::IMAGE_READ`, as
    /// `images/<name>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    /// What it shows, in a word or two ("dinosaur"), for its tooltip.
    #[serde(default)]
    pub name: String,
}

/// An emblem, or None for one that shows nothing: Macs before 2026-10-27 sent icons on colors
/// (`{color, accent, light, icon}`), which read as an emblem with no emoji or picture.
fn emblem_or_none<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Emblem>, D::Error> {
    Ok(Option::<Emblem>::deserialize(d)?.filter(|e| e.emoji.is_some() || e.picture.is_some()))
}

/// A page on the web a session made or showed you, as its records say: an artifact Claude Code
/// published, made from a type or opened (`Adapter::artifact_made`). One a session published
/// again is one artifact, as it last stood.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub url: String,
    /// What the page is called.
    pub title: String,
    /// What the session last did with it, in a word or two: "Updated · version 9".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// When it last did, or 0 where its record doesn't say.
    pub at: i64,
}

/// An orchestrator a session is the session of (`Session::orchestrator`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(default, rename_all = "camelCase")]
pub struct Orchestrator {
    /// Its schedule's id, which the windows pause, resume, run and edit it by.
    pub schedule: String,
    /// The project it keeps watch over, by its name; none for All projects.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// It's paused: it keeps watch over nothing until it's resumed.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub paused: bool,
    /// When it last looked: its latest run that went to its session. None before its first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub looked_at: Option<i64>,
}

/// The bot a session is a session of (`Session::bot`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(default, rename_all = "camelCase")]
pub struct SessionBot {
    /// Its id, which the windows change it by.
    pub id: String,
    /// What it's named by: `security`, written `bot:security`.
    pub slug: String,
    pub name: String,
    /// The emoji its sessions show beside their titles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub emoji: Option<String>,
    /// This session's number among the bot's sessions, the first being 1.
    pub n: u32,
    /// It's the one the bot keeps going now; an earlier one was taken over from.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub current: bool,
    /// The bot is paused: the schedules that wake it are skipped.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub paused: bool,
}

/// What a helper session works for: the session whose agent started it, or the PR it reviews.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Helper {
    /// The session whose agent started it, by its key: the one its origin names.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The PR whose automatic review it is, by its key as reviews.json has it, which ignores case
    /// (`owner/name#7`, lowercased).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<String>,
    /// Its session is told when its turn ends or it waits on you (`codealong start --helper
    /// --report`), on the Mac they run on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub report: bool,
    /// You sent it a message from Codealong after an agent last did (state.rs `talking`), so what
    /// it says now is for you: it's listed, and its turns wait on you, as a session of yours does,
    /// still as what it helps (`Session::helps_an_agent`). An agent's message, or the next round
    /// of a review, makes it its agent's again. False from Macs before 2026-10-21.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

/// Active reporting helpers a session waits on (`board::apply_waiting_helpers`,
/// `codealong start --helper --report`): how many are working (or starting), how many wait on you,
/// and when the earliest began. Kept apart from `Session::status` so mid-turn rules (`Voice::due`,
/// message queueing, stop/steer) still go by the session's own turn.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(default, rename_all = "camelCase")]
pub struct WaitingHelpers {
    pub working: u32,
    pub waiting: u32,
    pub since: i64,
}

/// A session's id as lists show it: its first seven characters.
pub fn short_id(id: &str) -> String {
    id.chars().take(7).collect()
}

impl Session {
    /// A session's key: its harness, its account and its id there. This is the one place the
    /// key's form is written, so whatever makes a key from the three asks here.
    pub fn key_for(harness: Harness, account: &str, id: &str) -> String {
        format!("{}:{account}:{id}", harness.config())
    }

    /// Whether its turn is over with something still running that wakes it as it ends: a command
    /// (`background`) or agents (`agents`) it started in the background, or a command you ran
    /// for it (`RunningIn::yours`), whose output it's sent. There's no turn to stop or to send
    /// into then; a prompt starts one.
    pub fn left_running(&self) -> bool {
        self.background.is_some() || !self.agents.is_empty() || self.running.as_ref().is_some_and(|r| r.yours)
    }

    /// Whether its work isn't over: it's taking a turn or has what its turn left running in the
    /// background (`left_running`), or it waits on you (a call to allow, a question, a reply that
    /// asks, an error), or a command you ran for it still runs, which an app's thread between
    /// turns has without running itself. A helper of a session marked done that's like this goes on as yours
    /// unless you say to end it too, which the windows ask (actions.rs `finish_helpers`).
    /// `src/lanes.ts` `unfinished` says the same for the windows.
    pub fn unfinished(&self) -> bool {
        let yours_running = self.running.as_ref().is_some_and(|r| r.yours);
        (self.live && (self.status == Status::Working || self.left_running())) || yours_running || matches!(self.status, Status::Needs | Status::Error)
    }

    /// Working only in that it waits on what its turn left running in the background
    /// (`left_running`): counted as working, drawn waiting. `src/lanes.ts` `waitsInBackground`
    /// says the same for the windows.
    pub fn waits_in_background(&self) -> bool {
        self.status == Status::Working && self.left_running()
    }

    /// Idle or stopped only in that its own turn ended while reporting helpers it started are
    /// still active (`waiting_helpers`): listed with working and drawn waiting, unless snoozed.
    /// `src/lanes.ts` `waitingOnHelpers` says the same for the windows.
    pub fn waiting_on_helpers(&self) -> bool {
        self.waiting_helpers.is_some() && matches!(self.status, Status::Idle | Status::Stopped) && self.snoozed_until.is_none()
    }

    /// Kept out of what waits on you for now, whatever its status: snoozed until a time, set
    /// aside until its side conversation answers (`aside`), or waiting a moment for Jev's read of
    /// its reply (`reading`).
    pub fn held_back(&self) -> bool {
        self.snoozed_until.is_some() || self.aside.is_some() || self.reading.is_some()
    }

    /// Where it runs, read once from what says so, in the order that settles a session two of
    /// them are true of: one Codealong runs itself is in no terminal and is no job of its
    /// harness's, whatever else its records say, and a job has no tab of its own.
    pub fn runs(&self) -> Runs {
        match (self.surface, self.pid) {
            _ if !self.live => Runs::Nowhere,
            _ if self.hosted => Runs::Hosted,
            _ if self.attach_command.is_some() => Runs::Job,
            (Surface::App, _) => Runs::App,
            (Surface::Cli, Some(pid)) => Runs::Tab(pid),
            (Surface::Cli, None) => Runs::NoTab,
        }
    }

    /// Why it needs you, read from what it says of itself; none for a session that doesn't, and
    /// for one that needs you with nothing more to say. Stuck comes first, as a headline has it:
    /// a session gone quiet is stuck whatever else is known of it. The readers that build a
    /// session write what it waits on as its excerpt (`board::asks_you`, `HELD_MESSAGE`), and
    /// this is the one place those words are read back.
    pub fn need(&self) -> Option<Need> {
        if self.stalled_since.is_some() {
            return Some(Need::Stuck);
        }
        if self.status != Status::Needs {
            return None;
        }
        let excerpt = self.excerpt.as_deref();
        if self.asks {
            Some(Need::Reply)
        } else if excerpt.is_some_and(|e| e.starts_with(ASKS_YOU)) {
            Some(Need::Question)
        } else if excerpt.is_some_and(|e| e.starts_with(HELD_MESSAGE)) {
            Some(Need::Message)
        } else if excerpt.is_some_and(|e| e.starts_with(TERMINAL_ASKS)) {
            Some(Need::Input)
        } else if excerpt.is_some_and(|e| e.starts_with(START_WAITS)) {
            Some(Need::Start)
        } else {
            excerpt.map(|_| Need::Approval)
        }
    }

    /// Writes down why it needs you (`Session::need`), for the windows and other devices, once
    /// nothing more will change what it waits on.
    pub fn settle_need(&mut self) {
        self.need = self.need();
    }

    /// Reads why it needs you where what sent or kept it didn't say: a device of a build from
    /// before `Session::need`, or a copy of one kept on disk. What a device did say stands, a
    /// later build's need this one doesn't know (`Need::Other`) among it.
    pub fn fill_need(&mut self) {
        if self.need.is_none() {
            self.settle_need();
        }
    }

    /// Whether it waits on you to answer a prompt (a permission, a question through its
    /// harness, a held message), where what's typed would answer it: not one whose reply only
    /// asks you something, nor a stuck one, which sits at no prompt, nor one whose command waits
    /// for input in its own terminal, nor one whose helper waits on a screen in its own.
    /// `src/lanes.ts` `waitsOnYou` says the same for the windows.
    pub fn waits_at_a_prompt(&self) -> bool {
        self.status == Status::Needs && !matches!(self.need(), Some(Need::Reply | Need::Stuck | Need::Input | Need::Start))
    }

    /// Whether its harness ended its last turn short, before the agent was done: a lost
    /// connection, its account's usage limit, a sign-in turned down, or what ran it ending partway.
    /// What's last in its conversation is then an error, not a reply its agent spoke for.
    pub fn cut_short(&self) -> bool {
        self.connection_lost.is_some() || self.limit.is_some() || self.signed_out.is_some() || self.cut_off.is_some()
    }

    /// Whether it waits on its user as an agent watching it hears (a helper's report, `codealong
    /// session wait`, the changes feed), and so isn't its agent's to mark done: it needs them or
    /// stopped on an error, or its account's sign-in was turned down, whose turn didn't end but
    /// waits on a sign-in (theirs, unless it comes right by itself).
    pub fn waits_on_its_user(&self) -> bool {
        matches!(self.status, Status::Needs | Status::Error) || (self.signed_out.is_some() && self.status != Status::Working)
    }

    /// A helper whose turns are for what it helps, not for you: every helper, but one you're
    /// talking to (`Helper::yours`). `src/lanes.ts` `helpsAnAgent` says the same for the windows.
    pub fn helps_an_agent(&self) -> bool {
        self.helper.as_ref().is_some_and(|h| !h.yours)
    }

    /// A helper that doesn't need you: out of its worktree's status, the bar, the mark and the
    /// queue, and listed under what it helps. One that needs you (a call to allow, a question, an
    /// error) waits on you as any session does, so its agent isn't left waiting on it unseen, and
    /// so does one you're talking to (`helps_an_agent`).
    pub fn helping(&self) -> bool {
        self.helps_an_agent() && !matches!(self.status, Status::Needs | Status::Error)
    }

    /// A helper (`helping`) or a headless run (`headless`) that doesn't need you: what started it
    /// waits on it, not you, so it's out of its worktree's status, the bar, the mark and the
    /// queue. One waiting on a call to allow waits on you as any session does. `src/lanes.ts`
    /// `unattended` says the same for the windows.
    pub fn unattended(&self) -> bool {
        (self.helps_an_agent() || self.headless) && !matches!(self.status, Status::Needs | Status::Error)
    }

    /// Your turn only to be read: its turn ended, you haven't seen it, and its work is finished
    /// (`finished`). It comes after the turns that want something of you wherever Your turn is
    /// listed or worked through. `src/lanes.ts` `waitsFinished` says the same for the windows.
    pub fn waits_finished(&self) -> bool {
        self.status == Status::Unread && self.finished.is_some()
    }

    /// A session of which only whose it is is known: in a terminal, idle, not running, with no
    /// title, folder or times. Whatever builds a session says what it knows and takes the rest
    /// from here (`..Session::new(…)`), so a new field's neutral value goes here and nowhere
    /// else. There's no `Default`: a session without a harness, an account and an id is no
    /// session.
    pub fn new(harness: Harness, account: &str, id: &str) -> Session {
        Session {
            key: Session::key_for(harness, account, id),
            id: id.to_string(),
            short_id: short_id(id),
            harness,
            account: account.to_string(),
            surface: Surface::Cli,
            status: Status::Idle,
            live: false,
            pid: None,
            title: String::new(),
            cwd: String::new(),
            work: Vec::new(),
            reply_tail: None,
            first_prompt: None,
            last_prompt: None,
            reply_head: None,
            name: None,
            started_at: None,
            status_since: None,
            last_activity: 0,
            last_prompt_at: 0,
            turn_ended: None,
            input_at: None,
            excerpt: None,
            resume_command: None,
            app_account: false,
            open_target: String::new(),
            visitor: None,
            headline: String::new(),
            detail: None,
            branch: None,
            folder_branch: None,
            synthetic_copy: false,
            archived: false,
            attach_command: None,
            remote_control: None,
            terminal: None,
            continues: None,
            origin: None,
            moved_to: None,
            stalled_since: None,
            need: None,
            background: None,
            agents: Vec::new(),
            tasks: Vec::new(),
            running: None,
            queued_at: None,
            queued: Vec::new(),
            returned_queued: Vec::new(),
            held_stamp: None,
            insight: None,
            finished: None,
            asks: false,
            hosted: false,
            stoppable: false,
            steerable: false,
            snoozed_until: None,
            snoozed_for_room: false,
            snoozed_wake: None,
            quiet: false,
            raised: None,
            agent_seen: None,
            side_answer: None,
            aside: None,
            reading: None,
            waiting_helpers: None,
            suggestions: None,
            labels: Vec::new(),
            pin: None,
            earlier: false,
            chrome: None,
            browser_tabs: Vec::new(),
            limit: None,
            connection_lost: None,
            api_error: None,
            signed_out: None,
            cut_off: None,
            flagged: false,
            model: None,
            effort: None,
            mode: None,
            modes: Vec::new(),
            context: None,
            own_worktree: None,
            helper: None,
            delegation: None,
            orchestrator: None,
            bot: None,
            watched: Vec::new(),
            headless: false,
            listening: false,
            artifacts: Vec::new(),
            color: None,
            turn_open: false,
            ended_short: false,
            turn_started_at: None,
            emblem: None,
            peers: Vec::new(),
        }
    }
}

/// The mode a session runs in, as its harness has it: what it does without asking you.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionMode {
    pub kind: ModeKind,
    /// The harness's own name for it, as its own window shows it: "Manual", "Accept edits",
    /// "Full Access", "Approve for me".
    pub label: String,
    /// What that means, in a sentence.
    pub detail: String,
    /// Its harness's id for it (Claude Code's `acceptEdits`), which a switch to it names
    /// (`session-mode`): set where Codealong can switch a session to it (`Session::modes`), and
    /// on the mode such a session is in; empty otherwise.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub id: String,
    /// The mode Codealong expects a session to be in after it pressed Shift+Tab in its terminal,
    /// by its harness's order of modes, where the harness writes the mode only later (Claude
    /// Code, with the next prompt): it holds until the session's record says (cycle.rs). False
    /// from Macs before 2026-10-22.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub expected: bool,
}

/// How much a mode lets a session do without asking you, from the least.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum ModeKind {
    /// It plans, and changes nothing until you take the plan.
    Plan,
    /// It reads, and changes nothing without asking.
    ReadOnly,
    /// It asks before it edits files or runs commands that do more than look.
    Asks,
    /// It edits files without asking, and asks before other commands.
    Edits,
    /// Something other than you answers what it would ask: a reviewer or a classifier.
    Auto,
    /// It does everything without asking.
    Skips,
    /// One a later version names, or one its harness has that none of these says.
    #[serde(other)]
    Other,
}

impl SessionMode {
    pub fn new(kind: ModeKind, label: &str, detail: &str) -> Self {
        SessionMode { kind, label: label.to_string(), detail: detail.to_string(), id: String::new(), expected: false }
    }

    /// The same, as `id` names it for a switch.
    pub fn with_id(self, id: &str) -> Self {
        SessionMode { id: id.to_string(), ..self }
    }
}

/// How full a session's context window is: the tokens its latest call sent, counted as its
/// harness counts them for its own context meter, and the window, where it's known.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ContextUse {
    pub used: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<u64>,
}

/// A message a session's harness holds until the turn it's taking ends (`Session::queued`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct QueuedMessage {
    /// Its id in its harness's queue: for one Codealong queued, the one its send said
    /// (`api::Sent::queued`).
    pub id: String,
    /// When it was queued.
    pub at: i64,
    /// What it says, each image in it as `[Image #n]`.
    pub text: String,
    /// Another session's message (`codealong session send`): what its agent wrote, without the
    /// byline it starts with for the session that gets it, which a window shows as that agent's
    /// message rather than as yours. None for anything else, and from Macs before 2026-12-04.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said: Option<String>,
    /// Who sent it, as `api::Item::from` says for one in the conversation, where `said` is set
    /// and its byline names a session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// The sending session's key, as `api::Item::from_key`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_key: Option<String>,
    /// The side conversation that sent it, as `api::Item::from_side`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    /// Sent as an FYI, as `api::Item::fyi`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fyi: bool,
    /// One of Codealong's own messages (a PR's news, a helper's): what its card says, and what it
    /// says past the line it starts with, which a window shows as Codealong's card, not as yours.
    /// Apart from `said`, which a Mac before 2026-12-05 reads as another session's. None for
    /// anything else, one listed by its first line alone (Aside's), and from Macs before then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own: Option<OwnMessage>,
}

/// One of Codealong's own messages a session holds (`QueuedMessage::own`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OwnMessage {
    /// What its card says in a line, as `api::Item::glance` does once it goes in.
    pub glance: crate::glance::Glance,
    /// Its text past the line it starts with.
    pub said: String,
}

impl QueuedMessage {
    /// One its harness holds, saying only what it says.
    pub fn new(id: impl Into<String>, at: i64, text: impl Into<String>) -> QueuedMessage {
        QueuedMessage { id: id.into(), at, text: text.into(), said: None, from: None, from_key: None, from_side: None, fyi: false, own: None }
    }
}

/// The usage limit a session's last turn ended on, as its harness recorded it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionLimit {
    /// The limit, as its account's `Meter` keys it (`session`, `week`, `model:<name>`), when
    /// the harness said which.
    pub meter: Option<String>,
    /// When the limit lifts, when the harness said.
    pub resets_at: Option<i64>,
    /// The account's extra usage was refused too (spent or turned off), so raising its spend
    /// limit would also let it go on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub spend_capped: bool,
    /// When it was refused.
    pub at: i64,
    /// Another account of its harness with room for it, to move it to (`board::limit_moves`).
    pub move_to: Option<String>,
    /// Codealong on its Mac tells it to carry on once the limit lifts (config.toml's `[limits]
    /// continue_when_lifted`). None from Macs before 2026-10-15.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
    /// The model its last reply came from, which decides which of an account's limits it spends.
    #[serde(skip)]
    pub model: Option<String>,
}

/// A turn a lost connection ended, as its harness recorded it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ConnectionLost {
    /// When the turn ended.
    pub at: i64,
    /// Codealong on its Mac tells it to carry on once its API can be reached again (config.toml's
    /// `[sessions] continue_after_network_error`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
}

/// An error from its API that ended a session's turn, as its harness recorded it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    /// When the turn ended.
    pub at: i64,
    /// What went wrong, in a line, in the harness's words ("529 Overloaded. This is a
    /// server-side issue, usually temporary.").
    pub said: String,
}

/// A turn its account's sign-in was turned down for, as its harness recorded it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignedOut {
    /// When the turn ended.
    pub at: i64,
    /// What the harness said, in a line ("OAuth token revoked · Please run /login").
    pub said: String,
    /// Codealong on its Mac tells it to carry on once its account reads signed in again
    /// (config.toml's `[sessions] continue_after_sign_in`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub continues: bool,
}

/// Replies suggested for a session by another session that read it (a supervisor going over the
/// sessions that wait on you) through `codealong session suggest`. Each goes as it is, as if you'd
/// typed it, and nothing goes until you pick one; for questions it asks, choices of their own,
/// picked for you to answer with. Kept on the session's Mac (suggestions.rs) until something is
/// sent to the session or a turn of its starts.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Suggestions {
    /// The replies, best first; none where it picks among the choices of questions it asks.
    pub replies: Vec<String>,
    /// For questions the session asks you (`api::Pending::questions`): the labels of the choices
    /// picked for each, by its question, which its question box shows picked. Devices from before
    /// 2026-10-10 don't show them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub picks: BTreeMap<String, Vec<String>>,
    /// Why each question's pick, briefly, by its question, where the suggester said: its question
    /// box shows it with the pick. Devices from before 2026-10-11 don't show them.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub why: BTreeMap<String, String>,
    /// Why, or what to weigh, in a sentence or two, when the suggester said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The session that suggested them, by its key on its own device, when one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// That session's title when it suggested them, to name it by on any device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    /// When they were suggested, by the clock of the session's Mac.
    pub at: i64,
    /// When the session was last sent a prompt as the suggester read it (its `last_prompt_at`):
    /// they answer the reply to that prompt, and nothing once it's been sent another. None from
    /// Macs before 2026-10-09, whose suggestions go by `at`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_at: Option<i64>,
}

/// A session moved to the top of what waits on you (`Session::raised`): when, and by whom. The
/// queues go to the ones you moved first, then the ones agents did, each the latest first
/// (`board::raised_order`).
/// The side conversation that answered last since you saw a session (`Session::side_answer`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SideAnswer {
    /// Its record's id (`api::Side::id`).
    pub id: String,
    /// It's the session's open one; closed, it's read where the kept ones are.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub open: bool,
    /// When it finished answering, by the clock of the session's Mac.
    pub at: i64,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Raised {
    /// When it was moved, by the clock of the session's Mac: a prompt sent to it after this, or
    /// its finished turn seen, takes it back to its place.
    pub at: i64,
    /// An agent moved it (`codealong session raise`), not you at a window.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent: bool,
    /// The agent's session, by its key on its own device, when the command found one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// That session's title when it moved it, to name it by on any device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    /// Why, in a sentence, when the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A finished turn its own agent marked seen (`Session::agent_seen`): when it said so, and why.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AgentSeen {
    /// When the agent marked it, by the clock of the session's Mac, during the turn it marked.
    pub at: i64,
    /// What the turn came to, in a sentence, when the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// A command a session's agent started in the background (`Session::tasks`): a Claude Code
/// shell (a Bash call run in the background, or one moved there past its timeout) or Monitor, or
/// a Codex background terminal (a command still running when its call returned).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BackgroundTask {
    /// Its harness's id for it: Claude Code's task id (`b…`), Codex's process id.
    pub id: String,
    /// The command, or "" where its harness's record didn't say.
    pub command: String,
    /// What the agent said it's for (a Bash call's `description`), or "".
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub about: String,
    /// A Claude Code Monitor: a command whose every line of output wakes the agent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub monitor: bool,
    pub started_at: i64,
    /// When it ended, once its harness said so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<i64>,
    /// How it ended, as its harness put it (`completed`, `failed`, `killed`, `stopped`), or
    /// `expired` for a Claude Code Monitor whose time ran out, which its harness says in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i64>,
    /// The file its harness writes its output to, where it keeps one (Claude Code's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

/// A command running in a terminal that a session waits on: one you allowed, which its agent
/// waits on mid-turn, or one you ran for it yourself (`yours`), whose output it's sent when it ends.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RunningIn {
    /// The terminal app its tab is in (Ghostty, Rex…), or Codealong for a terminal under the
    /// session.
    pub terminal: String,
    /// The command, less a leading `cd` to its folder, which the session's worktree says.
    pub command: String,
    /// You ran it for the session (`!` in its box, Run on a block): its turn is over, and what the
    /// command prints goes to it as your message once it ends, so it waits on the command as on
    /// one its turn left running in the background (`Session::left_running`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yours: bool,
}

/// Where a session came from: the session it was forked from or started by.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionOrigin {
    /// That session's key.
    pub key: String,
    pub how: OriginHow,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum OriginHow {
    /// A copy of that session's conversation as far as it went, going on by itself: Claude
    /// Code's `/fork` and `/background` (a job's `forkParentSessionId`), the Claude app's Fork
    /// and `btw` (`forkedFromSessionId`), Codex's `fork` (`forked_from_id`), OpenCode's
    /// (`fork_session_id`), and Codealong's Fork.
    Fork,
    /// That session's agent started it: `codealong start` run from it, a thread the Codex app
    /// made for it (`create_thread`), a task it offered in the Claude app (`spawn_task`), or a
    /// headless run a command of its ran (`board::started_by`).
    Started,
}

/// A session's tabs in Chrome, as its record last listed them.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChromeTabs {
    /// Chrome's ids for its tab group's tabs, the one it last acted on first; empty once
    /// they're closed (or when driven through URL-only MCPs such as Chrome DevTools MCP).
    pub tabs: Vec<i64>,
    /// True while at least one tracked Chrome tab is live, including URL-only MCP tabs whose
    /// `tabs` numeric ID list is empty.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<bool>", optional))]
    pub open: bool,
    /// The page it last acted on, kept after its tabs close to open again.
    pub url: String,
    pub title: String,
    /// The Chrome profile they're in, as its picker names it, when Chrome has more than one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// That profile's folder (`Profile 12`), where the page opens again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_dir: Option<String>,
    /// When it last used Chrome.
    pub at: i64,
}

impl ChromeTabs {
    /// True when this session has a live Chrome tab (either by numeric `tabId` or via a live
    /// URL-only browser MCP session).
    pub fn is_open(&self) -> bool {
        self.open || !self.tabs.is_empty()
    }
}

/// Which browser owns a linked `BrowserTab`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum TabBrowser {
    #[default]
    Chrome,
}

/// A browser tab a session is working in or opened (Claude in Chrome), shown as a chip in the
/// session's header to focus that tab or reopen its page.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserTab {
    pub browser: TabBrowser,
    /// Tab identifier for targeting this tab when focusing: Chrome's numeric `tabId` (as a
    /// decimal string, while open).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Browser window ID when known, matching Chromium AppleScript's `id of window`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_id: Option<i64>,
    pub url: String,
    pub title: String,
    /// Browser profile name when that browser has more than one profile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
    /// Browser profile folder (`Default`, `Profile 12`), used to reopen the page if closed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile_dir: Option<String>,
    /// True while the tab is known to be open (vs closed and kept only to reopen its URL).
    #[serde(default)]
    pub open: bool,
    /// When this tab was last used or updated (ms).
    #[serde(default)]
    pub at: i64,
}

/// Jev's read of a session (insights.rs). Each part is there only when it was asked: how a turn
/// ended when one has, the command's risk while it waits on you.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(optional_fields))]
#[serde(rename_all = "camelCase")]
pub struct SessionInsight {
    /// How likely it is that the reply ends asking you something.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks_you: Option<f64>,
    /// How far the work got: landed, pushed, committed, uncommitted, blocked, none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub landing: Option<String>,
    /// How likely it is that what you asked for is done.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished: Option<f64>,
    /// How risky the command waiting on you looks, 0 (reads only) to 3 (destructive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub risk: Option<f64>,
    /// How likely it is that the command a quiet session runs waits for typing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub waits_for_input: Option<f64>,
    /// What a command left running in the background does: polling, job, server or stalled.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_p: Option<f64>,
    /// How sure Jev was of its least sure answer, 0 to 1, when it said. Devices from before
    /// 2026-10-12 don't know it, nor the three below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f64>,
    /// The session of the agent that tagged it (`codealong session tag`), by its key on its own
    /// device, when one did: its fields then stand over Jev's read of the same moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// That session's title when it tagged it, to name it by on any device.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_title: Option<String>,
    /// Why, or what to weigh, in a sentence or two, when the agent said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// How its last reply leaves things with you, by the likeliest of the ways a reply can end
    /// (insights.rs `ENDINGS`): question, blocked, offer, handoff, waiting or report. `asks_you`
    /// is the chance of the first two together; this says which of the rest a reply that asks
    /// nothing is. None where it wasn't read, and from Macs before 2026-11-10.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    /// When its last reply says the work goes on: nothing happens, and nothing is needed from
    /// you, before then, so a snooze could run to it and the windows offer one (snooze.ts
    /// `suggestedSnooze`). Jev reads a day, which is that morning (insights.rs `waits_question`);
    /// an agent's tag says any time. It stays once the time has come: no snooze is offered
    /// then, and the work it put off is due, not done (board.rs `finished_of`). None where the
    /// reply names none, and from Macs before 2026-11-11.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waits_until: Option<i64>,
    /// That `waits_until` is Jev's read, under an agent's tag that didn't say how the reply ends
    /// (insights.rs `merged`): the agent in `by` didn't read it, and the windows say Jev did.
    /// False from Macs before 2026-11-18.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub waits_by_jev: bool,
    /// How long auto-snooze should snooze this session (`insights.rs` `SNOOZE_FOR`): one of `15m`,
    /// `30m`, `1h`, `3h`, `evening`, `tomorrow`, `week`. None where not read, and from older Macs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze_for: Option<String>,
    /// How sure the decision model was of `snooze_for` (0 to 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snooze_for_p: Option<f64>,
}

/// What ends a snooze early before `until` (`Snooze::wake`, `Session::snoozed_wake`,
/// `PrItem::snoozed_wake`), with `until` as the latest.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "kebab-case")]
pub enum SnoozeWake {
    /// Its account has room again (the usage limit that stopped it is over).
    Room,
    /// Pending CI checks on its PR finished (passing or failing).
    ChecksDone,
    /// Its PR got new activity (commits, reviews, comments) or was merged/closed.
    PrActivity,
    /// The turn it was taking when snoozed ended.
    TurnDone,
}

/// That a session's work is done with nothing left for you, and why (`Session::finished`).
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Finished {
    /// Something besides its last reply says so: a PR of its merged, a todo of its done, or its
    /// own status line. False when only a read of that reply does (Jev's, or an agent's tag):
    /// it looks finished.
    pub sure: bool,
    /// Why, each in a few words, what's known first: `#12 merged`, `todo done`.
    pub why: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Checks {
    pub passed: u32,
    pub failed: u32,
    pub pending: u32,
    pub skipped: u32,
    /// Names of failing checks.
    pub failing: Vec<String>,
}

/// A label of yours, which todos and sessions wear: kept with the todos on each device
/// (todos.json), by an id of its own so it can be renamed.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Label {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// One of the label colors (todos.rs `LABEL_COLORS`); any other is gray.
    #[serde(default)]
    pub color: String,
}

/// A label on a PR, as its repo on GitHub defines it.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrLabel {
    pub name: String,
    /// Its color as GitHub keeps it, six hex digits in lowercase without the `#`; empty when
    /// GitHub gave none that reads as one.
    pub color: String,
    /// What it's for, when the repo says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub number: u64,
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub checks: Checks,
    pub merge: Merge,
    pub updated_at: i64,
    pub merged_at: Option<i64>,
    pub closed_at: Option<i64>,
    /// It's approved, but by approvals of an earlier commit than the one it's at, which GitHub
    /// still counts where the repo doesn't dismiss them when commits come. Builds before
    /// 2026-10-20 don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub stale_approval: Option<StaleApproval>,
}

/// Approvals a PR has from before its latest commits (codealong's github.rs `stale_approval_of`):
/// GitHub counts them toward its review, and a merge would take in commits none of them saw.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StaleApproval {
    /// Who gave them, by login.
    pub by: Vec<String>,
    /// The commit the latest of them was of.
    pub commit: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GitInfo {
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    /// Uncommitted files, untracked included.
    pub dirty: u32,
    pub last_commit: Option<String>,
    pub last_commit_at: Option<i64>,
    /// Lines added and removed against the merge base with the default branch.
    pub added: Option<u32>,
    pub removed: Option<u32>,
    /// The default branch on the remote (`origin/main`), and how far HEAD has moved from it,
    /// whatever the branch tracks: commits only HEAD has (`base_ahead`) and commits only it has
    /// (`base_behind`). Other Macs' older versions don't send these.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base: Option<String>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base_ahead: Option<u32>,
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(optional = nullable))]
    pub base_behind: Option<u32>,
    /// When the worktree last took new work, from its HEAD's reflog (`git::reset_at`): another
    /// branch checked out, or its branch reset or made afresh.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_at: Option<i64>,
    /// Commits HEAD has that no remote branch has (`git rev-list HEAD --not --remotes`, Claude
    /// Code's own rule for a worktree it removes): they'd go with the worktree. None count when
    /// their change is in the default branch already, as a squash merge leaves a branch's
    /// commits (`git::unpushed_by`). Other Macs' older versions don't send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpushed: Option<u32>,
    /// Why the worktree is locked (`git worktree lock`), when it is: Claude Code locks the one a
    /// session of its runs in, `claude session <name> (pid <n> start <time>)`, and a session that
    /// was hung up on leaves its lock behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked: Option<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Target {
    pub id: String,
    pub icon: String,
    pub label: String,
    pub detail: Option<String>,
    pub kbd: Option<Vec<String>>,
    pub disabled: bool,
    /// `session`, `lane` or `pr`.
    pub group: String,
}

/// The project of worktrees in none of a device's projects. Such a lane is listed like any
/// project's, in All projects too, while it holds a session you haven't archived, and stays off
/// the board (`hidden`) without one; a device that has the repo in a project puts it there.
pub const ELSEWHERE: &str = "Elsewhere";

#[derive(Serialize, Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Lane {
    /// The worktree path, which is also its identity.
    pub id: String,
    pub project: String,
    pub repo: String,
    /// `owner/name` on GitHub.
    pub repo_slug: Option<String>,
    /// What GitHub calls the repo now, when that isn't `repo_slug`: the repo or its owner was
    /// renamed, and the remote still has the old name, which GitHub redirects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo_slug_now: Option<String>,
    pub path: String,
    pub callsign: String,
    pub origin: Origin,
    pub branch: Option<String>,
    /// Short commit when the HEAD is detached.
    pub detached: Option<String>,
    pub bay: Bay,
    pub glyph: Status,
    pub parked: bool,
    /// An Elsewhere lane with no session you haven't archived stays off the board.
    pub hidden: bool,
    /// One sentence; backtick spans render as code, `{ago:<ms>}` and `{for:<ms>}` as live times.
    pub headline: String,
    pub detail: Option<String>,
    pub sessions: Vec<Session>,
    pub pr: Option<Pr>,
    pub git: Option<GitInfo>,
    pub last_activity: i64,
    /// Jev reads every session here as finished, and nothing is running (`[decisions] sessions`): a
    /// worktree that may be ready to clean up.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub looks_finished: bool,
    pub targets: Vec<Target>,
    pub default_target: Option<String>,
    /// The device it's on, when that's another of your devices (peers.rs); none for this
    /// device's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub device: Option<DeviceTag>,
    /// The app it serves, to open in the browser: the URL set for it, or a page a server in its
    /// folder serves. Only this device's own, since the link only opens here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub preview: Option<Preview>,
    /// What it holds, for a worktree that takes one piece of work after another (reusable: its
    /// menu's Reuse for new work, or a main checkout left as it is). None for one kept for a
    /// single piece of work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reuse: Option<Reuse>,
    /// Not marked either way, but its branch has carried several merged PRs: Settings suggests
    /// making it reusable (`board::looks_reusable`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub looks_reusable: bool,
    /// Codealong's own chats (the engine's `config::chats_dir`): a session started here gets a
    /// folder of its own in it, for a question that belongs to none of your projects. It's on
    /// the board with no sessions too, hidden, so there's always one to start in.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub starts_chats: bool,
    /// The folder an app keeps the chats it starts with no folder of yours in (the engine's
    /// `chat_roots`), Codealong's own among them: its sessions are listed together for having no
    /// folder of yours, not for working on one thing, so they don't share a worktree.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub chats: bool,
    /// Codealong's own source: the worktree holds the Codealong app's `src-tauri/tauri.conf.json`
    /// (the engine's improve.rs). Improve Codealong starts its sessions here, on every device.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub codealong: bool,
    /// Whether it can be removed with nothing in it lost, and why not when it can't
    /// (`board::cleanup`): its menu's Clean up worktree. None until its git is read, and from
    /// another Mac's Codealong of before 2026-10-12.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cleanup: Option<Cleanup>,
}

/// What in a worktree no remote has (`api::Removal::lost`): its uncommitted and untracked files and
/// its commits on no remote, the first few of each by name, and how many there are in all.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct Lost {
    /// Files by their path in the worktree, as git status lists them.
    pub files: Vec<String>,
    pub file_count: u32,
    /// Commits by subject, newest first.
    pub commits: Vec<String>,
    pub commit_count: u32,
    /// What Delete worktree is asked with (`api::params::Remove::seen`): the worktree as this was
    /// read, its HEAD and its counts. One that changed since stays, to be looked at again.
    pub stamp: String,
}

/// Whether a worktree can go (`Lane::cleanup`).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Cleanup {
    /// Nothing in it would be lost: no uncommitted files, no commit only it has, nothing running
    /// in it.
    pub ok: bool,
    /// Why it stays, in a few words ("3 uncommitted files"); empty when it can go.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl Lane {
    /// A worktree of which only where it is and whose it is are known: its folder, which is
    /// also its id, its project and its repo. Idle, with no branch, sessions, PR or git state,
    /// and nothing said of how it was made. Whatever builds a lane says what it knows and takes
    /// the rest from here (`..Lane::new(…)`), so a new field's neutral value goes here and
    /// nowhere else.
    pub fn new(path: &str, project: &str, repo: &str) -> Lane {
        Lane {
            id: path.to_string(),
            project: project.to_string(),
            repo: repo.to_string(),
            repo_slug: None,
            repo_slug_now: None,
            path: path.to_string(),
            callsign: String::new(),
            origin: Origin::Other,
            branch: None,
            detached: None,
            bay: Bay::Idle,
            glyph: Status::Idle,
            parked: false,
            hidden: false,
            headline: String::new(),
            detail: None,
            sessions: Vec::new(),
            pr: None,
            git: None,
            last_activity: 0,
            looks_finished: false,
            targets: Vec::new(),
            default_target: None,
            device: None,
            preview: None,
            reuse: None,
            looks_reusable: false,
            starts_chats: false,
            chats: false,
            codealong: false,
            cleanup: None,
        }
    }
}

/// What a reusable worktree holds (`board::reuse_of`).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Reuse {
    /// No work: nothing uncommitted or unlanded, and no agent at work. New work can start here.
    Free,
    /// Work under way: uncommitted changes, commits that haven't landed, or an agent at work.
    Open,
    /// Its PR is open.
    Review,
    /// Its PR merged and nothing has changed since: new work can start once it's back on the
    /// default branch.
    Landed,
}

/// A worktree's app: where it opens, and the server behind it while one runs.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    /// The URL set for the worktree (`codealong preview set`, or its menu), or
    /// `http://localhost:<port>` for a page a server in its folder serves.
    pub url: String,
    /// The URL was set for it; false when it's a page found serving there.
    pub set: bool,
    /// The port given with the URL: which of the worktree's servers is the app.
    pub port: Option<u16>,
    /// The server that serves it, while one listens in the worktree's folder; none when the app
    /// isn't running.
    pub server: Option<PreviewServer>,
    /// The Chrome profile it opens in: the worktree's own, or else its project's
    /// (`chrome_profile` in config.toml). None opens it in the default browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chrome_profile: Option<String>,
    /// The profile was set for the worktree, not taken from its project.
    #[serde(default)]
    pub chrome_profile_set: bool,
}

/// A process listening on a TCP port, whose folder is in the worktree.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PreviewServer {
    pub pid: u32,
    pub port: u16,
    /// The process's name, such as `node`.
    pub name: String,
    /// The page's `<title>`.
    pub title: Option<String>,
    /// When the process started.
    pub started_at: i64,
    /// The key of the session whose command started it.
    pub session: Option<String>,
}

/// Which of your other devices a lane is on, as the windows mark it: its name, its short id, the
/// color you gave it (or the one its key picks), and whether it's connected now.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeviceTag {
    pub name: String,
    pub short: String,
    /// One of the label colors: gray, red, pink, purple, indigo, blue, teal, green.
    pub color: String,
    pub online: bool,
    pub last_seen: Option<i64>,
}

/// How busy a machine is, as it reads itself every half a minute (the engine's load.rs): what a
/// session started there would share it with. Its numbers are rounded, so it changes, and goes to
/// your other machines, only when they move.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Load {
    pub level: LoadLevel,
    /// Its load average over the last five minutes for each of its CPUs: at 1 every CPU is busy,
    /// at 3 two more threads wait for each. None where the OS keeps no load average (Windows).
    pub per_cpu: Option<f64>,
    pub cpus: u32,
    /// How much of its memory is free, in percent, as the OS counts it.
    pub memory_free: Option<u32>,
    /// macOS says memory is getting short (its memory pressure isn't normal).
    #[serde(default)]
    pub memory_short: bool,
    /// The levels its CPUs and its memory each put it at (`level` is the higher), which the
    /// windows color their bars by. None where not measured, or from an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_level: Option<LoadLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_level: Option<LoadLevel>,
    /// The disk its home is on. None where not read, or from an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<Disk>,
}

/// How much room a machine's disk has: the one its home, repos, worktrees and builds are on.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    /// What's free on it for you, in bytes, to two figures so it changes only when it moves.
    pub free: u64,
    pub size: u64,
    /// Busy as it gets full, strained when almost full and what's written there may fail. Kept out
    /// of the machine's `level`: a full disk doesn't slow what starts there, it stops its writes.
    pub level: LoadLevel,
}

/// A machine's load in a word, from the most room to the least.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LoadLevel {
    /// CPUs to spare and memory enough: a session started there gets going at once.
    Calm,
    /// Every CPU busy, or memory getting short, but keeping up.
    Busy,
    /// Far more work than CPUs, or memory critical: everything there waits, a new session too.
    Strained,
}

#[cfg(test)]
mod tests {
    #[test]
    fn usage_says_an_account_is_signed_in_only_where_it_can() {
        use super::{Harness, Meter, Severity, SignedInAs, Usage};
        let read = Usage { account: "work".into(), harness: Harness::Claude, plan: None, meters: Vec::new(), as_of: None, error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
        let meter = Meter { key: "week".into(), label: "Week".into(), window: "Weekly".into(), percent: 10.0, resets_at: None, severity: Severity::Normal, model: None };
        let who = SignedInAs { email: Some("ada@example.com".into()), ..SignedInAs::default() };
        assert_eq!(Usage { signed_in_as: Some(who.clone()), ..read.clone() }.signed_in(), Some(true));
        assert_eq!(Usage { meters: vec![meter.clone()], ..read.clone() }.signed_in(), Some(true));
        assert_eq!(Usage { needs_sign_in: true, signed_in_as: Some(who), ..read.clone() }.signed_in(), Some(false));
        assert_eq!(Usage { loading: true, ..read.clone() }.signed_in(), None, "still reading");
        assert_eq!(Usage { no_limits: true, error: Some("Cursor isn't signed in.".into()), ..read.clone() }.signed_in(), None, "a harness with no limits to read");
        assert_eq!(Usage { meters: vec![meter], error: Some("rate limited".into()), ..read }.signed_in(), None, "numbers kept from before a read that failed");
    }

    #[test]
    fn a_session_runs_in_one_place() {
        let s = || Session { live: true, ..crate::fixtures::session("claude:claude:a") };
        assert_eq!(Session { live: false, pid: Some(7), ..s() }.runs(), Runs::Nowhere);
        assert_eq!(Session { pid: Some(7), ..s() }.runs(), Runs::Tab(7));
        assert_eq!(s().runs(), Runs::NoTab);
        assert_eq!(Session { surface: Surface::App, pid: Some(7), ..s() }.runs(), Runs::App);
        let job = Session { attach_command: Some("claude attach 5".into()), pid: Some(7), ..s() };
        assert_eq!(job.runs(), Runs::Job);
        assert_eq!(Session { surface: Surface::App, ..job.clone() }.runs(), Runs::Job);
        // One Codealong runs itself is that before anything else its records say.
        assert_eq!(Session { hosted: true, ..job }.runs(), Runs::Hosted);
        assert_eq!(Session { hosted: true, surface: Surface::App, ..s() }.runs(), Runs::Hosted);
    }

    #[test]
    fn a_session_says_why_it_needs_you() {
        let s = |status, excerpt: Option<&str>| Session { status, excerpt: excerpt.map(str::to_string), ..crate::fixtures::session("claude:claude:a") };
        assert_eq!(s(Status::Needs, Some("Bash · `make`")).need(), Some(Need::Approval));
        assert_eq!(s(Status::Needs, Some("Asks you · Which color?")).need(), Some(Need::Question));
        assert_eq!(s(Status::Needs, Some("Held message from “Review 12”")).need(), Some(Need::Message));
        assert_eq!(Session { asks: true, ..s(Status::Needs, Some("Asks you · Want the PR?")) }.need(), Some(Need::Reply));
        let input = s(Status::Needs, Some("Waiting for input · `Continue? [y/N]`"));
        assert_eq!(input.need(), Some(Need::Input));
        let start = s(Status::Needs, Some("Its helper waits · Codex: Hooks need review"));
        assert_eq!(start.need(), Some(Need::Start));
        assert!(!start.waits_at_a_prompt());
        // With nothing more to say, it only needs you; and what a session that doesn't need you
        // last wrote is no need, whatever its words.
        assert_eq!(s(Status::Needs, None).need(), None);
        assert_eq!(s(Status::Working, Some("Asks you · Which color?")).need(), None);
        assert_eq!(s(Status::Unread, Some("Bash · `make`")).need(), None);
        // Gone quiet, it's stuck before anything else.
        let stuck = Session { stalled_since: Some(1), ..s(Status::Needs, Some("Stuck on `acme login`")) };
        assert_eq!(stuck.need(), Some(Need::Stuck));
        // Typing answers a prompt: an approval, a question, a held message, a need unsaid.
        for at_a_prompt in [s(Status::Needs, Some("Bash · `make`")), s(Status::Needs, Some("Asks you · Which color?")), s(Status::Needs, Some("Held message from “Review 12”")), s(Status::Needs, None)] {
            assert!(at_a_prompt.waits_at_a_prompt());
        }
        assert!(!stuck.waits_at_a_prompt());
        assert!(!input.waits_at_a_prompt(), "what's typed in its box goes to the session, not the command");
        assert!(!Session { asks: true, ..s(Status::Needs, None) }.waits_at_a_prompt());
        assert!(!s(Status::Working, None).waits_at_a_prompt());
    }

    #[test]
    fn a_need_is_written_down_and_read_from_any_build() {
        let mut s = Session { status: Status::Needs, excerpt: Some("Bash · `make`".into()), ..crate::fixtures::session("claude:claude:a") };
        assert!(!serde_json::to_string(&s).unwrap().contains("\"need\""));
        s.settle_need();
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains("\"need\":\"approval\""), "{text}");
        // Working again, what it waited on goes.
        s.status = Status::Working;
        s.settle_need();
        assert_eq!(s.need, None);
        // A later build's need this one doesn't know still reads, and stands where a need
        // unsaid is read from the rest.
        let later = text.replace("\"approval\"", "\"something-new\"");
        let mut later: Session = serde_json::from_str(&later).unwrap();
        later.fill_need();
        assert_eq!(later.need, Some(Need::Other));
        let mut unsaid = Session { status: Status::Needs, excerpt: Some("Bash · `make`".into()), ..crate::fixtures::session("claude:claude:a") };
        unsaid.fill_need();
        assert_eq!(unsaid.need, Some(Need::Approval));
    }

    use super::*;
    use serde_json::Value;

    /// An emblem is an emoji or a picture, with its name. A Mac from before sends icons on colors,
    /// which still read, as no emblem, so its feed isn't lost over one.
    #[test]
    fn an_emblem_is_an_emoji_or_a_picture() {
        let with = |emblem: Value| {
            let mut s = serde_json::to_value(Session::new(Harness::Claude, "claude", "abc")).unwrap();
            s["emblem"] = emblem;
            serde_json::from_value::<Session>(s).unwrap().emblem
        };
        let emoji = Emblem { emoji: Some("🦖".into()), picture: None, name: "t rex".into() };
        assert_eq!(serde_json::to_value(&emoji).unwrap(), serde_json::json!({ "emoji": "🦖", "name": "t rex" }));
        assert_eq!(with(serde_json::to_value(&emoji).unwrap()), Some(emoji));
        let picture = Emblem { emoji: None, picture: Some("0123456789abcdef.png".into()), name: "spool".into() };
        assert_eq!(with(serde_json::to_value(&picture).unwrap()), Some(picture));
        assert_eq!(with(serde_json::json!({ "color": "teal", "accent": "blue", "light": 5, "icon": "bug" })), None);
        assert_eq!(with(serde_json::json!({ "color": "pink", "harnessColor": "purple", "icon": "bug" })), None);
        assert_eq!(with(Value::Null), None);
    }

    #[test]
    fn a_key_is_the_harness_the_account_and_the_id() {
        assert_eq!(Session::key_for(Harness::Claude, "claude2", "abc"), "claude:claude2:abc");
        assert_eq!(Session::key_for(Harness::Codex, "codex", "0199-ab"), "codex:codex:0199-ab");
        assert_eq!(Session::key_for(Harness::Opencode, "opencode", "ses_1"), "opencode:opencode:ses_1");
        assert_eq!(Session::key_for(Harness::Antigravity, "antigravity", "c1"), "antigravity:antigravity:c1");
        let s = Session::new(Harness::Claude, "claude2", "abc12345-0000");
        assert_eq!((s.key.as_str(), s.id.as_str(), s.short_id.as_str(), s.account.as_str()), ("claude:claude2:abc12345-0000", "abc12345-0000", "abc1234", "claude2"));
        // A lane's folder is its id.
        let l = Lane::new("/r/app", "Acme", "app");
        assert_eq!((l.id.as_str(), l.path.as_str(), l.project.as_str(), l.repo.as_str()), ("/r/app", "/r/app", "Acme", "app"));
    }

    // The phone app and Macs of other builds read these, so how they're written can't move: the
    // JSON below is what builds before the constructors sent.

    #[test]
    fn a_session_goes_between_devices_as_it_did() {
        // With everything said, it reads and is written back the same.
        let sent: Value = serde_json::from_str(
            r#"{
                "key": "claude:claude2:abc", "id": "abc", "shortId": "abc", "harness": "claude", "account": "claude2", "surface": "app",
                "status": "needs", "live": true, "pid": 42, "title": "Fix the login", "cwd": "/r/app", "name": "login", "startedAt": 1,
                "statusSince": 2, "lastActivity": 3, "lastPromptAt": 4, "excerpt": "Bash · `ls`", "resumeCommand": "claude --resume abc",
                "appAccount": true, "openTarget": "s|claude:claude2:abc|focus", "visitor": "worked here", "headline": "Needs you", "detail": "now",
                "branch": "login", "archived": true, "attachCommand": "claude attach j1", "continues": "claude:claude2:from",
                "origin": { "key": "claude:claude2:from", "how": "fork" }, "stalledSince": 5,
                "insight": { "asksYou": 0.75, "landing": "pushed" }, "asks": true, "hosted": true, "stoppable": true, "snoozedUntil": 6, "quiet": true,
                "raised": { "at": 11, "agent": true, "by": "claude:claude:sup", "byTitle": "Supervisor", "note": "The deploy waits on it" },
                "agentSeen": { "at": 12, "note": "Nothing new on the deploy" },
                "suggestions": { "replies": ["Yes, push it", "Run the tests first"], "picks": { "Push it?": ["Yes"] }, "why": { "Push it?": "Its checks pass" }, "note": "It asks whether to push", "by": "claude:claude:sup", "byTitle": "Supervisor", "at": 10, "promptAt": 4 },
                "earlier": true,
                "chrome": { "tabs": [7, 8], "url": "https://example.com/", "title": "Example", "profile": "Work", "profileDir": "Profile 1", "at": 9 },
                "helper": { "parent": "claude:claude2:from", "pr": "acme/app#7" }
            }"#,
        )
        .unwrap();
        let s: Session = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(serde_json::to_value(&s).unwrap(), sent);
        assert_eq!((s.harness, s.surface, s.status, s.origin.as_ref().map(|o| o.how)), (Harness::Claude, Surface::App, Status::Needs, Some(OriginHow::Fork)));

        // An older build's, from before the fields added since: it reads as the constructor's
        // session with what it says, and a session with nothing more to say is written as this.
        let old = r#"{"key":"codex:codex:0199abcd-12","id":"0199abcd-12","shortId":"0199abc","harness":"codex","account":"codex","surface":"cli","status":"idle","live":false,"pid":null,"title":"","cwd":"","name":null,"startedAt":null,"statusSince":null,"lastActivity":0,"lastPromptAt":0,"excerpt":null,"resumeCommand":null,"appAccount":false,"openTarget":"","visitor":null,"headline":"","detail":null,"branch":null,"archived":false,"attachCommand":null,"stalledSince":null}"#;
        let read: Session = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), old);
        assert_eq!(serde_json::to_string(&Session::new(Harness::Codex, "codex", "0199abcd-12")).unwrap(), old);
    }

    #[test]
    fn a_lane_goes_between_devices_as_it_did() {
        let sent: Value = serde_json::from_str(
            r#"{
                "id": "/r/app-fix", "project": "Acme", "repo": "app", "repoSlug": "acme/app-old", "repoSlugNow": "acme/app", "path": "/r/app-fix",
                "callsign": "fix", "origin": "claude-app", "branch": "fix", "detached": "abc1234", "bay": "review", "glyph": "unread", "parked": true,
                "hidden": true, "headline": "PR #7 is open", "detail": "2 checks", "sessions": [],
                "pr": {
                    "number": 7, "title": "Fix it", "url": "https://github.com/acme/app/pull/7", "state": "open",
                    "checks": { "passed": 1, "failed": 2, "pending": 3, "skipped": 4, "failing": ["lint"] }, "merge": "blocked",
                    "updatedAt": 1, "mergedAt": 2, "closedAt": 3
                },
                "git": {
                    "upstream": "origin/fix", "ahead": 1, "behind": 2, "dirty": 3, "lastCommit": "Fix it", "lastCommitAt": 4, "added": 5, "removed": 6,
                    "base": "origin/main", "baseAhead": 7, "baseBehind": 8, "resetAt": 9
                },
                "lastActivity": 11, "looksFinished": true,
                "targets": [{ "id": "l|terminal", "icon": "terminal", "label": "Terminal", "detail": "fix", "kbd": ["⌘", "T"], "disabled": false, "group": "lane" }],
                "defaultTarget": "l|terminal",
                "device": { "name": "Mini", "short": "ab12cd34ef", "color": "teal", "online": true, "lastSeen": 12 },
                "preview": {
                    "url": "http://localhost:5173", "set": true, "port": 5173,
                    "server": { "pid": 13, "port": 5173, "name": "node", "title": "App", "startedAt": 14, "session": "claude:claude:abc" },
                    "chromeProfile": "Work", "chromeProfileSet": true
                },
                "reuse": "landed", "looksReusable": true
            }"#,
        )
        .unwrap();
        let l: Lane = serde_json::from_value(sent.clone()).unwrap();
        assert_eq!(serde_json::to_value(&l).unwrap(), sent);
        assert_eq!((l.origin, l.bay, l.glyph, l.reuse), (Origin::ClaudeApp, Bay::Review, Status::Unread, Some(Reuse::Landed)));

        // An older build's lane says nothing of looking finished; a lane with nothing more to
        // say is written with it.
        let old = r#"{"id":"/r/app","project":"Acme","repo":"app","repoSlug":null,"path":"/r/app","callsign":"","origin":"other","branch":null,"detached":null,"bay":"idle","glyph":"idle","parked":false,"hidden":false,"headline":"","detail":null,"sessions":[],"pr":null,"git":null,"lastActivity":0,"targets":[],"defaultTarget":null}"#;
        let now = old.replace(r#""lastActivity":0,"#, r#""lastActivity":0,"looksFinished":false,"#);
        let read: Lane = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), now);
        assert_eq!(serde_json::to_string(&Lane::new("/r/app", "Acme", "app")).unwrap(), now);
    }
}
