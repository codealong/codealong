//! What a device tells the devices it's linked with about itself: its name, and its board's
//! worktrees, sessions and plan usage, its PR list for a device that knows PRs, the schedules it
//! shares with your other machines for one that keeps them, and its bots for one that keeps them.
//! A connection starts with everything, then carries only the worktrees that changed and the ids of
//! the ones that left, and the PR list, the schedules and the bots again only when they changed
//! (the engine's peerfeed.rs cuts them from each board it publishes).
//!
//! The receiving device keeps a `Replica` of each linked device's feed. Keys from another device
//! go around with that device's short id in front (`remote_key`), so an id from there is never
//! taken for one here.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::bots::BotCard;
use crate::model::{Lane, Load, Session, Usage};
use crate::pr::PrCard;
use crate::schedules::Shared;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub name: String,
    pub app: String,
    /// Its linked devices may send prompts, answer approvals and start sessions there.
    #[serde(default)]
    pub remote_control: bool,
    /// Its first scan hasn't finished.
    #[serde(default)]
    pub loading: bool,
    /// Its first GitHub poll hasn't finished yet, so its PR list isn't ready to replace what
    /// peers kept from before it restarted.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prs_loading: bool,
    /// Where it stands among your machines for the automations they share, so that one of them
    /// runs each (a review of a PR that asks for yours): none from a phone, which runs nothing,
    /// and from machines before 2026-10-22, which share none and run their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shares: Option<Rank>,
    /// This machine never runs shared automations (PR reviews, `RunsOn::One` schedules) locally,
    /// while still sharing its own PRs (`SharedReview::owner`) for linked machines to review and
    /// keeping shared schedules in sync. Older builds ignore this field and see
    /// `shares: Some(Rank::Backup)` alongside `would: false` / `able: false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub offload_only: bool,
    /// How busy it is (the engine's load.rs), for choosing a machine to start a session on: none
    /// from a phone, and from machines before 2026-11-17.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load: Option<Load>,
    /// What waits on you there, and in what order its windows go to it, for a phone that lists the
    /// same: none from a phone, and from machines before 0.63.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue: Option<QueueSettings>,
}

/// `[queue]` in a machine's config.toml as its windows go by it (codealong-model's
/// `QueueCfg::settled`). Every field has a default, so a newer machine's or phone's reads here.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueSettings {
    /// The kinds that wait on you, the first first (codealong-model's `QUEUE_KINDS`). One that
    /// isn't there doesn't wait on you.
    pub order: Vec<String>,
    /// The todos that wait on you by their due date (the engine's barfeed.rs `todo_lists`), the
    /// most overdue first: only to a device of yours that watches this one (a phone), since another
    /// machine keeps its own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub due: Vec<DueTodo>,
    /// Within a kind, the latest to wait on you goes first, not the one that has waited longest.
    /// Todos keep their own order.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub newest_first: bool,
}

/// A todo that waits on you because it's due.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DueTodo {
    pub id: String,
    pub title: String,
    /// The project it's in there; empty until it has one.
    pub project: String,
    /// The day it's due, as `2026-10-03`.
    pub due: Option<String>,
    /// Since when it waits on you: the start of that day there.
    pub since: i64,
}

// Where a machine stands for the automations your machines share is plain data, in
// codealong-peer-types' model, where codealong-model's settings take it from without the rest of
// this crate.
pub use crate::model::Rank;

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct FeedMsg {
    pub rev: u64,
    /// Everything the sender has: the receiver drops what it had from it before.
    #[serde(default)]
    pub full: bool,
    #[serde(default)]
    pub generated_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceInfo>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lanes: Vec<Lane>,
    /// Every session's key, in order, for each lane in `lanes` that comes with only the sessions
    /// that changed in it: the rest are the receiver's own copies. Only to a device that says
    /// `proto::SESSIONS`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub keys: HashMap<String, Vec<String>>,
    /// Lanes that left, by id.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub gone: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<Vec<Usage>>,
    /// Each lane's hash as the sender worked it out, by id, for the lanes this message carries: the
    /// receiver keeps them and hands them back when it reconnects (`Msg::Have`).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub hashes: HashMap<String, u64>,
    /// The sender's PR list, whole, when it changed: only to a device that says it knows PRs
    /// (`proto::PRS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prs: Option<Vec<PrCard>>,
    /// The schedules the sender shares with your other machines, whole, when they changed: only to
    /// a device that says it keeps them (`proto::SCHEDULES`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub schedules: Option<Shared>,
    /// The sender's bots, whole, when they changed: only to a device that says it keeps them
    /// (`proto::BOTS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bots: Option<Vec<BotCard>>,
    /// Number of archived own sessions per lane id on the sender, when it changed: only sent to a
    /// device that says it queries archives on demand (`proto::ARCHIVED`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_counts: Option<BTreeMap<String, usize>>,
    /// True when the sender kept archived sessions off `lanes` because the receiver advertised
    /// `proto::ARCHIVED`. Never set for older peers.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub archived_on_demand: bool,
    /// Monotonic revision of the sender's archived index (`Board::archived_rev`), sent to peers
    /// advertising `proto::ARCHIVED` so metadata edits (rename/relabel) invalidate loaded lists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archived_rev: Option<u64>,
}

/// How this build reads a feed's lanes. A lane or a session that gains a field another device shows
/// bumps it: a build from before reads such a feed without the field and keeps the sender's hashes
/// all the same, so once it's updated, a resumed feed (`Replica::have`) would leave out every lane
/// that hasn't changed since, the field missing from them until they do. A copy kept with another
/// stamp is sent again whole instead. 1: `Session::pin`; 2: `Session::mode`; 3: `Session::effort`;
/// 4: `Session::queued_at`; 5: `Session::modes` and `SessionMode::id`; 6: `SessionLimit::continues`;
/// 7: `Session::queued`; 8: `Session::flagged`; 9: `Pr::stale_approval`; 10: `Helper::yours`;
/// 11: `SessionMode::expected`; 12: `Session::emblem` as an emoji or a picture; 13:
/// `Session::raised`; 14: `Session::side_answer`; 15: `Session::agent_seen`; 16: `Session::running`;
/// 17: `Session::labels`; 18: `Session::need`; 19: `Session::listening`; 20: `Session::finished`
/// and `SessionInsight::ending`; 21: `Session::aside`; 22: `Session::agents`; 23:
/// `SessionInsight::waits_until`; 24: `RunningIn::yours`; 25: `Session::api_error`; 26:
/// `Session::tasks`; 27: `Session::orchestrator`; 28: `Orchestrator::looked_at`; 29: `Session::signed_out`;
/// 30: `SessionInsight::waits_by_jev`; 31: `Session::peers`; 32: `Session::backdrop`, since taken out; 33:
/// `Session::snoozed_for_room`; 34: `Session::moved_to`; 35: `Session::snoozed_wake` and
/// `SessionInsight::snooze_for`; 36: `FeedMsg::archived_counts` and `FeedMsg::archived_on_demand`;
/// 37: `Session::returned_queued`; 38: `FeedMsg::archived_rev`; 39: `Session::held_messages`; 41:
/// `Session::bot`; 42: `Session::held_stamp`; 43: `Session::reading`; 44: `QueuedMessage::said`
/// and whose it is; 46: `QueuedMessage::own`; 47: `pr::Claim::reply_at`; 48:
/// `Session::waiting_helpers`; 49: `pr::Claim::written`, 50: helper delegation and bot worktrees;
/// 52: `Session::done`; 53: `pr::PrCard::helper_parents`; 54: `Session::done_after` and
/// `Session::done_after_kept`; 55: `Session::host_app`; 56: `Session::accept_all`; 58:
/// `Session::paged` and `Session::urgent`; 59: `Session::loud`; 60: `SessionBot::heard`;
/// 61: `pr::PrCard::bot`; 62: `SessionBot::asked_at`; 63: `pr::SharedReview::asks`;
/// 64: `pr::PrCard::asked`; 65: `Session::blocked` and `Session::blocked_replies`;
/// 66: `Session::incognito`.
pub const READS: u32 = 66;

/// What this device knows of a linked device's board, kept up to date by its feeds, and kept on disk
/// so a device that's asleep still shows as it was when last seen.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct Replica {
    pub rev: u64,
    pub generated_at: i64,
    pub device: DeviceInfo,
    pub lanes: Vec<Lane>,
    pub usage: Vec<Usage>,
    /// The sender's hash of each lane, as its feeds said, for resuming (`have`).
    #[serde(default)]
    pub hashes: HashMap<String, u64>,
    /// Its PR list, as its feeds last said; none from a device that sends none.
    #[serde(default)]
    pub prs: Vec<PrCard>,
    /// The schedules it shares, as its feeds last said.
    #[serde(default)]
    pub schedules: Shared,
    /// Its bots, as its feeds last said; none from a device that sends none.
    #[serde(default)]
    pub bots: Vec<BotCard>,
    /// Archived own session counts per lane id on the sender (`proto::ARCHIVED`).
    #[serde(default)]
    pub archived_counts: BTreeMap<String, usize>,
    /// True when the sender keeps archived sessions off `lanes` and serves them via
    /// `api::ARCHIVED_SESSIONS`.
    #[serde(default)]
    pub archived_on_demand: bool,
    /// Last `archived_rev` reported by the sender (`proto::ARCHIVED`).
    #[serde(default)]
    pub archived_rev: u64,
    /// How the build that read its last whole feed reads them (`READS`); 0 from builds before the
    /// stamp.
    #[serde(default)]
    pub reads: u32,
}

impl Replica {
    /// The lanes to tell the sender this device still has when it reconnects (`Msg::Have`): only
    /// ones whose hash it sent, so a lane from a sender that sends none is sent again. None from a
    /// copy another build read (`READS`), so it's sent again whole.
    pub fn have(&self) -> HashMap<String, u64> {
        if self.reads != READS {
            return HashMap::new();
        }
        self.lanes.iter().filter_map(|l| self.hashes.get(&l.id).map(|h| (l.id.clone(), *h))).collect()
    }

    /// The sender connected again, saying what it knows: a sender that doesn't know PRs sends no PR
    /// list, and a resumed feed (`have`) starts with none, so the one kept from before goes; so
    /// do its bots, from a sender that doesn't know them.
    pub fn heard_from(&mut self, knows: &[String]) {
        if !knows.iter().any(|k| k == crate::proto::PRS) {
            self.prs.clear();
        }
        if !knows.iter().any(|k| k == crate::proto::BOTS) {
            self.bots.clear();
        }
        if !knows.iter().any(|k| k == crate::proto::SCHEDULES) {
            self.schedules = Shared::default();
        }
        if !knows.iter().any(|k| k == crate::proto::ARCHIVED) {
            self.archived_counts.clear();
            self.archived_on_demand = false;
            self.archived_rev = 0;
        }
    }

    /// Reads why each session needs you where a copy kept from before `Session::need` doesn't
    /// say (`Session::fill_need`): what's kept on disk is shown before its device connects again.
    pub fn fill_needs(&mut self) {
        self.lanes.iter_mut().flat_map(|l| &mut l.sessions).for_each(Session::fill_need);
    }

    pub fn apply(&mut self, msg: FeedMsg) {
        if msg.full {
            // A restarting peer connecting before its first GitHub poll omits `prs` and marks
            // `prs_loading`: keep what it last told us until its first poll brings the whole list.
            let prs = (msg.prs.is_none() && msg.device.as_ref().is_some_and(|d| d.prs_loading))
                .then(|| std::mem::take(&mut self.prs))
                .unwrap_or_default();
            *self = Replica { reads: READS, prs, ..Replica::default() };
        }
        for id in &msg.gone {
            self.hashes.remove(id);
        }
        for l in &msg.lanes {
            match msg.hashes.get(&l.id) {
                Some(h) => self.hashes.insert(l.id.clone(), *h),
                None => self.hashes.remove(&l.id),
            };
        }
        self.rev = msg.rev;
        self.generated_at = msg.generated_at;
        if let Some(d) = msg.device {
            self.device = d;
        }
        if let Some(u) = msg.usage {
            self.usage = u;
        }
        if let Some(prs) = msg.prs {
            self.prs = prs;
        }
        if let Some(schedules) = msg.schedules {
            self.schedules = schedules;
        }
        if let Some(bots) = msg.bots {
            self.bots = bots;
        }
        if msg.archived_on_demand {
            self.archived_on_demand = true;
        }
        if let Some(counts) = msg.archived_counts {
            self.archived_counts = counts;
        }
        if let Some(rev) = msg.archived_rev {
            self.archived_rev = rev;
        }
        if !msg.gone.is_empty() {
            let gone: HashSet<&String> = msg.gone.iter().collect();
            self.lanes.retain(|l| !gone.contains(&l.id));
        }
        let mut at: HashMap<String, usize> = self.lanes.iter().enumerate().map(|(i, l)| (l.id.clone(), i)).collect();
        for mut l in msg.lanes {
            // A device from before `Session::need` sends none: this one reads it from the rest.
            l.sessions.iter_mut().for_each(Session::fill_need);
            if let Some(keys) = msg.keys.get(&l.id) {
                let had = at.get(&l.id).map(|&i| std::mem::take(&mut self.lanes[i].sessions)).unwrap_or_default();
                let mut had: HashMap<String, Session> = had.into_iter().map(|s| (s.key.clone(), s)).collect();
                let mut changed: HashMap<String, Session> = std::mem::take(&mut l.sessions).into_iter().map(|s| (s.key.clone(), s)).collect();
                l.sessions = keys.iter().filter_map(|k| changed.remove(k).or_else(|| had.remove(k))).collect();
                // A session this copy doesn't have: it isn't what the sender takes it for, so the
                // lane comes whole when the feed resumes.
                if l.sessions.len() != keys.len() {
                    self.hashes.remove(&l.id);
                }
            }
            match at.get(&l.id) {
                Some(&i) => self.lanes[i] = l,
                None => {
                    at.insert(l.id.clone(), self.lanes.len());
                    self.lanes.push(l);
                }
            }
        }
    }
}

/// A key from another device, as this device's windows get it.
pub fn remote_key(short: &str, key: &str) -> String {
    format!("@{short}:{key}")
}

/// The device's short id and its own key, for a key that came from another device.
pub fn split_remote(key: &str) -> Option<(&str, &str)> {
    key.strip_prefix('@')?.split_once(':')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(id: &str) -> Lane {
        crate::fixtures::lane(id, Vec::new())
    }

    #[test]
    fn a_full_feed_replaces_what_was_there() {
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 5, full: true, lanes: vec![lane("/old")], ..Default::default() });
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/new")], ..Default::default() });
        assert_eq!(replica.lanes.iter().map(|l| l.id.as_str()).collect::<Vec<_>>(), ["/new"]);
    }

    #[test]
    fn a_copy_an_older_build_kept_is_sent_again_whole() {
        // An older build read the feed without fields it didn't know, keeping the hashes; its
        // copy, saved without the stamp, asks for nothing to be left out.
        let older: Replica = serde_json::from_value(serde_json::json!({ "rev": 3, "generatedAt": 1, "device": { "name": "Mac", "app": "0.1.0", "remoteControl": false }, "lanes": [lane("/a")], "usage": [], "hashes": { "/a": 7 } })).unwrap();
        assert!(older.have().is_empty());
        // What this build reads whole it resumes from.
        let mut replica = older;
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/a")], hashes: HashMap::from([("/a".to_string(), 8)]), ..Default::default() });
        assert_eq!(replica.reads, READS);
        assert_eq!(replica.have(), HashMap::from([("/a".to_string(), 8)]));
    }

    #[test]
    fn a_need_unsaid_is_read_and_one_said_stands() {
        use crate::model::{Need, Status};
        let waits = |key: &str, need| Session { status: Status::Needs, excerpt: Some("Bash · `make`".into()), need, ..crate::fixtures::session(key) };
        let needs = |r: &Replica| r.lanes[0].sessions.iter().map(|s| s.need).collect::<Vec<_>>();
        // A feed from a build before `Session::need` says none, and one from a later build may
        // say one this build doesn't know: the first is read from the rest, the second stands.
        let mut replica = Replica::default();
        let sent = crate::fixtures::lane("/a", vec![waits("claude:claude:old", None), waits("claude:claude:later", Some(Need::Other))]);
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![sent.clone()], ..Default::default() });
        assert_eq!(needs(&replica), [Some(Need::Approval), Some(Need::Other)]);
        // A copy kept on disk from before it, shown before its device connects again.
        let mut kept = Replica { lanes: vec![sent], ..Replica::default() };
        kept.fill_needs();
        assert_eq!(needs(&kept), [Some(Need::Approval), Some(Need::Other)]);
    }

    #[test]
    fn deltas_replace_and_drop_lanes() {
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/a"), lane("/b")], ..Default::default() });
        let mut changed = lane("/a");
        changed.headline = "new".into();
        replica.apply(FeedMsg { rev: 2, lanes: vec![changed, lane("/c")], gone: vec!["/b".into()], ..Default::default() });
        assert_eq!(replica.lanes.iter().map(|l| (l.id.as_str(), l.headline.as_str())).collect::<Vec<_>>(), [("/a", "new"), ("/c", "")]);
        assert_eq!(replica.rev, 2);
    }

    #[test]
    fn a_lane_with_only_its_changed_sessions_keeps_the_rest() {
        let session = |key: &str, title: &str| Session { title: title.into(), ..crate::fixtures::session(key) };
        let mut replica = Replica::default();
        let first = crate::fixtures::lane("/a", vec![session("k1", "one"), session("k2", "two"), session("k3", "three")]);
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![first], hashes: HashMap::from([("/a".to_string(), 1)]), ..Default::default() });
        // k2 changed and moved first, k3 left, k4 came; k1 is this copy's own.
        let changed = crate::fixtures::lane("/a", vec![session("k2", "two again"), session("k4", "four")]);
        let keys = HashMap::from([("/a".to_string(), vec!["k2".to_string(), "k1".into(), "k4".into()])]);
        replica.apply(FeedMsg { rev: 2, lanes: vec![changed], keys, hashes: HashMap::from([("/a".to_string(), 2)]), ..Default::default() });
        let titles: Vec<(&str, &str)> = replica.lanes[0].sessions.iter().map(|s| (s.key.as_str(), s.title.as_str())).collect();
        assert_eq!(titles, [("k2", "two again"), ("k1", "one"), ("k4", "four")]);
        assert_eq!(replica.have(), HashMap::from([("/a".to_string(), 2)]));

        // One it doesn't have: the lane is kept as far as it goes, and comes whole on resuming.
        let keys = HashMap::from([("/a".to_string(), vec!["k1".to_string(), "k9".into()])]);
        replica.apply(FeedMsg { rev: 3, lanes: vec![crate::fixtures::lane("/a", vec![])], keys, hashes: HashMap::from([("/a".to_string(), 3)]), ..Default::default() });
        assert_eq!(replica.lanes[0].sessions.iter().map(|s| s.key.as_str()).collect::<Vec<_>>(), ["k1"]);
        assert!(replica.have().is_empty());
    }

    #[test]
    fn replicas_keep_the_hashes_they_were_sent() {
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, lanes: vec![lane("/a"), lane("/b")], hashes: HashMap::from([("/a".to_string(), 1), ("/b".to_string(), 2)]), ..Default::default() });
        assert_eq!(replica.have(), HashMap::from([("/a".to_string(), 1), ("/b".to_string(), 2)]));
        // A changed lane brings its new hash; a lane that left takes its hash with it; a lane sent
        // without one isn't claimed.
        replica.apply(FeedMsg { rev: 2, lanes: vec![lane("/a"), lane("/c")], hashes: HashMap::from([("/a".to_string(), 3)]), gone: vec!["/b".into()], ..Default::default() });
        assert_eq!(replica.have(), HashMap::from([("/a".to_string(), 3)]));
        // It survives the trip to disk.
        let back: Replica = serde_json::from_value(serde_json::to_value(&replica).unwrap()).unwrap();
        assert_eq!(back.have(), replica.have());
    }

    #[test]
    fn the_pr_list_is_replaced_whole_and_kept_when_a_feed_has_none() {
        let card = |n: u64| crate::pr::PrCard {
            key: format!("o/r#{n}"),
            repo: "o/r".into(),
            project: "P".into(),
            number: n,
            title: format!("PR {n}"),
            url: String::new(),
            state: crate::model::PrState::Open,
            author: None,
            mine: false,
            waits: n == 1, waits_to_merge: false, review_first: false,
            review_requested: n == 1,
            requested_by: None,
            requested_at: None,
            snoozed_until: None,
            snoozed_wake: None,
            pinned: false,
            head: "b".into(),
            base: None,
            checks: Default::default(),
            merge: Default::default(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            sessions: Vec::new(),
            session_lanes: Vec::new(),
            helper_parents: Vec::new(),
            helper_parent_lanes: Vec::new(),
            primary: None,
            primary_by: None,
            labels: Vec::new(),
            auto_review: None,
            shared_review: None,
            turn: None,
            bot: None,
            asked: None,
        };
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, prs: Some(vec![card(1), card(2)]), ..Default::default() });
        replica.apply(FeedMsg { rev: 2, lanes: vec![lane("/a")], ..Default::default() });
        assert_eq!(replica.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
        replica.apply(FeedMsg { rev: 3, prs: Some(vec![card(2)]), ..Default::default() });
        assert_eq!(replica.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [2]);
        // The sender comes back as a build that doesn't know PRs: the list kept goes, though the
        // feed that resumes is no full one.
        replica.heard_from(&["have".to_string(), "watch".into(), "cursor".into()]);
        replica.apply(FeedMsg { rev: 4, lanes: vec![lane("/a")], ..Default::default() });
        assert!(replica.prs.is_empty());
        // One that knows them keeps it until its feed says otherwise.
        replica.apply(FeedMsg { rev: 5, prs: Some(vec![card(3)]), ..Default::default() });
        replica.heard_from(&crate::proto::KNOWS.map(String::from));
        assert_eq!(replica.prs.len(), 1);
        // A feed from a device that sends none leaves none behind.
        let old: FeedMsg = serde_json::from_str(r#"{"rev":6,"full":true}"#).unwrap();
        replica.apply(old);
        assert!(replica.prs.is_empty());
    }

    #[test]
    fn the_shared_schedules_are_replaced_whole_and_go_with_a_build_that_keeps_none() {
        let shared = |id: &str| Shared { list: vec![crate::schedules::SharedSchedule { id: id.into(), able: true, ..Default::default() }], gone: Vec::new() };
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, schedules: Some(shared("s-1")), ..Default::default() });
        replica.apply(FeedMsg { rev: 2, lanes: vec![lane("/a")], ..Default::default() });
        assert!(replica.schedules.get("s-1").is_some());
        replica.apply(FeedMsg { rev: 3, schedules: Some(shared("s-2")), ..Default::default() });
        assert!(replica.schedules.get("s-1").is_none() && replica.schedules.get("s-2").is_some());
        // Back as a build that keeps none: what it said before goes.
        replica.heard_from(&[crate::proto::PRS.to_string()]);
        assert_eq!(replica.schedules, Shared::default());
    }

    #[test]
    fn the_bots_are_replaced_whole_and_go_with_a_build_that_keeps_none() {
        let card = |id: &str| BotCard { id: id.into(), slug: id.into(), name: format!("Bot {id}"), ..BotCard::default() };
        let ids = |r: &Replica| r.bots.iter().map(|b| b.id.clone()).collect::<Vec<_>>();
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, bots: Some(vec![card("b-1"), card("b-2")]), ..Default::default() });
        // A feed that doesn't carry them leaves them as they were.
        replica.apply(FeedMsg { rev: 2, lanes: vec![lane("/a")], ..Default::default() });
        assert_eq!(ids(&replica), ["b-1", "b-2"]);
        replica.apply(FeedMsg { rev: 3, bots: Some(vec![card("b-2")]), ..Default::default() });
        assert_eq!(ids(&replica), ["b-2"]);
        // An empty list is none left.
        replica.apply(FeedMsg { rev: 4, bots: Some(Vec::new()), ..Default::default() });
        assert!(replica.bots.is_empty());
        replica.apply(FeedMsg { rev: 5, bots: Some(vec![card("b-3")]), ..Default::default() });
        // Back as a build that knows them, they stay until its feed says otherwise; back as one
        // that doesn't, what it said before goes, though the feed that resumes is no full one.
        replica.heard_from(&crate::proto::KNOWS.map(String::from));
        assert_eq!(ids(&replica), ["b-3"]);
        replica.heard_from(&[crate::proto::PRS.to_string(), crate::proto::SCHEDULES.into()]);
        replica.apply(FeedMsg { rev: 6, lanes: vec![lane("/a")], ..Default::default() });
        assert!(replica.bots.is_empty());
        // Written to disk and read back, and read from a copy kept before bots.
        replica.apply(FeedMsg { rev: 7, bots: Some(vec![card("b-4")]), ..Default::default() });
        let back: Replica = serde_json::from_value(serde_json::to_value(&replica).unwrap()).unwrap();
        assert_eq!(ids(&back), ["b-4"]);
        let older: Replica = serde_json::from_value(serde_json::json!({ "rev": 3, "generatedAt": 1, "device": { "name": "Mac", "app": "0.1.0" }, "lanes": [], "usage": [] })).unwrap();
        assert!(older.bots.is_empty());
        // A feed from a build before bots says nothing of them; one from this build says them.
        let old: FeedMsg = serde_json::from_str(r#"{"rev":8}"#).unwrap();
        assert!(old.bots.is_none());
        let json = serde_json::to_string(&FeedMsg { rev: 9, bots: Some(vec![card("b-5")]), ..Default::default() }).unwrap();
        assert!(json.contains(r#""bots":[{"id":"b-5","slug":"b-5","name":"Bot b-5"}]"#), "{json}");
        assert!(!serde_json::to_string(&FeedMsg { rev: 9, ..Default::default() }).unwrap().contains("bots"));
    }

    #[test]
    fn what_waits_on_you_there_reads_from_older_and_newer_machines() {
        let read = |device: serde_json::Value| serde_json::from_value::<DeviceInfo>(device).unwrap().queue;
        assert_eq!(read(serde_json::json!({ "name": "Mac", "app": "0.62.0" })), None);
        let newer = read(serde_json::json!({ "name": "Mac", "app": "9.0.0", "queue": { "order": ["needs", "unread"], "aSettingToCome": true } })).unwrap();
        assert_eq!(newer, QueueSettings { order: vec!["needs".into(), "unread".into()], ..Default::default() });
        // Nothing due says nothing of it, nor does the longest wait first, which it is without it.
        assert_eq!(serde_json::to_string(&newer).unwrap(), r#"{"order":["needs","unread"]}"#);
        let stack = read(serde_json::json!({ "name": "Mac", "app": "0.63.0", "queue": { "order": ["needs", "unread"], "newestFirst": true } })).unwrap();
        assert!(stack.newest_first && !newer.newest_first);
    }

    #[test]
    fn remote_keys_split_back() {
        let k = remote_key("a1b2c3d4e5", "claude:claude:9f");
        assert_eq!(k, "@a1b2c3d4e5:claude:claude:9f");
        assert_eq!(split_remote(&k), Some(("a1b2c3d4e5", "claude:claude:9f")));
        assert_eq!(split_remote("claude:claude:9f"), None);
    }

    #[test]
    fn offload_only_omits_when_false_and_defaults_false_from_older_builds() {
        let plain = DeviceInfo { name: "Book".into(), app: "0.41.0".into(), shares: Some(Rank::First), ..Default::default() };
        let plain_json = serde_json::to_string(&plain).unwrap();
        assert!(!plain_json.contains("offloadOnly"), "{plain_json}");

        let off = DeviceInfo { name: "Book".into(), app: "0.41.0".into(), shares: Some(Rank::Backup), offload_only: true, ..Default::default() };
        let off_json = serde_json::to_string(&off).unwrap();
        assert!(off_json.contains(r#""shares":"backup""#) && off_json.contains(r#""offloadOnly":true"#), "{off_json}");
        let back: DeviceInfo = serde_json::from_str(&off_json).unwrap();
        assert!(back.offload_only && back.shares == Some(Rank::Backup));

        let older: DeviceInfo = serde_json::from_str(r#"{"name":"Mini","app":"0.31.1","shares":"first"}"#).unwrap();
        assert!(!older.offload_only && older.shares == Some(Rank::First));
    }

    #[test]
    fn prs_loading_preserves_cached_prs_across_full_feed_and_defaults_false_for_older_builds() {
        let plain = DeviceInfo { name: "Studio".into(), app: "0.41.0".into(), shares: Some(Rank::First), ..Default::default() };
        assert!(!serde_json::to_string(&plain).unwrap().contains("prsLoading"));
        let loading = DeviceInfo { prs_loading: true, ..plain.clone() };
        let loading_json = serde_json::to_string(&loading).unwrap();
        assert!(loading_json.contains(r#""prsLoading":true"#), "{loading_json}");
        let older: DeviceInfo = serde_json::from_str(r#"{"name":"Studio","app":"0.39.0"}"#).unwrap();
        assert!(!older.prs_loading);

        let card = |n: u64| crate::pr::PrCard {
            key: format!("northwind/app#{n}"),
            repo: "northwind/app".into(),
            project: "Northwind".into(),
            number: n,
            title: format!("PR {n}"),
            url: String::new(),
            state: crate::model::PrState::Open,
            author: None,
            mine: false,
            waits: true, waits_to_merge: false, review_first: false,
            review_requested: true,
            requested_by: None,
            requested_at: None,
            snoozed_until: None,
            snoozed_wake: None,
            pinned: false,
            head: "b".into(),
            base: None,
            checks: Default::default(),
            merge: Default::default(),
            additions: 0,
            deletions: 0,
            changed_files: 0,
            created_at: 0,
            updated_at: 0,
            merged_at: None,
            closed_at: None,
            sessions: Vec::new(),
            session_lanes: Vec::new(),
            helper_parents: Vec::new(),
            helper_parent_lanes: Vec::new(),
            primary: None,
            primary_by: None,
            labels: Vec::new(),
            auto_review: None,
            shared_review: None,
            turn: None,
            bot: None,
            asked: None,
        };
        let mut replica = Replica::default();
        replica.apply(FeedMsg { rev: 1, full: true, device: Some(plain.clone()), prs: Some(vec![card(1), card(2)]), ..Default::default() });
        assert_eq!(replica.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
        // Full reconnect while the sender's first GitHub poll is still running keeps cached PRs.
        replica.apply(FeedMsg { rev: 1, full: true, device: Some(loading), prs: None, ..Default::default() });
        assert_eq!(replica.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2]);
        assert!(replica.device.prs_loading);
        // Once the first poll completes, the sender replaces the PR list whole.
        replica.apply(FeedMsg { rev: 2, device: Some(plain), prs: Some(vec![card(2), card(3)]), ..Default::default() });
        assert_eq!(replica.prs.iter().map(|p| p.number).collect::<Vec<_>>(), [2, 3]);
        assert!(!replica.device.prs_loading);
    }
}
