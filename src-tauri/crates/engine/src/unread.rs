//! Telling the agents whose messages a session Codealong runs dropped unread what became of them.
//! acp's queue/unread.rs notes each such message as it's dropped, and words what its sender is told
//! (`words`); the server tells them here, on the next board that has finished its first scan, only
//! where the sender, or the copy it moved to, still runs on this Mac (wakeask.rs `live_sender`), and
//! as Codealong's own message, held while the sender waits on its user (outbox.rs
//! `send_or_hold_codealong`). serve.rs runs it on each board.

use crate::acp::unread::{self, To, Unread};
use crate::engine::Handle;
use crate::model::Board;

/// Whether a board is one to tell senders on: not while the first scan is under way (a new
/// server's, which a hand-over's drops come before), when none would show as running yet, nor
/// while this server hands over (`handing_over`, never cleared in it), when sessions it runs take
/// no message and what it noted goes to the next build (acp's `unread::hand_over`) rather than a
/// thread the exec ends.
fn tells_on(board: &Board, handing_over: bool) -> bool {
    board.rev > 0 && !board.loading && !handing_over
}

/// Tells the senders of what was dropped since the last board, where `tells_on` it. Board-driven
/// (serve.rs).
pub fn on_board(engine: &Handle, board: &Board) {
    if !tells_on(board, unread::handing_over()) {
        return;
    }
    let dropped = unread::take();
    if dropped.is_empty() {
        return;
    }
    let engine = engine.clone();
    // A send can wait on a session's queue locks, which whatever dropped these may still hold.
    std::thread::spawn(move || tell(&engine, dropped));
}

/// Tells each sender of `dropped` what became of its messages (`words`), naming each session they
/// were for as the board or the archive has it.
fn tell(engine: &Handle, dropped: Vec<Unread>) {
    let (board, archived) = engine.snapshot();
    let cfg = crate::config::current().ok();
    let origins = crate::origins::current();
    let reaches = |from: &str| crate::wakeask::live_sender(&board, &origins, from);
    let named = |to: &To| {
        let (account, id) = match to {
            To::Key(key) => return (key.clone(), board.session(key).or_else(|| archived.get(key)).map(|(_, s)| s.title.clone()).unwrap_or_default()),
            To::Hosted { account, id } => (account, id),
        };
        let shown = board.lanes.iter().flat_map(|l| &l.sessions).find(|s| s.hosted && s.account == *account && s.id == *id);
        if let Some(s) = shown {
            return (s.key.clone(), s.title.clone());
        }
        let harness = cfg.as_ref().and_then(|c| c.accounts.iter().find(|a| a.name == *account)).map(|a| crate::model::Harness::from_config(&a.harness));
        let key = harness.map_or_else(|| id.to_string(), |h| crate::model::Session::key_for(h, account, id));
        let title = archived.get(&key).map(|(_, s)| s.title.clone()).unwrap_or_default();
        (key, title)
    };
    for (to, text) in unread::words(&dropped, named, reaches, crate::util::now_ms()) {
        if let Err(e) = crate::outbox::send_or_hold_codealong_outcome(engine, &to, &text) {
            eprintln!("codealong: couldn't tell {to} its message wasn't taken in: {e:#}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a build noted and handed over, as the next build reads it (serve.rs `Handover`).
    fn handed(key: &str) -> Vec<Unread> {
        let said = format!("{key}: approve the atlas plan?");
        serde_json::from_value(serde_json::json!([{ "to": { "key": key }, "from": "claude:work:helper", "text": said, "at": 3, "ended": "restarted" }])).unwrap()
    }

    #[test]
    fn what_a_build_noted_waits_for_a_board_that_says_who_runs() {
        let noted = handed("claude:work:unread-waits-key");
        unread::take_over(noted.clone());
        // Before the first scan, a board can't say which senders run: nothing is taken.
        let engine = Handle::for_tests();
        on_board(&engine, &Board::default());
        on_board(&engine, &Board { rev: 1, loading: true, ..Board::default() });
        assert_eq!(unread::take_for("claude:work:unread-waits-key"), noted);
        // Nor does a board a server publishes as it hands over, whose notes go to the next build.
        let scanned = Board { rev: 2, ..Board::default() };
        assert!(tells_on(&scanned, false));
        assert!(!tells_on(&scanned, true));
    }
}
