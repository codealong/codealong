//! Giving this Mac's sessions and schedules their emblems (emblems.rs), of the kind `[emblems]`
//! has on: asking a decision model for the emoji of each that has none (`look_emblems`, its
//! answer coming back through engine/jevasks.rs `on_jev`), or drawing the newest that has no
//! picture, one at a time, on a background thread (`draw_emblem`, `on_emblem_drawn`).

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
        // boundary group lets read it (decisions.rs), and drawn only by an account inside its
        // boundary group (boundary.rs); a bot's standing prompt as its account's would be.
        let drawer = crate::harness::drawing_account(&self.cfg).map(|a| a.name.clone()).unwrap_or_default();
        let drawer_qualifies = crate::harness::drawing_account(&self.cfg).is_some_and(|a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies());
        let cfg = &self.cfg;
        let bots: Vec<crate::emblems::Botted> = board
            .bots
            .iter()
            .map(|i| crate::emblems::Botted {
                id: &i.bot.id,
                sessions: board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.bot.as_ref().is_some_and(|b| b.id == i.bot.id)).map(|s| s.key.clone()).collect(),
                face: !i.bot.emoji.trim().is_empty() || i.bot.drawn.is_some(),
                // Its standing prompt goes to the drawing account where every account its sessions
                // may start on would let it.
                draw: i.bot.drawn.filter(|_| crate::boundary::reads_for(cfg, &i.bot.account, &drawer, drawer_qualifies)),
            })
            .collect();
        let drawn_bots = bots.iter().any(|b| b.draw.is_some());
        let bot_faces = self.emblems.bots(&bots, now);
        if kind != EmblemKind::Drawn && !drawn_bots {
            self.set_trouble(Trouble::Emblems, None);
        }
        if kind == EmblemKind::Off {
            if let Some(key) = bot_faces.into_iter().next().filter(|_| self.emblems.can_draw(now)) {
                self.draw_emblem(board, key);
            }
            self.emblems.save(now);
            return false;
        }
        self.emblems.heard(crate::schedules::machines::their_emblems(&board.machines, now).map(|(_, id, kept)| (id, kept)), crate::schedules::machines::picture_here, now);
        let mut own = crate::schedules::own_sessions(&self.schedules, &self.schedule_runs, board);
        let scheduled: Vec<crate::emblems::Scheduled> = board
            .schedules
            .iter()
            .filter(|i| matches!(i.schedule.run.to, crate::schedules::To::New | crate::schedules::To::Thread))
            .map(|i| {
                let sessions = own.remove(&i.schedule.id).unwrap_or_default();
                let asks = crate::schedules::asks_emblem(i, &sessions, board, &self.cfg, now, &crate::schedules::rule::Local);
                let project = i.worktree.as_deref().and_then(|id| board.lanes.iter().find(|l| l.id == id)).map_or("", |l| l.project.as_str());
                crate::emblems::Scheduled { id: &i.schedule.id, project, sessions, asks }
            })
            .collect();
        let took = self.emblems.inherit(&scheduled, now);
        let cfg = &self.cfg;
        let drawer_may = |account: &str| crate::boundary::group_of(cfg, account).is_none_or(|g| drawer_qualifies && crate::boundary::stays_inside(cfg, g, &drawer));
        let may = move |l: &Lane, s: &Session| match kind {
            EmblemKind::Emoji => crate::decisions::of_session(cfg, &board.lanes, l, s).is_some(),
            _ => drawer_may(&s.account),
        };
        let may = &may;
        let sessions = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(move |l| l.sessions.iter().filter(move |s| s.visitor.is_none() && may(l, s)).map(move |s| (l.project.as_str(), s)));
        let wanting = self.emblems.look(sessions, kind, now);
        if kind == EmblemKind::Emoji {
            let mut asked = 0;
            for key in &wanting {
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
        }
        let drawing = if kind == EmblemKind::Drawn { wanting } else { Vec::new() };
        if let Some(key) = bot_faces.into_iter().chain(drawing).next().filter(|_| self.emblems.can_draw(now)) {
            self.draw_emblem(board, key);
        }
        self.emblems.save(now);
        took
    }

    /// Starts drawing a session's or a schedule's emblem on the account that draws them, on a
    /// background thread (emblems.rs `draw`).
    fn draw_emblem(&mut self, board: &Board, key: String) {
        let Some(subject) = crate::emblems::subject(board, &key) else { return };
        let Some(account) = crate::harness::drawing_account(&self.cfg).cloned() else {
            self.set_trouble(Trouble::Emblems, Some("No account can draw emblems: add a Codex account in Settings › Accounts, or have Jev pick emoji in Settings › Appearance.".into()));
            return;
        };
        let prompt = crate::emblems::draw_prompt(subject, &self.emblems.taken(&key, config::EmblemKind::Drawn), &self.cfg.emblems.prompt);
        self.emblems.start_drawing(key.clone(), now_ms());
        let tx = self.tx.clone();
        // `on_emblem_drawn` hears that it's over however it ends, so the next one can start.
        throttle::background(
            "codealong-emblem",
            move || crate::emblems::draw(&account, &crate::emblems::drawing_dir(), &prompt).map_err(crate::util::words),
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
