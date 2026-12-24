//! The automations your machines share, so that one of them runs each rather than every one: the
//! review of a PR that asks for yours or of one of yours (autoreview.rs `reviewer_of`, `own`), and a
//! schedule that runs on one of your machines (schedules/machines.rs `line`). Each machine works out the same one by itself,
//! from what every machine says of itself in its feed (peerfeed.rs): where it stands (`[devices]
//! automations`, a first choice, a backup, or never), how busy it is (`LoadLevel`), what it would
//! run, and where what it ran stands.
//! Nothing is voted on or locked: the machine that's around, would run the thing and comes first
//! in line runs it, and the others show it as that machine's.
//!
//! A machine is around while it's connected, and for `AWAY_AFTER_MS` after it was last heard from,
//! so a connection that drops for a moment (a network that changed, a device waking) doesn't hand
//! its work to another. One asleep, closed or off for longer is passed over, and its work goes to
//! the next in line. Machines on builds that share nothing (before 2026-10-22) don't count: they
//! run their own, as before, and phones run nothing.

use crate::config_types::AutomationsRank;
use codealong_peer_types::model::LoadLevel;
use codealong_peer_types::pr::PrCard;
use codealong_peer_types::schedules::Shared;

/// How long a machine that was connected counts as around after it was last heard from.
pub const AWAY_AFTER_MS: i64 = 5 * 60_000;

/// Your machines as shared automations go by them: this one, and the others that share.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Machines {
    /// This machine, while it shares (`[devices]` is on).
    pub me: Option<Me>,
    pub others: Vec<Machine>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Me {
    /// Its device key, as hex.
    pub key: String,
    pub rank: AutomationsRank,
    /// This machine's current load level (load.rs), when measured.
    pub load: Option<LoadLevel>,
}

/// Another machine of yours that shares, as its feed last said.
#[derive(Clone, Debug, PartialEq)]
pub struct Machine {
    /// Its device key, as hex.
    pub key: String,
    pub name: String,
    pub rank: AutomationsRank,
    /// Its load level as its feeds last said (once caught up on the current connection), when known.
    pub load: Option<LoadLevel>,
    pub online: bool,
    pub last_seen: Option<i64>,
    /// When its last feed came, which says what it ran since: a connection closing is no word
    /// from it.
    pub fed_at: Option<i64>,
    /// Its PR list, each with whether it would review the PR and where its own review stands.
    pub prs: Vec<PrCard>,
    /// The schedules it shares, each with whether it can run it and what it has run.
    pub schedules: Shared,
    /// Its first GitHub poll hasn't finished yet since it started (`DeviceInfo::prs_loading`),
    /// while it's connected: its PR list isn't complete yet.
    pub prs_loading: bool,
}

impl Machine {
    /// Connected, or heard from a moment ago.
    pub fn around(&self, now: i64) -> bool {
        self.online || self.last_seen.is_some_and(|t| now - t < AWAY_AFTER_MS)
    }

    /// Its card for PR `key` (`owner/name#number`), when it lists it.
    pub fn pr(&self, key: &str) -> Option<&PrCard> {
        self.prs.iter().find(|c| c.key.eq_ignore_ascii_case(key))
    }

    /// Its short id, which keys from there carry here (`feed::remote_key`).
    pub fn short(&self) -> &str {
        &self.key[..self.key.len().min(10)]
    }
}

impl Machines {
    /// Returns a copy with this machine's current load level filled in on `me`, for board
    /// composition (`engine/publish.rs`): `peers` doesn't hold `engine.load` directly.
    pub fn with_my_load(&self, load: Option<LoadLevel>) -> Self {
        let mut out = self.clone();
        if let Some(me) = &mut out.me {
            me.load = load;
        }
        out
    }

    /// Whether this machine may run shared automations locally: true when sharing is off, or when
    /// `[devices] automations` is `first` or `backup`; false when set to `never`.
    pub fn runs_locally(&self) -> bool {
        self.me.as_ref().is_none_or(|m| m.rank.runs_locally())
    }

    /// Whether `other` says what this does but when each connected machine was last heard from
    /// and fed. Those move with every feed (one every second or two from a linked Mac) and are
    /// read only against minutes (a schedule's settling) while it's connected, so the engine keeps
    /// them without composing a board for them, which would come out the same (engine.rs
    /// `Msg::Machines`). An offline machine's still count: a reconnect and drop batched into one
    /// view moves only its `last_seen`, and that can make it around again (`around`).
    pub fn same_but_times(&self, other: &Machines) -> bool {
        let timeless = |m: &Machines| Machines { others: m.others.iter().map(|o| if o.online { Machine { last_seen: None, fed_at: None, ..o.clone() } } else { o.clone() }).collect(), ..m.clone() };
        timeless(self) == timeless(other)
    }
}

/// Whether a machine's load puts it in the strained bucket (yielding shared work to any machine
/// that isn't strained).
pub fn strained(load: Option<LoadLevel>) -> bool {
    load == Some(LoadLevel::Strained)
}

/// Where a machine goes in line for shared work: non-strained machines before strained ones (even
/// over `First`), then first choices before backups, then calm before busy (unknown treated as
/// busy so it neither jumps ahead of a calm peer nor looks strained), then by device key, the same
/// on every machine.
pub fn place(rank: AutomationsRank, load: Option<LoadLevel>, key: &str) -> (bool, AutomationsRank, LoadLevel, &str) {
    (strained(load), rank, load.unwrap_or(LoadLevel::Busy), key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(online: bool, last_seen: Option<i64>, load: Option<LoadLevel>) -> Machine {
        Machine { key: "aa".into(), name: "Mini".into(), rank: AutomationsRank::First, load, online, last_seen, fed_at: last_seen, prs: Vec::new(), schedules: Shared::default(), prs_loading: false }
    }

    #[test]
    fn a_machine_stays_around_for_a_while_after_it_was_last_heard_from() {
        assert!(mk(true, None, None).around(0));
        assert!(mk(false, Some(1_000), None).around(1_000 + AWAY_AFTER_MS - 1));
        assert!(!mk(false, Some(1_000), None).around(1_000 + AWAY_AFTER_MS));
        assert!(!mk(false, None, None).around(0), "never heard from");
    }

    #[test]
    fn place_prefers_unstrained_then_rank_then_load_then_key() {
        use AutomationsRank::{Backup, First};
        use LoadLevel::{Busy, Calm, Strained};

        // Without load measurements, first choices go before backups, then keys settle it.
        assert!(place(First, None, "ff") < place(Backup, None, "00"));
        assert!(place(Backup, None, "0a") < place(Backup, None, "0b"));

        // Non-strained beats strained even when the strained machine is First and the other is Backup.
        assert!(place(Backup, Some(Busy), "ff") < place(First, Some(Strained), "00"));
        assert!(place(Backup, Some(Calm), "ff") < place(First, Some(Strained), "00"));

        // Among non-strained machines, First stays ahead of Backup even when First is Busy and Backup is Calm.
        assert!(place(First, Some(Busy), "ff") < place(Backup, Some(Calm), "00"));

        // Within the same rank and non-strained, Calm beats Busy (and unknown), then device key.
        assert!(place(First, Some(Calm), "ff") < place(First, Some(Busy), "00"));
        assert!(place(First, Some(Calm), "ff") < place(First, None, "00"));
        assert!(place(First, Some(Busy), "0a") < place(First, Some(Busy), "0b"));

        // When every machine is strained, fall back to First before Backup, then key.
        assert!(place(First, Some(Strained), "ff") < place(Backup, Some(Strained), "00"));
    }

    #[test]
    fn with_my_load_and_runs_locally_reflect_me() {
        let base = Machines { me: Some(Me { key: "aa".into(), rank: AutomationsRank::Never, load: None }), others: Vec::new() };
        assert!(!base.runs_locally());
        assert!(Machines::default().runs_locally(), "standalone machine runs locally");
        let loaded = base.with_my_load(Some(LoadLevel::Strained));
        assert_eq!(loaded.me.as_ref().and_then(|m| m.load), Some(LoadLevel::Strained));
    }

    #[test]
    fn a_feed_that_moves_only_the_times_says_the_same() {
        let m = |online: bool, at: i64, load: Option<LoadLevel>| Machines { me: None, others: vec![mk(online, Some(at), load)] };
        assert!(m(true, 1_000, Some(LoadLevel::Calm)).same_but_times(&m(true, 2_000, Some(LoadLevel::Calm))));
        assert!(!m(true, 1_000, Some(LoadLevel::Calm)).same_but_times(&m(true, 2_000, Some(LoadLevel::Strained))), "load level change triggers recomposition");
        assert!(!m(true, 1_000, None).same_but_times(&m(false, 1_000, None)), "gone offline");
        assert!(!m(true, 1_000, None).same_but_times(&Machines::default()), "one fewer");
        // A reconnect and drop in one view: still offline, but heard from again, so around again.
        assert!(!m(false, 1_000, None).same_but_times(&m(false, 1_000 + AWAY_AFTER_MS, None)), "an offline machine heard from");
    }
}
