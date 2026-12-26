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
