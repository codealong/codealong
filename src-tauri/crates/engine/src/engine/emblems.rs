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

/// Per-board cache for boundary emblem-kind and drawing-account lookups in `look_emblems`:
/// `qualifies` (which reads each account's sign-in file from disk) is asked at most once per
/// account, and `drawing_account_for_target` / `effective_emblem_kind*` at most once per distinct
/// target or account, however many bots, schedules and sessions (including archived ones) share it.
struct EmblemLookup<'a, F> {
    cfg: &'a Config,
    qualifies: F,
    qualified: std::cell::RefCell<HashMap<String, bool>>,
    draws: std::cell::RefCell<HashMap<String, bool>>,
    kinds: std::cell::RefCell<HashMap<String, config::EmblemKind>>,
    target_kinds: std::cell::RefCell<HashMap<String, config::EmblemKind>>,
}

impl<'a, F: Fn(&AccountCfg) -> bool> EmblemLookup<'a, F> {
    fn new(cfg: &'a Config, qualifies: F) -> Self {
        Self { cfg, qualifies, qualified: Default::default(), draws: Default::default(), kinds: Default::default(), target_kinds: Default::default() }
    }

    fn qualifies(&self, a: &AccountCfg) -> bool {
        if let Some(&ok) = self.qualified.borrow().get(&a.name) {
            return ok;
        }
        let ok = (self.qualifies)(a);
        self.qualified.borrow_mut().insert(a.name.clone(), ok);
        ok
    }

    fn can_draw(&self, target: &str) -> bool {
        let key = target.trim();
        if let Some(&ok) = self.draws.borrow().get(key) {
            return ok;
        }
        let ok = crate::harness::drawing_account_for_target(self.cfg, key, |a| self.qualifies(a)).is_some();
        self.draws.borrow_mut().insert(key.to_string(), ok);
        ok
    }

    fn kind_of(&self, account: &str) -> config::EmblemKind {
        let key = account.trim();
        if let Some(&kind) = self.kinds.borrow().get(key) {
            return kind;
        }
        let kind = crate::boundary::effective_emblem_kind(self.cfg, key);
        self.kinds.borrow_mut().insert(key.to_string(), kind);
        kind
    }

    fn kind_for_target(&self, target: &str) -> config::EmblemKind {
        let key = target.trim();
        if let Some(&kind) = self.target_kinds.borrow().get(key) {
            return kind;
        }
        let kind = crate::boundary::effective_emblem_kind_for_target(self.cfg, key);
        self.target_kinds.borrow_mut().insert(key.to_string(), kind);
        kind
    }
}

/// What one `look_emblems` pass over the board found to ask Jev for or draw.
struct EmblemPlan {
    took: bool,
    drawn_bots: bool,
    bot_faces: Vec<String>,
    wanting_emoji: Vec<String>,
    wanting_drawn: Vec<String>,
}

fn plan_emblems(
    emblems: &mut crate::emblems::Store,
    cfg: &Config,
    schedules: &crate::schedules::File,
    schedule_runs: &crate::schedules::Runs,
    board: &Board,
    now: i64,
    qualifies: impl Fn(&AccountCfg) -> bool,
) -> EmblemPlan {
    use crate::config::EmblemKind;
    let kind = cfg.emblems.kind;
    let lookup = EmblemLookup::new(cfg, qualifies);
    let bots: Vec<crate::emblems::Botted> = board
        .bots
        .iter()
        .map(|i| crate::emblems::Botted {
            id: &i.bot.id,
            sessions: board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.bot.as_ref().is_some_and(|b| b.id == i.bot.id)).map(|s| s.key.clone()).collect(),
            face: !i.bot.emoji.trim().is_empty() || i.bot.drawn.is_some(),
            // Its standing prompt goes to a drawing account allowed by every boundary its
            // sessions may start in.
            draw: i.bot.drawn.filter(|_| lookup.can_draw(&i.bot.account)),
        })
        .collect();
    let drawn_bots = bots.iter().any(|b| b.draw.is_some());
    let bot_faces = emblems.bots(&bots, now);
    // Those given one by hand show it whatever's on, and keep it while they're listed, whether
    // or not anything looks at them below.
    emblems.listed(board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).map(|s| s.key.as_str()), now);
    if kind == EmblemKind::Off {
        return EmblemPlan { took: false, drawn_bots, bot_faces, wanting_emoji: Vec::new(), wanting_drawn: Vec::new() };
    }
    emblems.heard(crate::schedules::machines::their_emblems(&board.machines, now).map(|(_, id, kept)| (id, kept)), crate::schedules::machines::picture_here, now);
    let mut own = crate::schedules::own_sessions(schedules, schedule_runs, board);
    let mut schedule_kinds: std::collections::HashMap<String, EmblemKind> = std::collections::HashMap::new();
    let scheduled: Vec<crate::emblems::Scheduled> = board
        .schedules
        .iter()
        .filter(|i| matches!(i.schedule.run.to, crate::schedules::To::New | crate::schedules::To::Thread))
        .map(|i| {
            let sessions = own.remove(&i.schedule.id).unwrap_or_default();
            let eff = lookup.kind_for_target(&i.schedule.run.account);
            let allowed = match eff {
                EmblemKind::Off => false,
                EmblemKind::Emoji => true,
                EmblemKind::Drawn => lookup.can_draw(&i.schedule.run.account),
            };
            schedule_kinds.insert(crate::emblems::schedule_key(&i.schedule.id), eff);
            let asks = allowed && crate::schedules::asks_emblem(i, &sessions, board, cfg, now, &crate::schedules::rule::Local);
            let project = i.worktree.as_deref().and_then(|id| board.lanes.iter().find(|l| l.id == id)).map_or("", |l| l.project.as_str());
            crate::emblems::Scheduled { id: &i.schedule.id, project, sessions, asks }
        })
        .collect();
    let took = emblems.inherit(&scheduled, now);
    let lookup = &lookup;
    let may = |l: &Lane, s: &Session, eff: EmblemKind| match eff {
        EmblemKind::Off => false,
        EmblemKind::Emoji => crate::decisions::of_session(cfg, &board.lanes, l, s).is_some(),
        EmblemKind::Drawn => lookup.can_draw(&s.account),
    };
    let may = &may;
    let sessions = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| {
        l.sessions.iter().filter_map(move |s| {
            if s.visitor.is_some() {
                return None;
            }
            let eff = lookup.kind_of(&s.account);
            may(l, s, eff).then_some((l.project.as_str(), s, eff))
        })
    });
    let (wanting_emoji, wanting_drawn) = emblems.look_by_kind(sessions, |k| schedule_kinds.get(k).copied().unwrap_or(kind), now);
    EmblemPlan { took, drawn_bots, bot_faces, wanting_emoji, wanting_drawn }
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
        let plan = plan_emblems(&mut self.emblems, &self.cfg, &self.schedules, &self.schedule_runs, board, now, |a| {
            crate::signin::current(a, now, crate::signin::Ask::Never).qualifies()
        });
        let boundary_draws = kind != EmblemKind::Off
            && self.cfg.boundaries.iter().any(|b| matches!(b.emblems.as_deref().map(str::trim), Some(v) if !v.is_empty() && v != "none" && v != "emoji"));
        if kind != EmblemKind::Drawn && !plan.drawn_bots && !boundary_draws {
            self.set_trouble(Trouble::Emblems, None);
        }
        if kind == EmblemKind::Off {
            if let Some(key) = plan.bot_faces.into_iter().next().filter(|_| self.emblems.can_draw(now)) {
                self.draw_emblem(board, key);
            }
            self.emblems.save(now);
            return false;
        }
        let mut asked = 0;
        for key in &plan.wanting_emoji {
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
        if let Some(key) = plan.bot_faces.into_iter().chain(plan.wanting_drawn).next().filter(|_| self.emblems.can_draw(now)) {
            self.draw_emblem(board, key);
        }
        self.emblems.save(now);
        plan.took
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn acct(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/tmp/emblem-test-{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn session(key: &str, account: &str, now: i64, archived: bool) -> Session {
        Session {
            account: account.into(),
            title: format!("Task {key}"),
            first_prompt: Some("Investigate the slow board compose".into()),
            last_activity: now,
            last_prompt_at: now,
            live: !archived,
            archived,
            ..crate::fixtures::session(key)
        }
    }

    /// `plan_emblems` runs on every compose, over every session on the board (archived ones too),
    /// every schedule and every bot. Checking whether a commercial boundary's drawing account
    /// qualifies reads its sign-in file from disk, so each account must be asked at most once per
    /// pass (never once per session), and non-commercial / outside accounts never asked at all.
    #[test]
    fn looking_at_many_boundary_sessions_asks_of_each_account_once() {
        use crate::config::{BoundaryCfg, EmblemKind, GroupMemberCfg, RoutingGroupCfg};
        const NOW: i64 = 1_700_000_000_000;

        let mut cfg = Config::default();
        cfg.emblems.kind = EmblemKind::Drawn;
        cfg.emblems.account = "codex-team".into();
        cfg.accounts = vec![acct("atlas", "claude"), acct("codex", "codex"), acct("kestrel-team", "claude"), acct("codex-team", "codex"), acct("northwind", "claude"), acct("northwind-codex", "codex")];
        cfg.boundaries = vec![
            BoundaryCfg { name: "authorized".into(), accounts: vec!["kestrel-team".into(), "codex-team".into()], require_commercial: true, decisions: Some("jev".into()), emblems: None, session_link: false },
            BoundaryCfg { name: "personal".into(), accounts: vec!["northwind".into(), "northwind-codex".into()], require_commercial: false, decisions: Some("jev".into()), emblems: None, session_link: false },
        ];
        let m = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "authorized".into(), members: vec![m("kestrel-team"), m("codex-team")], ..Default::default() }];

        let mut sessions: Vec<Session> = (0..12).map(|i| session(&format!("claude:kestrel-team:s{i}"), "kestrel-team", NOW - i * 1000, i >= 6)).collect();
        sessions.extend((0..6).map(|i| session(&format!("codex:codex-team:c{i}"), "codex-team", NOW - i * 1000, i >= 3)));
        sessions.extend((0..6).map(|i| session(&format!("claude:northwind:p{i}"), "northwind", NOW - i * 1000, false)));
        sessions.extend((0..6).map(|i| session(&format!("claude:atlas:o{i}"), "atlas", NOW - i * 1000, false)));

        let bots: Vec<crate::bots::Item> = ["authorized", "kestrel-team", "codex-team", "northwind"]
            .into_iter()
            .enumerate()
            .map(|(i, target)| crate::bots::Item {
                bot: crate::bots::Bot { id: format!("b{i}"), name: format!("Bot {i}"), prompt: "Watch builds".into(), account: target.into(), drawn: Some(NOW), ..Default::default() },
                ..Default::default()
            })
            .collect();
        let schedules: Vec<crate::schedules::Item> = ["authorized", "kestrel-team", "northwind", "atlas"]
            .into_iter()
            .enumerate()
            .map(|(i, target)| crate::schedules::Item {
                schedule: crate::schedules::Schedule {
                    id: format!("sched-{i}"),
                    name: format!("Check {i}"),
                    run: crate::schedules::Run { to: crate::schedules::To::New, account: target.into(), prompt: "Check status".into(), ..Default::default() },
                    ..Default::default()
                },
                ..Default::default()
            })
            .collect();
        let board = Board { lanes: vec![crate::fixtures::lane("/work", sessions)], bots, schedules, ..Board::default() };

        // 1. Commercial drawer qualifies: asked exactly once across all bots, schedules, and sessions.
        let mut store = crate::emblems::Store::default();
        let asked = RefCell::new(Vec::<String>::new());
        let plan_ok = plan_emblems(&mut store, &cfg, &crate::schedules::File::default(), &crate::schedules::Runs::default(), &board, NOW, |a| {
            asked.borrow_mut().push(a.name.clone());
            true
        });
        assert_eq!(*asked.borrow(), vec!["codex-team".to_string()], "asked once for the commercial boundary's drawer, never for non-commercial or outside accounts");
        assert!(plan_ok.wanting_drawn.iter().any(|k| k == "claude:kestrel-team:s0"));
        assert!(plan_ok.wanting_drawn.iter().any(|k| k == "claude:northwind:p0"));
        assert!(plan_ok.wanting_drawn.iter().any(|k| k == "claude:atlas:o0"));
        assert_eq!(plan_ok.bot_faces.len(), 4);

        // 2. Commercial drawer does not qualify: still asked only once, and boundary items are excluded.
        let mut store = crate::emblems::Store::default();
        asked.borrow_mut().clear();
        let plan_no = plan_emblems(&mut store, &cfg, &crate::schedules::File::default(), &crate::schedules::Runs::default(), &board, NOW, |a| {
            asked.borrow_mut().push(a.name.clone());
            false
        });
        assert_eq!(*asked.borrow(), vec!["codex-team".to_string()], "a failed verification is still asked once, not re-asked per session or fallback");
        assert!(!plan_no.wanting_drawn.iter().any(|k| k.starts_with("claude:kestrel-team:") || k.starts_with("codex:codex-team:")));
        assert!(plan_no.wanting_drawn.iter().any(|k| k == "claude:northwind:p0"), "non-commercial boundary still draws");
        assert!(plan_no.wanting_drawn.iter().any(|k| k == "claude:atlas:o0"), "outside boundary still draws");
        assert_eq!(plan_no.bot_faces, vec!["bot:b3".to_string()], "only the non-commercial bot draws");
    }
}
