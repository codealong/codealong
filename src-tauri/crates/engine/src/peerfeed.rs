//! What a device tells the devices it's linked with about itself (peers.rs): its name, and its board's
//! worktrees, sessions and plan usage, cut from each board the engine publishes as barfeed.rs
//! cuts the bar's, its PR list for a device that knows PRs (`pr_cards`), the schedules it shares
//! for a machine that keeps them (schedules/machines.rs `outgoing`), and its bots for a device that
//! keeps them (`bot_cards`). Only what changed
//! goes out: each worktree is hashed, and a feed carries the ones that changed and the ids of the
//! ones that left; the PR list goes again, whole, when it changed. What only works on this device stays here:
//! open targets, process ids, preview URLs, and resume and attach commands.
//!
//! The receiving device keeps a `Replica` of each linked device's feed, and hands its windows the
//! worktrees with `@<short>:` in front of every lane id and session key (`for_windows`), so a
//! click on one goes back to the device it's on and no id from there is taken for one here, and
//! the sessions its PR list says worked on each PR, the same way (`pr_sessions_for_windows`).
//!
//! The feed's messages and the replica are in codealong-peer (peer/src/feed.rs), which apps that
//! only watch share; this file has the sending side.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};

use serde::Serialize;

pub use codealong_peer::feed::{remote_key, split_remote, DeviceInfo, DueTodo, FeedMsg, QueueSettings, Replica};
use codealong_peer::bots::{BotCard, BotEnded, BotPast};
use codealong_peer::pr::{PrAsked, PrCard};
use codealong_peer::schedules::Shared;

use crate::model::{Board, DeviceTag, Harness, Lane, PrSession, Usage};

/// What a device shares, cut from one board, with each part's hash worked out once for every
/// connection it goes to.
#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub generated_at: i64,
    pub device: DeviceInfo,
    pub lanes: Vec<Lane>,
    pub usage: Vec<Usage>,
    pub prs: Vec<PrCard>,
    pub schedules: Shared,
    lane_hashes: Vec<u64>,
    /// Each lane's sessions' hashes, in order, for a device that takes only the ones that changed
    /// (`proto::SESSIONS`).
    session_hashes: Vec<Vec<u64>>,
    device_hash: u64,
    usage_hash: u64,
    prs_hash: u64,
    schedules_hash: u64,
    /// Per-lane count of archived own sessions for peers advertising `proto::ARCHIVED`.
    archived_counts: BTreeMap<String, usize>,
    archived_counts_hash: u64,
    /// Monotonic revision of the sender's archived index (`Board::archived_rev`).
    archived_rev: u64,
    /// Boundary-veiled live-only snapshot for untrusted linked Macs advertising `proto::ARCHIVED`.
    pub(super) veiled: Option<Box<Snapshot>>,
    /// Snapshot with archived sessions reinserted inline in `lanes`, for trusted watching devices
    /// (phones/tablets) that do NOT advertise `proto::ARCHIVED`.
    /// Retire once `codealong_peer::client::Client` (iPhone) advertises `proto::ARCHIVED`.
    with_archived: Option<Box<Snapshot>>,
    /// Snapshot with boundary-veiled archived sessions reinserted inline in `lanes`, for older
    /// untrusted Macs that do NOT advertise `proto::ARCHIVED`.
    /// Retire after v0.40 once linked Macs advertise `proto::ARCHIVED`.
    with_archived_veiled: Option<Box<Snapshot>>,
    /// Filtered views for devices that don't know newer harnesses: without Aside (knows Cursor),
    /// and without any gated harness (before Cursor). Built only when the snapshot has such rows.
    /// Retire once linked Macs and phones are past v0.39.
    without_aside: Option<Box<Snapshot>>,
    older: Option<Box<Snapshot>>,
    /// The bots, for a device that keeps them: the snapshot's own, which `Outbox::next` reads off
    /// the one it's given, its views above leaving them out.
    bots: Bots,
}

/// The bots as a device that keeps them is told of them (`proto::BOTS`): as they are, for your
/// phone, and for another machine with what a boundary group keeps from it cut (`bots::veil`),
/// where there are boundary groups.
#[derive(Clone, Debug, Default)]
struct Bots {
    cards: Vec<BotCard>,
    hash: u64,
    veiled: Option<(Vec<BotCard>, u64)>,
}

fn filter_snapshot(snap: &Snapshot, keep: impl Fn(Harness) -> bool) -> Option<Box<Snapshot>> {
    let drops = snap.lanes.iter().any(|l| l.sessions.iter().any(|s| !keep(s.harness))) || snap.usage.iter().any(|u| !keep(u.harness));
    drops.then(|| {
        let lanes: Vec<Lane> = snap.lanes.iter().map(|l| Lane { sessions: l.sessions.iter().filter(|s| keep(s.harness)).cloned().collect(), ..l.clone() }).collect();
        let usage: Vec<Usage> = snap.usage.iter().filter(|u| keep(u.harness)).cloned().collect();
        let session_hashes = lanes.iter().map(|l| l.sessions.iter().map(hash_of).collect()).collect();
        Box::new(Snapshot {
            generated_at: snap.generated_at,
            lane_hashes: lanes.iter().map(hash_of).collect(),
            session_hashes,
            device_hash: snap.device_hash,
            usage_hash: hash_of(&usage),
            device: snap.device.clone(),
            lanes,
            usage,
            prs: snap.prs.clone(),
            prs_hash: snap.prs_hash,
            schedules: snap.schedules.clone(),
            schedules_hash: snap.schedules_hash,
            archived_counts: snap.archived_counts.clone(),
            archived_counts_hash: snap.archived_counts_hash,
            archived_rev: snap.archived_rev,
            veiled: None,
            with_archived: None,
            with_archived_veiled: None,
            without_aside: None,
            older: None,
            bots: Bots::default(),
        })
    })
}

fn build_snapshot(
    generated_at: i64,
    device: DeviceInfo,
    lanes: Vec<Lane>,
    usage: Vec<Usage>,
    prs: Vec<PrCard>,
    schedules: Shared,
    archived_counts: BTreeMap<String, usize>,
    archived_rev: u64,
) -> Snapshot {
    let prs_hash = hash_of(&prs);
    let schedules_hash = hash_of(&schedules);
    let archived_counts_hash = hash_of(&archived_counts);
    let session_hashes = lanes.iter().map(|l| l.sessions.iter().map(hash_of).collect()).collect();
    let mut snap = Snapshot {
        generated_at,
        lane_hashes: lanes.iter().map(hash_of).collect(),
        session_hashes,
        device_hash: hash_of(&device),
        usage_hash: hash_of(&usage),
        device,
        lanes,
        usage,
        prs,
        prs_hash,
        schedules,
        schedules_hash,
        archived_counts,
        archived_counts_hash,
        archived_rev,
        veiled: None,
        with_archived: None,
        with_archived_veiled: None,
        without_aside: None,
        older: None,
        bots: Bots::default(),
    };
    snap.without_aside = filter_snapshot(&snap, |h| crate::harness::adapter(h).peer_capability() != Some(codealong_peer::proto::ASIDE));
    snap.older = filter_snapshot(&snap, reads_everywhere);
    snap
}

pub fn snapshot(board: &Board, device: DeviceInfo) -> Snapshot {
    snapshot_with_archived_mode(board, &crate::archived::ArchivedIndex::default(), device, false)
}

/// Builds a peer snapshot from an atomic `(Board, ArchivedIndex)` pair, including the inline
/// `with_archived` fallback for older peers (both trusted and veiled views).
pub fn snapshot_with_archived(board: &Board, archived: &crate::archived::ArchivedIndex, device: DeviceInfo) -> Snapshot {
    snapshot_with_archived_for(board, archived, device, true, true, true, crate::config::current().ok().as_deref())
}

/// Builds a peer snapshot from an atomic `(Board, ArchivedIndex)` pair:
/// - Peers advertising `proto::ARCHIVED` receive live-only `lanes`, precomputed per-lane
///   `archived_counts`, and `board.archived_rev`.
/// - When `needs_inline` is true, builds both trusted and veiled inline snapshots.
pub fn snapshot_with_archived_mode(board: &Board, archived: &crate::archived::ArchivedIndex, device: DeviceInfo, needs_inline: bool) -> Snapshot {
    snapshot_with_archived_for(board, archived, device, true, needs_inline, needs_inline, crate::config::current().ok().as_deref())
}

/// Builds a peer snapshot from an atomic `(Board, ArchivedIndex)` pair with separate views for
/// untrusted current Macs (`needs_veiled_live`, live-only boundary-veiled), trusted legacy
/// watchers (`needs_inline_trusted`, unveiled inline archives), and untrusted legacy desktops
/// (`needs_inline_veiled`, boundary-veiled inline archives). Fails closed if `cfg` is `None`.
pub fn snapshot_with_archived_for(
    board: &Board,
    archived: &crate::archived::ArchivedIndex,
    device: DeviceInfo,
    needs_veiled_live: bool,
    needs_inline_trusted: bool,
    needs_inline_veiled: bool,
    cfg: Option<&crate::config::Config>,
) -> Snapshot {
    let mut lanes: Vec<Lane> = board.lanes.iter().map(shareable).collect();
    for s in lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()) {
        s.pin = board.pinned.iter().position(|k| *k == s.key).map(|i| i as u32);
    }
    let usage = board.usage.clone();
    let prs = pr_cards(board);
    let schedules = board.shared_schedules.clone();
    let archived_counts = archived.lane_counts().clone();
    let archived_rev = board.archived_rev;
    let outsider = crate::boundary::Reader { account: String::new(), qualifies: false };
    // Another machine's agents are in no incognito group here, so one is kept as a boundary's is.
    let kept = |s: &crate::model::Session| s.incognito.is_some() || cfg.map_or(true, |c| !crate::boundary::may_read(c, Some(&outsider), &s.account));
    let has_boundaries = cfg.is_none_or(crate::boundary::any);
    let keeps_any = has_boundaries || lanes.iter().flat_map(|l| &l.sessions).chain(archived.iter().map(|(_, s)| s)).any(|s| s.incognito.is_some());

    let mut snap = build_snapshot(
        board.generated_at,
        device.clone(),
        lanes.clone(),
        usage.clone(),
        prs.clone(),
        schedules.clone(),
        archived_counts.clone(),
        archived_rev,
    );

    // A reviewer's questions and answers for you (`SharedReview::asks`) are its session's words, as
    // what the session says is.
    let veil_asks = || {
        let mut out = prs.clone();
        // Another computer works out what asks it there, so what asks you here is your phone's alone.
        out.iter_mut().for_each(|p| p.asked = None);
        for r in out.iter_mut().filter_map(|p| p.shared_review.as_mut()) {
            r.asks = r.asks.take().filter(|a| cfg.is_some_and(|c| a.session.as_deref().and_then(crate::boundary::account_of_key).is_some_and(|of| crate::boundary::may_read(c, Some(&outsider), of))));
        }
        out
    };

    let veil_live = || {
        let mut out_lanes = lanes.clone();
        for l in &mut out_lanes {
            l.detail = None;
            for s in &mut l.sessions {
                if kept(s) {
                    crate::boundary::veil(s);
                }
            }
        }
        out_lanes
    };

    if needs_veiled_live && keeps_any {
        snap.veiled = Some(Box::new(build_snapshot(
            board.generated_at,
            device.clone(),
            veil_live(),
            usage.clone(),
            veil_asks(),
            schedules.clone(),
            archived_counts,
            archived_rev,
        )));
    }

    let build_inline = |veil_untrusted: bool| {
        let apply_veil = veil_untrusted && keeps_any;
        let mut out_lanes = if apply_veil { veil_live() } else { lanes.clone() };
        let mut by_lane: HashMap<String, usize> = out_lanes.iter().enumerate().map(|(i, l)| (l.id.clone(), i)).collect();
        let mut seen_keys: Vec<HashSet<String>> = out_lanes.iter().map(|l| l.sessions.iter().map(|s| s.key.clone()).collect()).collect();
        for (lane, s) in archived.iter() {
            let mut s = shareable_session(s);
            if apply_veil && kept(&s) {
                crate::boundary::veil(&mut s);
            }
            s.pin = board.pinned.iter().position(|k| *k == s.key).map(|i| i as u32);
            if let Some(&idx) = by_lane.get(&lane.id) {
                if seen_keys[idx].insert(s.key.clone()) {
                    out_lanes[idx].sessions.push(s);
                }
            } else {
                let mut added = shareable(lane);
                if apply_veil {
                    added.detail = None;
                }
                let mut keys = HashSet::with_capacity(1);
                keys.insert(s.key.clone());
                added.sessions = vec![s];
                by_lane.insert(added.id.clone(), out_lanes.len());
                out_lanes.push(added);
                seen_keys.push(keys);
            }
        }
        Box::new(build_snapshot(
            board.generated_at,
            device.clone(),
            out_lanes,
            usage.clone(),
            if apply_veil { veil_asks() } else { prs.clone() },
            schedules.clone(),
            BTreeMap::new(),
            0,
        ))
    };

    if needs_inline_trusted && !archived.is_empty() {
        snap.with_archived = Some(build_inline(false));
    }
    if needs_inline_veiled && (!archived.is_empty() || keeps_any) {
        snap.with_archived_veiled = Some(build_inline(true));
    }
    snap.bots = bots_of(board, cfg, has_boundaries);
    snap
}

/// The bots another device is told of, as they are and, where there are boundary groups, as
/// another machine is told of them: what a group keeps from one outside it (its status line, its
/// question, its earlier sessions) cut, as from a reader outside every group. With no settings to
/// say what a group keeps out, all of it is.
fn bots_of(board: &Board, cfg: Option<&crate::config::Config>, has_boundaries: bool) -> Bots {
    let cards = bot_cards(&board.bots);
    let veiled = has_boundaries.then(|| {
        let mut items = board.bots.clone();
        match cfg {
            Some(c) => {
                let outside = crate::boundary::Reader { account: String::new(), qualifies: false };
                // Asked before the veil, which clears what says where its sessions ran.
                let kept_out: Vec<bool> = items.iter().map(|i| crate::bots::kept_out(c, &outside, i)).collect();
                crate::bots::veil(c, Some(&outside), &mut items);
                items.iter_mut().zip(kept_out).filter(|(_, out)| *out).for_each(|(i, _)| i.past.clear());
            }
            None => items.iter_mut().for_each(|i| {
                i.status = None;
                i.asks.clear();
                i.past.clear();
                i.carried.clear();
                i.bot.takes.clear();
            }),
        }
        let cards = bot_cards(&items);
        let hash = hash_of(&cards);
        (cards, hash)
    });
    Bots { hash: hash_of(&cards), cards, veiled }
}

/// The bots another device is told of, each cut down to a card: who it is, what it's at and the
/// latest of its earlier sessions (as many as the windows offer, `bots::PAST`), not its settings,
/// schedules and runs, which only its Mac's windows show (of its schedules, only how many wake it).
pub fn bot_cards(items: &[crate::bots::Item]) -> Vec<BotCard> {
    items
        .iter()
        .filter(|i| i.bot.archived_at.is_none())
        .map(|i| BotCard {
            id: i.bot.id.clone(),
            slug: i.bot.slug.clone(),
            name: i.bot.name.clone(),
            takes: Some(i.bot.takes.trim()).filter(|t| !t.is_empty()).map(str::to_string),
            emoji: Some(i.bot.emoji.trim()).filter(|e| !e.is_empty()).map(str::to_string),
            face: i.face.clone(),
            status: i.status.clone(),
            ask: i.asks.first().cloned(),
            asks: i.asks.clone(),
            paused: i.bot.paused,
            starting: i.starting,
            waiting: u32::try_from(i.waiting).unwrap_or(u32::MAX),
            next_at: i.next_at,
            schedules: u32::try_from(i.triggers.len()).unwrap_or(u32::MAX),
            session: i.session.clone(),
            kept: i.kept.clone(),
            n: i.n,
            since: i.since,
            carried: i.carried.clone(),
            past: i.past.iter().take(codealong_peer::bots::PAST).map(bot_past).collect(),
            problem: i.problem.clone(),
            said: i.said,
            wrote: i.wrote,
            project: i.project.clone(),
            worktree: i.worktree.clone(),
        })
        .collect()
}

/// One of a bot's earlier sessions, as its card lists it.
fn bot_past(p: &crate::schedules::PastSession) -> BotPast {
    use crate::schedules::Ended;
    let ended = match p.ended {
        // One grown past the context cap (`PastSession::full`) too: your other devices' cards have
        // no word of their own for it, and it went on as long as a bot's session is let to.
        Ended::Stale => BotEnded::Stale,
        Ended::Fresh => BotEnded::Fresh,
        Ended::Done => BotEnded::Done,
        Ended::Gone => BotEnded::Gone,
    };
    BotPast { key: p.key.clone(), n: p.n, from: p.from, to: p.to, ended }
}

/// What waits on you here and in what order (`[queue]`), for a phone's own list of it.
pub fn queue_settings(board: &Board) -> QueueSettings {
    let due = board.todo_queue.due.iter().map(|t| DueTodo { id: t.id.clone(), title: t.title.clone(), project: t.project.clone(), due: t.due.clone(), since: t.since }).collect();
    QueueSettings { order: board.queue.kinds(), due, newest_first: board.queue.newest_first }
}

/// The PRs another device is told of: the open ones, and ones merged or closed in the last day,
/// as the PRs view lists them, each cut down to a card. Whether one waits on your review is the
/// board's own rule (`PrItem::waits_on_review`).
pub fn pr_cards(board: &Board) -> Vec<PrCard> {
    let since = board.generated_at - 24 * 3600 * 1000;
    board
        .prs
        .iter()
        .filter(|p| p.state.is_open() || p.merged_at.or(p.closed_at).is_some_and(|t| t >= since))
        .map(|p| {
            // Non-primary `via_helper` parents go apart from `sessions`, so an older Mac's
            // `working_elsewhere` doesn't take a busy parent or bot as at work on its helper's PR.
            let (worked, parents): (Vec<_>, Vec<_>) = p.sessions.iter().partition(|s| !s.via_helper || p.primary.as_deref() == Some(s.key.as_str()));
            (p, worked, parents)
        })
        .map(|(p, worked, parents)| PrCard {
            key: p.key.clone(),
            repo: p.repo_slug.clone(),
            project: p.project.clone(),
            number: p.number,
            title: p.title.clone(),
            url: p.url.clone(),
            state: p.state,
            author: p.author.clone(),
            mine: p.mine,
            waits: p.waits_on_review(),
            waits_to_merge: p.waits_on_merge() && !p.waits_on_review(),
            review_first: p.review_first,
            review_requested: p.review_requested,
            requested_by: p.questions().next().map(crate::model::TeamAsk::asker).or_else(|| p.requested_by.clone()),
            requested_at: p.questions().next().map(|_| p.waits_since()).or(p.requested_at),
            snoozed_until: p.snoozed_until,
            snoozed_wake: p.snoozed_wake,
            pinned: board.pinned_prs.contains(&p.key),
            head: p.head.clone(),
            base: p.base.clone(),
            checks: p.checks.clone(),
            merge: p.merge,
            additions: p.additions,
            deletions: p.deletions,
            changed_files: p.changed_files,
            created_at: p.created_at,
            updated_at: p.updated_at,
            merged_at: p.merged_at,
            closed_at: p.closed_at,
            sessions: worked.iter().map(|s| s.key.clone()).collect(),
            session_lanes: worked.iter().map(|s| s.lane.clone()).collect(),
            helper_parents: parents.iter().map(|s| s.key.clone()).collect(),
            helper_parent_lanes: parents.iter().map(|s| s.lane.clone()).collect(),
            primary: p.primary.clone(),
            primary_by: p.primary_by,
            labels: p.labels.clone(),
            // Only this machine's own review: another's shows here as that one's (autoreview.rs
            // `reviewer_of`), and each machine goes by what the others did themselves.
            auto_review: p.auto_review.as_ref().filter(|r| r.machine.is_none()).map(auto_review_card),
            shared_review: Some(p.shared_review.clone()),
            turn: p.turn.clone(),
            bot: board.pr_bots.get(&p.key).cloned(),
            // By whose session the reviewer's words are is this machine's own to know.
            // A phone says who suggests the answers by `agent` alone, so a teammate's agent goes there.
            asked: p.asked.clone().map(|a| PrAsked { session: None, agent: a.agent.or_else(|| Some(a.from.as_ref()?.name.clone())), ..a }),
        })
        .collect()
}

/// A PR's automatic review as another device is told of it.
fn auto_review_card(r: &crate::model::AutoReview) -> codealong_peer::pr::AutoReview {
    use crate::model::ReviewStage as S;
    use codealong_peer::pr::ReviewStage;
    let stage = match r.stage {
        S::Queued => ReviewStage::Queued,
        S::Reviewing => ReviewStage::Reviewing,
        S::Posted => ReviewStage::Posted,
        S::Drafted => ReviewStage::Drafted,
        S::Kept => ReviewStage::Kept,
        S::Skipped => ReviewStage::Skipped,
        S::Failed => ReviewStage::Failed,
    };
    codealong_peer::pr::AutoReview { stage, head: r.head.clone(), suggests: r.suggests.map(Into::into), submitted: r.submitted.map(Into::into), at: r.at, approves: r.approves.clone(), holds: r.holds }
}

/// Whether every device's build reads the harness: the ones there were before a device's hello
/// said which it knows (`proto::KNOWS`). A harness with a `peer_capability` goes only to a
/// device that says it: in a feed or an answer to one from before, it would lose that device the
/// whole message.
pub fn reads_everywhere(h: Harness) -> bool {
    crate::harness::adapter(h).peer_capability().is_none()
}

/// Whether a device whose hello said `knows` reads harness `h`.
pub fn harness_known(h: Harness, knows: &[String]) -> bool {
    crate::harness::adapter(h).peer_capability().is_none_or(|cap| knows.iter().any(|k| k == cap))
}

/// Whether a device whose hello said `knows` reads every harness.
pub fn knows_every_harness(knows: &[String]) -> bool {
    crate::harness::all().all(|a| a.peer_capability().is_none_or(|cap| knows.iter().any(|k| k == cap)))
}

/// An answer for a device whose hello said `knows`, without the sessions and accounts of
/// harnesses it can't read (`harness_known`).
pub fn for_knows(v: &mut serde_json::Value, knows: &[String]) {
    use serde_json::Value;
    let harness_unknown = |obj: &Value| obj.get("harness").and_then(Value::as_str).is_some_and(|h| crate::config::HARNESSES.contains(&h) && !harness_known(Harness::from_config(h), knows));
    let unknown = |v: &Value| harness_unknown(v) || v.get("session").is_some_and(harness_unknown);
    match v {
        Value::Array(items) => {
            items.retain(|item| !unknown(item));
            items.iter_mut().for_each(|i| for_knows(i, knows));
        }
        Value::Object(fields) => fields.values_mut().for_each(|i| for_knows(i, knows)),
        _ => {}
    }
}

/// An answer for a device from before Cursor (`for_knows` with no gated harnesses known).
#[cfg(test)]
pub fn for_older(v: &mut serde_json::Value) {
    for_knows(v, &[]);
}

/// A conversation's page for a device from before `proto::PEER_ITEMS`, which would show another
/// session's message as the agent's own words: each as the note the builds before sent of it, its
/// first line under who it's from.
pub fn peer_items_as_notes(page: &mut serde_json::Value) {
    use serde_json::Value;
    let Some(items) = page.get_mut("items").and_then(Value::as_array_mut) else { return };
    for it in items.iter_mut().filter(|it| it.get("kind").and_then(Value::as_str) == Some("peer")) {
        let from = it.as_object_mut().and_then(|o| o.remove("from")).and_then(|f| f.as_str().map(|f| format!(", “{f}”"))).unwrap_or_default();
        let said = crate::util::one_line(it.get("text").and_then(Value::as_str).unwrap_or_default(), 200);
        it["kind"] = "note".into();
        it["text"] = format!("{}{from}: {said}", crate::send::FROM_ANOTHER_SESSION).into();
    }
}

/// A bot's conversation page for a device from before `proto::BOT_ASKS`, which can't deserialize
/// `BotEntryKind::Dismiss` and reads only `text` + `choices` on `ask` entries.
pub fn bot_conversation_for_older(page: &mut serde_json::Value) {
    use serde_json::Value;
    let Some(entries) = page.get_mut("entries").and_then(Value::as_array_mut) else { return };
    entries.retain(|e| e.get("kind").and_then(Value::as_str) != Some("dismiss"));
    for e in entries.iter_mut().filter(|e| e.get("kind").and_then(Value::as_str) == Some("ask")) {
        let text_empty = e.get("text").and_then(Value::as_str).is_none_or(|s| s.trim().is_empty());
        if text_empty {
            let fallback = e
                .get("title")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .or_else(|| e.pointer("/questions/0/question").and_then(Value::as_str).filter(|s| !s.trim().is_empty()))
                .map(str::to_string);
            if let Some(t) = fallback {
                e["text"] = t.into();
            }
        }
        let choices_empty = e.get("choices").and_then(Value::as_array).is_none_or(Vec::is_empty);
        if choices_empty {
            let labels: Vec<Value> = e
                .pointer("/questions/0/options")
                .and_then(Value::as_array)
                .map(|opts| opts.iter().filter_map(|o| o.get("label").and_then(Value::as_str)).map(|s| Value::String(s.to_string())).collect())
                .unwrap_or_default();
            if !labels.is_empty() {
                e["choices"] = Value::Array(labels);
            }
        }
    }
}

fn shareable_session(s: &crate::model::Session) -> crate::model::Session {
    let mut s = s.clone();
    s.pid = None;
    s.resume_command = None;
    s.attach_command = None;
    s.open_target = String::new();
    s.no_open = false;
    s.app_account = false;
    if let Some(app) = &mut s.host_app {
        app.openable = false;
    }
    s
}

/// A lane as another device may see it: nothing that only works here.
pub fn shareable(lane: &Lane) -> Lane {
    let mut l = lane.clone();
    l.targets.clear();
    l.default_target = None;
    // Its URL opens here: localhost, or a name a proxy on this Mac serves.
    l.preview = None;
    for s in &mut l.sessions {
        *s = shareable_session(s);
    }
    l
}

/// An archived entry as another device may see it (`api::ARCHIVED_SESSIONS`): strips local-only
/// fields and attaches its pin rank.
pub fn shareable_entry(entry: &crate::archived::ArchivedEntry, pinned: &[String]) -> crate::archived::ArchivedEntry {
    let lane = shareable(&entry.lane);
    let mut session = shareable_session(&entry.session);
    session.pin = pinned.iter().position(|k| *k == session.key).map(|i| i as u32);
    crate::archived::ArchivedEntry { lane, session }
}

fn hash_of<T: Serialize>(v: &T) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_vec(v).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Sends a device's snapshots to one peer, a change at a time. There's one per connection, so a
/// new connection starts with everything.
#[derive(Default)]
pub struct Outbox {
    rev: u64,
    lanes: HashMap<String, u64>,
    device: Option<u64>,
    usage: Option<u64>,
    prs: Option<u64>,
    schedules: Option<u64>,
    bots: Option<u64>,
    archived_counts: Option<u64>,
    archived_rev: Option<u64>,
    /// The other device knows Cursor (`proto::CURSOR`) and Aside (`proto::ASIDE`): a device
    /// lacking either gets the snapshot without the harnesses it can't read.
    knows_cursor: bool,
    knows_aside: bool,
    /// The other device knows PRs (`proto::PRS`): it gets the PR list.
    knows_prs: bool,
    /// The other device keeps the schedules your machines share (`proto::SCHEDULES`).
    knows_schedules: bool,
    /// The other device keeps the bots (`proto::BOTS`).
    knows_bots: bool,
    /// It keeps a schedule's `once` (`proto::SCHEDULES_ONCE`); one from before gets none that runs
    /// once (`schedules::for_peer`).
    knows_once: bool,
    /// It runs command-only schedules (`proto::SCHEDULES_COMMAND`); one from before gets none
    /// (`schedules::for_peer`).
    knows_command: bool,
    /// It runs schedules on spare usage (`proto::SCHEDULES_SPARE`); one from before gets none
    /// (`schedules::for_peer`).
    knows_spare: bool,
    /// It runs no shared schedule whose shell commands wait for you (`proto::SCHEDULES_ASK`); one
    /// from before gets none (`schedules::for_peer`).
    knows_ask: bool,
    /// The other device draws emblems as emoji and pictures (`proto::EMBLEM_PICTURES`); one from
    /// before gets none.
    knows_emblems: bool,
    /// The other device takes a lane with only its sessions that changed (`proto::SESSIONS`).
    knows_sessions: bool,
    /// The other device queries archived sessions on demand (`proto::ARCHIVED`), so archived rows
    /// stay off live `lanes` and only per-lane `archived_counts` go on the feed.
    knows_archived: bool,
    /// True for trusted watching devices (phones/tablets) that receive unveiled inline archives
    /// when lacking `proto::ARCHIVED`; false for linked Macs, which receive veiled inline archives.
    trusted: bool,
    /// Each session's hash in the lanes whose sessions the other device's copy has as they were
    /// sent, by lane and key: the lanes it was sent whole on this connection, or has as they are
    /// now. A lane it has some other way is sent whole once.
    sessions: HashMap<String, HashMap<String, u64>>,
}

impl Outbox {
    /// The outbox for a device whose hello said `knows` (defaults to untrusted / veiled inline
    /// archives; pass `trusted = true` via `for_device_trusted` for linked phones/tablets).
    pub fn for_device(knows: &[String]) -> Outbox {
        Self::for_device_trusted(knows, false)
    }

    pub fn for_device_trusted(knows: &[String], trusted: bool) -> Outbox {
        let says = |word: &str| knows.iter().any(|k| k == word);
        Outbox {
            knows_cursor: says(codealong_peer::proto::CURSOR),
            knows_aside: says(codealong_peer::proto::ASIDE),
            knows_prs: says(codealong_peer::proto::PRS),
            knows_schedules: says(codealong_peer::proto::SCHEDULES),
            knows_bots: says(codealong_peer::proto::BOTS),
            knows_once: says(codealong_peer::proto::SCHEDULES_ONCE),
            knows_command: says(codealong_peer::proto::SCHEDULES_COMMAND),
            knows_spare: says(codealong_peer::proto::SCHEDULES_SPARE),
            knows_ask: says(codealong_peer::proto::SCHEDULES_ASK),
            knows_emblems: says(codealong_peer::proto::EMBLEM_PICTURES),
            knows_sessions: says(codealong_peer::proto::SESSIONS),
            knows_archived: says(codealong_peer::proto::ARCHIVED),
            trusted,
            ..Outbox::default()
        }
    }

    pub fn set_trusted(&mut self, trusted: bool) {
        self.trusted = trusted;
    }

    /// Starts over, so the next feed carries everything, for the same device.
    pub fn restart(&mut self) {
        *self = Outbox { knows_cursor: self.knows_cursor, knows_aside: self.knows_aside, knows_prs: self.knows_prs, knows_schedules: self.knows_schedules, knows_bots: self.knows_bots, knows_once: self.knows_once, knows_command: self.knows_command, knows_spare: self.knows_spare, knows_ask: self.knows_ask, knows_emblems: self.knows_emblems, knows_sessions: self.knows_sessions, knows_archived: self.knows_archived, trusted: self.trusted, ..Outbox::default() };
    }

    /// Picks up where the other device's copy leaves off (`Msg::Have`): the lanes it has, by the
    /// hashes this device sent it, so the next feed carries only the lanes that changed since and
    /// the ids of those that left, not everything. Only before anything went out on this
    /// connection: after that, the other device's copy is this outbox's own.
    pub fn resume(&mut self, have: HashMap<String, u64>) {
        if self.rev == 0 {
            self.lanes = have;
            self.rev = 1;
        }
    }

    /// What to send for `snap`, or None when nothing changed since the last feed.
    pub fn next(&mut self, snap: &Snapshot) -> Option<FeedMsg> {
        let bots = self.bots_of(&snap.bots);
        let base = if self.knows_archived {
            if self.trusted { snap } else { snap.veiled.as_deref().unwrap_or(snap) }
        } else if self.trusted {
            snap.with_archived.as_deref().unwrap_or(snap)
        } else {
            snap.with_archived_veiled.as_deref().unwrap_or(snap)
        };
        let snap = match (self.knows_cursor, self.knows_aside) {
            (true, true) => base,
            (true, false) => base.without_aside.as_deref().unwrap_or(base),
            (false, _) => base.older.as_deref().unwrap_or(base),
        };
        let full = self.rev == 0;
        let mut msg = FeedMsg { full, generated_at: snap.generated_at, archived_on_demand: self.knows_archived, bots, ..Default::default() };
        if full || self.device != Some(snap.device_hash) {
            let mut device = snap.device.clone();
            // Another machine has todos of its own, and what a todo here says may not be for it.
            if let Some(queue) = device.queue.as_mut().filter(|_| !self.trusted) {
                queue.due.clear();
            }
            msg.device = Some(device);
            self.device = Some(snap.device_hash);
        }
        if full || self.usage != Some(snap.usage_hash) {
            msg.usage = Some(snap.usage.clone());
            self.usage = Some(snap.usage_hash);
        }
        // A new connection, resumed or not, starts with the whole list: its other side's copy
        // could be any age. While this machine's first GitHub poll is still running, omit `prs`
        // so peers keep what they cached from before a restart instead of seeing an empty or
        // partial startup list.
        if self.knows_prs && !snap.device.prs_loading && self.prs != Some(snap.prs_hash) {
            msg.prs = Some(snap.prs.clone());
            self.prs = Some(snap.prs_hash);
        }
        if self.knows_schedules && self.schedules != Some(snap.schedules_hash) {
            msg.schedules = Some(codealong_peer::schedules::for_peer(&snap.schedules, self.knows_once, self.knows_command, self.knows_spare, self.knows_ask));
            self.schedules = Some(snap.schedules_hash);
        }
        if self.knows_archived && (full || self.archived_counts != Some(snap.archived_counts_hash)) {
            msg.archived_counts = Some(snap.archived_counts.clone());
            self.archived_counts = Some(snap.archived_counts_hash);
        }
        if self.knows_archived && (full || self.archived_rev != Some(snap.archived_rev)) {
            msg.archived_rev = Some(snap.archived_rev);
            self.archived_rev = Some(snap.archived_rev);
        }
        let mut here: HashSet<&str> = HashSet::new();
        for (i, (lane, h)) in snap.lanes.iter().zip(&snap.lane_hashes).enumerate() {
            here.insert(&lane.id);
            // Each session's hash by its key, where the other device can be sent only the ones that
            // changed: two sessions with one key couldn't be told apart.
            let hashes: Option<HashMap<String, u64>> = snap
                .session_hashes
                .get(i)
                .filter(|_| self.knows_sessions && self.knows_emblems)
                .map(|hashes| lane.sessions.iter().map(|s| s.key.clone()).zip(hashes.iter().copied()).collect::<HashMap<_, _>>())
                .filter(|by_key| by_key.len() == lane.sessions.len());
            let unchanged = self.lanes.get(&lane.id) == Some(h);
            if !unchanged {
                let mut sent = lane.clone();
                if !self.knows_emblems {
                    sent.sessions.iter_mut().for_each(|s| s.emblem = None);
                }
                if let (Some(now), Some(had)) = (&hashes, self.sessions.get(&lane.id)) {
                    msg.keys.insert(lane.id.clone(), lane.sessions.iter().map(|s| s.key.clone()).collect());
                    sent.sessions.retain(|s| had.get(&s.key) != now.get(&s.key));
                }
                msg.lanes.push(sent);
                msg.hashes.insert(lane.id.clone(), *h);
                self.lanes.insert(lane.id.clone(), *h);
            }
            // A lane it was just sent, or has as it is now (a resumed feed's), it has session by
            // session.
            match hashes {
                Some(now) if !unchanged || !self.sessions.contains_key(&lane.id) => {
                    self.sessions.insert(lane.id.clone(), now);
                }
                Some(_) => {}
                None => {
                    self.sessions.remove(&lane.id);
                }
            }
        }
        let gone: Vec<String> = self.lanes.keys().filter(|id| !here.contains(id.as_str())).cloned().collect();
        for id in &gone {
            self.lanes.remove(id);
            self.sessions.remove(id);
        }
        if !full {
            msg.gone = gone;
            if msg.device.is_none()
                && msg.usage.is_none()
                && msg.prs.is_none()
                && msg.schedules.is_none()
                && msg.bots.is_none()
                && msg.archived_counts.is_none()
                && msg.archived_rev.is_none()
                && msg.lanes.is_empty()
                && msg.gone.is_empty()
            {
                return None;
            }
        }
        self.rev += 1;
        msg.rev = self.rev;
        Some(msg)
    }

    /// The bots, whole, for a device that keeps them, when they changed since it was last told:
    /// as a boundary group lets another machine have them, and without their pictures for a device
    /// that draws none (`proto::EMBLEM_PICTURES`). A new connection, resumed or not, starts with
    /// them all, as with the PR list.
    fn bots_of(&mut self, bots: &Bots) -> Option<Vec<BotCard>> {
        if !self.knows_bots {
            return None;
        }
        let (cards, hash) = match &bots.veiled {
            Some((cards, hash)) if !self.trusted => (cards, *hash),
            _ => (&bots.cards, bots.hash),
        };
        if self.bots == Some(hash) {
            return None;
        }
        self.bots = Some(hash);
        let mut cards = cards.clone();
        if !self.knows_emblems {
            cards.iter_mut().for_each(|c| c.face = None);
        }
        Some(cards)
    }
}

/// A feed as the perf log says it: its size, and its lanes, those with only the sessions that
/// changed in them (`FeedMsg::keys`) apart.
pub fn perf_line(to: &str, msg: &FeedMsg) -> String {
    let kb = serde_json::to_string(msg).map(|s| s.len()).unwrap_or(0) as f64 / 1024.0;
    let partial = msg.lanes.iter().filter(|l| msg.keys.contains_key(&l.id)).count();
    let sessions: usize = msg.lanes.iter().map(|l| l.sessions.len()).sum();
    let what = if msg.full { "whole" } else { "what changed" };
    format!("feed to {to}: {kb:.1} KB, {what}: {} lanes, {partial} of them with only their sessions that changed, {sessions} sessions", msg.lanes.len())
}

/// A session link in a bot post was written relative to its home machine.
pub fn qualify_about(short: &str, me: &str, about: &mut [String]) {
    for entry in about {
        let key = entry.strip_prefix("codealong://session/").unwrap_or(entry);
        if split_remote(key).is_some() || crate::boundary::account_of_key(key).is_some() {
            *entry = crate::bots::home::relative(key, short, me);
        }
    }
}

/// Expose only what the feed shared, scoped to the home machine even for same-named bots.
pub fn bots_for_windows(short: &str, me: &str, cards: &[BotCard], lanes: &[Lane]) -> Vec<crate::bots::Item> {
    use crate::bots::{Bot, Item};
    use crate::schedules::{Ended, PastSession};
    use codealong_peer::bots::BotEnded;
    let qualify = |key: &String| remote_key(short, key);
    let history = |key: &String| crate::bots::home::relative(key, short, me);
    cards.iter().map(|card| {
        let id = qualify(&card.id);
        let here = |l: &&Lane| l.device.as_ref().is_some_and(|d| d.short == short);
        let worktree_lane = card.worktree.as_ref().and_then(|key| lanes.iter().find(|l| l.id == qualify(key)));
        let lane = lanes.iter().filter(here).find(|l| l.sessions.iter().any(|s| s.bot.as_ref().is_some_and(|b| b.id == id && b.current)))
            .or(worktree_lane)
            .or_else(|| lanes.iter().filter(here).find(|l| card.project.as_ref().map_or(l.starts_chats, |p| p == &l.project)));
        let mut status = card.status.clone();
        if let Some(line) = status.as_mut().filter(|s| !s.session.is_empty()) { line.session = history(&line.session); }
        let bot = Bot { id, slug: card.slug.clone(), name: card.name.clone(), takes: card.takes.clone().unwrap_or_default(), emoji: card.emoji.clone().unwrap_or_default(), paused: card.paused, ..Default::default() };
        let past = card.past.iter().map(|p| PastSession {
            key: history(&p.key), n: p.n, from: p.from, to: p.to,
            ended: match p.ended { BotEnded::Fresh => Ended::Fresh, BotEnded::Stale => Ended::Stale, BotEnded::Done => Ended::Done, BotEnded::Gone => Ended::Gone },
            ..Default::default()
        }).collect();
        let mut asks = if card.asks.is_empty() { card.ask.iter().cloned().collect() } else { card.asks.clone() };
        for ask in &mut asks {
            if !ask.session.is_empty() { ask.session = history(&ask.session); }
            qualify_about(short, me, &mut ask.about);
        }
        Item {
            bot, past, asks, carried: card.carried.iter().map(history).collect(), n: card.n, since: card.since, waiting: card.waiting as usize, starting: card.starting,
            face: card.face.clone(), status, next_at: card.next_at, problem: card.problem.clone(), said: card.said, wrote: card.wrote,
            project: card.project.as_ref().map(|p| worktree_lane.or(lane).map_or_else(|| p.clone(), |l| l.project.clone())), worktree: lane.map(|l| l.id.clone()).or_else(|| card.worktree.as_ref().map(qualify)),
            session: card.session.as_ref().map(qualify), kept: card.kept.as_ref().map(qualify), ..Default::default()
        }
    }).collect()
}

fn rewrite_session_for_windows(short: &str, s: &mut crate::model::Session) {
    s.key = remote_key(short, &s.key);
    // A remote parent already names its own device. The window resolves its own prefix
    // and follows bot succession once it has both halves of the board.
    let qualify = |k: &str| if split_remote(k).is_some() { k.to_owned() } else { remote_key(short, k) };
    if let Some(bot) = &mut s.bot {
        bot.id = remote_key(short, &bot.id);
    }
    if let Some(o) = &mut s.origin {
        o.key = qualify(&o.key);
    }
    if let Some(p) = s.helper.as_mut().and_then(|h| h.parent.as_mut()) {
        *p = qualify(p);
    }
    // Its read as this Mac shows one, whatever an older Mac's held of it.
    if let Some(i) = s.insight.as_mut() {
        crate::insights::settle_put_off(i);
        if s.bot.is_some() {
            i.landing = None;
        }
    }
}

/// Prefixes a remote `ArchivedEntry` (from `api::ARCHIVED_SESSIONS`) with `@<short>:` and tags
/// its lane with `tag`, matching `for_windows`.
pub fn entry_for_windows(short: &str, tag: &DeviceTag, mut entry: crate::archived::ArchivedEntry) -> crate::archived::ArchivedEntry {
    entry.lane.id = remote_key(short, &entry.lane.id);
    entry.lane.device = Some(tag.clone());
    rewrite_session_for_windows(short, &mut entry.session);
    entry
}

/// Maps a linked device's per-lane archived counts into this device's project names (`map_lane`).
pub fn archived_counts_for_windows(replica: &Replica, map_lane: impl Fn(&mut Lane)) -> BTreeMap<String, usize> {
    if !replica.archived_on_demand || replica.archived_counts.is_empty() {
        return BTreeMap::new();
    }
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    for (lane_id, &count) in &replica.archived_counts {
        if count == 0 {
            continue;
        }
        let key = match replica.lanes.iter().find(|l| &l.id == lane_id) {
            Some(l) => {
                let mut mapped = crate::model::clone_lane_header(l);
                map_lane(&mut mapped);
                crate::archived::count_key(&mapped).to_string()
            }
            None => crate::board::ELSEWHERE.to_string(),
        };
        *out.entry(key).or_insert(0) += count;
    }
    out
}

/// Whether `q` can match any archived entry owned by linked device `short`.
pub fn query_matches_device(q: &crate::archived::ArchivedQuery, short: &str) -> bool {
    if q.active_pid == Some(true) || q.match_key.as_deref().is_some_and(|k| !k.trim().is_empty()) {
        return false;
    }
    let prefix = format!("@{short}:");
    let has_keys = q.keys.as_ref().is_some_and(|k| !k.is_empty());
    let has_origins = q.origin_keys.as_ref().is_some_and(|k| !k.is_empty());
    if has_keys || has_origins {
        return q.keys.as_deref().unwrap_or(&[]).iter().any(|k| k.starts_with(&prefix))
            || q.origin_keys.as_deref().unwrap_or(&[]).iter().any(|k| k.starts_with(&prefix));
    }
    if let Some(devs) = q.devices.as_ref().filter(|d| !d.is_empty()) {
        if !devs.iter().any(|d| d == short) {
            return false;
        }
    }
    if let Some(lanes) = q.lane_ids.as_ref().filter(|l| !l.is_empty()) {
        if !lanes.iter().any(|id| id.starts_with(&prefix)) {
            return false;
        }
    }
    true
}

/// Translates a local `ArchivedQuery` into the peer-local query to send to linked device `short`,
/// or `None` if `short` cannot have any matching archived entries (skipping the network call).
pub fn remote_archived_query(q: &crate::archived::ArchivedQuery, short: &str, replica: &Replica, map_lane: impl Fn(&mut Lane)) -> Option<crate::archived::ArchivedQuery> {
    if !query_matches_device(q, short) {
        return None;
    }
    let prefix = format!("@{short}:");
    let has_keys = q.keys.as_ref().is_some_and(|k| !k.is_empty());
    let has_origins = q.origin_keys.as_ref().is_some_and(|k| !k.is_empty());
    if has_keys || has_origins {
        let own_keys: Vec<String> = q.keys.as_deref().unwrap_or(&[]).iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect();
        let own_origins: Vec<String> = q.origin_keys.as_deref().unwrap_or(&[]).iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect();
        if own_keys.is_empty() && own_origins.is_empty() {
            return None;
        }
        return Some(crate::archived::ArchivedQuery {
            keys: (!own_keys.is_empty()).then_some(own_keys),
            origin_keys: (!own_origins.is_empty()).then_some(own_origins),
            ..Default::default()
        });
    }
    if replica.archived_on_demand && replica.archived_counts.values().copied().sum::<usize>() == 0 {
        return None;
    }
    let has_query = q.query.as_deref().is_some_and(|s| !s.trim().is_empty());
    let ranked = q.rank_project.as_deref().map(str::trim).is_some_and(|s| !s.is_empty()) && has_query;
    let mut lane_ids: Option<Vec<String>> = q.lane_ids.as_ref().filter(|l| !l.is_empty()).map(|ls| {
        ls.iter().filter_map(|id| id.strip_prefix(&prefix).map(str::to_string)).collect()
    });
    if !ranked {
        if let Some(proj) = q.project.as_deref().map(str::trim).filter(|p| !p.is_empty() && *p != "All projects") {
            let matching: Vec<String> = replica
                .lanes
                .iter()
                .filter(|l| {
                    let mut mapped = crate::model::clone_lane_header(l);
                    map_lane(&mut mapped);
                    crate::archived::matches_project(&mapped, Some(proj))
                })
                .filter(|l| lane_ids.as_ref().is_none_or(|want| want.iter().any(|id| id == &l.id)))
                .map(|l| l.id.clone())
                .collect();
            if matching.is_empty() {
                return None;
            }
            lane_ids = Some(matching);
        }
    }
    let preferred_lane_ids = if ranked {
        q.rank_project
            .as_deref()
            .map(str::trim)
            .filter(|p| !p.is_empty() && *p != "All projects")
            .map(|proj| {
                replica
                    .lanes
                    .iter()
                    .filter(|l| {
                        let mut mapped = crate::model::clone_lane_header(l);
                        map_lane(&mut mapped);
                        crate::archived::matches_project(&mapped, Some(proj))
                    })
                    .map(|l| l.id.clone())
                    .collect::<Vec<_>>()
            })
    } else {
        None
    };
    let lane_projects = if has_query {
        let mut mapped_projects: HashMap<String, String> = HashMap::new();
        for l in &replica.lanes {
            let mut mapped = crate::model::clone_lane_header(l);
            map_lane(&mut mapped);
            if mapped.project != l.project {
                mapped_projects.insert(l.id.clone(), mapped.project);
            }
        }
        (!mapped_projects.is_empty()).then_some(mapped_projects)
    } else {
        None
    };
    let said_keys: Option<Vec<String>> = q.said_keys.as_ref().map(|ks| ks.iter().filter_map(|k| k.strip_prefix(&prefix).map(str::to_string)).collect()).filter(|v: &Vec<String>| !v.is_empty());
    let said_scores: Option<HashMap<String, u8>> = q.said_scores.as_ref().map(|m| m.iter().filter_map(|(k, &v)| k.strip_prefix(&prefix).map(|own| (own.to_string(), v))).collect()).filter(|m: &HashMap<String, u8>| !m.is_empty());
    Some(crate::archived::ArchivedQuery {
        project: None,
        query: q.query.clone(),
        said_keys,
        said_scores,
        agents: q.agents.clone(),
        labels: q.labels.clone(),
        keys: None,
        origin_keys: None,
        helper_parents: None,
        lane_ids,
        devices: None,
        rank_project: ranked.then(|| "All projects".to_string()),
        rank_device: None,
        sort_by: q.sort_by,
        match_key: None,
        preferred_lane_ids,
        lane_projects,
        now: q.now,
        active_pid: None,
        sendable: q.sendable,
        cursor: crate::archived::cursor_for_source(q.cursor.as_deref(), Some(short)),
        limit: q.limit,
    })
}

/// Maps a raw `ArchivedPage` returned by linked device `short` into local `@<short>:` keys and
/// local projects (`map_lane`).
pub fn map_remote_archived_page(
    short: &str,
    tag: &DeviceTag,
    mut page: crate::archived::ArchivedPage,
    map_lane: impl Fn(&mut Lane),
) -> crate::archived::ArchivedPage {
    page.items = page
        .items
        .into_iter()
        .map(|e| {
            let mut e = entry_for_windows(short, tag, e);
            map_lane(&mut e.lane);
            e
        })
        .collect();
    page
}

/// Queries a linked device's archived sessions via `api::ARCHIVED_SESSIONS` and maps returned
/// entries into local `@<short>:` keys and local projects, propagating any RPC or decode error.
pub fn fetch_remote_archived(
    peers: &crate::peers::Peers,
    short: &str,
    tag: &DeviceTag,
    query: crate::archived::ArchivedQuery,
    map_lane: impl Fn(&mut Lane),
) -> Result<crate::archived::ArchivedPage, String> {
    let got = crate::actions::ask_device(peers, codealong_peer::api::ARCHIVED_SESSIONS, short, query);
    let page = got.and_then(crate::actions::typed::<crate::archived::ArchivedPage>)?;
    Ok(map_remote_archived_page(short, tag, page, map_lane))
}

/// Builds an immutable `ArchivedIndex` from a linked device's cached `Replica::lanes`, or `None`
/// if the replica contains no inline own archived sessions.
pub fn build_replica_archived_index(
    replica: &Replica,
    short: &str,
    tag: &DeviceTag,
    map_lane: impl Fn(&mut Lane),
) -> Option<crate::archived::ArchivedIndex> {
    if !replica.lanes.iter().any(|l| l.sessions.iter().any(|s| s.archived && s.visitor.is_none())) {
        return None;
    }
    let mut lanes = for_windows(short, tag, replica);
    for l in &mut lanes {
        map_lane(l);
    }
    Some(crate::archived::ArchivedIndex::from_board(&Board { lanes, ..Board::default() }))
}

/// Queries a cached replica's `ArchivedIndex` for linked device `short`, respecting device and
/// lane restrictions before running `idx.query`.
pub fn query_cached_archived_index(
    idx: &crate::archived::ArchivedIndex,
    short: &str,
    q: &crate::archived::ArchivedQuery,
) -> crate::archived::ArchivedPage {
    if !query_matches_device(q, short) {
        return crate::archived::ArchivedPage::default();
    }
    let mut local_q = q.clone();
    local_q.devices = None;
    local_q.rank_device = None;
    local_q.preferred_lane_ids = None;
    local_q.lane_projects = None;
    idx.query(&local_q)
}

/// Fallback archived query against a linked device's cached `Replica::lanes` (for older peers
/// that still include archived sessions inline in `FeedMsg::lanes` or when a peer is offline).
pub fn query_replica_archived(replica: &Replica, short: &str, tag: &DeviceTag, q: &crate::archived::ArchivedQuery, map_lane: impl Fn(&mut Lane)) -> crate::archived::ArchivedPage {
    if !query_matches_device(q, short) {
        return crate::archived::ArchivedPage::default();
    }
    let Some(idx) = build_replica_archived_index(replica, short, tag, map_lane) else {
        return crate::archived::ArchivedPage::default();
    };
    query_cached_archived_index(&idx, short, q)
}

/// A linked device's worktrees as this device's windows get them: every lane id and session key with
/// the device's short id in front, and each lane tagged with the device.
pub fn for_windows(short: &str, tag: &DeviceTag, replica: &Replica) -> Vec<Lane> {
    replica
        .lanes
        .iter()
        .map(|l| {
            let mut l = l.clone();
            l.id = remote_key(short, &l.id);
            l.device = Some(tag.clone());
            for s in &mut l.sessions {
                rewrite_session_for_windows(short, s);
            }
            l
        })
        .collect()
}

/// The sessions a linked device says worked on each PR it lists (`PrCard::sessions`), as this
/// device's windows get them: each with the device's short id in front of its key and of the
/// worktree it's listed under there (`PrCard::session_lanes`; from a Mac that doesn't say, its own
/// else one it visited: `board::home`), by the PR's key in lowercase, since two checkouts can spell
/// a repo differently. A PR of this device's shows them beside its own (src/boardLists.ts
/// `prRowOf`), and the device's primary session of it where this one has none. One its worktrees
/// no longer list is left out unless the peer serves archived sessions on demand
/// (`replica.archived_on_demand`), in which case archived sessions stay off `replica.lanes` while
/// their lane remains listed. The sessions listed only through a helper of theirs
/// (`PrCard::helper_parents`) come after, marked `via_helper` as that device's own board has them,
/// so the PR shows with a bot whose helper opened it without the bot's work counting as the PR's.
pub fn pr_sessions_for_windows(short: &str, replica: &Replica) -> Vec<(String, PrSession)> {
    let lists = |l: &&Lane, k: &str| l.sessions.iter().any(|s| s.key == k);
    let lane_of = move |said: Option<&String>, k: &str| {
        let said = said.and_then(|id| replica.lanes.iter().find(|l| &l.id == id && (replica.archived_on_demand || lists(l, k))));
        said.or_else(|| crate::board::home(&replica.lanes, k).map(|(l, _)| l))
    };
    // The engine says the two together (board.rs `pr_primary`); a Mac from before says neither.
    let primary = |p: &PrCard, k: &str| p.primary_by.filter(|_| p.primary.as_deref() == Some(k));
    let listed = move |p: &PrCard, k: &String, said: Option<&String>, via_helper: bool| lane_of(said, k).map(|lane| (p.key.to_lowercase(), PrSession { key: remote_key(short, k), lane: remote_key(short, &lane.id), pushes: 0, primary: primary(p, k), via_helper }));
    replica
        .prs
        .iter()
        .flat_map(|p| {
            let worked = p.sessions.iter().enumerate().filter_map(move |(i, k)| listed(p, k, p.session_lanes.get(i), false));
            let parents = p.helper_parents.iter().enumerate().filter_map(move |(i, k)| listed(p, k, p.helper_parent_lanes.get(i), true));
            worked.chain(parents)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Session, Status, Target};

    fn session(key: &str, status: Status) -> Session {
        Session {
            status,
            pid: Some(42),
            status_since: Some(1),
            last_activity: 1,
            last_prompt_at: 1,
            resume_command: Some("claude --resume x".into()),
            app_account: true,
            attach_command: Some("claude attach j".into()),
            ..crate::fixtures::session(key)
        }
    }

    fn lane(id: &str, sessions: Vec<Session>) -> Lane {
        let terminal = Target { id: "l|terminal".into(), icon: "t".into(), label: "Terminal".into(), detail: None, kbd: None, disabled: false, group: "lane".into() };
        Lane { callsign: "c".into(), targets: vec![terminal], default_target: Some("l|terminal".into()), ..crate::fixtures::lane(id, sessions) }
    }

    fn board(lanes: Vec<Lane>) -> Board {
        Board { lanes, ..Board::default() }
    }

    fn info(name: &str) -> DeviceInfo {
        DeviceInfo { name: name.into(), app: "0.1.0".into(), remote_control: false, loading: false, prs_loading: false, shares: None, offload_only: false, load: None, queue: None }
    }

    #[test]
    fn a_pinned_session_goes_out_with_its_place_among_the_pins() {
        let b = Board { pinned: vec!["s3".into(), "s1".into()], ..board(vec![lane("/a", vec![session("s1", Status::Idle), session("s2", Status::Idle)]), lane("/b", vec![session("s3", Status::Idle)])]) };
        let snap = snapshot(&b, info("Mac"));
        let pins: Vec<(&str, Option<u32>)> = snap.lanes.iter().flat_map(|l| l.sessions.iter()).map(|s| (s.key.as_str(), s.pin)).collect();
        assert_eq!(pins, [("s1", Some(1)), ("s2", None), ("s3", Some(0))]);
        // The board's own sessions, which its windows show, carry none.
        assert!(b.lanes.iter().flat_map(|l| l.sessions.iter()).all(|s| s.pin.is_none()));
    }

    #[test]
    fn a_phone_is_told_what_waits_on_you_here_and_in_what_order() {
        let due = crate::barfeed::BarTodo { id: "t-1".into(), title: "Renew the certificate".into(), project: "Northwind".into(), callsign: None, due: Some("2026-10-03".into()), since: 40, order: 3 };
        let mut b = board(vec![]);
        // A kind left out stays out, the sessions' two are always in, and ready is last.
        b.queue = crate::config::QueueCfg { order: ["ready", "merges", "needs", "due"].map(String::from).to_vec(), ..Default::default() };
        b.todo_queue.due = vec![due];
        let settings = queue_settings(&b);
        assert_eq!(settings.order, ["merges", "needs", "due", "unread", "ready"]);
        let snap = snapshot(&b, DeviceInfo { queue: Some(settings.clone()), ..info("Mac") });
        let knows = codealong_peer::proto::KNOWS.map(String::from);
        let told = |trusted: bool| Outbox::for_device_trusted(&knows, trusted).next(&snap).and_then(|m| m.device).and_then(|d| d.queue).unwrap();
        assert_eq!(told(true), settings);
        assert_eq!(told(true).due[0].title, "Renew the certificate");
        // Another Mac keeps todos of its own, and isn't told of these.
        assert_eq!(told(false), QueueSettings { due: vec![], ..settings.clone() });
        // And which end of a kind goes first (`[queue] newest_first`).
        assert!(!settings.newest_first);
        b.queue.newest_first = true;
        assert_eq!(queue_settings(&b), QueueSettings { newest_first: true, ..settings });
    }

    #[test]
    fn a_pr_of_yours_ready_to_merge_waits_on_you_as_that() {
        use crate::model::{PrItem, PrState};
        let merge = PrItem { mine: true, waits_to_merge: true, review_first: true, ..pr(1, PrState::Approved, false, None) };
        let waits = |p: PrItem| {
            let card = pr_cards(&Board { generated_at: 10, prs: vec![p], ..board(vec![]) }).remove(0);
            (card.waits, card.waits_to_merge, card.review_first)
        };
        assert_eq!(waits(merge.clone()), (false, true, true));
        // Snoozed, it doesn't; and one your review is asked for too waits as a review alone.
        assert_eq!(waits(PrItem { snoozed_until: Some(20), ..merge.clone() }), (false, false, true));
        assert_eq!(waits(PrItem { review_requested: true, ..merge }), (true, false, true));
    }

    #[test]
    fn what_only_works_here_stays_here() {
        let mut hosted = session("s1", Status::Working);
        hosted.host_app = Some(crate::model::SessionHostApp { name: "Atlas Desktop".into(), openable: true });
        let l = shareable(&lane("/a", vec![hosted]));
        assert!(l.targets.is_empty() && l.default_target.is_none());
        let s = &l.sessions[0];
        assert!(s.pid.is_none() && s.resume_command.is_none() && s.attach_command.is_none() && s.open_target.is_empty() && !s.app_account);
        assert_eq!(s.host_app, Some(crate::model::SessionHostApp { name: "Atlas Desktop".into(), openable: false }));
        assert_eq!(s.title, "Title s1");
    }

    fn pr(n: u64, state: crate::model::PrState, requested: bool, merged_at: Option<i64>) -> crate::model::PrItem {
        serde_json::from_value(serde_json::json!({
            "key": format!("o/r#{n}"), "repoSlug": "o/r", "repo": "r", "project": "P", "number": n, "title": format!("PR {n}"),
            "url": "", "state": state, "author": "ana", "mine": false, "reviewRequested": requested, "head": "h", "base": "main",
            "checks": { "passed": 1, "failed": 0, "pending": 0, "skipped": 0, "failing": [] }, "merge": "clean",
            "additions": 3, "deletions": 1, "changedFiles": 2, "createdAt": 0, "updatedAt": 5,
            "mergedAt": merged_at, "closedAt": null, "lanes": ["/a"], "sessions": [{ "key": "claude:claude:s1", "lane": "/a" }]
        }))
        .expect("a PR")
    }

    #[test]
    fn the_pr_list_goes_only_to_a_device_that_knows_prs_and_again_only_when_it_changes() {
        use crate::model::PrState;
        let now = 100 * 24 * 3600 * 1000;
        let b = |prs: Vec<crate::model::PrItem>| Board { generated_at: now, prs, pinned_prs: vec!["o/r#1".into()], ..board(vec![lane("/a", vec![])]) };
        // Open ones, and one merged in the last day; not one merged a week ago.
        let one = b(vec![pr(1, PrState::Open, true, None), pr(2, PrState::Merged, false, Some(now - 3600 * 1000)), pr(3, PrState::Merged, false, Some(now - 7 * 24 * 3600 * 1000))]);
        let snap = snapshot(&one, info("Mini"));
        assert_eq!(snap.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
        let first = &snap.prs[0];
        assert!(first.waits && first.pinned && first.sessions == ["claude:claude:s1"] && first.repo == "o/r");

        let mut older = Outbox::for_device(&["have".into(), "watch".into(), "cursor".into()]);
        assert!(older.next(&snap).unwrap().prs.is_none(), "a device from before PRs gets none");

        let knows: Vec<String> = codealong_peer::proto::KNOWS.iter().map(|k| k.to_string()).collect();
        let mut out = Outbox::for_device(&knows);
        let mut replica = Replica::default();
        let full = out.next(&snap).unwrap();
        assert_eq!(full.prs.as_ref().map(Vec::len), Some(2));
        replica.apply(full);
        assert!(out.next(&snapshot(&one, info("Mini"))).is_none(), "nothing changed");
        // The review is answered: the list goes again, whole.
        let two = b(vec![pr(1, PrState::Approved, false, None), pr(2, PrState::Merged, false, Some(now - 3600 * 1000))]);
        let delta = out.next(&snapshot(&two, info("Mini"))).unwrap();
        assert!(delta.lanes.is_empty() && delta.prs.is_some());
        replica.apply(delta);
        assert!(!replica.prs[0].waits && replica.prs[0].state == PrState::Approved);
        // A reconnect starts with the list, whatever the other side kept.
        out.restart();
        assert!(out.next(&snapshot(&two, info("Mini"))).unwrap().prs.is_some());
    }

    /// The bots go whole to a device that keeps them, your phone as they are and another machine
    /// with what a boundary group keeps from it cut, and again only when they change.
    #[test]
    fn the_bots_go_only_to_a_device_that_keeps_them_and_a_machine_gets_what_a_boundary_lets_it() {
        use codealong_peer::proto::{BOTS, EMBLEM_PICTURES, KNOWS};
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        let face = crate::model::Emblem { emoji: Some("🛡️".into()), picture: Some("3f2a.png".into()), name: "Security".into() };
        let item = |id: &str, account: &str, line: &str| crate::bots::Item {
            bot: crate::bots::Bot { id: id.into(), slug: id.into(), name: format!("Bot {id}"), takes: " Small fixes ".into(), emoji: " 🛡️ ".into(), account: account.into(), paused: true, ..crate::bots::Bot::default() },
            face: Some(face.clone()),
            status: Some(crate::bots::voice::StatusLine { line: line.into(), at: 5, session: format!("claude:{account}:s1") }),
            asks: vec![crate::bots::voice::OpenAsk { at: 7, question: "Rotate the key now?".into(), choices: vec!["Now".into()], session: format!("claude:{account}:s1"), ..Default::default() }],
            session: Some(format!("claude:{account}:s1")),
            kept: Some(format!("claude:{account}:s1")),
            n: 3,
            waiting: 2,
            starting: true,
            next_at: Some(11),
            said: Some(9),
            wrote: Some(codealong_peer::bots::BotWrote { at: 8, times: 4 }),
            problem: Some("It can't start.".into()),
            project: Some("Northwind".into()),
            triggers: vec!["s-1".into(), "s-2".into()],
            since: Some(8),
            past: (1..=14).rev().map(|n| crate::schedules::PastSession { key: format!("claude:{account}:p{n}"), n, from: i64::from(n), to: i64::from(n) + 1, ended: crate::schedules::Ended::Stale, watched: vec![Some("acme/web".into())], ..Default::default() }).collect(),
            ..crate::bots::Item::default()
        };
        let snap_of = |bots: Vec<crate::bots::Item>, cfg: &crate::config::Config| snapshot_with_archived_for(&Board { bots, ..board(vec![lane("/a", vec![])]) }, &crate::archived::ArchivedIndex::default(), info("Mini"), true, false, false, Some(cfg));
        let snap = snap_of(vec![item("b-1", "work", "2 PRs wait"), item("b-2", "atlas", "All quiet")], &cfg);
        let knows: Vec<String> = KNOWS.map(String::from).to_vec();
        let without = |word: &str| knows.iter().filter(|k| *k != word).cloned().collect::<Vec<_>>();

        let mut older = Outbox::for_device_trusted(&without(BOTS), true);
        assert!(older.next(&snap).unwrap().bots.is_none(), "a device from before bots gets none");

        let mut phone = Outbox::for_device_trusted(&knows, true);
        let cards = phone.next(&snap).unwrap().bots.expect("the bots, whole");
        let expected = BotCard {
            id: "b-1".into(),
            slug: "b-1".into(),
            name: "Bot b-1".into(),
            takes: Some("Small fixes".into()),
            emoji: Some("🛡️".into()),
            face: Some(face.clone()),
            status: Some(crate::bots::voice::StatusLine { line: "2 PRs wait".into(), at: 5, session: "claude:work:s1".into() }),
            ask: Some(crate::bots::voice::OpenAsk { at: 7, question: "Rotate the key now?".into(), choices: vec!["Now".into()], session: "claude:work:s1".into(), ..Default::default() }),
            asks: vec![crate::bots::voice::OpenAsk { at: 7, question: "Rotate the key now?".into(), choices: vec!["Now".into()], session: "claude:work:s1".into(), ..Default::default() }],
            paused: true,
            starting: true,
            waiting: 2,
            next_at: Some(11),
            session: Some("claude:work:s1".into()),
            kept: Some("claude:work:s1".into()),
            n: 3,
            since: Some(8),
            carried: vec![],
            past: (3..=14).rev().map(|n| BotPast { key: format!("claude:work:p{n}"), n, from: i64::from(n), to: i64::from(n) + 1, ended: BotEnded::Stale }).collect(),
            schedules: 2,
            problem: Some("It can't start.".into()),
            said: Some(9),
            wrote: Some(codealong_peer::bots::BotWrote { at: 8, times: 4 }),
            project: Some("Northwind".into()),
            worktree: None,
        };
        assert_eq!((cards[0].past.len(), cards[0].past[0].n, cards[0].past[11].n), (12, 14, 3), "the latest twelve, the latest first");
        let other = bots_for_windows("mini", "book", &cards, &[]);
        assert_eq!(other[0].bot.id, "@mini:b-1");
        assert_eq!(other[0].bot.takes, "Small fixes");
        assert_eq!(other[0].wrote.map(|w| w.times), Some(4));
        assert_eq!(other[0].session.as_deref(), Some("@mini:claude:work:s1"));
        assert_eq!(other[0].asks[0].session, "@mini:claude:work:s1");
        assert_eq!(other[0].past[0].key, "@mini:claude:work:p14");
        let mut moved = cards[0].clone();
        moved.past[0].key = "@book:claude:work:p14".into();
        moved.carried = vec!["@third:claude:work:h1".into(), "@book:claude:work:h2".into()];
        let projected = bots_for_windows("mini", "book", &[moved], &[]);
        assert_eq!(projected[0].past[0].key, "claude:work:p14");
        assert_eq!(projected[0].carried, ["@third:claude:work:h1", "claude:work:h2"]);
        assert_eq!(other[0].status.as_ref().unwrap().session, "@mini:claude:work:s1");
        assert_eq!(cards, [expected, BotCard { id: "b-2".into(), slug: "b-2".into(), name: "Bot b-2".into(), status: Some(crate::bots::voice::StatusLine { line: "All quiet".into(), at: 5, session: "claude:atlas:s1".into() }), session: Some("claude:atlas:s1".into()), kept: Some("claude:atlas:s1".into()), ..cards[1].clone() }]);
        let mut replica = Replica::default();
        replica.apply(FeedMsg { full: true, bots: Some(cards), ..Default::default() });
        assert!(phone.next(&snap).is_none(), "nothing changed");
        // Its status line changes: the list goes again, whole, and nothing else does.
        let changed = snap_of(vec![item("b-1", "work", "1 PR waits"), item("b-2", "atlas", "All quiet")], &cfg);
        let delta = phone.next(&changed).unwrap();
        assert!(delta.lanes.is_empty() && delta.prs.is_none() && delta.device.is_none());
        replica.apply(delta);
        assert_eq!(replica.bots[0].status.as_ref().map(|s| s.line.as_str()), Some("1 PR waits"));

        // Another machine reads neither the status line nor the question of a bot a boundary group
        // keeps from it; the rest, and the other bot's, it reads.
        let mut mac = Outbox::for_device(&knows);
        let cards = mac.next(&changed).unwrap().bots.unwrap();
        assert!(cards[0].status.is_none() && cards[0].ask.is_none() && cards[0].past.is_empty() && cards[0].takes.is_none(), "{:?}", cards[0]);
        assert!(cards[0].waiting == 2 && cards[0].face.is_some() && cards[0].session.is_some() && cards[0].since == Some(8) && cards[0].schedules == 2);
        assert!(cards[1].status.is_some() && cards[1].ask.is_some() && cards[1].past.len() == 12 && cards[1].takes.as_deref() == Some("Small fixes"));
        // With no boundary groups, it reads them all.
        let open = snap_of(vec![item("b-1", "work", "1 PR waits")], &crate::config::Config::default());
        assert!(Outbox::for_device(&knows).next(&open).unwrap().bots.unwrap()[0].ask.is_some());
        // An Auto bot whose session inside the group asked something, then was taken over by one
        // outside it, which set its status: only your phone reads the question. Nor does another
        // machine read the status line of one that had a session inside the group before.
        let auto = |id: &str| {
            let i = item(id, "atlas", "All quiet");
            crate::bots::Item { bot: crate::bots::Bot { account: String::new(), ..i.bot.clone() }, ..i }
        };
        let asked_inside = crate::bots::Item { asks: vec![crate::bots::voice::OpenAsk { session: "claude:work:s0".into(), ..auto("b-1").asks.remove(0) }], ..auto("b-1") };
        let ran_inside = crate::bots::Item { past: vec![crate::schedules::PastSession { key: "claude:work:s0".into(), n: 1, ..Default::default() }], asks: Vec::new(), ..auto("b-2") };
        let taken_over = snap_of(vec![asked_inside, ran_inside], &cfg);
        let mine = Outbox::for_device_trusted(&knows, true).next(&taken_over).unwrap().bots.unwrap();
        assert!(mine[0].ask.is_some() && !mine[0].asks.is_empty() && mine[1].status.is_some() && mine[1].past.len() == 1, "your phone reads them");
        let theirs = Outbox::for_device(&knows).next(&taken_over).unwrap().bots.unwrap();
        assert!(theirs[0].ask.is_none() && theirs[0].asks.is_empty() && theirs[1].status.is_none() && theirs[0].past.is_empty() && theirs[1].past.is_empty(), "{theirs:?}");

        // Older peers without proto::BOT_ASKS get dismiss entries filtered and legacy text/choices filled.
        let mut legacy_page = serde_json::json!({
            "start": 0,
            "entries": [
                { "kind": "ask", "at": 1, "id": "ask-1", "title": "Sweep", "questions": [{ "question": "Rotate?", "options": [{ "label": "Now" }, { "label": "Later" }] }] },
                { "kind": "dismiss", "at": 2, "replyTo": "ask-1", "text": "Handled" }
            ]
        });
        bot_conversation_for_older(&mut legacy_page);
        let entries = legacy_page["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0]["text"], "Sweep");
        assert_eq!(entries[0]["choices"], serde_json::json!(["Now", "Later"]));

        // A device that draws no pictures gets no faces.
        let cards = Outbox::for_device_trusted(&without(EMBLEM_PICTURES), true).next(&snap).unwrap().bots.unwrap();
        assert!(cards.iter().all(|c| c.face.is_none()));
        // A reconnect starts with them, whatever the other side kept; and none left is said.
        phone.restart();
        assert!(phone.next(&changed).unwrap().bots.is_some());
        assert_eq!(phone.next(&snap_of(Vec::new(), &cfg)).unwrap().bots, Some(Vec::new()));
    }

    #[test]
    fn a_prs_agent_review_goes_with_its_card() {
        use codealong_peer::pr::{AutoReview, ReviewStage, Verdict};
        let mut p = pr(1, crate::model::PrState::Open, true, None);
        p.auto_review = Some(serde_json::from_value(serde_json::json!({ "stage": "drafted", "head": "abc1234def", "at": 5, "rounds": 2, "holds": true, "suggests": "request-changes" })).expect("a review"));
        let snap = snapshot(&Board { generated_at: 10, prs: vec![p.clone()], ..board(vec![]) }, info("Mini"));
        let sent = snap.prs[0].auto_review.clone();
        assert_eq!(sent, Some(AutoReview { stage: ReviewStage::Drafted, head: "abc1234def".into(), suggests: Some(Verdict::RequestChanges), submitted: None, at: 5, approves: None, holds: true }));
        // The card's is the engine's own, cut down: the same shape reads the same.
        let engines: AutoReview = serde_json::from_value(serde_json::to_value(&p.auto_review).unwrap()).unwrap();
        assert_eq!(Some(engines), sent);
        // What the agent approved goes with it, for a phone's Agent approves (prStatus.ts
        // `agentApproves`); a phone from before reads the rest as it did.
        p.auto_review.as_mut().unwrap().approves = Some("abc1234def".into());
        let snap = snapshot(&Board { generated_at: 10, prs: vec![p.clone()], ..board(vec![]) }, info("Mini"));
        assert_eq!(snap.prs[0].auto_review.as_ref().and_then(|r| r.approves.as_deref()), Some("abc1234def"));
        let before: serde_json::Value = serde_json::json!({ "stage": "posted", "head": "h", "at": 1 });
        let read: AutoReview = serde_json::from_value(before).unwrap();
        assert_eq!((read.approves, read.holds), (None, false));
        // A stage a later Mac names doesn't lose a device the whole list.
        let later: AutoReview = serde_json::from_value(serde_json::json!({ "stage": "pondering", "head": "h" })).unwrap();
        assert_eq!(later.stage, ReviewStage::Other);
        // None before its first round.
        let none = snapshot(&Board { generated_at: 10, prs: vec![pr(2, crate::model::PrState::Open, true, None)], ..board(vec![]) }, info("Mini"));
        assert!(none.prs[0].auto_review.is_none());
        // Nor while it shows another machine's: each machine shows only what it did itself, and
        // says what its reviews come to, which the others go by (autoreview.rs `reviewer_of`).
        let mut theirs = p.clone();
        theirs.auto_review.as_mut().unwrap().machine = Some("Studio".into());
        theirs.shared_review.would = true;
        let snap = snapshot(&Board { generated_at: 10, prs: vec![theirs], ..board(vec![]) }, info("Mini"));
        assert!(snap.prs[0].auto_review.is_none() && snap.prs[0].shared_review.as_ref().is_some_and(|s| s.would));
    }

    #[test]
    fn whose_move_a_pr_is_goes_with_its_card() {
        use codealong_peer::pr::{Turn, TurnKind};
        let mut p = pr(1, crate::model::PrState::Changes, true, None);
        p.turn = Some(Turn { kind: TurnKind::AuthorReplied, who: "ana".into(), also: Vec::new(), since: Some(5) });
        let snap = snapshot(&Board { generated_at: 10, prs: vec![p.clone()], ..board(vec![]) }, info("Mini"));
        assert_eq!(snap.prs[0].turn, p.turn);
        assert!(snapshot(&Board { generated_at: 10, prs: vec![pr(2, crate::model::PrState::Open, true, None)], ..board(vec![]) }, info("Mini")).prs[0].turn.is_none());
        // A kind a later Mac names doesn't lose a device the whole list.
        let later: Turn = serde_json::from_value(serde_json::json!({ "kind": "authorPinged", "who": "ana" })).unwrap();
        assert_eq!(later.kind, TurnKind::Other);
    }

    #[test]
    fn sends_everything_first_then_only_what_changed() {
        let mut out = Outbox::default();
        let mut replica = Replica::default();
        let b = board(vec![lane("/a", vec![session("s1", Status::Working)]), lane("/b", vec![])]);

        let first = out.next(&snapshot(&b, info("Mini"))).unwrap();
        assert!(first.full && first.lanes.len() == 2 && first.device.is_some() && first.usage.is_some());
        replica.apply(first);
        assert!(out.next(&snapshot(&b, info("Mini"))).is_none(), "nothing changed");

        // One session's status changes, /b leaves, /c arrives.
        let b2 = board(vec![lane("/a", vec![session("s1", Status::Unread)]), lane("/c", vec![])]);
        let delta = out.next(&snapshot(&b2, info("Mini"))).unwrap();
        assert!(!delta.full && delta.device.is_none() && delta.usage.is_none());
        assert_eq!(delta.lanes.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["/a", "/c"]);
        assert_eq!(delta.gone, ["/b"]);
        replica.apply(delta);
        let json = |l: &Vec<Lane>| serde_json::to_value(l).unwrap();
        assert_eq!(json(&replica.lanes), json(&snapshot(&b2, info("Mini")).lanes));

        // A new name goes out without the lanes.
        let rename = out.next(&snapshot(&b2, info("Studio"))).unwrap();
        assert!(rename.lanes.is_empty() && rename.device.as_ref().is_some_and(|d| d.name == "Studio"));
        replica.apply(rename);
        assert_eq!(replica.device.name, "Studio");
        assert_eq!(replica.rev, 3);
    }

    /// A device that says `proto::SESSIONS` gets a changed lane with only its sessions that
    /// changed, which its copy puts back together; one that doesn't still gets it whole.
    #[test]
    fn a_device_that_knows_sessions_gets_only_the_ones_that_changed() {
        let knows = codealong_peer::proto::KNOWS.map(String::from);
        let lanes = |s2: Status| vec![lane("/a", vec![session("s1", Status::Idle), session("s2", s2), session("s3", Status::Idle)]), lane("/b", vec![session("s4", Status::Idle)])];
        let json = |l: &Vec<Lane>| serde_json::to_value(l).unwrap();
        let before: Vec<String> = knows.iter().filter(|k| k.as_str() != codealong_peer::proto::SESSIONS).cloned().collect();
        let (mut out, mut older) = (Outbox::for_device(&knows), Outbox::for_device(&before));
        let mut replica = Replica::default();
        let b = board(lanes(Status::Idle));
        replica.apply(out.next(&snapshot(&b, info("Mini"))).unwrap());
        older.next(&snapshot(&b, info("Mini")));

        let b2 = board(lanes(Status::Working));
        let delta = out.next(&snapshot(&b2, info("Mini"))).unwrap();
        assert_eq!(delta.lanes.iter().map(|l| (l.id.as_str(), l.sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>())).collect::<Vec<_>>(), [("/a", vec!["s2"])]);
        assert_eq!(delta.keys["/a"], ["s1", "s2", "s3"]);
        assert!(perf_line("Mini", &delta).ends_with(": 1 lanes, 1 of them with only their sessions that changed, 1 sessions"));
        replica.apply(delta);
        assert_eq!(json(&replica.lanes), json(&snapshot(&b2, info("Mini")).lanes));
        let whole = older.next(&snapshot(&b2, info("Mini"))).unwrap();
        assert!(whole.keys.is_empty() && whole.lanes[0].sessions.len() == 3, "a device from before gets the lane whole");
        assert!(perf_line("Mini", &whole).ends_with(": 1 lanes, 0 of them with only their sessions that changed, 3 sessions"));

        // Reordered, one gone and one moved in from another lane, which leaves that one empty.
        let mut b3 = board(lanes(Status::Working));
        let moved = b3.lanes[1].sessions.remove(0);
        b3.lanes[0].sessions.remove(0);
        b3.lanes[0].sessions.insert(0, moved);
        b3.lanes[0].sessions.swap(1, 2);
        let delta = out.next(&snapshot(&b3, info("Mini"))).unwrap();
        assert_eq!(delta.keys["/a"], ["s4", "s3", "s2"]);
        assert_eq!(delta.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["s4"], "a session new to the lane goes with it");
        replica.apply(delta);
        assert_eq!(json(&replica.lanes), json(&snapshot(&b3, info("Mini")).lanes));

        // On resuming, a lane its copy has as it is now is known session by session; one that
        // changed while apart comes whole, since what the copy has of it isn't known.
        let b4 = board(vec![lane("/a", vec![session("s4", Status::Unread), session("s3", Status::Idle), session("s2", Status::Working)]), lane("/b", vec![])]);
        let mut again = Outbox::for_device(&knows);
        again.resume(replica.have());
        let resumed = again.next(&snapshot(&b3, info("Mini"))).unwrap();
        assert!(resumed.lanes.is_empty(), "the device and usage, as any resumed feed starts, and no lane");
        replica.apply(resumed);
        let after = again.next(&snapshot(&b4, info("Mini"))).unwrap();
        assert_eq!(after.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["s4"]);
        replica.apply(after);
        assert_eq!(json(&replica.lanes), json(&snapshot(&b4, info("Mini")).lanes));
        let mut apart = Outbox::for_device(&knows);
        apart.resume(replica.have());
        let b5 = board(vec![lane("/a", vec![session("s4", Status::Idle), session("s3", Status::Idle), session("s2", Status::Working)]), lane("/b", vec![])]);
        let resumed = apart.next(&snapshot(&b5, info("Mini"))).unwrap();
        assert!(resumed.keys.is_empty() && resumed.lanes[0].sessions.len() == 3);
    }

    #[test]
    fn a_reconnect_picks_up_where_the_last_feed_left_off() {
        let b = board(vec![lane("/a", vec![session("s1", Status::Working)]), lane("/b", vec![]), lane("/c", vec![])]);
        let mut first = Outbox::default();
        let mut replica = Replica::default();
        replica.apply(first.next(&snapshot(&b, info("Mini"))).unwrap());

        // While apart: /a changes and /b leaves.
        let b2 = board(vec![lane("/a", vec![session("s1", Status::Unread)]), lane("/c", vec![])]);
        let mut again = Outbox::default();
        again.resume(replica.have());
        let msg = again.next(&snapshot(&b2, info("Mini"))).unwrap();
        assert!(!msg.full, "only what changed");
        assert_eq!(msg.lanes.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["/a"]);
        assert_eq!(msg.gone, ["/b"]);
        replica.apply(msg);
        let json = |l: &Vec<Lane>| serde_json::to_value(l).unwrap();
        assert_eq!(json(&replica.lanes), json(&snapshot(&b2, info("Mini")).lanes));

        // A resume after the first feed changes nothing: the outbox already knows what went out.
        again.resume(std::collections::HashMap::new());
        assert!(again.next(&snapshot(&b2, info("Mini"))).is_none());
    }

    /// A build from before Cursor can't read a Cursor session or account, and one in a message
    /// would lose it the whole message: it gets the board without them, and only a device that
    /// says it knows them gets them.
    #[test]
    fn a_device_from_before_cursor_gets_no_cursor_sessions() {
        let cursor = Session { harness: Harness::Cursor, ..session("cursor:cursor:c1", Status::Working) };
        let usage = |account: &str, harness| Usage { account: account.into(), harness, plan: None, meters: Vec::new(), as_of: None, error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
        let mut b = board(vec![lane("/a", vec![session("s1", Status::Working), cursor.clone()]), lane("/b", vec![])]);
        b.usage = vec![usage("claude", Harness::Claude), usage("cursor", Harness::Cursor)];
        let snap = snapshot(&b, info("Mini"));

        let mut older = Outbox::for_device(&["have".into(), "watch".into()]);
        let first = older.next(&snap).unwrap();
        assert_eq!(first.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["s1"]);
        assert_eq!(first.usage.as_ref().unwrap().iter().map(|u| u.account.as_str()).collect::<Vec<_>>(), ["claude"]);
        // Only the Cursor session changing is nothing to it.
        let mut b2 = b.clone();
        b2.lanes[0].sessions[1].status = Status::Unread;
        assert!(older.next(&snapshot(&b2, info("Mini"))).is_none());
        // Starting over keeps it what it is.
        older.restart();
        assert_eq!(older.next(&snap).unwrap().lanes[0].sessions.len(), 1);

        let mut newer = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from));
        let all = newer.next(&snap).unwrap();
        assert_eq!(all.lanes[0].sessions.len(), 2);
        assert_eq!(all.usage.unwrap().len(), 2);
        assert!(newer.next(&snapshot(&b2, info("Mini"))).is_some());

        // An answer to it leaves out what's listed with Cursor's harness, wherever it's listed.
        let mut answer = serde_json::json!({ "accounts": [{ "name": "claude", "harness": "claude" }, { "name": "cursor", "harness": "cursor" }], "lane": { "sessions": [serde_json::to_value(&cursor).unwrap()] }, "harness": "cursor" });
        for_older(&mut answer);
        assert_eq!(answer, serde_json::json!({ "accounts": [{ "name": "claude", "harness": "claude" }], "lane": { "sessions": [] }, "harness": "cursor" }));
    }

    /// A build that knows Cursor but is from before Aside gets Cursor sessions and accounts,
    /// without Aside's; a build that knows both gets everything.
    #[test]
    fn a_device_from_before_aside_gets_cursor_but_not_aside() {
        let cursor = Session { harness: Harness::Cursor, ..session("cursor:cursor:c1", Status::Working) };
        let aside = Session { harness: Harness::Aside, ..session("aside:aside:a1", Status::Working) };
        let usage = |account: &str, harness| Usage { account: account.into(), harness, plan: None, meters: Vec::new(), as_of: None, error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None };
        let mut b = board(vec![lane("/a", vec![session("s1", Status::Working), cursor.clone(), aside.clone()])]);
        b.usage = vec![usage("claude", Harness::Claude), usage("cursor", Harness::Cursor), usage("aside", Harness::Aside)];
        let snap = snapshot(&b, info("Mini"));

        let before_aside: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::ASIDE).map(|k| k.to_string()).collect();
        let mut mid = Outbox::for_device(&before_aside);
        let first = mid.next(&snap).unwrap();
        assert_eq!(first.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["s1", "cursor:cursor:c1"]);
        assert_eq!(first.usage.as_ref().unwrap().iter().map(|u| u.account.as_str()).collect::<Vec<_>>(), ["claude", "cursor"]);
        // Only the Aside session changing is nothing to a device before Aside.
        let mut b2 = b.clone();
        b2.lanes[0].sessions[2].status = Status::Unread;
        assert!(mid.next(&snapshot(&b2, info("Mini"))).is_none());

        let mut all = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from));
        assert_eq!(all.next(&snap).unwrap().lanes[0].sessions.len(), 3);
        assert!(all.next(&snapshot(&b2, info("Mini"))).is_some());

        let mut answer = serde_json::json!({ "accounts": [{ "name": "cursor", "harness": "cursor" }, { "name": "aside", "harness": "aside" }] });
        for_knows(&mut answer, &before_aside);
        assert_eq!(answer, serde_json::json!({ "accounts": [{ "name": "cursor", "harness": "cursor" }] }));
    }

    /// A device from before `peer` items gets another session's message as the note it showed.
    #[test]
    fn a_device_from_before_gets_another_sessions_message_as_a_note() {
        let item = |kind: &'static str, text: &str, from: Option<&str>| crate::transcript::Item { from: from.map(String::from), ..crate::transcript::item(5, kind, text) };
        let page = crate::transcript::Page { items: vec![item("peer", "Which test fails?\n\n- The parser's", Some("Review the parser")), item("peer", "Looks good", None), item("you", "Thanks", None)], before: None, after: 9 };
        let mut v = serde_json::to_value(&page).unwrap();
        peer_items_as_notes(&mut v);
        let theirs: codealong_peer::api::Page = serde_json::from_value(v).unwrap();
        let said: Vec<(&str, &str, Option<&str>)> = theirs.items.iter().map(|i| (i.kind.as_str(), i.text.as_str(), i.from.as_deref())).collect();
        assert_eq!(said, [("note", "From another session, “Review the parser”: Which test fails?", None), ("note", "From another session: Looks good", None), ("you", "Thanks", None)]);
    }

    /// A device from before emblems were emoji and pictures gets none, since it reads an
    /// emblem only as an icon on colors; one that says it draws them
    /// (`proto::EMBLEM_PICTURES`) gets them as they are.
    #[test]
    fn a_device_from_before_gets_no_emblems() {
        let emblem = crate::model::Emblem { emoji: Some("🦖".into()), picture: None, name: "t rex".into() };
        let s = Session { emblem: Some(emblem.clone()), ..session("s1", Status::Working) };
        let snap = snapshot(&board(vec![lane("/a", vec![s, session("s2", Status::Idle)])]), info("Mini"));
        let mut older = Outbox::for_device(&["have".into(), "watch".into(), "cursor".into(), "prs".into(), "pr-drafts".into(), "emblems".into()]);
        assert_eq!(older.next(&snap).unwrap().lanes[0].sessions[0].emblem, None);
        older.restart();
        assert_eq!(older.next(&snap).unwrap().lanes[0].sessions[0].emblem, None, "starting over keeps it what it is");
        let mut newer = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from));
        assert_eq!(newer.next(&snap).unwrap().lanes[0].sessions[0].emblem, Some(emblem));
    }

    /// The schedules this machine shares go to a machine that keeps them, whole, and again only
    /// when they change; a device that doesn't say it keeps them (a phone) gets none.
    #[test]
    fn the_shared_schedules_go_to_machines_that_keep_them() {
        let shared = |name: &str| codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s-1".into(), schedule: serde_json::json!({ "name": name }), able: true, ..Default::default() }], gone: Vec::new() };
        let b = |name: &str| Board { shared_schedules: shared(name), ..board(vec![lane("/a", vec![])]) };
        let mut machine = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from));
        assert_eq!(machine.next(&snapshot(&b("Triage"), info("Mini"))).unwrap().schedules, Some(shared("Triage")));
        assert!(machine.next(&snapshot(&b("Triage"), info("Mini"))).is_none(), "nothing changed");
        assert_eq!(machine.next(&snapshot(&b("Morning triage"), info("Mini"))).unwrap().schedules, Some(shared("Morning triage")));
        let phone: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::SCHEDULES).map(|k| k.to_string()).collect();
        assert_eq!(Outbox::for_device(&phone).next(&snapshot(&b("Triage"), info("Mini"))).unwrap().schedules, None);
        // A machine from before schedules ran once gets none that runs once, and is told it's gone.
        let once = |name: &str| codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s-1".into(), schedule: serde_json::json!({ "name": name, "once": true, "updatedAt": 7 }), able: true, ..Default::default() }], gone: Vec::new() };
        let older: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::SCHEDULES_ONCE).map(|k| k.to_string()).collect();
        let sent = Outbox::for_device(&older).next(&snapshot(&Board { shared_schedules: once("Follow-up"), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules.unwrap();
        assert!(sent.list.is_empty() && sent.gone == vec![codealong_peer::schedules::Gone { id: "s-1".into(), at: 6 }]);
        let sent = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from)).next(&snapshot(&Board { shared_schedules: once("Follow-up"), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules;
        assert_eq!(sent, Some(once("Follow-up")));
        // A machine from before command-only schedules gets none, and is told any prior copy is gone.
        let cmd = codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s-2".into(), schedule: serde_json::json!({ "name": "Prune", "run": { "to": "command", "command": "echo ok" }, "updatedAt": 12 }), able: true, ..Default::default() }], gone: Vec::new() };
        let no_cmd: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::SCHEDULES_COMMAND).map(|k| k.to_string()).collect();
        let sent = Outbox::for_device(&no_cmd).next(&snapshot(&Board { shared_schedules: cmd.clone(), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules.unwrap();
        assert!(sent.list.is_empty() && sent.gone == vec![codealong_peer::schedules::Gone { id: "s-2".into(), at: 11 }]);
        let sent = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from)).next(&snapshot(&Board { shared_schedules: cmd.clone(), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules;
        assert_eq!(sent, Some(cmd));
        // A machine from before schedules ran on spare usage gets none, and is told any prior copy is gone.
        let spare = codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s-3".into(), schedule: serde_json::json!({ "name": "Backlog", "when": { "kind": "spare", "left": 30, "before": "8h" }, "updatedAt": 20 }), able: true, ..Default::default() }], gone: Vec::new() };
        let no_spare: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::SCHEDULES_SPARE).map(|k| k.to_string()).collect();
        let sent = Outbox::for_device(&no_spare).next(&snapshot(&Board { shared_schedules: spare.clone(), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules.unwrap();
        assert!(sent.list.is_empty() && sent.gone == vec![codealong_peer::schedules::Gone { id: "s-3".into(), at: 19 }]);
        let sent = Outbox::for_device(&codealong_peer::proto::KNOWS.map(String::from)).next(&snapshot(&Board { shared_schedules: spare.clone(), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules;
        assert_eq!(sent, Some(spare));
        // Nor does one that runs a schedule whose shell commands wait for you get one while they do.
        let asks = codealong_peer::schedules::Shared { list: vec![codealong_peer::schedules::SharedSchedule { id: "s-4".into(), schedule: serde_json::json!({ "name": "Deploys", "when": { "kind": "watch", "command": "./deploys", "every": "5m" }, "commandAsk": { "id": "schedule-ask-1", "session": "claude:claude:a", "at": 20 }, "updatedAt": 20 }), able: false, ..Default::default() }], gone: Vec::new() };
        let no_ask: Vec<String> = codealong_peer::proto::KNOWS.iter().filter(|k| **k != codealong_peer::proto::SCHEDULES_ASK).map(|k| k.to_string()).collect();
        let sent_to = |knows: &[String]| Outbox::for_device(knows).next(&snapshot(&Board { shared_schedules: asks.clone(), ..board(vec![lane("/a", vec![])]) }, info("Mini"))).unwrap().schedules.unwrap();
        assert!(sent_to(&no_ask).list.is_empty());
        assert_eq!(sent_to(&codealong_peer::proto::KNOWS.map(String::from)), asks);
    }

    #[test]
    fn windows_get_keys_that_name_their_mac() {
        let mut replica = Replica::default();
        let helper = Session { helper: Some(crate::model::Helper { parent: Some("claude:claude:9f".into()), pr: None, report: false, yours: false }), ..session("codex:codex:h1", Status::Working) };
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/Users/sam/app", vec![session("claude:claude:9f", Status::Needs), helper])], ..Default::default() });
        let tag = DeviceTag { name: "Mac mini".into(), short: "a1b2c3d4e5".into(), color: "teal".into(), online: true, last_seen: None };
        let lanes = for_windows("a1b2c3d4e5", &tag, &replica);
        assert_eq!(lanes[0].id, "@a1b2c3d4e5:/Users/sam/app");
        assert_eq!(lanes[0].sessions[0].key, "@a1b2c3d4e5:claude:claude:9f");
        // A helper helps the session on that Mac, by the key it has here.
        assert_eq!(lanes[0].sessions[1].helper.as_ref().and_then(|h| h.parent.as_deref()), Some("@a1b2c3d4e5:claude:claude:9f"));
        assert_eq!(lanes[0].path, "/Users/sam/app");
        assert_eq!(lanes[0].device.as_ref(), Some(&tag));
        assert_eq!(split_remote(&lanes[0].sessions[0].key), Some(("a1b2c3d4e5", "claude:claude:9f")));
        assert_eq!(split_remote("claude:claude:9f"), None);
        // The windows split row keys on `::` and target ids on `|`; neither may appear.
        assert!(!lanes[0].id.contains("::") && !lanes[0].sessions[0].key.contains('|'));
        // An older Mac's read of a reply that asks something and puts its work off both is shown
        // as this Mac shows one: no time beside the question.
        let read = |asks_you: f64| crate::model::SessionInsight { asks_you: Some(asks_you), waits_until: Some(9), ..Default::default() };
        let mut replica = Replica::default();
        let asking = Session { insight: Some(read(1.0)), ..session("claude:claude:q", Status::Idle) };
        let reporting = Session { insight: Some(read(0.0)), ..session("claude:claude:r", Status::Idle) };
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/a", vec![asking, reporting])], ..Default::default() });
        let lanes = for_windows("a1b2c3d4e5", &tag, &replica);
        let waits: Vec<Option<i64>> = lanes[0].sessions.iter().map(|s| s.insight.as_ref().and_then(|i| i.waits_until)).collect();
        assert_eq!(waits, [None, Some(9)]);
        // Remote orchestrators keep whatever title and headlines the sender produced—both a
        // project-prefixed default ("Northwind orchestrator") and an explicit rename to
        // "Orchestrator"—without rewriting shared lane headlines or archived entries.
        let mut replica = Replica::default();
        let prefixed = Session {
            title: "Northwind orchestrator".into(),
            headline: "`claude` · Northwind orchestrator".into(),
            orchestrator: Some(crate::model::Orchestrator { schedule: "s-1".into(), project: Some("Northwind".into()), ..Default::default() }),
            ..session("claude:claude:o", Status::Idle)
        };
        let renamed_bare = Session {
            title: "Orchestrator".into(),
            headline: "`claude` · Orchestrator".into(),
            orchestrator: Some(crate::model::Orchestrator { schedule: "s-2".into(), project: Some("Atlas".into()), ..Default::default() }),
            ..session("claude:claude:o2", Status::Idle)
        };
        let mut chats = lane("/chats", vec![prefixed, renamed_bare.clone()]);
        chats.headline = "`claude` · Orchestrator".into();
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![chats.clone()], ..Default::default() });
        let lanes = for_windows("a1b2c3d4e5", &tag, &replica);
        assert_eq!(lanes[0].headline, "`claude` · Orchestrator");
        assert_eq!((lanes[0].sessions[0].title.as_str(), lanes[0].sessions[0].headline.as_str()), ("Northwind orchestrator", "`claude` · Northwind orchestrator"));
        assert_eq!((lanes[0].sessions[1].title.as_str(), lanes[0].sessions[1].headline.as_str()), ("Orchestrator", "`claude` · Orchestrator"));
        let archived_entry = entry_for_windows("a1b2c3d4e5", &tag, crate::archived::ArchivedEntry { lane: chats, session: renamed_bare });
        assert_eq!(archived_entry.lane.headline, "`claude` · Orchestrator");
        assert_eq!((archived_entry.session.title.as_str(), archived_entry.session.headline.as_str()), ("Orchestrator", "`claude` · Orchestrator"));
        // An older Mac's bot session with `landing` set has its landing cleared so boards and
        // windows never classify the bot as Done or show a code-landing chip, while regular
        // sessions keep their landing.
        let mut replica = Replica::default();
        let remote_bot = Session {
            bot: Some(crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security Watch".into(), n: 2, current: true, ..Default::default() }),
            insight: Some(crate::model::SessionInsight { landing: Some("landed".into()), ending: Some("report".into()), ..Default::default() }),
            ..session("claude:claude:bot", Status::Idle)
        };
        let remote_regular = Session {
            insight: Some(crate::model::SessionInsight { landing: Some("landed".into()), ..Default::default() }),
            ..session("claude:claude:reg", Status::Idle)
        };
        let bot_lane = lane("/b", vec![remote_bot.clone(), remote_regular]);
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![bot_lane.clone()], ..Default::default() });
        let lanes = for_windows("a1b2c3d4e5", &tag, &replica);
        assert_eq!(lanes[0].sessions[0].insight.as_ref().and_then(|i| i.landing.as_deref()), None);
        assert_eq!(lanes[0].sessions[0].insight.as_ref().and_then(|i| i.ending.as_deref()), Some("report"));
        assert_eq!(lanes[0].sessions[1].insight.as_ref().and_then(|i| i.landing.as_deref()), Some("landed"));
        let archived_bot = entry_for_windows("a1b2c3d4e5", &tag, crate::archived::ArchivedEntry { lane: bot_lane, session: remote_bot });
        assert_eq!(archived_bot.session.insight.as_ref().and_then(|i| i.landing.as_deref()), None);
    }

    #[test]
    fn windows_get_the_sessions_another_mac_says_worked_on_its_prs() {
        // s1 opened o/R#1 from /a, and is its primary session there; v made /a on the PR's branch,
        // and is a visitor there, from /b, its own; gone is listed on the PR but no longer in any
        // worktree. bot, at work in /b, is listed on it only through a helper of its own.
        let visitor = Session { visitor: Some("made this worktree".into()), ..session("claude:claude:v", Status::Working) };
        let lanes = vec![lane("/a", vec![session("claude:claude:s1", Status::Idle), visitor]), lane("/b", vec![session("claude:claude:v", Status::Working), session("claude:claude:bot", Status::Working)])];
        let mut p = pr(1, crate::model::PrState::Open, false, None);
        p.key = "o/R#1".into();
        p.primary = Some("claude:claude:s1".into());
        p.primary_by = Some(crate::model::PrimaryBy::Opened);
        for k in ["claude:claude:v", "claude:claude:gone"] {
            p.sessions.push(PrSession { key: k.into(), lane: "/a".into(), pushes: 0, primary: None, via_helper: false });
        }
        p.sessions.push(PrSession { key: "claude:claude:bot".into(), lane: "/b".into(), pushes: 0, primary: None, via_helper: true });
        let b = Board { generated_at: 10, prs: vec![p], ..board(lanes.clone()) };
        let cards = pr_cards(&b);
        // The bot goes apart from the sessions that worked on it, which a Mac from before takes as
        // at work on the PR whenever one works.
        assert_eq!(cards[0].sessions, ["claude:claude:s1", "claude:claude:v", "claude:claude:gone"]);
        assert_eq!((cards[0].helper_parents.as_slice(), cards[0].helper_parent_lanes.as_slice()), (["claude:claude:bot".to_string()].as_slice(), ["/b".to_string()].as_slice()));
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, lanes, prs: Some(cards), ..Default::default() });
        let at = |key: &str, lane: &str| ("o/r#1".to_string(), PrSession { key: format!("@a1b2c3d4e5:{key}"), lane: format!("@a1b2c3d4e5:{lane}"), pushes: 0, primary: None, via_helper: false });
        let primary = |key: &str, lane: &str| {
            let (pr, s) = at(key, lane);
            (pr, PrSession { primary: Some(crate::model::PrimaryBy::Opened), ..s })
        };
        let through_helper = |key: &str, lane: &str| {
            let (pr, s) = at(key, lane);
            (pr, PrSession { via_helper: true, ..s })
        };
        // Each under the worktree that Mac lists it in on the PR: v as the visitor it is in /a,
        // which lends the PR none of its status. s1 is the PR's primary there, and says why. The
        // bot comes too, marked as there, so its header shows the PR here as it does there.
        assert_eq!(pr_sessions_for_windows("a1b2c3d4e5", &replica), [primary("claude:claude:s1", "/a"), at("claude:claude:v", "/a"), through_helper("claude:claude:bot", "/b")], "the gone one left out");
        // A Mac from before says no worktrees: each goes under its own; nor which is the primary,
        // nor whose helpers worked on it.
        replica.prs[0].session_lanes.clear();
        replica.prs[0].primary = None;
        replica.prs[0].primary_by = None;
        replica.prs[0].helper_parents.clear();
        replica.prs[0].helper_parent_lanes.clear();
        assert_eq!(pr_sessions_for_windows("a1b2c3d4e5", &replica), [at("claude:claude:s1", "/a"), at("claude:claude:v", "/b")]);
    }

    #[test]
    fn a_pr_goes_out_with_the_bot_it_is_with() {
        let bot = codealong_peer::bots::PrBot { id: "b-2".into(), slug: "ops".into(), name: "Ops".into(), hand_over: Some("ho-1".into()), from: Some("Lead".into()), ..Default::default() };
        let prs: Vec<_> = [1, 2].into_iter().map(|n| crate::model::PrItem { key: format!("o/r#{n}"), ..pr(n, crate::model::PrState::Open, false, None) }).collect();
        let b = Board { generated_at: 10, prs, pr_bots: BTreeMap::from([("o/r#1".to_string(), bot.clone())]), ..board(vec![]) };
        let cards = pr_cards(&b);
        assert_eq!(cards.iter().map(|c| c.bot.as_ref()).collect::<Vec<_>>(), [Some(&bot), None]);
        // One that's no bot's says nothing of it, as a machine from before does, and reads as that.
        let said = serde_json::to_value(&cards).unwrap();
        assert_eq!((&said[0]["bot"]["handOver"], said[1].get("bot")), (&serde_json::json!("ho-1"), None));
        assert_eq!(serde_json::from_value::<Vec<PrCard>>(said).unwrap(), cards);
    }

    #[test]
    fn capability_negotiation_preserves_archived_rows_for_older_peers_and_keeps_them_off_new_feeds() {
        let live = session("claude:claude:live1", Status::Idle);
        let mut arch = session("claude:claude:arch1", Status::Stopped);
        arch.archived = true;
        let mut p = pr(7, crate::model::PrState::Open, false, None);
        p.key = "org/repo#7".into();
        p.sessions = vec![
            PrSession { key: "claude:claude:live1".into(), lane: "/a".into(), pushes: 0, primary: None, via_helper: false },
            PrSession { key: "claude:claude:arch1".into(), lane: "/a".into(), pushes: 0, primary: None, via_helper: false },
        ];
        let mut b = Board { generated_at: 10, prs: vec![p], ..board(vec![lane("/a", vec![live, arch])]) };
        let idx = crate::archived::ArchivedIndex::extract(&mut b);
        assert_eq!(b.lanes[0].sessions.len(), 1);
        assert!(idx.contains("claude:claude:arch1"));

        let snap = snapshot_with_archived(&b, &idx, info("Mini"));

        // Older peer (does not advertise `proto::ARCHIVED`): receives archived rows inline in lanes.
        let older_knows: Vec<String> = codealong_peer::proto::KNOWS.iter().copied().filter(|&k| k != codealong_peer::proto::ARCHIVED).map(String::from).collect();
        let mut older_out = Outbox::for_device(&older_knows);
        let older_msg = older_out.next(&snap).unwrap();
        assert!(!older_msg.archived_on_demand);
        assert!(older_msg.archived_counts.is_none());
        let older_keys: Vec<&str> = older_msg.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(older_keys, ["claude:claude:live1", "claude:claude:arch1"]);

        // Updated peer (advertises `proto::ARCHIVED`): live-only lanes + archived_counts + PR links kept.
        let new_knows: Vec<String> = codealong_peer::proto::KNOWS.iter().copied().map(String::from).collect();
        let mut new_out = Outbox::for_device(&new_knows);
        let new_msg = new_out.next(&snap).unwrap();
        assert!(new_msg.archived_on_demand);
        assert_eq!(new_msg.archived_counts.as_ref().and_then(|c| c.get("/a")), Some(&1));
        assert_eq!(new_msg.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["claude:claude:live1"]);

        let mut replica = Replica::default();
        replica.apply(new_msg);
        assert!(replica.archived_on_demand);
        assert_eq!(replica.archived_counts.get("/a"), Some(&1));
        let pr_keys: Vec<String> = pr_sessions_for_windows("mini", &replica).into_iter().map(|(_, s)| s.key).collect();
        assert_eq!(pr_keys, ["@mini:claude:claude:live1", "@mini:claude:claude:arch1"]);

        // Lazy inline snapshot: skipped when every due peer knows `proto::ARCHIVED`.
        let lazy_snap = snapshot_with_archived_mode(&b, &idx, info("Mini"), false);
        assert!(lazy_snap.with_archived.is_none());

        // Bumping `board.archived_rev` with unchanged counts still emits a delta and updates `replica.archived_rev`.
        b.archived_rev = 7;
        let rev_snap = snapshot_with_archived_mode(&b, &idx, info("Mini"), false);
        let rev_msg = new_out.next(&rev_snap).expect("archived_rev bump must emit a delta");
        assert_eq!(rev_msg.archived_rev, Some(7));
        assert!(rev_msg.archived_counts.is_none());
        replica.apply(rev_msg);
        assert_eq!(replica.archived_rev, 7);

        // PR session from a visited worktree keeps its visited lane on an `archived_on_demand` replica.
        let mut visited_pr = pr(8, crate::model::PrState::Open, false, None);
        visited_pr.key = "org/repo#8".into();
        visited_pr.sessions = vec![PrSession { key: "claude:claude:arch1".into(), lane: "/visited".into(), pushes: 0, primary: None, via_helper: false }];
        let mut visited_board = Board { generated_at: 10, prs: vec![visited_pr], ..board(vec![lane("/home", vec![arch_for_visited()]), lane("/visited", vec![])]) };
        let visited_idx = crate::archived::ArchivedIndex::extract(&mut visited_board);
        let visited_snap = snapshot_with_archived_mode(&visited_board, &visited_idx, info("Mini"), false);
        let mut visited_out = Outbox::for_device(&new_knows);
        let mut visited_rep = Replica::default();
        visited_rep.apply(visited_out.next(&visited_snap).unwrap());
        let visited_pr_sessions = pr_sessions_for_windows("mini", &visited_rep);
        assert_eq!(visited_pr_sessions.len(), 1);
        assert_eq!(visited_pr_sessions[0].1.key, "@mini:claude:claude:arch1");
        assert_eq!(visited_pr_sessions[0].1.lane, "@mini:/visited");
    }

    fn arch_for_visited() -> Session {
        Session { archived: true, ..session("claude:claude:arch1", Status::Stopped) }
    }

    #[test]
    fn inline_archive_feed_veils_for_legacy_desktop_and_stays_unveiled_for_trusted_phone() {
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        let mut live_s = Session {
            archived: false,
            account: "work".into(),
            excerpt: Some("live confidential excerpt".into()),
            ..session("claude:work:live1", Status::Working)
        };
        live_s.chrome = Some(crate::model::ChromeTabs { tabs: vec![1], open: true, url: "https://secret.example/live".into(), title: "Live tab".into(), profile: None, profile_dir: None, at: 1 });
        live_s.browser_tabs.push(crate::model::BrowserTab { browser: crate::model::TabBrowser::Chrome, tab_id: Some("1".into()), window_id: None, url: "https://secret.example/live".into(), title: "Live tab".into(), profile: None, profile_dir: None, open: true, at: 1 });
        live_s.artifacts.push(crate::model::Artifact { url: "https://secret.example/art".into(), title: "Art".into(), note: None, at: 2 });
        let mut s = Session {
            archived: true,
            account: "work".into(),
            excerpt: Some("confidential excerpt".into()),
            queued: vec![crate::model::QueuedMessage::new("q1", 100, "secret queued prompt")],
            ..session("claude:work:secret1", Status::Stopped)
        };
        s.running = Some(crate::model::RunningIn { terminal: "Ghostty".into(), command: "secret-run".into(), yours: false });
        s.chrome = Some(crate::model::ChromeTabs { tabs: vec![1, 2], open: true, url: "https://secret.example/arch".into(), title: "Arch tab".into(), profile: None, profile_dir: None, at: 3 });
        s.browser_tabs.push(crate::model::BrowserTab { browser: crate::model::TabBrowser::Chrome, tab_id: Some("1".into()), window_id: None, url: "https://secret.example/arch".into(), title: "Arch tab".into(), profile: None, profile_dir: None, open: true, at: 3 });
        s.artifacts.push(crate::model::Artifact { url: "https://secret.example/doc".into(), title: "Doc".into(), note: None, at: 4 });
        let mut l = lane("/p/work", vec![live_s, s]);
        l.detail = Some("secret lane detail".into());
        let mut b = board(vec![l]);
        let idx = crate::archived::ArchivedIndex::extract(&mut b);

        let snap = snapshot_with_archived_for(&b, &idx, info("Book"), true, true, true, Some(&cfg));
        let legacy_knows: Vec<String> = codealong_peer::proto::KNOWS.into_iter().filter(|k| *k != codealong_peer::proto::ARCHIVED && *k != codealong_peer::proto::ARCHIVED_HINTS).map(String::from).collect();
        let modern_knows: Vec<String> = codealong_peer::proto::KNOWS.into_iter().map(String::from).collect();

        // Current untrusted Mac advertising ARCHIVED also gets cleared lane detail and veiled live sessions.
        let mut modern_mac_out = Outbox::for_device_trusted(&modern_knows, false);
        let modern_mac_msg = modern_mac_out.next(&snap).unwrap();
        assert!(modern_mac_msg.archived_on_demand);
        assert_eq!(modern_mac_msg.lanes[0].detail, None);
        assert_eq!(modern_mac_msg.lanes[0].sessions.len(), 1);
        let modern_mac_live = &modern_mac_msg.lanes[0].sessions[0];
        assert_eq!(modern_mac_live.excerpt, None);
        assert!(modern_mac_live.chrome.is_none());
        assert!(modern_mac_live.browser_tabs.is_empty());
        assert!(modern_mac_live.artifacts.is_empty());

        // Current trusted phone advertising ARCHIVED gets intact lane detail and unveiled live sessions.
        let mut modern_phone_out = Outbox::for_device_trusted(&modern_knows, true);
        let modern_phone_msg = modern_phone_out.next(&snap).unwrap();
        assert_eq!(modern_phone_msg.lanes[0].detail.as_deref(), Some("secret lane detail"));
        assert_eq!(modern_phone_msg.lanes[0].sessions[0].excerpt.as_deref(), Some("live confidential excerpt"));

        // When no boundary groups are configured, lane.detail is preserved for untrusted Macs;
        // when cfg is None (unreadable), snapshot creation fails closed.
        let no_boundary_snap = snapshot_with_archived_for(&b, &idx, info("Book"), true, true, true, Some(&crate::config::Config::default()));
        let mut no_b_legacy = Outbox::for_device_trusted(&legacy_knows, false);
        assert_eq!(no_b_legacy.next(&no_boundary_snap).unwrap().lanes[0].detail.as_deref(), Some("secret lane detail"));
        let fail_closed_snap = snapshot_with_archived_for(&b, &idx, info("Book"), true, true, true, None);
        let mut fc_modern = Outbox::for_device_trusted(&modern_knows, false);
        let fc_msg = fc_modern.next(&fail_closed_snap).unwrap();
        assert_eq!(fc_msg.lanes[0].detail, None);
        assert_eq!(fc_msg.lanes[0].sessions[0].excerpt, None);

        // Untrusted legacy Mac gets cleared lane detail AND boundary-veiled live + archived sessions.
        let mut mac_out = Outbox::for_device_trusted(&legacy_knows, false);
        let mac_msg = mac_out.next(&snap).unwrap();
        assert_eq!(mac_msg.lanes[0].detail, None);
        let mac_live = mac_msg.lanes[0].sessions.iter().find(|x| x.key == "claude:work:live1").unwrap();
        assert_eq!(mac_live.excerpt, None);
        assert!(mac_live.chrome.is_none());
        assert!(mac_live.browser_tabs.is_empty());
        assert!(mac_live.artifacts.is_empty());
        let mac_s = mac_msg.lanes[0].sessions.iter().find(|x| x.key == "claude:work:secret1").unwrap();
        assert_eq!(mac_s.excerpt, None);
        assert!(mac_s.queued.is_empty());
        assert!(mac_s.chrome.is_none());
        assert!(mac_s.browser_tabs.is_empty());
        assert!(mac_s.artifacts.is_empty());
        assert_eq!(mac_s.running.as_ref().map(|r| r.command.as_str()), Some(""));

        // Trusted phone gets intact lane detail and unveiled live + archived sessions.
        let mut phone_out = Outbox::for_device_trusted(&legacy_knows, true);
        let phone_msg = phone_out.next(&snap).unwrap();
        assert_eq!(phone_msg.lanes[0].detail.as_deref(), Some("secret lane detail"));
        let phone_live = phone_msg.lanes[0].sessions.iter().find(|x| x.key == "claude:work:live1").unwrap();
        assert_eq!(phone_live.excerpt.as_deref(), Some("live confidential excerpt"));
        assert!(phone_live.chrome.is_some());
        assert_eq!(phone_live.browser_tabs.len(), 1);
        assert_eq!(phone_live.artifacts.len(), 1);
        let phone_s = phone_msg.lanes[0].sessions.iter().find(|x| x.key == "claude:work:secret1").unwrap();
        assert_eq!(phone_s.excerpt.as_deref(), Some("confidential excerpt"));
        assert_eq!(phone_s.queued.iter().map(|q| q.text.as_str()).collect::<Vec<_>>(), vec!["secret queued prompt"]);
        assert!(phone_s.chrome.is_some());
        assert_eq!(phone_s.browser_tabs.len(), 1);
        assert_eq!(phone_s.artifacts.len(), 1);
    }

    /// Another machine's agents are in no incognito group here, so it's sent what one says of itself
    /// and none of its words, with no boundary set; your phone has it whole.
    #[test]
    fn an_incognito_sessions_words_stay_on_its_machine() {
        let said = |key: &str, incognito: Option<&str>| Session { excerpt: Some("The balance is".into()), incognito: incognito.map(String::from), ..session(key, Status::Idle) };
        let b = board(vec![lane("/p/work", vec![said("claude:atlas:kept", Some("claude:atlas:kept")), said("claude:atlas:plain", None)])]);
        let snap = snapshot_with_archived_for(&b, &crate::archived::ArchivedIndex::default(), info("Book"), true, true, true, Some(&crate::config::Config::default()));
        let knows: Vec<String> = codealong_peer::proto::KNOWS.into_iter().map(String::from).collect();
        let sent = |trusted: bool| -> Vec<Option<String>> { Outbox::for_device_trusted(&knows, trusted).next(&snap).unwrap().lanes[0].sessions.iter().map(|s| s.excerpt.clone()).collect() };
        let words = Some("The balance is".to_string());
        assert_eq!(sent(false), [None, words.clone()]);
        assert_eq!(sent(true), [words.clone(), words]);
    }

    /// What a PR's reviewer suggests you answer is its session's words: another Mac has them only
    /// where a session outside every boundary could, whichever feed it's sent.
    #[test]
    fn a_boundary_reviewers_questions_for_you_stay_on_its_mac() {
        use codealong_peer::pr::{PrQuestions, SharedReview};
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "Work".into(), accounts: vec!["work".into()], ..Default::default() });
        let knows = |archived: bool| -> Vec<String> { codealong_peer::proto::KNOWS.into_iter().filter(|k| archived || (*k != codealong_peer::proto::ARCHIVED && *k != codealong_peer::proto::ARCHIVED_HINTS)).map(String::from).collect() };
        // Whether the feed of a device that `knows` the archive or not has them, of a review by session `by`.
        let sent = |cfg: Option<&crate::config::Config>, by: Option<&str>, archived: bool, trusted: bool| {
            let asks = PrQuestions { from: 1, at: 2, agent: "Codex".into(), session: by.map(String::from), questions: vec![] };
            let asked = PrAsked { count: 1, at: 2, questions: vec![], agent: Some("Codex".into()), session: by.map(String::from), from: None, bot: None };
            let pr = crate::model::PrItem { shared_review: SharedReview { last_done: Some(2), asks: Some(asks), ..SharedReview::default() }, asked: Some(asked.clone()), ..pr(1, crate::model::PrState::Open, true, None) };
            let b = Board { prs: vec![pr], ..board(vec![lane("/p/work", vec![session("claude:work:s", Status::Idle)])]) };
            let snap = snapshot_with_archived_for(&b, &crate::archived::ArchivedIndex::default(), info("Book"), true, true, true, cfg);
            let msg = Outbox::for_device_trusted(&knows(archived), trusted).next(&snap).unwrap();
            let card = msg.prs.expect("the PRs").remove(0);
            let shared = card.shared_review.expect("its review");
            assert_eq!(shared.last_done, Some(2), "that it was reviewed is no secret");
            // What it asks you as you'd be shown it here is your phone's, and no session is named.
            let boundary = cfg.is_none_or(crate::boundary::any);
            assert_eq!(card.asked, (trusted || !boundary).then_some(PrAsked { session: None, ..asked }));
            shared.asks.is_some()
        };
        for archived in [true, false] {
            assert!(!sent(Some(&cfg), Some("claude:work:rev"), archived, false), "a boundary's");
            assert!(sent(Some(&cfg), Some("claude:claude:rev"), archived, false), "one outside it");
            assert!(!sent(Some(&cfg), None, archived, false), "nothing says whose");
            assert!(!sent(None, Some("claude:claude:rev"), archived, false), "settings that don't read");
            assert!(sent(Some(&cfg), Some("claude:work:rev"), archived, true), "your phone");
            assert!(sent(Some(&crate::config::Config::default()), None, archived, false), "no boundary");
        }
    }

    /// Your phone names who suggests the answers it shows: a teammate's agent, on its own card.
    #[test]
    fn a_phone_is_told_which_teammates_agent_asks() {
        let from = crate::model::AskedBy { id: "m-1".into(), name: "Sam’s agent".into(), project: "Northwind".into(), text: None, by: None };
        let asked = PrAsked { count: 1, at: 2, questions: vec![], agent: None, session: None, from: Some(from), bot: None };
        let b = Board { prs: vec![crate::model::PrItem { asked: Some(asked), ..pr(1, crate::model::PrState::Open, true, None) }], ..board(vec![]) };
        assert_eq!(pr_cards(&b)[0].asked.as_ref().unwrap().agent.as_deref(), Some("Sam’s agent"));
    }

    #[test]
    fn remote_archived_query_attaches_remapped_hints_and_scopes_cursor() {
        let mut l_pref = lane("/mini/north", vec![]);
        l_pref.project = "OldNorth".into();
        let mut l_other = lane("/mini/other", vec![]);
        l_other.project = "Other".into();
        let replica = Replica {
            lanes: vec![l_pref, l_other],
            archived_on_demand: true,
            archived_counts: BTreeMap::from([("/mini/north".into(), 1), ("/mini/other".into(), 1)]),
            ..Replica::default()
        };
        let map_lane = |l: &mut Lane| {
            if l.project == "OldNorth" {
                l.project = "Northwind".into();
            }
        };

        let q = crate::archived::ArchivedQuery {
            query: Some("Northwind deploy".into()),
            rank_project: Some("Northwind".into()),
            sort_by: Some(crate::archived::ArchivedSort::LastPromptAt),
            cursor: Some("@mini:2000:claude:claude:1".into()),
            limit: Some(25),
            ..Default::default()
        };

        let scoped = remote_archived_query(&q, "mini", &replica, map_lane).expect("query matches mini");
        assert_eq!(scoped.preferred_lane_ids.as_deref(), Some(&["/mini/north".to_string()][..]));
        assert_eq!(
            scoped.lane_projects.as_ref().and_then(|m| m.get("/mini/north")).map(String::as_str),
            Some("Northwind"),
        );
        assert_eq!(scoped.sort_by, Some(crate::archived::ArchivedSort::LastPromptAt));
        assert_eq!(scoped.cursor, crate::archived::cursor_for_source(q.cursor.as_deref(), Some("mini")));

        // Sender-side ArchivedIndex honors the remapped lane_projects hint and rejects the pre-remap name.
        let mut s = session("claude:claude:1", Status::Stopped);
        s.archived = true;
        s.title = "Deploy fix".into();
        s.last_activity = 2_000;
        s.last_prompt_at = 2_000;
        let mut sender_lane = lane("/mini/north", vec![s]);
        sender_lane.project = "OldNorth".into();
        let mut sender_board = board(vec![sender_lane]);
        let sender_idx = crate::archived::ArchivedIndex::extract(&mut sender_board);

        let tag = DeviceTag { short: "mini".into(), name: "Mini".into(), color: String::new(), online: true, last_seen: None };
        let q_remapped = crate::archived::ArchivedQuery { query: Some("Northwind deploy".into()), limit: Some(10), ..Default::default() };
        let scoped_remapped = remote_archived_query(&q_remapped, "mini", &replica, map_lane).expect("remapped matches mini");
        let page = map_remote_archived_page("mini", &tag, sender_idx.query(&scoped_remapped), map_lane);
        assert_eq!(page.total, 1);
        assert_eq!(page.items[0].lane.project, "Northwind");

        let q_old_name = crate::archived::ArchivedQuery { query: Some("OldNorth".into()), limit: Some(10), ..Default::default() };
        let scoped_old = remote_archived_query(&q_old_name, "mini", &replica, map_lane).expect("old name query dispatches");
        let old_page = map_remote_archived_page("mini", &tag, sender_idx.query(&scoped_old), map_lane);
        assert_eq!(old_page.total, 0);
        assert!(old_page.items.is_empty());
    }

    #[test]
    fn outbox_withholds_prs_while_prs_loading_and_sends_once_ready() {
        let mut pr1: crate::model::PrItem = serde_json::from_value(serde_json::json!({
            "key": "northwind/app#7",
            "repoSlug": "northwind/app",
            "repo": "app",
            "project": "Northwind",
            "number": 7,
            "title": "Fix queue",
            "url": "https://github.com/northwind/app/pull/7",
            "state": "open",
            "author": "sam",
            "mine": false,
            "reviewRequested": true,
            "head": "fix-queue",
            "base": "main",
            "checks": { "passed": 1, "failed": 0, "pending": 0, "skipped": 0, "failing": [] },
            "merge": "clean",
            "additions": 1,
            "deletions": 0,
            "changedFiles": 1,
            "createdAt": 1,
            "updatedAt": 10,
            "mergedAt": null,
            "closedAt": null,
            "lanes": [],
            "sessions": []
        }))
        .unwrap();
        pr1.shared_review.would = true;

        let knows = codealong_peer::proto::KNOWS.map(String::from);
        let ready_board = Board { generated_at: 100, prs: vec![pr1.clone()], lanes: vec![lane("/a", vec![])], ..Board::default() };
        let mut out_before = Outbox::for_device(&knows);
        let mut replica = Replica::default();
        replica.apply(out_before.next(&snapshot(&ready_board, info("Studio"))).unwrap());
        assert_eq!(replica.prs.len(), 1);

        // Resumed connection after restart: Studio hasn't finished its first GitHub poll yet, so
        // its board has no PRs and `prs_loading` is true. Outbox omits `prs`, keeping cached PRs.
        let mut out_resumed = Outbox::for_device(&knows);
        out_resumed.resume(replica.have());
        let startup_board = Board { generated_at: 200, prs: vec![], lanes: vec![lane("/a", vec![])], ..Board::default() };
        let loading_info = DeviceInfo { prs_loading: true, ..info("Studio") };
        let msg = out_resumed.next(&snapshot(&startup_board, loading_info.clone())).unwrap();
        assert!(!msg.full && msg.prs.is_none() && msg.device.as_ref().is_some_and(|d| d.prs_loading));
        replica.apply(msg);
        assert_eq!(replica.prs.len(), 1, "resumed feed during startup must not wipe cached PRs");

        // Full connection after restart (e.g., after a READS bump): `full: true` with `prs: None`
        // and `prs_loading: true` also preserves cached PRs until the first GitHub poll finishes.
        let mut out_full = Outbox::for_device(&knows);
        let full_loading = out_full.next(&snapshot(&startup_board, loading_info)).unwrap();
        assert!(full_loading.full && full_loading.prs.is_none());
        replica.apply(full_loading);
        assert_eq!(replica.prs.len(), 1, "full feed during startup must preserve cached PRs");

        // Once the first GitHub poll completes (`prs_loading: false`), Outbox sends the full PR
        // list (including an empty list if all PRs really closed).
        let after_poll = Board { generated_at: 300, prs: vec![], lanes: vec![lane("/a", vec![])], ..Board::default() };
        let done_msg = out_full.next(&snapshot(&after_poll, info("Studio"))).unwrap();
        assert_eq!(done_msg.prs.as_ref().map(Vec::len), Some(0));
        replica.apply(done_msg);
        assert!(replica.prs.is_empty(), "empty list replaces cached PRs once first poll finishes");
    }
}
