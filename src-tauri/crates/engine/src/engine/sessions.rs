//! The board's sessions: what the harnesses' records say (`build_sessions`), with all the engine
//! knows besides laid over each, a stage at a time (`laid_over`: each stage is a `with_*` here,
//! most of them calling a rule of board/overlays.rs), and what's worked out from the whole
//! settled last (`settled`). The order of the stages is the rule where two speak of one thing.

use super::*;

/// What terminal.rs knows a session waits on, over Jev's read of it (`with_insights`), which can
/// only guess from a command gone quiet: a command it asks you to allow (`overlay`, laid on as
/// the sessions are built too, for Jev to read them with it), a run you allowed that its agent
/// waits on (`overlay_running`), and a command you ran for it, whose output it's sent when it ends
/// (`overlay_yours`), which Jev reads as a turn that ended; and either of those runs stopped at a
/// question in Codealong's terminal (`overlay_input`), which waits for you to type there.
fn with_runs(mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
    for s in &mut sessions {
        crate::terminal::overlay(s);
        crate::agentmove::overlay(s);
        crate::letout::overlay(s);
        crate::wakeask::overlay(s);
        crate::terminal::overlay_running(s, now);
        crate::terminal::overlay_yours(s, now);
        crate::terminal::overlay_input(s, now, crate::terminals::asking);
    }
    sessions
}

/// Resolves a helper's starter `p` through schedule/bot succession and session moves: checks
/// succession on `p`, its moved head, and any intermediate legs along that move chain so a
/// post-retirement move of an earlier bot session (whose old key is what `Track::was` holds)
/// can't steal its helpers back from the bot's current session, even when `p` moved before
/// rotation (`pre -> old -> zombie`).
pub(crate) fn resolve_helper_parent(p: &str, moves: &origins::MoveIndex<'_>, runs: &crate::schedules::Runs, exists: impl Fn(&str) -> bool) -> String {
    let follow = |k: &str| if moves.is_empty() { k.to_string() } else { moves.follow(k, &exists) };
    let successor_of = |k: &str| {
        let succ = crate::schedules::successor(runs, k)?;
        let resolved = follow(&succ);
        exists(&resolved).then_some(resolved)
    };
    if let Some(resolved) = successor_of(p) {
        return resolved;
    }
    let moved = follow(p);
    if let Some(resolved) = successor_of(&moved) {
        return resolved;
    }
    if !moves.is_empty() {
        for leg in moves.aliases(&moved) {
            if let Some(resolved) = successor_of(leg) {
                return resolved;
            }
        }
    }
    moved
}

/// Each live session's terminal app (`Session::terminal`): the one its process runs under, asked
/// of the process table on every compose as `launch::terminal_kind` is meant to be. tmux, which
/// shows in its client's app, is none.
fn with_terminals(mut sessions: Vec<Session>) -> Vec<Session> {
    for s in sessions.iter_mut().filter(|s| s.live) {
        s.terminal = s.pid.and_then(launch::terminal_kind).filter(|t| t.profile().is_some()).map(|t| t.name().to_string());
    }
    sessions
}

impl Engine {
    /// Marks sessions owned by `[apps.session_target]` (session_target.rs) before suggestions,
    /// limits and `settled` run so they show the target app, open there and hide suggestions.
    fn with_host_app(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let hosted = crate::session_target::hosted_for(&self.cfg);
        if hosted.is_empty() {
            return sessions;
        }
        for s in &mut sessions {
            if let Some(info) = hosted.get(&s.key) {
                board::apply_host_app(s, info.app.clone(), info.live);
            }
        }
        sessions
    }

    /// Sessions with their emblems, of the kind `[emblems]` (and each boundary) has on.
    fn with_emblems(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        if self.cfg.boundaries.is_empty() || self.cfg.emblems.kind == config::EmblemKind::Off {
            let kind = self.cfg.emblems.kind;
            for s in &mut sessions {
                s.emblem = self.emblems.emblem_of(s, kind);
            }
            return sessions;
        }
        let kinds: HashMap<&str, config::EmblemKind> = self.cfg.accounts.iter().map(|a| (a.name.as_str(), crate::boundary::effective_emblem_kind(&self.cfg, &a.name))).collect();
        for s in &mut sessions {
            let kind = kinds.get(s.account.as_str()).copied().unwrap_or_else(|| crate::boundary::effective_emblem_kind(&self.cfg, &s.account));
            s.emblem = self.emblems.emblem_of(s, kind);
        }
        sessions
    }

    /// Sessions with the read of their moment applied (board::apply_insight): Jev's, and the
    /// landing their reply's status line says, when `[decisions] sessions` is on; an agent's tag of
    /// them over both, whether or not it is (tags.rs, `insights::merged`).
    /// Each session that asked for a start that's stuck in its terminal (`origins::Pending::stuck`)
    /// needs you for it once it isn't taking a turn (`starting::overlay`), as what its terminal
    /// shows was last read: its helper can't start until you answer that. The starts are as the
    /// last board left them (`link_origins`), as `with_origins` has them.
    fn with_starts(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let store = origins::current();
        if store.pending.is_empty() {
            return sessions;
        }
        let moves = store.move_index();
        let pending: Vec<origins::Pending> = if moves.is_empty() {
            store.waiting().cloned().collect()
        } else {
            let keys: HashSet<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
            store
                .waiting()
                .map(|p| {
                    if p.from.is_empty() {
                        p.clone()
                    } else {
                        origins::Pending { from: moves.follow(&p.from, |k| keys.contains(k)), ..p.clone() }
                    }
                })
                .collect()
        };
        let waits = crate::starting::waiting(&pending, &self.screens, |account| self.harness_word(account), &launch::terminal_name(&self.cfg.apps.terminal), now);
        for s in &mut sessions {
            crate::starting::overlay(s, waits.get(&s.key));
        }
        sessions
    }

    /// An account's harness by its word (Codex), or the account's name where config.toml has no
    /// such account.
    pub(super) fn harness_word(&self, account: &str) -> String {
        harness::all_accounts(&self.cfg).iter().find(|a| a.name == account).and_then(harness::of).map_or_else(|| account.to_string(), |h| h.harness().word().to_string())
    }

    /// Marks each orchestrator's session as its own (`Session::orchestrator`), from the schedules'
    /// runs, followed to where it moved (schedules/orchestrate.rs `sessions`), off where its bot's
    /// schedules are paused (the schedules with the bots, `bots::with_bots`).
    fn with_orchestrators(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let by = crate::schedules::orchestrate::sessions(&crate::bots::with_bots(self.schedules.clone(), &self.bots), &self.schedule_runs);
        if by.is_empty() {
            return sessions;
        }
        let origins = crate::origins::current();
        let moves = origins.move_index();
        let by: HashMap<String, crate::model::Orchestrator> = if moves.is_empty() {
            by
        } else {
            let keys: HashSet<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
            by.into_iter().map(|(k, o)| (moves.moved_to(&k, |m| keys.contains(m)).unwrap_or(k), o)).collect()
        };
        for s in &mut sessions {
            if let Some(o) = by.get(&s.key) {
                s.orchestrator = Some(o.clone());
            }
        }
        sessions
    }

    /// Each bot's open questions wait on you on its current session, even during a turn.
    /// An archived bot can still have a turn finishing in view (`with_bots`).
    fn with_bot_asks(&self, sessions: &mut [Session]) {
        if self.bot_asks.is_empty() {
            return;
        }
        for s in sessions {
            let Some(bot) = s.bot.as_ref().filter(|b| b.current) else { continue };
            let Some(asks) = self.bot_asks.get(&bot.id) else { continue };
            if self.bots.find(&bot.id).is_some_and(|b| b.archived_at.is_none()) {
                board::apply_bot_asks(s, asks);
            }
        }
    }

    /// Each bot's sessions marked its own (bots.rs `sessions`): the one it keeps going and those it
    /// had, followed to where they moved, each with the bot's face beside its title (its picture or
    /// its emoji, emblems.rs `Store::of_bot`), as their helpers have, whatever their own emblem
    /// would be.
    fn with_bots(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let by = crate::bots::sessions(&self.bots, &self.schedule_runs);
        // What each kept watch over for a bot, its bot here or deleted (`Session::watched`).
        let watched = crate::bots::watched_of(&self.schedule_runs);
        if by.is_empty() && watched.is_empty() && self.bots.bots.is_empty() {
            return sessions;
        }
        let origins = crate::origins::current();
        let moves = origins.move_index();
        let keys: HashSet<String> = sessions.iter().map(|s| s.key.clone()).collect();
        let moved = |k: String| if moves.is_empty() { k } else { moves.moved_to(&k, |m| keys.contains(m)).unwrap_or(k) };
        let by: HashMap<String, crate::model::SessionBot> = by.into_iter().map(|(k, b)| (moved(k), b)).collect();
        let watched: HashMap<String, Vec<Option<String>>> = watched.into_iter().map(|(k, w)| (moved(k), w)).collect();
        for s in &mut sessions {
            if let Some(w) = watched.get(&s.key) {
                s.watched = w.clone();
            }
        }
        let archived: HashSet<_> = self.bots.bots.iter().filter(|bot| bot.archived_at.is_some()).map(|bot| &bot.id).collect();
        let faces: HashMap<&str, crate::model::Emblem> = self.bots.bots.iter().filter_map(|b| Some((b.id.as_str(), self.emblems.of_bot(b)?))).collect();
        for s in &mut sessions {
            let parent = s.helper.as_ref().and_then(|h| h.parent.as_deref());
            let face = parent
                .and_then(crate::bots::id_of_stand_in)
                .and_then(|id| faces.get(id))
                .or_else(|| by.get(parent.unwrap_or(&s.key)).and_then(|b| faces.get(b.id.as_str())));
            // A helper given an emblem of its own by hand shows it (emblems.rs `Store::emblem_of`);
            // the bot's own sessions wear its face whatever they had.
            let own = parent.is_some() && self.emblems.given(&s.key).is_some();
            if let Some(face) = face.filter(|_| !own) {
                s.emblem = Some(face.clone());
            }
            if let Some(b) = by.get(&s.key) {
                // Leave an active turn (including a call waiting for approval) in view.
                // This overlay never changes the harness archive or the session's own flag on disk.
                if b.current && archived.contains(&b.id) && !crate::automate::in_turn(s) {
                    s.archived = true;
                }
                if b.asks_first {
                    s.accept_all = false;
                }
                s.bot = Some(b.clone());
            }
        }
        sessions
    }

    /// Whether `s` is a bot's whose last turn you didn't start, by the bot's log (`bot_silent`), or
    /// isn't known to be yours yet: from a turn's start until the log has it, its session is quiet
    /// (`voice::Job::Hush`). Its quiet alone doesn't say, since one that posted or asked something
    /// along the way isn't (`Voice`).
    fn bot_turn_unheard(&self, s: &Session) -> bool {
        s.bot.as_ref().is_some_and(|b| self.seen.is_quiet(&s.key) || self.bot_silent.get(&b.id).is_some_and(|n| n.contains(&b.n)))
    }

    fn with_insights(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let tags = tags::current();
        if !self.cfg.decisions.sessions && tags.sessions.is_empty() {
            return sessions;
        }
        for s in &mut sessions {
            let tag = tags.sessions.get(&s.key).filter(|t| tags::holds(s, t)).map(|t| &t.insight);
            // A turn too long ago for its read to stand keeps the time its reply put the work off
            // to, and nothing else of the read (`Store::put_off`).
            let put_off;
            let (jev, said) = if self.cfg.decisions.sessions {
                let asked = crate::insights::ask(s, now);
                put_off = match asked {
                    Some(_) => None,
                    None => self.insights.put_off(s, now).map(|until| SessionInsight { waits_until: Some(until), ..Default::default() }),
                };
                let jev = asked.and_then(|(_, signature)| self.insights.for_session(&s.key, &signature)).or(put_off.as_ref());
                (jev.map(|i| if self.bot_turn_unheard(s) { crate::insights::unheard(i) } else { i.clone() }), crate::insights::landing_said(s))
            } else {
                (None, None)
            };
            if let Some(i) = crate::insights::merged(jev.as_ref(), said, tag) {
                board::apply_insight(s, &i);
                board::settle_background_insight(s, &i, self.seen.seen_at(&s.key), now);
            }
        }
        sessions
    }

    /// The replies suggested for each session, while they still answer where it stands
    /// (suggestions.rs, `board::apply_suggestions`). After Jev's read of it, before a snooze or a
    /// mark of unread moves when its status began.
    fn with_suggestions(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let store = suggestions::current();
        if store.sessions.is_empty() {
            return sessions;
        }
        for s in &mut sessions {
            let suggested = store.sessions.get(&s.key);
            board::apply_suggestions(s, suggested);
        }
        sessions
    }

/// Where sessions came from by Codealong's own record (origins.rs): started by an agent's
    /// `codealong start`, or forked from Codealong where the harness doesn't say. What the
    /// harness recorded comes first. With it, what each helper helps (`board::helper_of`): the
    /// session that started it as one (origins.json), or the PR whose automatic review it is
    /// (reviews.json, or its first prompt: `autoreview::reviewers`), else the session whose
    /// scratch folder it runs in (`board::scratch_helpers`), unless you made it your own
    /// (`SeenState::own`); whether you're talking to it (`SeenState::talking`); the copy a
    /// session that moved goes on as (`Session::moved_to`); and the start that copy carries on
    /// (`origins::MoveIndex::carried_start`).
    fn with_origins(&self, sessions: Vec<Session>, seen: &crate::state::SeenIndex<'_>) -> Vec<Session> {
        let store = origins::current();
        self.apply_origins_with(sessions, &store, seen)
    }

    #[cfg(test)]
    fn apply_origins(&self, sessions: Vec<Session>, store: &origins::Store) -> Vec<Session> {
        self.apply_origins_with(sessions, store, &self.seen.index())
    }

    /// Resolves a local bot id to its current active session (following moves), or its stand-in key
    /// (`bot:<id>`) when it has no active session on the board. Returns `None` if the bot no longer
    /// exists.
    fn resolve_bot_parent(&self, bot_id: &str, self_key: &str, moves: &origins::MoveIndex, active_keys: &HashSet<String>) -> Option<String> {
        if !self.bots.bots.iter().any(|b| b.id == bot_id) {
            return None;
        }
        let parent = self
            .schedule_runs
            .of
            .get(bot_id)
            .and_then(|t| t.thread.as_deref())
            .map(|k| moves.follow(k, |m| active_keys.contains(m)))
            .filter(|k| active_keys.contains(k) && *k != self_key)
            .unwrap_or_else(|| crate::bots::stand_in_key(bot_id));
        Some(parent)
    }

    /// Explicit user bot attachment (`SeenState::bot_helpers`), resolved to the bot's live session
    /// when it has one, else its stand-in key (`bot:<id>`), leaving historical `origin` untouched.
    /// Returns `Some(None)` if the session was attached to a bot that has since been deleted so
    /// `apply_origins` releases it to the user instead of falling back to an earlier parent.
    fn attached_helper(&self, s: &Session, moves: &origins::MoveIndex, active_keys: &HashSet<String>, review: Option<&str>) -> Option<Option<crate::model::Helper>> {
        let bot_id = self.seen.bot_helper(&s.key)?;
        if s.headless || crate::bots::of_session(&self.bots, &self.schedule_runs, &s.key).is_some() {
            return Some(None);
        }
        let Some(parent) = self.resolve_bot_parent(bot_id, &s.key, moves, active_keys) else {
            return Some(None);
        };
        Some(Some(crate::model::Helper { parent: Some(parent), pr: review.map(String::from), report: true, yours: false }))
    }

    /// Resolves a stored helper parent (`origins.json`) for session `s`: stand-in bot parents
    /// (`bot:<id>`) follow the bot's current active session (or stay as `bot:<id>` while the bot
    /// has none), and session parents follow bot/schedule succession and moves.
    fn resolve_origin_parent(&self, s: &mut Session, p: &str, moves: &origins::MoveIndex, keys: &HashSet<String>, active_keys: &HashSet<String>) -> Option<String> {
        let p = crate::delegation::identify(s, p);
        if let Some(bot_id) = crate::bots::id_of_stand_in(p) {
            return self.resolve_bot_parent(bot_id, &s.key, moves, active_keys);
        }
        let resolved = resolve_helper_parent(p, moves, &self.schedule_runs, |k| keys.contains(k));
        (resolved != s.key).then_some(resolved)
    }

    fn origin_parent_known(&self, k: &str, keys: &HashSet<String>) -> bool {
        crate::peerfeed::split_remote(k).is_some()
            || keys.contains(k)
            || crate::bots::of_session(&self.bots, &self.schedule_runs, k).is_some()
            || crate::bots::id_of_stand_in(k).is_some_and(|id| self.bots.bots.iter().any(|b| b.id == id))
    }

    fn apply_origins_with(&self, mut sessions: Vec<Session>, store: &origins::Store, seen: &crate::state::SeenIndex<'_>) -> Vec<Session> {
        let reviewers = autoreview::reviewers(&self.reviews, &sessions);
        let keys: HashSet<String> = sessions.iter().map(|s| s.key.clone()).collect();
        let active_keys: HashSet<String> = sessions.iter().filter(|s| !s.archived).map(|s| s.key.clone()).collect();
        let moves = store.move_index();
        for s in sessions.iter_mut() {
            if s.origin.is_none() {
                s.origin = store.origin_of(&s.key);
            }
            if seen.is_own(&s.key) {
                s.helper = None;
                continue;
            }
            if let Some(attached) = self.attached_helper(s, &moves, &active_keys, reviewers.get(s.key.as_str()).copied()) {
                s.helper = attached;
                continue;
            }
            let parent = store.helper_of(&s.key).and_then(|(p, report)| self.resolve_origin_parent(s, p, &moves, &keys, &active_keys).map(|r| (r, report)));
            let from_store = board::helper_of(
                parent.as_ref().map(|(p, r)| (p.as_str(), *r)),
                |k| self.origin_parent_known(k, &keys),
                reviewers.get(s.key.as_str()).copied(),
            );
            if from_store.is_some() {
                s.helper = from_store;
            } else if let Some(h) = s.helper.as_mut() {
                // Keep a harness-recorded child helper (e.g. Aside `parent_id`) while its parent is on the board.
                if h.parent.as_deref().is_some_and(|p| p == s.key || !keys.contains(p)) {
                    h.parent = None;
                }
                if h.parent.is_none() && h.pr.is_none() {
                    s.helper = None;
                }
            }
        }
        // A copy a move made goes on with the start of the session it left (a move notes its copy
        // as a fork of that one): a session an agent started stays that agent's start once moved.
        // Not while it has no record of its own: its fork is how the Claude reader finds the one
        // it goes on from, in the account it left (claude/mod.rs `records_in`).
        if !moves.is_empty() {
            let carried: Vec<Option<SessionOrigin>> = {
                let came: HashMap<&str, &SessionOrigin> = sessions.iter().filter_map(|s| Some((s.key.as_str(), s.origin.as_ref()?))).collect();
                let origin = |k: &str| came.get(k).map(|o| (*o).clone()).or_else(|| store.origin_of(k));
                sessions.iter().map(|s| s.origin.as_ref().filter(|o| o.how == OriginHow::Fork && s.continues.is_none()).and_then(|_| moves.carried_start(&s.key, &origin))).collect()
            };
            for (s, start) in sessions.iter_mut().zip(carried) {
                if start.is_some() {
                    s.origin = start;
                }
                // And a start names the session that made it where that one went on, so a session
                // stays under its starter once that one moves too. A helper's start stays as it
                // was noted: what it's listed under is its parent, followed above.
                if s.helper.is_none() {
                    if let Some(o) = s.origin.as_mut().filter(|o| o.how == OriginHow::Started) {
                        let resolved = moves.follow(&o.key, |k| keys.contains(k));
                        if resolved != s.key {
                            o.key = resolved;
                        }
                    }
                }
            }
        }
        origins::Store::mark_moves_with(&moves, &keys, &mut sessions);
        // A session that moved on (`moved_to`) and is still archived in Codealong stays archived
        // even if trailing post-move writes (a denied approval, a closed terminal flushing, a late
        // error) bumped `last_activity` past `archived_at`. Explicit unarchiving removes it from
        // `seen.archived`, and a harness with its own archive keeps the say unless Codealong
        // archived it `only_here`.
        for s in sessions.iter_mut() {
            if !s.archived && s.moved_to.is_some() && self.seen.archived_moved(&s.key, harness::adapter(s.harness).has_own_archive()) {
                s.archived = true;
            }
        }
        board::scratch_helpers(&mut sessions, crate::harness::scratch_owner, |k| seen.is_own(k));
        if !self.seen.talking.is_empty() {
            for s in sessions.iter_mut() {
                // Only automatic PR reviews (no agent/bot parent yet; `nest_own` runs later) flip
                // to `Helper::yours` while you're talking to them. Helpers of a session or bot
                // stay their owner's when you reply to them until you explicitly Make it my own.
                if let Some(h) = s.helper.as_mut().filter(|h| h.pr.is_some() && h.parent.is_none()) {
                    h.yours = seen.is_talking(&s.key);
                }
            }
        }
        sessions
    }

    /// Recent peer-to-peer exchanges between non-helper sessions (chatter.rs), attached after
    /// `with_origins` so helper links are excluded.
    fn with_chatter(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let store = origins::current();
        let mut by_key = crate::chatter::peers_for(&sessions, &store, now);
        if by_key.is_empty() {
            return sessions;
        }
        for s in &mut sessions {
            if let Some(peers) = by_key.remove(&s.key) {
                s.peers = peers;
            }
        }
        sessions
    }

    /// Each headless run with the session that started it as its origin, where nothing else
    /// said where it came from: the nearest of its process's parents that's a running session's
    /// own, else the session its process's environment names (`board::run_started_by`). Looked
    /// up while it runs, a run's ancestry and environment stay the same, and it's kept once the
    /// run ends and has no process to look at, while it's on the board; one that's still listed
    /// once its process has ended is written down for when Codealong starts again
    /// (`keep_run_origins`).
    fn with_run_origins(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let mut known = self.run_origins.lock().unwrap_or_else(|e| e.into_inner());
        if !sessions.iter().any(|s| s.headless) {
            known.clear();
            return sessions;
        }
        let by_pid: HashMap<u32, &str> = sessions.iter().filter(|s| s.live && !s.headless).filter_map(|s| Some((s.pid?, s.key.as_str()))).collect();
        let by_id: HashMap<(Harness, &str), &str> = sessions.iter().filter(|s| !s.headless).map(|s| ((s.harness, s.id.as_str()), s.key.as_str())).collect();
        let under = |pid: u32| procs::environment(pid).map(|env| harness::started_under(&env)).unwrap_or_default();
        let found: Vec<(String, String)> = sessions
            .iter()
            .filter(|s| s.headless && s.live && s.origin.is_none() && !known.contains_key(&s.key))
            .filter_map(|s| Some((s.key.clone(), board::run_started_by(s.pid?, procs::parent_pid, under, &by_pid, &by_id)?.to_string())))
            .collect();
        known.extend(found);
        let on_board: HashSet<&str> = sessions.iter().filter(|s| s.headless).map(|s| s.key.as_str()).collect();
        known.retain(|k, _| on_board.contains(k.as_str()));
        for s in sessions.iter_mut().filter(|s| s.headless && s.origin.is_none()) {
            s.origin = known.get(&s.key).map(|from| SessionOrigin { key: from.clone(), how: OriginHow::Started });
        }
        sessions
    }

    /// The pages on the web each session made or showed you, for its header.
    fn with_artifacts(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        for s in &mut sessions {
            if let Some(made) = self.artifacts.get(&s.key) {
                s.artifacts = made.clone();
            }
        }
        sessions
    }

    /// The Chrome tabs each session drove, to bring back from its menu and header chips: through
    /// Claude in Chrome, then through Chrome DevTools MCP.
    fn with_chrome(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        if self.chrome_use.is_empty() && self.browser_pages.is_empty() {
            return sessions;
        }
        for s in &mut sessions {
            if let Some(u) = self.chrome_use.get(&s.key) {
                let fallback_dir = self
                    .cfg
                    .accounts
                    .iter()
                    .find(|a| a.name == s.account)
                    .and_then(|a| a.chrome_profile.as_deref())
                    .and_then(|w| chrome::find(&self.chrome_profiles, w))
                    .filter(|p| p.browser == chrome::Browser::Chrome)
                    .map(|p| p.dir.as_str());
                let allow_playwright = !self.mcp.get(&s.account).is_some_and(|m| m.playwright_non_chrome);
                s.chrome = u.for_board_with(&self.chrome_profiles, fallback_dir, allow_playwright);
                s.browser_tabs = u.browser_tabs_with(&self.chrome_profiles, fallback_dir, allow_playwright);
            }
            // What `codealong browser mcp` saw the session drive takes the place of the pages its
            // transcript lists (every tab of the profile, the user's own among them); Claude in
            // Chrome's tabs, known by their ids, stay.
            if let Some(kept) = self.browser_pages.get(&s.key) {
                s.browser_tabs.retain(|t| t.tab_id.is_some());
                s.browser_tabs.extend(kept.browser_tabs());
            }
        }
        sessions
    }

    /// Sessions a usage limit stopped, each with the account it could move to and go on
    /// (`start::limit_moves`), and whether Codealong tells it to carry on once the limit lifts
    /// (reconnect.rs): when config.toml says to, it's still open where it stopped and not archived
    /// (`reconnect::open_where_it_stopped`), its harness said when it lifts, and the lift isn't
    /// older than `reconnect::MAX_AGE_MS` past `reconnect::LIFTED_GRACE_MS`.
    fn with_limits(&self, mut sessions: Vec<Session>, usage: &[Usage], now: i64) -> Vec<Session> {
        if sessions.iter().any(|s| s.limit.is_some()) {
            // Out of a boundary group only where the sign-in it would go to qualifies too.
            let cfg = &self.cfg;
            let qualifies = |name: &str| cfg.accounts.iter().find(|a| a.name == name).is_some_and(|a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies());
            let home = crate::util::home();
            // A bot's session goes on only within its bot's group (bots/switch.rs), Auto's for the
            // project the board last listed it under.
            let projects: HashMap<String, Option<String>> = self.published.read().map(|p| p.board.bots.iter().map(|i| (i.bot.id.clone(), i.project.clone())).collect()).unwrap_or_default();
            let project_of = |id: &str| projects.get(id).cloned().flatten();
            crate::start::limit_moves(&mut sessions, &cfg.accounts, cfg.routing.buffer, usage, |a| crate::start::places_of(a, &home).is_ok(), |from, to, bot| crate::boundary::may_send(cfg, from, to, qualifies(to)) && crate::bots::switch::keeps_to_group(cfg, &self.bots.bots, project_of, bot, to), now);
        }
        let on = self.cfg.limits.continue_when_lifted;
        for s in &mut sessions {
            let open = !s.archived && crate::reconnect::open_where_it_stopped(s) && !self.cfg.sessions.blocks(s);
            if let Some(limit) = s.limit.as_mut() {
                let recent = limit.resets_at.is_some_and(|r| now - (r + crate::reconnect::LIFTED_GRACE_MS) <= crate::reconnect::MAX_AGE_MS);
                limit.continues = on && open && recent;
            }
        }
        sessions
    }

    /// Sessions a lost connection stopped, each saying whether Codealong tells it to carry on
    /// once its API can be reached (reconnect.rs): when config.toml says to, it's still open
    /// where it stopped (`reconnect::open_where_it_stopped`), the loss is recent enough to
    /// (`reconnect::MAX_AGE_MS`), and its harness says where its API is. One Codealong runs isn't
    /// running once its adapter retires idle, which the turn's ending lets it do
    /// (acp/handover.rs `retire_if_stale`), nor a background job once its service does
    /// (`Session::retired`).
    fn with_connections(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let on = self.cfg.sessions.continue_after_network_error;
        for s in &mut sessions {
            let open = crate::reconnect::open_where_it_stopped(s) && !self.cfg.sessions.blocks(s);
            if let Some(lost) = s.connection_lost.as_mut() {
                lost.continues = on && open && now - lost.at <= crate::reconnect::MAX_AGE_MS && harness::adapter(s.harness).api_address().is_some();
            }
        }
        sessions
    }

    /// Sessions whose account's sign-in was turned down, each saying whether Codealong tells it to
    /// carry on once the account reads signed in again (reconnect.rs): when config.toml says to,
    /// it's still open where it stopped (a process that takes up the new sign-in by itself, or one
    /// a message starts again), the refusal is recent enough to (`reconnect::MAX_AGE_MS`), and the account is on, its usage
    /// read. One at work again (Codealong's own, whose turn shows before its transcript has the
    /// prompt) is past it; one that only waits on what its turn left running isn't. Each says too
    /// whether its account has been read since and is signed out itself (`SignedOut::read_out`),
    /// which a bot's session moves on (bots/switch.rs).
    fn with_sign_ins(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let on = self.cfg.sessions.continue_after_sign_in;
        for s in &mut sessions {
            if s.signed_out.is_some() && s.status == Status::Working && (!s.waits_in_background() || crate::acp::taking_turn(s)) {
                s.signed_out = None;
            }
            let open = crate::reconnect::open_where_it_stopped(s) && !self.cfg.sessions.blocks(s);
            let read = self.cfg.accounts.iter().any(|a| a.name == s.account && !a.disabled);
            if let Some(out) = s.signed_out.as_mut() {
                out.continues = on && open && read && now - out.at <= crate::reconnect::MAX_AGE_MS;
                out.read_out = self.signed_out_reads.get(&s.account).copied().filter(|began| read && *began > out.at);
            }
        }
        sessions
    }

    /// Sessions with quiet, helpers', automatic reviews' and headless runs' rules, their agents'
    /// marks of seen, what their side conversations answered, whether they're set aside for them,
    /// their marks of unread, their snoozes, what has them go first and their labels applied
    /// (board::apply_quiet, board::apply_helper, board::apply_round_to_come,
    /// board::apply_headless, board::apply_agent_seen,
    /// board::apply_side_answer, board::apply_aside, board::apply_unread, board::apply_snooze,
    /// board::apply_raise, board::apply_labels, where it moves once free, and last, over them all,
    /// board::share_ahead). A snooze's time coming changes nothing on disk: the 30-second
    /// heartbeat's publish brings it back.
    #[cfg(test)]
    pub(super) fn with_snoozes(&self, sessions: Vec<Session>, sides: &std::collections::BTreeMap<String, Vec<crate::side::Glance>>, listenings: &std::collections::BTreeMap<String, crate::listen::Glance>, now: i64) -> Vec<Session> {
        self.with_snoozes_with(sessions, sides, listenings, now, &self.seen.index())
    }

    fn with_snoozes_with(&self, mut sessions: Vec<Session>, sides: &std::collections::BTreeMap<String, Vec<crate::side::Glance>>, listenings: &std::collections::BTreeMap<String, crate::listen::Glance>, now: i64, seen: &crate::state::SeenIndex<'_>) -> Vec<Session> {
        let unattended = sessions.iter().any(|s| s.helper.is_some() || s.headless) || !listenings.is_empty();
        // How much you hear of a bot is kept with the bot, not with what you've done to its sessions.
        let bots_heard = sessions.iter().any(|s| s.bot.as_ref().is_some_and(|b| b.current && b.heard != crate::bots::Heard::Normal));
        if self.seen.snoozed.is_empty() && self.seen.unread.is_empty() && self.seen.quiet.is_empty() && self.seen.raised.is_empty() && self.seen.agent_seen.is_empty() && self.seen.labels.is_empty() && self.seen.moving.is_empty() && self.seen.done_after.is_empty() && self.seen.done_after_kept.is_empty() && sides.is_empty() && !unattended && !bots_heard {
            return sessions;
        }
        // The commits of the PRs whose next round here is of newer commits than their last
        // round's, as the board last published says (`AutoReview::behind`, worked out with the
        // PRs and their settings). A round makes way by that board, so it says so by then; a
        // one-shot snapshot publishes none, and shows such a review waiting on you.
        let behind: HashMap<String, String> = self.published.read().map(|p| p.board.prs.iter().filter(|p| p.auto_review.as_ref().is_some_and(|a| a.behind && a.machine.is_none())).filter_map(|p| Some((crate::prlinks::pr_key(&p.key), p.head_oid.clone()?))).collect()).unwrap_or_default();
        let to_come = autoreview::to_come(&self.reviews, |pr| behind.get(pr).cloned());
        for s in &mut sessions {
            let seen_at = self.seen.seen_at(&s.key);
            let session_sides: &[crate::side::Glance] = sides.get(&s.key).map_or(&[], Vec::as_slice);
            // Quiet and a helper's or headless run's rule first, so that what you do to it
            // yourself after (a side conversation you asked, a mark of unread, a snooze that
            // ends) still brings it back.
            // How much you hear of a bot is the bot's; a turn of its that says nothing to you is
            // quiet even so (bots/voice.rs).
            let bots = s.bot.is_some().then(|| board::bots_raises(s, seen.raises_of(&s.key)));
            let raises: Vec<&crate::state::Raise> = bots.as_ref().map_or_else(|| seen.raises_of(&s.key).to_vec(), |r| r.iter().collect());
            let quiet = match &s.bot {
                Some(b) => seen.is_quiet(&s.key) || (b.current && b.heard == crate::bots::Heard::Quiet),
                // A schedule quiets the session it keeps going again as it runs, Loud or not.
                None => seen.is_quiet(&s.key) && board::made_loud(s, &raises).is_none(),
            };
            board::apply_quiet(s, quiet);
            board::apply_helper(s);
            board::apply_round_to_come(s, to_come.contains(s.key.as_str()));
            board::apply_headless(s);
            board::apply_listening(s, listenings.get(&s.key).map(|l| l.role));
            board::apply_agent_seen(s, seen.agent_seen_of(&s.key));
            board::apply_side_answer(s, session_sides, seen_at);
            board::apply_aside(s, seen.aside_of(&s.key), session_sides);
            // A mark of unread next: a snooze keeps a session marked unread off the bar too.
            board::apply_unread(s, seen.unread_of(&s.key), seen_at);
            if let Some(b) = s.bot.as_ref().filter(|b| b.current) {
                let bot_key = crate::bots::stand_in_key(&b.id);
                let snooze = seen.snooze_of(&bot_key).or_else(|| seen.snooze_of(&s.key));
                let bot_seen = seen_at.max(self.seen.seen_at(&bot_key));
                board::apply_bot_snooze(s, snooze, bot_seen, self.bot_wrote.get(&b.id).map(|w| w.at), now);
            } else {
                board::apply_snooze(s, seen.snooze_of(&s.key), seen_at, now);
            }
            board::apply_raise(s, &raises);
            board::settle_agent_seen(s);
            board::apply_labels(s, seen.labels_of(&s.key), &self.todos.labels);
            // Where it moves once it's free, which placemove.rs makes.
            s.moving_to = self.seen.moving_of(&s.key).map(|m| m.place);
            // Armed to be marked done once this turn finishes without follow-up (agentdone.rs).
            s.done_after = self.seen.done_after_of(&s.key).filter(|_| !s.archived || s.live).map(crate::state::DoneAfterEntry::wire);
            s.done_after_kept = self
                .seen
                .done_after_kept_of(&s.key)
                .filter(|k| !s.archived && matches!(s.status, Status::Needs | Status::Error | Status::Unread) && s.last_prompt_at <= k.at && seen_at < k.at)
                .cloned();
        }
        board::share_ahead(&mut sessions);
        sessions
    }

    /// What Mark as done keeps of each session archived by it (`board::apply_done`): when it was
    /// marked done, its days, and whether the worktree made for it waits to go. Only its archive
    /// says it was marked done: a worktree the sweep still has from an earlier Mark as done (taken
    /// back, then archived) doesn't make it Done.
    fn with_done_with(&self, mut sessions: Vec<Session>, seen: &crate::state::SeenIndex<'_>) -> Vec<Session> {
        let wait_ms = crate::worktree_sweep::wait_ms(&self.cfg);
        for s in &mut sessions {
            // A retired bot can finish writing its last reply after Mark as done. That advances
            // last_activity past the archive, but only a new input or an explicit reopen should
            // bring it back. Keep active work and questions visible.
            if !s.archived && s.bot.as_ref().is_some_and(|b| !b.current)
                && !crate::automate::in_turn(s) && !s.waits_on_its_user()
                && seen.done_at(&s.key).is_some_and(|at| !board::agent_seen_spent(s, at))
                && self.seen.archived_moved(&s.key, harness::adapter(s.harness).has_own_archive())
            {
                s.archived = true;
            }
            if !s.archived {
                continue;
            }
            board::apply_done(s, seen.done_at(&s.key), wait_ms, self.done_waiting.get(&s.key).map(Option::as_deref));
            if let Some(done) = s.done.as_mut() {
                done.by_starter = seen.done_by_starter(&s.key);
            }
        }
        sessions
    }

    /// A session to move once it's free, or to stay where it runs (`Msg::MoveWhenFree`,
    /// placemove.rs): kept, and shown at once; the reply is the time of the board that shows it.
    pub(super) fn on_move_when_free(&mut self, key: &str, place: Option<crate::start::Place>, reply: std::sync::mpsc::Sender<i64>) {
        if self.seen.move_when_free(key, place, now_ms()) {
            self.save_state();
            self.publish_for("moving");
        }
        let _ = reply.send(self.published_at());
    }

    /// Arms or disarms marking `key` done once its current turn finishes without follow-up
    /// (`Msg::SetDoneAfter`, agentdone.rs): persisted and shown at once.
    pub(super) fn on_set_done_after(&mut self, key: &str, entry: Option<crate::state::DoneAfterEntry>, reply: Option<std::sync::mpsc::Sender<i64>>) {
        if self.seen.set_done_after(key, entry) {
            self.save_state();
            self.sync_published_done_after();
            self.publish_for("done after");
        }
        if let Some(reply) = reply {
            let _ = reply.send(self.published_at());
        }
    }

    /// Disarms `done_after` on `key` and records why it stayed open for follow-up, or clears that
    /// note (`Msg::SetDoneAfterKept`).
    pub(super) fn on_set_done_after_kept(&mut self, key: &str, kept: Option<crate::model::DoneAfterKept>) {
        if self.seen.set_done_after_kept(key, kept) {
            self.save_state();
            self.sync_published_done_after();
            self.publish_for("done after kept");
        }
    }

    /// Sessions just archived by Mark as done (`Msg::MarkDone`): noted so with their archive, and
    /// shown at once; the reply is the time of the board that does.
    pub(super) fn on_mark_done(&mut self, keys: &[String], by_starter: bool, reply: std::sync::mpsc::Sender<i64>) {
        if self.seen.mark_done(keys, by_starter) {
            self.save_state();
        }
        self.publish_for("done");
        let _ = reply.send(self.published_at());
    }

    /// A session of harness `h` deleted for good (`Msg::Deleted`): its reader reads its archive
    /// again, as it does when one is archived, and drops what's gone from it.
    pub(super) fn on_deleted(&mut self, h: Harness) {
        let look = Self::look(&self.seen, &self.processes, &self.scheduled_targets);
        let accounts = harness::accounts_of(&self.cfg, h);
        for r in self.readers.iter_mut().filter(|r| r.harness() == h) {
            r.archives_changed(&accounts, &look);
        }
        self.publish_for("deleted");
    }

    /// What the sweep says waits of done sessions' worktrees (`Msg::DoneWaiting`).
    pub(super) fn on_done_waiting(&mut self, waiting: crate::worktree_sweep::Waiting) {
        if waiting != self.done_waiting {
            self.done_waiting = waiting;
            self.mark_dirty("done worktrees");
        }
    }

    #[cfg(test)]
    pub(super) fn build_sessions(&self, now: i64) -> Vec<Session> {
        self.build_sessions_with_wakes(now, &mut crate::acp::OverlayWakes::default())
    }

    pub(super) fn build_sessions_with_wakes(&self, now: i64, wakes: &mut crate::acp::OverlayWakes) -> Vec<Session> {
        let look = harness::Look { now, ..Self::look(&self.seen, &self.processes, &self.scheduled_targets) };
        let mut out = Vec::new();
        // In config.toml's order of accounts, plus managed integrations, each read by its reader.
        for a in &harness::all_accounts(&self.cfg) {
            let Some(h) = harness::of(a).map(|x| x.harness()) else { continue };
            if let Some(r) = self.readers.iter().find(|r| r.harness() == h) {
                perf::doing(h.config());
                out.extend(r.sessions(a, &look));
            }
        }
        // Bots set to ask before changing anything (`asks_first`): computed once from the
        // engine's in-memory tables so `acp::overlay_at_defer_wake` never hits disk under lock.
        let asks_first: HashSet<&str> = self
            .bots
            .bots
            .iter()
            .filter(|b| b.asks_first)
            .filter_map(|b| self.schedule_runs.of.get(&b.id)?.thread.as_deref())
            .collect();
        // What only the process knows: about the sessions Codealong runs, the modes it pressed
        // sessions in terminals to (cycle.rs), the permission requests Claude Code's hook holds
        // here, and the commands agents ask to run in your terminal (terminal.rs).
        for s in &mut out {
            perf::doing("sessions Codealong runs");
            crate::acp::overlay_at_defer_wake(s, self.seen.seen_at(&s.key), now, asks_first.contains(s.key.as_str()), wakes);
            perf::doing("modes");
            crate::cycle::overlay(s);
            perf::doing("held approvals");
            harness::adapter(s.harness).overlay_held(s);
            perf::doing("commands to run");
            crate::terminal::overlay(s);
            perf::doing("moves asked for");
            crate::agentmove::overlay(s);
            perf::doing("boundaries");
            crate::letout::overlay(s);
            perf::doing("wakes asked for");
            crate::wakeask::overlay(s);
            perf::doing("held messages");
            crate::outbox::overlay(s);
            // Another session's message it holds says whose it is, and Codealong's own what its
            // card says, as the conversation will.
            s.queued.iter_mut().for_each(|m| {
                crate::send::mark_queued(m);
                crate::glance::mark_held(m);
            });
        }
        perf::doing("schedules' commands to allow");
        crate::schedules::asks::overlay(&mut out, &self.schedules, &self.schedule_runs);
        out
    }

    /// Live processes of zero-turn sessions kept off the board (`(cwd, pid)`), for worktree
    /// cleanup occupancy and lock checks.
    pub(super) fn live_unlisted(&self, now: i64) -> Vec<(String, Option<u32>)> {
        let look = harness::Look { now, ..Self::look(&self.seen, &self.processes, &self.scheduled_targets) };
        let mut out = Vec::new();
        for a in &harness::all_accounts(&self.cfg) {
            let Some(h) = harness::of(a).map(|x| x.harness()) else { continue };
            if let Some(r) = self.readers.iter().find(|r| r.harness() == h) {
                out.extend(r.live_unlisted(a, &look));
            }
        }
        out
    }

    /// The board's sessions: what the harnesses' records say (`build_sessions`), with all the
    /// engine knows besides laid over it (`laid_over`).
    pub(super) fn sessions_with_wakes(&self, now: i64, usage: &[Usage], sides: &std::collections::BTreeMap<String, Vec<crate::side::Glance>>, listenings: &std::collections::BTreeMap<String, crate::listen::Glance>, wakes: &mut crate::acp::OverlayWakes) -> Vec<Session> {
        self.laid_over(self.build_sessions_with_wakes(now, wakes), now, usage, sides, listenings)
    }

    /// `built` with what the engine knows of each session laid over what its records say, a
    /// stage at a time in this order, and what's worked out from the whole settled last
    /// (`settled`). The order is the rule where two stages speak of one thing: a later one has
    /// the last word. So what Jev reads of a session comes before what terminal.rs knows it
    /// waits on, which Jev can only guess at; your own marks (seen, unread, snoozed, raised)
    /// come after both, over whatever a turn is doing; and a usage limit, a lost connection and a
    /// sign-in turned down are read off where all of that left the session.
    fn laid_over(&self, built: Vec<Session>, now: i64, usage: &[Usage], sides: &std::collections::BTreeMap<String, Vec<crate::side::Glance>>, listenings: &std::collections::BTreeMap<String, crate::listen::Glance>) -> Vec<Session> {
        perf::doing("where sessions run");
        let seen = self.seen.index();
        let sessions = with_terminals(built);
        let sessions = self.with_host_app(sessions);
        perf::doing("where sessions came from");
        let mut sessions = self.with_origins(sessions, &seen);
        crate::worktree::attach_own(&mut sessions);
        perf::doing("helpers");
        let ps = self.processes.as_deref().map_or(&[][..], |l| l.lines.as_slice());
        let all_accounts = harness::all_accounts(&self.cfg);
        for a in harness::all() {
            a.link_children(&mut sessions, &all_accounts, ps, &self.aside_links, &self.seen, &self.helper_origins);
        }
        perf::doing("messages between sessions");
        let sessions = self.with_chatter(sessions, now);
        perf::doing("what started headless runs");
        let sessions = self.with_run_origins(sessions);
        // Once where every session came from is known: a group is whom its sessions started.
        let sessions = crate::incognito::mark(sessions, &origins::current());
        perf::doing("Chrome, artifacts and emblems");
        let sessions = self.with_chrome(sessions);
        let sessions = self.with_artifacts(sessions);
        let sessions = self.with_emblems(sessions);
        // An orchestrator's session is known as one before Jev reads it, and quieted after
        // (board.rs `quiet_orchestrator`), so its lane and the board go by what it waits on.
        let sessions = self.with_orchestrators(sessions);
        perf::doing("bots' sessions");
        let sessions = self.with_bots(sessions);
        perf::doing("decision models' reads");
        let mut sessions = self.with_insights(sessions, now);
        sessions.iter_mut().for_each(board::quiet_orchestrator);
        // A bot's open question to you, after an orchestrator's quieting, which would take it back.
        self.with_bot_asks(&mut sessions);
        perf::doing("runs and starts");
        let mut sessions = with_runs(sessions, now);
        crate::schedules::asks::overlay(&mut sessions, &self.schedules, &self.schedule_runs);
        let sessions = self.with_starts(sessions, now);
        // A turn gone quiet for hours, once everything that explains a long wait has had its say.
        let sessions = self.with_stalled_turns(sessions, now);
        perf::doing("your marks");
        let sessions = self.with_suggestions(sessions);
        let sessions = self.with_snoozes_with(sessions, sides, listenings, now, &seen);
        let sessions = self.with_done_with(sessions, &seen);
        perf::doing("usage limits");
        let sessions = self.with_limits(sessions, usage, now);
        perf::doing("connections and sign-ins");
        let sessions = self.with_connections(sessions, now);
        let sessions = self.with_sign_ins(sessions, now);
        perf::doing("helpers");
        let sessions = self.with_waiting_helpers(sessions, now);
        perf::doing("what sessions can be asked");
        let sessions = self.settled(sessions);
        perf::doing("decision models' reads");
        self.with_read_waits(sessions, now)
    }

    /// Marks each session that has active reporting helpers (`codealong start --helper --report`)
    /// or pending reporting starts (`board::apply_waiting_helpers`), once every helper's own
    /// status has been overlaid.
    fn with_waiting_helpers(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let store = origins::current();
        let mut pending: Vec<(String, bool, i64)> = if store.pending.is_empty() {
            Vec::new()
        } else {
            let moves = store.move_index();
            let keys: HashSet<&str> = sessions.iter().map(|s| s.key.as_str()).collect();
            store
                .waiting()
                .filter(|p| p.helper && p.report && !p.from.is_empty() && p.active(now))
                .map(|p| {
                    let parent = resolve_helper_parent(&p.from, &moves, &self.schedule_runs, |k| keys.contains(k));
                    (parent, p.stuck(now), p.at)
                })
                .collect()
        };
        // Remote starts carry a stable bot id. Resolve it here on each board so a new
        // session inherits active work even if the worker's feed hasn't changed.
        for (owner, waiting, since) in &self.linked_helpers {
            let key = match owner.strip_prefix("bot:") {
                Some(id) => self.schedule_runs.of.get(id).and_then(|t| t.thread.clone()),
                None => Some(store.follow_move(owner, |key| sessions.iter().any(|s| s.key == key))),
            };
            if let Some(parent) = key { pending.push((parent, *waiting, *since)); }
        }
        board::apply_waiting_helpers(&mut sessions, &pending);
        sessions
    }

    /// Turns gone quiet for hours (`board::apply_stalled_turn`). The time a session waited on you
    /// isn't quiet of its own, and nothing it records need say you answered: a turn goes on as the
    /// one it was, since its start, its record still until the call you allowed is done. So one
    /// that asked overnight read as stuck the moment it was allowed, its build only starting. Kept
    /// here rather than by whoever sends the answer, as it may be given in the session's own window
    /// as well.
    fn with_stalled_turns(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        let mut waited = self.waited_on_you.lock().unwrap_or_else(|e| e.into_inner());
        waited.retain(|_, at| now - *at < board::TURN_STALL_MS);
        for s in &mut sessions {
            if s.status == Status::Needs && s.stalled_since.is_none() {
                waited.insert(s.key.clone(), now);
            }
            s.alive_at = s.alive_at.max(waited.get(&s.key).copied());
            board::apply_stalled_turn(s, now);
        }
        sessions
    }

    /// A turn that just ended, waiting for Jev's read of its reply (`insights::ReadHolds`,
    /// `board::apply_read_wait`) or armed with `done_after` while auto-done evaluates and closes
    /// it (`agentdone::holds_while_finishing`): listed with what's working, its status its own.
    /// Last, once the rest has said whether it's still Your turn.
    fn with_read_waits(&self, mut sessions: Vec<Session>, now: i64) -> Vec<Session> {
        if self.read_holds.is_empty() && self.seen.done_after.is_empty() {
            return sessions;
        }
        let at = Instant::now();
        for s in &mut sessions {
            if !self.read_holds.is_empty() {
                let moment = crate::insights::ask(s, now).map(|(_, signature)| signature);
                if let Some(asked) = self.read_holds.holds(&s.key, moment.as_deref(), at) {
                    board::apply_read_wait(s, asked);
                    continue;
                }
            }
            if let Some(entry) = self.seen.done_after_of(&s.key) {
                if let Some(ended) = crate::agentdone::holds_while_finishing(s, entry, now) {
                    board::apply_read_wait(s, ended);
                }
            }
        }
        sessions
    }

    /// What's worked out from a session as a whole, once nothing more is laid over it: why it
    /// needs you (`Session::settle_need`), whether the turn it's taking can be stopped or take a
    /// message now (harness.rs `stoppable`, `steerable`), and whether its primary open target is
    /// disabled (`harness::no_open`). Settled any earlier, these spoke of the session a later stage
    /// went on to change: one Jev read as working on a command gone quiet, not stuck, showed as
    /// working and took no message.
    fn settled(&self, mut sessions: Vec<Session>) -> Vec<Session> {
        let all = harness::all_accounts(&self.cfg);
        for s in &mut sessions {
            s.settle_need();
            let account = all.iter().find(|a| a.name == s.account);
            s.stoppable = crate::harness::stoppable(s, account);
            s.steerable = crate::harness::steerable(s, account);
            s.no_open = crate::harness::no_open(s);
        }
        sessions
    }
}

#[cfg(test)]
mod tests {
    /// `settled` stamps `no_open` from each harness's primary target: true for a live non-terminal
    /// Antigravity CLI session (external ACP), false for a live OpenCode background-service session
    /// whose `|resume` target remains enabled.
    #[test]
    fn settled_stamps_no_open_from_harness_targets() {
        use super::*;
        use crate::model::{Harness, Status, Surface};
        let (tx, _rx) = channel();
        let e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut agy = Session::new(Harness::Antigravity, "antigravity", "ext-1");
        (agy.surface, agy.status, agy.live, agy.pid) = (Surface::Cli, Status::Needs, true, None);
        agy.open_target = format!("s|{}|resume", agy.key);
        let mut oc = Session::new(Harness::Opencode, "opencode", "ses_1");
        (oc.surface, oc.status, oc.live, oc.pid) = (Surface::Cli, Status::Needs, true, None);
        oc.open_target = format!("s|{}|resume", oc.key);
        let out = e.settled(vec![agy, oc]);
        assert!(out[0].no_open);
        assert!(!out[1].no_open);
    }

    /// The pages a session's `codealong browser mcp` sent are on its card, after the tabs it
    /// drove through Claude in Chrome, and on no other session's. They take the place of the
    /// pages its transcript lists, which are every tab of the profile.
    #[test]
    fn a_session_shows_the_pages_it_drove_through_devtools() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let page = |url: &str| crate::devtools::Page { id: Some(2), url: url.into(), title: "App".into(), open: true, at: now_ms() };
        let codex = crate::fixtures::session("a");
        let tab = |url: &str| chrometabs::Tab { id: None, title: String::new(), url: url.into(), playwright: false };
        let mut listed = chrometabs::Use::default();
        (listed.tabs, listed.at) = (vec![tab("https://mail.example.com/"), tab("http://localhost:5173/")], now_ms());
        e.chrome_use.insert(codex.key.clone(), listed);
        e.take_browser_pages(&codex.key, "1-1", vec![page("http://localhost:5173/")]);
        let claude = crate::fixtures::session("b");
        let used = "Tab Context:\n- Executed on tabId: 7\n- Available tabs:\n  • tabId 7: \"Docs\" (\"https://docs.example.com/\")";
        let mut u = chrometabs::Use::default();
        let id = "toolu_1";
        chrometabs::fold_line_for(&mut u, crate::model::Harness::Claude, "", &serde_json::json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":id,"name":"mcp__claude-in-chrome__navigate","input":{}}]}}).to_string());
        chrometabs::fold_line_for(&mut u, crate::model::Harness::Claude, "", &serde_json::json!({"type":"user","timestamp":"2026-09-30T17:00:00.000Z","message":{"content":[{"type":"tool_result","tool_use_id":id,"content":[{"type":"text","text":used}]}]}}).to_string());
        e.chrome_use.insert(claude.key.clone(), u);
        e.take_browser_pages(&claude.key, "2-2", vec![page("https://admin.example.com/")]);
        let shown = e.with_chrome(vec![codex, claude, crate::fixtures::session("c")]);
        let urls = |s: &Session| s.browser_tabs.iter().map(|t| t.url.clone()).collect::<Vec<_>>();
        assert_eq!(urls(&shown[0]), ["http://localhost:5173/"]);
        assert_eq!(urls(&shown[1]), ["https://docs.example.com/", "https://admin.example.com/"]);
        assert!(shown[2].browser_tabs.is_empty());

        // An account whose cached background MCP reading reports Playwright targeting a
        // non-Chrome browser (e.g. Firefox) suppresses Playwright Chrome chips without engine-thread I/O.
        let mut pw_sess = crate::fixtures::session("d");
        pw_sess.account = "firefox-acct".into();
        let mut pw_use = chrometabs::Use::default();
        pw_use.tabs = vec![chrometabs::Tab { id: None, title: "Local".into(), url: "http://localhost:3000/".into(), playwright: true }];
        pw_use.at = now_ms();
        e.chrome_use.insert(pw_sess.key.clone(), pw_use);
        let mut mcp_reading = crate::mcp::Mcp { account: "firefox-acct".into(), servers: Vec::new(), note: None, as_of: Some(now_ms()), stale: None, playwright_non_chrome: true };
        assert!(e.mcp.take(mcp_reading.clone()));
        let suppressed = e.with_chrome(vec![pw_sess.clone()]);
        assert!(suppressed[0].browser_tabs.is_empty() && suppressed[0].chrome.is_none());
        mcp_reading.playwright_non_chrome = false;
        assert!(e.mcp.take(mcp_reading));
        let allowed = e.with_chrome(vec![pw_sess]);
        assert_eq!(urls(&allowed[0]), ["http://localhost:3000/"]);
    }

    /// A session its sign-in stopped is carried on only where reconnect.rs will: with the setting
    /// on, open where it stopped, on an account that's on (its usage read), in the day after; and
    /// one at work again is past it.
    #[test]
    fn a_sign_in_is_carried_on_only_where_codealong_will() {
        use super::*;
        use crate::model::{SignedOut, Status};
        const NOW: i64 = 1_800_000_000_000;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let account = |disabled: bool| config::AccountCfg { name: "claude".into(), harness: "claude".into(), home: "~/.claude".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled, chrome_profile: None, effort: None };
        e.cfg.accounts = vec![account(false)];
        let out = |at: i64| crate::model::Session { status: Status::Unread, signed_out: Some(SignedOut { at, said: "OAuth token revoked · Please run /login".into(), continues: false, ..Default::default() }), ..crate::fixtures::session("a") };
        let continues = |e: &Engine, s: crate::model::Session| e.with_sign_ins(vec![s], NOW).remove(0).signed_out.map(|o| o.continues);
        assert_eq!(continues(&e, out(NOW - 60_000)), Some(true));
        assert_eq!(continues(&e, out(NOW - crate::reconnect::MAX_AGE_MS - 1)), Some(false), "too long ago");
        assert_eq!(continues(&e, crate::model::Session { live: false, ..out(NOW - 60_000) }), Some(false), "its terminal closed");
        assert_eq!(continues(&e, crate::model::Session { live: false, retired: true, ..out(NOW - 60_000) }), Some(true), "its background service retired it");
        assert_eq!(continues(&e, crate::model::Session { status: Status::Working, ..out(NOW - 60_000) }), None, "at work again");
        assert_eq!(continues(&e, crate::model::Session { status: Status::Working, background: Some("npm run build".into()), ..out(NOW - 60_000) }), Some(true), "waiting on a command its turn left running");
        // Whether the account itself is signed out, by a read that began since.
        let read_out = |e: &Engine| e.with_sign_ins(vec![out(NOW - 60_000)], NOW).remove(0).signed_out.unwrap().read_out;
        assert_eq!(read_out(&e), None, "not read since");
        e.signed_out_reads.insert("claude".into(), NOW - 60_000);
        assert_eq!(read_out(&e), None, "that read began before the turn was refused");
        e.signed_out_reads.insert("claude".into(), NOW - 30_000);
        assert_eq!(read_out(&e), Some(NOW - 30_000));
        e.cfg.accounts = vec![account(true)];
        assert_eq!(continues(&e, out(NOW - 60_000)), Some(false), "its account is off");
        e.cfg.accounts = vec![account(false)];
        e.cfg.sessions.continue_after_sign_in = false;
        assert_eq!(continues(&e, out(NOW - 60_000)), Some(false), "the setting is off");
    }

    /// A session a lost connection stopped is carried on only where reconnect.rs will: with the
    /// setting on, still open where it stopped, on a harness that says where its API is. As it
    /// was found: two sessions Codealong ran lost the connection overnight, their adapter retired
    /// idle as the turns ended, and nothing told them to go on.
    #[test]
    fn a_lost_connection_is_carried_on_only_where_codealong_will() {
        use super::*;
        use crate::model::{ConnectionLost, Harness, Status};
        const NOW: i64 = 1_800_000_000_000;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let lost = crate::model::Session { status: Status::Unread, connection_lost: Some(ConnectionLost { at: NOW - 60_000, continues: false }), ..crate::fixtures::session("a") };
        let continues = |e: &Engine, s: crate::model::Session| e.with_connections(vec![s], NOW).remove(0).connection_lost.map(|l| l.continues);
        assert_eq!(continues(&e, lost.clone()), Some(true));
        let retired = crate::model::Session { hosted: true, live: false, ..lost.clone() };
        assert_eq!(continues(&e, retired.clone()), Some(true), "Codealong runs it, its adapter retired");
        let at = |at: i64| crate::model::Session { connection_lost: Some(ConnectionLost { at, continues: false }), ..retired.clone() };
        assert_eq!(continues(&e, at(NOW - crate::reconnect::MAX_AGE_MS)), Some(true), "at the 24h edge");
        assert_eq!(continues(&e, at(NOW - crate::reconnect::MAX_AGE_MS - 1)), Some(false), "too long ago: an automatic review waiting on it would never time out");
        assert_eq!(continues(&e, crate::model::Session { live: false, ..lost.clone() }), Some(false), "its terminal closed");
        assert_eq!(continues(&e, crate::model::Session { live: false, retired: true, ..lost.clone() }), Some(true), "its background service retired it");
        assert_eq!(continues(&e, crate::model::Session { hosted: true, live: false, archived: true, ..lost.clone() }), Some(false), "archived");
        assert_eq!(continues(&e, crate::model::Session { moved_to: Some("claude:claude2:copy".into()), ..lost.clone() }), Some(false), "moved");
        assert_eq!(continues(&e, crate::model::Session { harness: Harness::Codex, ..retired.clone() }), Some(true), "a Codex one Codealong runs");
        assert_eq!(continues(&e, crate::model::Session { harness: Harness::Cursor, ..lost.clone() }), Some(false), "no API address");
        e.cfg.sessions.continue_after_network_error = false;
        assert_eq!(continues(&e, lost), Some(false), "the setting is off");
    }

    /// A session a usage limit stopped is carried on only where reconnect.rs will: with the
    /// setting on, still open where it stopped and not archived, with a known lift time whose
    /// grace window is within `reconnect::MAX_AGE_MS`.
    #[test]
    fn a_limit_is_carried_on_only_where_codealong_will() {
        use super::*;
        use crate::model::{SessionLimit, Status};
        const NOW: i64 = 1_800_000_000_000;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let limited = |resets_at: Option<i64>| crate::model::Session {
            status: Status::Error,
            limit: Some(SessionLimit { meter: Some("session".into()), resets_at, at: NOW - 60_000, ..SessionLimit::default() }),
            ..crate::fixtures::session("a")
        };
        let continues = |e: &Engine, s: crate::model::Session| e.with_limits(vec![s], &[], NOW).remove(0).limit.map(|l| l.continues);
        let expired = NOW - crate::reconnect::MAX_AGE_MS - crate::reconnect::LIFTED_GRACE_MS;
        assert_eq!(continues(&e, limited(Some(NOW + 60_000))), Some(true), "upcoming lift");
        assert_eq!(continues(&e, limited(Some(NOW - 60_000))), Some(true), "recently lifted");
        assert_eq!(continues(&e, limited(Some(expired))), Some(true), "at the 24h edge past grace");
        assert_eq!(continues(&e, limited(Some(expired - 1))), Some(false), "lifted too long ago");
        assert_eq!(continues(&e, limited(None)), Some(false), "unknown lift time");
        assert_eq!(continues(&e, crate::model::Session { live: false, ..limited(Some(NOW - 60_000)) }), Some(false), "its terminal closed");
        assert_eq!(continues(&e, crate::model::Session { live: false, retired: true, ..limited(Some(NOW + 60_000)) }), Some(true), "its background service retired it");
        assert_eq!(continues(&e, crate::model::Session { archived: true, ..limited(Some(NOW - 60_000)) }), Some(false), "archived");
        e.cfg.limits.continue_when_lifted = false;
        assert_eq!(continues(&e, limited(Some(NOW - 60_000))), Some(false), "the setting is off");
    }

    /// What's worked out from a session is worked out from how every stage left it. A session
    /// gone quiet on a command is stuck as its records have it, and takes no message; once Jev
    /// reads the command as one that waits on nobody, it's working, and takes one as any working
    /// session does. Settled as the sessions were built, it showed as working and took none.
    #[test]
    fn what_is_worked_out_from_a_session_is_settled_after_all_thats_laid_over_it() {
        use super::*;
        use crate::model::{Need, SessionInsight, Surface};

        // A Codex app thread takes a message mid-turn while the app's socket is there to ask.
        let home = crate::fixtures::scratch("settled");
        std::fs::create_dir_all(home.join("ipc")).unwrap();
        std::fs::write(home.join("ipc/ipc.sock"), "").unwrap();
        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg.accounts = vec![serde_json::from_value(serde_json::json!({ "name": "kestrel", "harness": "codex", "home": home.to_string_lossy() })).unwrap()];
        engine.cfg.decisions.sessions = true;
        let now = now_ms();
        let stuck = Session {
            surface: Surface::App,
            live: true,
            status: Status::Needs,
            status_since: Some(now - 600_000),
            stalled_since: Some(now - 600_000),
            excerpt: Some("Stuck on `cargo build` for {for:1}".into()),
            last_activity: now - 600_000,
            ..Session::new(Harness::Codex, "kestrel", "t1")
        };
        let laid = |e: &Engine| e.laid_over(vec![stuck.clone()], now, &[], &Default::default(), &Default::default()).remove(0);
        let as_recorded = laid(&engine);
        assert_eq!((as_recorded.status, as_recorded.need, as_recorded.steerable), (Status::Needs, Some(Need::Stuck), false));

        let (_, signature) = crate::insights::ask(&stuck, now).expect("something to ask Jev of it");
        engine.insights.answered(stuck.key.clone(), signature, SessionInsight { waits_for_input: Some(0.0), ..Default::default() }, now);
        let as_read = laid(&engine);
        assert_eq!((as_read.status, as_read.need, as_read.stalled_since), (Status::Working, None, None));
        assert!(as_read.steerable, "worked out after Jev's read of it, not before");
    }

    /// A turn Codealong runs that's gone hours with nothing new needs you as stuck, where its
    /// turn can be stopped, and Jev isn't asked of it: it read as working for as long as what it
    /// waited on ran (2026-12-15). One whose turn left a command running is let be.
    #[test]
    fn a_turn_quiet_for_hours_needs_you_once_all_that_explains_it_is_laid_over() {
        use super::*;
        use crate::model::Need;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg.decisions.sessions = true;
        let now = now_ms();
        let quiet = |id: &str, ago: i64| Session {
            hosted: true,
            live: true,
            status: Status::Working,
            status_since: Some(now - ago - 60_000),
            last_activity: now - ago,
            excerpt: Some("`npm run start`".into()),
            ..Session::new(Harness::Antigravity, "kestrel", id)
        };
        let day = 24 * 3_600_000;
        let built = vec![quiet("hung", day), quiet("building", 90 * 60_000), Session { background: Some("gh pr checks 12 --watch".into()), ..quiet("watching", day) }];
        let laid = engine.laid_over(built, now, &[], &Default::default(), &Default::default());
        let shown: Vec<_> = laid.iter().map(|s| (s.id.as_str(), s.status, s.need, s.stoppable)).collect();
        assert_eq!(shown, [("hung", Status::Needs, Some(Need::Stuck), true), ("building", Status::Working, None, true), ("watching", Status::Working, None, false)]);
        assert_eq!(laid[0].stalled_since, Some(now - day));
        assert!(crate::insights::ask(&laid[0], now).is_none(), "nothing for Jev to unmark it by");
    }

    /// A call that waited on you for hours and was then allowed is being run, not stuck: the turn
    /// goes on since its old start with nothing new written until the call is done, where
    /// Codealong runs it and where its harness does.
    #[test]
    fn a_turn_isnt_stuck_for_the_time_it_waited_on_you() {
        use super::*;

        let (tx, _rx) = channel();
        let engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let now = now_ms();
        let night = 8 * 3_600_000;
        for (harness, hosted) in [(Harness::Codex, true), (Harness::Opencode, false)] {
            let running = Session { hosted, live: true, status: Status::Working, status_since: Some(now - night), last_activity: now - night, ..Session::new(harness, "kestrel", "migrate") };
            let asking = Session { status: Status::Needs, status_since: Some(now - night), excerpt: Some("Allow `npm run db:migrate`".into()), ..running.clone() };
            let at = |s: &Session, now: i64| {
                let s = engine.laid_over(vec![s.clone()], now, &[], &Default::default(), &Default::default()).remove(0);
                (s.status, s.stalled_since)
            };
            assert_eq!(at(&asking, now), (Status::Needs, None));
            assert_eq!(at(&running, now + 1), (Status::Working, None), "{harness:?}, just allowed");
            assert_eq!(at(&running, now + board::TURN_STALL_MS - 1), (Status::Working, None), "{harness:?}");
            // Quiet for as long again since, it's stuck after all, and stays so while it's looked at.
            for later in [0, 30_000, board::TURN_STALL_MS] {
                assert_eq!(at(&running, now + board::TURN_STALL_MS + later).0, Status::Needs, "{harness:?}, {later} ms later");
            }
        }
    }

    /// A turn that just ended, whose reply Jev was asked to read, waits listed with what's working
    /// while it's read, rather than showing as Your turn and then, the read in, Needs you
    /// (2026-12-04). Its status stays its own, as where a message to it goes is by that: it's
    /// not mid-turn, and can't be stopped. A read that couldn't be had, or a wait that ran out,
    /// lets it go to Your turn; a new moment waits for nothing it wasn't asked of.
    #[test]
    fn a_turn_that_just_ended_waits_with_whats_working_for_its_read() {
        use super::*;
        use crate::model::SessionInsight;

        let (tx, _rx) = channel();
        let mut engine = Engine::new(Box::new(|_| {}), tx, Arc::default());
        engine.cfg.decisions.sessions = true;
        let now = now_ms();
        let ended = Session {
            live: true,
            status: Status::Unread,
            status_since: Some(now - 500),
            turn_ended: Some(now - 500),
            last_activity: now - 500,
            last_prompt: Some("Plan the two environments".into()),
            reply_tail: Some("Shall I build it with these defaults?".into()),
            ..Session::new(Harness::Claude, "kestrel", "atlas")
        };
        let laid = |e: &Engine, s: &Session| e.laid_over(vec![s.clone()], now, &[], &Default::default(), &Default::default()).remove(0);
        assert_eq!(laid(&engine, &ended).status, Status::Unread);

        let (_, signature) = crate::insights::ask(&ended, now).expect("its reply to read");
        engine.read_holds.on_asked(&ended.key, &signature, now - 200, Instant::now() + crate::insights::READ_WAIT);
        let waiting = laid(&engine, &ended);
        assert_eq!((waiting.status, waiting.reading, waiting.stoppable, waiting.status_since), (Status::Unread, Some(now - 200), false, ended.status_since));
        assert!(waiting.held_back());
        let account: crate::config::AccountCfg = serde_json::from_value(serde_json::json!({ "name": "kestrel", "harness": "claude", "home": "~/.kestrel" })).unwrap();
        let delivery = crate::send::Delivery { session: &waiting, account: &account, text: "And the docs", agent: None, bypasses: false, now: false, untyped: None };
        assert!(!delivery.busy(), "a message to it starts a turn, rather than waiting for one that's over");
        // A reply written again since is another moment, which no one was asked about.
        let again = Session { reply_tail: Some("Built it. Anything else?".into()), ..ended.clone() };
        assert_eq!(laid(&engine, &again).reading, None);

        // The read couldn't be had: it waits no more.
        engine.on_jev(format!("insight:{signature}|{}", ended.key), Err("TypeSafe didn't answer".into()));
        assert!(engine.read_holds.is_empty());
        assert_eq!(laid(&engine, &ended).reading, None);
        // Read, its reply asks you something: it needs you.
        engine.insights.answered(ended.key.clone(), signature.clone(), SessionInsight { asks_you: Some(0.9), ending: Some("question".into()), ..Default::default() }, now);
        assert_eq!(laid(&engine, &ended).status, Status::Needs);

        // A wait that runs out lets it go too.
        engine.read_holds.on_asked(&again.key, "turn-unasked", now, Instant::now());
        assert!(engine.read_holds.on_tick(Instant::now()));
        assert!(engine.read_holds.is_empty());
    }

    #[test]
    fn helpers_follow_their_parent_across_moves_but_not_kept_forks() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut store = origins::Store::default();
        let entry = |from: &str, how: OriginHow, helper: bool, report: bool, at: i64| origins::Entry { from: from.into(), how, at, helper, report, known: true };
        // boss (claude2) spawned helper, then moved to handoff (claude) and kept_fork (codex, keep=true).
        store.sessions.insert("claude:claude:h1".into(), entry("claude:claude2:boss", OriginHow::Started, true, true, 1));
        store.sessions.insert("claude:claude:handoff".into(), entry("claude:claude2:boss", OriginHow::Fork, false, false, 2));
        store.sessions.insert("codex:codex:kept".into(), entry("claude:claude2:boss", OriginHow::Fork, false, false, 3));
        store.kept.insert("codex:codex:kept".into());
        // A second move chains handoff -> latest.
        store.sessions.insert("codex:codex:latest".into(), entry("claude:claude:handoff", OriginHow::Fork, false, false, 4));

        let sess = |harness, account, id, archived| Session { archived, ..Session::new(harness, account, id) };
        let out = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude2", "boss", true),
                sess(Harness::Claude, "claude", "handoff", true),
                sess(Harness::Codex, "codex", "kept", false),
                sess(Harness::Codex, "codex", "latest", false),
                sess(Harness::Claude, "claude", "h1", false),
            ],
            &store,
        );
        let h1 = out.iter().find(|s| s.key == "claude:claude:h1").unwrap();
        assert_eq!(h1.helper, Some(crate::model::Helper { parent: Some("codex:codex:latest".into()), pr: None, report: true, yours: false }));
        assert_eq!(h1.origin, Some(crate::model::SessionOrigin { key: "claude:claude2:boss".into(), how: OriginHow::Started }));

        // Even once the original archived boss ages off the board, h1 still resolves through handoff to latest.
        let without_boss = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude", "handoff", true),
                sess(Harness::Codex, "codex", "latest", false),
                sess(Harness::Claude, "claude", "h1", false),
            ],
            &store,
        );
        let h1 = without_boss.iter().find(|s| s.key == "claude:claude:h1").unwrap();
        assert_eq!(h1.helper.as_ref().and_then(|h| h.parent.as_deref()), Some("codex:codex:latest"));

        // A kept fork alone does not adopt the original boss's helpers.
        let only_kept = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude2", "boss", false),
                sess(Harness::Codex, "codex", "kept", false),
                sess(Harness::Claude, "claude", "h1", false),
            ],
            &store,
        );
        let h1 = only_kept.iter().find(|s| s.key == "claude:claude:h1").unwrap();
        assert_eq!(h1.helper.as_ref().and_then(|h| h.parent.as_deref()), Some("claude:claude2:boss"));
    }

    #[test]
    fn linked_reporting_helpers_follow_bot_succession_on_the_local_board() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.linked_helpers = vec![("bot:b".into(), true, 12), ("plain".into(), false, 7)];
        let lanes = || vec![crate::fixtures::session("next"), crate::fixtures::session("plain")];
        let out = e.with_waiting_helpers(lanes(), 20);
        assert!(out[0].waiting_helpers.is_none());
        assert_eq!(out[1].waiting_helpers.as_ref().unwrap().working, 1);
        e.schedule_runs.of.insert("b".into(), crate::schedules::Track { thread: Some("next".into()), ..Default::default() });
        let out = e.with_waiting_helpers(lanes(), 21);
        assert_eq!(out[0].waiting_helpers.as_ref().unwrap().waiting, 1);
        e.linked_helpers.clear();
        assert!(e.with_waiting_helpers(out, 22).iter().all(|s| s.waiting_helpers.is_none()));
    }

    #[test]
    fn a_linked_helper_keeps_its_parent_even_though_no_remote_lane_is_in_the_engine_board() {
        use super::*;
        let (tx, _rx) = channel();
        let e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut store = origins::Store::default();
        let s = Session::new(Harness::Claude, "claude", "h");
        store.sessions.insert(s.key.clone(), origins::Entry { from: "@home:bot:b-1#abc".into(), how: crate::model::OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let h = e.apply_origins(vec![s], &store).pop().unwrap();
        assert_eq!(h.delegation.as_deref(), Some("abc"));
        assert_eq!(h.origin.unwrap().key, "@home:bot:b-1");
        let helper = h.helper.unwrap();
        assert_eq!(helper.parent.as_deref(), Some("@home:bot:b-1"));
        assert!(helper.report);
    }

    #[test]
    fn a_helper_an_earlier_session_of_a_bots_started_is_listed_under_the_one_it_has_now() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), ..crate::bots::Bot::default() }] };
        let past = crate::schedules::PastSession { key: "claude:claude:old".into(), n: 1, ..Default::default() };
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:new".into()), n: 2, was: vec![past], ..Default::default() });
        let mut store = origins::Store::default();
        store.sessions.insert("claude:claude:h".into(), origins::Entry { from: "claude:claude:old".into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let sess = |id: &str, archived| Session { archived, ..Session::new(Harness::Claude, "claude", id) };
        let out = e.apply_origins(vec![sess("old", true), sess("new", false), sess("h", false)], &store);
        let h = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        assert_eq!(h.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:new"));
        assert!(h.helper.as_ref().is_some_and(|x| x.report));
        // Its start is still the one that made it, which the windows tell it by.
        assert_eq!(h.origin.as_ref().map(|o| o.key.as_str()), Some("claude:claude:old"));
        // While the bot has no session, it stays the earlier one's helper, whose bot takes its news.
        e.schedule_runs.of.get_mut("b-1").unwrap().thread = None;
        let out = e.apply_origins(vec![sess("h", false)], &store);
        let h = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        assert_eq!(h.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:old"));
    }

    #[test]
    fn replying_does_not_flip_parent_helpers_to_yours_only_pr_reviews() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut store = origins::Store::default();
        store.sessions.insert("claude:claude:h".into(), origins::Entry { from: "claude:claude:boss".into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let mut tracked = crate::autoreview::Tracked::default();
        tracked.sessions.insert("codex".into(), "codex:codex:rev".into());
        e.reviews.prs.insert("o/r#7".into(), tracked);
        // Even if talking was recorded for both keys, only the parentless PR review becomes yours.
        e.seen.set_talking("claude:claude:h", true);
        e.seen.set_talking("codex:codex:rev", true);
        let sess = |h, a, id| Session::new(h, a, id);
        let out = e.apply_origins(
            vec![sess(Harness::Claude, "claude", "boss"), sess(Harness::Claude, "claude", "h"), sess(Harness::Codex, "codex", "rev")],
            &store,
        );
        let helper = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        let review = out.iter().find(|s| s.key == "codex:codex:rev").unwrap();
        assert_eq!(helper.helper, Some(crate::model::Helper { parent: Some("claude:claude:boss".into()), pr: None, report: true, yours: false }));
        assert_eq!(review.helper, Some(crate::model::Helper { parent: None, pr: Some("o/r#7".into()), report: false, yours: true }));
    }

    #[test]
    fn explicitly_attached_session_follows_bot_sessions_and_stand_in_without_losing_origin() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), ..Default::default() }] };
        let mut store = origins::Store::default();
        // Original lineage ("Forked from orig") stays intact even once attached to a bot.
        store.sessions.insert("claude:claude:s".into(), origins::Entry { from: "claude:claude:orig".into(), how: OriginHow::Fork, at: 1, helper: false, report: false, known: true });
        e.seen.attach_bot("claude:claude:s", "b-1");
        let sess = |id: &str, archived| Session { archived, ..Session::new(Harness::Claude, "claude", id) };

        // Before the bot has any live session: attaches under the stand-in key `bot:b-1`.
        let out = e.apply_origins(vec![sess("orig", false), sess("s", false)], &store);
        let s = out.iter().find(|x| x.key == "claude:claude:s").unwrap();
        assert_eq!(s.helper, Some(crate::model::Helper { parent: Some("bot:b-1".into()), pr: None, report: true, yours: false }));
        assert_eq!(s.origin, Some(crate::model::SessionOrigin { key: "claude:claude:orig".into(), how: OriginHow::Fork }));

        // Once the bot starts session 1, it resolves to that live session.
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:bot1".into()), n: 1, ..Default::default() });
        let out = e.apply_origins(vec![sess("bot1", false), sess("s", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:s").unwrap().helper.as_ref().and_then(|h| h.parent.as_deref()), Some("claude:claude:bot1"));

        // When the bot rotates to session 2, it follows automatically.
        e.schedule_runs.of.get_mut("b-1").unwrap().thread = Some("claude:claude:bot2".into());
        let out = e.apply_origins(vec![sess("bot1", true), sess("bot2", false), sess("s", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:s").unwrap().helper.as_ref().and_then(|h| h.parent.as_deref()), Some("claude:claude:bot2"));

        // Make it my own detaches it cleanly.
        e.seen.make_own("claude:claude:s");
        let out = e.apply_origins(vec![sess("bot2", false), sess("s", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:s").unwrap().helper, None);

        // Re-attaching works, and deleting the bot releases it to the user even when it originally
        // started as another session's helper (never restoring the old parent or its messaging trust).
        store.sessions.insert("claude:claude:former-helper".into(), origins::Entry { from: "claude:claude:orig".into(), how: OriginHow::Started, at: 2, helper: true, report: true, known: true });
        e.seen.attach_bot("claude:claude:s", "b-1");
        e.seen.attach_bot("claude:claude:former-helper", "b-1");
        e.bots.bots.clear();
        // Before prune_bot_helpers runs: apply_origins still releases it rather than reverting to orig.
        let out = e.apply_origins(vec![sess("orig", false), sess("bot2", false), sess("s", false), sess("former-helper", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:s").unwrap().helper, None);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:former-helper").unwrap().helper, None);
        // After prune_bot_helpers runs: marked `own` so orig is still not restored.
        assert!(e.seen.prune_bot_helpers(&HashSet::new()));
        let out = e.apply_origins(vec![sess("orig", false), sess("bot2", false), sess("s", false), sess("former-helper", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:former-helper").unwrap().helper, None);
        assert!(e.seen.is_own("claude:claude:former-helper"));
    }

    #[test]
    fn recorded_bot_origin_resolves_stand_in_live_and_rotated_sessions() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), ..Default::default() }] };
        let mut store = origins::Store::default();
        store.sessions.insert("claude:claude:h".into(), origins::Entry { from: "bot:b-1".into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let sess = |id: &str, archived| Session { archived, ..Session::new(Harness::Claude, "claude", id) };

        // Before the bot has any session: keeps the stand-in key `bot:b-1` as a reporting helper.
        let out = e.apply_origins(vec![sess("h", false)], &store);
        assert_eq!(
            out.iter().find(|x| x.key == "claude:claude:h").unwrap().helper,
            Some(crate::model::Helper { parent: Some("bot:b-1".into()), pr: None, report: true, yours: false })
        );

        // Once the bot has a live session: resolves to that live session.
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:bot1".into()), n: 1, ..Default::default() });
        let out = e.apply_origins(vec![sess("bot1", false), sess("h", false)], &store);
        assert_eq!(
            out.iter().find(|x| x.key == "claude:claude:h").unwrap().helper,
            Some(crate::model::Helper { parent: Some("claude:claude:bot1".into()), pr: None, report: true, yours: false })
        );

        // After the bot rotates to a new session: follows to the new session automatically.
        e.schedule_runs.of.get_mut("b-1").unwrap().thread = Some("claude:claude:bot2".into());
        let out = e.apply_origins(vec![sess("bot1", true), sess("bot2", false), sess("h", false)], &store);
        assert_eq!(
            out.iter().find(|x| x.key == "claude:claude:h").unwrap().helper,
            Some(crate::model::Helper { parent: Some("claude:claude:bot2".into()), pr: None, report: true, yours: false })
        );

        // If the bot is deleted, the helper is released to the user.
        e.bots.bots.clear();
        let out = e.apply_origins(vec![sess("bot2", false), sess("h", false)], &store);
        assert_eq!(out.iter().find(|x| x.key == "claude:claude:h").unwrap().helper, None);
    }

    #[test]
    fn bot_turnover_keeps_a_retired_session_done_after_its_last_reply() {
        use super::*;
        use crate::model::Status;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let old = Session { status: Status::Idle, last_prompt_at: 50, last_activity: 200, turn_ended: Some(200), ..Session::new(Harness::Claude, "atlas", "old") };
        let current = Session { id: "new".into(), key: "claude:atlas:new".into(), ..old.clone() };
        let mut track = crate::schedules::Track { thread: Some(old.key.clone()), ..Default::default() };
        crate::schedules::took_over(&mut track, &current.key, Some(crate::schedules::Ended::Stale), true, 100);
        track.thread = Some(current.key.clone());
        e.bots.bots.push(crate::bots::Bot { id: "b-1".into(), ..Default::default() });
        e.schedule_runs.of.insert("b-1".into(), track);
        let composed = |e: &Engine, s| e.with_done_with(e.with_bots(vec![s]), &e.seen.index()).pop().unwrap();
        for s in [&old, &current] {
            e.seen.set_archived(&s.key, true, 100, false);
            e.seen.mark_done(std::slice::from_ref(&s.key), false);
        }
        let late = composed(&e, old.clone());
        assert!(late.archived && late.done.is_some_and(|d| d.at == 100), "a trailing reply cannot put it back in Idle");
        assert!(!composed(&e, current).archived, "only earlier sessions");
        assert!(!composed(&e, Session { status: Status::Working, live: true, ..old.clone() }).archived);
        assert!(!composed(&e, Session { last_prompt_at: 150, ..old.clone() }).archived);
        assert!(!composed(&e, Session { input_at: Some(150), ..old.clone() }).archived);
        e.seen.set_archived(&old.key, false, 250, false);
        assert!(!composed(&e, old).archived, "explicitly reopened");
    }

    #[test]
    fn archiving_a_bot_waits_for_its_turn_and_only_hides_the_session_while_archived() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut s = Session::new(Harness::Claude, "claude", "now");
        e.bots.bots.push(crate::bots::Bot { id: "b-1".into(), archived_at: Some(10), ..Default::default() });
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some(s.key.clone()), n: 1, ..Default::default() });
        s.status = crate::model::Status::Working;
        assert!(!e.with_bots(vec![s.clone()])[0].archived);
        s.status = crate::model::Status::Idle;
        assert!(e.with_bots(vec![s.clone()])[0].archived);
        // A question whether to move it is a call it waits on you for, by this: it stays in view, so
        // what acts on the question asks after the bot itself (bots/switch.rs `moves_itself`).
        let mut asked = s.clone();
        board::apply_move_ask(&mut asked, 5, 6, "Move to claude2 (Claude Code)".into());
        assert!(!e.with_bots(vec![asked])[0].archived);
        e.bots.bots[0].archived_at = None;
        assert!(!e.with_bots(vec![s])[0].archived);
    }

    /// A bot's sessions, and their helpers, show its face: its picture once it's drawn, else its
    /// emoji; a bot without one leaves them their own.
    #[test]
    fn a_bots_sessions_and_their_helpers_show_its_face() {
        use super::*;
        use crate::model::{Emblem, Helper};
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let bot = crate::bots::Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), emoji: "🛡️".into(), drawn: Some(1), ..crate::bots::Bot::default() };
        e.bots = crate::bots::File { bots: vec![bot.clone()] };
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:now".into()), n: 1, ..Default::default() });
        let own = Emblem { emoji: Some("🦀".into()), picture: None, name: "crab".into() };
        let sess = |id: &str| Session { emblem: Some(own.clone()), ..Session::new(Harness::Claude, "claude", id) };
        let helper = Session { helper: Some(Helper { parent: Some("claude:claude:now".into()), ..Default::default() }), ..sess("h") };
        let faces = |e: &Engine| e.with_bots(vec![sess("now"), helper.clone(), sess("else")]).into_iter().map(|s| (s.key, s.emblem)).collect::<HashMap<_, _>>();
        let emoji = Some(Emblem { emoji: Some("🛡️".into()), picture: None, name: "Security".into() });
        let out = faces(&e);
        assert_eq!(out["claude:claude:now"], emoji, "its emoji until its picture is drawn");
        assert_eq!(out["claude:claude:h"], emoji);
        assert_eq!(out["claude:claude:else"], Some(own.clone()));
        // An attached helper under a bot with no live session yet (stand-in parent `bot:<id>`)
        // wears the bot's face too.
        e.schedule_runs.of.clear();
        let under_stand_in = Session { helper: Some(Helper { parent: Some(crate::bots::stand_in_key("b-1")), report: true, ..Default::default() }), ..sess("attached") };
        let no_session_faces = e.with_bots(vec![under_stand_in, sess("else")]).into_iter().map(|s| (s.key, s.emblem)).collect::<HashMap<_, _>>();
        assert_eq!(no_session_faces["claude:claude:attached"], emoji);
        assert_eq!(no_session_faces["claude:claude:else"], Some(own.clone()));
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:now".into()), n: 1, ..Default::default() });
        e.emblems.drawn(&crate::emblems::bot_key("b-1"), "shield.png".into(), "shield".into(), 2);
        let drawn = Some(Emblem { emoji: Some("🛡️".into()), picture: Some("shield.png".into()), name: "Security".into() });
        assert_eq!(faces(&e)["claude:claude:now"], drawn);
        assert_eq!(faces(&e)["claude:claude:h"], drawn);
        e.bots.bots[0] = crate::bots::Bot { emoji: String::new(), drawn: None, ..bot };
        assert_eq!(faces(&e)["claude:claude:now"], Some(own), "no face: its own");
    }

    /// A bot's open question to you is laid over its session now, which needs you with it; its
    /// sessions before, and any other, as they were.
    #[test]
    fn a_bots_open_question_puts_its_session_now_in_needs_you() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), ..crate::bots::Bot::default() }] };
        let past = crate::schedules::PastSession { key: "claude:claude:old".into(), n: 13, ..Default::default() };
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:now".into()), n: 14, was: vec![past], ..Default::default() });
        e.bot_asks.insert(
            "b-1".into(),
            vec![crate::bots::voice::OpenAsk {
                id: "ask-1".into(),
                at: 10,
                questions: vec![codealong_peer::api::Question {
                    question: "Upgrade to v5 now?".into(),
                    header: None,
                    options: vec![codealong_peer::api::Choice { label: "Upgrade".into(), description: None, recommended: false, preview: None }],
                    multi_select: false,
                    form: None,
                }],
                ..Default::default()
            }],
        );
        let idle = |id: &str| Session { status: Status::Idle, ..Session::new(Harness::Claude, "claude", id) };
        let mut sessions = e.with_bots(vec![idle("now"), idle("old"), idle("else")]);
        e.with_bot_asks(&mut sessions);
        let by: HashMap<String, Session> = sessions.into_iter().map(|s| (s.key.clone(), s)).collect();
        assert_eq!((by["claude:claude:now"].status, by["claude:claude:now"].asks, by["claude:claude:now"].excerpt.as_deref()), (Status::Needs, true, Some("Asks you · Upgrade to v5 now?")));
        assert_eq!(by["claude:claude:old"].status, Status::Idle);
        assert_eq!(by["claude:claude:else"].status, Status::Idle);
        // In its turn it's that: at work (its conversation reads the turn once it's over, its last
        // words then its reply), or waiting on you to allow a call, which stays one to allow.
        let working = Session { status: Status::Working, status_since: Some(5), ..idle("now") };
        let allowing = Session { status: Status::Needs, status_since: Some(7), asks: false, excerpt: Some("Wants to run · rm -rf build".into()), ..idle("now") };
        for s in [working, allowing] {
            let mut sessions = e.with_bots(vec![s.clone()]);
            e.with_bot_asks(&mut sessions);
            assert_eq!((sessions[0].status, sessions[0].asks, sessions[0].excerpt.clone()), (s.status, false, s.excerpt.clone()), "{:?}", s.status);
            assert!(crate::automate::in_turn(&sessions[0]), "still in its turn, for its conversation's reader");
            assert_eq!(sessions[0].status_since, s.status_since);
            assert_eq!(board::waiting_since(&sessions[0]), Some(if s.status == Status::Working { 10 } else { 7 }));
        }
        e.bots.bots[0].archived_at = Some(15);
        let mut archived = e.with_bots(vec![Session { status: Status::Working, ..idle("now") }]);
        e.with_bot_asks(&mut archived);
        assert!(!archived[0].archived && board::waiting_since(&archived[0]).is_none());
        e.bots.bots[0].archived_at = None;
        e.bot_asks.clear();
        let mut answered = e.with_bots(vec![Session { status: Status::Working, ..idle("now") }]);
        e.with_bot_asks(&mut answered);
        assert_eq!(board::waiting_since(&answered[0]), None);
    }

    /// A read of a bot's last words as asking you doesn't make it Needs you when you didn't start
    /// the turn: "I've asked you on ask-1" did, each time a helper reported. Nor does it before its
    /// log says whose turn it was, nor when the turn asked by `bot ask`, which ends its quiet. Its
    /// reply to you is read as any session's.
    #[test]
    fn a_silent_bot_turn_read_as_asking_doesnt_need_you() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        e.cfg.decisions.sessions = true;
        e.bots = crate::bots::File { bots: vec![crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), ..crate::bots::Bot::default() }] };
        e.schedule_runs.of.insert("b-1".into(), crate::schedules::Track { thread: Some("claude:claude:silent-bot".into()), n: 1, ..Default::default() });
        const NOW: i64 = 1_800_000_000_000;
        let ended = |id: &str| Session { status: Status::Unread, status_since: Some(NOW), last_activity: NOW, reply_tail: Some("The fix is ready. I've asked you whether to push it.".into()), ..Session::new(Harness::Claude, "claude", id) };
        let sessions = e.with_bots(vec![ended("silent-bot"), ended("yours")]);
        for s in &sessions {
            let signature = crate::insights::ask(s, NOW).unwrap().1;
            e.insights.answered(s.key.clone(), signature, SessionInsight { asks_you: Some(0.95), ending: Some("question".into()), ..Default::default() }, NOW);
            e.seen.set_quiet(&s.key, true);
        }
        let statuses = |e: &Engine| e.with_insights(sessions.clone(), NOW).into_iter().map(|s| (s.status, s.asks)).collect::<Vec<_>>();
        assert_eq!(statuses(&e), [(Status::Unread, false), (Status::Needs, true)], "a session of yours you quieted still asks");
        e.seen.set_quiet("claude:claude:silent-bot", false);
        assert_eq!(statuses(&e)[0], (Status::Needs, true), "its reply to you asks you");
        use crate::bots::voice::{silent, Entry, Kind};
        let entry = |kind: Kind, at: i64| Entry { kind, at, n: 1, session: "claude:claude:silent-bot".into(), id: if kind == Kind::Ask { "ask-1".into() } else { String::new() }, ..Default::default() };
        let mut log = vec![entry(Kind::You, NOW - 40), entry(Kind::Reply, NOW - 30), entry(Kind::Ask, NOW - 10), entry(Kind::Turn, NOW)];
        e.bot_silent.insert("b-1".into(), silent(&log));
        assert_eq!(statuses(&e)[0], (Status::Unread, false), "a schedule's run that asked on a card, its note no question");
        log.push(entry(Kind::Reply, NOW + 10));
        e.bot_silent.insert("b-1".into(), silent(&log));
        assert_eq!(statuses(&e)[0], (Status::Needs, true));
    }

    #[test]
    fn a_helper_an_earlier_session_of_a_thread_started_is_listed_under_the_one_it_has_now() {
        use super::*;
        use crate::model::OriginHow;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let past = crate::schedules::PastSession { key: "claude:claude:old".into(), n: 1, ..Default::default() };
        e.schedule_runs.of.insert("s-1".into(), crate::schedules::Track { thread: Some("claude:claude:new".into()), n: 2, was: vec![past], ..Default::default() });
        let mut store = origins::Store::default();
        store.sessions.insert("claude:claude:h".into(), origins::Entry { from: "claude:claude:old".into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        let sess = |id: &str, archived| Session { archived, ..Session::new(Harness::Claude, "claude", id) };
        let out = e.apply_origins(vec![sess("old", true), sess("new", false), sess("h", false)], &store);
        let h = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        assert_eq!(h.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:new"));
        // Even if the retired session was later resumed as a live moved copy (`old -> zombie`),
        // its helper stays parented to the bot's current session (`new`), never stolen by `zombie`.
        store.record_move("claude:claude:old", "claude:claude:zombie", 2, None);
        let out = e.apply_origins(vec![sess("old", true), sess("zombie", false), sess("new", false), sess("h", false)], &store);
        let h = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        assert_eq!(h.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:new"));
        // If the current session itself moved (`new -> new-copy`), the helper follows it there too.
        store.record_move("claude:claude:new", "claude:claude:new-copy", 3, None);
        let out = e.apply_origins(vec![sess("old", true), sess("zombie", false), sess("new", true), sess("new-copy", false), sess("h", false)], &store);
        let h = out.iter().find(|s| s.key == "claude:claude:h").unwrap();
        assert_eq!(h.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:new-copy"));
        // Pre-rotation move followed in chronological order by a post-retirement move
        // (`pre -> old -> zombie` as one move chain, with `old` in `was`) still resolves to `new-copy`.
        let mut chrono = origins::Store::default();
        chrono.sessions.insert("claude:claude:h2".into(), origins::Entry { from: "claude:claude:pre".into(), how: OriginHow::Started, at: 1, helper: true, report: true, known: true });
        chrono.record_move("claude:claude:pre", "claude:claude:old", 1, None);
        chrono.record_move("claude:claude:old", "claude:claude:zombie", 2, None);
        chrono.record_move("claude:claude:new", "claude:claude:new-copy", 3, None);
        let out = e.apply_origins(vec![sess("pre", true), sess("old", true), sess("zombie", false), sess("new", true), sess("new-copy", false), sess("h2", false)], &chrono);
        let h2 = out.iter().find(|s| s.key == "claude:claude:h2").unwrap();
        assert_eq!(h2.helper.as_ref().and_then(|x| x.parent.as_deref()), Some("claude:claude:new-copy"));
    }

    /// A session an agent started and you moved to another account stays that agent's start: a
    /// move carries the work on. A fork you made of it, or a handoff that kept it open, doesn't.
    #[test]
    fn a_start_carries_across_a_move_but_not_a_fork() {
        use super::*;
        use crate::model::{OriginHow, SessionOrigin};
        let (tx, _rx) = channel();
        let e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut store = origins::Store::default();
        let entry = |from: &str, how: OriginHow, at: i64| origins::Entry { from: from.into(), how, at, helper: false, report: false, known: true };
        store.sessions.insert("claude:atlas:job".into(), entry("claude:atlas:boss", OriginHow::Started, 1));
        // The job moved to kestrel (start.rs `move_to`), and was forked by hand and handed off
        // with its session kept open.
        store.sessions.insert("claude:kestrel:copy".into(), entry("claude:atlas:job", OriginHow::Fork, 2));
        store.record_move("claude:atlas:job", "claude:kestrel:copy", 2, None);
        store.sessions.insert("claude:atlas:fork".into(), entry("claude:atlas:job", OriginHow::Fork, 3));
        store.sessions.insert("codex:codex:kept".into(), entry("claude:atlas:job", OriginHow::Fork, 4));
        store.kept.insert("codex:codex:kept".into());

        let sess = |account, id, archived| Session { archived, ..Session::new(Harness::Claude, account, id) };
        let board = vec![sess("atlas", "boss", false), sess("atlas", "job", true), sess("kestrel", "copy", false), sess("atlas", "fork", false), Session::new(Harness::Codex, "codex", "kept")];
        let origin_of = |out: &[Session], key: &str| out.iter().find(|s| s.key == key).unwrap().origin.clone();
        let started = |key: &str| Some(SessionOrigin { key: key.into(), how: OriginHow::Started });
        let fork = |key: &str| Some(SessionOrigin { key: key.into(), how: OriginHow::Fork });

        let out = e.apply_origins(board.clone(), &store);
        assert_eq!(origin_of(&out, "claude:kestrel:copy"), started("claude:atlas:boss"));
        assert_eq!(origin_of(&out, "claude:atlas:fork"), fork("claude:atlas:job"));
        assert_eq!(origin_of(&out, "codex:codex:kept"), fork("claude:atlas:job"));
        // As its harness noted it too (a job's `forkParentSessionId`).
        let noted = Session { origin: fork("claude:atlas:job"), ..sess("kestrel", "copy", false) };
        let out = e.apply_origins(vec![sess("atlas", "boss", false), sess("atlas", "job", true), noted], &store);
        assert_eq!(origin_of(&out, "claude:kestrel:copy"), started("claude:atlas:boss"));
        // Whatever ages off the board, the moves noted carry it.
        let out = e.apply_origins(vec![sess("kestrel", "copy", false)], &store);
        assert_eq!(origin_of(&out, "claude:kestrel:copy"), started("claude:atlas:boss"));
        // Until it writes a record of its own, it's the fork its reader reads the job's by.
        let unwritten = Session { continues: Some("job".into()), ..sess("kestrel", "copy", false) };
        let out = e.apply_origins(vec![sess("atlas", "job", true), unwritten], &store);
        assert_eq!(origin_of(&out, "claude:kestrel:copy"), fork("claude:atlas:job"));

        // The agent that started it moves too, and so does another session it started: both go on
        // under its copy, while it's on the board.
        store.sessions.insert("claude:atlas:child".into(), entry("claude:atlas:boss", OriginHow::Started, 1));
        store.sessions.insert("claude:kestrel:boss".into(), entry("claude:atlas:boss", OriginHow::Fork, 5));
        store.record_move("claude:atlas:boss", "claude:kestrel:boss", 5, None);
        let moved = [board.clone(), vec![sess("atlas", "child", false), sess("kestrel", "boss", false)]].concat();
        let out = e.apply_origins(moved, &store);
        assert_eq!(origin_of(&out, "claude:kestrel:copy"), started("claude:kestrel:boss"));
        assert_eq!(origin_of(&out, "claude:atlas:child"), started("claude:kestrel:boss"));
        assert_eq!(origin_of(&out, "claude:kestrel:boss"), fork("claude:atlas:boss"));
        let out = e.apply_origins([board, vec![sess("atlas", "child", false)]].concat(), &store);
        assert_eq!(origin_of(&out, "claude:atlas:child"), started("claude:atlas:boss"));
    }

    #[test]
    fn moved_session_stays_archived_after_trailing_activity_until_explicitly_unarchived() {
        use super::*;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let mut store = origins::Store::default();
        // Move old -> copy; archive old at t=100, then trailing writes bump old's last_activity
        // past 100 so the reader built it with `archived: false`.
        store.record_move("claude:claude-work:old", "claude:claude-work2:copy", 100, Some(90));
        e.seen.set_archived("claude:claude-work:old", true, 100, false);

        // Kept handoff (no moved_to) and native-archived Codex session (unarchived in Codex app).
        e.seen.set_archived("claude:claude-work:kept", true, 100, false);
        store.record_move("codex:codex:native", "claude:claude:cx_copy", 100, Some(90));
        e.seen.set_archived("codex:codex:native", true, 100, false);
        store.record_move("codex:codex:local", "claude:claude:cx_copy2", 100, Some(90));
        e.seen.set_archived("codex:codex:local", true, 100, true);

        let sess = |harness, account, id| Session { last_activity: 200, ..Session::new(harness, account, id) };
        let out = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude-work", "old"),
                sess(Harness::Claude, "claude-work2", "copy"),
                sess(Harness::Claude, "claude-work", "kept"),
                sess(Harness::Codex, "codex", "native"),
                sess(Harness::Claude, "claude", "cx_copy"),
                sess(Harness::Codex, "codex", "local"),
                sess(Harness::Claude, "claude", "cx_copy2"),
            ],
            &store,
        );
        let find = |k: &str| out.iter().find(|s| s.key == k).unwrap();
        assert!(find("claude:claude-work:old").archived, "moved Claude session stays archived after trailing writes");
        assert!(!find("claude:claude-work2:copy").archived, "destination copy stays live");
        assert!(!find("claude:claude-work:kept").archived, "unmoved session still unarchives on new activity");
        assert!(!find("codex:codex:native").archived, "Codex session unarchived in Codex app stays unarchived");
        assert!(find("codex:codex:local").archived, "Codex session archived only_here stays archived when moved");

        // Explicitly unarchiving in Codealong removes it from `seen.archived` so it stays visible.
        e.seen.set_archived("claude:claude-work:old", false, 250, false);
        let unarchived = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude-work", "old"),
                sess(Harness::Claude, "claude-work2", "copy"),
            ],
            &store,
        );
        assert!(!unarchived.iter().find(|s| s.key == "claude:claude-work:old").unwrap().archived);

        // Move back (old -> copy -> old): old is the active head (`moved_to: None`), so even with
        // a stale archive entry it is not forced archived, while copy is.
        store.record_move("claude:claude-work2:copy", "claude:claude-work:old", 300, Some(200));
        e.seen.set_archived("claude:claude-work:old", true, 100, false);
        e.seen.set_archived("claude:claude-work2:copy", true, 300, false);
        let back = e.apply_origins(
            vec![
                sess(Harness::Claude, "claude-work", "old"),
                sess(Harness::Claude, "claude-work2", "copy"),
            ],
            &store,
        );
        assert!(!back.iter().find(|s| s.key == "claude:claude-work:old").unwrap().archived);
        assert!(back.iter().find(|s| s.key == "claude:claude-work2:copy").unwrap().archived);
    }

    #[test]
    fn with_orchestrators_preserves_local_session_titles_including_explicit_rename_to_orchestrator() {
        use super::*;
        use crate::schedules::{orchestrate, Outcome, RunRecord, Schedule, Track};
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let sched = |id: &str, project: Option<&str>| Schedule { id: id.into(), ..orchestrate::schedule(orchestrate::Orchestrates::of(project), &format!("b-{id}")) };
        e.schedules.schedules = vec![sched("s-nw", Some("Northwind")), sched("s-at", Some("Atlas"))];
        // Its session is its bot's, and when it looked its own runs say.
        let track = |thread: &str| Track { thread: Some(thread.into()), ..Track::default() };
        let looked = Track { runs: vec![RunRecord { at: 10, outcome: Outcome::Sent, ..RunRecord::default() }], ..Track::default() };
        e.schedule_runs.of.insert("b-s-nw".into(), track("claude:claude:nw"));
        e.schedule_runs.of.insert("b-s-at".into(), track("claude:claude:at"));
        e.schedule_runs.of.insert("s-nw".into(), looked.clone());
        e.schedule_runs.of.insert("s-at".into(), looked);

        let nw = Session { title: "Northwind orchestrator".into(), ..Session::new(Harness::Claude, "claude", "nw") };
        // Explicitly renamed to bare "Orchestrator" in the harness: local refreshes must keep it.
        let at_renamed = Session { title: "Orchestrator".into(), ..Session::new(Harness::Claude, "claude", "at") };
        let out = e.with_orchestrators(vec![nw, at_renamed]);

        let find = |k: &str| out.iter().find(|s| s.key == k).unwrap();
        assert_eq!(find("claude:claude:nw").title, "Northwind orchestrator");
        assert_eq!(find("claude:claude:nw").orchestrator.as_ref().and_then(|o| o.project.as_deref()), Some("Northwind"));
        assert_eq!(find("claude:claude:at").title, "Orchestrator");
        assert_eq!(find("claude:claude:at").orchestrator.as_ref().and_then(|o| o.project.as_deref()), Some("Atlas"));
    }

    /// Automatic PR review sessions run inside the PR author's `.codealong/worktrees/` worktree
    /// without owning it: `laid_over` must tag `helper.pr` before `worktree::attach_own` runs so
    /// finishing the review on merge does not remove the author's worktree.
    #[test]
    fn laid_over_does_not_attach_own_worktree_to_pr_review_helper() {
        use super::*;
        use crate::autoreview::{Part, Round, Tracked};
        use crate::model::{PartState, ReviewStage};
        const NOW: i64 = 1_800_000_000_000;
        let (tx, _rx) = channel();
        let mut e = Engine::new(Box::new(|_| {}), tx, Arc::default());
        let wt = "/r/app/.codealong/worktrees/calm-lark";
        let review_key = "codex:codex:rev-42";
        let worker_key = "antigravity:antigravity:worker-42";
        e.reviews.prs.insert(
            "acme/app#42".into(),
            Tracked {
                sessions: std::collections::BTreeMap::from([("codex".into(), review_key.into())]),
                rounds: vec![Round {
                    since: None,
                    head: "1111111".into(),
                    stage: ReviewStage::Kept,
                    at: NOW - 60_000,
                    ended_at: Some(NOW - 30_000),
                    comment: None,
                    note: None,
                    parts: vec![Part { state: PartState::Done, ..Part::asked("codex", Some(review_key.into()), None, NOW - 60_000) }],
                    sent: None,
                    submitted: None,
                    by_hand: false,
                    from: None,
                    diff_hash: None,
                    held: None,
                    reply_at: None,
                }],
                origin: None,
                ..Tracked::default()
            },
        );
        let review = Session { cwd: wt.into(), ..Session::new(Harness::Codex, "codex", "rev-42") };
        let worker = Session { cwd: wt.into(), ..Session::new(Harness::Antigravity, "antigravity", "worker-42") };
        let out = e.laid_over(vec![review, worker], NOW, &[], &Default::default(), &Default::default());
        let find = |k: &str| out.iter().find(|s| s.key == k).unwrap();
        assert_eq!(find(review_key).helper.as_ref().and_then(|h| h.pr.as_deref()), Some("acme/app#42"));
        assert_eq!(find(review_key).own_worktree, None, "PR review helper must not own author's worktree");
        assert_eq!(find(worker_key).own_worktree.as_deref(), Some(wt), "author session keeps own_worktree");
    }
}
