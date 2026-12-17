//! Moving where a session runs once it's free. `start::switch_place` refuses a session that's
//! taking a turn or waits on you (its call to allow, its questions, a link to open), since moving
//! it then would cut the turn off or leave what it asked unanswered. So a place picked for it in
//! Runs in while it's busy (`session-place` with `later`) is kept by the engine
//! (`SeenState::moving`, shown as `Session::moving_to`), and once its turn has ended and nothing
//! waits on you, the move is made as Runs in makes one (`actions::move_place`). Picking where it
//! runs now lets it stay; Move now stops it first instead (`session-place` with `stop`). One that
//! stopped running meanwhile, was archived or moved on is let go, and one whose move fails says
//! why in a notice.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use crate::config::Config;
use crate::engine::{Handle, Trouble};
use crate::model::{Board, Session};
use crate::start::Place;
use codealong_peer::api;

/// What a session waiting to move (`Session::moving_to`) is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Its turn runs or it waits on you: the move waits for that to end.
    Wait,
    /// It's free: it moves now.
    Now,
    /// It stopped running, was archived or moved on, or already runs there: nothing to move.
    LetGo,
}

/// What a session waiting to move to `place` is due.
pub fn due(s: &Session, place: Place) -> Due {
    if s.archived || s.moved_to.is_some() || (!s.live && !s.hosted) || crate::start::current_place(s) == Some(place) {
        Due::LetGo
    } else if busy(s).is_some() {
        Due::Wait
    } else {
        Due::Now
    }
}

/// What a session's move waits for, as Runs in says it (`src/switchPlace.ts`): its turn's end, or
/// your answer; None when it can move now.
pub fn busy(s: &Session) -> Option<&'static str> {
    if crate::harness::turn_running(s) {
        Some("its turn ends")
    } else if crate::send::waits_on_you(s) {
        Some("you’ve answered it")
    } else {
        None
    }
}

/// Moves a session to `place` once it's free, from Runs in: now when it already is; picking where
/// it runs lets it stay there. Says what will happen.
pub fn ask(engine: &Handle, cfg: &Config, key: &str, place: Place, sender: &crate::send::Sender) -> Result<api::Sent, String> {
    let board = engine.board();
    let (_, s) = board.session(key).ok_or_else(|| "Codealong doesn't list that session.".to_string())?;
    let said = |message: String| api::Sent { message, opened: false, fell_back: false, uncertain: false, queued: None, to_bot: false };
    let words = crate::start::place_words(place, cfg);
    if crate::start::current_place(s) == Some(place) {
        let waited = s.moving_to.is_some();
        engine.move_when_free(key, None);
        return Ok(said(if waited { format!("It stays {words}.") } else { format!("It's already running {words}.") }));
    }
    if !s.live && !s.hosted {
        return Err(format!("“{}” isn't running: go on with it where you want it.", s.title));
    }
    let Some(when) = busy(s) else {
        // Free already: it moves as Runs in moves it.
        return crate::actions::move_place(engine, key, place, sender, None);
    };
    engine.move_when_free(key, Some(place));
    Ok(said(format!("It goes on {words} once {when}.")))
}

/// The sessions whose move is under way, or being let go, so a board that comes meanwhile doesn't
/// start it again.
fn underway() -> &'static Mutex<HashSet<String>> {
    static UNDERWAY: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    UNDERWAY.get_or_init(Default::default)
}

/// Makes the moves that are due on `board`, and lets go those that can't be made, each on a
/// thread of its own: the engine is asked to forget the move, which it can't answer from the
/// board's own thread.
pub fn tick(engine: &Handle, board: &Board) {
    let waiting = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none());
    for s in waiting {
        let Some(place) = s.moving_to else { continue };
        let due = due(s, place);
        if due == Due::Wait || !underway().lock().is_ok_and(|mut u| u.insert(s.key.clone())) {
            continue;
        }
        let (engine, key, title) = (engine.clone(), s.key.clone(), s.title.clone());
        let done = key.clone();
        crate::throttle::background(
            "place-move",
            move || {
                let moved = match due {
                    Due::Now => crate::actions::move_place(&engine, &key, place, &crate::send::Sender::You, None).map(|_| ()).map_err(|why| format!("“{title}” didn't move: {why}")),
                    _ => Ok(()),
                };
                engine.move_when_free(&key, None);
                if due == Due::Now {
                    engine.went(Trouble::PlaceMove, moved);
                }
            },
            move |_| {
                if let Ok(mut u) = underway().lock() {
                    u.remove(&done);
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Status;

    #[test]
    fn a_move_waits_for_its_session_to_be_free() {
        let hosted = Session { hosted: true, status: Status::Idle, ..crate::fixtures::session("codex:codex:t1") };
        assert_eq!(due(&hosted, Place::Terminal), Due::Now);
        // Its turn runs, or it waits on you: not yet.
        let working = Session { live: true, status: Status::Working, ..hosted.clone() };
        assert_eq!(due(&working, Place::Terminal), Due::Wait);
        let asks = Session { status: Status::Needs, ..hosted.clone() };
        assert_eq!((busy(&asks), due(&asks, Place::Terminal)), (Some("you’ve answered it"), Due::Wait));
        // A finished turn waiting for you to read it isn't waiting on an answer.
        let unread = Session { status: Status::Unread, ..hosted.clone() };
        assert_eq!(due(&unread, Place::CodexApp), Due::Now);
        // Gone from where it ran, archived, moved on, or there already: let go.
        let stopped = Session { hosted: false, live: false, status: Status::Stopped, ..hosted.clone() };
        assert_eq!(due(&stopped, Place::Terminal), Due::LetGo);
        assert_eq!(due(&Session { archived: true, ..hosted.clone() }, Place::Terminal), Due::LetGo);
        assert_eq!(due(&Session { moved_to: Some("codex:codex2:t2".into()), ..hosted.clone() }, Place::Terminal), Due::LetGo);
        assert_eq!(due(&hosted, Place::Codealong), Due::LetGo);
    }

    #[test]
    fn the_place_picked_last_is_where_it_moves() {
        let mut seen = crate::state::SeenState::default();
        assert!(seen.move_when_free("k", Some(Place::Terminal), 1));
        assert!(!seen.move_when_free("k", Some(Place::Terminal), 2), "the same place again changes nothing");
        assert!(seen.move_when_free("k", Some(Place::CodexApp), 3));
        assert_eq!(seen.moving_of("k").map(|m| (m.place, m.at)), Some((Place::CodexApp, 3)));
        // Picking where it runs lets it stay.
        assert!(seen.move_when_free("k", None, 4));
        assert!(seen.moving_of("k").is_none() && !seen.move_when_free("k", None, 5));
    }
}
