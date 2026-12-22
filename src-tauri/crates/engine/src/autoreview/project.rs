//! Board projection and display helpers for automatic pull request reviews.

use super::*;

pub(super) fn end(r: &mut Round, stage: ReviewStage, note: Option<String>, now: i64) {
    r.stage = stage;
    r.note = note;
    r.ended_at = Some(now);
}

/// Records the parts returned when a review round starts, storing its normalized `diff_hash` so
/// pure rebases onto a newer base commit can skip redundant re-reviews.
#[allow(clippy::too_many_arguments)]
pub(super) fn record_started(t: &mut Tracked, pr: &PrItem, head: &str, since: Option<&str>, by_hand: bool, seat: &Seat, parts: Vec<Part>, diff_hash: Option<String>, now: i64) -> Result<(), Said> {
    for p in &parts {
        if let Some(s) = &p.session {
            t.sessions.insert(p.who.clone(), s.clone());
        }
    }
    let failed: Vec<String> = parts.iter().filter(|p| p.state == PartState::Failed).map(|p| p.note.clone().unwrap_or_else(|| "it didn't start".into())).collect();
    let none = failed.len() == parts.len();
    let after = t.rounds.last().filter(|r| r.head == head && r.errored()).map(|r| after_error(r, seat.instead_of.as_deref()));
    let mut r = Round::new(head, if none { ReviewStage::Failed } else { ReviewStage::Reviewing }, now);
    let said = if none {
        r.note = Some(failed.join(" "));
        Err(Said { text: format!("Codealong couldn't start a review of {}: {}", pr.key, failed.join("; ")), again: Some(pr.key.clone()) })
    } else {
        r.note = after;
        Ok(())
    };
    r.parts = parts;
    r.since = since.map(String::from);
    r.by_hand = by_hand;
    r.diff_hash = diff_hash;
    r.reply_at = Some(author_reply(pr).unwrap_or(0));
    t.rounds.push(r);
    said
}

impl Reviewer {
    /// Whether session `key` is kept for a reviewer's next round of a PR, made your own or not: the
    /// round is sent to it.
    pub fn keeps(&self, key: &str) -> bool {
        self.store.prs.values().any(|t| t.sessions.values().any(|s| s == key))
    }
}

/// The PR each session reviews, by the session's key: every session a round of a PR's reviews
/// asked, and the one kept for its next round; and among `sessions`, one no round holds whose
/// first prompt opens as a review of a PR here does, started since its first round
/// (`opens_review_of`). That one's start named no session and it showed only after its round
/// gave up on it, or once a later round had begun, so nothing took it up (`Tracked::take_up`);
/// it's a review of the PR all the same. Each is a helper of that PR (`Session::helper`), out of
/// your lists and queues while it doesn't need you, and listed on the PR's card.
pub fn reviewers<'a>(store: &'a Store, sessions: &[Session]) -> HashMap<String, &'a str> {
    let mut out = HashMap::new();
    for (pr, t) in &store.prs {
        for key in t.asked() {
            out.insert(key.to_string(), pr.as_str());
        }
    }
    // Only a prompt that opens as a review does is matched against each PR.
    let maybe = |f: &str| f.get(..OPENS.len()).is_some_and(|o| o.eq_ignore_ascii_case(OPENS));
    for s in sessions {
        let Some(first) = s.first_prompt.as_deref().filter(|f| s.visitor.is_none() && maybe(f)) else { continue };
        if out.contains_key(&s.key) {
            continue;
        }
        let started = s.started_at.unwrap_or(s.last_activity);
        let since = |t: &Tracked| t.rounds.iter().map(|r| r.at).min().is_some_and(|at| started >= at - 60_000);
        let review_of = |pr: &str| pr.rsplit_once('#').is_some_and(|(slug, number)| opens_review_of(first, slug, number));
        // An opening cut short in a long repo name can fit more than one: then it's none of them.
        let mut of = store.prs.iter().filter(|(pr, t)| since(t) && review_of(pr));
        if let (Some((pr, _)), None) = (of.next(), of.next()) {
            out.insert(s.key.clone(), pr.as_str());
        }
    }
    out
}

/// The reviews whose next round is to come in them, by their sessions' keys: each was its PR's
/// latest round's reviewer, the round made way for commits that came in meanwhile (`made_way`),
/// and it's the session kept for the next, which hands it the commits since once the branch holds
/// still (`ask`). One cut off partway then needs nothing from you (board.rs
/// `apply_round_to_come`): Carry on would only finish a review of a commit the PR has moved on
/// from. Only while `behind` names, for the PR by its key, the commit it's at, with this
/// machine's next round to be of newer commits than its last round's (`AutoReview::behind`), and
/// no round of that commit was had (`had_round_of`), which none would start again: not once its
/// reviews are turned off, or its branch is back at a commit reviewed before. The next round
/// starting takes it off the list too.
pub fn to_come(store: &Store, behind: impl Fn(&str) -> Option<String>) -> HashSet<&str> {
    store
        .prs
        .iter()
        .filter(|(pr, t)| behind(pr).is_some_and(|head| !t.had_round_of(&head)))
        .filter_map(|(_, t)| Some((t, t.rounds.last().filter(|r| made_way(r))?)))
        .flat_map(|(t, r)| r.parts.iter().filter_map(|p| p.session.as_deref()).filter(move |k| t.sessions.values().any(|s| s == k)))
        .collect()
}

/// Whether session `from` is the automatic review of a PR of yours that goes back to session `to`
/// (`origin`), with `[reviews.own] send` on for the PR's repo. What it says to that session is
/// about the work the session is handed its review of anyway, most often an answer to what the
/// session asked it, so its message claims the session's own permission class, as a helper's
/// does (send.rs `from_its_helper`), rather than being held for you. Only a session a round of
/// the PR's reviews asked counts, in any round (`Tracked::asked`): one whose start named it, or,
/// for a harness that names its sessions itself, the one found where it started, of its account
/// (`found`). And only one whose first prompt opens in Codealong's words for a review of that PR
/// (`opens_review_of`): `found` also takes one that has the PR's link in brackets, as reviews
/// asked before that opening did, which a session of yours about the PR started then could
/// have. Not one taken for a review by its first prompt alone (`reviewers`), which any session
/// could open with; and only while it's still the PR's on the board, not one you made your own.
/// reviews.json is read only for a session the board takes for a review.
pub fn reviews_for(board: &Board, global: &ReviewsCfg, from: &str, to: &str) -> bool {
    let Some((_, review)) = board.session(from).filter(|(_, s)| s.helper.as_ref().is_some_and(|h| h.pr.is_some())) else { return false };
    asked_to_review(board, &crate::store::read_or_default(&path()), global, review, to)
}

/// `reviews_for`, with reviews.json read.
pub(super) fn asked_to_review(board: &Board, store: &Store, global: &ReviewsCfg, review: &Session, to: &str) -> bool {
    let Some(key) = review.helper.as_ref().and_then(|h| h.pr.as_deref()) else { return false };
    let Some(pr) = board.prs.iter().find(|p| p.mine && pr_key(&p.key) == key) else { return false };
    let asked = store.prs.get(key).is_some_and(|t| t.asked().any(|s| s == review.key));
    let opens = review.first_prompt.as_deref().is_some_and(|f| opens_review_of(f, &pr.repo_slug, pr.number));
    asked && opens && origin(&board.lanes, pr).is_some_and(|(_, s)| s.key == to) && board.repo_settings.reviews(global, pr).own.send
}

/// Has the PRs that wait on your review again, though GitHub asks nobody, say so: commits came
/// after the review Codealong submitted for you, here or on another machine of yours
/// (`back_with_you`, `back_there`), or its author wrote after you did, you or your agent's review
/// having written on it first (`TurnKind::AuthorReplied`, board.rs `turn_of`), which waits on you
/// since then. An answer to you left where only its badge said so was lost among the PRs nobody
/// asked you of (2026-10-22). One assigned to you since your last review says so already, in every
/// repo (board.rs `pr_item`, `TurnKind::Assigned`). Before the snoozes and `apply`, which go by whether a PR waits on
/// you, so it's reviewed as any PR that does, including an author's new reply at the same commit
/// (`Tracked::reply_due`). Only for a PR the board has as GitHub has it now (`read_now`,
/// `board::read_now`: a repo whose PRs are read, or the PR read by its number): a repo no longer
/// read keeps its PRs as last read, and GitHub's search has the last word on them
/// (`board::pr_items`).
pub fn asked_again(prs: &mut [PrItem], store: &Store, read_now: impl Fn(&PrItem) -> bool, machines: &Machines) {
    for pr in prs.iter_mut().filter(|p| !p.review_requested && read_now(p)) {
        if let Some(turn) = pr.turn.as_ref().filter(|t| t.kind == TurnKind::AuthorReplied) {
            pr.requested_at = turn.since;
            pr.review_requested = true;
        } else if store.prs.get(&pr_key(&pr.key)).is_some_and(|t| back_with_you(pr, t)) || back_there(pr, machines) {
            pr.review_requested = true;
        }
    }
}

/// Whether a review another machine of yours submitted for you brings a PR back to wait on you
/// here too (`brought_back`), as it does there: so it waits on you on every machine, and if that
/// machine is away, its review of the commits since is taken up here (`reviewer_of`).
pub(super) fn back_there(pr: &PrItem, machines: &Machines) -> bool {
    machines.others.iter().filter_map(|m| m.pr(&pr.key)?.shared_review.as_ref()?.submitted.as_ref()).any(|s| brought_back(pr, s))
}

/// Whether a PR that doesn't ask for your review waits on it again: Codealong submitted its
/// agent's review of it for you (`[reviews] submit`, not the PR's box), a comment or a request for
/// changes, that's still the review GitHub has of yours, and commits have come after the commit
/// it was of, the author's answer to it. GitHub ends a request to you at any review you submit,
/// and an author who pushes the fixes and asks for your approval in a comment rather than asking
/// GitHub again left a PR waiting on nobody (2026-10-20). The commit is the round's: a
/// draft begun on an earlier one keeps that one on GitHub. Only the machine that submitted it
/// knows, and tells your other machines (`back_there`); who asked, and since when, is left unsaid.
/// A submission kept before saying whether it was by hand is taken for `[reviews] submit`'s when it
/// came as soon as that submits. Where it guesses wrong (one from the box that soon, a review of
/// yours within `SUBMITTED_SLACK_MS` of Codealong's), the PR asks you to look at the author's new
/// commits, as an author asking again would; the other way, it would leave their answer waiting on
/// nobody.
pub(super) fn back_with_you(pr: &PrItem, t: &Tracked) -> bool {
    submitted_for_you(t).is_some_and(|s| brought_back(pr, &s))
}

/// The latest review this machine submitted for you by itself (`[reviews] submit`), unless the
/// latest was from the PR's box: what brings the PR back to wait on you (`back_with_you`), here
/// and, through its feed, on your other machines (`back_there`).
pub(super) fn submitted_for_you(t: &Tracked) -> Option<codealong_peer::pr::Submitted> {
    let (r, s) = t.rounds.iter().rev().find_map(|r| Some((r, r.submitted.as_ref().filter(|s| s.failed.is_none())?)))?;
    (!by_hand(r, s)).then(|| codealong_peer::pr::Submitted { head: r.head.clone(), verdict: s.verdict.into(), at: s.at })
}

/// Whether round `r`'s review was submitted from the PR's box, yours, as `Submission::by_hand`
/// says, or for one kept from before it did, as it came later than Codealong submits one.
fn by_hand(r: &Round, s: &Submission) -> bool {
    s.by_hand.unwrap_or_else(|| r.ended_at.is_none_or(|posted| s.at - posted > SUBMITS_WITHIN_MS))
}

/// When reviews were submitted for you by themselves, by PR (`pr_key`): every one of this
/// machine's, and the latest of each of your others. They answer no question a teammate's agent
/// asked you (board/teamasks.rs).
pub fn submissions(store: &Store, machines: &Machines) -> HashMap<String, Vec<i64>> {
    let here = store.prs.iter().flat_map(|(key, t)| {
        t.rounds.iter().filter_map(move |r| r.submitted.as_ref().filter(|s| s.failed.is_none() && !by_hand(r, s)).map(|s| (key.clone(), s.at)))
    });
    let there = shared_reviews(machines).filter_map(|(key, r)| Some((key, r.submitted.as_ref()?.at)));
    let mut out: HashMap<String, Vec<i64>> = HashMap::new();
    for (key, at) in here.chain(there) {
        out.entry(key).or_default().push(at);
    }
    out
}

/// When another machine of yours last finished a review of each PR (`PrLinks::reviewed_elsewhere`).
pub fn done_elsewhere(machines: &Machines) -> HashMap<String, i64> {
    let mut out: HashMap<String, i64> = HashMap::new();
    for (key, at) in shared_reviews(machines).filter_map(|(key, r)| Some((key, r.last_done?))) {
        let latest = out.entry(key).or_insert(at);
        *latest = at.max(*latest);
    }
    out
}

/// What each of your other machines says of its reviews of a PR, by `pr_key`.
fn shared_reviews(machines: &Machines) -> impl Iterator<Item = (String, &codealong_peer::pr::SharedReview)> {
    machines.others.iter().flat_map(|m| &m.prs).filter_map(|c| Some((pr_key(&c.key), c.shared_review.as_ref()?)))
}

/// Whether review `s`, submitted for you as a comment or a request for changes, brings a PR that
/// asks nobody back to wait on you: it's still the review GitHub has of yours, and commits came
/// after its commit.
pub(super) fn brought_back(pr: &PrItem, s: &codealong_peer::pr::Submitted) -> bool {
    if pr.review_requested || pr.mine || !pr.state.is_open() || pr.state == PrState::Draft {
        return false;
    }
    let Some(head) = pr.head_oid.as_deref() else { return false };
    let state = match Verdict::from(s.verdict) {
        Verdict::Comment => LastReviewState::Commented,
        Verdict::RequestChanges => LastReviewState::Changes,
        Verdict::Approve => return false,
    };
    let still = pr.last_review.as_ref().is_some_and(|l| l.state == state && l.at.is_some_and(|at| at <= s.at + SUBMITTED_SLACK_MS));
    still && s.head != head
}

/// Pre-indexed view of `lanes` for `apply`, avoiding repeated O(lanes * sessions) scans per PR
/// during board compose.
pub(super) struct LaneIndex<'a> {
    local: LocalSessions<'a>,
    home: crate::board::HomeIndex<'a>,
    local_repos: HashSet<String>,
}

impl<'a> LaneIndex<'a> {
    pub(super) fn new(lanes: &'a [Lane]) -> Self {
        let mut local = LocalSessions::default();
        let mut local_repos = HashSet::new();
        for l in lanes {
            if l.device.is_none() {
                for slug in [&l.repo_slug, &l.repo_slug_now].into_iter().flatten() {
                    local_repos.insert(slug.to_ascii_lowercase());
                }
                local.insert_lane(l);
            }
        }
        Self { local, home: crate::board::HomeIndex::new(lanes), local_repos }
    }

    pub(super) fn origin(&self, pr: &PrItem) -> Option<(&'a Lane, &'a Session)> {
        self.local.origin(pr)
    }

    pub(super) fn has_checkout(&self, pr: &PrItem) -> bool {
        self.local_repos.contains(&pr.repo_slug.to_ascii_lowercase())
    }

    pub(super) fn home(&self, key: &str) -> Option<(&'a Lane, &'a Session)> {
        self.home.get(key)
    }
}

fn review_blocked_with(sessions: &crate::config::SessionsCfg, orig: Option<(&Lane, &Session)>, seat: &Seat, idx: &LaneIndex<'_>) -> bool {
    orig.is_some_and(|(_, s)| sessions.blocks(s)) || seat.session.as_deref().and_then(|key| idx.home(key)).is_some_and(|(_, s)| sessions.blocks(s))
}

/// Each PR's automatic review, for its card, from reviews.json (`Store`): its latest round, else
/// the round to come for a PR that reviews are on for (`wanted`); whether the PR has moved on
/// since that round, with another to come; and whether it's held out of what waits on you until
/// the agent's review is done. It's held while its commit has had no round yet, for `HOLD_MS` at
/// most from when your review was asked for or the PR last changed, and while its commit's round
/// is under way, for as long from when that began; a round that's done, or didn't get done, hands
/// it to you, so what waits on you is only what you can act on: a PR the agent approved before
/// its author pushed again is held for the new commits' review like any other, its approval
/// (`approved`) kept for its card to say. A PR of yours is never held: it says where its review
/// went back to, or why it hasn't, and whether its primary session can be sent it now.
pub fn apply(prs: &mut [PrItem], store: &Store, global: &ReviewsCfg, sessions: &crate::config::SessionsCfg, settings: &crate::teamfile::RepoSettings, lanes: &[Lane], machines: &Machines, now: i64) {
    if prs.is_empty() {
        return;
    }
    let idx = LaneIndex::new(lanes);
    for pr in prs {
        let cfg = settings.reviews(global, pr);
        let cfg = cfg.as_ref();
        let t = store.prs.get(&pr_key(&pr.key));
        let orig = idx.origin(pr);
        let has_co = idx.has_checkout(pr);
        let seat = seat_for_with(cfg, t, pr, || orig.map(|(_, o)| o.harness).or(pr.authored_by));
        let blocked = review_blocked_with(sessions, orig, &seat, &idx);
        let stopped = blocked || own::capped(pr, t, cfg.own.max_rounds);
        let wants_review = wanted_with(cfg, pr, || orig.is_some());
        let wanted = wants_review && !stopped;
        let head = pr.head_oid.clone().unwrap_or_default();
        let since = pr.requested_at.unwrap_or(0).max(pr.updated_at);
        let own = pr.mine;
        // A PR of yours is this machine's when its primary session is here (own.rs): another may
        // review it for this one, as this one may for another. Ownership stays on the card after
        // merge so another machine's finished review still hands back (`keeps_owner`).
        let runs_here = machines.runs_locally();
        let owned = own && wanted;
        let keeps_owner = own::keeps_owner(owned, cfg, stopped, orig.is_some(), pr);
        let would = runs_here && if own { (owned && has_co) || (!stopped && own::would_for_with(cfg, pr, orig.is_some(), has_co)) } else { wanted && has_co };
        // A review written here goes on the card only for a machine that owns the PR.
        let handed = (own && !keeps_owner && own::owner(pr, machines).is_some()).then(|| own::handed(t)).flatten();
        pr.shared_review = SharedReview { owner: keeps_owner, handed, ..shared_review(t, &head, would) };
        // This machine reviews it: one `cfg` has it review, or one of yours it reviews for another.
        let here = runs_here && (wanted || (!blocked && own::reviews_here_with(pr, || orig.is_some(), machines, now)));
        // Another machine of yours reviews it: its round shows here, and none starts here (`due`).
        if let Some((m, r)) = wants(cfg, pr).then(|| reviewer_of(pr, &pr.shared_review, machines, now)).flatten() {
            // What this machine's own rounds replaced before is still this machine's to finish.
            pr.auto_review = Some(AutoReview { replaced: t.map(Tracked::replaced).unwrap_or_default(), ..elsewhere(&head, m, r, since, now) });
            continue;
        }
        // One of yours: until its review is kept here (`own::import`).
        if let Some((m, r)) = own.then(|| own::elsewhere(t, pr, &head, keeps_owner, machines, now)).flatten() {
            pr.auto_review = Some(AutoReview { replaced: t.map(Tracked::replaced).unwrap_or_default(), own: true, holds: false, ..elsewhere(&head, m, r, since, now) });
            continue;
        }
        let approves = t.filter(|_| wants(cfg, pr)).and_then(approved);
        let paused = blocked && (wants_review || (own && cfg.own.send));
        let holds = runs_here
            && wanted
            && !own
            && match t.and_then(|t| t.rounds.iter().rev().find(|r| r.head == head)) {
                // Until its review is submitted as yours, when it's to be.
                Some(r) => (r.stage == ReviewStage::Reviewing && now - r.at < HOLD_MS) || (submit_due(cfg, pr, r, &head).is_some() && now - r.at < HOLD_MS),
                None => now - since < HOLD_MS,
            };
        pr.auto_review = match t.and_then(|t| t.rounds.last().map(|r| (t, r))) {
            Some((t, r)) => Some(AutoReview {
                stage: r.stage,
                head: r.head.clone(),
                parts: parts_of(r),
                at: r.ended_at.unwrap_or(r.at),
                comment: r.comment.clone().or_else(|| t.rounds.iter().rev().find_map(|r| r.comment.clone())),
                note: round_note(r, pr, cfg, machines, &head, owned, orig.is_some(), paused),
                suggests: round_verdict(r),
                approves: approves.map(str::to_string),
                submitted: r.submitted.as_ref().filter(|s| s.failed.is_none()).map(|s| s.verdict),
                submitted_at: r.submitted.as_ref().filter(|s| s.failed.is_none()).map(|s| s.at),
                rounds: t.rounds.len(),
                behind: here && head != r.head,
                holds,
                own,
                sent: r.sent.as_ref().filter(|s| s.failed.is_none()).map(|s| s.session.clone()),
                sent_at: r.sent.as_ref().filter(|s| s.failed.is_none()).map(|s| s.at),
                sendable: (own && r.stage == ReviewStage::Kept).then_some(orig).flatten().filter(|(_, s)| can_take(s)).map(|(_, s)| s.key.clone()),
                machine: None,
                replaced: t.replaced(),
            }),
            None if wants_review || here => Some(AutoReview { stage: if blocked { ReviewStage::Skipped } else { ReviewStage::Queued }, head, parts: Vec::new(), at: since, comment: None, note: blocked.then(|| FLAGGED_REVIEW.into()), rounds: 0, behind: false, holds, own, sent: None, sent_at: None, sendable: None, suggests: None, approves: None, submitted: None, submitted_at: None, machine: None, replaced: Vec::new() }),
            None => None,
        };
    }
}

/// Another machine's round of a PR that waits on your review, as this machine's card shows it
/// (`reviewer_of`): the one under way or done there, else the one to come there. It holds the PR
/// out of what waits on you as a round here would, until its review of the PR's commit `head` is
/// done.
pub(super) fn elsewhere(head: &str, m: &Machine, r: Option<&codealong_peer::pr::AutoReview>, since: i64, now: i64) -> AutoReview {
    use codealong_peer::pr::ReviewStage as S;
    let stage = r.map_or(ReviewStage::Queued, |r| match r.stage {
        S::Queued | S::Other => ReviewStage::Queued,
        S::Reviewing => ReviewStage::Reviewing,
        S::Posted => ReviewStage::Posted,
        S::Drafted => ReviewStage::Drafted,
        S::Kept => ReviewStage::Kept,
        S::Skipped => ReviewStage::Skipped,
        S::Failed => ReviewStage::Failed,
    });
    let of = r.map_or(head, |r| r.head.as_str());
    let at = r.map_or(since, |r| if r.at > 0 { r.at } else { since });
    let holds = match stage {
        _ if of != head => now - since < HOLD_MS,
        ReviewStage::Queued => now - since < HOLD_MS,
        ReviewStage::Reviewing => now - at < HOLD_MS,
        _ => false,
    };
    AutoReview {
        stage,
        head: of.to_string(),
        parts: Vec::new(),
        at,
        comment: None,
        note: None,
        rounds: 1,
        behind: of != head,
        holds,
        own: false,
        sent: None,
        sent_at: None,
        sendable: None,
        suggests: r.and_then(|r| r.suggests).map(Into::into),
        approves: None,
        submitted: r.and_then(|r| r.submitted).map(Into::into),
        submitted_at: None,
        machine: Some(m.name.clone()),
        replaced: Vec::new(),
    }
}

/// The commit the agent's latest written review of a PR approved, when that review approves it:
/// the PR's commit, when it waits on your sign-off; an earlier one, while the commits since are
/// reviewed. A round that wrote nothing (under way, passed on, never done) doesn't count, so a
/// review of new commits still to come or cut short leaves the earlier approval standing.
pub(super) fn approved(t: &Tracked) -> Option<&str> {
    let r = t.rounds.iter().rev().find(|r| r.parts.iter().any(|p| p.state == PartState::Done && p.review.is_some()))?;
    (round_verdict(r) == Some(Verdict::Approve)).then_some(r.head.as_str())
}

/// A round's reviewers, each with its session, for a PR's card and for `codealong pr review`.
pub(super) fn parts_of(r: &Round) -> Vec<ReviewPart> {
    r.parts.iter().map(|p| ReviewPart { who: p.who.clone(), session: p.session.clone(), state: p.state, note: p.note.clone() }).collect()
}

/// Why a round's review wasn't submitted as yours, when it was to be and wasn't.
pub(super) fn not_submitted(s: &Submission) -> Option<String> {
    let why = s.failed.as_ref()?;
    Some(match s.verdict {
        Verdict::Approve => format!("It wasn't approved for you: {why}"),
        Verdict::RequestChanges => format!("Changes weren't requested for you: {why}"),
        Verdict::Comment => format!("It wasn't submitted as a comment for you: {why}"),
    })
}

/// Note shown on a PR's automatic review card for its latest round, including any boundary-group
/// pause notice.
fn round_note(r: &Round, pr: &PrItem, cfg: &ReviewsCfg, machines: &Machines, head: &str, owned: bool, has_origin: bool, paused: bool) -> Option<String> {
    let note = if pr.mine && !owned && !has_origin {
        own::note(r, pr, machines)
    } else if pr.mine {
        back_note(r, cfg, head, paused)
    } else {
        r.submitted.as_ref().and_then(not_submitted).or_else(|| r.note.clone())
    };
    if paused { Some(note.map_or_else(|| FLAGGED_REVIEW.into(), |n| format!("{n} {FLAGGED_REVIEW}"))) } else { note }
}

/// Why a review of a PR of yours hasn't gone back to its session, while it hasn't: what the
/// round says (it found nothing to raise, the PR ended), else that sending is off, it was given
/// up on, the PR moved on, or it waits for its session.
pub(super) fn back_note(r: &Round, cfg: &ReviewsCfg, head: &str, paused: bool) -> Option<String> {
    if r.note.is_some() || r.stage != ReviewStage::Kept {
        return r.note.clone();
    }
    match &r.sent {
        Some(Sent { failed: Some(why), .. }) => Some(format!("It couldn't be handed to the PR's primary session: {why}")),
        Some(_) => None,
        None if !cfg.own.send || !(cfg.own.auto || r.by_hand) => Some("Handing reviews back is off: send it from here.".into()),
        None if paused => None,
        None if r.head != head => Some("New commits came in since, so it isn't sent: the next review is.".into()),
        None => Some("It goes to the PR's primary session once that runs here and doesn't wait on you.".into()),
    }
}

/// A round's review as its agent wrote it, for the PR's panel to show whole: its text, and its
/// comments on particular lines (`parse_reply`), with where it went and the session that wrote it.
#[derive(Serialize, Debug, Clone, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WrittenReview {
    /// The commit it reviewed.
    pub head: String,
    pub stage: ReviewStage,
    /// When it was done, or asked for while it isn't.
    pub at: i64,
    pub session: Option<String>,
    /// Who wrote it: its harness, and its model where that's known.
    pub agent: Option<String>,
    /// Where it went on GitHub: the PR's files, beside a draft of yours, or the comment.
    pub link: Option<String>,
    pub summary: String,
    pub comments: Vec<LineComment>,
    /// What its agent would do with the PR (`verdict_of`).
    pub verdict: Option<Verdict>,
}

/// The reviews a PR's rounds wrote, the latest first; a round whose agent wrote none (it's under
/// way, passed or didn't get done) has none here.
pub fn written(store: &Store, key: &str) -> Vec<WrittenReview> {
    let Some(t) = store.prs.get(&pr_key(key)) else { return Vec::new() };
    t.rounds
        .iter()
        .rev()
        .filter_map(|r| {
            let p = r.parts.iter().find(|p| p.review.is_some())?;
            let (summary, comments) = parse_reply(p.review.as_deref().unwrap_or_default());
            let verdict = verdict_of(p.review.as_deref().unwrap_or_default());
            Some(WrittenReview { head: r.head.clone(), stage: r.stage, at: r.ended_at.unwrap_or(r.at), session: p.session.clone(), agent: p.agent.clone(), link: r.comment.clone(), summary, comments, verdict })
        })
        .collect()
}

/// How many consecutive recent failures with the same reason on one harness surface as a board
/// notice (`failure_streak_notices`).
pub(super) const STREAK_MIN: usize = 3;
/// How recent the newest failure in a streak must be to surface as a notice.
pub(super) const STREAK_WINDOW_MS: i64 = DAY_MS;

/// The harness that ran `p`, from its session key, pending start account, resolved start account,
/// or reviewer name.
fn part_harness(p: &Part, accounts: &[AccountCfg]) -> Option<Harness> {
    if let Some(h) = p.session.as_deref().and_then(|k| k.split(':').next()).and_then(crate::harness::named) {
        return Some(h.harness());
    }
    let account = p
        .pending
        .as_ref()
        .map(|q| q.account.as_str())
        .or(p.account.as_deref())
        .or_else(|| p.who.split_whitespace().next())?;
    accounts.iter().find(|a| a.name == account).and_then(crate::harness::of).map(|h| h.harness())
}

/// Why a completed part failed, excluding rounds ended for new commits, another machine's review,
/// or automatic reviews being turned off.
fn part_failure_reason<'a>(r: &'a Round, p: &'a Part) -> Option<&'a str> {
    if p.state != PartState::Failed || gave_way(r) || made_way(r) || r.note.as_deref() == Some(TURNED_OFF) {
        return None;
    }
    p.note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| (r.stage == ReviewStage::Failed).then(|| r.note.as_deref().map(str::trim).filter(|s| !s.is_empty())).flatten())
}

/// A notice for each harness whose recent automatic reviews on this machine keep failing the same
/// way (`STREAK_MIN` or more consecutive failures ending within `STREAK_WINDOW_MS`). Excludes
/// hand-started rounds (`Round::by_hand`), and clears as soon as an automatic review on that
/// harness succeeds or is skipped, or once the streak ages out.
pub fn failure_streak_notices(store: &Store, accounts: &[AccountCfg], now: i64) -> Vec<Notice> {
    let mut by_harness: HashMap<Harness, Vec<(i64, Option<&str>)>> = HashMap::new();
    for t in store.prs.values() {
        for r in &t.rounds {
            if r.from.is_some() || r.by_hand || r.stage == ReviewStage::Reviewing || gave_way(r) || made_way(r) || r.note.as_deref() == Some(TURNED_OFF) {
                continue;
            }
            let at = r.ended_at.unwrap_or(r.at);
            for p in &r.parts {
                let Some(h) = part_harness(p, accounts) else { continue };
                by_harness.entry(h).or_default().push((at, part_failure_reason(r, p)));
            }
        }
    }
    let mut out = Vec::new();
    for adapter in crate::harness::all() {
        let h = adapter.harness();
        let Some(rounds) = by_harness.get_mut(&h) else { continue };
        rounds.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let Some(&(latest_at, Some(why))) = rounds.first() else { continue };
        if now - latest_at > STREAK_WINDOW_MS {
            continue;
        }
        let count = rounds.iter().take_while(|(_, reason)| *reason == Some(why)).count();
        if count >= STREAK_MIN {
            out.push(Notice {
                key: format!("review-streak:{}", h.config()),
                title: format!("{} reviews keep failing", h.word()),
                text: format!("The last {count} automatic reviews on {} failed the same way: {why}", h.word()),
                ..Default::default()
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_kept_for_a_reviewers_next_round_is_the_reviews_own() {
        let mut r = Reviewer::default();
        assert!(!r.keeps("claude:k:rev"));
        r.store.prs.entry("northwind/app#7".into()).or_default().sessions.insert("claude opus".into(), "claude:k:rev".into());
        assert!(r.keeps("claude:k:rev") && !r.keeps("claude:k:mine"));
    }

    #[test]
    fn lane_index_matches_linear_lookups() {
        let local_active = crate::fixtures::session("claude:k:a");
        let archived = Session { archived: true, ..crate::fixtures::session("claude:k:arch") };
        let review_helper = Session { helper: Some(crate::model::Helper { pr: Some("acme/app#1".into()), ..Default::default() }), ..crate::fixtures::session("claude:k:rev") };
        let visitor = Session { visitor: Some("worked here".into()), ..crate::fixtures::session("claude:k:a") };
        let remote_sess = crate::fixtures::session("claude:k:rem");

        let mut l1 = crate::fixtures::lane("/work/app", vec![local_active, archived, review_helper]);
        l1.repo_slug = Some("Acme/Old-Name".into());
        l1.repo_slug_now = Some("Acme/App".into());
        let mut l2 = crate::fixtures::lane("/work/other", vec![visitor]);
        l2.repo_slug = Some("acme/other".into());
        let mut l_remote = crate::fixtures::lane("/remote/app", vec![remote_sess]);
        l_remote.device = Some(crate::model::DeviceTag { name: "Mini".into(), short: "mini".into(), color: "blue".into(), online: true, last_seen: None });
        l_remote.repo_slug = Some("acme/remote-only".into());

        let lanes = vec![l2, l1, l_remote];
        let idx = LaneIndex::new(&lanes);
        let local = LocalSessions::new(&lanes);

        let pr_for = |repo: &str, primary: Option<&str>, taken_over: bool| PrItem {
            key: format!("{repo}#1"),
            repo_slug: repo.into(),
            primary: primary.map(str::to_string),
            taken_over,
            ..crate::autoreview::tests::pr(1, "abc")
        };
        for pr in [
            pr_for("acme/app", Some("claude:k:a"), false),
            pr_for("acme/old-name", Some("claude:k:a"), true),
            pr_for("acme/app", Some("claude:k:arch"), false),
            pr_for("acme/app", Some("claude:k:rev"), false),
            pr_for("acme/remote-only", Some("claude:k:rem"), false),
            pr_for("acme/missing", None, false),
        ] {
            let linear = origin(&lanes, &pr).map(|(l, s)| (&l.id, &s.key));
            assert_eq!(idx.origin(&pr).map(|(l, s)| (&l.id, &s.key)), linear);
            assert_eq!(local.origin(&pr).map(|(l, s)| (&l.id, &s.key)), linear);
            assert_eq!(idx.has_checkout(&pr), has_checkout(&lanes, &pr));
        }
        for key in ["claude:k:a", "claude:k:arch", "claude:k:rem", "claude:k:missing"] {
            assert_eq!(idx.home(key).map(|(l, s)| (&l.id, &s.key)), crate::board::home(&lanes, key).map(|(l, s)| (&l.id, &s.key)));
        }
    }

    #[test]
    fn lazy_origin_helpers_short_circuit_before_lookup() {
        let mut cfg = ReviewsCfg::default();
        cfg.auto = true;
        cfg.own.auto = true;
        cfg.other_harness = false;
        let other_pr = crate::autoreview::tests::pr(1, "abc");
        assert!(!wants_own_with(&cfg, &other_pr, || panic!("origin evaluated for non-mine PR")));
        assert!(wanted_with(&cfg, &other_pr, || panic!("origin evaluated for non-mine PR")));
        assert!(!own::reviews_here_with(&other_pr, || panic!("origin evaluated for non-mine PR"), &Machines::default(), 0));
        assert_eq!(seat_for_with(&cfg, None, &other_pr, || panic!("harness evaluated with other_harness=false")).avoid, None);

        let mut named = cfg.clone();
        named.other_harness = true;
        named.account = "codex".into();
        assert_eq!(seat_for_with(&named, None, &other_pr, || panic!("harness evaluated with named account")).avoid, None);

        let merged_mine = PrItem { mine: true, state: PrState::Merged, ..other_pr };
        assert!(!wants_own_with(&cfg, &merged_mine, || panic!("origin evaluated for merged PR")));
        assert!(!wanted_with(&cfg, &merged_mine, || panic!("origin evaluated for merged PR")));
    }
}

