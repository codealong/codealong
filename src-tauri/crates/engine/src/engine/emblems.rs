//! Giving this Mac's sessions and schedules their emblems (emblems.rs), of the kind `[emblems]`
//! has on (and each boundary's `emblems` override): asking a decision model for the emoji of each
//! that has none (`look_emblems`, its answer coming back through engine/jevasks.rs `on_jev`), or
//! drawing the newest that has no picture, one at a time, on a background thread (`draw_emblem`,
//! `on_emblem_drawn`), picking a qualifying drawing account inside the session's boundary where
//! needed. And those given by hand (`codealong session emblem`): set or put back
//! (`on_give_emblem`), or drawn now as asked (`draw_given`, `on_given_drawn`), whoever asked
//! waiting on it.

use super::*;

/// The decision model that may pick an emblem's emoji (emblems.rs `subject`): a session's
/// (decisions.rs `of_session`), or a schedule's, as any of the sessions it may start would be:
/// on whatever account its account, routing group or Auto may land on, in the project it keeps
/// watch over (an orchestrator's; All projects' is every one) or its worktree's
/// (decisions.rs `for_start`).
fn emblem_decider(cfg: &Config, board: &Board, key: &str) -> Option<crate::decisions::Decider> {
    if let Some((lane, s)) = crate::decisions::own_row(&board.lanes, key) {
        return crate::decisions::of_session(cfg, &board.lanes, lane, s);
    }
    let i = board.schedules.iter().find(|i| crate::emblems::schedule_key(&i.schedule.id) == key)?;
    let projects: Vec<Option<&str>> = match &i.schedule.orchestrates {
        Some(o) if o.project.is_some() => vec![o.project.as_deref()],
        Some(_) => std::iter::once(None).chain(cfg.projects.iter().map(|p| Some(p.name.as_str()))).collect(),
        // A folder the board no longer has could be any project's: none is asked.
        None if !i.schedule.run.folder.trim().is_empty() => vec![Some(crate::schedules::place(&i.schedule, board)?.project.as_str())],
        None => vec![None],
    };
    crate::decisions::for_start(cfg, &i.schedule.run.account, &projects)
}

/// The account, routing group, or Auto target whose boundary governs who may draw `key`: a
/// schedule's `run.account`, a bot's `account`, or a session's `account`.
fn target_of<'a>(board: &'a Board, key: &str) -> Option<&'a str> {
    if let Some(id) = key.strip_prefix("schedule:") {
        return board.schedules.iter().find(|i| i.schedule.id == id).map(|i| i.schedule.run.account.as_str());
    }
    if let Some(id) = key.strip_prefix("bot:") {
        return board.bots.iter().find(|i| i.bot.id == id).map(|i| i.bot.account.as_str());
    }
    board.session(key).map(|(_, s)| s.account.as_str())
}

impl Engine {
    /// Gives this Mac's current sessions emblems of the kind that's on (emblems.rs): asks Jev
    /// for the emoji of each that has none, at most a few new questions per board as for
    /// insights, or starts drawing the newest that has no picture, one at a time, the bots' faces
    /// and then the schedules before them, whose sessions take theirs. A bot's face is drawn
    /// whatever kind is on. Another Mac's sessions come with the emblems that Mac gave them. True
    /// when a session took its schedule's, which the board doesn't show yet.
    pub(super) fn look_emblems(&mut self, board: &Board) -> bool {
        use crate::config::EmblemKind;
        const PER_BOARD: usize = 20;
        let kind = self.cfg.emblems.kind;
        if self.passing {
            return false;
        }
        let now = now_ms();
        // A session's only where what it said may go: to the decision model its project or
        // boundary lets read it (decisions.rs), and drawn only by an account inside its boundary
        // (boundary.rs); a bot's standing prompt as its account's would be.
        let qualifies = |a: &config::AccountCfg| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies();
        let bots: Vec<crate::emblems::Botted> = board
            .bots
            .iter()
            .map(|i| crate::emblems::Botted {
                id: &i.bot.id,
                sessions: board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.bot.as_ref().is_some_and(|b| b.id == i.bot.id)).map(|s| s.key.clone()).collect(),
                face: !i.bot.emoji.trim().is_empty() || i.bot.drawn.is_some(),
                // Its standing prompt goes to a drawing account allowed by every boundary its
                // sessions may start in.
                draw: i.bot.drawn.filter(|_| crate::harness::drawing_account_for_target(&self.cfg, &i.bot.account, &qualifies).is_some()),
            })
            .collect();
        let drawn_bots = bots.iter().any(|b| b.draw.is_some());
        let bot_faces = self.emblems.bots(&bots, now);
        let boundary_draws = kind != EmblemKind::Off
            && self.cfg.boundaries.iter().any(|b| matches!(b.emblems.as_deref().map(str::trim), Some(v) if !v.is_empty() && v != "none" && v != "emoji"));
        if kind != EmblemKind::Drawn && !drawn_bots && !boundary_draws {
            self.set_trouble(Trouble::Emblems, None);
        }
        // Those given one by hand show it whatever's on, and keep it while they're listed, whether
        // or not anything looks at them below.
        self.emblems.listed(board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).map(|s| s.key.as_str()), now);
        if kind == EmblemKind::Off {
            if let Some(key) = bot_faces.into_iter().next().filter(|_| self.emblems.can_draw(now)) {
                self.draw_emblem(board, key);
            }
            self.emblems.save(now);
            return false;
        }
        self.emblems.heard(crate::schedules::machines::their_emblems(&board.machines, now).map(|(_, id, kept)| (id, kept)), crate::schedules::machines::picture_here, now);
        let mut own = crate::schedules::own_sessions(&self.schedules, &self.schedule_runs, board);
        let mut schedule_kinds: std::collections::HashMap<String, EmblemKind> = std::collections::HashMap::new();
        let cfg = &self.cfg;
        let scheduled: Vec<crate::emblems::Scheduled> = board
            .schedules
            .iter()
            .filter(|i| matches!(i.schedule.run.to, crate::schedules::To::New | crate::schedules::To::Thread))
            .map(|i| {
                let sessions = own.remove(&i.schedule.id).unwrap_or_default();
                let eff = crate::boundary::effective_emblem_kind_for_target(cfg, &i.schedule.run.account);
                let allowed = match eff {
                    EmblemKind::Off => false,
                    EmblemKind::Emoji => true,
                    EmblemKind::Drawn => crate::harness::drawing_account_for_target(cfg, &i.schedule.run.account, &qualifies).is_some(),
                };
                schedule_kinds.insert(crate::emblems::schedule_key(&i.schedule.id), eff);
                let asks = allowed && crate::schedules::asks_emblem(i, &sessions, board, cfg, now, &crate::schedules::rule::Local);
                let project = i.worktree.as_deref().and_then(|id| board.lanes.iter().find(|l| l.id == id)).map_or("", |l| l.project.as_str());
                crate::emblems::Scheduled { id: &i.schedule.id, project, sessions, asks }
            })
            .collect();
        let took = self.emblems.inherit(&scheduled, now);
        let may = |l: &Lane, s: &Session, eff: EmblemKind| match eff {
            EmblemKind::Off => false,
            EmblemKind::Emoji => crate::decisions::of_session(cfg, &board.lanes, l, s).is_some(),
            EmblemKind::Drawn => crate::harness::drawing_account_for_target(cfg, &s.account, &qualifies).is_some(),
        };
        let sessions = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| {
            l.sessions.iter().filter_map(move |s| {
                if s.visitor.is_some() {
                    return None;
                }
                let eff = crate::boundary::effective_emblem_kind(cfg, &s.account);
                may(l, s, eff).then_some((l.project.as_str(), s, eff))
            })
        });
        let (wanting_emoji, wanting_drawn) = self.emblems.look_by_kind(sessions, |k| schedule_kinds.get(k).copied().unwrap_or(kind), now);
        let mut asked = 0;
        for key in &wanting_emoji {
            let id = format!("emblem:{key}");
            if asked >= PER_BOARD {
                break;
            }
            let Some(subject) = crate::emblems::subject(board, key).filter(|_| !self.jev_pending.contains(&id)) else { continue };
            let Some(decider) = emblem_decider(&self.cfg, board, key) else { continue };
            let body = crate::emblems::emoji_request(subject, decider.model());
            self.ask_jev(jev::Feature::Emblems, decider, id, body);
            asked += 1;
        }
        if let Some(key) = bot_faces.into_iter().chain(wanting_drawn).next().filter(|_| self.emblems.can_draw(now)) {
            self.draw_emblem(board, key);
        }
        self.emblems.save(now);
        took
    }

    /// Starts drawing a session's, schedule's, or bot's emblem on the account allowed to draw for
    /// it, on a background thread (emblems.rs `draw`).
    fn draw_emblem(&mut self, board: &Board, key: String) {
        let Some(subject) = crate::emblems::subject(board, &key) else { return };
        let Some(target) = target_of(board, &key) else { return };
        let now = now_ms();
        let account = crate::harness::drawing_account_for_target(&self.cfg, target, |a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies()).cloned();
        let Some(account) = account else {
            if crate::harness::drawing_account(&self.cfg).is_none() {
                self.set_trouble(Trouble::Emblems, Some("No account can draw emblems: add a Codex account in Settings › Accounts, or have a decision model pick emoji in Settings › Appearance.".into()));
            }
            return;
        };
        let prompt = crate::emblems::draw_prompt(subject, &self.emblems.taken(&key, config::EmblemKind::Drawn), &self.cfg.emblems.prompt);
        self.emblems.start_drawing(key.clone(), now);
        let side = crate::emblems::side_of(&key);
        let tx = self.tx.clone();
        // `on_emblem_drawn` hears that it's over however it ends, so the next one can start.
        throttle::background(
            "codealong-emblem",
            move || crate::emblems::draw(&account, &crate::emblems::drawing_dir(), &prompt, side).map_err(crate::util::words),
            move |drawn| {
                let _ = tx.send(Msg::EmblemDrawn(key, drawn.unwrap_or_else(|| Err("The drawing stopped partway.".into()))));
            },
        );
    }

    pub(super) fn on_emblem_drawn(&mut self, key: &str, drawn: std::result::Result<(String, String), String>) {
        let now = now_ms();
        match drawn {
            Ok((picture, name)) => {
                self.emblems.drawn(key, picture, name, now);
                self.set_trouble(Trouble::Emblems, None);
            }
            Err(why) => {
                self.emblems.draw_failed(key, now);
                self.set_trouble(Trouble::Emblems, Some(why));
            }
        }
        self.mark_dirty("an emblem drawn");
        self.emblems.save(now);
    }

    /// A session is given an emblem by hand, or has the one Codealong gives it back (`Store::give`).
    pub(super) fn on_give_emblem(&mut self, key: &str, given: Option<crate::emblems::Given>) {
        let now = now_ms();
        if self.emblems.give(key, given, now) {
            self.emblems.save(now);
            self.publish_for("an emblem given");
        }
    }

    /// Starts drawing a session's emblem as asked by hand (`codealong session emblem --draw`), of
    /// `words`, or with none of the words it was last drawn as, else of what it works on, as one
    /// drawn for it would be. Draws on an account allowed by the session's boundary (boundary.rs
    /// `drawing_account_for_target_with`). `reply` hears how it went, however it ends.
    pub(super) fn draw_given(&mut self, key: String, words: Option<String>, reply: std::sync::mpsc::Sender<std::result::Result<i64, String>>) {
        let session = self.published.read().ok().and_then(|p| p.board.session(&key).map(|(_, s)| s.clone()));
        let Some(s) = session else {
            let _ = reply.send(Err("Codealong doesn't list that session.".into()));
            return;
        };
        let now = now_ms();
        let account = crate::harness::drawing_account_for_target(&self.cfg, &s.account, |a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies()).cloned();
        let Some(account) = account else {
            let why = match crate::boundary::group_of(&self.cfg, &s.account) {
                Some(b) => format!("No qualifying drawing account is allowed in the boundary {} for “{}”.", b.name.trim(), s.title),
                None => "No account can draw: add a Codex or Antigravity account in Settings › Accounts.".into(),
            };
            let _ = reply.send(Err(why));
            return;
        };
        let words = crate::emblems::worded(words.as_deref()).map(str::to_string).or_else(|| self.emblems.given(&key).and_then(|g| g.asked.clone()));
        let subject = crate::emblems::Subject::from(&s).asked(words.as_deref());
        let prompt = crate::emblems::draw_prompt(subject, &self.emblems.taken(&key, config::EmblemKind::Drawn), &self.cfg.emblems.prompt);
        let tx = self.tx.clone();
        throttle::background(
            "codealong-emblem-by-hand",
            move || crate::emblems::draw_by_hand(&account, &prompt, crate::emblems::PICTURE_PX).map_err(crate::util::words),
            move |drawn| {
                let _ = tx.send(Msg::GivenDrawn(key, words, drawn.unwrap_or_else(|| Err("The drawing stopped partway.".into())), reply));
            },
        );
    }

    /// A picture drawn by hand for a session is its emblem, given (`Store::give`), with the words it
    /// was drawn as; or why it wasn't, to whoever asked.
    pub(super) fn on_given_drawn(&mut self, key: &str, words: Option<String>, drawn: std::result::Result<(String, String), String>, reply: std::sync::mpsc::Sender<std::result::Result<i64, String>>) {
        let answer = drawn.map(|(picture, name)| {
            self.on_give_emblem(key, Some(crate::emblems::Given { emoji: None, picture: Some(picture), name, asked: words }));
            self.published_at()
        });
        let _ = reply.send(answer);
    }

    /// A picture picked for a bot in its settings is its face (`Store::chosen`).
    pub(super) fn on_bot_face(&mut self, id: &str, face: crate::emblems::DrawnFace) {
        let now = now_ms();
        self.emblems.chosen(&crate::emblems::bot_key(id), face, now);
        self.mark_dirty("a bot's face");
        self.emblems.save(now);
    }

    /// The emoji Jev ranked for a session's emblem.
    pub(super) fn on_emblem(&mut self, key: &str, answer: std::result::Result<serde_json::Value, String>) {
        let now = now_ms();
        match answer {
            Ok(response) if self.emblems.answered_emoji(key, &jev::choice(&response, "emoji"), now) => {
                self.emblems.save(now);
                self.mark_dirty("an emblem's emoji");
            }
            Ok(_) => {}
            Err(_) => self.emblems.failed(key, now),
        }
    }
}
