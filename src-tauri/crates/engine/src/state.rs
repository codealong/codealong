//! What you've seen, pinned and snoozed. A finished turn is "Your turn" until you open the
//! session from Codealong or mark it seen, and one you marked unread is Your turn again until
//! you see it or prompt it (`board::apply_unread`). Pinned sessions stay at the top of the Sessions view,
//! and grouped, pinned worktrees or repos after them, each in your order. A snoozed session
//! stays off the floating bar's Needs you and Your turn until its time (`board::apply_snooze`),
//! and a PR whose review you snoozed stays out of Review requested, the bar's reviews and the
//! mark until its time (`board::apply_review_snoozes`). A quiet session's turns don't wait on you
//! until you make it heard again: it waits on you only when it needs you (`board::apply_quiet`).
//! A Loud one, its opposite, goes ahead each time it does (`board::apply_raise`).
//! A session moved to the top of what waits on you is first in every queue until you take it up
//! (`board::apply_raise`), and a turn a session's own agent marked seen is idle rather than Your
//! turn (`board::apply_agent_seen`). A session that needs you, set aside while its side
//! conversation answers, waits on that first (`board::apply_aside`). One you picked another place
//! to run for while it was busy moves there once it's free (`Session::moving_to`, placemove.rs).
//! Stored in `state.json` next to the config.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::config::support_dir;
use crate::model::{AgentSeen, DoneAfter, DoneAfterKept, PageWent, Raised, RaisedAs};
use crate::store;
use crate::util::{now_ms, DAY_MS};

/// How long a mark is kept once its time has passed: a turn you saw, a snooze, a session marked
/// unread or moved to the top (`SeenState::save_to`).
const KEEP_MS: i64 = 30 * DAY_MS;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SeenState {
    /// Turns that ended before Codealong first ran count as seen.
    #[serde(default)]
    pub first_run: i64,
    /// The setup wizard was finished or skipped (setup.rs): until then the main window shows it.
    /// A file from before the wizard has none, and was set up without it.
    #[serde(default = "set_up_before")]
    pub setup_done: bool,
    /// Session key → when you last saw it, for a month (`KEEP_MS`).
    #[serde(default)]
    pub seen: HashMap<String, i64>,
    /// When the marks let go were from: a turn that ended before then counts as seen, as one
    /// before the first run does. A session can outlast its mark on the board (its process still
    /// runs, or it's pinned), and would otherwise be Your turn again the day its mark went. A
    /// file without it was saved by a build that let marks go without saying.
    #[serde(default)]
    pub forgotten_before: i64,
    /// Pinned session keys, in the order you put them.
    #[serde(default)]
    pub pinned: Vec<String>,
    /// Pinned worktrees by lane id (the worktree's path), in the order you put them.
    #[serde(default)]
    pub pinned_worktrees: Vec<String>,
    /// Pinned PRs by key (`owner/name#number`), in the order you put them.
    #[serde(default)]
    pub pinned_prs: Vec<String>,
    /// Sessions archived from Codealong, and when.
    #[serde(default)]
    pub archived: Vec<ArchivedSession>,
    /// Account folders Codealong has read (every one config.toml has listed) or been told to
    /// leave, as `detect::folder_key` writes them. Only others are suggested as new.
    #[serde(default)]
    pub known_accounts: Vec<String>,
    /// Sessions snoozed from Codealong, the latest snooze of each.
    #[serde(default)]
    pub snoozed: Vec<Snooze>,
    /// Reviews asked of you that you snoozed from Codealong, by PR key (`owner/name#number`), the
    /// latest snooze of each.
    #[serde(default)]
    pub review_snoozes: Vec<Snooze>,
    /// What has sessions ahead of the rest of what waits on you, the latest of each kind for a
    /// session (`RaisedAs`): a move to the top, by you or an agent, and a page, until a prompt or
    /// a seen takes the session up; that its work is urgent, until that ends; and that you made it
    /// Loud, until you take that off.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raised: Vec<Raise>,
    /// Sessions to move to another place once their turn ends and nothing waits on you
    /// (placemove.rs), by key: the latest place picked for each.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub moving: HashMap<String, Moving>,
    /// Sessions armed to be marked done once their current turn finishes without follow-up work
    /// (agentdone.rs), by key: persisted so restarts mid-turn don't forget them.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub done_after: HashMap<String, DoneAfterEntry>,
    /// Sessions whose `done_after` stayed open for follow-up work: why each wasn't marked done,
    /// kept until you see it, prompt it, arm `done_after` again, or archive it.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub done_after_kept: HashMap<String, DoneAfterKept>,
    /// Sessions you marked unread, and when: the latest mark of each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<UnreadMark>,
    /// Sessions whose own agent marked a turn seen (`codealong session seen me`): the latest mark
    /// of each, which a prompt sent after it makes void.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_seen: Vec<AgentSeenMark>,
    /// Sessions that need you set aside until their side conversation answers, and when: the
    /// latest of each, forgotten once it no longer holds (`board::apply_aside`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub aside: Vec<AsideMark>,
    /// Sessions you quieted, by key, in the order you quieted them. One stays quiet until you make
    /// it heard again, whatever it does meanwhile: answering it, or archiving it, doesn't end it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quiet: Vec<String>,
    /// Helpers you made sessions of your own (Make it my own), by key: no longer helpers
    /// (`Session::helper`), for good.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub own: Vec<String>,
    /// Existing sessions your user explicitly put under a bot as its helpers (`session_key` →
    /// `bot_id`), keyed by bot id so they follow the bot across session rotations and work even
    /// before the bot starts its first session.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bot_helpers: std::collections::BTreeMap<String, String>,
    /// Automatic PR reviews you sent a message to from Codealong after their last round, or asked
    /// about on the side, by key: still listed on the PR, but what they say now is for you
    /// (`Helper::yours`) and `reviewdone` leaves them open until their next round (actions.rs
    /// `note_talking`, autoreview.rs `hand`). Helpers of a session or bot keep their owner when
    /// you reply to them; ownership changes only explicitly (Make it my own / Put under bot).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub talking: Vec<String>,
    /// Labels you put on sessions, the sessions in the order they were first labelled. Each holds
    /// the ids of todo labels (todos.json); one deleted from the labels stays, so undoing the
    /// delete brings it back, and shows on none (`board::apply_labels`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<SessionLabels>,
    /// Existing `[queue] order` from before `"merges"` became its own kind has had `"merges"`
    /// placed after `"reviews"`, so turning it off later isn't undone (`config::migrate_queue_merges`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub queue_merges_split: bool,
    /// Monotonic counter for durable `ArchiveIntent::op_id`, ensuring every archive/unarchive
    /// request has a unique durable generation across workers and restarts.
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub next_archive_op: u64,
    /// Durable per-session intended native-harness archive/unarchive operations awaiting harness
    /// confirmation. Workers apply and acknowledge ONLY their exact `op_id`; cleared once settled
    /// or superseded by a newer request or explicit user action.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub archive_ops: std::collections::BTreeMap<String, ArchiveIntent>,
    /// Legacy pre-unified `pending_unarchive` set read for seamless migration into `archive_ops`.
    #[serde(default, skip_serializing)]
    pub(crate) pending_unarchive: std::collections::BTreeSet<String>,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

/// One durable intended native-harness archive/unarchive operation for a session key.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveIntent {
    /// Strictly monotonic operation ID from `SeenState::next_archive_op`.
    pub op_id: u64,
    /// Desired native-harness archive state (`true` = archive, `false` = unarchive).
    pub archived: bool,
    /// Handover move leg ID when requested by a handover retirement.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leg_id: Option<u64>,
    /// True once `archive_in_harness(key, true)` succeeded (`Ok(None)`) but post-check could not
    /// confirm retirement yet (e.g. unreadable `origins.json`), so recovery knows the harness is
    /// already archived and must unarchive if the leg turns out superseded/revisited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub native_archived: bool,
}

/// The labels on a session, in the order you put them.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionLabels {
    pub key: String,
    pub labels: Vec<String>,
}

fn set_up_before() -> bool {
    true
}

/// A session marked unread from Codealong.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnreadMark {
    pub key: String,
    pub at: i64,
}

/// A session that needs you, set aside from Codealong while its side conversation answers
/// (`board::apply_aside`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AsideMark {
    pub key: String,
    pub at: i64,
}

/// A turn a session's own agent marked seen (`board::apply_agent_seen`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AgentSeenMark {
    pub key: String,
    pub seen: AgentSeen,
}

/// Where a session moves once it's free, and when you asked (placemove.rs).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Moving {
    pub place: crate::start::Place,
    pub at: i64,
}

fn default_true() -> bool {
    true
}

fn is_zero_i64(v: &i64) -> bool {
    *v == 0
}

/// Persisted state for a session armed to be marked done once its current turn finishes without
/// follow-up work (agentdone.rs).
#[derive(Debug, Default, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DoneAfterEntry {
    /// When it was armed (ms since epoch).
    pub at: i64,
    /// Mark seen and Done (true) vs close its terminal only and leave its reply in Your turn
    /// (`codealong session done me --keep-unread`).
    #[serde(default = "default_true")]
    pub archive: bool,
    /// Armed by the user from Codealong (true) vs by the session's own agent via the command.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_user: bool,
    /// Armed as part of sending a prompt (`Send` / `Resume` with `done_after: true`), so we wait
    /// for that prompt's turn to run rather than dropping when the prompt lands or firing on an
    /// earlier turn.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub for_sent: bool,
    /// The session's `last_prompt_at` at the moment it was armed (`0` when none).
    #[serde(default, skip_serializing_if = "is_zero_i64")]
    pub prompt_at: i64,
    /// Once `for_sent` sees the sent prompt land (`last_prompt_at > prompt_at`), latches that
    /// timestamp so a *later* prompt typed in a terminal counts as moved-on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_prompt_at: Option<i64>,
    /// True while the engine observes the armed session waiting at a mid-turn prompt (tool
    /// approval, `AskUserQuestion`, plan, Codex `asked_aside`) so answering it advances
    /// `resumed_at` instead of looking like a post-turn external message.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub at_prompt: bool,
    /// Floor advanced when the user answers a mid-turn prompt the armed session was waiting on,
    /// so `turn_ended` from before the answer (Codex `asked_aside`) doesn't fire or disarm it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resumed_at: Option<i64>,
}

impl DoneAfterEntry {
    pub fn wire(&self) -> DoneAfter {
        DoneAfter { at: self.at, archive: self.archive, by_user: self.by_user }
    }
}

/// A session ahead of the rest of what waits on you: moved to the top, having paged you, on urgent
/// work, or Loud (`board::apply_raise`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Raise {
    pub key: String,
    pub raised: Raised,
    /// When you took back what an agent had done: moved it back to its place, kept so the agent
    /// doesn't move it up again before it moves on (`board::raise_refused`), or cleared that it's
    /// urgent, kept so its agent doesn't say so again at once (`board::urgent_refused`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lowered: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Snooze {
    pub key: String,
    /// When it was snoozed: a prompt sent to the session after this ends the snooze.
    pub at: i64,
    /// When it comes back.
    pub until: i64,
    /// Until its account has room again: it comes back sooner than `until` once the usage limit
    /// that stopped it is over (`board::room_back`), `until` being the latest.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub room: bool,
    /// Event that wakes this snooze early before `until` (`SnoozeWake`). Kept alongside `room` so
    /// older state.json files with only `room: true` read cleanly via `wake_on`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<crate::model::SnoozeWake>,
}

impl Snooze {
    /// What wakes this snooze early before `until`, whether kept in `wake` or the legacy `room`.
    pub fn wake_on(&self) -> Option<crate::model::SnoozeWake> {
        self.wake.or(self.room.then_some(crate::model::SnoozeWake::Room))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ArchivedSession {
    pub key: String,
    pub at: i64,
    /// Archived in Codealong only, where its harness has an archive of its own that wouldn't take
    /// it just then (`Adapter::archive`): its reader goes by Codealong's for it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_here: bool,
    /// Archived by Mark as done, which keeps what was made for it a while: it's Done until that's
    /// gone, then Archived (board/done.rs). Archive, and a session's own archiving (a move, a
    /// helper's), keeps nothing.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
    /// Marked done by the session that started it, not by you (`DoneKept::by_starter`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_starter: bool,
}

/// Saved ownership marks for a session before `SeenState::attach_bot`, so a failed wake/handoff
/// write can roll back atomically (`SeenState::restore_bot_attach`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BotAttachPrev {
    pub bot: Option<String>,
    pub own: bool,
    pub talking: bool,
}

impl SeenState {
    /// The state of a first run: nothing seen, pinned, archived or snoozed, and turns that
    /// ended before now count as seen.
    pub fn fresh() -> SeenState {
        SeenState { first_run: now_ms(), ..SeenState::default() }
    }

    /// state.json, or a first run's state when there's no file yet. A file that's there but
    /// doesn't parse is an error, told apart from a first run so that whoever holds the state
    /// knows not to save over it: the pins, archives and snoozes in it are still yours, and an
    /// older build may just not know a newer one's shape.
    pub fn load() -> Result<SeenState> {
        Self::load_from(&path())
    }

    pub(crate) fn load_from(path: &Path) -> Result<SeenState> {
        let Some(mut state) = store::read::<SeenState>(path, "what you've seen, pinned and snoozed")? else { return Ok(Self::fresh()) };
        // A file without a first run keeps the rest of what it says.
        if state.first_run <= 0 {
            state.first_run = now_ms();
        }
        // One from a build that let marks go without saying when from may have let go of any
        // older than a month.
        if state.forgotten_before <= 0 {
            state.forgotten_before = now_ms() - KEEP_MS;
        }
        let max_op = state.archive_ops.values().map(|o| o.op_id).max().unwrap_or(0);
        if state.next_archive_op < max_op {
            state.next_archive_op = max_op;
        }
        // Migrate any legacy `pending_unarchive` entries into durable `archive_ops`.
        let legacy: Vec<String> = std::mem::take(&mut state.pending_unarchive).into_iter().collect();
        for key in legacy {
            state.archive_ops.entry(key).or_insert_with(|| {
                state.next_archive_op = state.next_archive_op.saturating_add(1).max(1);
                ArchiveIntent { op_id: state.next_archive_op, archived: false, leg_id: None, native_archived: false }
            });
        }
        Ok(state)
    }

    pub fn save(&mut self) -> Result<()> {
        self.save_to(&path())
    }

    pub(crate) fn save_to(&mut self, path: &Path) -> Result<()> {
        let cutoff = now_ms() - KEEP_MS;
        self.seen.retain(|_, at| *at >= cutoff);
        self.forgotten_before = self.forgotten_before.max(cutoff);
        self.snoozed.retain(|z| z.until >= cutoff);
        self.review_snoozes.retain(|z| z.until >= cutoff);
        self.unread.retain(|u| u.at >= cutoff);
        self.agent_seen.retain(|m| m.seen.at >= cutoff);
        self.aside.retain(|m| m.at >= cutoff);
        // Loud is for as long as you leave it so.
        self.raised.retain(|r| r.raised.kind == RaisedAs::Loud || r.lowered.unwrap_or(r.raised.at) >= cutoff);
        self.moving.retain(|_, m| m.at >= cutoff);
        self.done_after.retain(|_, d| d.at >= cutoff);
        self.done_after_kept.retain(|_, k| k.at >= cutoff);
        // Through a temporary file: Settings reads this while the engine writes it.
        store::save(path, self)
    }

    /// When the session was last seen, never earlier than the first run or the marks let go.
    pub fn seen_at(&self, key: &str) -> i64 {
        self.seen.get(key).copied().unwrap_or(0).max(self.first_run).max(self.forgotten_before)
    }

    pub fn mark(&mut self, key: &str, at: i64) {
        self.seen.insert(key.to_string(), at);
        self.done_after_kept.remove(key);
    }

    /// Snoozes a session until `until`, in place of any snooze it had.
    #[cfg(test)]
    pub fn snooze(&mut self, key: &str, at: i64, until: i64) {
        self.snooze_with_wake(key, at, until, None);
    }

    /// Snoozes a session until `until`, waking early if `wake` occurs.
    pub fn snooze_with_wake(&mut self, key: &str, at: i64, until: i64, wake: Option<crate::model::SnoozeWake>) {
        snooze_in(&mut self.snoozed, key, at, until, wake);
    }

    /// Ends a session's snooze now, as if its time had come: it comes back to the bar.
    pub fn wake(&mut self, key: &str, now: i64) {
        wake_in(&mut self.snoozed, key, now);
    }

    /// Takes a session's snooze away, where a turn of its own called it back
    /// (`board::snooze_called_back`): unlike a wake, it doesn't bring the session back again once
    /// you've answered it, nor a quiet one's next report.
    pub fn forget_snooze(&mut self, key: &str) {
        self.snoozed.retain(|z| z.key != key);
    }

    pub fn snooze_of(&self, key: &str) -> Option<&Snooze> {
        self.snoozed.iter().find(|z| z.key == key)
    }

    /// Puts a session ahead: moved to the top, having paged you, on urgent work or Loud, in place
    /// of what it had of that kind.
    pub fn raise(&mut self, key: &str, raised: Raised) {
        self.raised.retain(|r| r.key != key || r.raised.kind != raised.kind);
        self.raised.push(Raise { key: key.to_string(), raised, lowered: None });
    }

    /// Moves a session back to its place: you (`yours`) from a move to the top and a page alike, and
    /// an agent from its move alone, a page being yours to take up. What an agent did that you take
    /// back is kept as taken back now, for `board::raise_refused`. That its work is urgent stands
    /// (`clear_urgent`), as does Loud (`clear_loud`). True when it had been moved.
    pub fn lower(&mut self, key: &str, now: i64, yours: bool) -> bool {
        self.take_back(key, now, yours, |kind| kind == RaisedAs::Move || (yours && kind == RaisedAs::Paged))
    }

    /// Ends that a session's work is urgent. That you cleared it (`yours`), whoever had said so, is
    /// kept, for `board::urgent_refused`. True when it was urgent.
    pub fn clear_urgent(&mut self, key: &str, now: i64, yours: bool) -> bool {
        self.take_back(key, now, yours, |kind| kind == RaisedAs::Urgent)
    }

    /// Takes Loud off a session. True when it was.
    pub fn clear_loud(&mut self, key: &str) -> bool {
        self.take_back(key, 0, false, |kind| kind == RaisedAs::Loud)
    }

    /// Takes back what `by` put a session ahead for, as whose it is says. True when it stood.
    pub fn unraise(&mut self, key: &str, by: &Raised, now: i64) -> bool {
        match by.kind {
            RaisedAs::Urgent => self.clear_urgent(key, now, !by.agent),
            RaisedAs::Loud => self.clear_loud(key),
            RaisedAs::Move | RaisedAs::Paged => self.lower(key, now, !by.agent),
        }
    }

    fn take_back(&mut self, key: &str, now: i64, yours: bool, of: impl Fn(RaisedAs) -> bool) -> bool {
        let stands = |r: &Raise| r.key == key && r.lowered.is_none() && of(r.raised.kind);
        let any = self.raised.iter().any(stands);
        self.raised.retain(|r| !stands(r) || (yours && (r.raised.agent || r.raised.kind == RaisedAs::Urgent)));
        self.raised.iter_mut().filter(|r| stands(r)).for_each(|r| r.lowered = Some(now));
        any
    }

    /// Takes a session up: its move to the top and its page, if it has them, are spent
    /// (`board::seen_takes_up`). One you moved back to its place stays, for
    /// `board::raise_refused`, and so does what lasts (`RaisedAs::lasts`).
    pub fn take_up(&mut self, key: &str) {
        self.raised.retain(|r| r.key != key || r.lowered.is_some() || r.raised.kind.lasts());
    }

    /// Notes how the page a session sent at `at` went, or with none takes it away, as one that was
    /// called off or that you answered. Not a later page's, nor one taken up meanwhile.
    pub fn page_went(&mut self, key: &str, at: i64, went: Option<PageWent>) {
        let it = |r: &Raise| r.key == key && r.raised.kind == RaisedAs::Paged && r.raised.at == at;
        match went {
            Some(_) => self.raised.iter_mut().filter(|r| it(r)).for_each(|r| r.raised.went = went),
            None => self.raised.retain(|r| !it(r)),
        }
    }

    /// What a session has of each kind (`Raise`), in no order.
    pub fn raises_of(&self, key: &str) -> Vec<&Raise> {
        self.raised.iter().filter(|r| r.key == key).collect()
    }

    /// Moves a session to `place` once it's free, in place of any move it waited to make; with
    /// none, it stays where it runs. True when that changed what it waits to do.
    pub fn move_when_free(&mut self, key: &str, place: Option<crate::start::Place>, at: i64) -> bool {
        match place {
            Some(place) if self.moving.get(key).is_some_and(|m| m.place == place) => false,
            Some(place) => {
                self.moving.insert(key.to_string(), Moving { place, at });
                true
            }
            None => self.moving.remove(key).is_some(),
        }
    }

    pub fn moving_of(&self, key: &str) -> Option<&Moving> {
        self.moving.get(key)
    }

    /// Arms or disarms marking `key` done once its current turn finishes without follow-up work
    /// (agentdone.rs). Arming also clears any earlier bounce-back note. True when anything changed.
    pub fn set_done_after(&mut self, key: &str, entry: Option<DoneAfterEntry>) -> bool {
        let mut changed = false;
        match entry {
            Some(entry) => {
                if self.done_after.get(key) != Some(&entry) {
                    self.done_after.insert(key.to_string(), entry);
                    changed = true;
                }
                changed |= self.done_after_kept.remove(key).is_some();
            }
            None => {
                changed |= self.done_after.remove(key).is_some();
            }
        }
        changed
    }

    /// Latches `sent_prompt_at` on a `for_sent` entry once the sent prompt lands in the harness
    /// record (`last_prompt_at > prompt_at`). True when latched.
    pub fn latch_done_after_prompt(&mut self, key: &str, prompt_at: i64) -> bool {
        let Some(entry) = self.done_after.get_mut(key) else { return false };
        if entry.for_sent && entry.sent_prompt_at.is_none() && prompt_at > entry.prompt_at {
            entry.sent_prompt_at = Some(prompt_at);
            return true;
        }
        false
    }

    /// Tracks transitions into and out of mid-turn prompts (`Session::waits_at_a_prompt`) so
    /// answering a prompt (including Codex `asked_aside` where `input_at` advances without moving
    /// `last_prompt_at`) keeps the session armed for its resumed turn. True when changed.
    pub fn note_done_after_prompt_wait(&mut self, key: &str, waits: bool, resumed_at: i64) -> bool {
        let Some(entry) = self.done_after.get_mut(key) else { return false };
        if waits {
            if !entry.at_prompt {
                entry.at_prompt = true;
                return true;
            }
            return false;
        }
        if entry.at_prompt {
            entry.at_prompt = false;
            if resumed_at > entry.resumed_at.unwrap_or(0) {
                entry.resumed_at = Some(resumed_at);
            }
            return true;
        }
        false
    }

    /// Disarms `done_after` on `key` and optionally records why it stayed open for follow-up.
    /// True when anything changed.
    pub fn set_done_after_kept(&mut self, key: &str, kept: Option<DoneAfterKept>) -> bool {
        let mut changed = self.done_after.remove(key).is_some();
        match kept {
            Some(k) => {
                if self.done_after_kept.get(key) != Some(&k) {
                    self.done_after_kept.insert(key.to_string(), k);
                    changed = true;
                }
            }
            None => {
                changed |= self.done_after_kept.remove(key).is_some();
            }
        }
        changed
    }

    pub fn done_after_of(&self, key: &str) -> Option<&DoneAfterEntry> {
        self.done_after.get(key)
    }

    pub fn done_after_kept_of(&self, key: &str) -> Option<&DoneAfterKept> {
        self.done_after_kept.get(key)
    }

    /// Marks a session unread at `at`, in place of any mark it had: it's Your turn again until
    /// it's seen or prompted after that.
    pub fn mark_unread(&mut self, key: &str, at: i64) {
        self.unread.retain(|u| u.key != key);
        self.unread.push(UnreadMark { key: key.to_string(), at });
    }

    pub fn unread_of(&self, key: &str) -> Option<&UnreadMark> {
        self.unread.iter().find(|u| u.key == key)
    }

    /// Notes that a session's own agent marked the turn it's taking seen, in place of any mark it
    /// had.
    pub fn mark_agent_seen(&mut self, key: &str, seen: AgentSeen) {
        self.agent_seen.retain(|m| m.key != key);
        self.agent_seen.push(AgentSeenMark { key: key.to_string(), seen });
    }

    pub fn agent_seen_of(&self, key: &str) -> Option<&AgentSeen> {
        self.agent_seen.iter().find(|m| m.key == key).map(|m| &m.seen)
    }

    /// Forgets a session's mark of seen from its agent, once its session has moved on from it.
    pub fn forget_agent_seen(&mut self, key: &str) {
        self.agent_seen.retain(|m| m.key != key);
    }

    /// Sets a session aside until its side conversation answers, in place of any time it was set
    /// aside before.
    pub fn set_aside(&mut self, key: &str, at: i64) {
        self.aside.retain(|m| m.key != key);
        self.aside.push(AsideMark { key: key.to_string(), at });
    }

    /// When a session was set aside for its side conversation, while that's still noted.
    pub fn aside_of(&self, key: &str) -> Option<i64> {
        self.aside.iter().find(|m| m.key == key).map(|m| m.at)
    }

    /// Forgets that a session was set aside, once that no longer holds (`board::apply_aside`).
    pub fn forget_aside(&mut self, key: &str) {
        self.aside.retain(|m| m.key != key);
    }

    /// Quiets a session, or makes it heard again. True when that changed anything.
    pub fn set_quiet(&mut self, key: &str, quiet: bool) -> bool {
        let was = self.is_quiet(key);
        if quiet && !was {
            self.quiet.push(key.to_string());
        } else if !quiet && was {
            self.quiet.retain(|k| k != key);
        }
        was != quiet
    }

    pub fn is_quiet(&self, key: &str) -> bool {
        self.quiet.iter().any(|k| k == key)
    }

    /// Makes a helper a session of your own, detaching it from any bot it was put under. True when
    /// anything changed.
    pub fn make_own(&mut self, key: &str) -> bool {
        let detached = self.bot_helpers.remove(key).is_some();
        if self.is_own(key) {
            return detached;
        }
        self.own.push(key.to_string());
        true
    }

    pub fn is_own(&self, key: &str) -> bool {
        self.own.iter().any(|k| k == key)
    }

    /// Snapshot of a session's ownership marks before `attach_bot`, so a failed wake/handoff write
    /// can roll back ownership and messaging trust atomically.
    pub fn bot_attach_prev(&self, key: &str) -> BotAttachPrev {
        BotAttachPrev {
            bot: self.bot_helpers.get(key).cloned(),
            own: self.is_own(key),
            talking: self.is_talking(key),
        }
    }

    /// Restores a session's ownership marks saved by `bot_attach_prev` before a failed attach.
    /// True when anything changed.
    pub fn restore_bot_attach(&mut self, key: &str, prev: &BotAttachPrev) -> bool {
        let mut changed = false;
        match &prev.bot {
            Some(bot_id) => {
                if self.bot_helpers.get(key) != Some(bot_id) {
                    self.bot_helpers.insert(key.to_string(), bot_id.clone());
                    changed = true;
                }
            }
            None => changed |= self.bot_helpers.remove(key).is_some(),
        }
        let was_own = self.is_own(key);
        if prev.own && !was_own {
            self.own.push(key.to_string());
            changed = true;
        } else if !prev.own && was_own {
            self.own.retain(|k| k != key);
            changed = true;
        }
        changed |= self.set_talking(key, prev.talking);
        changed
    }

    /// Puts session `key` under bot `bot_id` as its helper, clearing any Make-it-my-own or talking
    /// mark on it. True when anything changed.
    pub fn attach_bot(&mut self, key: &str, bot_id: &str) -> bool {
        let mut changed = false;
        let own_before = self.own.len();
        self.own.retain(|k| k != key);
        changed |= self.own.len() != own_before;
        changed |= self.set_talking(key, false);
        if self.bot_helpers.get(key).map(String::as_str) != Some(bot_id) {
            self.bot_helpers.insert(key.to_string(), bot_id.to_string());
            changed = true;
        }
        changed
    }

    /// The bot id session `key` was explicitly put under, if any.
    pub fn bot_helper(&self, key: &str) -> Option<&str> {
        self.bot_helpers.get(key).map(String::as_str)
    }

    /// Every session key explicitly put under bot `bot_id`.
    pub fn attached_to_bot(&self, bot_id: &str) -> Vec<String> {
        self.bot_helpers.iter().filter(|(_, b)| b.as_str() == bot_id).map(|(k, _)| k.clone()).collect()
    }

    /// Drops bot attachments whose bot no longer exists, releasing those sessions to the user
    /// (`own`, so one that originally started as another session's helper doesn't snap back to its
    /// former parent or restore messaging trust with it).
    pub fn prune_bot_helpers(&mut self, live_bots: &std::collections::HashSet<&str>) -> bool {
        let removed: Vec<String> = self
            .bot_helpers
            .iter()
            .filter(|(_, b)| !live_bots.contains(b.as_str()))
            .map(|(k, _)| k.clone())
            .collect();
        if removed.is_empty() {
            return false;
        }
        for key in removed {
            self.make_own(&key);
        }
        true
    }

    /// Notes that you're talking to a helper, or that an agent took it back. True when that
    /// changed it.
    pub fn set_talking(&mut self, key: &str, on: bool) -> bool {
        let was = self.is_talking(key);
        if on && !was {
            self.talking.push(key.to_string());
        } else if !on && was {
            self.talking.retain(|k| k != key);
        }
        was != on
    }

    pub fn is_talking(&self, key: &str) -> bool {
        self.talking.iter().any(|k| k == key)
    }

    /// Puts labels on a session, after the ones it has, and takes others off, by id. True when
    /// that changed its labels.
    pub fn label(&mut self, key: &str, add: &[String], remove: &[String]) -> bool {
        let before = self.labels_of(key).to_vec();
        let mut now: Vec<String> = before.iter().filter(|l| !remove.contains(l)).cloned().collect();
        for l in add {
            if !now.contains(l) && !remove.contains(l) {
                now.push(l.clone());
            }
        }
        if now == before {
            return false;
        }
        if now.is_empty() {
            self.labels.retain(|e| e.key != key);
        } else if let Some(e) = self.labels.iter_mut().find(|e| e.key == key) {
            e.labels = now;
        } else {
            self.labels.push(SessionLabels { key: key.to_string(), labels: now });
        }
        true
    }

    pub fn labels_of(&self, key: &str) -> &[String] {
        self.labels.iter().find(|e| e.key == key).map_or(&[], |e| e.labels.as_slice())
    }

    /// Snoozes your review of a PR until `until`, in place of any snooze it had.
    #[cfg(test)]
    pub fn snooze_review(&mut self, key: &str, at: i64, until: i64) {
        self.snooze_review_with_wake(key, at, until, None);
    }

    /// Snoozes a PR review or merge wait until `until`, waking early if `wake` occurs.
    pub fn snooze_review_with_wake(&mut self, key: &str, at: i64, until: i64, wake: Option<crate::model::SnoozeWake>) {
        snooze_in(&mut self.review_snoozes, key, at, until, wake);
    }

    /// Ends a review's snooze now: the PR waits on your review again.
    pub fn wake_review(&mut self, key: &str, now: i64) {
        wake_in(&mut self.review_snoozes, key, now);
    }

    /// Replaces the pinned list, keeping the first of any repeats.
    pub fn set_pinned(&mut self, keys: Vec<String>) {
        self.pinned = unique(keys);
    }

    /// Pins a session at the top of the pinned ones, as the Sessions view's Pin does, or unpins
    /// it. True when that changed anything.
    pub fn pin(&mut self, key: &str, pinned: bool) -> bool {
        let was = self.pinned.iter().any(|k| k == key);
        if pinned && !was {
            self.pinned.insert(0, key.to_string());
        } else if !pinned && was {
            self.pinned.retain(|k| k != key);
        }
        was != pinned
    }

    /// Replaces the pinned worktrees, keeping the first of any repeats.
    pub fn set_pinned_worktrees(&mut self, ids: Vec<String>) {
        self.pinned_worktrees = unique(ids);
    }

    /// Replaces the pinned PRs, keeping the first of any repeats.
    pub fn set_pinned_prs(&mut self, keys: Vec<String>) {
        self.pinned_prs = unique(keys);
    }

    /// Records an archive (or its undoing) made from Codealong, and whether its harness kept it
    /// (`ArchivedSession::only_here`).
    pub fn set_archived(&mut self, key: &str, archived: bool, at: i64, only_here: bool) {
        self.archived.retain(|a| a.key != key);
        if archived {
            self.archived.push(ArchivedSession { key: key.to_string(), at, only_here, done: false, by_starter: false });
            self.pinned.retain(|k| k != key);
            // A move it waited to make goes with it: taken out of the archive, it stays put.
            self.moving.remove(key);
            self.done_after.remove(key);
            self.done_after_kept.remove(key);
        }
    }

    /// Marks sessions archived as done (`ArchivedSession::done`): Mark as done archives first, then
    /// this, once what's kept of it is noted. One not archived from Codealong is left as it is.
    /// `by_starter` when the session that started them did it, not you. True when anything changed.
    pub fn mark_done(&mut self, keys: &[String], by_starter: bool) -> bool {
        let mut changed = false;
        for a in self.archived.iter_mut().filter(|a| !a.done && keys.contains(&a.key)) {
            a.done = true;
            a.by_starter = by_starter;
            changed = true;
        }
        changed
    }

    /// The archive of `key` from Codealong, if it was marked done: when.
    pub fn done_at(&self, key: &str) -> Option<i64> {
        self.archived.iter().find(|a| a.key == key && a.done).map(|a| a.at)
    }

    /// Whether the session that started `key` marked it done, not you.
    pub fn done_by_starter(&self, key: &str) -> bool {
        self.archived.iter().find(|a| a.key == key && a.done).is_some_and(|a| a.by_starter)
    }

    fn alloc_archive_op(&mut self) -> u64 {
        self.next_archive_op = self.next_archive_op.saturating_add(1).max(1);
        self.next_archive_op
    }

    /// Ensures `key` has a durable `ArchiveIntent` for `(archived, leg_id)`, reusing an identical
    /// already-queued intent (preserving its `op_id` and `native_archived` bit) or allocating a
    /// fresh monotonic `op_id` when replacing or creating one. Returns `(intent, changed)`.
    pub fn queue_archive_op(&mut self, key: &str, archived: bool, leg_id: Option<u64>) -> (ArchiveIntent, bool) {
        if let Some(cur) = self.archive_ops.get(key) {
            if cur.archived == archived && cur.leg_id == leg_id {
                return (cur.clone(), false);
            }
        }
        let op_id = self.alloc_archive_op();
        let intent = ArchiveIntent { op_id, archived, leg_id, native_archived: false };
        self.archive_ops.insert(key.to_string(), intent.clone());
        (intent, true)
    }

    /// Supersedes any outstanding archive/unarchive intent for `key` (used on explicit user
    /// archive/unarchive completion). Advances `next_archive_op` so no prior `op_id` can ever match.
    pub fn supersede_archive_op(&mut self, key: &str) -> bool {
        let removed = self.archive_ops.remove(key).is_some();
        if removed {
            let _ = self.alloc_archive_op();
        }
        removed
    }

    /// Reconciles `key`'s durable archive state when `key` genuinely becomes the new active chain
    /// head (`B -> A`): clears any local `seen.archived` marker, flips a `native_archived` archive
    /// intent into a durable unarchive intent (`archived: false`), or removes a not-yet-archived
    /// archive intent so any queued worker aborts and any mid-flight worker compensates.
    pub fn on_session_reactivated(&mut self, key: &str) -> bool {
        let had_archived = self.archived.iter().any(|a| a.key == key);
        self.archived.retain(|a| a.key != key);
        let op_changed = match self.archive_ops.get(key) {
            Some(cur) if cur.archived && cur.native_archived => {
                let op_id = self.alloc_archive_op();
                self.archive_ops.insert(key.to_string(), ArchiveIntent { op_id, archived: false, leg_id: None, native_archived: false });
                true
            }
            Some(cur) if cur.archived => {
                self.archive_ops.remove(key);
                let _ = self.alloc_archive_op();
                true
            }
            _ => false,
        };
        had_archived || op_changed
    }

    /// Records that native `archive_in_harness(key, true)` already succeeded (`Ok(None)`) for
    /// exact `op_id` even though post-check `origins.json` was unreadable, so recovery can
    /// reconcile (and compensate with unarchive if superseded) once `origins.json` recovers.
    pub fn mark_archive_op_native_archived(&mut self, key: &str, op_id: u64) -> bool {
        if let Some(cur) = self.archive_ops.get_mut(key) {
            if cur.op_id == op_id && cur.archived && !cur.native_archived {
                cur.native_archived = true;
                return true;
            }
        }
        false
    }

    /// Clears `key`'s `ArchiveIntent` ONLY if it still matches exact `op_id`.
    pub fn clear_archive_op_if(&mut self, key: &str, op_id: u64) -> bool {
        if self.archive_ops.get(key).is_some_and(|cur| cur.op_id == op_id) {
            self.archive_ops.remove(key);
            true
        } else {
            false
        }
    }

    /// When the session was archived from Codealong.
    pub fn archived_at(&self, key: &str) -> Option<i64> {
        self.archived.iter().find(|a| a.key == key).map(|a| a.at)
    }

    /// Whether a moved session is still archived in Codealong, regardless of trailing post-move
    /// activity after `ArchivedSession::at`. Explicit unarchiving removes the entry; for a harness
    /// with its own archive (`harness_owns_archive`), only an `only_here` entry counts so an
    /// unarchive made in that harness directly still takes effect.
    pub fn archived_moved(&self, key: &str, harness_owns_archive: bool) -> bool {
        self.archived.iter().any(|a| a.key == key && (!harness_owns_archive || a.only_here))
    }

    /// Adds account folders to the known ones. True when one wasn't known before.
    pub fn know_accounts(&mut self, keys: impl IntoIterator<Item = String>) -> bool {
        let mut added = false;
        for k in keys {
            if !k.is_empty() && !self.known_accounts.contains(&k) {
                self.known_accounts.push(k);
                added = true;
            }
        }
        added
    }

    /// Session ids archived from Codealong for one account.
    pub fn archived_ids(&self, harness: &str, account: &str) -> std::collections::HashSet<String> {
        let prefix = format!("{harness}:{account}:");
        self.archived.iter().filter_map(|a| a.key.strip_prefix(&prefix).map(str::to_string)).collect()
    }

    /// Session ids archived in Codealong only for one account, which its harness kept
    /// (`ArchivedSession::only_here`), each with when it was archived.
    pub fn archived_only_here_at(&self, harness: &str, account: &str) -> std::collections::HashMap<String, i64> {
        let prefix = format!("{harness}:{account}:");
        self.archived.iter().filter(|a| a.only_here).filter_map(|a| a.key.strip_prefix(&prefix).map(|id| (id.to_string(), a.at))).collect()
    }

    /// Borrowed O(1) archive lookup for one account (`"<harness>:<account>:"`), avoiding per-session
    /// linear scans of `self.archived` in harness readers.
    pub fn archived_lookup(&self, harness: &str, account: &str) -> ArchivedLookup<'_> {
        let prefix = format!("{harness}:{account}:");
        let mut archived_at = HashMap::new();
        let mut only_here_at = HashMap::new();
        for a in &self.archived {
            if a.key.starts_with(&prefix) {
                archived_at.entry(a.key.as_str()).or_insert(a.at);
                if a.only_here {
                    only_here_at.entry(a.key.as_str()).and_modify(|at: &mut i64| *at = (*at).max(a.at)).or_insert(a.at);
                }
            }
        }
        ArchivedLookup { archived_at, only_here_at }
    }

    /// Borrowed O(1) lookup for harnesses with their own archive (`archived_only_here`): indexes
    /// only `only_here` entries for one account.
    pub fn archived_only_here_lookup(&self, harness: &str, account: &str) -> ArchivedLookup<'_> {
        let prefix = format!("{harness}:{account}:");
        let mut only_here_at = HashMap::new();
        for a in &self.archived {
            if a.only_here && a.key.starts_with(&prefix) {
                only_here_at.entry(a.key.as_str()).and_modify(|at: &mut i64| *at = (*at).max(a.at)).or_insert(a.at);
            }
        }
        ArchivedLookup { archived_at: HashMap::new(), only_here_at }
    }

    /// Borrowed O(1) index over `Vec`-backed per-session marks for one compose pass.
    pub fn index(&self) -> SeenIndex<'_> {
        let mut done = HashMap::new();
        for a in self.archived.iter().filter(|a| a.done) {
            done.entry(a.key.as_str()).or_insert(a);
        }
        let mut snoozed = HashMap::with_capacity(self.snoozed.len());
        for z in &self.snoozed {
            snoozed.entry(z.key.as_str()).or_insert(z);
        }
        let mut unread = HashMap::with_capacity(self.unread.len());
        for u in &self.unread {
            unread.entry(u.key.as_str()).or_insert(u);
        }
        let mut agent_seen = HashMap::with_capacity(self.agent_seen.len());
        for m in &self.agent_seen {
            agent_seen.entry(m.key.as_str()).or_insert(&m.seen);
        }
        let mut aside = HashMap::with_capacity(self.aside.len());
        for m in &self.aside {
            aside.entry(m.key.as_str()).or_insert(m.at);
        }
        let mut raised: HashMap<&str, Vec<&Raise>> = HashMap::with_capacity(self.raised.len());
        for r in &self.raised {
            raised.entry(r.key.as_str()).or_default().push(r);
        }
        let quiet = self.quiet.iter().map(String::as_str).collect();
        let own = self.own.iter().map(String::as_str).collect();
        let talking = self.talking.iter().map(String::as_str).collect();
        let mut labels = HashMap::with_capacity(self.labels.len());
        for e in &self.labels {
            labels.entry(e.key.as_str()).or_insert(e.labels.as_slice());
        }
        SeenIndex { done, snoozed, unread, agent_seen, aside, raised, quiet, own, talking, labels }
    }

    /// Transfers per-session state from `from` to `copy` when `from` moves to another account,
    /// harness, or worktree: pin slot (in place, or pinned at top when `was_pinned` from an async
    /// handover), labels, quiet, own, talking, that its work is urgent (the copy goes on with the
    /// work) or that you cleared it, Loud, and any active snooze. True when anything changed.
    pub fn hand_over(&mut self, from: &str, copy: &str, was_pinned: bool, now: i64) -> bool {
        if from.is_empty() || copy.is_empty() || from == copy {
            return false;
        }
        let mut changed = false;
        if self.pinned.iter().any(|k| k == from) {
            let next: Vec<String> = self.pinned.iter().map(|k| if k == from { copy.to_string() } else { k.clone() }).collect();
            self.set_pinned(next);
            changed = true;
        } else if was_pinned {
            changed |= self.pin(copy, true);
        }
        let label_ids = self.labels_of(from).to_vec();
        if !label_ids.is_empty() {
            changed |= self.label(copy, &label_ids, &[]);
        }
        if self.is_quiet(from) {
            changed |= self.set_quiet(copy, true);
        }
        if self.is_own(from) {
            changed |= self.make_own(copy);
        }
        if let Some(bot_id) = self.bot_helpers.remove(from) {
            changed |= self.attach_bot(copy, &bot_id);
        }
        if self.is_talking(from) {
            changed |= self.set_talking(copy, true);
        }
        if let Some(z) = self.snoozed.iter().find(|z| z.key == from && z.until > now).cloned() {
            if !self.snoozed.iter().any(|c| c.key == copy && c.until > now) {
                self.snoozed.retain(|c| c.key != from && c.key != copy);
                self.snoozed.push(Snooze { key: copy.to_string(), ..z });
                changed = true;
            }
        }
        for kind in [RaisedAs::Urgent, RaisedAs::Loud] {
            let had = |key: &str| self.raised.iter().position(|r| r.key == key && r.raised.kind == kind);
            if let (Some(i), None) = (had(from), had(copy)) {
                self.raised[i].key = copy.to_string();
                changed = true;
            }
        }
        if let Some(d) = self.done_after.remove(from) {
            self.done_after.entry(copy.to_string()).or_insert(d);
            changed = true;
        }
        changed
    }

    /// Session ids pinned for one account (`<harness>:<account>:<id>` keys).
    pub fn pinned_ids(&self, harness: &str, account: &str) -> std::collections::HashSet<String> {
        let prefix = format!("{harness}:{account}:");
        self.pinned.iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect()
    }
}

pub fn path() -> PathBuf {
    support_dir().join("state.json")
}

/// The account folders state.json knows, for those that only look: none when it doesn't read.
pub fn known_accounts() -> Vec<String> {
    SeenState::load().map(|s| s.known_accounts).unwrap_or_default()
}

fn snooze_in(list: &mut Vec<Snooze>, key: &str, at: i64, until: i64, wake: Option<crate::model::SnoozeWake>) {
    list.retain(|z| z.key != key);
    let room = wake == Some(crate::model::SnoozeWake::Room);
    list.push(Snooze { key: key.to_string(), at, until, room, wake });
}

/// A snooze woken stays, ended now, as one whose time has passed does.
fn wake_in(list: &mut [Snooze], key: &str, now: i64) {
    if let Some(z) = list.iter_mut().find(|z| z.key == key && z.until > now) {
        z.until = now;
    }
}

/// The keys in order, without empty ones or repeats.
fn unique(keys: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    keys.into_iter().filter(|k| !k.is_empty() && seen.insert(k.clone())).collect()
}

/// Borrowed O(1) archive lookup for one account (`SeenState::archived_lookup`).
pub struct ArchivedLookup<'a> {
    archived_at: HashMap<&'a str, i64>,
    only_here_at: HashMap<&'a str, i64>,
}

impl ArchivedLookup<'_> {
    /// Matches `harness::Look::archived_here`.
    pub fn archived_here(&self, key: &str, last_activity: i64) -> bool {
        self.archived_at.get(key).is_some_and(|&at| last_activity <= at)
    }

    /// Matches `harness::Look::archived_only_here`.
    pub fn archived_only_here(&self, key: &str, last_activity: i64) -> bool {
        self.only_here_at.get(key).is_some_and(|&at| last_activity <= at)
    }
}

/// Borrowed O(1) index over `SeenState`'s `Vec`-backed per-session marks for one compose pass
/// (`SeenState::index`), matching the linear-scan methods on `SeenState`.
pub struct SeenIndex<'a> {
    done: HashMap<&'a str, &'a ArchivedSession>,
    snoozed: HashMap<&'a str, &'a Snooze>,
    unread: HashMap<&'a str, &'a UnreadMark>,
    agent_seen: HashMap<&'a str, &'a AgentSeen>,
    aside: HashMap<&'a str, i64>,
    raised: HashMap<&'a str, Vec<&'a Raise>>,
    quiet: HashSet<&'a str>,
    own: HashSet<&'a str>,
    talking: HashSet<&'a str>,
    labels: HashMap<&'a str, &'a [String]>,
}

impl<'a> SeenIndex<'a> {
    pub fn done_at(&self, key: &str) -> Option<i64> {
        self.done.get(key).map(|a| a.at)
    }

    pub fn done_by_starter(&self, key: &str) -> bool {
        self.done.get(key).is_some_and(|a| a.by_starter)
    }

    pub fn snooze_of(&self, key: &str) -> Option<&'a Snooze> {
        self.snoozed.get(key).copied()
    }

    pub fn unread_of(&self, key: &str) -> Option<&'a UnreadMark> {
        self.unread.get(key).copied()
    }

    pub fn agent_seen_of(&self, key: &str) -> Option<&'a AgentSeen> {
        self.agent_seen.get(key).copied()
    }

    pub fn aside_of(&self, key: &str) -> Option<i64> {
        self.aside.get(key).copied()
    }

    pub fn raises_of(&self, key: &str) -> &[&'a Raise] {
        self.raised.get(key).map_or(&[], Vec::as_slice)
    }

    pub fn is_quiet(&self, key: &str) -> bool {
        self.quiet.contains(key)
    }

    pub fn is_own(&self, key: &str) -> bool {
        self.own.contains(key)
    }

    pub fn is_talking(&self, key: &str) -> bool {
        self.talking.contains(key)
    }

    pub fn labels_of(&self, key: &str) -> &'a [String] {
        self.labels.get(key).copied().unwrap_or(&[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_go_on_in_order_and_come_off() {
        let mut s = SeenState::default();
        let ids = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert!(s.label("a", &ids(&["l1", "l2"]), &[]));
        assert!(!s.label("a", &ids(&["l2"]), &[]), "one it has already changes nothing");
        assert!(s.label("a", &ids(&["l3"]), &ids(&["l1"])));
        assert_eq!(s.labels_of("a"), ids(&["l2", "l3"]).as_slice());
        assert!(s.label("a", &[], &ids(&["l2", "l3"])));
        assert!(s.labels.is_empty(), "a session with none left isn't kept");
        assert!(s.labels_of("b").is_empty());
    }

    #[test]
    fn knows_account_folders_once() {
        let mut s = SeenState::default();
        assert!(s.know_accounts(["/Users/me/.claude".to_string(), "/Users/me/.codex".to_string()]));
        assert!(!s.know_accounts(["/Users/me/.claude".to_string(), String::new()]));
        assert!(s.know_accounts(["/Users/me/.claude2".to_string()]));
        assert_eq!(s.known_accounts, vec!["/Users/me/.claude", "/Users/me/.codex", "/Users/me/.claude2"]);
    }

    #[test]
    fn no_file_is_a_first_run_and_what_is_saved_reads_back() {
        let dir = store::test_dir("state-first-run");
        let path = dir.join("state.json");
        let before = now_ms();
        let mut s = SeenState::load_from(&path).unwrap();
        assert!(s.first_run >= before);
        assert_eq!(s, SeenState { first_run: s.first_run, ..SeenState::default() });
        assert!(!path.exists(), "reading makes no file");
        s.set_pinned(vec!["codex:codex:b".into()]);
        s.snooze("claude:claude:a", now_ms(), now_ms() + 60_000);
        s.mark("claude:claude:a", now_ms());
        s.mark("claude:claude:old", now_ms() - 31 * DAY_MS);
        s.save_to(&path).unwrap();
        assert!(!s.seen.contains_key("claude:claude:old"), "marks older than a month are let go");
        assert_eq!(SeenState::load_from(&path).unwrap(), s);
        assert!(!s.setup_done, "a first run hasn't been through setup, even once its state is saved");
        // A file that doesn't say when the first run was keeps the rest of what it says, and one
        // from before the setup wizard was set up without it.
        std::fs::write(&path, r#"{"pinned":["codex:codex:b"]}"#).unwrap();
        let s = SeenState::load_from(&path).unwrap();
        assert!(s.first_run >= before);
        assert_eq!(s.pinned, ["codex:codex:b"]);
        assert!(s.setup_done);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A session can stay on the board after its seen mark is let go: one whose process has run
    /// in a terminal for a month, or a pinned one. The turn you saw stays seen, there and after a
    /// restart, rather than coming back as Your turn the day its mark went. A file an older build
    /// saved doesn't say when its marks were from, and counts as having let go of any older than
    /// a month. A turn newer than that you haven't seen is still unseen.
    #[test]
    fn a_turn_seen_long_ago_stays_seen_once_its_mark_is_let_go() {
        let dir = store::test_dir("state-forgotten");
        let path = dir.join("state.json");
        let key = "claude:claude:open-for-a-month";
        let (seen, turn) = (now_ms() - 31 * DAY_MS, now_ms() - 32 * DAY_MS);
        let mut s = SeenState { first_run: 1, ..SeenState::default() };
        s.mark(key, seen);
        s.save_to(&path).unwrap();
        assert!(!s.seen.contains_key(key), "its mark is let go");
        assert!(s.seen_at(key) >= seen && s.seen_at(key) > turn, "its turn is still seen");
        assert!(SeenState::load_from(&path).unwrap().seen_at(key) >= seen, "after a restart too");
        std::fs::write(&path, r#"{"firstRun":1}"#).unwrap();
        let older = SeenState::load_from(&path).unwrap();
        assert!(older.seen_at(key) >= seen, "from a file an older build saved too");
        assert!(older.seen_at("claude:claude:unseen") < now_ms() - 29 * DAY_MS, "a turn from within the month you haven't seen is still unseen");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Codealong and Codealong Dev share state.json: a build that doesn't know the other's
    /// shape gets an error, not a first run to save over your pins, archives and snoozes.
    #[test]
    fn a_file_that_does_not_read_is_an_error_not_a_first_run() {
        let dir = store::test_dir("state-unreadable");
        let path = dir.join("state.json");
        for bytes in [r#"{"firstRun":5,"pinned":["a"],"snoozed":[{"key":"a","at":1,"until":"tomorrow"}]}"#, r#"{"firstRun":5,"pinned":["a""#, ""] {
            std::fs::write(&path, bytes).unwrap();
            let e = SeenState::load_from(&path).unwrap_err().to_string();
            assert!(e.starts_with("state.json doesn't read as what you've seen, pinned and snoozed (") && e.ends_with("Codealong won't change it until it does."), "{e}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bytes);
        }
        // A save that can't land says so.
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert!(SeenState::load_from(&path).is_err());
        let e = SeenState::fresh().save_to(&path).unwrap_err().to_string();
        assert!(e.starts_with("Couldn't write "), "{e}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn first_run_counts_as_seen() {
        let mut s = SeenState { first_run: 1_000, ..SeenState::default() };
        assert_eq!(s.seen_at("claude:claude:a"), 1_000);
        s.mark("claude:claude:a", 5_000);
        assert_eq!(s.seen_at("claude:claude:a"), 5_000);
    }

    #[test]
    fn pins_keep_their_order_without_repeats() {
        let mut s = SeenState::default();
        s.set_pinned(vec!["codex:codex:b".into(), "claude:claude2:a".into(), "codex:codex:b".into(), "".into()]);
        assert_eq!(s.pinned, vec!["codex:codex:b".to_string(), "claude:claude2:a".to_string()]);
        assert_eq!(s.pinned_ids("claude", "claude2").into_iter().collect::<Vec<_>>(), vec!["a".to_string()]);
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.pinned.is_empty());
    }

    #[test]
    fn pinned_worktrees_keep_their_order_apart_from_pinned_sessions() {
        let mut s = SeenState::default();
        s.set_pinned(vec!["claude:claude:a".into()]);
        s.set_pinned_worktrees(vec!["/r/app3".into(), "/r/main".into(), "/r/app3".into(), "".into()]);
        assert_eq!(s.pinned_worktrees, vec!["/r/app3".to_string(), "/r/main".to_string()]);
        assert_eq!(s.pinned, vec!["claude:claude:a".to_string()]);
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{},"pinned":["claude:claude:a"]}"#).unwrap();
        assert!(old.pinned_worktrees.is_empty());
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains(r#""pinnedWorktrees":["/r/app3","/r/main"]"#));
    }

    #[test]
    fn pinned_prs_are_a_list_of_their_own() {
        let mut s = SeenState::default();
        s.set_pinned_worktrees(vec!["/r/main".into()]);
        s.set_pinned_prs(vec!["o/r#12".into(), "o/r#3".into(), "o/r#12".into(), "".into()]);
        assert_eq!(s.pinned_prs, vec!["o/r#12".to_string(), "o/r#3".to_string()]);
        assert_eq!(s.pinned_worktrees, vec!["/r/main".to_string()]);
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{},"pinnedWorktrees":["/r/main"]}"#).unwrap();
        assert!(old.pinned_prs.is_empty());
        assert!(serde_json::to_string(&s).unwrap().contains(r#""pinnedPrs":["o/r#12","o/r#3"]"#));
    }

    #[test]
    fn a_file_with_the_repo_pins_builds_before_2026_11_28_kept_still_reads() {
        // Repos had pins until groups got an order of their own; a file that didn't parse would
        // never be written again (store.rs), so the one field it no longer has is passed over.
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{},"pinnedWorktrees":["/r/main"],"pinnedRepos":["acme/web"]}"#).unwrap();
        assert_eq!(old.pinned_worktrees, vec!["/r/main".to_string()]);
        assert!(!serde_json::to_string(&old).unwrap().contains("pinnedRepos"));
    }

    #[test]
    fn a_snooze_replaces_the_last_and_waking_brings_its_time_forward() {
        let mut s = SeenState::default();
        s.snooze("claude:claude:a", 10, 100);
        s.snooze("claude:claude:a", 20, 200);
        assert_eq!(s.snoozed, vec![Snooze { key: "claude:claude:a".into(), at: 20, until: 200, room: false , wake: None}]);
        s.wake("claude:claude:a", 50);
        assert_eq!(s.snooze_of("claude:claude:a").map(|z| (z.at, z.until)), Some((20, 50)));
        // A snooze whose time has passed stays as it ended.
        s.wake("claude:claude:a", 80);
        assert_eq!(s.snooze_of("claude:claude:a").map(|z| z.until), Some(50));
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.snoozed.is_empty());
    }

    #[test]
    fn a_move_to_the_top_you_take_back_from_an_agent_is_kept_as_moved_back() {
        let mut s = SeenState::default();
        trait One {
            fn raise_of(&self, key: &str) -> Option<&Raise>;
        }
        impl One for SeenState {
            fn raise_of(&self, key: &str) -> Option<&Raise> {
                self.raises_of(key).first().copied()
            }
        }
        let by = |agent: bool| Raised { at: 10, agent, ..Default::default() };
        s.raise("mine", by(false));
        s.raise("its", by(true));
        assert!(s.lower("mine", 20, true));
        assert!(s.raise_of("mine").is_none(), "yours goes");
        assert!(s.lower("its", 20, true));
        assert_eq!(s.raise_of("its").and_then(|r| r.lowered), Some(20));
        assert!(!s.lower("its", 30, true), "already back in its place");
        // An agent's taken back by an agent goes, as one taken up does; a lowered one stays.
        s.raise("other", by(true));
        assert!(s.lower("other", 20, false));
        assert!(s.raise_of("other").is_none());
        s.take_up("its");
        assert!(s.raise_of("its").is_some());
        // Moved again, it's first again.
        s.raise("its", by(false));
        assert_eq!(s.raise_of("its").map(|r| (r.lowered, r.raised.agent)), Some((None, false)));
        s.take_up("its");
        assert!(s.raised.is_empty());
    }

    #[test]
    fn urgent_outlasts_what_takes_a_move_or_a_page_up() {
        let mut s = SeenState::default();
        let by = |kind: RaisedAs, at: i64| Raised { at, kind, agent: true, ..Default::default() };
        let kinds = |s: &SeenState| s.raises_of("k").iter().filter(|r| r.lowered.is_none()).map(|r| r.raised.kind).collect::<Vec<_>>();
        for kind in [RaisedAs::Move, RaisedAs::Paged, RaisedAs::Urgent] {
            s.raise("k", by(kind, 10));
        }
        assert_eq!(kinds(&s), [RaisedAs::Move, RaisedAs::Paged, RaisedAs::Urgent], "one of each kind");
        s.raise("k", by(RaisedAs::Urgent, 15));
        assert_eq!(s.raises_of("k").len(), 3, "said again, it's the one it was");
        // Taken up, or back in line, it's still urgent.
        s.take_up("k");
        assert_eq!(kinds(&s), [RaisedAs::Urgent]);
        s.raise("k", by(RaisedAs::Paged, 20));
        assert!(s.lower("k", 30, true));
        assert_eq!(kinds(&s), [RaisedAs::Urgent]);
        // Cleared by you, that's kept; by its agent, it goes.
        assert!(s.clear_urgent("k", 40, true) && !s.clear_urgent("k", 50, true));
        assert_eq!(s.raises_of("k").iter().find(|r| r.raised.kind == RaisedAs::Urgent).and_then(|r| r.lowered), Some(40));
        s.raise("k", by(RaisedAs::Urgent, 60));
        assert!(s.clear_urgent("k", 70, false));
        assert!(s.raises_of("k").iter().all(|r| r.raised.kind != RaisedAs::Urgent));
        // Your own mark too: that it isn't urgent is your last word on it.
        s.raise("k", Raised { agent: false, ..by(RaisedAs::Urgent, 80) });
        assert!(s.clear_urgent("k", 90, true));
        assert_eq!(s.raises_of("k").iter().find(|r| r.raised.kind == RaisedAs::Urgent).and_then(|r| r.lowered), Some(90));
    }

    #[test]
    fn loud_lasts_until_you_take_it_off() {
        let mut s = SeenState::default();
        let month_ago = now_ms() - 2 * KEEP_MS;
        s.raise("k", Raised { at: month_ago, kind: RaisedAs::Loud, ..Default::default() });
        s.raise("k", Raised { at: month_ago, ..Default::default() });
        s.take_up("k");
        assert!(!s.lower("k", 20, true) && !s.clear_urgent("k", 20, true));
        // However long ago you made it so.
        let dir = crate::fixtures::scratch("loud-kept");
        s.save_to(&dir.join("state.json")).unwrap();
        let mut s = SeenState::load_from(&dir.join("state.json")).unwrap();
        assert!(matches!(s.raises_of("k")[..], [r] if r.raised.kind == RaisedAs::Loud && r.lowered.is_none()));
        assert!(s.clear_loud("k") && !s.clear_loud("k"));
        assert!(s.raised.is_empty(), "nobody else can make it Loud again, so nothing is kept of it");
    }

    #[test]
    fn an_agent_putting_a_session_back_in_line_leaves_its_page_to_you() {
        let with_both = || {
            let mut s = SeenState::default();
            s.raise("k", Raised { at: 10, agent: true, ..Default::default() });
            s.raise("k", Raised { at: 20, kind: RaisedAs::Paged, agent: true, ..Default::default() });
            s
        };
        let stands = |s: &SeenState| s.raises_of("k").iter().filter(|r| r.lowered.is_none()).map(|r| r.raised.kind).collect::<Vec<_>>();
        let mut s = with_both();
        assert!(s.lower("k", 30, false));
        assert_eq!(stands(&s), [RaisedAs::Paged]);
        assert!(!s.lower("k", 40, false), "only a page left, which isn't its to take up");
        assert_eq!(stands(&s), [RaisedAs::Paged]);
        let mut s = with_both();
        assert!(s.lower("k", 30, true) && stands(&s).is_empty(), "yours takes both");
    }

    #[test]
    fn how_a_page_went_is_noted_on_that_page_alone() {
        let mut s = SeenState::default();
        let page = |at: i64| Raised { at, kind: RaisedAs::Paged, agent: true, ..Default::default() };
        let went = |s: &SeenState| s.raises_of("k").first().map(|r| r.raised.went);
        s.raise("k", page(10));
        s.page_went("k", 10, Some(PageWent::Held));
        assert_eq!(went(&s), Some(Some(PageWent::Held)));
        s.raise("k", page(20));
        s.page_went("k", 10, Some(PageWent::Sent));
        assert_eq!(went(&s), Some(None), "an earlier page's answer isn't this one's");
        // Called off, it goes; one taken up meanwhile doesn't come back.
        s.page_went("k", 20, None);
        assert_eq!(went(&s), None);
        s.page_went("k", 20, Some(PageWent::Sent));
        assert_eq!(went(&s), None);
    }

    /// A state.json from before pages and urgency reads its moves as moves, and this build's
    /// reads there as moves too: `kind` is left out for one.
    #[test]
    fn a_move_is_kept_as_it_always_was() {
        let kept = r#"{"key":"k","raised":{"at":10,"agent":true}}"#;
        let read: Raise = serde_json::from_str(kept).unwrap();
        assert_eq!(read.raised.kind, RaisedAs::Move);
        assert_eq!(serde_json::to_string(&read).unwrap(), kept);
        let later: Raised = serde_json::from_str(r#"{"at":1,"kind":"someday"}"#).unwrap();
        assert_eq!(later.kind, RaisedAs::Move, "a later build's kind");
    }

    #[test]
    fn an_agents_mark_of_seen_replaces_its_last() {
        let mut s = SeenState::default();
        let seen = |at: i64| AgentSeen { at, note: Some("Nothing new".into()) };
        s.mark_agent_seen("claude:claude:a", seen(10));
        s.mark_agent_seen("claude:claude:a", seen(20));
        s.mark_agent_seen("codex:codex:b", seen(15));
        assert_eq!(s.agent_seen_of("claude:claude:a").map(|m| m.at), Some(20));
        assert_eq!(s.agent_seen.len(), 2);
        s.forget_agent_seen("codex:codex:b");
        assert!(s.agent_seen_of("codex:codex:b").is_none());
        assert!(serde_json::to_string(&s).unwrap().contains(r#""agentSeen":[{"key":"claude:claude:a","seen":{"at":20,"note":"Nothing new"}}"#));
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.agent_seen.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("agentSeen"));
    }

    #[test]
    fn review_snoozes_are_a_list_of_their_own() {
        let mut s = SeenState::default();
        s.snooze("claude:claude:a", 10, 100);
        s.snooze_review("o/r#12", 10, 100);
        s.snooze_review("o/r#12", 20, 300);
        assert_eq!(s.review_snoozes, vec![Snooze { key: "o/r#12".into(), at: 20, until: 300, room: false , wake: None}]);
        assert_eq!(s.snoozed.len(), 1);
        s.wake_review("o/r#12", 50);
        assert_eq!(s.review_snoozes[0].until, 50);
        assert_eq!(s.snooze_of("claude:claude:a").map(|z| z.until), Some(100));
        assert!(serde_json::to_string(&s).unwrap().contains(r#""reviewSnoozes":[{"key":"o/r#12","at":20,"until":50}]"#));
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.review_snoozes.is_empty());
    }

    #[test]
    fn a_pin_from_another_device_goes_on_top_as_the_sessions_views_does() {
        let mut s = SeenState::default();
        s.set_pinned(vec!["claude:claude:a".into(), "codex:codex:b".into()]);
        assert!(s.pin("claude:claude:c", true));
        assert!(!s.pin("claude:claude:c", true), "once");
        assert_eq!(s.pinned, ["claude:claude:c", "claude:claude:a", "codex:codex:b"]);
        assert!(s.pin("claude:claude:a", false));
        assert!(!s.pin("claude:claude:a", false));
        assert_eq!(s.pinned, ["claude:claude:c", "codex:codex:b"]);
    }

    #[test]
    fn a_session_stays_quiet_until_made_heard_again() {
        let mut s = SeenState::default();
        assert!(s.set_quiet("claude:claude:a", true));
        assert!(!s.set_quiet("claude:claude:a", true), "once");
        assert!(s.set_quiet("codex:codex:b", true));
        assert_eq!(s.quiet, vec!["claude:claude:a".to_string(), "codex:codex:b".to_string()]);
        // Archiving doesn't end it.
        s.set_archived("claude:claude:a", true, 10, false);
        assert!(s.is_quiet("claude:claude:a"));
        assert!(serde_json::to_string(&s).unwrap().contains(r#""quiet":["claude:claude:a","codex:codex:b"]"#));
        assert!(s.set_quiet("claude:claude:a", false));
        assert!(!s.set_quiet("claude:claude:a", false));
        assert_eq!(s.quiet, vec!["codex:codex:b".to_string()]);
        // An older file has none, and a state with none says nothing of it.
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.quiet.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("quiet"));
    }

    #[test]
    fn a_helper_made_your_own_stays_yours() {
        let mut s = SeenState::default();
        assert!(s.make_own("codex:codex:h"));
        assert!(!s.make_own("codex:codex:h"), "once");
        assert!(s.is_own("codex:codex:h") && !s.is_own("codex:codex:other"));
        assert!(serde_json::to_string(&s).unwrap().contains(r#""own":["codex:codex:h"]"#));
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(old.own.is_empty() && !serde_json::to_string(&old).unwrap().contains("\"own\""));
    }

    #[test]
    fn a_helper_youre_talking_to_is_yours_until_an_agent_takes_it_back() {
        let mut s = SeenState::default();
        assert!(s.set_talking("codex:codex:h", true));
        assert!(!s.set_talking("codex:codex:h", true), "once");
        assert!(s.is_talking("codex:codex:h") && !s.is_talking("codex:codex:other"));
        assert!(serde_json::to_string(&s).unwrap().contains(r#""talking":["codex:codex:h"]"#));
        assert!(s.set_talking("codex:codex:h", false) && !s.is_talking("codex:codex:h"));
        assert!(!s.set_talking("codex:codex:h", false));
        assert!(!serde_json::to_string(&s).unwrap().contains("talking"));
    }

    #[test]
    fn archiving_unpins_and_can_be_undone() {
        let mut s = SeenState::default();
        s.set_pinned(vec!["codex:codex:t1".into()]);
        s.set_archived("codex:codex:t1", true, 50, false);
        assert_eq!(s.archived_at("codex:codex:t1"), Some(50));
        assert!(s.pinned.is_empty());
        assert!(s.archived_ids("codex", "codex").contains("t1"));
        s.set_archived("codex:codex:t1", false, 60, false);
        assert_eq!(s.archived_at("codex:codex:t1"), None);
    }

    #[test]
    fn a_session_marked_done_is_done_until_its_archive_goes() {
        let mut s = SeenState::default();
        s.set_archived("claude:claude:a", true, 50, false);
        s.set_archived("claude:claude:b", true, 60, false);
        assert!(s.mark_done(&["claude:claude:a".into(), "claude:claude:none".into()], false), "only one archived from Codealong is marked");
        assert_eq!((s.done_at("claude:claude:a"), s.done_at("claude:claude:b"), s.done_at("claude:claude:none")), (Some(50), None, None));
        assert!(!s.mark_done(&["claude:claude:a".into()], true), "marked already");
        assert!(!s.done_by_starter("claude:claude:a"), "still by you");
        assert!(s.mark_done(&["claude:claude:b".into()], true));
        assert!(s.done_by_starter("claude:claude:b"));
        // Archived again (Archive, a move), or taken out and back, it's archived only.
        s.set_archived("claude:claude:a", true, 70, false);
        assert_eq!(s.done_at("claude:claude:a"), None);
        // Archived by you after the session that started it marked it done, it's yours to bring back.
        s.set_archived("claude:claude:b", true, 80, false);
        assert!(!s.done_by_starter("claude:claude:b"));
        assert!(s.mark_done(&["claude:claude:b".into()], false) && !s.done_by_starter("claude:claude:b"));
        // A file from before the mark reads with none.
        let old: ArchivedSession = serde_json::from_str(r#"{"key":"claude:claude:c","at":5}"#).unwrap();
        assert!(!old.done && !old.by_starter);
    }

    #[test]
    fn archived_moved_keeps_moved_sessions_archived_respecting_own_archive_and_unarchive() {
        let mut s = SeenState::default();
        s.set_archived("claude:claude:a", true, 50, false);
        assert!(s.archived_moved("claude:claude:a", false));
        s.set_archived("claude:claude:a", false, 60, false);
        assert!(!s.archived_moved("claude:claude:a", false), "explicit unarchive clears it");

        s.set_archived("codex:codex:native", true, 50, false);
        s.set_archived("codex:codex:local", true, 50, true);
        assert!(!s.archived_moved("codex:codex:native", true), "harness with own archive owns native archive state");
        assert!(s.archived_moved("codex:codex:local", true), "only_here entry still holds");
    }

    #[test]
    fn queue_merges_split_defaults_false_on_older_state_and_round_trips() {
        let old: SeenState = serde_json::from_str(r#"{"firstRun":5,"seen":{}}"#).unwrap();
        assert!(!old.queue_merges_split);
        assert!(!serde_json::to_string(&old).unwrap().contains("queueMergesSplit"));
        let mut s = old;
        s.queue_merges_split = true;
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""queueMergesSplit":true"#), "{json}");
        assert!(serde_json::from_str::<SeenState>(&json).unwrap().queue_merges_split);
    }

    #[test]
    fn hand_over_transfers_pin_slot_labels_quiet_own_talking_and_active_snooze() {
        let mut s = SeenState::default();
        let now = 1_000;
        s.set_pinned(vec!["first".into(), "from".into(), "last".into()]);
        s.label("from", &["l1".into(), "l2".into()], &[]);
        s.set_quiet("from", true);
        s.make_own("from");
        s.set_talking("from", true);
        s.snooze("from", 500, 2_000);
        assert!(s.hand_over("from", "copy", false, now));
        assert_eq!(s.pinned, vec!["first", "copy", "last"]);
        assert_eq!(s.labels_of("copy"), &["l1".to_string(), "l2".to_string()]);
        assert!(s.is_quiet("copy") && s.is_own("copy") && s.is_talking("copy"));
        assert_eq!(s.snooze_of("copy").map(|z| z.until), Some(2_000));
        assert!(s.snooze_of("from").is_none());

        // An expired snooze is NOT transferred, and `was_pinned` pins `copy` when `from` was
        // already unpinned before settlement.
        let mut s2 = SeenState::default();
        s2.snooze("old", 100, 500);
        assert!(s2.hand_over("old", "new", true, now));
        assert_eq!(s2.pinned, vec!["new"]);
        assert!(s2.snooze_of("new").is_none());
    }

    #[test]
    fn bot_helpers_attach_detach_hand_over_and_prune() {
        let mut s = SeenState::default();
        s.make_own("claude:claude:s1");
        s.set_talking("claude:claude:s1", true);
        assert!(s.attach_bot("claude:claude:s1", "b-1"));
        assert!(!s.attach_bot("claude:claude:s1", "b-1"), "idempotent");
        assert!(!s.is_own("claude:claude:s1"), "attaching clears Make it my own");
        assert!(!s.is_talking("claude:claude:s1"), "attaching clears talking");
        assert_eq!(s.bot_helper("claude:claude:s1"), Some("b-1"));
        assert_eq!(s.attached_to_bot("b-1"), vec!["claude:claude:s1"]);
        let json = serde_json::to_string(&s).unwrap();
        assert!(json.contains(r#""botHelpers":{"claude:claude:s1":"b-1"}"#), "{json}");
        assert_eq!(serde_json::from_str::<SeenState>(&json).unwrap().bot_helper("claude:claude:s1"), Some("b-1"));

        // Moving the attached session carries its bot attachment to the copy.
        assert!(s.hand_over("claude:claude:s1", "codex:codex:s2", false, 1_000));
        assert_eq!(s.bot_helper("claude:claude:s1"), None);
        assert_eq!(s.bot_helper("codex:codex:s2"), Some("b-1"));

        // Make it my own detaches it from the bot.
        assert!(s.make_own("codex:codex:s2"));
        assert_eq!(s.bot_helper("codex:codex:s2"), None);
        assert!(s.is_own("codex:codex:s2"));

        // Pruning drops attachments whose bot was deleted and releases them to the user (`own`).
        s.attach_bot("claude:claude:s3", "b-1");
        s.attach_bot("claude:claude:s4", "b-gone");
        let live: std::collections::HashSet<&str> = ["b-1"].into_iter().collect();
        assert!(s.prune_bot_helpers(&live));
        assert_eq!(s.bot_helper("claude:claude:s3"), Some("b-1"));
        assert!(!s.is_own("claude:claude:s3"));
        assert_eq!(s.bot_helper("claude:claude:s4"), None);
        assert!(s.is_own("claude:claude:s4"), "released session becomes user's own rather than reverting to an old parent");

        // Rollback restores prior bot/own/talking marks cleanly.
        let prev = s.bot_attach_prev("claude:claude:s4");
        assert!(s.attach_bot("claude:claude:s4", "b-1"));
        assert_eq!(s.bot_helper("claude:claude:s4"), Some("b-1"));
        assert!(!s.is_own("claude:claude:s4"));
        assert!(s.restore_bot_attach("claude:claude:s4", &prev));
        assert_eq!(s.bot_helper("claude:claude:s4"), None);
        assert!(s.is_own("claude:claude:s4"));
    }

    #[test]
    fn seen_index_and_archived_lookup_match_linear_methods() {
        let mut s = SeenState::default();
        s.archived = vec![
            ArchivedSession { key: "claude:k:a".into(), at: 100, only_here: false, done: true, by_starter: true },
            ArchivedSession { key: "claude:k:a".into(), at: 200, only_here: true, done: false, by_starter: false },
            ArchivedSession { key: "codex:c:b".into(), at: 300, only_here: true, done: true, by_starter: false },
            ArchivedSession { key: "codex:c:b".into(), at: 400, only_here: false, done: false, by_starter: false },
            ArchivedSession { key: "claude:other:z".into(), at: 500, only_here: true, done: true, by_starter: false },
        ];
        s.snooze("claude:k:a", 10, 50);
        s.mark_unread("claude:k:a", 20);
        s.mark_agent_seen("claude:k:a", AgentSeen { at: 30, note: Some("ok".into()) });
        s.set_aside("claude:k:a", 40);
        s.raise("claude:k:a", Raised { at: 45, ..Default::default() });
        s.set_quiet("claude:k:a", true);
        s.make_own("claude:k:a");
        s.set_talking("claude:k:a", true);
        s.label("claude:k:a", &["l1".into(), "l2".into()], &[]);

        let idx = s.index();
        for key in ["claude:k:a", "codex:c:b", "claude:other:z", "claude:k:missing"] {
            assert_eq!(idx.done_at(key), s.done_at(key), "{key}");
            assert_eq!(idx.done_by_starter(key), s.done_by_starter(key), "{key}");
            assert_eq!(idx.snooze_of(key), s.snooze_of(key), "{key}");
            assert_eq!(idx.unread_of(key), s.unread_of(key), "{key}");
            assert_eq!(idx.agent_seen_of(key), s.agent_seen_of(key), "{key}");
            assert_eq!(idx.aside_of(key), s.aside_of(key), "{key}");
            assert_eq!(idx.raises_of(key), s.raises_of(key), "{key}");
            assert_eq!(idx.is_quiet(key), s.is_quiet(key), "{key}");
            assert_eq!(idx.is_own(key), s.is_own(key), "{key}");
            assert_eq!(idx.is_talking(key), s.is_talking(key), "{key}");
            assert_eq!(idx.labels_of(key), s.labels_of(key), "{key}");
        }

        let claude_arch = s.archived_lookup("claude", "k");
        let codex_arch = s.archived_only_here_lookup("codex", "c");
        for at in [50, 100, 150, 200, 300, 350, 450] {
            let look = crate::harness::Look { seen: &s, since: 0, now: 1_000, ps: crate::procs::Listing::default(), keep: None };
            assert_eq!(claude_arch.archived_here("claude:k:a", at), look.archived_here("claude:k:a", at), "at={at}");
            assert_eq!(claude_arch.archived_only_here("claude:k:a", at), look.archived_only_here("claude:k:a", at), "at={at}");
            assert_eq!(claude_arch.archived_here("claude:k:missing", at), look.archived_here("claude:k:missing", at), "at={at}");
            assert_eq!(codex_arch.archived_only_here("codex:c:b", at), look.archived_only_here("codex:c:b", at), "at={at}");
            assert_eq!(codex_arch.archived_only_here("codex:c:missing", at), look.archived_only_here("codex:c:missing", at), "at={at}");
        }
    }

    #[test]
    fn done_after_state_arms_latches_keeps_transfers_and_clears() {
        let mut s = SeenState::default();
        let entry = DoneAfterEntry { at: 1_000, archive: true, by_user: true, for_sent: true, prompt_at: 500, ..Default::default() };
        assert!(s.set_done_after("a", Some(entry.clone())));
        assert!(!s.set_done_after("a", Some(entry)));
        assert_eq!(s.done_after_of("a").unwrap().wire(), DoneAfter { at: 1_000, archive: true, by_user: true });
        // Latches only once, and only when prompt_at advances past the armed prompt_at.
        assert!(!s.latch_done_after_prompt("a", 500));
        assert!(s.latch_done_after_prompt("a", 1_200));
        assert!(!s.latch_done_after_prompt("a", 1_500));
        assert_eq!(s.done_after_of("a").unwrap().sent_prompt_at, Some(1_200));
        // Bouncing back disarms done_after and records why; marking seen clears the note.
        assert!(s.set_done_after_kept("a", Some(DoneAfterKept { at: 2_000, why: "Its reply left you a next step".into() })));
        assert!(s.done_after_of("a").is_none());
        assert_eq!(s.done_after_kept_of("a").unwrap().why, "Its reply left you a next step");
        s.mark("a", 2_500);
        assert!(s.done_after_kept_of("a").is_none());
        // Handover transfers armed state to the copy; archiving clears it.
        assert!(s.set_done_after("a", Some(DoneAfterEntry { at: 3_000, archive: true, by_user: true, ..Default::default() })));
        assert!(s.hand_over("a", "b", false, 3_100));
        assert!(s.done_after_of("a").is_none() && s.done_after_of("b").is_some());
        s.set_archived("b", true, 3_200, false);
        assert!(s.done_after_of("b").is_none());
    }
}
