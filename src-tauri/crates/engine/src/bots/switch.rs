//! A bot's session that its account's usage limit stopped, moved to another account of the bot's
//! routing group once you say so (asked 2026-12-05). Codealong proposes the move as a session asking
//! to move would (agentmove.rs, its card in every window and on your phone), saying which account
//! and why; Move carries it over (the whole conversation, Claude Code to Claude Code), Deny keeps it
//! where it is until its account is refused again. Never to an account outside its group (Auto's,
//! for a bot on Auto), nor across a boundary group; a bot on one account has nowhere to go. Until
//! you answer, its session waits on you, so what's sent to it waits, as it does while its account
//! is out. The board's own suggestion for a session a limit stopped (start.rs `limit_moves`) keeps
//! to the group too (`in_group`).
//!
//! Nobody answers at night, and a bot's alerts waited hours behind the question, so one left
//! unanswered for half an hour, with this machine locked, is the bot's to make (asked 2026-12-11:
//! "within its own account group"): it moves itself to an account of its group with room that
//! takes the whole conversation and skips no permission prompt it has, on its own side of any
//! boundary group (`moves_itself`), and its conversation says so (`moved_itself_note`). With
//! nowhere like that to go it's still asked.
//!
//! An account signed out stops a bot's session as well, and nothing goes on there until somebody
//! signs in: one stayed on such an account for five hours, woken about 15 times. So once the
//! account itself reads signed out (`signed_out_since`, agentmove.rs `leave_signed_out`), the
//! session moves itself the same way, without asking first and whether or not you're there (asked
//! 2026-12-31: "Yes lets automatically move (or maybe have it be a settings)"; `[sessions]
//! when_bot_signed_out = "ask"` asks you first). It's asked too where the only move there is needs
//! your yes, one to another harness say; with nowhere in its group to go it stays, and carries on
//! once the account is signed in again (`off_signed_out`).
//!
//! A bot on one account has no group to move in, but you can move its session yourself. Its next
//! session (one taking over from a session grown full, or started afresh) then goes on where you
//! moved it while its own account is out (at a limit, or signed out), rather than back to one that
//! would refuse its first turn (`moved_on`).

use std::borrow::Cow;
use std::path::Path;

use crate::agentmove::{self, MoveRequest};
use crate::archived::ArchivedIndex;
use crate::config::{self, AccountCfg, Config, WhenBotSignedOut};
use crate::model::{Board, Session, SignedOut, Status};
use crate::schedules::Schedule;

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
        .filter(|item| {
            let Some(key) = item.session.as_deref() else { return false };
            let limited_at = board.session(key).and_then(|(_, s)| s.limit.as_ref()).map(|l| l.at);
            !asked(key) && !limited_at.is_some_and(|at| declined(key).is_some_and(|d| d >= at))
        })
        .filter_map(|item| propose(board, cfg, item, now, false, &qualifies))
        .collect()
}

/// The sign-in that stopped session `s`, where its account itself is signed out, with when the
/// read that found it so began. A refusal alone isn't that: most often the harness's renewal of
/// the sign-in lost a race with another process's, and the next read goes through (reconnect.rs).
/// So it takes a read that began after the turn ended and found the account signed out, which is
/// still the latest word on it; agentmove.rs `leave_signed_out` has it read once more before
/// anything moves. None once the refusal is a day old, as nothing carries a session on after that.
pub fn signed_out_since<'a>(board: &Board, s: &'a Session, now: i64) -> Option<(&'a SignedOut, i64)> {
    let out = s.signed_out.as_ref()?;
    let began = out.read_out.filter(|began| *began > out.at)?;
    let signed_out = board.usage.iter().any(|u| u.account == s.account && u.needs_sign_in);
    (signed_out && !s.archived && now - out.at <= crate::reconnect::MAX_AGE_MS).then_some((out, began))
}

/// Whether what a move of session `key` off its signed-out account is for still stands: it's
/// stopped on the refusal at `at`, no turn of its has begun since, and its account hasn't read
/// signed in since, when it's told to carry on where it is instead (reconnect.rs). A read that
/// couldn't say (offline, turned away for coming too often) changes nothing.
pub fn still_signed_out(board: &Board, key: &str, at: i64) -> bool {
    board.session(key).is_some_and(|(_, s)| !s.archived && s.signed_out.as_ref().is_some_and(|o| o.at == at) && !crate::reconnect::signed_in_since(&board.usage, &s.account, at))
}

/// What a bot's session stopped by its account's sign-in is told as it goes on under another
/// account, as start.rs `GO_ON` is after a usage limit.
pub const GO_ON_SIGNED_OUT: &str = "Your last turn ended when your account's sign-in was turned down, and this conversation has moved to another account that's signed in. Carry on where you left off.";

/// A move of a bot's session off the account that's signed out (`off_signed_out`).
#[derive(Debug, Clone, PartialEq)]
pub enum Off {
    /// Its bot makes it by itself.
    Itself(MoveRequest),
    /// You're asked first.
    Ask(MoveRequest),
}

/// Where `item`'s session goes as its account is signed out, which its caller has made sure of
/// (`signed_out_since`): by itself (`[sessions] when_bot_signed_out`, unless it says to ask) to the
/// account of its group that a bot left unanswered at a usage limit would go to by itself
/// (`moves_itself`): with room, where the whole conversation goes, skipping no permission prompt
/// its session has, on its own side of any boundary group, and not for a session kept out of
/// automatic moves. Nor back to `left`, an account it only just moved itself off as it was signed
/// out: two that take turns at it would pass the bot back and forth. Where only another move is
/// there, you're asked, as at a usage limit; None with nowhere in its group to go, while it's at
/// work, and for a bot you archived.
pub fn off_signed_out(board: &Board, cfg: &Config, item: &super::Item, now: i64, left: Option<&str>, qualifies: impl Fn(&AccountCfg) -> bool) -> Option<Off> {
    let key = item.session.as_deref()?;
    let (_, s) = board.session(key)?;
    let out = s.signed_out.as_ref()?;
    if s.archived || s.status == Status::Working || item.bot.archived_at.is_some() {
        return None;
    }
    let to = |alone: bool, not: Option<&str>| elsewhere(board, cfg, item, s, now, alone, not, &qualifies).map(|m| as_signed_out(m, out.at));
    let itself = cfg.sessions.when_bot_signed_out == WhenBotSignedOut::Move && !board.automation_blocked(key);
    itself.then(|| to(true, left)).flatten().map(Off::Itself).or_else(|| to(false, None).map(Off::Ask))
}

/// `req`, a move among `among`, as one made because its account is signed out, which stopped its
/// session's turn at `at`.
fn as_signed_out((req, among): (MoveRequest, String), at: i64) -> MoveRequest {
    let why = Some(format!("{} is signed out, and {} has room, in {among}", req.source_account, req.target_account));
    MoveRequest { why, signed_out: Some(at), ..req }
}

/// How long a move put to you for a bot's session at a usage limit, or on an account signed out,
/// waits for your answer, while nobody's at this machine, before the bot makes it by itself
/// (`moves_itself`).
pub const UNANSWERED_MS: i64 = 30 * 60_000;

/// The moves bots make by themselves now, as you said they should at night (asked 2026-12-11:
/// "within its own account group"): each put to you (`asked`, with when it was), unanswered for
/// `UNANSWERED_MS` and with nobody at this machine now (`away`: its screen is locked), goes to the
/// account its group would start on now, as `proposals` picks one, with the id of the move you
/// were asked. Only to one with room where the whole conversation goes (a native move, of its own
/// harness), that skips no permission prompt its session has, and on its own side of any boundary
/// group, so what it says is kept where it was. None for a session kept out of automatic moves
/// (`[sessions] block_flagged_sessions`), or with nowhere in its group like that: it's still put
/// to you. Nor for a bot you archived meanwhile. Nor for one with a command or agents its turn left running, until they're done
/// (`limits::would_end_work`).
pub fn moves_itself(board: &Board, cfg: &Config, now: i64, away: bool, asked: &[(MoveRequest, i64)], qualifies: impl Fn(&AccountCfg) -> bool) -> Vec<(String, MoveRequest)> {
    if !away {
        return Vec::new();
    }
    asked
        .iter()
        .filter(|(req, ready_at)| req.why.is_some() && now - ready_at >= UNANSWERED_MS && !board.automation_blocked(&req.session))
        .filter(|(req, _)| !board.session(&req.session).is_some_and(|(_, s)| crate::limits::would_end_work(s)))
        .filter_map(|(req, _)| {
            // The question keeps its session in view though you archived the bot, which stays put.
            let item = board.bots.iter().find(|i| i.session.as_deref() == Some(req.session.as_str()) && i.bot.archived_at.is_none())?;
            let fresh = match req.signed_out {
                Some(at) => {
                    let (_, s) = board.session(&req.session).filter(|(_, s)| s.status != Status::Working && still_signed_out(board, &s.key, at))?;
                    as_signed_out(elsewhere(board, cfg, item, s, now, true, None, &qualifies)?, at)
                }
                None => propose(board, cfg, item, now, true, &qualifies)?,
            };
            (fresh.native && !fresh.escalates).then(|| (req.id.clone(), fresh))
        })
        .collect()
}

/// What the bot's conversation says once it has moved itself, `req` being the move it made: from
/// which account to which, and why, for you to read when you're back. `unanswered` for one put to
/// you first (`moves_itself`), rather than made unasked as its account was signed out
/// (`off_signed_out`).
pub fn moved_itself_note(req: &MoveRequest, unanswered: bool) -> String {
    let minutes = UNANSWERED_MS / 60_000;
    let alone = if unanswered { format!(", as nobody answered for {minutes} minutes and this machine was locked") } else { String::new() };
    let why = req.why.as_deref().map(|w| format!(": {w}")).unwrap_or_default();
    format!("Moved itself from {} to {}{alone}{why}. What was sent to it while it waited goes to it there.", req.source_account, req.target_account)
}

/// Whether account `a` has room for a session on `model` now: no usage limit refuses it
/// (exhausted.rs, counting `archived`, sessions the live board no longer lists), and its usage, as
/// last read, isn't past its buffer nor waiting for a sign-in.
fn has_room(board: &Board, cfg: &Config, a: &AccountCfg, model: Option<&str>, now: i64, archived: &[&Session]) -> bool {
    crate::exhausted::check_among(board, cfg, &a.name, model, now, archived).is_none() && !board.usage.iter().any(|u| u.account == a.name && (u.needs_sign_in || crate::start::near_limit(u, model, a.usage_cap)))
}

/// `s`, the schedule a bot runs as (bots/mod.rs `schedule`), with the account its next session
/// starts on in place of the one it names, where that's another (`start_on`): what a run of it
/// starts and goes on from (bots/run.rs), as the account you let it cross to is (cross.rs
/// `pinned`). Its own earlier sessions that the board no longer lists are looked up in `archive`:
/// the one a move took it from, archived by the move with the refusal that was the reason for it,
/// which the usage read may not show (a spend limit, a reading not taken yet).
pub fn moved_on<'a>(board: &Board, cfg: &Config, s: &'a Schedule, archive: &ArchivedIndex, now: i64) -> Cow<'a, Schedule> {
    let Some(item) = board.bots.iter().find(|i| i.bot.id == s.id) else { return Cow::Borrowed(s) };
    let named = s.run.account.trim();
    let last = crate::schedules::runner::bot_account_last(board, &s.id);
    // The session its latest was moved from, and the ones it had before.
    let latest = item.session.as_deref().or(item.kept.as_deref()).and_then(|k| board.session(k).or_else(|| archive.get(k)));
    let from = latest.and_then(|(_, x)| x.origin.as_ref()).map(|o| o.key.as_str());
    let own: Vec<&Session> = from.into_iter().chain(item.past.iter().map(|p| p.key.as_str())).filter_map(|k| archive.get(k)).map(|(_, x)| x).collect();
    match start_on(board, cfg, named, last, s.run.model.as_deref(), &own, now) {
        on if on != named => {
            let mut pinned = s.clone();
            pinned.run.account = on.to_string();
            Cow::Owned(pinned)
        }
        _ => Cow::Borrowed(s),
    }
}

/// The account a bot's next session starts on when the bot names one account, `named`, rather than
/// a group or Auto, whose starts weigh room themselves (start.rs `rotated`). `last` is the account
/// its latest session runs on (runner.rs `bot_account_last`); `archived`, its own earlier sessions
/// the live board no longer lists. That's `named`, unless it's out (`has_room`) while `last` is
/// another of its harness that a move took the session to, with room and on the same side of the
/// boundary groups: then `last`, so a session taking over from one grown full doesn't go back to an
/// account that refuses its first turn (asked 2026-12-21: a bot moved off an account at its weekly
/// limit went back to it at each takeover). Once its own has room again, it goes back there.
pub fn start_on<'a>(board: &Board, cfg: &Config, named: &'a str, last: Option<&'a str>, model: Option<&str>, archived: &[&Session], now: i64) -> &'a str {
    let account = |name: &str| cfg.accounts.iter().find(|a| a.name == name && !a.disabled);
    let (Some(own), Some(last)) = (account(named), last.filter(|l| *l != named)) else { return named };
    if has_room(board, cfg, own, model, now, archived) {
        return named;
    }
    match account(last) {
        Some(a) if a.harness == own.harness && has_room(board, cfg, a, model, now, &[]) && crate::boundary::same_side(cfg, named, last, crate::start::qualifies_on(Some(board), a, now)) => last,
        _ => named,
    }
}

/// The move for `item`'s session, if a usage limit stopped it and its group has an account with
/// room (`elsewhere`). `alone` is for a move nobody confirms (`moves_itself`).
fn propose(board: &Board, cfg: &Config, item: &super::Item, now: i64, alone: bool, qualifies: &impl Fn(&AccountCfg) -> bool) -> Option<MoveRequest> {
    let key = item.session.as_deref()?;
    let (_, s) = board.session(key)?;
    let limit = s.limit.as_ref()?;
    if limit.resets_at.is_some_and(|at| at <= now) || s.archived || s.status == Status::Working {
        return None;
    }
    let (mut req, among) = elsewhere(board, cfg, item, s, now, alone, None, qualifies)?;
    let noun = crate::exhausted::limit_noun(limit.meter.as_deref());
    let lifts = limit.resets_at.map(|at| format!(", which lifts in {}", crate::exhausted::in_words(at - now))).unwrap_or_default();
    req.until = limit.resets_at;
    req.why = Some(format!("{} is at its {noun}{lifts}, and {} has room, in {among}", req.source_account, req.target_account));
    Some(req)
}

/// The move that takes `item`'s session `s` off its account, to one of its group with room that the
/// group would start on now, but for `not`, its own harness first, with the group in words ("the
/// group schedules"). Its caller says why (`MoveRequest::why`). `alone` is for a move nobody
/// confirms: only where the whole conversation goes, no permission prompt its session has is
/// skipped, and on its own side of any boundary group, each account weighed before its group picks
/// one, so one that doesn't fit never stands in for one that does. Which side its own account is
/// on goes by the boundary that lists it, whatever its sign-in says now: signed out it doesn't
/// qualify, and its session still never leaves by itself.
#[allow(clippy::too_many_arguments)]
fn elsewhere(board: &Board, cfg: &Config, item: &super::Item, s: &Session, now: i64, alone: bool, not: Option<&str>, qualifies: &impl Fn(&AccountCfg) -> bool) -> Option<(MoveRequest, String)> {
    let bot = &item.bot;
    let source = cfg.accounts.iter().find(|a| a.name == s.account)?;
    let project = item.project.as_deref();
    let group = if bot.account.trim().is_empty() { "auto" } else { bot.account.trim() };
    // Only to one with room for what it would run, never to one out too: a group with none
    // to spare picks one anyway, for a start that waits.
    let roomy = |a: &AccountCfg, model: Option<&str>| has_room(board, cfg, a, model, now, &[]);
    let unconfirmed = |a: &AccountCfg| {
        let ask = crate::handoff::Ask { account: a.name.clone(), place: bot.place, ..Default::default() };
        let place = agentmove::resolved_place(s, a, &MoveRequest { place: bot.place, ..MoveRequest::default() }, true);
        crate::handoff::uses_native_move(s, a, &ask) && !agentmove::escalates_to(s, source, a, Path::new(&s.cwd), place) && crate::boundary::same_side(cfg, &source.name, &a.name, qualifies(a))
    };
    let fits = |a: &AccountCfg, same: bool| {
        a.name != source.name
            && not != Some(a.name.as_str())
            && (!same || a.harness == source.harness)
            && roomy(a, bot.model.as_deref())
            && in_group(cfg, bot, project, &a.name)
            && crate::boundary::may_send(cfg, &source.name, &a.name, qualifies(a))
            && (!alone || unconfirmed(a))
    };
    let pick = |same: bool| {
        let p = crate::start::resolve_group(cfg, Some(board), group, project, &[], bot.model.as_deref(), None, false, now, |a| fits(a, same))?.ok()?;
        let a = cfg.accounts.iter().find(|a| a.name == p.account)?;
        roomy(a, p.model.as_deref().or(bot.model.as_deref())).then_some((p, a))
    };
    let (picked, target) = pick(true).or_else(|| if alone { None } else { pick(false) })?;
    let target_harness = crate::harness::of(target).map(|a| a.harness().word()).unwrap_or(target.harness.as_str()).to_string();
    let ask = crate::handoff::Ask { account: target.name.clone(), model: picked.model.clone(), effort: picked.effort.clone(), place: bot.place, ..Default::default() };
    let native = crate::handoff::uses_native_move(s, target, &ask);
    let (id, _) = agentmove::new_id();
    let mut req = MoveRequest {
        id,
        session: s.key.clone(),
        source_account: source.name.clone(),
        target_account: target.name.clone(),
        target_harness,
        model: picked.model,
        effort: picked.effort,
        place: bot.place,
        native,
        needs_confirm: true,
        at: now,
        ..MoveRequest::default()
    };
    let place = agentmove::resolved_place(s, target, &req, native);
    req.escalates = agentmove::escalates_to(s, source, target, Path::new(&s.cwd), place);
    let among = if group == "auto" { "Auto".to_string() } else { format!("the group {group}") };
    Some((req, among))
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

    /// A bot on one account whose session you moved to another goes on there at its next session
    /// while its own is out, refused at a limit or past its buffer, and on its own once that has
    /// room; only to one of its own harness with room. A group, or Auto, weighs room itself.
    #[test]
    fn a_bot_on_one_account_starts_where_its_session_was_moved_while_its_own_is_out() {
        let cfg = cfg();
        let usage = |account: &str, percent: f64| crate::model::Usage {
            account: account.into(),
            harness: Harness::Claude,
            plan: None,
            meters: vec![crate::model::Meter { key: "session".into(), label: "session".into(), window: "session".into(), percent, resets_at: None, severity: crate::model::Severity::Normal, model: None }],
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
        // claude2 refused at a limit (`board`).
        let out = board("claude2", NOW - 60_000);
        let on = |b: &Board, last: Option<&str>| start_on(b, &cfg, "claude2", last, None, &[], NOW).to_string();
        assert_eq!(on(&out, Some("claude3")), "claude3");
        assert_eq!(on(&out, Some("claude2")), "claude2", "still on its own: nowhere else to go");
        assert_eq!(on(&out, None), "claude2");
        assert_eq!(on(&out, Some("codex")), "claude2", "another harness");
        let mut lifted = out.clone();
        lifted.lanes[0].sessions[0].limit.as_mut().unwrap().resets_at = Some(NOW - 1);
        assert_eq!(on(&lifted, Some("claude3")), "claude2", "its own has room again");
        let mut capped = lifted.clone();
        capped.usage = vec![usage("claude2", 99.0)];
        assert_eq!(on(&capped, Some("claude3")), "claude3", "its own past its buffer");
        capped.usage.push(usage("claude3", 99.0));
        assert_eq!(on(&capped, Some("claude3")), "claude2", "out where it was moved too");
        // Signed out counts as out too, wherever it is.
        let mut signed_out = lifted.clone();
        signed_out.usage = vec![crate::model::Usage { needs_sign_in: true, meters: Vec::new(), ..usage("claude2", 0.0) }];
        assert_eq!(on(&signed_out, Some("claude3")), "claude3", "its own is signed out");
        assert_eq!(on(&signed_out, Some("claude2")), "claude2", "nowhere else to go");
        signed_out.usage.push(crate::model::Usage { needs_sign_in: true, meters: Vec::new(), ..usage("claude3", 0.0) });
        assert_eq!(on(&signed_out, Some("claude3")), "claude2", "signed out where it was moved too");
        assert_eq!(start_on(&out, &cfg, "schedules", Some("claude3"), None, &[], NOW), "schedules");
        assert_eq!(start_on(&out, &cfg, "auto", Some("claude3"), None, &[], NOW), "auto");
    }

    /// The move that took a bot's session off its account archives the session the limit refused,
    /// so the live board no longer says the account is out, nor does a usage read not taken yet:
    /// its next session goes on where it was moved all the same, found by the moved copy's origin
    /// in the archive (or among its past sessions). Its run's schedule says so; a bot on a group
    /// keeps its own.
    #[test]
    fn a_bot_moved_off_its_account_by_hand_starts_there_though_the_refused_session_is_archived() {
        let cfg = cfg();
        let limit = SessionLimit { meter: Some("weekly".into()), resets_at: Some(NOW + 2 * HOUR), at: NOW - HOUR, ..Default::default() };
        let refused = Session { status: Status::Error, last_activity: NOW - HOUR, limit: Some(limit), archived: true, ..Session::new(Harness::Claude, "claude2", "s") };
        let moved_from = |key: &str| crate::model::SessionOrigin { key: key.into(), how: crate::model::OriginHow::Fork };
        let moved = Session { status: Status::Idle, last_activity: NOW - 60_000, origin: Some(moved_from("claude:claude2:s")), ..Session::new(Harness::Claude, "claude3", "t") };
        let item = |account: &str, past: Vec<&str>| super::super::Item {
            bot: Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), account: account.into(), ..Bot::default() },
            session: Some("claude:claude3:t".into()),
            past: past.into_iter().map(|k| crate::schedules::PastSession { key: k.into(), n: 1, ..Default::default() }).collect(),
            ..Default::default()
        };
        let live = |sessions: Vec<Session>, item| {
            let mut board = Board { lanes: vec![crate::fixtures::lane("/r", sessions)], bots: vec![item], ..Board::default() };
            let archive = ArchivedIndex::extract(&mut board);
            (board, archive)
        };
        let on = |board: &Board, archive: &ArchivedIndex| {
            let s = super::super::schedule(&board.bots[0].bot);
            moved_on(board, &cfg, &s, archive, NOW).run.account.clone()
        };
        let (board, archive) = live(vec![refused.clone(), moved.clone()], item("claude2", vec![]));
        assert!(board.session("claude:claude2:s").is_none() && archive.get("claude:claude2:s").is_some(), "off the live board");
        assert_eq!(on(&board, &archive), "claude3");
        // Moved again from where it was moved, the refused one among its past sessions.
        let again = Session { origin: Some(moved_from("claude:claude3:u")), ..moved.clone() };
        let (board, archive) = live(vec![refused.clone(), again], item("claude2", vec!["claude:claude2:s"]));
        assert_eq!(on(&board, &archive), "claude3");
        // No refusal anywhere: its own account.
        let (board, archive) = live(vec![moved.clone()], item("claude2", vec![]));
        assert_eq!(on(&board, &archive), "claude2");
        // A group's bot: the group, which weighs room itself.
        let (board, archive) = live(vec![refused, moved], item("schedules", vec![]));
        assert_eq!(on(&board, &archive), "schedules");
    }

    /// The suggestion on a session a limit stopped keeps to its bot's group, an Auto bot's being
    /// its project's; any other session goes anywhere.
    #[test]
    fn the_limit_cards_suggestion_keeps_to_the_bots_group() {
        let mut cfg = cfg();
        cfg.projects = vec![crate::config::ProjectCfg { name: "Northwind".into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: Some("lone".into()), decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }];
        let bots = vec![Bot { id: "b-auto".into(), account: String::new(), ..Bot::default() }];
        let of = |id: &str| Some(crate::model::SessionBot { id: id.into(), ..Default::default() });
        let in_northwind = |_: &str| Some("Northwind".to_string());
        assert!(keeps_to_group(&cfg, &bots, in_northwind, of("b-auto").as_ref(), "claude2"));
        assert!(!keeps_to_group(&cfg, &bots, in_northwind, of("b-auto").as_ref(), "claude3"), "Auto's group for its project");
        assert!(keeps_to_group(&cfg, &bots, |_| None, of("b-auto").as_ref(), "claude3"), "no Auto group of its own: every account");
        assert!(keeps_to_group(&cfg, &bots, in_northwind, None, "claude3"), "not a bot's");
    }

    /// The moves put to you for `board`'s bot, as if put at `NOW`.
    fn asked(cfg: &Config, board: &Board) -> Vec<(MoveRequest, i64)> {
        proposed(cfg, board, false, None).into_iter().map(|r| (r, NOW)).collect()
    }

    /// The accounts bots move themselves to at `now`, nobody being here (`away`).
    fn made(cfg: &Config, board: &Board, asked: &[(MoveRequest, i64)], now: i64, away: bool) -> Vec<String> {
        moves_itself(board, cfg, now, away, asked, |_| true).into_iter().map(|(_, r)| r.target_account).collect()
    }

    /// Left unanswered half an hour while nobody's here, the move is the bot's to make: to the
    /// account of its group with room, the one it was asked about, saying why. Not sooner, not
    /// while you're here, and not for a session kept out of automatic moves.
    #[test]
    fn a_bot_left_unanswered_while_nobody_is_here_moves_itself_within_its_group() {
        let (cfg, board) = (cfg(), board("schedules", NOW - 60_000));
        let asked = asked(&cfg, &board);
        let later = NOW + UNANSWERED_MS;
        let moves = moves_itself(&board, &cfg, later, true, &asked, |_| true);
        assert_eq!(moves.len(), 1);
        let (id, r) = &moves[0];
        assert_eq!((id.as_str(), r.session.as_str(), r.source_account.as_str(), r.target_account.as_str()), (asked[0].0.id.as_str(), "claude:claude2:s", "claude2", "claude3"));
        let why = r.why.as_deref().unwrap_or_default();
        assert!(why.starts_with("claude2 is at its ") && why.contains("claude3 has room, in the group schedules"), "{why}");
        let note = moved_itself_note(r, true);
        assert!(note.starts_with("Moved itself from claude2 to claude3, as nobody answered for 30 minutes and this machine was locked: claude2 is at its "), "{note}");
        assert!(note.ends_with("What was sent to it while it waited goes to it there."), "{note}");
        assert!(made(&cfg, &board, &asked, later - 1, true).is_empty(), "not sooner");
        assert!(made(&cfg, &board, &asked, later, false).is_empty(), "not while you're here");
        let mut flagged = board.clone();
        flagged.lanes[0].sessions[0].flagged = true;
        assert!(made(&cfg, &flagged, &asked, later, true).is_empty(), "kept out of automatic moves");
        // Nor once you archived the bot, though the question keeps its session in view.
        let mut put_away = board.clone();
        put_away.bots[0].bot.archived_at = Some(NOW);
        assert!(made(&cfg, &put_away, &asked, later, true).is_empty(), "you archived it");
        // Nor while a command or agents its stopped turn left go on, which the move would end.
        let mut left = board.clone();
        left.lanes[0].sessions[0].background = Some("npm run build".into());
        assert!(made(&cfg, &left, &asked, later, true).is_empty(), "its command still runs");
        (left.lanes[0].sessions[0].background, left.lanes[0].sessions[0].agents) = (None, vec!["Read the changelog".into()]);
        assert!(made(&cfg, &left, &asked, later, true).is_empty(), "its agents do");
        left.lanes[0].sessions[0].agents.clear();
        assert_eq!(made(&cfg, &left, &asked, later, true), vec!["claude3"], "they're done");
    }

    /// By itself it goes only to an account of its group, of its own harness: with the group's
    /// other Claude account out too, you're still asked about its Codex account, and the account
    /// outside its group with room is never one it goes to. Nor with no room anywhere.
    #[test]
    fn a_bot_never_moves_itself_outside_its_group_or_where_there_is_no_room() {
        let cfg = cfg();
        let mut out = board("schedules", NOW - 60_000);
        let limit = SessionLimit { meter: Some("session".into()), resets_at: Some(NOW + HOUR), at: NOW - 10_000, ..Default::default() };
        out.lanes[0].sessions.push(Session { status: Status::Error, last_activity: NOW - 10_000, limit: Some(limit), ..Session::new(Harness::Claude, "claude3", "t") });
        let asked = asked(&cfg, &out);
        assert_eq!(asked.iter().map(|(r, _)| r.target_account.as_str()).collect::<Vec<_>>(), vec!["codex"], "you're asked about its other harness");
        assert!(made(&cfg, &out, &asked, NOW + UNANSWERED_MS, true).is_empty(), "claude has room, but isn't in its group");
        // A bot on one account, or a group of its account alone, has nowhere to go.
        let lone = board("lone", NOW - 60_000);
        let ask = MoveRequest { why: Some("claude2 is out".into()), session: "claude:claude2:s".into(), ..MoveRequest::default() };
        assert!(made(&cfg, &lone, &[(ask.clone(), NOW)], NOW + UNANSWERED_MS, true).is_empty());
        assert!(made(&cfg, &board("claude2", NOW - 60_000), &[(ask, NOW)], NOW + UNANSWERED_MS, true).is_empty());
    }

    /// Never by itself into a boundary group or out of one: a move from outside into one is put to
    /// you, and made by the bot only between members of the same one whose sign-ins qualify.
    #[test]
    fn a_bot_never_moves_itself_across_a_boundary() {
        let mut cfg = cfg();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "vault".into(), accounts: vec!["claude3".into()], ..Default::default() });
        let board = board("schedules", NOW - 60_000);
        let asked = asked(&cfg, &board);
        assert_eq!(asked.iter().map(|(r, _)| r.target_account.as_str()).collect::<Vec<_>>(), vec!["claude3"], "you may take it in");
        assert!(made(&cfg, &board, &asked, NOW + UNANSWERED_MS, true).is_empty(), "it doesn't take itself in");
        // Both in it, it moves, while the one it goes to qualifies.
        cfg.boundaries.last_mut().unwrap().accounts.push("claude2".into());
        assert_eq!(made(&cfg, &board, &asked, NOW + UNANSWERED_MS, true), vec!["claude3"]);
        assert!(moves_itself(&board, &cfg, NOW + UNANSWERED_MS, true, &asked, |a| a.name != "claude3").is_empty(), "claude3's sign-in doesn't qualify");
    }

    /// A bot on a routing group inside a boundary is moved only within its own group: the
    /// boundary's other members have room and may have its conversation, but aren't in its group.
    /// A bot on the full group may go to them.
    #[test]
    fn a_bot_on_a_boundary_inside_another_moves_only_within_its_own() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let boundary = crate::config::BoundaryCfg { name: "vault".into(), accounts: vec!["claude".into(), "claude2".into(), "claude3".into()], ..Default::default() };
        let outer = RoutingGroupCfg { name: "vault".into(), members: vec![member("claude"), member("claude2"), member("claude3")], ..RoutingGroupCfg::default() };
        let inner = RoutingGroupCfg { name: "vault-pair".into(), members: vec![member("claude2"), member("claude3")], ..RoutingGroupCfg::default() };
        let to = |reqs: Vec<MoveRequest>| reqs.into_iter().map(|r| r.target_account).collect::<Vec<_>>();
        for groups in [vec![outer.clone(), inner.clone()], vec![inner.clone(), outer.clone()]] {
            let cfg = Config { boundaries: vec![boundary.clone()], routing: crate::config::RoutingCfg { groups, ..Default::default() }, ..cfg() };
            // A start on a boundary group asks the board whether its members' sign-ins qualify.
            let signed = |a: &str| crate::signin::SignIn { account: a.into(), commercial: true, verified: true, ..Default::default() };
            let b = Board { sign_ins: ["claude", "claude2", "claude3"].map(signed).to_vec(), ..board("vault-pair", NOW - 60_000) };
            assert_eq!(to(proposed(&cfg, &b, false, None)), vec!["claude3"]);
            let mut full = b.clone();
            let limit = SessionLimit { meter: Some("session".into()), resets_at: Some(NOW + HOUR), at: NOW - 10_000, ..Default::default() };
            full.lanes[0].sessions.push(Session { status: Status::Error, last_activity: NOW - 10_000, limit: Some(limit), ..Session::new(Harness::Claude, "claude3", "t") });
            assert!(proposed(&cfg, &full, false, None).is_empty(), "claude has room, in vault, but isn't in vault-pair");
            full.bots[0].bot.account = "vault".into();
            assert_eq!(to(proposed(&cfg, &full, false, None)), vec!["claude"], "a bot on the outer one");
        }
    }

    /// By itself it goes only where the whole conversation goes: a bot that opens in the Claude
    /// app would go on from a brief, so it's still put to you.
    #[test]
    fn a_bot_never_moves_itself_where_its_conversation_would_not_go_whole() {
        let cfg = cfg();
        let mut app = board("schedules", NOW - 60_000);
        app.bots[0].bot.place = Some(crate::start::Place::ClaudeApp);
        let asked = asked(&cfg, &app);
        assert_eq!(asked.iter().map(|(r, _)| (r.target_account.as_str(), r.native)).collect::<Vec<_>>(), vec![("claude3", false)], "you're asked");
        assert!(made(&cfg, &app, &asked, NOW + UNANSWERED_MS, true).is_empty());
    }

    /// By itself it never goes where permission prompts its session has are skipped, and such an
    /// account doesn't stand in the way of another of its group that has room.
    #[test]
    fn a_bot_moves_itself_past_an_account_that_skips_permission_prompts() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = cfg();
        let skips = AccountCfg { command: Some("claude --dangerously-skip-permissions".into()), ..account("claude3", "claude") };
        cfg.accounts = vec![account("claude", "claude"), account("claude2", "claude"), skips, account("claude4", "claude"), account("codex", "codex")];
        cfg.routing.groups[0].members = vec![member("claude2"), member("claude3"), member("claude4"), member("codex")];
        let board = board("schedules", NOW - 60_000);
        let asked = asked(&cfg, &board);
        assert_eq!(asked.iter().map(|(r, _)| (r.target_account.as_str(), r.escalates)).collect::<Vec<_>>(), vec![("claude3", true)], "the group's first pick skips them");
        assert_eq!(made(&cfg, &board, &asked, NOW + UNANSWERED_MS, true), vec!["claude4"]);
        cfg.routing.groups[0].members = vec![member("claude2"), member("claude3"), member("codex")];
        assert!(made(&cfg, &board, &asked, NOW + UNANSWERED_MS, true).is_empty(), "nowhere else: it's still asked");
    }

    /// With no account of its group and harness to spare, it's still put to you.
    #[test]
    fn a_bot_with_no_room_in_its_group_keeps_asking() {
        let cfg = cfg();
        let mut capped = board("schedules", NOW - 60_000);
        let asked = asked(&cfg, &capped);
        let meter = crate::model::Meter { key: "session".into(), label: "session".into(), window: "session".into(), percent: 99.0, resets_at: None, severity: crate::model::Severity::Normal, model: None };
        capped.usage = vec![crate::model::Usage { account: "claude3".into(), harness: Harness::Claude, plan: None, meters: vec![meter], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }];
        assert!(made(&cfg, &capped, &asked, NOW + UNANSWERED_MS, true).is_empty());
    }

    /// `account`'s usage as last read, signed in or not.
    fn read(account: &str, signed_in: bool) -> crate::model::Usage {
        crate::model::Usage { account: account.into(), harness: Harness::Claude, plan: None, meters: Vec::new(), as_of: signed_in.then_some(NOW), error: None, needs_sign_in: !signed_in, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    /// A bot on `account` whose session `claude:claude2:s` was refused for its sign-in 10 minutes
    /// ago, and whose account has read signed out since.
    fn signed_out(account: &str) -> Board {
        let mut b = board(account, NOW - 600_000);
        let s = &mut b.lanes[0].sessions[0];
        (s.limit, s.status) = (None, Status::Unread);
        s.signed_out = Some(SignedOut { at: NOW - 600_000, said: "OAuth token revoked · Please run /login".into(), read_out: Some(NOW - 300_000), ..Default::default() });
        b.usage = vec![read("claude2", false)];
        b
    }

    fn off(cfg: &Config, board: &Board) -> Option<Off> {
        off_signed_out(board, cfg, &board.bots[0], NOW, None, |_| true)
    }

    /// Where it goes by itself, and where you're asked about.
    fn itself(o: Option<Off>) -> Option<String> {
        match o {
            Some(Off::Itself(r)) => Some(r.target_account),
            _ => None,
        }
    }
    fn asks(o: Option<Off>) -> Option<(String, bool)> {
        match o {
            Some(Off::Ask(r)) => Some((r.target_account, r.escalates)),
            _ => None,
        }
    }

    /// A refusal alone doesn't say its account is signed out: most often the sign-in was renewed as
    /// it was refused. It takes a read that began after the turn ended, which is still the last word
    /// on the account.
    #[test]
    fn an_account_is_signed_out_only_once_a_read_after_the_refused_turn_says_so() {
        let b = signed_out("schedules");
        let since = |b: &Board, now: i64| signed_out_since(b, &b.lanes[0].sessions[0], now).map(|(o, began)| (o.at, began));
        assert_eq!(since(&b, NOW), Some((NOW - 600_000, NOW - 300_000)));
        let mut unread = b.clone();
        unread.lanes[0].sessions[0].signed_out.as_mut().unwrap().read_out = None;
        assert_eq!(since(&unread, NOW), None, "its account reads signed out, but wasn't read since");
        let mut before = b.clone();
        before.lanes[0].sessions[0].signed_out.as_mut().unwrap().read_out = Some(NOW - 600_000);
        assert_eq!(since(&before, NOW), None, "that read had begun as the turn ended");
        let mut back = b.clone();
        back.usage = vec![read("claude2", true)];
        assert_eq!(since(&back, NOW), None, "it's signed in again");
        assert_eq!(since(&b, NOW + crate::reconnect::MAX_AGE_MS), None, "a day old");
        // What it was for stands until the account reads signed in, or its session goes on; a read
        // that couldn't say changes nothing.
        let key = "claude:claude2:s";
        assert!(still_signed_out(&b, key, NOW - 600_000) && !still_signed_out(&back, key, NOW - 600_000));
        assert!(!still_signed_out(&b, key, NOW - 700_000), "it was for an earlier refusal");
        let mut offline = b.clone();
        offline.usage = vec![crate::model::Usage { needs_sign_in: false, error: Some("Couldn't read usage: offline".into()), as_of: None, ..read("claude2", true) }];
        assert!(still_signed_out(&offline, key, NOW - 600_000));
        let mut went_on = b.clone();
        went_on.lanes[0].sessions[0].signed_out = None;
        assert!(!still_signed_out(&went_on, key, NOW - 600_000));
    }

    /// Its account signed out, a bot moves itself to another account of its group, unasked, and its
    /// conversation says from where to where and why. A usage limit on it is still only proposed.
    #[test]
    fn a_bot_on_a_signed_out_account_moves_itself_within_its_group() {
        let (cfg, b) = (cfg(), signed_out("schedules"));
        let Some(Off::Itself(r)) = off(&cfg, &b) else { panic!("it moves itself") };
        assert_eq!((r.session.as_str(), r.source_account.as_str(), r.target_account.as_str(), r.signed_out, r.until), ("claude:claude2:s", "claude2", "claude3", Some(NOW - 600_000), None));
        assert!(r.native && !r.escalates);
        assert_eq!(moved_itself_note(&r, false), "Moved itself from claude2 to claude3: claude2 is signed out, and claude3 has room, in the group schedules. What was sent to it while it waited goes to it there.");
        assert!(proposed(&cfg, &b, false, None).is_empty(), "no limit stopped it");
        assert_eq!(itself(off(&cfg, &signed_out(""))).as_deref(), Some("claude"), "Auto's group: every account");
        // At work, or put away, it stays.
        for change in [|s: &mut Session| s.status = Status::Working, |s: &mut Session| s.archived = true, |s: &mut Session| s.signed_out = None] {
            let mut b = b.clone();
            change(&mut b.lanes[0].sessions[0]);
            assert_eq!(off(&cfg, &b), None);
        }
        // Nowhere in its group to go: it stays, and carries on once the account is signed in.
        assert_eq!((off(&cfg, &signed_out("lone")), off(&cfg, &signed_out("claude2"))), (None, None));
        let mut all_out = b.clone();
        all_out.usage.extend([read("claude3", false), read("codex", false)]);
        assert_eq!(off(&cfg, &all_out), None);
    }

    /// Where the only move there is needs your yes, you're asked, as at a usage limit: to another
    /// harness, to an account that skips permission prompts, for a session kept out of automatic
    /// moves, back to the account it just left as signed out, or whenever config.toml says to ask.
    #[test]
    fn a_bot_on_a_signed_out_account_asks_where_only_another_move_is_there() {
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let (mut cfg, b) = (cfg(), signed_out("schedules"));
        let mut other_harness = b.clone();
        other_harness.usage.push(read("claude3", false));
        assert_eq!(asks(off(&cfg, &other_harness)), Some(("codex".into(), false)));
        let mut flagged = b.clone();
        flagged.lanes[0].sessions[0].flagged = true;
        assert_eq!(asks(off(&cfg, &flagged)), Some(("claude3".into(), false)));
        assert_eq!(asks(off_signed_out(&b, &cfg, &b.bots[0], NOW, Some("claude3"), |_| true)), Some(("claude3".into(), false)), "it just left claude3");
        let asking = Config { sessions: crate::config::SessionsCfg { when_bot_signed_out: WhenBotSignedOut::Ask, ..Default::default() }, ..cfg.clone() };
        assert_eq!(asks(off(&asking, &b)), Some(("claude3".into(), false)));
        // One that skips prompts is asked about only with no other to go to by itself.
        cfg.accounts[2].command = Some("claude --dangerously-skip-permissions".into());
        cfg.accounts.push(account("claude4", "claude"));
        assert_eq!(asks(off(&cfg, &b)), Some(("claude3".into(), true)));
        cfg.routing.groups[0].members.push(member("claude4"));
        assert_eq!(itself(off(&cfg, &b)).as_deref(), Some("claude4"));
        // Asked and left unanswered with nobody here, it moves itself as at a limit, while it's
        // still signed out.
        let Some(Off::Ask(req)) = off(&asking, &b) else { panic!("it asks") };
        let waiting = [(req, NOW)];
        assert_eq!(made(&asking, &b, &waiting, NOW + UNANSWERED_MS, true), vec!["claude3"]);
        assert!(made(&asking, &b, &waiting, NOW + UNANSWERED_MS, false).is_empty(), "not while you're here");
        let mut back = b.clone();
        back.usage = vec![read("claude2", true)];
        assert!(made(&asking, &back, &waiting, NOW + UNANSWERED_MS, true).is_empty());
        // Nor once you archived the bot, whose question still has its session in view.
        let mut put_away = b.clone();
        put_away.bots[0].bot.archived_at = Some(NOW);
        assert!(made(&asking, &put_away, &waiting, NOW + UNANSWERED_MS, true).is_empty() && off(&cfg, &put_away).is_none());
    }

    /// Signed out, an account no longer qualifies for its boundary group, whose members do by their
    /// sign-in. What its session said is kept inside all the same: it moves itself, or is asked
    /// about, only to another member that qualifies, and with none it stays, whoever outside has
    /// room. Nor does one outside take itself in.
    #[test]
    fn being_signed_out_never_lets_a_bot_out_of_its_boundary() {
        let boundary = |accounts: &[&str]| vec![crate::config::BoundaryCfg { name: "vault".into(), accounts: accounts.iter().map(|a| a.to_string()).collect(), ..Default::default() }];
        let mut cfg = cfg();
        // Its group has claude3, inside with it, and claude and codex, outside.
        cfg.routing.groups[0].members.insert(0, GroupMemberCfg { account: "claude".into(), model: String::new(), effort: String::new() });
        cfg.boundaries = boundary(&["claude2", "claude3"]);
        assert!(cfg.boundaries[0].require_commercial, "membership goes by the sign-in");
        let sign_in = |a: &str, ok: bool| crate::signin::SignIn { account: a.into(), commercial: true, verified: ok, ..Default::default() };
        let on = |cfg: &Config, inside: bool| {
            let b = Board { sign_ins: vec![sign_in("claude2", false), sign_in("claude3", inside)], ..signed_out("schedules") };
            assert!(!b.sign_ins[0].qualifies(), "signed out, it doesn't qualify");
            off_signed_out(&b, cfg, &b.bots[0], NOW, None, |a| crate::start::qualifies_on(Some(&b), a, NOW))
        };
        assert_eq!(itself(on(&cfg, true)).as_deref(), Some("claude3"));
        assert_eq!(on(&cfg, false), None, "the other inside is signed out too: it stays, unasked");
        // The bot's group naming the boundary itself comes to the same.
        cfg.boundaries[0].name = "schedules".into();
        assert_eq!((itself(on(&cfg, true)).as_deref(), on(&cfg, false)), (Some("claude3"), None));
        // Outside, with the only other Claude account of its group inside: that takes your yes.
        cfg.routing.groups[0].members.retain(|m| m.account != "claude");
        cfg.boundaries = boundary(&["claude3"]);
        assert_eq!(asks(on(&cfg, true)), Some(("claude3".into(), false)));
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
