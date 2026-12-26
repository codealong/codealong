//! Bot calls invoked from Codealong's windows (`calls.rs`): applying bot ops, merging a PR from a
//! bot's ask, paging a bot's conversation, and attaching a local session under a bot.

use std::path::Path;

use crate::util::words;
use crate::{actions, api, config, peers, prmerge, util};

use super::who::{app_only, ensure_user_caller, team_caller, user_only};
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

/// Core implementation of `attach_bot_session` parameterized by `support` and `cfg` for testing.
pub(super) fn attach_bot_session_in(
    c: &Ctx,
    support: &Path,
    cfg: &config::Config,
    bot: &str,
    session: &str,
    note: Option<&str>,
    wake: bool,
    now: i64,
) -> Result<Option<i64>, String> {
    ensure_user_caller(c)?;
    let board = c.engine.board();
    let (item, lane, sess) = crate::bots::check_attach(&board, cfg, bot, session, now)?;
    let bot_id = item.bot.id.clone();
    let _guard = crate::bots::home::lock(support).map_err(words)?;
    crate::bots::home::stationary(support, &bot_id).map_err(words)?;
    let may_send = item.bot.may.send;
    let lane = lane.clone();
    let sess = sess.clone();
    let Some((at, prev)) = c.engine.attach_bot(sess.key.clone(), bot_id.clone()) else {
        return Err("Codealong's engine didn't answer in time.".into());
    };
    let queued = if wake {
        crate::bots::post_attached(support, &bot_id, &lane, &sess, note, may_send, now).map(|_| ())
    } else {
        crate::bots::queue_attached(support, &bot_id, &lane, &sess, note, may_send)
    };
    if let Err(e) = queued {
        let _ = c.engine.restore_bot_attach(sess.key.clone(), prev);
        return Err(words(e));
    }
    Ok(Some(at))
}

/// Applies a change to the bots (`calls::bot_op`).
pub(super) fn bot_op(c: &Ctx, mut op: crate::bots::Op, face: Option<crate::emblems::DrawnFace>) -> Result<crate::bots::OpResult, String> {
    if let crate::bots::Op::Adopt { session, .. } = &op {
        may_adopt(c, session)?;
    }
    let cfg = config::current().map_err(words)?;
    let board = c.engine.board();
    if let Some(result) = actions::linked::remote_op(c, &mut op) {
        return result;
    }
    if let Some(result) = put_away_there(c, &op) {
        return result;
    }
    if let (crate::bots::Op::Save { bot } | crate::bots::Op::Adopt { bot, .. }, Some(face)) = (&mut op, face) {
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
    if crate::peerfeed::split_remote(&bot).is_some() {
        return Err("That bot runs on another machine: pick its merge in Codealong there.".into());
    }
    let board = c.engine.board();
    let engine = c.engine.clone();
    let tell = |key: &str, text: &str| crate::send::tell(&engine, key, text).map(|_| ()).map_err(words);
    let hands = crate::bots::merge::Hands { read: &prmerge::merge_box, act: &prmerge::act, tell: &tell };
    let picked = crate::bots::merge::pick_in(&config::support_dir(), &board, &hands, &bot, &ask, &head, util::now_ms());
    match &picked {
        Ok(p) if p.merged => {
            c.engine.merged(&p.repo, p.number);
        }
        _ => c.engine.pr_changed(),
    }
    picked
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
pub(super) fn attach_bot_session(c: &Ctx, bot: String, session: String, note: Option<String>, wake: Option<bool>) -> Result<Option<i64>, String> {
    ensure_user_caller(c)?;
    let cfg = config::current().map_err(words)?;
    attach_bot_session_in(c, &config::support_dir(), &cfg, &bot, &session, note.as_deref(), wake.unwrap_or(true), util::now_ms())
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
        return actions::linked::remote_send(c, id, text, now);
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
        return actions::linked::remote_send(c, remote, text, now);
    }
    Err(format!("There's no bot named {id} on this machine or any connected machine."))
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
}
