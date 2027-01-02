//! Where what a command you ran for a session prints goes (terminal.rs `report_ended`) when a bot
//! keeps that session, or has gone on from it: the session that has its place, and not while the
//! bot moves to another machine.

use std::path::Path;

use crate::terminal::{Hold, WAITS_ON_PROMPT};

/// Where what a command you ran for the session `key` prints goes, by its key: that session, or
/// the one that goes on in its place, as any message for it does. That's the copy it moved to, on
/// the board or else archived since; and for a session its bot has gone on from
/// (`bots::takes_instead_of`), the one the bot keeps now, or while it keeps none the bot itself
/// (`bots::stand_in_key`), whose next session starts on it. None while a copy it moved to hasn't
/// shown yet, which it waits for: one whose key is known, or one that names itself only once it
/// has started (`origins::Store::moving_out`).
pub(crate) fn goes_to(origins: &crate::origins::Store, board: &crate::model::Board, archived: &crate::archived::ArchivedIndex, key: &str, now: i64) -> Option<String> {
    let there = |k: &str| board.session(k).is_some();
    let mut at = origins.follow_move(key, there);
    if !there(&at) {
        at = origins.follow_move(&at, |k| archived.contains(k));
    }
    if origins.moving_out(&at, now).is_some() || crate::origins::pending_handover_head(origins, board, &at, now).is_some_and(|copy| !archived.contains(&copy)) {
        return None;
    }
    Some(match super::takes_instead_of(board, archived, &at) {
        Some(bot) => bot.session.clone().unwrap_or_else(|| codealong_model::bots::stand_in_key(&bot.bot.id)),
        None => at,
    })
}

/// Whether what a command you ran printed goes to its session now (`report_ended`): waits while
/// its bot moves and drops once that bot has moved away (`bots/home.rs`), and waits while a
/// non-hosted session still sits at an open prompt (`session_waits_on_prompt`).
pub(crate) fn report_hold_for(support_dir: &Path, kept_by: Option<String>, waits_prompt: bool, waited: Option<&str>) -> Hold {
    let bot_waited = waited.filter(|w| *w != WAITS_ON_PROMPT);
    match super::home::report_hold(support_dir, kept_by, bot_waited) {
        Hold::Tell => {}
        hold => return hold,
    }
    if waits_prompt {
        return Hold::Wait(WAITS_ON_PROMPT.into());
    }
    Hold::Tell
}
