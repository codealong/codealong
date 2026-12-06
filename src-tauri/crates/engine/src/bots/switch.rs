//! A bot's session that its account's usage limit stopped, moved to another account of the bot's
//! routing group once you say so (asked 2026-12-05). Codealong proposes the move as a session asking
//! to move would (agentmove.rs, its card in every window and on your phone), saying which account
//! and why; Move carries it over (the whole conversation, Claude Code to Claude Code), Deny keeps it
//! where it is until its account is refused again. Never to an account outside its group (Auto's,
//! for a bot on Auto), nor across a boundary group; a bot on one account has nowhere to go. Until
//! you answer, its session waits on you, so what's sent to it waits, as it does while its account
//! is out. The board's own suggestion for a session a limit stopped (start.rs `limit_moves`) keeps
//! to the group too (`in_group`).

use std::path::Path;

use crate::agentmove::{self, MoveRequest};
use crate::config::{self, AccountCfg, Config};
use crate::model::{Board, Status};

use super::Bot;

/// Whether `account` is in the group `bot` starts its sessions from: the routing group its account
/// names, or Auto's (`[routing] auto`, or `project`'s `default`), every account when Auto has none.
/// A bot on one account has no group.
pub fn in_group(cfg: &Config, bot: &Bot, project: Option<&str>, account: &str) -> bool {
    let named = bot.account.trim();
    let auto = named.is_empty() || named == "auto";
    let name = if auto { config::auto_group(cfg, project) } else { named };
    if name.is_empty() {
        return auto;
    }
    cfg.routing.groups.iter().find(|g| g.name == name).is_some_and(|g| g.members.is_empty() || g.members.iter().any(|m| m.account.trim() == account))
}

/// Whether the session `key`'s bot may go on at account `to`: it's a bot's, and `to` is in its
/// group (`in_group`), as when you allow a move proposed for it.
pub fn may_go(board: &Board, cfg: &Config, key: &str, to: &str) -> bool {
    board.bots.iter().find(|i| i.session.as_deref() == Some(key)).is_some_and(|i| in_group(cfg, &i.bot, i.project.as_deref(), to))
}

/// Whether a session of bot `of` (none for a session that isn't a bot's) may go on at account `to`,
/// for the suggestion on a session a limit stopped (start.rs `limit_moves`): any account for one
/// that isn't a bot's, else only one in its bot's group, Auto's for its project (`project_of`, by
/// the bot's id). A bot no longer in `bots` goes anywhere, as any session.
pub fn keeps_to_group(cfg: &Config, bots: &[Bot], project_of: impl Fn(&str) -> Option<String>, of: Option<&crate::model::SessionBot>, to: &str) -> bool {
    match of.and_then(|b| bots.iter().find(|x| x.id == b.id)) {
        Some(bot) => in_group(cfg, bot, project_of(&bot.id).as_deref(), to),
        None => true,
    }
}

/// The moves to put to you now: for each bot whose session a usage limit stopped (its own record
/// of it, whatever model it was on, and whether or not its harness said when it lifts), the
/// account of its group with room that the group would start on now, its own harness first, where
/// the conversation goes whole. None for a limit that has lifted, a session a move waits for
/// already (`asked`), one you turned down a move for since it was stopped (`declined`), one at
/// work, or a bot with nowhere in its group to go. `qualifies` says whether an account's sign-in
/// qualifies for a boundary group now.
pub fn proposals(board: &Board, cfg: &Config, now: i64, asked: impl Fn(&str) -> bool, declined: impl Fn(&str) -> Option<i64>, qualifies: impl Fn(&AccountCfg) -> bool) -> Vec<MoveRequest> {
    board
        .bots
        .iter()
        .filter_map(|item| {
            let key = item.session.as_deref()?;
            let (_, s) = board.session(key)?;
            let limit = s.limit.as_ref()?;
            if limit.resets_at.is_some_and(|at| at <= now) || asked(key) || declined(key).is_some_and(|at| at >= limit.at) || s.archived || s.status == Status::Working {
                return None;
            }
            let bot = &item.bot;
            let source = cfg.accounts.iter().find(|a| a.name == s.account)?;
            let project = item.project.as_deref();
            let group = if bot.account.trim().is_empty() { "auto" } else { bot.account.trim() };
            // Only to one with room for what it would run, never to one out too: a group with none
            // to spare picks one anyway, for a start that waits.
            let roomy = |a: &AccountCfg, model: Option<&str>| {
                crate::exhausted::check(board, cfg, &a.name, model, now).is_none() && !board.usage.iter().any(|u| u.account == a.name && (u.needs_sign_in || crate::start::near_limit(u, model, a.usage_cap)))
            };
            let fits = |a: &AccountCfg, same: bool| a.name != source.name && (!same || a.harness == source.harness) && roomy(a, bot.model.as_deref()) && in_group(cfg, bot, project, &a.name) && crate::boundary::may_send(cfg, &source.name, &a.name, qualifies(a));
            let pick = |same: bool| {
                let p = crate::start::resolve_group(cfg, Some(board), group, project, &[], bot.model.as_deref(), None, false, now, |a| fits(a, same))?.ok()?;
                let a = cfg.accounts.iter().find(|a| a.name == p.account)?;
                roomy(a, p.model.as_deref().or(bot.model.as_deref())).then_some((p, a))
            };
            let (picked, target) = pick(true).or_else(|| pick(false))?;
            let target_harness = crate::harness::of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str()).to_string();
            let ask = crate::handoff::Ask { account: target.name.clone(), model: picked.model.clone(), effort: picked.effort.clone(), place: bot.place, ..Default::default() };
            let native = crate::handoff::uses_native_move(s, target, &ask);
            let (id, _) = agentmove::new_id();
            let mut req = MoveRequest {
                id,
                session: key.to_string(),
                source_account: source.name.clone(),
                target_account: target.name.clone(),
                target_harness,
                model: picked.model,
                effort: picked.effort,
                place: bot.place,
                native,
                needs_confirm: true,
                at: now,
                until: limit.resets_at,
                ..MoveRequest::default()
            };
            let place = agentmove::resolved_place(s, target, &req, native);
            req.escalates = agentmove::escalates_to(s, source, target, Path::new(&s.cwd), place);
            let among = if group == "auto" { "Auto".to_string() } else { format!("the group {group}") };
            let noun = crate::exhausted::limit_noun(limit.meter.as_deref());
            let lifts = limit.resets_at.map(|at| format!(", which lifts in {}", crate::exhausted::in_words(at - now))).unwrap_or_default();
            req.why = Some(format!("{} is at its {noun}{lifts}, and {} has room, in {among}", source.name, target.name));
            Some(req)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, RoutingGroupCfg};
    use crate::model::{Harness, Session, SessionLimit};

    const NOW: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/Users/me/.{name}"), command: Some(name.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn cfg() -> Config {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("claude", "claude"), account("claude2", "claude"), account("claude3", "claude"), account("codex", "codex")], ..Config::default() };
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "schedules".into(), members: vec![member("claude2"), member("claude3"), member("codex")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "lone".into(), members: vec![member("claude2")], ..RoutingGroupCfg::default() },
        ];
        cfg
    }

    /// A bot on `account` whose session `claude:claude2:s` a limit stopped, refused `at`.
    fn board(account: &str, at: i64) -> Board {
        let limit = SessionLimit { meter: Some("session".into()), resets_at: Some(NOW + 2 * HOUR), at, ..Default::default() };
        let s = Session { key: "claude:claude2:s".into(), status: Status::Error, last_activity: at, limit: Some(limit), cwd: "/r".into(), ..Session::new(Harness::Claude, "claude2", "s") };
        let bot = Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: account.into(), ..Bot::default() };
        Board { lanes: vec![crate::fixtures::lane("/r", vec![s])], bots: vec![super::super::Item { bot, session: Some("claude:claude2:s".into()), ..Default::default() }], ..Board::default() }
    }

    fn proposed(cfg: &Config, board: &Board, asked: bool, declined: Option<i64>) -> Vec<MoveRequest> {
        proposals(board, cfg, NOW, |_| asked, |_| declined, |_| true)
    }

    /// Its session is put to you to move to another account of its group, its own harness first,
    /// saying why, until the limit lifts.
    #[test]
    fn a_bots_session_at_its_limit_is_proposed_a_move_within_its_group() {
        let (cfg, board) = (cfg(), board("schedules", NOW - 60_000));
        let reqs = proposed(&cfg, &board, false, None);
        assert_eq!(reqs.len(), 1);
        let r = &reqs[0];
        assert_eq!((r.session.as_str(), r.source_account.as_str(), r.target_account.as_str(), r.needs_confirm, r.until), ("claude:claude2:s", "claude2", "claude3", true, Some(NOW + 2 * HOUR)));
        let why = r.why.as_deref().unwrap_or_default();
        assert!(why.starts_with("claude2 is at its ") && why.contains("claude3 has room, in the group schedules"), "{why}");
        assert!(r.label().starts_with("Move to claude3") && r.label().contains(why), "{}", r.label());
        assert!(agentmove::is_id(&r.id));
    }

    /// Nothing is put to you twice, nor again once you've turned it down, until its account is
    /// refused after that; nor for a limit that has lifted, nor with nowhere in its group to go.
    #[test]
    fn a_move_is_proposed_once_and_never_outside_its_group() {
        let cfg = cfg();
        let b = board("schedules", NOW - 60_000);
        assert!(proposed(&cfg, &b, true, None).is_empty(), "one waits already");
        assert!(proposed(&cfg, &b, false, Some(NOW - 30_000)).is_empty(), "turned down since");
        assert_eq!(proposed(&cfg, &b, false, Some(NOW - 120_000)).len(), 1, "refused again since");
        // A group of its account alone, or one account, has nowhere to go.
        assert!(proposed(&cfg, &board("lone", NOW - 60_000), false, None).is_empty());
        assert!(proposed(&cfg, &board("claude2", NOW - 60_000), false, None).is_empty());
        // The other Claude account out too, it goes to the group's other harness.
        let mut out = b.clone();
        let limit = SessionLimit { meter: Some("session".into()), resets_at: Some(NOW + HOUR), at: NOW - 10_000, ..Default::default() };
        out.lanes[0].sessions.push(Session { status: Status::Error, last_activity: NOW - 10_000, limit: Some(limit), ..Session::new(Harness::Claude, "claude3", "t") });
        assert_eq!(proposed(&cfg, &out, false, None).iter().map(|r| r.target_account.as_str()).collect::<Vec<_>>(), vec!["codex"]);
        // Lifted, it goes on where it is.
        let mut lifted = b.clone();
        lifted.lanes[0].sessions[0].limit.as_mut().unwrap().resets_at = Some(NOW - 1);
        assert!(proposed(&cfg, &lifted, false, None).is_empty());
    }

    /// Only to an account with room for what it would run: a capped member of its own harness gives
    /// way to the group's other harness, and with none to spare nothing is proposed. A limit whose
    /// harness didn't say when it lifts is proposed all the same.
    #[test]
    fn a_move_goes_only_where_there_is_room() {
        let cfg = cfg();
        let meter = |percent: f64| crate::model::Meter { key: "session".into(), label: "session".into(), window: "session".into(), percent, resets_at: None, severity: crate::model::Severity::Normal, model: None };
        let usage = |account: &str, harness: Harness, percent: f64| crate::model::Usage {
            account: account.into(),
            harness,
            plan: None,
            meters: vec![meter(percent)],
            as_of: Some(NOW),
            error: None,
            needs_sign_in: false,
            loading: false,
            no_limits: false,
            preferred: false,
            rate_limited: false,
            extra_usable: None,
            signed_in_as: None,
        };
        let mut capped = board("schedules", NOW - 60_000);
        capped.usage = vec![usage("claude3", Harness::Claude, 99.0), usage("codex", Harness::Codex, 10.0)];
        assert_eq!(proposed(&cfg, &capped, false, None).iter().map(|r| r.target_account.as_str()).collect::<Vec<_>>(), vec!["codex"]);
        capped.usage = vec![usage("claude3", Harness::Claude, 99.0), usage("codex", Harness::Codex, 99.0)];
        assert!(proposed(&cfg, &capped, false, None).is_empty(), "none to spare");
        let mut unknown = board("schedules", NOW - 60_000);
        unknown.lanes[0].sessions[0].limit.as_mut().unwrap().resets_at = None;
        let reqs = proposed(&cfg, &unknown, false, None);
        assert_eq!((reqs.len(), reqs[0].until), (1, None));
        assert!(!reqs[0].why.as_deref().unwrap_or_default().contains("lifts in"), "{:?}", reqs[0].why);
        // Allowed, it goes only where its bot still may.
        assert!(may_go(&unknown, &cfg, "claude:claude2:s", "claude3") && !may_go(&unknown, &cfg, "claude:claude2:s", "claude") && !may_go(&unknown, &cfg, "claude:claude:x", "claude3"));
    }

    /// The suggestion on a session a limit stopped keeps to its bot's group, an Auto bot's being
    /// its project's; any other session goes anywhere.
    #[test]
    fn the_limit_cards_suggestion_keeps_to_the_bots_group() {
        let mut cfg = cfg();
        cfg.projects = vec![crate::config::ProjectCfg { name: "Northwind".into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: Some("lone".into()), decisions: None, routing_prompt: None }];
        let bots = vec![Bot { id: "b-auto".into(), account: String::new(), ..Bot::default() }];
        let of = |id: &str| Some(crate::model::SessionBot { id: id.into(), ..Default::default() });
        let in_northwind = |_: &str| Some("Northwind".to_string());
        assert!(keeps_to_group(&cfg, &bots, in_northwind, of("b-auto").as_ref(), "claude2"));
        assert!(!keeps_to_group(&cfg, &bots, in_northwind, of("b-auto").as_ref(), "claude3"), "Auto's group for its project");
        assert!(keeps_to_group(&cfg, &bots, |_| None, of("b-auto").as_ref(), "claude3"), "no Auto group of its own: every account");
        assert!(keeps_to_group(&cfg, &bots, in_northwind, None, "claude3"), "not a bot's");
    }

    /// A bot's group: its routing group's members, every account where it names none; Auto's for a
    /// bot on Auto; none for a bot on one account.
    #[test]
    fn a_bots_group_is_its_routing_groups_or_autos() {
        let mut cfg = cfg();
        let on = |account: &str| Bot { account: account.into(), ..Bot::default() };
        assert!(in_group(&cfg, &on("schedules"), None, "claude3") && !in_group(&cfg, &on("schedules"), None, "claude"));
        assert!(!in_group(&cfg, &on("claude2"), None, "claude3"), "one account is no group");
        assert!(in_group(&cfg, &on(""), None, "claude"), "Auto with no group of its own is every account");
        cfg.routing.auto = "lone".into();
        assert!(in_group(&cfg, &on(""), None, "claude2") && !in_group(&cfg, &on("auto"), None, "claude"));
    }
}
