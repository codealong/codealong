//! Bot calls invoked from Codealong's windows (`calls.rs`): applying bot ops, merging a PR from a
//! bot's ask, paging a bot's conversation, and attaching a local session under a bot.

use std::path::Path;

use crate::util::words;
use crate::{actions, api, config, peers, util};

use super::who::{app_only, ensure_user_caller, team_caller, user_only, windows_own};
use super::{newest_there, Ctx};

/// Whether this call may make a bot of `session`: your user's alone, and not of one kept for a
/// reviewer's next round, which would go into the bot's session (bots/mod.rs `check_adopt` has the
/// rest, which the board says).
pub(super) fn may_adopt(c: &Ctx, session: &str) -> Result<(), String> {
    ensure_user_caller(c)?;
    if c.reviews.lock().unwrap_or_else(|e| e.into_inner()).keeps(session) {
        return Err("That session is kept for a pull request's next review, so it can't become a bot.".into());
    }
    Ok(())
}

/// Archives or deletes a linked bot at its home, for an op that names one there: only your user
/// asks it, checked before anything is sent.
pub(super) fn put_away_there(c: &Ctx, op: &crate::bots::Op) -> Option<Result<crate::bots::OpResult, String>> {
    let mine = || user_only(c, "Only your user can archive or delete a bot on another machine.");
    crate::bots::home::remote_put_away(&c.peers, op, mine).map(|r| r.map_err(words))
}

/// Checks which boundary groups keep `session` (for Put under bot) or a new helper on `account`
/// (for Start under bot) from `bot`.
pub(super) fn bot_boundary_check_in(
    board: &crate::model::Board,
    cfg: &config::Config,
    bot: &str,
    session: Option<&str>,
    account: Option<&str>,
    now: i64,
) -> crate::bots::BotBoundaryCheck {
    let Some(item) = crate::bots::find_item(&board.bots, bot) else {
        return crate::bots::BotBoundaryCheck::default();
    };
    let boundaries = if let Some(key) = session {
        let listed = board.session(key).map(|(_, s)| s);
        let acct = listed.map(|s| s.account.as_str()).or_else(|| crate::boundary::account_of_key(key));
        let shown = listed.and_then(crate::transcript::shows).and_then(|k| crate::boundary::account_of_key(&k).map(String::from));
        match acct {
            Some(a) => crate::bots::attach_boundary_groups(cfg, board, item, a, shown.as_deref(), now),
            None => Vec::new(),
        }
    } else if let Some(acct) = account.filter(|a| !a.trim().is_empty()) {
        crate::bots::attach_boundary_groups(cfg, board, item, acct, None, now)
    } else {
        Vec::new()
    };
    crate::bots::BotBoundaryCheck { boundaries }
}

/// Checks which boundary groups keep a session or account from a bot (`calls::bot_boundary_check`).
pub(super) fn bot_boundary_check(c: &Ctx, bot: String, session: Option<String>, account: Option<String>) -> Result<crate::bots::BotBoundaryCheck, String> {
    let cfg = config::current().map_err(words)?;
    let board = c.engine.board();
    Ok(bot_boundary_check_in(&board, &cfg, &bot, session.as_deref(), account.as_deref(), util::now_ms()))
}

/// Core implementation of `attach_bot_session` parameterized by `support` and `cfg` for testing.
#[allow(clippy::too_many_arguments)]
pub(super) fn attach_bot_session_in(
    c: &Ctx,
    support: &Path,
    cfg: &config::Config,
    bot: &str,
    session: &str,
    note: Option<&str>,
    wake: bool,
    allow_boundary: bool,
    now: i64,
) -> Result<Option<i64>, String> {
    ensure_user_caller(c)?;
    let board = c.engine.board();
    let (item, lane, sess, boundaries) = crate::bots::check_attach(&board, cfg, bot, session, now)?;
    let bot_id = item.bot.id.clone();
    let _guard = crate::bots::home::lock(support).map_err(words)?;
    crate::bots::home::stationary(support, &bot_id).map_err(words)?;
    let may_send = item.bot.may.send;
    let lane = lane.clone();
    let sess = sess.clone();
    let allow_boundary = allow_boundary && !boundaries.is_empty();
    let granted = if allow_boundary {
        crate::letout::grant_bot_in(support, &bot_id, &sess.key, &boundaries, now).map_err(words)?
    } else {
        Vec::new()
    };
    let Some((at, prev)) = c.engine.attach_bot(sess.key.clone(), bot_id.clone()) else {
        crate::letout::revoke_bot_in(support, &bot_id, &sess.key, Some(&granted));
        return Err("Codealong's engine didn't answer in time.".into());
    };
    let queued = if wake {
        crate::bots::post_attached(support, &bot_id, &lane, &sess, note, may_send, &boundaries, allow_boundary, now).map(|_| ())
    } else {
        crate::bots::queue_attached(support, &bot_id, &lane, &sess, note, may_send, &boundaries, allow_boundary)
    };
    if let Err(e) = queued {
        let _ = c.engine.restore_bot_attach(sess.key.clone(), prev);
        crate::letout::revoke_bot_in(support, &bot_id, &sess.key, Some(&granted));
        return Err(words(e));
    }
    crate::letout::revoke_other_bots_in(support, &bot_id, &sess.key);
    Ok(Some(at))
}

/// The request another device makes the change `op` with (actions/bots.rs), for the ones the command
/// is refused: writing to a bot and answering it as you, and what it has commands of its own for.
fn asked_as(op: &crate::bots::Op) -> Option<&'static str> {
    use crate::bots::Op;
    match op {
        Op::Send { .. } => Some(api::BOT_SEND),
        // What it's sent first goes as yours too, and so does what its schedules send it. One with
        // neither is saved as any bot is.
        Op::Make { first, wakes, .. } if !first.trim().is_empty() || !wakes.is_empty() => Some(api::BOT_SEND),
        // Work given to a bot in this call is from you, and taken back by you.
        Op::HandOver { .. } => Some(api::BOT_SEND),
        Op::Answer { .. } => Some(api::BOT_ANSWER),
        Op::DismissAsk { .. } => Some(api::BOT_DISMISS),
        Op::Pause { .. } => Some(api::BOT_PAUSE),
        Op::Fresh { .. } => Some(api::BOT_FRESH),
        _ => None,
    }
}

/// Applies a change to the bots (`calls::bot_op`).
pub(super) fn bot_op(c: &Ctx, mut op: crate::bots::Op, face: Option<crate::emblems::DrawnFace>) -> Result<crate::bots::OpResult, String> {
    if let Some(asked) = asked_as(&op) {
        windows_own(c, asked, &serde_json::Value::Null)?;
    }
    if let crate::bots::Op::Adopt { session, .. } = &op {
        may_adopt(c, session)?;
    }
    let cfg = config::current().map_err(words)?;
    let board = c.engine.board();
    if let Some(result) = actions::linked::remote_op(&c.asker(), &mut op) {
        return result;
    }
    if let Some(result) = put_away_there(c, &op) {
        return result;
    }
    if let (crate::bots::Op::Save { bot } | crate::bots::Op::Adopt { bot, .. } | crate::bots::Op::Make { bot, .. }, Some(face)) = (&mut op, face) {
        // Only a bot that will save wears it.
        if let Some(why) = crate::bots::wont_save(bot, &cfg) {
            return Err(why);
        }
        if bot.id.is_empty() {
            bot.id = crate::bots::new_id();
        }
        bot.drawn = Some(util::now_ms());
        bot.drawn_as = face.asked.clone();
        c.engine.bot_face(&bot.id, face);
    }
    if let Some(saved) = crate::sharing::network::copies::shared_save(&c.engine, &cfg, &op, || team_caller(c)) {
        return saved;
    }
    // Your answer to an ask for its helpers goes on to them once it's answered.
    let support = config::support_dir();
    let passing = actions::bots::passing_on(&support, &board, &op);
    let done = crate::bots::apply_op(op, None, Some(&board), &cfg, util::now_ms()).map_err(words)?;
    actions::bots::pass_on(&c.engine, &support, passing, util::now_ms());
    Ok(done)
}

/// Merges a PR chosen on a bot's ask (`calls::bot_merge`).
pub(super) fn bot_merge(c: &Ctx, bot: String, ask: String, head: String) -> Result<crate::bots::merge::Picked, String> {
    app_only(c, "A PR a bot's ask merges is merged only by your click on the ask in Codealong.")?;
    crate::bots::merge::merge_for(&c.engine, &bot, &ask, &head)
}

/// Archives idle sessions chosen on a bot's ask (`calls::bot_archive`), locally or on the linked
/// machine the bot runs on.
pub(super) fn bot_archive(c: &Ctx, bot: String, ask: String, keys: Vec<String>) -> Result<crate::bots::archive::Picked, String> {
    app_only(c, "Sessions a bot's ask offers to archive are archived only by your click on the ask in Codealong.")?;
    if let Some((device, own)) = crate::peerfeed::split_remote(&bot) {
        return actions::linked::remote_archive(&c.asker(), device, own.to_string(), ask, keys);
    }
    crate::bots::archive::pick_in(&config::support_dir(), &c.engine, &bot, &ask, &keys, util::now_ms())
}

/// Reads a page of a bot's conversation, locally or from the machine it runs on (`calls::bot_conversation`).
pub(super) fn bot_conversation(c: &Ctx, bot: String, before: Option<u32>, limit: u32) -> Result<crate::bots::voice::Conversation, String> {
    if let Some((device, id)) = crate::peerfeed::split_remote(&bot) {
        let ask = actions::params::BotPage { bot: id.into(), before, limit };
        let page = actions::run_on(&c.engine, &c.peers, api::BOT_CONVERSATION, Some(device), ask);
        let page = if before.is_none() { newest_there(c, device, peers::Talk::Bot(id), page)? } else { page? };
        let mut page: crate::bots::voice::Conversation = actions::typed(page)?;
        let me = c.peers.view().me.short;
        for entry in &mut page.entries {
            entry.session = crate::bots::home::relative(&entry.session, device, &me);
            crate::peerfeed::qualify_about(device, &me, &mut entry.about);
            crate::bots::voice::ran_elsewhere(entry);
        }
        return Ok(page);
    }
    Ok(crate::bots::voice::page_in(&config::support_dir(), &bot, before, limit.clamp(1, 1_000)))
}

/// Attaches a local session under a bot as its helper (`calls::attach_bot_session`).
pub(super) fn attach_bot_session(
    c: &Ctx,
    bot: String,
    session: String,
    note: Option<String>,
    wake: Option<bool>,
    allow_boundary: Option<bool>,
) -> Result<Option<i64>, String> {
    ensure_user_caller(c)?;
    let cfg = config::current().map_err(words)?;
    attach_bot_session_in(
        c,
        &config::support_dir(),
        &cfg,
        &bot,
        &session,
        note.as_deref(),
        wake.unwrap_or(true),
        allow_boundary.unwrap_or(false),
        util::now_ms(),
    )
}

/// Normalizes a bot identifier from windows or routes: strips an optional `bot:` prefix on either
/// local (`bot:b-1`) or remote (`@mini:bot:b-1`) keys.
fn normalize_bot_id(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Some((device, own)) = crate::peerfeed::split_remote(trimmed) {
        let own = own.strip_prefix(crate::bots::PREFIX).unwrap_or(own);
        return crate::peerfeed::remote_key(device, own);
    }
    trimmed.strip_prefix(crate::bots::PREFIX).unwrap_or(trimmed).to_string()
}

/// Sentence describing where a queued `Op::Send` to `item` went, based on its session state.
fn queued_bot_message(board: &crate::model::Board, item: &crate::bots::Item) -> String {
    let name = &item.bot.name;
    let Some(key) = item.session.as_deref() else {
        return format!("Sent to {name}: a session starts for it.");
    };
    match board.session(key).map(|(_, s)| s) {
        Some(s) if crate::send::waits_on_you(s) => format!("Queued for {name}: it gets this once its prompt is answered."),
        Some(s) if crate::bots::past_cap(s) => format!("Its session had grown past {}k tokens of context, so {name} takes this in a new one.", crate::bots::CONTEXT_CAP / 1000),
        Some(s) if !s.live => format!("Sent to {name}: its session resumes out of sight."),
        _ => format!("Sent to {name}."),
    }
}

/// Sends a user message to a bot (local or linked), picking the delivery path at send time:
/// a live session that isn't prompt-held or outgrown gets the normal live send (steering +
/// immediate feedback), while a stopped, missing, prompt-held or outgrown bot goes through
/// `Op::Send` so the bot runner wakes or queues it cleanly out of sight. A bare id whose bot has
/// moved to another connected Mac still resolves to its current home.
pub(super) fn send_to_bot(c: &Ctx, id: String, text: String, now: bool) -> Result<api::Sent, String> {
    app_only(c, "Writing to a bot as yourself is for Codealong's windows: use `codealong bot send` from a terminal or session.")?;
    let id = normalize_bot_id(&id);
    if crate::peerfeed::split_remote(&id).is_some() {
        return actions::linked::remote_send(&c.asker(), id, text, now);
    }
    let board = c.engine.board();
    if let Some(item) = crate::bots::find_item(&board.bots, &id) {
        if let Some(key) = crate::bots::live_session(&board, item, now) {
            return actions::send_live_bot(&c.engine, key, text, now);
        }
        if crate::send::shell_command(&text) {
            return Err("A `!` command runs only in a live session that isn't waiting on a prompt or past its context cap.".into());
        }
        let cfg = config::current().map_err(words)?;
        crate::bots::apply_op(crate::bots::Op::Send { id: item.bot.id.clone(), text }, None, Some(&board), &cfg, util::now_ms()).map_err(words)?;
        return Ok(crate::send::to_bot(queued_bot_message(&board, item)));
    }
    if let Some(remote) = c.peers.remote_bot_by_bare_id(&id) {
        return actions::linked::remote_send(&c.asker(), remote, text, now);
    }
    Err(format!("There's no bot named {id} on this machine or any connected machine."))
}

/// Parses a bot parent reference from `StartSpec::from` (`bot:<id>` or `@<device>:bot:<id>`).
fn parse_bot_parent(raw: &str) -> Option<(Option<String>, String)> {
    let trimmed = raw.trim();
    if let Some((device, own)) = crate::peerfeed::split_remote(trimmed) {
        let bare = own.strip_prefix(crate::bots::PREFIX)?;
        return (!bare.is_empty()).then(|| (Some(device.to_string()), bare.to_string()));
    }
    let bare = trimmed.strip_prefix(crate::bots::PREFIX)?;
    (!bare.is_empty()).then(|| (None, bare.to_string()))
}

/// Starts a session from the quick panel, either standalone or as a reporting helper under a local
/// or linked bot when `spec.from` names one with `spec.helper && spec.report`.
pub(super) fn start_from_quick(c: &Ctx, spec: crate::start::StartSpec, allow_boundary: Option<bool>) -> Result<crate::start::Started, String> {
    let started = if spec.helper && spec.report && spec.from.as_deref().and_then(parse_bot_parent).is_some() {
        start_under_bot(c, spec.clone(), allow_boundary.unwrap_or(false))?
    } else {
        actions::typed(actions::run(&c.engine, &c.peers, api::START, &spec.lane_id, actions::params::Start { spec: spec.clone() })?)?
    };
    if crate::peerfeed::split_remote(&spec.lane_id).is_none() {
        crate::start::note(&c.engine, &spec);
    }
    Ok(started)
}

fn start_under_bot(c: &Ctx, spec: crate::start::StartSpec, allow_boundary: bool) -> Result<crate::start::Started, String> {
    let cfg = config::current().map_err(words)?;
    start_under_bot_with_cfg(c, &config::support_dir(), &cfg, spec, allow_boundary)
}

fn append_note(message: Option<String>, note: String) -> Option<String> {
    Some(match message.map(|m| m.trim().to_string()).filter(|m| !m.is_empty()) {
        Some(existing) => format!("{existing} {note}"),
        None => note,
    })
}

/// Records the bot's start-under notice and optional boundary override after a local helper starts.
/// Fails closed when the launcher returned no session key (e.g. Codex/OpenCode in a terminal) or
/// persisting the grant failed, telling the user via `Started.message` rather than dropping the
/// requested override silently.
fn finalize_local_start_under(
    support: &Path,
    bot: &crate::bots::Bot,
    lane_label: &str,
    mut started: crate::start::Started,
    boundaries: &[String],
    allow_boundary: bool,
    now: i64,
) -> crate::start::Started {
    let want_override = allow_boundary && !boundaries.is_empty();
    match started.key.clone() {
        Some(key) => {
            let granted = if want_override {
                match crate::letout::grant_bot_in(support, &bot.id, &key, boundaries, now) {
                    Ok(_) => true,
                    Err(e) => {
                        eprintln!("Couldn't grant bot boundary override in let-out.json: {e:#}");
                        started.message = append_note(
                            started.message,
                            format!(
                                "Started without saving the boundary override for {} ({e:#}), so {} will ask before reading it.",
                                bot.name, bot.name
                            ),
                        );
                        false
                    }
                }
            } else {
                false
            };
            let _ = crate::bots::queue_started_under(support, &bot.id, &key, lane_label, Some(&key), None, boundaries, granted);
        }
        None if want_override => {
            started.message = append_note(
                started.message,
                format!(
                    "Started without letting {} read across {}: this launch didn't report a session ID, so {} will ask before reading it.",
                    bot.name,
                    crate::bots::named_boundaries(boundaries),
                    bot.name,
                ),
            );
        }
        None => {}
    }
    started
}

fn start_under_bot_with_cfg(c: &Ctx, support: &Path, cfg: &config::Config, spec: crate::start::StartSpec, allow_boundary: bool) -> Result<crate::start::Started, String> {
    app_only(c, "Starting a session under a bot from the quick panel is for Codealong's windows: use `codealong start --helper --report` from the bot itself.")?;
    let (mut bot_device, bare_id) = spec.from.as_deref().and_then(parse_bot_parent).ok_or("Missing target bot.")?;
    let board = c.engine.board();
    // If the bot moved to a linked Mac since the project config was written, follow its bare id.
    if bot_device.is_none() && crate::bots::find_item(&board.bots, &bare_id).is_none() {
        if let Some(remote) = c.peers.remote_bot_by_bare_id(&bare_id) {
            if let Some((dev, own)) = crate::peerfeed::split_remote(&remote) {
                bot_device = Some(dev.to_string());
                let _ = own;
            }
        }
    }
    let lane_remote = crate::peerfeed::split_remote(&spec.lane_id).map(|(d, own)| (d.to_string(), own.to_string()));
    let now = util::now_ms();
    match (bot_device, lane_remote) {
        // Case A: local bot + local lane.
        (None, None) => {
            let (item, boundaries) = crate::bots::check_start_under(&board, cfg, &bare_id, &spec.account, now)?;
            let lane_label = board.lanes.iter().find(|l| l.id == spec.lane_id).map(|l| l.callsign.clone()).unwrap_or_default();
            let run_spec = crate::start::StartSpec { from: Some(format!("bot:{}", item.bot.id)), helper: true, report: true, ..spec };
            let author = crate::acp::QueueAuthor::from_sender(&crate::send::Sender::You);
            let started = crate::start::start_here_as(&c.engine, &run_spec, author, None).map_err(words)?;
            Ok(finalize_local_start_under(support, &item.bot, &lane_label, started, &boundaries, allow_boundary, now))
        }
        // Case B: linked bot + lane on that same linked Mac.
        (Some(bot_dev), Some((lane_dev, own_lane))) if bot_dev == lane_dev => {
            let remote_spec = crate::start::StartSpec { lane_id: own_lane, todos: Vec::new(), from: None, helper: true, report: true, ..spec };
            actions::linked::remote_start_helper(&c.asker(), &bot_dev, bare_id, None, remote_spec)
        }
        // Case C: linked bot on Mac B + local lane on Mac A.
        (Some(bot_dev), None) => {
            if crate::boundary::group_of(cfg, &spec.account).is_some() {
                return Err("A helper in a boundary stays on its own machine.".into());
            }
            let lane_label = board.lanes.iter().find(|l| l.id == spec.lane_id).ok_or("That worktree just changed. Try again.")?.callsign.clone();
            let ticket = crate::start::new_session_id();
            actions::linked::remote_register_helper(&c.asker(), &bot_dev, bare_id.clone(), ticket.clone(), lane_label)?;
            let owner = crate::peerfeed::remote_key(&bot_dev, &format!("bot:{bare_id}"));
            let run_spec = crate::start::StartSpec { from: Some(format!("{owner}#{ticket}")), helper: true, report: true, ..spec };
            let author = crate::acp::QueueAuthor::from_sender(&crate::send::Sender::You);
            crate::start::start_here_as(&c.engine, &run_spec, author, None).map_err(words)
        }
        // Case D: local bot on Mac A + remote lane on Mac B.
        (None, Some((lane_dev, own_lane))) => {
            let (b, archived) = c.engine.snapshot();
            let item = crate::bots::find_item(&b.bots, &bare_id).ok_or_else(|| format!("There's no bot named {bare_id}."))?;
            crate::bots::available(&item.bot).map_err(words)?;
            let reader = actions::boundary_reader_for(cfg, &b, &archived, &actions::From::Device);
            if reader.as_ref().is_some_and(|r| crate::bots::kept_out(cfg, r, item)) {
                return Err("This bot works inside a boundary and can't take helpers on another machine.".into());
            }
            let ticket = crate::start::new_session_id();
            let owner = format!("bot:{}", item.bot.id);
            let session = item.session.as_deref().or(item.kept.as_deref()).unwrap_or("");
            crate::delegation::register(&ticket, &lane_dev, &owner, session)?;
            let remote_spec = crate::start::StartSpec { lane_id: own_lane, todos: Vec::new(), from: None, helper: true, report: true, ..spec };
            let started = actions::linked::remote_start_helper(&c.asker(), &lane_dev, item.bot.id.clone(), Some(ticket.clone()), remote_spec)?;
            let _ = crate::bots::queue_started_under(support, &item.bot.id, started.key.as_deref().unwrap_or(&ticket), &lane_dev, started.key.as_deref(), Some(&lane_dev), &[], false);
            Ok(started)
        }
        // Case E: bot on Mac B, lane on Mac C.
        (Some(_), Some(_)) => Err("Start under a bot on its own machine or this machine (or switch to On its own).".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Board, ContextUse, Lane, Session, Status};

    fn board_with(session: Option<Session>) -> (Board, crate::bots::Item) {
        let key = session.as_ref().map(|s| s.key.clone());
        let item = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-1".into(), slug: "atlas".into(), name: "Atlas".into(), ..Default::default() },
            session: key,
            ..Default::default()
        };
        let lanes = match session {
            Some(s) => vec![Lane { ..crate::fixtures::lane("/p/api", vec![s]) }],
            None => vec![],
        };
        (Board { lanes, bots: vec![item.clone()], ..Default::default() }, item)
    }

    #[test]
    fn normalizes_bot_ids_with_or_without_prefix_and_device() {
        assert_eq!(normalize_bot_id("b-1"), "b-1");
        assert_eq!(normalize_bot_id("bot:b-1"), "b-1");
        assert_eq!(normalize_bot_id("@mini:b-1"), "@mini:b-1");
        assert_eq!(normalize_bot_id("@mini:bot:b-1"), "@mini:b-1");
        assert_eq!(parse_bot_parent("bot:b-1"), Some((None, "b-1".into())));
        assert_eq!(parse_bot_parent("@mini:bot:b-1"), Some((Some("mini".into()), "b-1".into())));
        assert_eq!(parse_bot_parent("claude:a:1"), None);
    }

    #[test]
    fn live_session_picks_direct_delivery_only_when_live_not_waiting_and_within_cap() {
        let mut live = Session { status: Status::Idle, live: true, ..crate::fixtures::session("c:1") };
        let (b, item) = board_with(Some(live.clone()));
        assert_eq!(crate::bots::live_session(&b, &item, false), Some("c:1"));

        // Stopped session goes through Op::Send (resumes out of sight).
        live.live = false;
        live.status = Status::Stopped;
        let (b, item) = board_with(Some(live.clone()));
        assert_eq!(crate::bots::live_session(&b, &item, false), None);
        assert!(queued_bot_message(&b, &item).contains("resumes out of sight"));

        // Prompt-held session (harness permission/question, not a plain reply-ask) goes through Op::Send.
        live.live = true;
        live.status = Status::Needs;
        live.asks = false;
        let (b, item) = board_with(Some(live.clone()));
        assert_eq!(crate::bots::live_session(&b, &item, false), None);
        assert!(queued_bot_message(&b, &item).contains("once its prompt is answered"));

        // Outgrown session goes through Op::Send unless steering into a running turn.
        live.status = Status::Idle;
        live.context = Some(ContextUse { used: crate::bots::CONTEXT_CAP + 1, window: Some(1_000_000) });
        let (b, item) = board_with(Some(live.clone()));
        assert_eq!(crate::bots::live_session(&b, &item, false), None);
        assert!(queued_bot_message(&b, &item).contains("takes this in a new one"));

        live.status = Status::Working;
        let (b, item) = board_with(Some(live));
        assert_eq!(crate::bots::live_session(&b, &item, false), None);
        assert_eq!(crate::bots::live_session(&b, &item, true), Some("c:1"));

        // Missing session goes through Op::Send.
        let (b, item) = board_with(None);
        assert_eq!(crate::bots::live_session(&b, &item, false), None);
        assert!(queued_bot_message(&b, &item).contains("a session starts for it"));

        // A `!` shell command is refused rather than queued via Op::Send when the bot has no live session.
        let ctx = Ctx {
            engine: crate::engine::Handle::over(b),
            peers: peers::Peers::for_tests(),
            reviews: Default::default(),
            caller: crate::calls::Caller::User,
        };
        let err = send_to_bot(&ctx, "b-1".into(), "!git status".into(), false).unwrap_err();
        assert!(err.contains("`!` command"), "{err}");
    }

    #[test]
    fn start_under_bot_enforces_window_caller_boundaries_and_machine_topology() {
        let mut cfg = crate::config::Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg { name: "corp".into(), accounts: vec!["corp-claude".into()], require_commercial: false, ..Default::default() });
        let archived_bot = crate::bots::Item {
            bot: crate::bots::Bot { id: "b-arch".into(), slug: "arch".into(), name: "Archived".into(), archived_at: Some(10), ..Default::default() },
            ..Default::default()
        };
        let board = Board { lanes: vec![crate::fixtures::lane("/p/api", vec![])], bots: vec![archived_bot], ..Default::default() };
        let spec = crate::start::StartSpec {
            lane_id: "/p/api".into(),
            account: "corp-claude".into(),
            place: crate::start::Place::Background,
            prompt: "Tweak button".into(),
            model: None,
            effort: None,
            worktree: false,
            todos: vec![],
            from: Some("bot:b-arch".into()),
            helper: true,
            report: true,
            incognito: false,
            picked_by: None,
        };
        // Non-window callers cannot use the quick-panel start-under-bot path.
        let cmd_ctx = Ctx {
            engine: crate::engine::Handle::over(board.clone()),
            peers: peers::Peers::for_tests(),
            reviews: Default::default(),
            caller: crate::calls::Caller::Agent("claude:a:1".into()),
        };
        assert!(start_under_bot(&cmd_ctx, spec.clone(), false).unwrap_err().contains("Codealong's windows"));

        let user_ctx = Ctx { caller: crate::calls::Caller::User, ..cmd_ctx };
        let dir = crate::fixtures::scratch("start-under-bot-calls");
        // Case E (two distinct remote devices) is refused clearly.
        let case_e = crate::start::StartSpec { lane_id: "@studio:/p/api".into(), from: Some("@mini:bot:b-1".into()), ..spec.clone() };
        assert!(start_under_bot(&user_ctx, case_e, false).unwrap_err().contains("On its own"));

        // Case C refuses when local lane is missing (without needing a connected peer) or account is in a boundary.
        let missing_lane = crate::start::StartSpec { lane_id: "/p/missing".into(), account: "personal".into(), from: Some("@mini:bot:b-1".into()), ..spec.clone() };
        let err = start_under_bot_with_cfg(&user_ctx, &dir, &cfg, missing_lane, false).unwrap_err();
        assert!(err.contains("worktree"), "{err}");
        let boundary_c = crate::start::StartSpec { from: Some("@mini:bot:b-1".into()), ..spec.clone() };
        let err = start_under_bot_with_cfg(&user_ctx, &dir, &cfg, boundary_c, false).unwrap_err();
        assert!(err.contains("boundary"), "{err}");

        // Case A refuses archived bot.
        let err = start_under_bot_with_cfg(&user_ctx, &dir, &cfg, spec, false).unwrap_err();
        assert!(err.contains("archived"), "{err}");
    }

    #[test]
    fn finalize_local_start_under_reports_dropped_boundary_override_on_keyless_or_save_error() {
        let dir = crate::fixtures::scratch("finalize-start-under-boundary");
        let bot = crate::bots::Bot { id: "b-personal".into(), slug: "personal".into(), name: "Personal".into(), ..Default::default() };
        let boundaries = vec!["work".to_string()];

        // 1. Keyless start (e.g. Codex/OpenCode in a terminal) with allow_boundary=true fails closed
        // and explains on Started.message that the requested override was not applied.
        let keyless_dir = dir.join("keyless");
        std::fs::create_dir_all(&keyless_dir).unwrap();
        let keyless = crate::start::Started { key: None, message: Some("Opened in Ghostty.".into()) };
        let out = finalize_local_start_under(&keyless_dir, &bot, "finances", keyless, &boundaries, true, 100);
        assert!(!keyless_dir.join("let-out.json").exists(), "must not write a grant without a session key");
        let msg = out.message.as_deref().unwrap_or("");
        assert!(msg.contains("Opened in Ghostty.") && msg.contains("Started without letting Personal read across the boundary work"), "{msg}");

        // Without allow_boundary, a keyless start leaves Started.message untouched.
        let untouched = finalize_local_start_under(
            &keyless_dir,
            &bot,
            "finances",
            crate::start::Started { key: None, message: Some("Opened in Ghostty.".into()) },
            &boundaries,
            false,
            100,
        );
        assert_eq!(untouched.message.as_deref(), Some("Opened in Ghostty."));

        // 2. When persisting let-out.json fails, Started.message tells the user and the bot's notice
        // reflects that the helper stayed inside its boundary.
        let err_dir = dir.join("grant-err");
        std::fs::create_dir_all(err_dir.join("let-out.json")).unwrap();
        let keyed = crate::start::Started { key: Some("codex:work:s1".into()), message: None };
        let out = finalize_local_start_under(&err_dir, &bot, "finances", keyed, &boundaries, true, 200);
        assert!(out.message.as_deref().is_some_and(|m| m.contains("Started without saving the boundary override for Personal")), "{:?}", out.message);
        let runs = crate::schedules::load_runs_in(&err_dir).unwrap();
        assert!(runs.of["b-personal"].next_wake[0].text.contains("runs inside the boundary work"));

        // 3. Normal keyed start with allow_boundary=true persists the grant cleanly without mutating message.
        let ok_dir = dir.join("ok");
        std::fs::create_dir_all(&ok_dir).unwrap();
        let ok = finalize_local_start_under(
            &ok_dir,
            &bot,
            "finances",
            crate::start::Started { key: Some("claude:work:s2".into()), message: None },
            &boundaries,
            true,
            300,
        );
        assert_eq!(ok.message, None);
        let kept: crate::letout::Store = serde_json::from_str(&std::fs::read_to_string(ok_dir.join("let-out.json")).unwrap()).unwrap();
        assert!(kept.lets_in("bot:b-personal", "claude:work:s2", "work"));
        let runs = crate::schedules::load_runs_in(&ok_dir).unwrap();
        assert!(runs.of["b-personal"].next_wake[0].text.contains("let you read it across the boundary work"));
    }
}
