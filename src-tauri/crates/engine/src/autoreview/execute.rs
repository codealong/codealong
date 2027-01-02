//! Runtime execution of automatic review jobs against GitHub and agent sessions.

use super::*;

pub(super) fn draft(pr: &PrItem, head: &str, summary: &str, comments: Vec<LineComment>, agent: &str, round: i64, by_hand: bool, reply: Option<i64>) -> Went {
    // A review of a commit the PR has moved on from numbers its lines by that commit, which the
    // PR's diff no longer shows: its comments go into its text, under links to their lines there.
    // A draft begun for it is begun at the commit the PR is at, which a rewritten branch still
    // has, and where the next round's comments can go on their lines (`draft_plan`).
    let moved = moved_to(pr, head);
    let lines = match moved {
        Some(_) => HashMap::new(),
        None => match crate::github::pr_diff(&pr.repo_slug, pr.number) {
            Ok(d) => commentable(&d),
            Err(e) => return Went::PostFailed(format!("its diff couldn't be read: {e:#}")),
        },
    };
    let (id, pending) = match crate::github::pending_review(&pr.repo_slug, pr.number) {
        Ok(p) => p,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    match pending.as_ref().and_then(|p| in_draft(&p.body, &pr.key, head, round, by_hand, reply)) {
        Some(Drafted::This) => return Went::Drafted(draft_link(pr)),
        Some(Drafted::Another) => return Went::Failed(ELSEWHERE.into()),
        None => {}
    }
    let mut plan = draft_plan(summary, comments, &lines, pending.as_ref(), pr, head, agent, round);
    if reply.is_some() { plan.body += &format!("\n{}", discussion_mark(&pr.key, head, reply)); }
    let done = match &plan.add_to {
        None => crate::github::draft_review(&id, moved.unwrap_or(head), &plan.body, &plan.threads),
        Some(review) => crate::github::add_to_draft(review, &plan.body, &plan.threads),
    };
    match done {
        Ok(()) => Went::Drafted(draft_link(pr)),
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

// ---- Doing the jobs ----

/// Where a review's session may be, as `[reviews] start` says, first choice first, for a harness
/// that has a background service of its own (`service`) or not. A new one starts in the first its
/// account offers (`review_place`), and one that isn't running goes on in the first its account
/// can go on in (`hand`). Only `background` and `terminal` ever open a terminal: `background` for
/// a harness with neither a service nor Codealong's adapter, as the account's Background does (in
/// tmux with no tab, where it can: `launch::out_of_sight_in_tmux`).
pub fn review_places(start: ReviewStart, service: bool) -> &'static [Place] {
    match start {
        ReviewStart::NoTerminal | ReviewStart::Background if service => &[Place::Background, Place::Codealong],
        ReviewStart::NoTerminal | ReviewStart::Codealong => &[Place::Codealong],
        ReviewStart::Background => &[Place::Codealong, Place::Background],
        ReviewStart::Terminal => &[Place::Terminal],
    }
}

/// The first of `review_places` that's among `can`.
pub(super) fn first_of(start: ReviewStart, service: bool, can: &[Place]) -> Option<Place> {
    review_places(start, service).iter().copied().find(|p| can.contains(p))
}

pub(super) fn has_service(a: &AccountCfg) -> bool {
    crate::harness::of(a).is_some_and(|h| h.background().is_some())
}

/// Where a new review on `a` starts, as `[reviews] start` says; none when `a` can't start one
/// there.
pub fn review_place(a: &AccountCfg, start: ReviewStart) -> Option<Place> {
    first_of(start, has_service(a), &crate::start::places_of(a, &crate::util::home()).unwrap_or_default())
}

/// Where `[reviews] start` has reviews start, as "can't start a review …" says it.
pub(super) fn start_words(start: ReviewStart) -> &'static str {
    match start {
        ReviewStart::NoTerminal => "without a terminal",
        ReviewStart::Codealong => "in Codealong",
        ReviewStart::Background => "in the background",
        ReviewStart::Terminal => "in a terminal",
    }
}

/// The account, model and effort a new review runs on, and where: `seat`'s account (or the one
/// Auto or the routing group it names picks among the accounts that can start one where
/// `[reviews] start` says, of another harness than `avoid` when one of them can, and another
/// account than `seat`'s `instead_of` when one with room can), model and effort, else the effort
/// the group's member names. Auto starts from the group `project`, the review's worktree's, has
/// for it (`config::auto_group`).
pub(super) fn reviewer_place(cfg: &Config, board: &Board, seat: &Seat, avoid: Option<Harness>, project: Option<&str>) -> Result<(String, Option<String>, Option<String>, Place), String> {
    let start = cfg.reviews.start;
    let can = |a: &AccountCfg| review_place(a, start).is_some();
    let pick = |group: &str| {
        let among = |keep: &dyn Fn(&AccountCfg) -> bool| crate::start::resolve_group(cfg, Some(board), group, project, &[], seat.model.as_deref(), avoid, true, now_ms(), keep).and_then(std::result::Result::ok);
        // Another that can't take it either is no better: the group's own pick, which goes by
        // room, decides then.
        let elsewhere = seat.instead_of.as_deref().and_then(|off| among(&|a| can(a) && a.name != off));
        elsewhere.filter(|p| !account_at_limit(board, &cfg.accounts, &p.account, p.model.as_deref(), now_ms())).or_else(|| among(&can))
    };
    let asked = seat.account.as_deref().map(str::trim).filter(|a| !a.is_empty());
    let (name, model, effort) = match asked {
        // Another provider's than those that flagged a review of the PR, or none.
        _ if !seat.without.is_empty() => {
            let picked = flags::taker(cfg, board, seat, avoid, project, flags::can_start(cfg), now_ms()).ok_or_else(|| format!("no account of another provider than {} can start a review {}", seat.without.join(" and "), start_words(start)))?;
            (picked.account, seat.model.clone().or(picked.model), seat.effort.clone().or(picked.effort))
        }
        None => {
            let picked = pick(AUTO).ok_or_else(|| format!("no account can start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
            (picked.account, seat.model.clone().or(picked.model), seat.effort.clone().or(picked.effort))
        }
        Some(n) if cfg.routing.groups.iter().any(|g| g.name == n) => {
            let picked = pick(n).ok_or_else(|| format!("no account in {n} can start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
            (picked.account, seat.model.clone().or(picked.model), seat.effort.clone().or(picked.effort))
        }
        Some(n) => (n.to_string(), seat.model.clone(), seat.effort.clone()),
    };
    let a = cfg.accounts.iter().find(|a| a.name == name).ok_or_else(|| format!("there's no account named {name}"))?;
    if a.disabled {
        return Err(format!("{name} is turned off in Settings › Accounts"));
    }
    let place = review_place(a, start).ok_or_else(|| format!("{name} can't start a review {}; Settings › Automation says where reviews start", start_words(start)))?;
    Ok((name, model, effort, place))
}

/// Whom a new review goes to now (`reviewer_place`), for each reviewer the settings name that's Auto
/// or a routing group: `[reviews]`'s, `[reviews.own]`'s, and a repo's over them. Review with… says
/// it beside the reviewer Settings has; the round asks again as it starts.
pub fn reviewers_now(cfg: &Config, board: &Board, accounts: &[crate::start::StartAccount], now: i64) -> Vec<codealong_peer::api::ReviewerPick> {
    let ranks = crate::start::Ranks::new(cfg, board, accounts, now);
    let can = |a: &AccountCfg| first_of(cfg.reviews.start, has_service(a), &ranks.places(a)).is_some();
    let all = std::iter::once(cfg.reviews.clone()).chain(cfg.repos.values().map(|r| crate::config::reviews_for(&cfg.reviews, None, Some(r))));
    let named: std::collections::BTreeSet<(String, String)> = all
        .flat_map(|r| [(r.account, r.model), (r.own.account, r.own.model)])
        .map(|(account, model)| (account.trim().to_string(), model.trim().to_string()))
        .filter(|(account, _)| account.is_empty() || cfg.routing.groups.iter().any(|g| g.name == *account))
        .collect();
    // Auto goes by a project's own group where it has one, and a group is the same in them all.
    let own = || cfg.projects.iter().filter(|p| p.default.as_deref().is_some_and(|d| !d.trim().is_empty())).map(|p| p.name.as_str());
    named
        .into_iter()
        .flat_map(|(group, model)| {
            let projects: Vec<&str> = std::iter::once("").chain(own().filter(|_| group.is_empty())).collect();
            projects.into_iter().map(move |p| (group.clone(), model.clone(), p))
        })
        .filter_map(|(group, model, project)| {
            let some = |s: &'_ str| Some(s.to_string()).filter(|s| !s.is_empty());
            let account = ranks.reviewer(&group, some(project).as_deref(), some(&model).as_deref(), can);
            // A project's own is said though nobody can, or it'd be taken to go by everyone's.
            let account = if project.is_empty() { account? } else { account.unwrap_or_default() };
            Some(codealong_peer::api::ReviewerPick { group, model, project: project.to_string(), account })
        })
        .collect()
}

/// Links a review's session to its PR, so the PR's card lists it.
pub(super) fn link(engine: &Handle, pr: &PrItem, session: &str) {
    match crate::prlinks::change(|s| s.set(&pr.key, session, true, now_ms())) {
        Ok(_) => engine.pr_links_changed(),
        Err(e) => eprintln!("codealong: couldn't link the review of {} to its session: {e:#}", pr.key),
    }
}

/// Keeps a reading's files where a start or a send hands them on, and says how text refers to
/// each.
pub(super) fn keep_files(pr: &PrItem, head: &str, md: &str, diff: &str, changes: Option<&str>) -> Result<Reading, String> {
    let numbered_diff = numbered(diff);
    verify::cache_reading(&pr.key, head, md, &numbered_diff);
    let keep = |bytes: &str, name: String| crate::attachments::keep(bytes.as_bytes(), &name).map(|a| a.reference()).map_err(|e| format!("its diff couldn't be kept for it to read: {e:#}"));
    Ok(Reading {
        md: keep(md, format!("pr-{}.md", pr.number))?,
        diff: keep(&numbered_diff, format!("pr-{}.diff", pr.number))?,
        changes: changes.map(|c| keep(&numbered(c), format!("pr-{}-to-{}.diff", pr.number, short(head)))).transpose()?,
    })
}

/// Sends a session that has a turn to take `text`: as a message where it runs, else by going on
/// with it where `[reviews] start` lets its account (`review_places`), on the reviewer's `model`
/// and `effort` (none for the account's own), which a resume would otherwise set back to the
/// account's. The
/// session the turn is in, which a background job's copy changes, or where to look for it
/// (`Pending`) when that isn't said.
#[allow(clippy::too_many_arguments)]
pub(super) fn hand(engine: &Handle, board: &Board, cfg: &Config, pr: &PrItem, key: &str, model: Option<&str>, effort: Option<&str>, text: String) -> Result<(Option<String>, Option<Pending>), String> {
    let Some((lane, s)) = board.session(key) else { return Err("its session is gone".into()) };
    if s.live {
        crate::send::tell(engine, key, &text).map_err(|e| format!("its session couldn't be sent it: {e:#}"))?;
        // A review you were talking to is the PR's again: what this round says is Codealong's to
        // post. Not before the round goes, as one that fails leaves it yours.
        engine.talking(key, false);
        return Ok((Some(key.to_string()), None));
    }
    let place = goes_on_in(cfg, s)?;
    let how = ResumeIn { place, model: model.map(str::to_string), effort: effort.map(str::to_string), mode: None };
    hand_resume(engine, pr, key, &lane.id, &s.account, || crate::start::resume(board, cfg, key, &how, &crate::send::by_codealong(&text), &crate::send::Sender::Codealong).map_err(|e| format!("its session couldn't go on {}: {e:#}", start_words(cfg.reviews.start))), link)
}

/// Resumes a stopped reviewer session through `resume`, links a copy to `pr` with `link_pr`, and
/// hands over to that copy (`actions::hand_over`) so the old stopped session is archived.
pub(super) fn hand_resume(engine: &Handle, pr: &PrItem, key: &str, lane_id: &str, account: &str, resume: impl FnOnce() -> Result<crate::start::Resumed, String>, link_pr: impl FnOnce(&Handle, &PrItem, &str)) -> Result<(Option<String>, Option<Pending>), String> {
    let at = now_ms();
    let r = resume()?;
    engine.talking(key, false);
    if let Some(k) = r.key.as_deref().filter(|k| *k != key) {
        link_pr(engine, pr, k);
        crate::actions::hand_over(engine, key, k);
    }
    let pending = r.key.is_none().then(|| Pending { lane: lane_id.to_string(), account: account.to_string(), at });
    Ok((r.key, pending))
}

/// Where session `s`, which isn't running, goes on with a round (`hand`): the first place
/// `[reviews] start` lets its account resume it (`review_places`), or why there's none.
pub(super) fn goes_on_in(cfg: &Config, s: &Session) -> Result<Place, String> {
    let start = cfg.reviews.start;
    let place = cfg.accounts.iter().find(|a| a.name == s.account).and_then(|a| first_of(start, has_service(a), &crate::start::resume_places(a, &crate::util::home())));
    place.ok_or_else(|| format!("its session isn't running, and can't go on {}", start_words(start)))
}

/// The session a round of `seat`'s goes on in rather than a new one (`ask`): the one kept for it,
/// while the board has it and, where the round could go to another account, its own isn't at its
/// usage limit.
pub(super) fn kept_session<'a>(board: &Board, cfg: &Config, seat: &'a Seat, now: i64) -> Option<&'a str> {
    let can_switch = seat.account.as_deref().is_none_or(|n| cfg.routing.groups.iter().any(|g| g.name == n));
    seat.session.as_deref().filter(|k| board.session(k).is_some() && !(can_switch && session_at_limit(board, &cfg.accounts, k, seat.model.as_deref(), now)))
}

/// Asks the reviewer for its part in a round: its session for the PR is sent the new commits,
/// else a new session starts on the first prompt.
#[allow(clippy::too_many_arguments)]
pub(super) fn ask(engine: &Handle, board: &Board, cfg: &Config, pr: &PrItem, head: &str, since: Option<&str>, login: &str, files: &Reading, seat: &Seat) -> Part {
    let at = now_ms();
    // A blocked delivery mustn't fall through to a fresh reviewer if its config and the board
    // straddle a settings change. The send uses this same config.
    if let Some((_, s)) = seat.session.as_deref().and_then(|key| board.session(key)) {
        if let Err(e) = crate::send::ensure_not_flagged(cfg, s, &crate::send::Sender::Codealong) {
            return Part::failed(&seat.who, format!("{e:#}"), at);
        }
    }
    if let Some(key) = kept_session(board, cfg, seat, at) {
        let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
        match hand(engine, board, cfg, pr, key, seat.model.as_deref(), seat.effort.as_deref(), again_prompt(pr, head, since, login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), files) + &questions::beside(board, cfg, pr, login, crate::boundary::account_of_key(key).unwrap_or_default())) {
            Ok((session, pending)) => return Part::asked(&seat.who, session, pending, at),
            // A session that can't go on is replaced by a new one, and one still running but not
            // at work is closed rather than left beside it: one waiting at what its harness asks
            // before it starts takes nothing typed.
            Err(e) => {
                eprintln!("codealong: {}'s review of {} starts afresh: {e}", seat.who, pr.key);
                if board.session(key).is_some_and(|(_, s)| s.live && s.status != Status::Working) {
                    if let Err(e) = crate::idle::close_one(board, cfg, key) {
                        eprintln!("codealong: {}'s old review session of {} stays open: {e:#}", seat.who, pr.key);
                    }
                }
            }
        }
    }
    let spec = match new_start(board, cfg, pr, head, since, login, files, seat) {
        Ok(s) => s,
        Err(e) => return Part::failed(&seat.who, e, at),
    };
    match crate::start::start_here_as(engine, &spec, Some(crate::acp::QueueAuthor::Codealong), None).map_err(crate::util::words) {
        Ok(started) => {
            if let Some(k) = &started.key {
                link(engine, pr, k);
            }
            let pending = started.key.is_none().then(|| Pending { lane: spec.lane_id.clone(), account: spec.account.clone(), at });
            Part::asked(&seat.who, started.key, pending, at)
        }
        Err(e) => Part::failed_on(&seat.who, spec.account, e, at),
    }
}

/// Whether `board` still has PR `key` at `head` due to be reviewed on this machine: for an
/// automatic round, still wanted here and not claimed by another machine (`auto_review.machine`).
pub(super) fn still_for_review<'a>(board: &'a Board, cfg: &Config, key: &str, head: &str, by_hand: bool, now: i64) -> Option<&'a PrItem> {
    let pr = board.prs.iter().find(|p| p.key == key)?;
    if pr.head_oid.as_deref() != Some(head) {
        return None;
    }
    if by_hand {
        return own::reviewable_state(pr.state).then_some(pr);
    }
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let elsewhere = pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some());
    (!elsewhere && wanted_here(&reviews, board, pr, now)).then_some(pr)
}

/// Starts a round: reads the PR, then asks the reviewer (`ask`). One asked for `by_hand` starts
/// whatever `[reviews] auto` says, while the PR is open or merged, and reviews a commit reviewed
/// already. Automatic rounds whose normalized diff matches `prev_diff_hash` skip without starting
/// a reviewer (pure rebase onto a newer base commit).
pub(super) fn review(engine: &Handle, pr: &PrItem, head: &str, since: Option<&str>, prev_diff_hash: Option<&str>, seat: &Seat, by_hand: bool) -> Went {
    let reply = author_reply(pr);
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::NotStarted(format!("{e:#}")),
    };
    let Some(pr) = still_for_review(&board, &cfg, &pr.key, head, by_hand, now_ms()) else { return Went::Later };
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let Some(seat) = review_seat(&board, pr, seat.clone(), by_hand) else { return Went::Later };
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let (md, diff, detail) = match crate::github::for_reading(pr) {
        Ok(r) => r,
        Err(e) => {
            let why = crate::util::words(e);
            return if crate::github::unreachable(&why) { Went::Unreachable(why) } else { Went::NotStarted(why) };
        }
    };
    if let Some(link) = posted_already(pr, head, &detail, by_hand, reply) {
        return match reviews.post {
            ReviewPost::Draft => Went::Drafted(draft_link(pr)),
            _ => Went::Posted(link),
        };
    }
    let changes = since.filter(|s| *s != head).and_then(|s| crate::github::changes_since(&pr.repo_slug, s, head).ok().flatten());
    let whole_diff = !md.contains("GitHub wouldn't give the whole diff");
    let diff_hash = whole_diff.then(|| diff_fingerprint(&diff)).flatten();
    // Only skip on an unchanged diff fingerprint when the branch was rewritten (rebased /
    // force-pushed, so `changes_since` returned None), never on a direct follow-up commit.
    if !by_hand && since.is_some_and(|s| s != head) && changes.is_none() && diff_hash.is_some() && prev_diff_hash == diff_hash.as_deref() {
        return Went::UnchangedDiff(diff_hash.unwrap());
    }
    let files = match keep_files(pr, head, &md, &diff, changes.as_deref()) {
        Ok(f) => f,
        Err(e) => return Went::NotStarted(e),
    };
    let fresh = engine.board();
    let Some(fresh_pr) = still_for_review(&fresh, &cfg, &pr.key, head, by_hand, now_ms()) else { return Went::Later };
    let Some(seat) = review_seat(&fresh, fresh_pr, seat, by_hand) else { return Went::Later };
    // The last account another provider had for it may have come to its limit meanwhile.
    if !by_hand && flags::nobody_takes(&cfg, &fresh, fresh_pr, &seat, now_ms()) {
        return Went::Later;
    }
    let parts = vec![ask(engine, &fresh, &cfg, fresh_pr, head, since, &login, &files, &seat)];
    match diff_hash {
        Some(diff_hash) => Went::StartedDiff { parts, diff_hash },
        None => Went::Started(parts),
    }
}

/// A review of commit `head` already among the PR's comments, by its link: posted from another Mac
/// of yours, or before a restart (`marker`), so a round of it asks no reviewer (`review`). Only for
/// an automatic round of a PR that waits on your review.
pub(super) fn posted_already(pr: &PrItem, head: &str, detail: &crate::github::PrDetail, by_hand: bool, reply: Option<i64>) -> Option<String> {
    let mark = discussion_mark(&pr.key, head, reply);
    detail.comments.iter().find(|c| !by_hand && !pr.mine && c.mine && c.body.contains(&mark)).map(|c| c.url.clone().unwrap_or_else(|| pr.url.clone()))
}

/// A new session's start for a review: on the reviewer's account (Auto's for none) and model,
/// where `[reviews] start` says, in the worktree `side::pr_lane` picks, on the first prompt.
#[allow(clippy::too_many_arguments)]
pub(super) fn new_start(board: &Board, cfg: &Config, pr: &PrItem, head: &str, since: Option<&str>, login: &str, files: &Reading, seat: &Seat) -> Result<StartSpec, String> {
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let other_harness = if pr.mine { reviews.own.other_harness } else { reviews.other_harness };
    // A PR of yours another machine owns: the harness of the primary session there.
    let avoid = seat.avoid.or_else(|| other_harness.then(|| pr_harness(&board.lanes, pr).or_else(|| own::harness(pr, &board.machines))).flatten());
    let in_lane = crate::side::pr_lane(board, pr);
    let (account, model, effort, place) = reviewer_place(cfg, board, seat, avoid, in_lane.as_ref().map(|(l, _)| l.project.as_str()))?;
    let (lane, holds) = in_lane.ok_or_else(|| format!("there's no checkout of {} on this machine", pr.repo_slug))?;
    let prompt = first_prompt(pr, head, since, holds, login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), files) + &questions::beside(board, cfg, pr, login, &account);
    Ok(StartSpec { lane_id: lane.id.clone(), account, place, prompt, model, effort, worktree: false, todos: Vec::new(), from: None, helper: false, report: false, incognito: false , picked_by: None})
}

/// Reads the review a turn wrote after `at`: its session's last message once the turn ended.
/// No review there, with nothing running the session, is `NoReview`, which the round judges
/// (`told`).
pub(super) fn read(engine: &Handle, session: &str, at: i64) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(_) => return Went::NotYet,
    };
    let Some((_, s)) = board.session(session) else { return Went::Failed("Its session is gone.".into()) };
    // A record that doesn't read now is read again in a moment.
    let Ok(page) = crate::transcript::page(&board, &cfg, session, None, 60) else { return Went::NotYet };
    came_to(&page.items, s, at, board.automation_blocked(session), now_ms())
}

/// What the end of session `s`'s conversation (`items`) comes to as its review of what it was asked
/// `at`. With its provider's flag keeping automations off it (`flagged`), a turn that ended on the
/// refusal wrote none: the words are the provider's, which a background Claude Code job shows as
/// any turn that's over. A review it had written before the flag is read as ever.
pub(super) fn came_to(items: &[crate::transcript::Item], s: &Session, at: i64, flagged: bool, now: i64) -> Went {
    let Some(review) = reply_after(items, at, s.last_prompt_at) else {
        return without_review(s, now);
    };
    if flagged && items.iter().rfind(|i| i.kind == "agent").is_some_and(|i| i.refused) {
        return Went::Failed(flags::cut_off_note(s));
    }
    if let Some(why) = skipped(&review) {
        return Went::Skipped(why);
    }
    Went::Read { review, agent: agent_of(s) }
}

/// What a turn that ended with no review after it comes to at `now`: one whose session still runs
/// may yet write it, for a while (`WRITES_MS`), after which it stopped without one, as one that
/// nothing runs did at once. Its error, should it show as idle once you've looked at it, is the
/// same.
pub(super) fn without_review(s: &Session, now: i64) -> Went {
    if s.live && now - s.last_activity < WRITES_MS {
        Went::NotYet
    } else {
        Went::NoReview
    }
}

/// Tells a reviewer whose turn was cut off partway to carry on, as another round's prompt is
/// handed to it (`hand`): where it runs, else where `[reviews] start` lets it go on, on `model`
/// at `effort`.
pub(super) fn carry_on(engine: &Handle, pr: &PrItem, session: &str, model: Option<&str>, effort: Option<&str>) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::Failed(format!("Its turn was cut off partway, and it couldn't be told to carry on: {e:#}")),
    };
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if let Ok((s, account)) = crate::harness::find(&board, &cfg, session) {
        if s.hosted && crate::procs::is_cleanup_blocked(&account.name) {
            return Went::Later;
        }
    }
    // Before it goes: the turn it starts may be cut off again before this is told how it went.
    let at = now_ms();
    match hand(engine, &board, &cfg, pr, session, model, effort, crate::start::CARRY_ON.to_string()) {
        Ok((session, pending)) => Went::CarriedOn { session, pending, at },
        Err(e) => Went::Failed(format!("Its turn was cut off partway, and {e}.")),
    }
}

/// Allows what the reviewer in `session` waits on, where it's what Codealong allows a reviewer
/// itself (`Job::Allow`). A failure leaves it waiting on you, as it was.
pub(super) fn allow(engine: &Handle, session: &str) -> Went {
    let board = engine.board();
    let Ok(cfg) = crate::config::current() else { return Went::Allowed(None) };
    let Ok((s, account)) = crate::harness::find(&board, &cfg, session) else { return Went::Allowed(None) };
    match crate::harness::adapter(s.harness).allow_for_review(&crate::harness::Ctx::of(&account), s) {
        Ok(allowed) => Went::Allowed(allowed),
        Err(e) => Went::Failed(format!("{e:#}")),
    }
}

/// Who asked when an automatic review turn is cancelled after another machine claimed the commit.
const CANCELLED_FOR_ELSEWHERE: &str = "Codealong (another machine reviewed this commit)";

/// Whether `s` on `lane` is still an unattended automatic review helper of PR `key` (`pr_key`),
/// never taken up by the user (`Helper::yours` / made own) and with nothing queued behind it.
pub(super) fn can_cancel_review_on_board(lane: &Lane, s: &Session, key: &str) -> bool {
    lane.device.is_none()
        && s.visitor.is_none()
        && !s.archived
        && s.queued.is_empty()
        && s.helper.as_ref().is_some_and(|h| !h.yours && h.pr.as_deref() == Some(key))
}

/// Whether `prompt` (a harness's recorded `last_prompt`, already stripped past Codealong's header
/// by `send::past_sender_lines`, or raw with the header still attached) is Codealong's own review
/// prompt or carry-on for PR `key` (`slug#number`), and never the user's own words.
pub(super) fn is_review_prompt_for(prompt: &str, key: &str) -> bool {
    if crate::glance::users_own(prompt) {
        return false;
    }
    let Some((slug, number)) = key.rsplit_once('#') else { return false };
    let said = crate::glance::from_codealong(prompt).unwrap_or(prompt).trim_start();
    let said = said.strip_prefix(crate::send::RESUMED_TO_TELL).map_or(said, str::trim_start);
    if opens_review_of(said, slug, number) {
        return true;
    }
    let num = format!("#{number} “");
    said.starts_with(&num)
        || said.starts_with(&format!("Review {num}"))
        || said.starts_with(&format!("The author replied on {num}"))
        || said.starts_with(crate::start::CARRY_ON)
}

/// Whether a non-hosted session `s` on `lane` can be safely interrupted when its automatic review
/// round of `key` gives way: still an unattended helper of `key`, running a turn, with its last
/// prompt still this round's Codealong review prompt and its latest input (`input_at` for
/// follow-ups sent via `by_codealong`, which leave `last_prompt_at` at the first round, or
/// `last_prompt_at` on the first round) within this round's start window.
pub(super) fn can_cancel_non_hosted(lane: &Lane, s: &Session, key: &str, asked_at: i64, max_since: i64) -> bool {
    let latest_input = s.input_at.unwrap_or(s.last_prompt_at).max(s.last_prompt_at);
    can_cancel_review_on_board(lane, s, key)
        && s.host_app.is_none()
        && crate::harness::turn_running(s)
        && s.last_prompt.as_deref().is_some_and(|p| is_review_prompt_for(p, key))
        && latest_input >= asked_at - 60_000
        && latest_input <= max_since + 60_000
}

/// Stops the running turn of an automatic review session whose round gave way (`ELSEWHERE`),
/// leaving the session alive and usable for the PR's next round. Never stops a session taken up or
/// written in by its user, or one working on something else by then.
pub(super) fn cancel_review(engine: &Handle, key: &str, session: &str, asked_at: i64, max_since: i64) {
    let board = engine.board();
    if let Some((lane, s)) = board.session(session) {
        if !can_cancel_review_on_board(lane, s, key) {
            return;
        }
    }
    if crate::acp::hosts(session) {
        let title = board.session(session).map(|(_, s)| s.title.clone()).unwrap_or_default();
        let res = crate::stops::noted_if(crate::stops::Stop::Stop, session, &title, CANCELLED_FOR_ELSEWHERE, || {
            crate::acp::cancel_if_authored_turn(session, crate::acp::QueueAuthor::Codealong, asked_at, max_since).map(|stopped| (stopped, stopped))
        });
        if let Err(e) = res {
            eprintln!("codealong: couldn't stop superseded review {session} of {key}: {e:#}");
        }
        return;
    }
    let Some((lane, s)) = board.session(session) else { return };
    if !can_cancel_non_hosted(lane, s, key, asked_at, max_since) {
        return;
    }
    let Ok(cfg) = crate::config::current() else { return };
    let Ok((s, account)) = crate::harness::find(&board, &cfg, session) else { return };
    let adapter = crate::harness::adapter(s.harness);
    let ctx = crate::harness::Ctx::of(&account);
    if !adapter.interrupts(&ctx, s) {
        return;
    }
    if let Err(e) = crate::stops::noted(crate::stops::Stop::Stop, session, &s.title, CANCELLED_FOR_ELSEWHERE, || adapter.interrupt(&ctx, s)) {
        eprintln!("codealong: couldn't stop superseded review {session} of {key}: {e:#}");
    }
}

/// Ends what was started at `at` for the review session `session` of the PR `key`, which isn't on
/// the board (`Job::Close`): its harness's process, found by the session's id (`started_for`), and
/// the tab it runs in, as reviewdone.rs ends a review's session: a tab Codealong opened for it,
/// in tmux or Codealong's own terminals too, which can't say which tab you're in. One that has
/// shown since is left to reviewdone.rs, as any review's session.
pub(super) fn close_unseen(engine: &Handle, key: &str, session: &str, at: i64) {
    let Some(id) = session.splitn(3, ':').nth(2) else { return };
    if engine.read(|b| b.session(session).is_some()) {
        return;
    }
    let listed = crate::procs::list(std::time::Duration::from_secs(10));
    for pid in started_for(id, at, &listed.lines, crate::procs::proc_start_ms) {
        let cwd = crate::procs::cwd_of(pid).unwrap_or_default();
        let said = match crate::launch::close_session_terminals(&[(pid, &cwd)]).pop().unwrap_or(Ok(())) {
            Ok(()) => "its terminal is closed".to_string(),
            Err(e) => format!("its terminal stays open: {e:#}"),
        };
        eprintln!("codealong: the review {session} of {key} never showed; {said}.");
    }
}

/// The processes on a terminal that run the session `id`, started at `at`: a start that names its
/// session puts its id on its harness's command line (Claude Code's `--session-id`, Cursor's
/// `--new-session-id`), here a word of its own or a flag's value (`--flag=<id>`), and they began
/// (`began`) as it was started. One a terminal, the first there to begin: what it started runs
/// under it. None for an id too short to be only this session's.
pub(super) fn started_for(id: &str, at: i64, listed: &[crate::procs::PsLine], began: impl Fn(u32) -> Option<i64>) -> Vec<u32> {
    if id.len() < 8 {
        return Vec::new();
    }
    let names = |command: &str| command.split_whitespace().any(|w| w == id || w.split_once('=').is_some_and(|(flag, v)| flag.starts_with('-') && v == id));
    let mut found: Vec<(&str, i64, u32)> = listed
        .iter()
        .filter(|l| crate::starting::on_terminal(&l.tty) && names(&l.command))
        .filter_map(|l| began(l.pid).map(|t| (l.tty.as_str(), t, l.pid)))
        .filter(|(_, t, _)| *t >= at - crate::origins::PENDING_SLACK_MS && *t <= at + crate::origins::LAUNCH_MS)
        .collect();
    found.sort();
    found.dedup_by_key(|(tty, _, _)| *tty);
    found.into_iter().map(|(_, _, pid)| pid).collect()
}

/// The commit a PR is at now, when that's no longer `head`, the one a review of it read: new
/// commits came in while the review was written.
pub(super) fn moved_to<'a>(pr: &'a PrItem, head: &str) -> Option<&'a str> {
    pr.head_oid.as_deref().filter(|h| *h != head)
}

/// How a review of commit `head` opens when it's posted after its PR moved on to commit `now`
/// (`post`), so nobody takes it for a review of the commits since: its last line names the commit
/// too, in small print. `next`: those commits are reviewed by themselves.
pub(super) fn overtaken(head: &str, now: &str, next: bool) -> String {
    let next = if next { ", and those commits are reviewed next" } else { "" };
    format!("_This review is of {}. The PR has moved on to {} since{next}._", short(head), short(now))
}

/// Posts a round's review where config.toml says, unless the PR ended before it was done. One
/// whose PR moved on while it was written is posted all the same, saying which commit it's of
/// (`overtaken`): its author hears what was found without waiting for the next round, which then
/// reads only the commits since, and a branch pushed to more often than a review takes still gets
/// reviews. It's never submitted as yours (`submit_due`).
pub(super) fn post(engine: &Handle, pr: &PrItem, head: &str, review: &str, agent: &str, round: i64, by_hand: bool, reply: Option<i64>) -> Went {
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if let Some(why) = own::closed_note(pr, by_hand) {
        return Went::Kept(Some(why));
    }
    let moved = moved_to(pr, head);
    // Another machine of yours came to have the commit's review since this job was due. What it
    // has of a PR that moved on is the commits since, not this one.
    if !by_hand && moved.is_none() && pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some()) {
        return Went::Failed(ELSEWHERE.into());
    }
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    // A review of a PR of yours stays here, and goes back to its session from there
    // (`Job::Send`), never to GitHub; one the PR moved on from stays here unsent (`to_send`).
    if pr.mine {
        return Went::Kept(own::not_sent_note(review, &reviews.own));
    }
    let (summary, comments) = parse_reply(review);
    let summary = match moved {
        Some(now) => format!("{}\n\n{summary}", overtaken(head, now, wanted(&reviews, &board.lanes, pr))),
        None => summary,
    };
    match reviews.post {
        ReviewPost::None => Went::Kept(None),
        ReviewPost::Draft => draft(pr, head, &summary, comments, agent, round, by_hand, reply),
        // Another machine of yours may have posted its review of the commit while this one wrote
        // its own (`reviewer_of`): only one goes on the PR, and only that one is submitted for you.
        ReviewPost::Comment if !by_hand => match crate::github::detail(&pr.repo_slug, pr.number) {
            Ok(d) if posted_already(pr, head, &d, false, reply).is_some() => Went::Failed(ELSEWHERE.into()),
            Ok(_) => post_comment(engine, pr, head, &summary, &comments, agent, reply),
            Err(e) => Went::PostFailed(format!("couldn't look for a review of it already there: {e:#}")),
        },
        ReviewPost::Comment => post_comment(engine, pr, head, &summary, &comments, agent, reply),
    }
}

/// Posts a review as a comment on the PR.
pub(super) fn post_comment(engine: &Handle, pr: &PrItem, head: &str, summary: &str, comments: &[LineComment], agent: &str, reply: Option<i64>) -> Went {
    let body = comment_body(summary, comments, pr, head, agent, reply);
    match crate::github::comment(&pr.repo_slug, pr.number, &body) {
        Ok(link) => {
            engine.pr_changed();
            Went::Posted(link)
        }
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// What an automatic review of a PR would do now, as `--snapshot --review-plan` prints it, as a
/// round that's due goes about it (`Reviewer::due`, `review`, `ask`): nothing is started, sent
/// or posted. The PR is read from GitHub, and its reading kept, as a review does.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    /// Whether it waits on your review, so a review would start once reviews are on.
    pub wanted: bool,
    /// Reviews are on in config.toml.
    pub on: bool,
    /// Where its reviews stand.
    pub stands: Option<AutoReview>,
    /// The commit its last review that got done was of, whose changes since the round reads
    /// (`since_done`).
    pub since: Option<String>,
    /// A review of the PR's commit already among its comments, by its link (`posted_already`):
    /// the round takes that for its review and asks no reviewer.
    pub posted: Option<String>,
    /// The reviewer's session for the PR, which the round goes on in (`kept_session`): none when
    /// there's none it can, and a new session starts (`start`).
    pub goes_on: Option<PlannedGoOn>,
    /// What the reviewer would start as a new session: where there's no session to go on in, or
    /// it can't go on.
    pub start: PlannedStart,
}

/// The reviewer's session going on with the round in a plan (`hand`). The snapshot runs no agents
/// of its own, so a session Codealong's server runs reads as not running there, and shows where it
/// would go on; the server types the round into it where it still runs.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlannedGoOn {
    pub session: String,
    /// Where it goes on, as it isn't running (`goes_on_in`); none for one that runs, which is
    /// sent the round where it runs.
    pub place: Option<Place>,
    /// Codealong's server runs it (`Session::hosted`): where the server still has it, the round
    /// is sent to it there rather than going on in `place`, which the snapshot can't tell.
    pub hosted: bool,
    /// What it's handed (`again_prompt`).
    pub prompt: String,
    /// Why it can't go on, so that a new session starts instead (`start`).
    pub problem: Option<String>,
}

/// The reviewer's start in a plan.
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct PlannedStart {
    pub who: String,
    pub spec: Option<StartSpec>,
    /// The start the spec comes to (start.rs `plan`).
    pub start: Option<crate::start::Plan>,
    /// Why it couldn't start.
    pub problem: Option<String>,
}

pub fn plan(board: &Board, cfg: &Config, key: &str) -> anyhow::Result<Plan> {
    let pr = board.prs.iter().find(|p| p.key == key).ok_or_else(|| anyhow::anyhow!("Codealong doesn't list {key}."))?;
    let head = pr.head_oid.clone().ok_or_else(|| anyhow::anyhow!("GitHub didn't say which commit {key} is at."))?;
    let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
    let mut store: Store = crate::store::read(&path(), WHAT)?.unwrap_or_default();
    let now = now_ms();
    if let Some(t) = store.prs.get_mut(&pr_key(key)) {
        flags::judge(t, Some(pr), |_| reviews.clone().into_owned(), cfg, board, &flags::flagged_here(board), now);
    }
    let t = store.prs.get(&pr_key(key));
    let reply = t.map_or_else(|| author_reply(pr), |t| t.reply_due(pr, board.github_at));
    // Paused for a flag before the kept reviewer is passed over for an error or its limit, as
    // `due` has it.
    let kept = flags::keep_off(seat_for(&reviews, t, &board.lanes, pr), t, board);
    let since = flags::since(&kept, t, since_done(t, &head, reply, &pr.key, &board.machines));
    let flagged = origin(&board.lanes, pr).filter(|(_, s)| board.sessions.blocks(s)).map(|(_, s)| flags::opener_words(s));
    let flagged = flagged.or_else(|| flags::words(&board.sessions, t, now).filter(|_| flags::paused(&board.sessions, t)));
    if flagged.is_some() {
        let on = if pr.mine { reviews.own.auto } else { reviews.auto };
        return Ok(Plan { wanted: false, on, stands: pr.auto_review.clone(), since, posted: None, goes_on: None, start: PlannedStart { who: kept.who, spec: None, start: None, problem: flagged } });
    }
    let seat = flags::keep_off(seat_in(&reviews, t, board, pr, now), t, board);
    let (md, diff, detail) = crate::github::for_reading(pr)?;
    let stands = pr.auto_review.clone();
    let runs_here = board.machines.runs_locally();
    let (wanted, on) = if pr.mine { (runs_here && (wants_own(&reviews, &board.lanes, pr) || own::reviews_here(pr, &board.lanes, &board.machines, now)), reviews.own.auto) } else { (runs_here && wants(&reviews, pr), reviews.auto) };
    if let Some(link) = posted_already(pr, &head, &detail, false, author_reply(pr)) {
        let start = PlannedStart { who: seat.who, spec: None, start: None, problem: Some("A review of this commit is among the PR's comments already, so the round takes that and asks no reviewer.".into()) };
        return Ok(Plan { wanted, on, stands, since, posted: Some(link), goes_on: None, start });
    }
    let changes = since.as_deref().filter(|s| *s != head).and_then(|s| crate::github::changes_since(&pr.repo_slug, s, &head).ok().flatten());
    let files = keep_files(pr, &head, &md, &diff, changes.as_deref()).map_err(anyhow::Error::msg)?;
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let goes_on = kept_session(board, cfg, &seat, now).and_then(|k| board.session(k)).map(|(_, s)| {
        let prompt = again_prompt(pr, &head, since.as_deref(), &login, &goes(&reviews, &board.lanes, pr), &instructions_for(&reviews, pr), &files);
        let (place, problem) = if s.live {
            // One waiting at a prompt takes nothing typed (send.rs `ensure_not_waiting`); one
            // Codealong runs takes it after what it waits on, over its adapter (send.rs `deliver`).
            (None, (!s.hosted && crate::send::waits_on_you(s)).then(|| format!("its session couldn't be sent it: {} is waiting on you to answer a prompt", s.title)))
        } else {
            match goes_on_in(cfg, s) {
                Ok(p) => (Some(p), None),
                Err(e) => (None, Some(e)),
            }
        };
        PlannedGoOn { session: s.key.clone(), place, hosted: s.hosted, prompt, problem }
    });
    let start = match new_start(board, cfg, pr, &head, since.as_deref(), &login, &files, &seat) {
        Ok(spec) => {
            let account = cfg.accounts.iter().find(|a| a.name == spec.account);
            let lane = board.lanes.iter().find(|l| l.id == spec.lane_id);
            let start = account.zip(lane).map(|(a, l)| crate::start::plan(a, spec.place, std::path::Path::new(&l.path), &spec.prompt, &crate::start::new_session_id(), spec.model.as_deref(), None, false));
            PlannedStart { who: seat.who.clone(), spec: Some(spec), start, problem: None }
        }
        Err(e) => PlannedStart { who: seat.who.clone(), spec: None, start: None, problem: Some(e) },
    };
    Ok(Plan { wanted, on, stands, since, posted: None, goes_on, start })
}

/// Parses `back_message` into `(agent, number, title, url, short_head, rest)`.
fn parse_back_message(text: &str) -> Option<(&str, &str, &str, Option<&str>, &str, &str)> {
    let (agent, rest) = text.split_once(" reviewed your pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    // “title” (address) at the commit, a title holding quotes, parentheses and " at " of its own:
    // the commit is a short hash before a period (a comma before 2026-12-05), after what reads as
    // the title and its address, or the title alone in one written before the address went in.
    let at_commit = || {
        rest.match_indices(" at ").filter_map(|(at, m)| {
            let after = &rest[at + m.len()..];
            let sha = after.split([',', '.']).next()?;
            (!sha.is_empty() && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| (rest[..at].strip_prefix('“'), sha, after))
        })
    };
    let (title, url, sha, rest) = at_commit()
        .find_map(|(named, sha, after)| named?.strip_suffix(')')?.rsplit_once("” (").map(|(title, url)| (title, Some(url), sha, after)))
        .or_else(|| at_commit().find_map(|(named, sha, after)| Some((named?.strip_suffix('”')?, None, sha, after))))?;
    Some((agent, number, title, url, sha, rest))
}

/// Returns `(pr_url, short_head)` when `text` is an own-PR review handback (`own::back_message`)
/// carrying a PR URL and commit SHA, or `None` for held notices, other messages, or URL-less
/// legacy messages.
pub(crate) fn review_ref(text: &str) -> Option<(String, String)> {
    if glance_held(text).is_some() {
        return None;
    }
    let (_, _, _, url, sha, _) = parse_back_message(text)?;
    let url = url?.trim();
    (!url.is_empty()).then(|| (url.to_string(), sha.to_string()))
}

/// What a review handed back (`back_message`) or held at the handback backstop (`held_message`)
/// comes to on its card in the conversation (glance.rs): the PR, and either who reviewed it (with
/// how many comments on lines) or that its review is held after N handbacks.
pub fn glance(text: &str) -> Option<crate::glance::Glance> {
    if let Some(g) = glance_held(text) {
        return Some(g);
    }
    let (agent, number, title, url, _, rest) = parse_back_message(text)?;
    // `back_message` says how many comments are on lines after the review's file.
    let lines = rest
        .split_once("Its review is in ")
        .and_then(|(_, r)| r.split_once(". "))
        .and_then(|(r, _)| r.split_once(", with "))
        .map(|(_, n)| match n {
            "a comment on a line" => " · 1 comment".to_string(),
            other => match other.strip_suffix(" comments on lines") {
                Some(count) => format!(" · {count} comments"),
                None => format!(" · {other}"),
            },
        })
        .unwrap_or_default();
    Some(crate::glance::Glance {
        pr: Some(crate::glance::Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: url.map(String::from) }),
        ..crate::glance::line(crate::glance::About::Review, &format!("{} reviewed it{lines}", agent.trim()))
    })
}

/// Whether `text` is a Codealong held-review notice (`own::held_message`), which should not
/// replace a queued review handback in `acp::queue`.
pub fn is_held_notice(text: &str) -> bool {
    glance_held(text).is_some()
}

/// Reads back a held-review notice (`own::held_message`) into its conversation card glance.
fn glance_held(text: &str) -> Option<crate::glance::Glance> {
    let rest = text.strip_prefix("The review of your pull request #")?;
    let (number, rest) = rest.split_once(' ')?;
    let (title, url, after) = rest.match_indices(" at ").find_map(|(at, m)| {
        let after_at = &rest[at + m.len()..];
        let (sha, tail) = after_at.split_once(" is held for ")?;
        if sha.is_empty() || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let named = rest[..at].strip_prefix('“')?.strip_suffix(')')?;
        let (title, url) = named.rsplit_once("” (")?;
        Some((title, url, tail))
    })?;
    let (_, after_after) = after.rsplit_once(" after ")?;
    let count = after_after.split_once(" automatic review handback")?.0.parse::<usize>().ok()?;
    let label = if count == 1 { "review held after 1 handback".to_string() } else { format!("review held after {count} handbacks") };
    Some(crate::glance::Glance {
        pr: Some(crate::glance::Pr { number: number.parse().ok()?, title: title.trim().to_string(), url: Some(url.to_string()) }),
        ..crate::glance::line(crate::glance::About::Review, &label)
    })
}

/// Submits a review of a PR as you for a round's review of `head` (`[reviews] submit`), as
/// `verdict`: your draft review, its text and comments, else `text` (`without_draft`). Only while
/// the PR still waits on your review at that commit, and not when your draft holds words of yours.
/// The draft found is the one submitted, so what's checked is what goes. `commit` is set to the
/// commit it was submitted of, which the board hears of once the round is kept (`run`).
pub(super) fn submit(engine: &Handle, pr: &PrItem, head: &str, verdict: Verdict, text: Option<&str>, commit: &mut Option<Option<String>>) -> Went {
    let reply = author_reply(pr).unwrap_or(0);
    let board = engine.board();
    let cfg = match crate::config::current() {
        Ok(c) => c,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let Some(pr) = board.prs.iter().find(|p| p.key == pr.key) else { return Went::Later };
    if author_reply(pr).is_some_and(|at| at > reply) { return Went::Later; }
    // Nor once another machine of yours has its review: only the one whose review shows submits.
    if !wants(&board.repo_settings.reviews(&cfg.reviews, pr), pr) || pr.head_oid.as_deref() != Some(head) || pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some()) {
        return Went::Later;
    }
    let draft = match crate::github::your_review(&pr.repo_slug, pr.number) {
        Ok(y) => y.draft,
        Err(e) => return Went::PostFailed(format!("{e:#}")),
    };
    let body = match submission(draft.as_ref(), text, None) {
        Ok(body) => body,
        Err(why) => return Went::NotSubmitted(why),
    };
    match crate::github::review_with(&pr.repo_slug, pr.number, verdict, &body, draft.as_ref()) {
        Ok(done) => {
            *commit = Some(done.commit);
            Went::Submitted
        }
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// The text a round's review is submitted with: none of its own where your draft review goes
/// (the draft's, what you wrote going before it: github.rs `review_with`), else `text`
/// (`without_draft`). `by_hand` is what you wrote, where you asked for it from the PR's box
/// (`submit_now`): it goes first, and a draft with words of yours in it goes too, which isn't
/// submitted for you otherwise. Err says why nothing goes.
pub(super) fn submission(draft: Option<&crate::github::Draft>, text: Option<&str>, by_hand: Option<&str>) -> Result<String, String> {
    let words = by_hand.unwrap_or_default().trim();
    match (draft, text) {
        (Some(d), _) if by_hand.is_none() && !crate::github::codealongs_only(&d.whole) => Err("your draft review on it has words of yours, so it's yours to submit.".into()),
        (Some(_), _) => Ok(words.to_string()),
        (None, Some(text)) if words.is_empty() => Ok(text.to_string()),
        (None, Some(text)) if text.is_empty() => Ok(words.to_string()),
        (None, Some(text)) => Ok(format!("{words}\n\n{text}")),
        (None, None) => Err("the agent's draft review isn't on GitHub any more: it was submitted or thrown away.".into()),
    }
}

/// Submits a PR's latest agent review as yours now, as `verdict`, with what you wrote before it,
/// as the PR's box does with the verdict its agent suggests (PrBox.tsx): your draft review, the
/// agent's and whatever you added to it, else the review itself or a link to it as posted
/// (`without_draft`). The review must be of the commit the PR's at and not submitted yet. One
/// GitHub refuses is said where it was asked for, and leaves the round as it was.
pub fn submit_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str, verdict: Verdict, words: &str) -> Result<crate::github::Reviewed, String> {
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong doesn't list that PR any more.")?;
    if !pr.state.is_open() {
        return Err("It's closed.".into());
    }
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    let k = pr_key(&pr.key);
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        if r.busy.contains(&k) {
            return Err("Its review is being read or sent: try again in a moment.".into());
        }
        let round = r.store.prs.get(&k).and_then(|t| t.rounds.last()).filter(|r| r.head == head && matches!(r.stage, ReviewStage::Drafted | ReviewStage::Posted | ReviewStage::Kept));
        let round = round.ok_or("The agent hasn't reviewed the commit it's at now.")?;
        if round.submitted.as_ref().is_some_and(|s| s.failed.is_none()) {
            return Err("The agent's review of it was submitted already.".into());
        }
        let text = without_draft(round, pr, &head, verdict);
        r.busy.insert(k.clone());
        Job::Submit { pr: pr.clone(), head, verdict, text, by_hand: true }
    };
    let Job::Submit { text, .. } = &job else { unreachable!() };
    let sent = crate::github::your_review(&pr.repo_slug, pr.number).map_err(|e| format!("{e:#}")).and_then(|y| {
        let body = submission(y.draft.as_ref(), text.as_deref(), Some(words))?;
        crate::github::review_with(&pr.repo_slug, pr.number, verdict, &body, y.draft.as_ref()).map_err(|e| format!("{e:#}"))
    });
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    match sent {
        Ok(done) => {
            let said = r.told(&job, Went::Submitted, now_ms());
            drop(r);
            engine.approved(&pr.repo_slug, pr.number, verdict, done.commit.clone());
            engine.reviewed(said);
            Ok(done)
        }
        Err(why) => {
            r.busy.remove(&k);
            Err(why)
        }
    }
}

/// Hands a review of a PR of yours to `session`, as a window's send does, while the session can
/// take it (`can_take`) and, unless asked for by hand (`any_head`), while the PR is open or
/// merged at the commit reviewed. The review goes as a file the message names.
pub(super) fn send(engine: &Handle, job: &Job, any_head: bool) -> Went {
    let Job::Send { pr, head, session, review, agent, .. } = job else { return Went::Later };
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if !any_head && (!own::reviewable_state(pr.state) || pr.head_oid.as_deref() != Some(head)) {
        return Went::Later;
    }
    if !board.session(session).is_some_and(|(_, s)| can_take(s)) {
        return Went::Later;
    }
    let login = board.github_login.clone().unwrap_or_else(|| "you".into());
    let triaged = if any_head { None } else { crate::nudges::triage::triage_own_review(engine, pr, head, session, agent, review) };
    let digest = match triaged {
        Some(crate::nudges::triage::Decision::Ignore(reason)) => return Went::Triaged(reason),
        Some(crate::nudges::triage::Decision::Notify(digest)) => Some(digest),
        None => None,
    };
    // Re-check against the latest board after triage (which can take tens of seconds) so a PR
    // that advanced to a newer commit or closed meanwhile isn't handed a stale review.
    if !any_head {
        let latest = engine.board();
        if let Some(cur) = latest.prs.iter().find(|p| p.key == pr.key) {
            if !own::reviewable_state(cur.state) || cur.head_oid.as_deref() != Some(head) {
                return Went::Later;
            }
        }
    }
    let file = match crate::attachments::keep(review_file(pr, head, agent, review).as_bytes(), &format!("review-{}-{}.md", pr.number, short(head))) {
        Ok(a) => a.reference(),
        Err(e) => return Went::PostFailed(format!("its review couldn't be kept for it to read: {e:#}")),
    };
    let base = back_message(pr, head, agent, &login, &file, parse_reply(review).1.len());
    let text = match digest {
        Some(d) => crate::nudges::triage::format_triaged_review(&base, &d),
        None => base,
    };
    let sent = if any_head { crate::send::tell_by_hand(engine, session, &text) } else { crate::send::tell(engine, session, &text) };
    match sent {
        Ok(_) => Went::Sent(session.clone()),
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// Tells a PR of yours' primary session once that automatic handback of its review of commit
/// `head` is paused at the session-wide backstop, so the session knows not to wait for it.
pub(super) fn send_held(engine: &Handle, pr: &PrItem, head: &str, session: &str, handbacks: usize) -> Went {
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key == pr.key).unwrap_or(pr);
    if !own::reviewable_state(pr.state) || pr.head_oid.as_deref() != Some(head) {
        return Went::Later;
    }
    if !board.session(session).is_some_and(|(_, s)| can_take(s)) {
        return Went::Later;
    }
    let login = board.github_login.as_deref().unwrap_or("your user");
    let text = own::held_message(pr, head, login, handbacks);
    match crate::send::tell(engine, session, &text) {
        Ok(_) => Went::Sent(session.to_string()),
        Err(e) => Went::PostFailed(format!("{e:#}")),
    }
}

/// Starts a review of PR `key` now, as Review with… asks: a round of the same reviews `[reviews]
/// auto` starts (`Job::Review`), the PR written out for it, told what `[reviews] prompt` says, its
/// review posted where `[reviews] post` says and submitted as `[reviews] submit` does, but
/// whatever `[reviews] auto` says, and of a commit reviewed already too. Works on open and merged
/// PRs (never one closed without merging). It runs on `account`, on its own model, else on the
/// reviewer config.toml names (`seat_for`: Auto's account for none). That reviewer's session for
/// the PR is asked again when it has one; else a new one starts out of sight. Not while a round of
/// the PR is under way. One that doesn't start is said where it was asked for, and leaves the PR's
/// reviews as they were.
pub fn review_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str, account: Option<&str>) -> Result<(), String> {
    let board = engine.board();
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong reviews only the pull requests it lists, and it doesn't list this one.")?;
    if !own::reviewable_state(pr.state) {
        return Err("It's closed.".into());
    }
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    if board.repo_settings.pending(pr) {
        return Err(format!("Codealong is still reading {}'s team settings ({}): try again in a moment.", pr.repo_slug, crate::teamfile::FILE));
    }
    let k = pr_key(&pr.key);
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        let reviews = board.repo_settings.reviews(&cfg.reviews, pr);
        r.clear_for_hand(&k, on(&reviews), now_ms())?;
        let t = r.store.prs.get(&k);
        let seat = match account.map(str::trim).filter(|a| !a.is_empty()) {
            Some(a) => named_seat(a, "", "", t),
            None => {
                // Another provider's than one that flagged a review of it, where one can.
                let mut seat = flags::keep_off(past_error(seat_for(&reviews, t, &board.lanes, pr), t, &board), t, &board);
                if flags::nobody_takes(&cfg, &board, pr, &seat, now_ms()) {
                    seat.without.clear();
                }
                seat
            }
        };
        let reply = t.map_or_else(|| author_reply(pr), |t| t.reply_due(pr, board.github_at));
        let since = flags::since(&seat, t, since_done(t, &head, reply, &pr.key, &board.machines));
        let job = Job::Review { pr: pr.clone(), head, since, prev_diff_hash: None, seat, by_hand: true };
        r.busy.insert(k.clone());
        job
    };
    let Job::Review { head, since, seat, .. } = &job else { unreachable!() };
    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| review(engine, pr, head, since.as_deref(), None, seat, true))).unwrap_or_else(|_| Went::NotStarted("It stopped partway.".into()));
    let failed = match &went {
        Went::NotStarted(why) | Went::Unreachable(why) => Some(why.clone()),
        Went::Later => Some("It moved on as it was asked: try again.".into()),
        Went::Started(parts) | Went::StartedDiff { parts, .. } if parts.iter().all(|p| p.state == PartState::Failed) => Some(parts.iter().filter_map(|p| p.note.as_deref()).collect::<Vec<_>>().join(" ")),
        _ => None,
    };
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    match failed {
        Some(why) => {
            r.busy.remove(&k);
            r.save();
            Err(format!("Codealong couldn't start a review of #{}: {why}", pr.number))
        }
        None => {
            let said = r.told(&job, went, now_ms());
            drop(r);
            engine.reviewed(said);
            Ok(())
        }
    }
}

/// Where a PR's latest round stands, as `codealong pr review` says once it has started one: its
/// commit and its reviewers, each with its session to follow (`codealong session wait`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Begun {
    pub stage: ReviewStage,
    pub head: String,
    pub parts: Vec<ReviewPart>,
}

/// PR `key`'s latest round, as reviews.json has it.
pub fn begun(reviewer: &Mutex<Reviewer>, key: &str) -> Option<Begun> {
    let r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    let round = r.store.prs.get(&pr_key(key))?.rounds.last()?;
    Some(Begun { stage: round.stage, head: round.head.clone(), parts: parts_of(round) })
}

/// Tries PR `key`'s review again, as Try again on its card and on its notice asks, and says what
/// it did: a review its agent wrote of the commit the PR is at, which wasn't posted, is posted
/// (`Reviewer::repost`) rather than written again, and so is one written in a session the round
/// gave up on, which went on later (`Reviewer::take_up`); else the PR is reviewed again
/// as Review with… does on the reviewer config.toml names (`review_now`), in that reviewer's
/// session for the PR while it can go on.
pub fn again(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str) -> Result<String, String> {
    let board = engine.board();
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let pr = board.prs.iter().find(|p| p.key.eq_ignore_ascii_case(key)).ok_or("Codealong reviews only the pull requests it lists, and it doesn't list this one.")?;
    let head = pr.head_oid.clone().ok_or("GitHub hasn't said which commit it's at yet.")?;
    let k = pr_key(&pr.key);
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    r.clear_for_hand(&k, on(&board.repo_settings.reviews(&cfg.reviews, pr)), now_ms())?;
    if r.repost(&k, &head) {
        drop(r);
        engine.reviewed(Ok(()));
        return Ok(format!("Posting the agent's review of #{} again: its card says how it goes.", pr.number));
    }
    if r.take_up(&k, &board, pr) {
        drop(r);
        engine.reviewed(Ok(()));
        return Ok(format!("The session that reviewed #{} went on after all: Codealong takes its review from there, and its card says how it goes.", pr.number));
    }
    drop(r);
    review_now(engine, reviewer, key, None)?;
    Ok(format!("Reviewing #{} again: its card says how it goes.", pr.number))
}

/// Hands a PR of yours' latest review to its primary session now, as its Review tab's Send
/// asks: whether or not sending is on, and one that found nothing to raise too.
pub fn send_now(engine: &Handle, reviewer: &Mutex<Reviewer>, key: &str) -> Result<(), String> {
    let board = engine.board();
    let pr = board.prs.iter().find(|p| p.key == key).ok_or("Codealong doesn't list that PR any more.")?;
    let (_, s) = origin(&board.lanes, pr).ok_or("The PR's primary session isn't here any more.")?;
    if !can_take(s) {
        return Err(if s.live { "The PR's primary session waits on you: answer it first." } else { "The PR's primary session isn't running here." }.into());
    }
    let job = {
        let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
        let k = pr_key(key);
        if r.busy.contains(&k) {
            return Err("Its review is being read or sent: try again in a moment.".into());
        }
        let t = r.store.prs.get(&k).ok_or("It has no review to send.")?;
        let round = t.rounds.iter().rev().find(|r| r.parts.iter().any(|p| p.state == PartState::Done)).ok_or("It has no review to send.")?;
        let p = round.parts.iter().find(|p| p.state == PartState::Done).ok_or("It has no review to send.")?;
        let job = Job::Send { pr: pr.clone(), head: round.head.clone(), session: s.key.clone(), review: p.review.clone().unwrap_or_default(), agent: p.label(), by_hand: true };
        r.busy.insert(k.clone());
        r.sending_by_hand.insert(k);
        job
    };
    let went = send(engine, &job, true);
    let failed = match &went {
        Went::Sent(_) => None,
        Went::PostFailed(why) => Some(why.clone()),
        _ => Some("The PR's primary session can't take it now.".to_string()),
    };
    let mut r = reviewer.lock().unwrap_or_else(|e| e.into_inner());
    let k = pr_key(key);
    match failed {
        None => {
            let said = r.told(&job, went, now_ms());
            r.sending_by_hand.remove(&k);
            drop(r);
            engine.reviewed(said);
            Ok(())
        }
        // A send by hand that didn't go is said where it was asked for, and leaves the round as
        // it was.
        Some(why) => {
            r.busy.remove(&k);
            r.sending_by_hand.remove(&k);
            Err(why)
        }
    }
}

/// Does a job and tells `reviewer` how it went, and the engine, which says a failure as a notice
/// until a later job goes through.
pub fn run(engine: &Handle, reviewer: &Mutex<Reviewer>, job: Job) {
    let mut submitted = None;
    let went = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &job {
        Job::Review { pr, head, since, prev_diff_hash, seat, by_hand } => review(engine, pr, head, since.as_deref(), prev_diff_hash.as_deref(), seat, *by_hand),
        Job::Read { session, at, .. } => read(engine, session, *at),
        Job::CarryOn { pr, session, model, effort, .. } => carry_on(engine, pr, session, model.as_deref(), effort.as_deref()),
        Job::Verify { pr, head, part, review, is_rereview } => {
            let without = flags::verifiers_without(&engine.board().sessions, reviewer.lock().unwrap_or_else(|e| e.into_inner()).store.prs.get(&pr_key(&pr.key)), *part);
            Went::Verified(without.and_then(|without| verify::run_verify(engine, pr, head, review, *is_rereview, &without)))
        }
        Job::Post { pr, head, review, agent, round, by_hand, reply } => post(engine, pr, head, review, agent, *round, *by_hand, *reply),
        Job::Send { .. } => send(engine, &job, false),
        Job::SendHeld { pr, head, session, handbacks } => send_held(engine, pr, head, session, *handbacks),
        Job::Submit { pr, head, verdict, text, .. } => submit(engine, pr, head, *verdict, text.as_deref(), &mut submitted),
        Job::Allow { session, .. } => allow(engine, session),
        Job::Close { key, session, at } => {
            close_unseen(engine, key, session, *at);
            Went::Later
        }
        Job::Cancel { key, session, asked_at, max_since } => {
            cancel_review(engine, key, session, *asked_at, *max_since);
            Went::Later
        }
    }))
    .unwrap_or_else(|_| Went::Failed("It stopped partway.".into()));
    // Nothing waits on a close or cancel, and neither says anything of the reviews' notice.
    if matches!(job, Job::Close { .. } | Job::Cancel { .. }) {
        return;
    }
    let said = reviewer.lock().unwrap_or_else(|e| e.into_inner()).told(&job, went, now_ms());
    show(engine, &job, said, submitted);
}

/// Has the board show how a job went. A review it submitted for you comes after the round that
/// says so, never before: a board with the review alone takes it for yours, and what waits on
/// your own word (board/teamasks.rs) for answered.
pub(super) fn show(engine: &Handle, job: &Job, said: Result<(), Said>, submitted: Option<Option<String>>) {
    engine.reviewed(said);
    if let (Job::Submit { pr, verdict, .. }, Some(commit)) = (job, submitted) {
        engine.approved(&pr.repo_slug, pr.number, *verdict, commit);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, OwnReviewsCfg, ProjectCfg, RepoCfg, RoutingGroupCfg, RoutingStrategy};
    use codealong_peer::api::{PlaceOption, ReviewerPick, StartAccount};

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: Some(name.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn starts_in(a: &AccountCfg, place: Place) -> StartAccount {
        let places = vec![PlaceOption { place, label: String::new(), behind: false, service: false, isolates_in: Vec::new(), modes: None }];
        StartAccount { places, ..crate::start::account_options(a, Err(String::new()), "Terminal", || None, Vec::new) }
    }

    /// What Review with… says beside the reviewer Settings has: the group's or Auto's own pick of
    /// the accounts that can review, by the reviews each gave before, not by every start.
    #[test]
    fn says_whom_each_reviewer_settings_name_comes_to_now() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let group = |name: &str, members: &[&str]| RoutingGroupCfg { name: name.into(), strategy: RoutingStrategy::RoundRobin, members: members.iter().map(|a| member(a)).collect() };
        let mut cfg = Config { accounts: vec![account("solo", "claude"), account("second", "claude"), account("appless", "codex")], ..Config::default() };
        cfg.routing.groups = vec![group("turns", &["appless", "solo", "second"]), group("for-kestrel", &["second"])];
        cfg.reviews = ReviewsCfg { account: "turns".into(), own: OwnReviewsCfg { account: "solo".into(), ..OwnReviewsCfg::default() }, ..ReviewsCfg::default() };
        // A repo whose reviews are left on Auto, in a project with a group of its own for it.
        let mut repo = RepoCfg::default();
        repo.reviews.account = Some(String::new());
        cfg.repos = [("kestrel/app".to_string(), repo)].into();
        cfg.projects = vec![ProjectCfg { name: "Kestrel".into(), default: Some("for-kestrel".into()), ..ProjectCfg::default() }, ProjectCfg { name: "Atlas".into(), ..ProjectCfg::default() }];
        let accounts = [starts_in(&cfg.accounts[0], Place::Background), starts_in(&cfg.accounts[1], Place::Background), starts_in(&cfg.accounts[2], Place::CodexApp)];
        let pick = |group: &str, project: &str, account: &str| ReviewerPick { group: group.into(), model: String::new(), project: project.into(), account: account.into() };
        // Not the first member, which only starts in its app; the account Settings names is itself.
        assert_eq!(reviewers_now(&cfg, &Board::default(), &accounts, 1_000), [pick("", "", "solo"), pick("", "Kestrel", "second"), pick("turns", "", "solo")]);
        // One whose group has nobody who can review still has its entry, naming nobody.
        let appless = [starts_in(&cfg.accounts[0], Place::Background), starts_in(&cfg.accounts[1], Place::ClaudeApp)];
        assert_eq!(reviewers_now(&cfg, &Board::default(), &appless, 1_000), [pick("", "", "solo"), pick("", "Kestrel", ""), pick("turns", "", "solo")]);
        // Having reviewed, the next takes its turn; a start of your own isn't a review.
        let reviewed = |helper: Option<crate::model::Helper>| {
            let s = crate::model::Session { account: "solo".into(), started_at: Some(900), helper, ..crate::fixtures::session("claude:solo:r1") };
            let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![s])], ..Board::default() };
            reviewers_now(&cfg, &board, &accounts, 1_000).last().unwrap().account.clone()
        };
        assert_eq!(reviewed(Some(crate::model::Helper { pr: Some("kestrel/app#7".into()), ..Default::default() })), "second");
        assert_eq!(reviewed(None), "solo");
    }
}
