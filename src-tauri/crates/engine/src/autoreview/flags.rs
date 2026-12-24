//! The providers out of a PR's automatic reviews: each flagged a conversation that reviewed it.
//!
//! A provider (the company that makes the model, `harness::provider_of`) that flags a review's
//! conversation is out of that PR's automatic reviews from then on, and of no other PR's: the
//! review it cut off and the rounds after it go to an account of another provider, among those
//! the reviewer config.toml names may start on (`taker`), in a new session that starts as a PR's
//! first review does. Nothing of the flagged conversation goes with it, and no other account of
//! the same provider is tried, which would be going round its flag. With no such account, the
//! PR's reviews pause until there's one (`Tracked::no_other`).
//!
//! What the board says of a flag is kept with the PR's rounds (`Tracked::flags`), since a session
//! another took the place of is archived and leaves the board. `judge` keeps it, once a board;
//! `out` says which providers are out, and everything else asks it. A flagged primary session
//! pauses its PR's reviews by itself (`review_seat`), and nothing here goes round that.

use super::execute::{kept_session, review_place};
use super::*;
use crate::config::SessionsCfg;
use crate::harness::provider_of;
use crate::start::GroupPick;

/// How the note of a part its provider's flag cut off ends, after who flagged it.
const CUT_OFF: &str = "flagged the conversation, so it wasn't told to carry on.";

/// A provider's flag on a conversation that reviewed a PR.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Flag {
    /// The company that flagged it. Empty when its model doesn't say, which could be any: no
    /// account is another provider's then.
    pub provider: String,
    pub session: String,
    /// When Codealong first saw it, as the board has no time for a flag.
    pub at: i64,
    /// You had the PR's own reviewer review it again on that provider since (`lifted_by`), so its
    /// automatic rounds go on there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub lifted: bool,
}

/// The flags that keep their providers out of a PR's automatic reviews now: the one place that
/// says so. None with Block automations for flagged sessions off.
pub(super) fn out<'a>(sessions: &SessionsCfg, t: Option<&'a Tracked>) -> Vec<&'a Flag> {
    t.filter(|_| sessions.block_flagged_sessions).map(|t| t.flags.iter().filter(|f| !f.lifted).collect()).unwrap_or_default()
}

/// The providers `out` keeps out, each once, first flagged first.
pub(super) fn providers_out(sessions: &SessionsCfg, t: Option<&Tracked>) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    for f in out(sessions, t) {
        if !all.contains(&f.provider) {
            all.push(f.provider.clone());
        }
    }
    all
}

/// Whether a PR's automatic reviews wait for an account of another provider that can take them.
pub(super) fn paused(sessions: &SessionsCfg, t: Option<&Tracked>) -> bool {
    t.is_some_and(|t| t.no_other) && !out(sessions, t).is_empty()
}

impl Tracked {
    /// Round `r` ended without a review because a provider that's out since flagged it: the
    /// commit goes to another provider (`Tracked::retries`). Kept only while the setting's on
    /// (`judge`), so nothing is handed over with it off.
    pub(super) fn flagged_out(&self, r: &Round) -> bool {
        r.stage == ReviewStage::Failed
            && !r.parts.is_empty()
            && r.parts.iter().all(|p| p.state == PartState::Failed && p.session.as_deref().is_some_and(|k| self.flags.iter().any(|f| !f.lifted && f.session == k)))
    }
}

/// What a part says once its provider's flag on `s` cut it off.
pub(super) fn cut_off_note(s: &Session) -> String {
    format!("{} {CUT_OFF}", provider_of(s.harness, s.model.as_deref()).unwrap_or("Its provider"))
}

/// The sessions here whose flag keeps automations off them.
pub(super) fn flagged_here(board: &Board) -> HashSet<&str> {
    board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).filter(|s| board.sessions.blocks(s)).map(|s| s.key.as_str()).collect()
}

/// The provider session `key` runs on, by its model where the board has it, else by its harness.
fn provider_of_key(board: &Board, key: &str) -> Option<&'static str> {
    match board.session(key) {
        Some((_, s)) => provider_of(s.harness, s.model.as_deref()),
        None => provider_of(harness_of_key(key)?, None),
    }
}

fn harness_of_key(key: &str) -> Option<Harness> {
    Some(crate::harness::named(key.split(':').next()?)?.harness())
}

/// The flags on conversations that reviewed the PR which `t` hasn't kept yet: those the board
/// shows (`flagged`, from `flagged_here`), and those an earlier version ended a round for, whose
/// session may be archived by now.
fn unkept(t: &Tracked, board: &Board, flagged: &HashSet<&str>, now: i64) -> Vec<Flag> {
    let ended = t.rounds.iter().flat_map(|r| r.parts.iter().map(move |p| (r, p))).filter(|(_, p)| p.state == PartState::Failed && p.note.as_deref().is_some_and(|n| n.ends_with(CUT_OFF)));
    let ended = ended.filter_map(|(r, p)| Some((p.session.as_deref()?, r.ended_at.unwrap_or(r.at))));
    let shown = t.asked().filter(|k| flagged.contains(k)).map(|k| (k, now));
    let mut new: Vec<Flag> = Vec::new();
    for (key, at) in ended.chain(shown) {
        if !t.flags.iter().chain(&new).any(|f| f.session == key) {
            new.push(Flag { provider: provider_of_key(board, key).unwrap_or_default().into(), session: key.into(), at, lifted: false });
        }
    }
    new
}

/// The provider whose flags end with `seat`'s session: you asked the PR's own reviewer for a
/// review by hand after the flag, and it started one on that same provider, which no other could
/// take. Its automatic rounds go on in that session, as they did in the one flagged.
fn lifted_by(t: &Tracked, seat: &Seat, board: &Board) -> Option<(&'static str, i64)> {
    let key = seat.session.as_deref().filter(|k| !t.flags.iter().any(|f| f.session == *k))?;
    let first = t.rounds.iter().find(|r| r.parts.iter().any(|p| p.session.as_deref() == Some(key)))?;
    first.by_hand.then_some(())?;
    Some((provider_of_key(board, key)?, first.at))
}

/// Keeps in `t` what `board` says of flags on the conversations that reviewed `pr`, and whether
/// an account of another provider can take its reviews over. True when that changed.
#[allow(clippy::too_many_arguments)]
pub(super) fn judge(t: &mut Tracked, pr: Option<&PrItem>, reviews: impl Fn(&PrItem) -> ReviewsCfg, cfg: &Config, board: &Board, flagged: &HashSet<&str>, now: i64) -> bool {
    if !board.sessions.block_flagged_sessions {
        let kept = t.no_other || !t.flags.is_empty();
        t.flags.clear();
        t.no_other = false;
        return kept;
    }
    let new = unkept(t, board, flagged, now);
    let mut changed = !new.is_empty();
    t.flags.extend(new);
    let Some(pr) = pr.filter(|_| !t.flags.is_empty()) else { return changed };
    let reviews = reviews(pr);
    if let Some((provider, at)) = lifted_by(t, &seat_for(&reviews, Some(t), &board.lanes, pr), board) {
        for f in t.flags.iter_mut().filter(|f| !f.lifted && f.provider == provider && f.at <= at) {
            f.lifted = true;
            changed = true;
        }
    }
    let under_way = t.rounds.last().is_some_and(|r| r.stage == ReviewStage::Reviewing && !r.parts.iter().any(|p| p.session.as_deref().is_some_and(|k| t.flags.iter().any(|f| f.session == k))));
    let none = !under_way && !out(&board.sessions, Some(t)).is_empty() && wanted_here(&reviews, board, pr, now) && nobody_takes(cfg, board, pr, &keep_off(seat_in(&reviews, Some(t), board, pr, now), Some(t), board), now);
    changed |= t.no_other != none;
    t.no_other = none;
    changed
}

/// `seat` kept off the providers that are out of its PR's reviews: a new session rather than one
/// on them, flagged or not.
pub(super) fn keep_off(mut seat: Seat, t: Option<&Tracked>, board: &Board) -> Seat {
    let flags = out(&board.sessions, t);
    seat.without = providers_out(&board.sessions, t);
    let on_one = |k: &str| flags.iter().any(|f| f.session == k) || provider_of_key(board, k).is_some_and(|p| flags.iter().any(|f| f.provider == p));
    if seat.session.as_deref().is_some_and(on_one) {
        seat.session = None;
    }
    seat
}

/// `since` (`since_done`), unless that review was written in a conversation its provider flagged and
/// `seat` keeps off that provider: the session that takes over reviews the whole pull request, as a
/// first review does, rather than going by that one's findings.
pub(super) fn since(seat: &Seat, t: Option<&Tracked>, since: Option<String>) -> Option<String> {
    let of_flagged = |head: &str| t.is_some_and(|t| t.last_done().is_some_and(|r| r.head == head) && done_unflagged(t).is_none());
    since.filter(|head| seat.without.is_empty() || !of_flagged(head))
}

/// The PR's last round that came to a review, unless a conversation its provider flagged wrote it:
/// what the reviewer that took over writes first is no follow-up to it, for its verifier either.
pub(super) fn done_unflagged(t: &Tracked) -> Option<&Round> {
    let flagged = |p: &Part| t.flags.iter().any(|f| !f.lifted && p.session.as_deref() == Some(f.session.as_str()));
    t.last_done().filter(|r| !r.parts.iter().any(flagged))
}

/// The providers the verifier of the last round's review `part` is kept off. None for a review
/// written in a conversation its provider flagged, which is kept as it was written: no other
/// provider's account is given it to verify.
pub(super) fn verifiers_without(sessions: &SessionsCfg, t: Option<&Tracked>, part: usize) -> Option<Vec<String>> {
    let wrote = t.and_then(|t| t.rounds.last()).and_then(|r| r.parts.get(part)).and_then(|p| p.session.as_deref());
    (!out(sessions, t).iter().any(|f| wrote == Some(f.session.as_str()))).then(|| providers_out(sessions, t))
}

/// `note`, a round's own words, beside `flagged` (`words`): nothing where it only says a flag cut
/// the round off, which `flagged` says in full.
pub(super) fn beside(note: Option<String>, flagged: Option<&str>) -> Option<String> {
    note.filter(|n| flagged.is_none() || !n.ends_with(CUT_OFF))
}

/// Whether account `a` on `model` (its own for none, and where its harness takes none from Codealong,
/// which would start it on its own all the same) is another provider's than all of `without`. One
/// whose provider can't be told (a Cursor account whose model isn't named, any OpenCode one) isn't:
/// it may well be the one that flagged the review.
fn another(a: &AccountCfg, model: Option<&str>, without: &[String]) -> bool {
    let Some(h) = crate::harness::of(a) else { return false };
    let runs = model.filter(|_| h.takes_model()).map(String::from).or_else(|| h.default_model(a));
    without.is_empty() || provider_of(h.harness(), runs.as_deref()).is_some_and(|p| !without.iter().any(|o| o.is_empty() || o == p))
}

/// Whether an account can start a review where `[reviews] start` says now.
pub(super) fn can_start(cfg: &Config) -> impl Fn(&AccountCfg) -> bool + '_ {
    let home = crate::util::home();
    move |a| review_place(a, cfg.reviews.start).is_some() && crate::harness::of(a).is_some_and(|h| h.cli_unavailable(a, &home).is_none())
}

/// Whether a round of `seat`'s has no session to go on in (`kept_session`, as `ask` picks it: one
/// on an account at its usage cap is no use), and no account to start one on, with its providers
/// out (`Seat::without`).
pub(super) fn nobody_takes(cfg: &Config, board: &Board, pr: &PrItem, seat: &Seat, now: i64) -> bool {
    if seat.without.is_empty() || kept_session(board, cfg, seat, now).is_some() {
        return false;
    }
    // Only Auto goes by the project its worktree is of.
    let lane = seat.account.is_none().then(|| crate::side::pr_lane(board, pr)).flatten();
    taker(cfg, board, seat, None, lane.map(|(l, _)| l.project.as_str()), can_start(cfg), now).is_none()
}

/// The account a round of `seat`'s starts on with the providers in `Seat::without` out: the one
/// its account, its routing group or Auto picks as ever (its strategy, the harness to `avoid`, the
/// boundary groups' rules) among the accounts it names that are another provider's on the model
/// they'd run, `can` start one, and have room. None when there's none: never one outside them.
pub(super) fn taker(cfg: &Config, board: &Board, seat: &Seat, avoid: Option<Harness>, project: Option<&str>, can: impl Fn(&AccountCfg) -> bool, now: i64) -> Option<GroupPick> {
    let named = seat.account.as_deref().map(str::trim).filter(|a| !a.is_empty()).unwrap_or(AUTO);
    let asked = seat.model.as_deref();
    let refused = crate::start::refused_accounts(&crate::start::all_sessions(&board.lanes), now);
    let takes = |a: &AccountCfg, model: Option<&str>| !a.disabled && can(a) && another(a, model, &seat.without) && !at_limit(board, &cfg.accounts, &refused, &a.name, model);
    let mut left = cfg.clone();
    let group = if named == AUTO { crate::config::auto_group(cfg, project) } else { named };
    // A group with an account on two models has it twice, and only one of them may do.
    let members = match left.routing.groups.iter_mut().find(|g| g.name == group).filter(|g| !g.members.is_empty()) {
        Some(g) => {
            g.members.retain(|m| cfg.accounts.iter().any(|a| a.name == m.account.trim() && takes(a, asked.or(Some(m.model.trim()).filter(|m| !m.is_empty())))));
            // Without members it would be every account's.
            if g.members.is_empty() {
                return None;
            }
            true
        }
        None => false,
    };
    let among = |off: Option<&str>| {
        let keep = |a: &AccountCfg| off != Some(a.name.as_str()) && if members { can(a) } else { takes(a, asked) };
        crate::start::resolve_group(&left, Some(board), named, project, &[], asked, avoid, true, now, keep).and_then(Result::ok)
    };
    let picked = match cfg.accounts.iter().find(|a| a.name == named && !cfg.routing.groups.iter().any(|g| g.name == named)) {
        Some(a) => takes(a, asked).then(|| GroupPick { account: a.name.clone(), model: None, effort: None, roomy: true }),
        // Another than the one whose turn stopped with an error, where there is one (`past_error`).
        None => seat.instead_of.as_deref().and_then(|off| among(Some(off))).or_else(|| among(None)),
    }?;
    let a = cfg.accounts.iter().find(|a| a.name == picked.account)?;
    another(a, asked.or(picked.model.as_deref()), &seat.without).then_some(picked)
}

/// What a PR's card says of `out`'s flags at `now`: who flagged its reviewer and since when, and
/// who reviews it instead, or that this PR's reviews are paused and what ends that. None with
/// none out.
pub(super) fn words(sessions: &SessionsCfg, t: Option<&Tracked>, now: i64) -> Option<String> {
    let flags = out(sessions, t);
    let latest = flags.iter().map(|f| f.at).max()?;
    let first = providers_out(sessions, t).into_iter().filter_map(|p| flags.iter().find(|f| f.provider == p)).map(|f| {
        let who = if f.provider.is_empty() { "Its reviewer's provider" } else { &f.provider };
        format!("{who} flagged the conversation of its reviewer ({})", crate::snoozewhen::words_at(f.at, now, &crate::schedules::rule::Local))
    });
    let said = first.collect::<Vec<_>>().join(", and ");
    if paused(sessions, t) {
        return Some(format!("{said}, and no account of another provider can take over, so automatic reviews of this pull request, and no other, are paused. They go on once one can, once you have the same reviewer review it yourself, or with Block automations for flagged sessions off (Settings › Automation)."));
    }
    let who = t.and_then(|t| taken_by(t, latest, &flags));
    Some(format!("{said}, so {} reviews this pull request from then on. Other pull requests aren't affected.", who.as_deref().unwrap_or("another provider")))
}

/// The account that has reviewed the PR since the last flag, `at`.
fn taken_by(t: &Tracked, at: i64, flags: &[&Flag]) -> Option<String> {
    let on_one = |k: &str| flags.iter().any(|f| f.session == k) || harness_of_key(k).and_then(|h| provider_of(h, None)).is_some_and(|p| flags.iter().any(|f| f.provider == p));
    let parts = t.rounds.iter().rev().filter(|r| r.at >= at).flat_map(|r| &r.parts);
    parts.filter(|p| !p.session.as_deref().is_some_and(on_one)).find_map(|p| {
        let of_session = p.session.as_deref().and_then(crate::boundary::account_of_key);
        of_session.or(p.pending.as_ref().map(|q| q.account.as_str())).or(p.account.as_deref()).map(String::from)
    })
}

/// What the card of a PR whose primary session `s` was flagged says: its reviews and what's sent
/// that session are paused, for this PR alone, and what ends that.
pub(super) fn opener_words(s: &Session) -> String {
    let who = provider_of(s.harness, s.model.as_deref()).unwrap_or("Its provider");
    format!("{who} flagged this pull request's primary session, so its automatic reviews and follow-ups, and no other pull request's, are paused until Block automations for flagged sessions is off (Settings › Automation). You can still start or send a review yourself.")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::autoreview::execute::came_to;
    use crate::autoreview::tests::{board, mine, on, own, pr, started, HEAD, MAKER, NEXT, NOW};
    use crate::config::{BoundaryCfg, GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
    use crate::fixtures;

    /// The reviewer's session on Codex, and the one that takes over on Claude Code.
    const CODEX: &str = "codex:codex:rev";
    const CLAUDE: &str = "claude:claude:rev2";
    const HOUR: i64 = 60 * 60_000;
    /// Once the branch has held still long enough for another round (`own::quiet_ms`).
    const LATER: i64 = NOW + HOUR;

    /// Its command is a wrapper of yours, which is never looked for (`harness::missing_program`): it
    /// can start sessions whatever is installed here.
    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: Some(format!("my-{harness}")), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    /// The accounts of `members` (`name`, `harness`, the group's model for it), in the group
    /// `reviewers`, tried in that order.
    fn config(members: &[(&str, &str, &str)]) -> Config {
        let mut cfg = Config::default();
        for (name, harness, _) in members {
            if !cfg.accounts.iter().any(|a| a.name == *name) {
                cfg.accounts.push(account(name, harness));
            }
        }
        let members = members.iter().map(|(name, _, model)| GroupMemberCfg { account: (*name).into(), model: (*model).into(), effort: String::new() }).collect();
        cfg.routing.groups = vec![RoutingGroupCfg { name: "reviewers".into(), strategy: RoutingStrategy::Fallback, members }];
        cfg
    }

    fn by_group(reviews: ReviewsCfg) -> ReviewsCfg {
        let mut own = reviews.own.clone();
        own.account = "reviewers".into();
        ReviewsCfg { account: "reviewers".into(), own, ..reviews }
    }

    fn due(r: &mut Reviewer, b: &Board, reviews: &ReviewsCfg, cfg: &Config, now: i64) -> Vec<Job> {
        r.due_with(b, reviews, cfg, &crate::util::home(), now)
    }

    /// Codex reviews commit `HEAD` of PR `first`, and is flagged partway through its turn.
    fn flagged(first: PrItem, reviews: &ReviewsCfg, cfg: &Config) -> (Reviewer, Board) {
        let mut r = Reviewer::default();
        let mut b = board(vec![first], vec![]);
        if b.prs[0].mine {
            b.lanes[0].sessions.push(fixtures::session(MAKER));
        }
        let job = due(&mut r, &b, reviews, cfg, NOW).pop().expect("a first round");
        r.told(&job, Went::Started(vec![started("reviewers", CODEX, NOW)]), NOW).unwrap();
        b.lanes[0].sessions.push(Session { harness: Harness::Codex, account: "codex".into(), flagged: true, live: false, cut_off: Some(NOW + 1), status: Status::Error, last_activity: NOW + 1, last_prompt_at: NOW, ..fixtures::session(CODEX) });
        assert!(due(&mut r, &b, reviews, cfg, NOW + 60_000).is_empty(), "the round ends at the flag, with nothing sent");
        assert_eq!(r.store.prs["o/r#7"].rounds[0].note.as_deref(), Some("OpenAI flagged the conversation, so it wasn't told to carry on."));
        (r, b)
    }

    /// The account a round's seat starts a new session on.
    fn starts_on(cfg: &Config, b: &Board, job: &Job) -> Result<String, String> {
        let Job::Review { seat, .. } = job else { panic!("{job:?}") };
        assert_eq!(seat.session, None, "a new session");
        reviewer_place(cfg, b, seat, None, None).map(|(account, ..)| account)
    }

    fn card(r: &Reviewer, b: &Board, reviews: &ReviewsCfg, now: i64) -> AutoReview {
        let mut prs = b.prs.clone();
        apply(&mut prs, &r.store, reviews, &b.sessions, &Default::default(), &b.lanes, &Default::default(), now);
        prs.remove(0).auto_review.expect("a card")
    }

    #[test]
    fn a_flagged_reviewers_commit_and_the_next_go_to_another_provider_in_a_new_session() {
        for (first, reviews) in [(pr(7, HEAD), by_group(on())), (mine(7, HEAD), by_group(own()))] {
            let cfg = config(&[("codex", "codex", ""), ("codex-2", "codex", ""), ("claude", "claude", "")]);
            let (mut r, mut b) = flagged(first, &reviews, &cfg);
            let jobs = due(&mut r, &b, &reviews, &cfg, LATER);
            let [job @ Job::Review { head, by_hand: false, since: None, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
            assert_eq!(head, HEAD, "the commit whose review was cut off");
            assert_eq!(starts_on(&cfg, &b, job).as_deref(), Ok("claude"), "not the flagged provider's other account");
            let cut_off = card(&r, &b, &reviews, LATER);
            assert_eq!((cut_off.stage, cut_off.note), (ReviewStage::Failed, None), "who flagged it is said once");
            assert!(cut_off.flagged.unwrap().contains("so another provider reviews this pull request"));
            r.told(job, Went::Started(vec![started("reviewers", CLAUDE, LATER + 1_000)]), LATER + 1_000).unwrap();
            assert!(!card(&r, &b, &reviews, LATER + 1_000).replaced.is_empty(), "the flagged session is done with");

            // The flagged session is archived, and off the board, by the next commit.
            b.lanes[0].sessions.retain(|s| s.key != CODEX);
            b.lanes[0].sessions.push(Session { status: Status::Unread, last_activity: LATER + 60_000, last_prompt_at: LATER + 1_000, live: false, ..fixtures::session(CLAUDE) });
            r.store.prs.get_mut("o/r#7").unwrap().rounds.last_mut().unwrap().stage = ReviewStage::Kept;
            b.prs[0].head_oid = Some(NEXT.into());
            due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
            let jobs = due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR);
            assert!(matches!(jobs.as_slice(), [Job::Review { head, seat, .. }] if head == NEXT && seat.session.as_deref() == Some(CLAUDE)), "the next round goes on where the last one was: {jobs:?}");

            let said = card(&r, &b, &reviews, NOW + 5 * HOUR).flagged.unwrap();
            assert!(said.starts_with("OpenAI flagged the conversation of its reviewer (") && said.ends_with("so claude reviews this pull request from then on. Other pull requests aren't affected."), "{said}");
        }
    }

    /// A Claude Code job whose turn a refusal ended is idle, as after any turn, with the refusal
    /// for its last words.
    #[test]
    fn a_refusal_is_no_review() {
        let (reviews, cfg) = (by_group(on()), config(&[("claude", "claude", ""), ("codex", "codex", "")]));
        let mut r = Reviewer::default();
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let job = due(&mut r, &b, &reviews, &cfg, NOW).pop().expect("a first round");
        r.told(&job, Went::Started(vec![started("reviewers", CLAUDE, NOW)]), NOW).unwrap();
        let s = Session { flagged: true, live: true, status: Status::Unread, last_activity: NOW + 50_000, last_prompt_at: NOW, ..fixtures::session(CLAUDE) };
        b.lanes[0].sessions.push(s.clone());
        let read = due(&mut r, &b, &reviews, &cfg, NOW + 60_000).pop().unwrap();
        assert!(matches!(&read, Job::Read { session, .. } if session == CLAUDE), "its turn is over: {read:?}");

        let said = |text: &str, refused: bool| crate::transcript::Item { refused, ..crate::transcript::item(NOW + 40_000, "agent", text) };
        let refusal = [said("I'll start with the lock.", false), said("API Error: Opus 5.5's safeguards flagged this message.", true)];
        let came = |items: &[crate::transcript::Item], flagged: bool| came_to(items, &s, NOW, flagged, NOW + 60_000);
        assert!(matches!(came(&[said("Sound.\nVerdict: approve", false)], true), Went::Read { .. }), "one written before the flag is read");
        assert!(matches!(came(&refusal, false), Went::Read { .. }), "nothing changes with the setting off");
        let went = came(&refusal, true);
        assert_eq!(went, Went::Failed("Anthropic flagged the conversation, so it wasn't told to carry on.".into()));

        r.told(&read, went, NOW + 60_000).unwrap();
        due(&mut r, &b, &reviews, &cfg, NOW + 61_000);
        let job = due(&mut r, &b, &reviews, &cfg, LATER).pop().expect("the same commit, on another provider");
        assert_eq!(starts_on(&cfg, &b, &job).as_deref(), Ok("codex"));
    }

    /// The account that took over has room for as long as its own cap says, not the usual one.
    #[test]
    fn the_one_that_took_over_pauses_at_its_usage_cap_and_goes_on_once_it_has_room() {
        let (reviews, mut cfg) = (by_group(on()), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        let job = due(&mut r, &b, &reviews, &cfg, LATER).pop().unwrap();
        r.told(&job, Went::Started(vec![started("reviewers", CLAUDE, LATER)]), LATER).unwrap();
        r.store.prs.get_mut("o/r#7").unwrap().rounds.last_mut().unwrap().stage = ReviewStage::Kept;
        b.lanes[0].sessions.push(Session { status: Status::Idle, last_activity: LATER + 60_000, last_prompt_at: LATER, live: false, ..fixtures::session(CLAUDE) });
        b.prs[0].head_oid = Some(NEXT.into());
        cfg.accounts[1].usage_cap = Some(70);
        let used = |percent: f64| {
            let meter = crate::model::Meter { key: "week".into(), label: "Week".into(), window: "week".into(), percent, resets_at: Some(NOW + 100 * HOUR), severity: crate::model::Severity::Normal, model: None };
            vec![crate::model::Usage { account: "claude".into(), harness: Harness::Claude, plan: None, meters: vec![meter], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }]
        };
        b.usage = used(75.0);
        due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
        assert!(due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR).is_empty(), "no round that couldn't start");
        assert!(card(&r, &b, &reviews, NOW + 5 * HOUR).flagged.unwrap().contains("are paused"));
        b.usage = used(20.0);
        let jobs = due(&mut r, &b, &reviews, &cfg, NOW + 6 * HOUR);
        assert!(matches!(jobs.as_slice(), [Job::Review { head, seat, .. }] if head == NEXT && seat.session.as_deref() == Some(CLAUDE)), "{jobs:?}");
    }

    #[test]
    fn with_no_other_provider_the_reviews_of_that_pr_alone_pause() {
        for members in [&[("codex", "codex", "")][..], &[("codex", "codex", ""), ("codex-2", "codex", "")], &[("codex", "codex", ""), ("cursor", "cursor", "gpt-5.5")]] {
            let (reviews, cfg) = (by_group(on()), config(members));
            let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
            b.prs.push(pr(8, HEAD));
            let jobs = due(&mut r, &b, &reviews, &cfg, LATER);
            let [job @ Job::Review { pr, .. }] = jobs.as_slice() else { panic!("{jobs:?}") };
            assert_eq!(pr.number, 8, "another pull request is reviewed as ever");
            assert_eq!(starts_on(&cfg, &b, job).as_deref(), Ok("codex"), "by the provider that flagged the first");
            b.prs[0].head_oid = Some(NEXT.into());
            due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
            assert!(!due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR).iter().any(|j| matches!(j, Job::Review { pr, .. } if pr.number == 7)), "nor at its next commit");
            let a = card(&r, &b, &reviews, NOW + 5 * HOUR);
            assert!(!a.holds && !a.behind);
            let said = a.flagged.unwrap();
            assert!(said.contains("this pull request, and no other, are paused. They go on once one can"), "{said}");

            // One comes to the group, and its reviews go on by themselves.
            let cfg = config(&[members, &[("claude", "claude", "")]].concat());
            let jobs = due(&mut r, &b, &reviews, &cfg, NOW + 6 * HOUR);
            let job = jobs.iter().find(|j| matches!(j, Job::Review { pr, .. } if pr.number == 7)).expect("a round once one can take it");
            assert_eq!(starts_on(&cfg, &b, job).as_deref(), Ok("claude"));
        }
    }

    #[test]
    fn a_member_counts_by_the_company_whose_model_it_runs() {
        let now = now_ms();
        let b = board(vec![pr(7, HEAD)], vec![]);
        let take = |cfg: &Config, account: &str, without: &[&str]| {
            let seat = Seat { without: without.iter().map(|w| w.to_string()).collect(), ..named_seat(account, "", "", None) };
            taker(cfg, &b, &seat, None, None, |_| true, now).map(|p| (p.account, p.model))
        };
        let on = |account: &str, model: &str| Some((account.to_string(), Some(model.to_string()).filter(|m| !m.is_empty())));
        // One account on two companies' models: only the model that's another's.
        let cfg = config(&[("codex", "codex", ""), ("agy", "antigravity", "claude-opus-5-5-high"), ("agy", "antigravity", "gemini-4-neon-xhigh"), ("claude", "claude", "")]);
        assert_eq!(take(&cfg, "reviewers", &["OpenAI"]), on("agy", "claude-opus-5-5-high"));
        assert_eq!(take(&cfg, "reviewers", &["OpenAI", "Anthropic"]), on("agy", "gemini-4-neon-xhigh"));
        assert_eq!(take(&cfg, "reviewers", &["OpenAI", "Anthropic", "Google"]), None);
        assert_eq!(take(&cfg, "reviewers", &[""]), None, "one that can't be told could be any of them");
        // A harness that runs others' models, with none named, may run the flagged one's.
        let cfg = config(&[("codex", "codex", ""), ("cursor", "cursor", "")]);
        assert_eq!(take(&cfg, "reviewers", &["OpenAI"]), None);
        // So may one Codealong starts on no model, whatever the group names for it.
        let cfg = config(&[("codex", "codex", ""), ("opencode", "opencode", "gemini-4-neon-xhigh")]);
        assert_eq!(take(&cfg, "reviewers", &["OpenAI"]), None);
        // An account outside the group is never one, nor any other where Settings names one.
        let mut cfg = config(&[("codex", "codex", "")]);
        cfg.accounts.push(account("claude", "claude"));
        assert_eq!(take(&cfg, "reviewers", &["OpenAI"]), None);
        assert_eq!(take(&cfg, "codex", &["OpenAI"]), None);
        assert_eq!(take(&cfg, "claude", &["OpenAI"]), on("claude", ""));
        // Auto may start on any that's on.
        assert_eq!(take(&cfg, AUTO, &["OpenAI"]).map(|(a, _)| a).as_deref(), Some("claude"));
        cfg.accounts[1].disabled = true;
        assert_eq!(take(&cfg, AUTO, &["OpenAI"]), None);
    }

    #[test]
    fn an_account_with_no_room_or_outside_its_boundary_doesnt_take_over() {
        let mut b = board(vec![pr(7, HEAD)], vec![]);
        let mut cfg = config(&[("codex", "codex", ""), ("claude", "claude", "")]);
        let seat = Seat { without: vec!["OpenAI".into()], ..named_seat("reviewers", "", "", None) };
        let take = |cfg: &Config, b: &Board| taker(cfg, b, &seat, None, None, |_| true, now_ms()).map(|p| p.account);
        assert_eq!(take(&cfg, &b).as_deref(), Some("claude"));
        b.usage = vec![crate::model::Usage { account: "claude".into(), harness: Harness::Claude, plan: None, meters: Vec::new(), as_of: Some(NOW), error: None, needs_sign_in: true, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }];
        assert_eq!(take(&cfg, &b), None, "signed out");
        b.usage.clear();
        // The whole group keeps to a boundary whose members must be on a commercial plan, which
        // this one's sign-in isn't known to be.
        cfg.boundaries = vec![BoundaryCfg { name: "work".into(), accounts: vec!["codex".into(), "claude".into()], require_commercial: true, ..BoundaryCfg::default() }];
        assert_eq!(take(&cfg, &b), None);
    }

    #[test]
    fn a_second_flag_rules_out_the_provider_that_took_over_too() {
        let (reviews, cfg) = (by_group(on()), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        let job = due(&mut r, &b, &reviews, &cfg, LATER).pop().unwrap();
        r.told(&job, Went::Started(vec![started("reviewers", CLAUDE, LATER + 1_000)]), LATER + 1_000).unwrap();
        b.lanes[0].sessions.push(Session { flagged: true, live: false, cut_off: Some(LATER + 2_000), status: Status::Error, last_activity: LATER + 2_000, last_prompt_at: LATER + 1_000, ..fixtures::session(CLAUDE) });
        for later in 1..4 {
            assert!(due(&mut r, &b, &reviews, &cfg, LATER + 2_000 + later * HOUR).is_empty(), "nobody is left, and neither is asked again");
        }
        let said = card(&r, &b, &reviews, NOW + 9 * HOUR).flagged.unwrap();
        assert!(said.contains("OpenAI flagged") && said.contains(", and Anthropic flagged") && said.contains("are paused"), "{said}");
    }

    /// The session that takes over is told nothing of what the flagged one found, and neither is
    /// another provider's verifier.
    #[test]
    fn an_earlier_review_of_the_flagged_session_isnt_handed_on() {
        let (reviews, cfg) = (by_group(ReviewsCfg { verify: true, ..on() }), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        // It reviewed the first commit, and was flagged at the next.
        let t = r.store.prs.get_mut("o/r#7").unwrap();
        t.rounds[0].stage = ReviewStage::Kept;
        t.rounds[0].parts[0].state = PartState::Done;
        assert_eq!(verifiers_without(&b.sessions, Some(t), 0), None, "kept as it was written");
        let mut cut = t.rounds[0].clone();
        (cut.head, cut.stage, cut.at) = (NEXT.into(), ReviewStage::Failed, NOW + 30_000);
        cut.parts[0].state = PartState::Failed;
        t.rounds.push(cut);
        b.prs[0].head_oid = Some(NEXT.into());
        due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
        let job = due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR).pop().expect("the cut-off commit's review");
        assert!(matches!(&job, Job::Review { head, since: None, .. } if head == NEXT), "the whole pull request, as a first review: {job:?}");
        assert_eq!(starts_on(&cfg, &b, &job).as_deref(), Ok("claude"));

        // Its own review is what its later rounds go by.
        let at = NOW + 5 * HOUR;
        r.told(&job, Went::Started(vec![started("reviewers", CLAUDE, at)]), at).unwrap();
        b.lanes[0].sessions.push(Session { status: Status::Unread, last_activity: at + 60_000, last_prompt_at: at, live: false, ..fixtures::session(CLAUDE) });
        let read = due(&mut r, &b, &reviews, &cfg, at + 61_000).pop().unwrap();
        r.told(&read, Went::Read { review: "A lock is missing.\nVerdict: request changes".into(), agent: "Claude Code".into() }, at + 62_000).unwrap();
        let verify = due(&mut r, &b, &reviews, &cfg, at + 63_000).pop().unwrap();
        assert!(matches!(verify, Job::Verify { is_rereview: false, .. }), "nor is its first review verified as a follow-up: {verify:?}");
        let t = r.store.prs.get_mut("o/r#7").unwrap();
        assert_eq!(verifiers_without(&b.sessions, Some(t), 0), Some(vec!["OpenAI".into()]));
        t.rounds.last_mut().unwrap().stage = ReviewStage::Kept;
        let seat = keep_off(named_seat("reviewers", "", "", None), Some(t), &b);
        assert_eq!(since(&seat, Some(t), Some(NEXT.into())).as_deref(), Some(NEXT));
    }

    #[test]
    fn a_flagged_primary_session_still_pauses_whoever_could_review() {
        let (reviews, cfg) = (by_group(own()), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(mine(7, HEAD), &reviews, &cfg);
        b.lanes[0].sessions[0].flagged = true;
        assert!(due(&mut r, &b, &reviews, &cfg, LATER).is_empty());
        let said = card(&r, &b, &reviews, LATER).flagged.unwrap();
        assert!(said.starts_with("Anthropic flagged this pull request's primary session"), "{said}");
    }

    #[test]
    fn with_the_setting_off_nothing_is_handed_over() {
        let (reviews, cfg) = (by_group(on()), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        b.sessions.block_flagged_sessions = false;
        assert!(due(&mut r, &b, &reviews, &cfg, LATER).is_empty(), "the commit had its round");
        let t = &r.store.prs["o/r#7"];
        assert!(t.flags.is_empty() && !t.no_other);
        assert_eq!(card(&r, &b, &reviews, LATER).flagged, None);
        b.prs[0].head_oid = Some(NEXT.into());
        due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
        let jobs = due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR);
        assert!(matches!(jobs.as_slice(), [Job::Review { seat, .. }] if seat.without.is_empty() && seat.session.as_deref() == Some(CODEX)), "the next goes on in the same session: {jobs:?}");
    }

    #[test]
    fn a_review_by_hand_on_the_same_provider_ends_the_pause() {
        let (reviews, cfg) = (by_group(on()), config(&[("codex", "codex", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        due(&mut r, &b, &reviews, &cfg, LATER);
        assert!(paused(&b.sessions, r.store.prs.get("o/r#7")));
        let again = "codex:codex:again";
        let job = Job::Review { pr: b.prs[0].clone(), head: HEAD.into(), since: None, prev_diff_hash: None, seat: named_seat("reviewers", "", "", None), by_hand: true };
        r.told(&job, Went::Started(vec![started("reviewers", again, LATER + 1_000)]), LATER + 1_000).unwrap();
        r.store.prs.get_mut("o/r#7").unwrap().rounds.last_mut().unwrap().stage = ReviewStage::Kept;
        b.lanes[0].sessions.push(Session { harness: Harness::Codex, account: "codex".into(), status: Status::Idle, last_activity: LATER + 2_000, last_prompt_at: LATER + 1_000, ..fixtures::session(again) });
        b.prs[0].head_oid = Some(NEXT.into());
        due(&mut r, &b, &reviews, &cfg, NOW + 3 * HOUR);
        let jobs = due(&mut r, &b, &reviews, &cfg, NOW + 5 * HOUR);
        assert!(matches!(jobs.as_slice(), [Job::Review { seat, .. }] if seat.session.as_deref() == Some(again)), "{jobs:?}");
        assert_eq!(card(&r, &b, &reviews, NOW + 5 * HOUR).flagged, None);
    }

    /// 0.61 ended a flagged round without keeping whose flag it was, and its session may have been
    /// archived since.
    #[test]
    fn a_round_an_earlier_version_ended_at_a_flag_is_handed_over_too() {
        let (reviews, cfg) = (by_group(on()), config(&[("codex", "codex", ""), ("claude", "claude", "")]));
        let (mut r, mut b) = flagged(pr(7, HEAD), &reviews, &cfg);
        let t = r.store.prs.get_mut("o/r#7").unwrap();
        t.flags.clear();
        let note = "Its provider flagged the conversation, so it wasn't told to carry on.";
        t.rounds[0].note = Some(note.into());
        t.rounds[0].parts[0].note = Some(note.into());
        b.lanes[0].sessions.clear();
        let job = due(&mut r, &b, &reviews, &cfg, NOW + HOUR).pop().expect("the commit's review, on another provider");
        assert_eq!(starts_on(&cfg, &b, &job).as_deref(), Ok("claude"));
        assert_eq!(r.store.prs["o/r#7"].flags, [Flag { provider: "OpenAI".into(), session: CODEX.into(), at: NOW + 60_000, lifted: false }]);
    }

    #[test]
    fn flags_are_kept_across_launches() {
        let t = Tracked { flags: vec![Flag { provider: "OpenAI".into(), session: CODEX.into(), at: NOW, lifted: false }], no_other: true, ..Tracked::default() };
        let kept = serde_json::to_value(&t).unwrap();
        assert_eq!(kept["flags"], serde_json::json!([{ "provider": "OpenAI", "session": CODEX, "at": NOW }]));
        assert_eq!(serde_json::from_value::<Tracked>(kept).unwrap(), t);
        assert_eq!(serde_json::from_str::<Tracked>("{}").unwrap(), Tracked::default(), "one kept before flags were");
    }
}
