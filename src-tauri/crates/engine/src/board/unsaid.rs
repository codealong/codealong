//! A PR whose fixes went unsaid (`TurnKind::ReplyNeeded`), and once it's been quiet long enough for
//! its reviewer to be asked again (rerequest.rs), which the board's hash takes in too.

use crate::model::{Board, PrItem, TurnKind};

/// How long a PR is quiet before its reviewer is asked: a session pushing a run of fixes is done
/// by then, or says so itself.
pub const SETTLE_MS: i64 = 10 * 60_000;

/// Since when `pr`'s unsaid fixes have been quiet: its last update (a push is one, and so is
/// anything said) or its last commit, whichever came later. None unless its fixes went unsaid.
pub fn quiet_since(pr: &PrItem) -> Option<i64> {
    let turn = pr.turn.as_ref().filter(|t| t.kind == TurnKind::ReplyNeeded)?;
    Some(turn.since?.max(pr.updated_at))
}

/// The PRs on `board` whose unsaid fixes have been quiet `SETTLE_MS` at `now`. Nothing the windows
/// get says so, and it comes with time alone, so the board's hash takes it in (engine/publish.rs
/// `board_hash`), as reconnect.rs `lifted` is: the board that's composed then goes out, and `due`
/// runs on it.
pub fn settled(board: &Board, now: i64) -> Vec<&str> {
    board.prs.iter().filter(|p| quiet_since(p).is_some_and(|at| now - at >= SETTLE_MS)).map(|p| p.key.as_str()).collect()
}
