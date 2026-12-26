//! Scheduling review rounds and advancing their reviewers from board snapshots.

use super::*;

/// What's next for a round under way on PR `pr`, which is at `head` now. The reviewer's turn is
/// read once its session ended it, told to carry on when it was cut off partway (a few times at
/// most), and fails once its session is gone a while; once it's settled, its review is posted,
/// or the round ends without one. A turn that ended is read, and its review posted, whatever
/// commit the PR is at by then (`post`): a review finished 78 seconds after a push was thrown away
/// unread, and its PR's author waited on it (2026-11-12). A round stuck while the PR moved on,
/// its reviewer neither at work nor done, ends, for the next, once what its reviewer waits on has
/// been offered to its harness to allow.
fn next(r: &mut Round, board: &Board, pr: &PrItem, head: &str, wanted: bool, is_rereview: bool, cfg: &ReviewsCfg, now: i64) -> Next {
    let working = |k: &str| board.session(k).is_some_and(|(_, s)| s.status == Status::Working);
    let to_allow = |k: &str| board.session(k).is_some_and(|(_, s)| waits_to_be_allowed(s));
    let ended = |p: &Part| p.session.as_deref().and_then(|k| board.session(k)).is_some_and(|(_, s)| turn_ended(s, p.at));
    let goes_on = |p: &Part| p.pending.is_some() || p.session.as_deref().is_some_and(working) || ended(p);
    if head != r.head && wanted && r.parts.iter().any(Part::reviewing) && !r.parts.iter().filter(|p| p.reviewing()).any(goes_on) {
        // A reviewer waiting on what its harness allows a review (a web search) is allowed it
        // before its round makes way: its turn goes on, and the next round is typed into it as
        // into any that worked while commits came. Ended at its prompt, the next round couldn't
        // be sent to it, closed its terminal with the prompt up and started afresh (`ask`; four
        // reviews went so in a day, 2026-11-09). Left to you, the round makes way on its next look.
        if let Some(k) = r.parts.iter().filter(|p| p.reviewing() && !p.left).find_map(|p| p.session.clone().filter(|k| to_allow(k))) {
            return Next::Job(Job::Allow { pr: pr.clone(), session: k });
        }
        // A turn that stopped with an error says so all the same, as the turn of a review whose
        // commits came in while it worked often does once it's over: the next round then starts
        // afresh, not in the session that stopped (`past_error`).
        for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
            if let Some((_, s)) = p.session.as_deref().and_then(|k| board.session(k)).filter(|(_, s)| p.errored_in(s)) {
                fail(p, &errored_note(s));
            }
        }
        end(r, ReviewStage::Failed, Some(MADE_WAY.into()), now);
        return Next::Changed;
    }
    let mut changed = false;
    for (i, p) in r.parts.iter_mut().enumerate().filter(|(_, p)| p.reviewing()) {
        let Some(k) = p.session.clone() else { continue };
        match board.session(&k) {
            Some((_, s)) if turn_ended(s, p.at) => return Next::Job(Job::Read { pr: pr.clone(), head: r.head.clone(), part: i, session: k, at: p.at }),
            Some((_, s)) if s.status != Status::Working && board.automation_blocked(&k) => {
                fail(p, &flags::cut_off_note(s));
                changed = true;
            }
            Some((_, s)) if p.errored_in(s) => {
                fail(p, &errored_note(s));
                changed = true;
            }
            Some((_, s)) if p.cleanup_waiting_in(s) => {}
            Some((_, s)) if p.cut_off_in(s) && p.carried_on.len() < CARRY_ONS => {
                return Next::Job(Job::CarryOn { pr: pr.clone(), head: r.head.clone(), part: i, session: k, model: p.model().map(String::from), effort: p.effort().map(String::from) });
            }
            Some((_, s)) if p.cut_off_in(s) => {
                fail(p, &format!("Its turn was cut off partway again after it was told to carry on {CARRY_ONS} times."));
                changed = true;
            }
            Some((_, s)) if waits_to_be_allowed(s) => return Next::Job(Job::Allow { pr: pr.clone(), session: k }),
            None if now - p.at > SHOW_MS => {
                fail(p, "Its session is gone.");
                changed = true;
            }
            _ => {}
        }
    }
    if r.parts.iter().any(Part::reviewing) {
        // Nothing above moves it, and nothing has been at work on it for hours: it's given up on.
        if changed || !r.stuck(board, now) {
            return if changed { Next::Changed } else { Next::Wait };
        }
        for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
            fail(p, STUCK);
        }
    }
    if let Some((i, p)) = r.parts.iter().enumerate().find(|(_, p)| p.state == PartState::Done) {
        let review = p.review.clone().unwrap_or_default();
        if cfg.verify && !p.verified && own::needs_verify(pr.mine, &review, &cfg.own) {
            return Next::Job(Job::Verify { pr: pr.clone(), head: r.head.clone(), part: i, review, is_rereview });
        }
        return Next::Job(Job::Post { pr: pr.clone(), head: r.head.clone(), review, agent: p.label(), round: r.at, by_hand: r.by_hand, reply: r.reply_at.filter(|at| *at > 0) });
    }
    let skip = r.parts.iter().find(|p| p.state == PartState::Skipped).and_then(|p| p.note.clone());
    let why = r.parts.iter().filter_map(|p| p.note.as_deref()).collect::<Vec<_>>().join(" ");
    match skip {
        Some(s) => end(r, ReviewStage::Skipped, Some(s), now),
        None => end(r, ReviewStage::Failed, Some(if why.is_empty() { "No review got done.".into() } else { why }), now),
    }
    Next::Changed
}

/// Whether an automatic review's seat is paused because every account it can run on has an
/// unavailable CLI (`Adapter::cli_unavailable`): deferring the round keeps `head` unreviewed so
/// it starts automatically once the CLI is restored rather than recording a permanent failure.
fn seat_paused(seat: &Seat, accounts: &[AccountCfg], groups: &[RoutingGroupCfg], home: &Path) -> bool {
    let Some(name) = seat.account.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
        return false;
    };
    let unavailable = |a: &AccountCfg| crate::harness::of(a).is_some_and(|h| h.cli_unavailable(a, home).is_some());
    if let Some(a) = accounts.iter().find(|a| a.name == name) {
        return !a.disabled && unavailable(a);
    }
    let Some(group) = groups.iter().find(|g| g.name == name) else {
        return false;
    };
    let members: Vec<&AccountCfg> = if group.members.is_empty() {
        accounts.iter().filter(|a| !a.disabled).collect()
    } else {
        group.members.iter().filter_map(|m| accounts.iter().find(|a| !a.disabled && a.name == m.account.trim())).collect()
    };
    !members.is_empty() && members.iter().all(|a| unavailable(a))
}

fn round_holds_place(r: &Round, board: &Board, now: i64, include_cut_off: bool) -> bool {
    r.stage == ReviewStage::Reviewing
        && r.parts.iter().any(|p| {
            p.reviewing()
                && match &p.session {
                    Some(k) => board.session(k).is_none_or(|(_, s)| {
                        (s.status == Status::Working && !p.silent(s, now))
                            || (!board.automation_blocked(k)
                                && !p.cleanup_waiting_in(s)
                                && if p.cut_off_in(s) { include_cut_off } else { p.starting(now) })
                    }),
                    None => p.pending.is_some(),
                }
        })
}

/// Cancel jobs for the reviewing parts of an automatic round that just gave way to another
/// machine (`ELSEWHERE`).
fn cancels_for(key: &str, r: &Round) -> Vec<Job> {
    r.parts
        .iter()
        .filter(|p| p.reviewing())
        .filter_map(|p| {
            let session = p.session.clone()?;
            let asked_at = p.last_asked();
            let max_since = if p.carried_on.is_empty() { r.at.saturating_add(1_000) } else { asked_at.saturating_add(120_000) };
            Some(Job::Cancel { key: key.to_string(), session, asked_at, max_since })
        })
        .collect()
}

/// Whether `board` was composed with round `r` already recorded as `UnderWay` on `pr`: an
/// earlier board from before `engine.reviewed()` reloaded `reviews.json` hadn't weighed this
/// machine's claim yet, so its `elsewhere` must not abort the newly started round.
fn board_saw_round(pr: &PrItem, r: &Round) -> bool {
    pr.shared_review.round.as_ref().is_some_and(|c| c.head == r.head && c.state == ClaimState::UnderWay && c.at == r.at)
}

/// Records the earliest wake timestamp in `slot`.
fn sooner(slot: &mut Option<i64>, at: Option<i64>) {
    if let Some(at) = at {
        *slot = Some(slot.map_or(at, |w| w.min(at)));
    }
}

/// Earliest `SHOW_MS` deadline for a reviewing round's parts whose session is still pending or
/// missing from `board`.
fn round_wait(r: &Round, board: &Board, now: i64) -> Option<i64> {
    r.parts
        .iter()
        .filter(|p| p.reviewing())
        .filter_map(|p| match (&p.pending, &p.session) {
            (Some(pending), _) if now - pending.at <= SHOW_MS => Some(pending.at + SHOW_MS + 1),
            (None, Some(k)) if board.session(k).is_none() && now - p.at <= SHOW_MS => Some(p.at + SHOW_MS + 1),
            _ => None,
        })
        .min()
}

impl Reviewer {
    /// The jobs due now, at `now` (ms), with reviews on as `cfg` says. A round under way goes on
    /// (`next`); a PR that waits on your review at a commit no round has had is to be reviewed,
    /// at once the first time and once its branch has held still after that, while fewer than
    /// `AT_ONCE` rounds are under way. Nothing for a PR with a job under way, or whose wait after
    /// a try isn't over.
    pub fn due(&mut self, board: &Board, cfg: &ReviewsCfg, now: i64) -> Vec<Job> {
        self.due_with(board, cfg, &Config::default(), &crate::util::home(), now)
    }

    /// `due`, with the rest of config.toml (`all`), whose accounts and groups say where a round
    /// can start.
    pub fn due_with(&mut self, board: &Board, cfg: &ReviewsCfg, all: &Config, home: &Path, now: i64) -> Vec<Job> {
        self.wake.observe(board.rev);
        // With reviews off, only what was asked for by hand goes on, plus ending stalled
        // automatic rounds whose PR has ended so reviewdone doesn't hold their sessions.
        let settings = &board.repo_settings;
        if !(settings.reviews_on(cfg) || self.store.prs.values().any(|t| t.rounds.last().is_some_and(|r| r.by_hand || r.stage == ReviewStage::Reviewing))) || board.github_login.is_none() {
            self.wake.schedule(None);
            // What a round ended by hand had started is closed all the same.
            let ended = std::mem::take(&mut self.ended);
            return self.closes(board, &ended);
        }
        let mut look_again: Option<i64> = None;
        let on_for = |pr: Option<&PrItem>| pr.map_or(cfg.auto || cfg.own.auto, |p| on(&settings.reviews(cfg, p)));
        let mut changed = false;
        let mut under_way = self.parts_under_way();
        under_way.append(&mut self.ended);
        let listed: HashMap<String, &PrItem> = board.prs.iter().map(|p| (pr_key(&p.key), p)).collect();
        let flagged = flags::flagged_here(board);
        // Sessions from starts that didn't name them, once they show; one that doesn't in time
        // fails its part, and its round is taken up again should it show later (`take_up`). And
        // when each session is first seen at work on what it was asked (`Part::begun`).
        for (key, t) in self.store.prs.iter_mut() {
            let pr = listed.get(key).copied();
            changed |= flags::judge(t, pr, |pr| settings.reviews(cfg, pr).into_owned(), all, board, &flagged, now);
            let on = on_for(pr);
            let failed = t.rounds.last().filter(|r| r.stage == ReviewStage::Failed).map(|r| r.by_hand);
            if let (Some(by_hand), Some(pr)) = (failed, pr) {
                let rcfg = settings.reviews(cfg, pr);
                if by_hand || (on && (wanted_here(&rcfg, board, pr, now) || own::recover_merged(&rcfg, &board.lanes, &board.machines, pr))) {
                    changed |= t.take_up(board, pr, false);
                }
            }
            // What a start that named no session made isn't one asked before (`found`).
            let asked: HashSet<String> = t.rounds.last().filter(|r| r.parts.iter().any(|p| p.pending.is_some())).map(|_| t.asked().map(String::from).collect()).unwrap_or_default();
            let Some(r) = t.rounds.last_mut().filter(|r| r.stage == ReviewStage::Reviewing) else { continue };
            // A round `next` never looks at, a PR's that isn't listed or whose reviews were turned
            // off, would hold a place for good (and one whose PR ended with reviews off would keep
            // reviewdone from archiving its session). `next` gives up on the rest itself, once
            // nothing it does would move them: a review written while Codealong was closed is still
            // read.
            let ended_off = !(on || r.by_hand) && pr.is_some_and(|p| !p.state.is_open());
            if !self.busy.contains(key) && (ended_off || ((pr.is_none() || !(on || r.by_hand)) && r.stuck(board, now))) {
                let why = if ended_off { TURNED_OFF } else { STUCK };
                for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
                    fail(p, why);
                }
                end(r, ReviewStage::Failed, Some(why.into()), now);
                changed = true;
                continue;
            }
            if !(on || r.by_hand) {
                continue;
            }
            for p in r.parts.iter_mut().filter(|p| p.reviewing()) {
                if let Some(pending) = p.pending.clone() {
                    if let Some(s) = pr.and_then(|pr| found(board, &pending, pr, &asked)) {
                        t.sessions.insert(p.who.clone(), s.clone());
                        p.session = Some(s);
                        p.pending = None;
                        changed = true;
                    } else if now - pending.at > SHOW_MS {
                        // Where to look is kept: it may show yet.
                        fail(p, NEVER_SHOWED);
                        changed = true;
                    }
                }
                // A board from before it was asked says nothing of that turn.
                if let Some(k) = &p.session {
                    if !p.begun() && now >= p.last_asked() && board.session(k).is_some_and(|(_, s)| at_work(s)) {
                        p.began = Some(now);
                        changed = true;
                    }
                }
                // What was left to you is offered again once its session is seen gone on from it,
                // here on every board: `next` isn't asked for a while after an offer (`next_at`),
                // and the session may be at its next prompt by then.
                if p.left && !p.session.as_deref().is_some_and(|k| board.session(k).is_some_and(|(_, s)| waits_to_be_allowed(s))) {
                    p.left = false;
                }
            }
        }
        // PRs that no longer wait on you are forgotten a while after their last round.
        let before = self.store.prs.len();
        self.store.prs.retain(|k, t| listed.get(k).is_some_and(|p| wanted_here(&settings.reviews(cfg, p), board, p, now)) || t.rounds.last().is_some_and(|r| now - r.ended_at.unwrap_or(r.at) < KEEP_MS) || self.busy.contains(k));
        changed |= self.store.prs.len() != before;
        // A round holds a place while one of its sessions works and has written something lately
        // (`SILENT_MS`), is starting, or was cut off partway, to be told to carry on or just told.
        let mut running: HashSet<String> = self.busy.iter().cloned().chain(self.store.prs.iter().filter(|(k, t)| !self.busy.contains(*k) && t.rounds.last().is_some_and(|r| round_holds_place(r, board, now, true))).map(|(k, _)| k.clone())).collect();
        let mut active: HashSet<String> = self.busy.iter().cloned().chain(self.store.prs.iter().filter(|(k, t)| !self.busy.contains(*k) && t.rounds.last().is_some_and(|r| round_holds_place(r, board, now, false))).map(|(k, _)| k.clone())).collect();
        #[cfg(test)]
        tests::run_after_slot_count_hook();
        let mut jobs = Vec::new();
        let mut prs: Vec<&PrItem> = board.prs.iter().collect();
        // The longest waiting first.
        prs.sort_by_key(|p| (p.requested_at.unwrap_or(p.updated_at), p.key.clone()));
        for pr in prs {
            let key = pr_key(&pr.key);
            let Some(head) = pr.head_oid.clone() else { continue };
            let seen = self.heads.entry(key.clone()).or_insert_with(|| (head.clone(), now));
            if seen.0 != head {
                *seen = (head.clone(), now);
            }
            let held_since = seen.1;
            let wait = (!self.busy.contains(&key)).then(|| self.next_at.get(&key).copied().filter(|&t| now < t)).flatten();
            sooner(&mut look_again, wait);
            if self.busy.contains(&key) || wait.is_some() {
                continue;
            }
            let cfg = settings.reviews(cfg, pr);
            let cfg = cfg.as_ref();
            // A review another machine wrote of a PR of yours this one owns is kept here, to go
            // back to its primary session as one written here would.
            if pr.mine && origin(&board.lanes, pr).is_some() {
                changed |= own::note_origin(&mut self.store, &key, &board.lanes, pr);
                changed |= own::import(&mut self.store, &key, pr, &board.machines, &cfg.own);
            }
            let want = wanted_here(cfg, board, pr, now);
            let on = on(cfg);
            // Another machine of yours has its review (`reviewer_of`).
            let elsewhere = pr.auto_review.as_ref().is_some_and(|a| a.machine.is_some());
            let is_rereview = self.store.prs.get(&key).and_then(|t| {
                let r = t.rounds.last()?;
                // Retire the local-history fallback once no reviewing round predates `since`.
                r.since.as_deref().or_else(|| flags::done_unflagged(t).map(|r| r.head.as_str())).map(|h| h != r.head || !r.by_hand)
            }).unwrap_or(false);
            if let Some(r) = self.store.prs.get_mut(&key).and_then(|t| t.rounds.last_mut()).filter(|r| r.stage == ReviewStage::Reviewing && (on || r.by_hand)) {
                // That machine's round of this commit came first: this one's gives way, and its
                // active reviewer turn is cancelled if still running this review.
                if elsewhere && !r.by_hand && r.head == head && board_saw_round(pr, r) {
                    jobs.extend(cancels_for(&key, r));
                    end(r, ReviewStage::Failed, Some(ELSEWHERE.into()), now);
                    changed = true;
                    continue;
                }
                match next(r, board, pr, &head, want, is_rereview, cfg, now) {
                    Next::Job(Job::CarryOn { .. }) if !r.by_hand && !active.contains(&key) && active.len() >= AT_ONCE => {}
                    Next::Job(job) => {
                        if matches!(job, Job::CarryOn { .. }) {
                            active.insert(key.clone());
                            running.insert(key.clone());
                        }
                        self.busy.insert(key);
                        jobs.push(job);
                    }
                    Next::Changed => changed = true,
                    Next::Wait => sooner(&mut look_again, round_wait(r, board, now)),
                }
                continue;
            }
            if let Some(job) = own::send_or_cap(&mut self.store, &mut self.sending_to, board, cfg, pr, &head, now, &mut changed) {
                self.busy.insert(key);
                jobs.push(job);
                continue;
            }
            // What its repo's team sets for it (words for its reviewer, verdicts never submitted)
            // isn't read yet: its review and what's submitted for you wait for it.
            if settings.pending(pr) || elsewhere {
                continue;
            }
            if let Some((r, verdict)) = self.store.prs.get(&key).and_then(|t| t.rounds.last()).and_then(|r| Some((r, submit_due(cfg, pr, r, &head)?))) {
                let text = without_draft(r, pr, &head, verdict);
                self.busy.insert(key);
                jobs.push(Job::Submit { pr: pr.clone(), head, verdict, text, by_hand: false });
                continue;
            }
            if !want {
                continue;
            }
            let t = self.store.prs.get(&key);
            let reply = t.map_or_else(|| author_reply(pr), |t| t.reply_due(pr, board.github_at));
            if flags::paused(&board.sessions, t) || review_seat(board, pr, flags::keep_off(seat_for(cfg, t, &board.lanes, pr), t, board), false).is_none() {
                continue;
            }
            if t.is_some_and(|t| t.had_round_of(&head) && !t.retries(&head, board.github_at)) && reply.is_none() {
                continue;
            }
            if own::capped(pr, t, cfg.own.max_rounds) {
                continue;
            }
            // A first local attempt also lets a reply picked up from another Mac settle.
            let held_since = t.filter(|t| !t.rounds.is_empty()).map(|_| held_since).max(reply);
            let quiet_until = held_since.map(|at| at + own::quiet_ms(pr.mine)).filter(|&t| now < t);
            sooner(&mut look_again, quiet_until);
            if quiet_until.is_some() || running.len() >= AT_ONCE {
                continue;
            }
            let seat = flags::keep_off(seat_in(cfg, t, board, pr, now), t, board);
            if seat_paused(&seat, &all.accounts, &all.routing.groups, home) {
                continue;
            }
            let prev_diff_hash = t.filter(|_| reply.is_none()).and_then(Tracked::last_done_diff_hash).map(String::from);
            running.insert(key.clone());
            active.insert(key.clone());
            self.busy.insert(key);
            let since = flags::since(&seat, t, since_done(t, &head, reply, &pr.key, &board.machines));
            jobs.push(Job::Review { pr: pr.clone(), since, prev_diff_hash, head, seat, by_hand: false });
        }
        // Beside the PRs' jobs: a close changes nothing of their rounds.
        jobs.extend(self.closes(board, &under_way));
        self.wake.schedule(look_again);
        if changed {
            self.save();
        }
        jobs
    }

}
