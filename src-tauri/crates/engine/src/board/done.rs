//! Done and Archived, the two stages of a session you've finished with. Mark as done ends it and
//! keeps what was made for it (its worktree, its background job's record) `[sessions]
//! keep_done_worktrees` days, so a session that comes back finds them as they were: it's Done.
//! The sweeps then clean them up (worktree_sweep.rs, job_sweep.rs), and once they have, it's
//! Archived. Archive cleans them up at once, so a session you archive is Archived straight away
//! (actions/done.rs `Leave`).
//!
//! Which sessions were marked done is kept with their archive (`ArchivedSession::done`), and
//! which of their worktrees haven't gone yet by the sweep (`worktree_sweep::waiting`); the windows
//! read the stage off `Session::done` (src/lanes.ts `isDone`, which mirrors `is_done`).

use super::*;

/// What's kept of a session marked done at `at`, for `wait_ms` (`worktree_sweep::wait_ms`):
/// `worktree` is the sweep's word on the worktree made for it, Some while that hasn't gone, with
/// why it's kept past its days where it is.
pub fn done_kept(at: i64, wait_ms: i64, worktree: Option<Option<&str>>) -> DoneKept {
    DoneKept { at, until: at.saturating_add(wait_ms), waits: worktree.is_some(), held: worktree.flatten().map(str::to_string), by_starter: false }
}

/// Lays what's kept of it over a session (`Session::done`): `done_at` is when it was marked done
/// (`SeenState::done_at`), and the rest as `done_kept` takes it. One that isn't archived any more
/// has nothing kept: it came back.
pub fn apply_done(s: &mut Session, done_at: Option<i64>, wait_ms: i64, worktree: Option<Option<&str>>) {
    s.done = done_at.filter(|_| s.archived).map(|at| done_kept(at, wait_ms, worktree));
}

/// Whether `s` is Done at `now`: marked done, with something still kept of it, within its days or
/// while its worktree hasn't gone. A session you archived, or one whose kept things are gone, is
/// Archived. News on a PR of a Done session's brings it back (prs.rs `done_primaries`, nudges.rs),
/// and so does more work from the session that started it and marked it done (agentdone.rs
/// `comes_back_for`), as it can come back whole. src/lanes.ts `isDone` mirrors it.
pub fn is_done(s: &Session, now: i64) -> bool {
    s.archived && s.done.as_ref().is_some_and(|d| d.waits || now < d.until)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::session;

    const DAY: i64 = DAY_MS;

    fn archived(done_at: Option<i64>, worktree: Option<Option<&str>>) -> Session {
        let mut s = Session { archived: true, ..session("a") };
        apply_done(&mut s, done_at, 3 * DAY, worktree);
        s
    }

    #[test]
    fn marked_done_is_done_for_its_days_then_archived() {
        let s = archived(Some(10 * DAY), None);
        assert_eq!(s.done, Some(DoneKept { at: 10 * DAY, until: 13 * DAY, ..Default::default() }));
        assert!(is_done(&s, 10 * DAY));
        assert!(is_done(&s, 13 * DAY - 1));
        assert!(!is_done(&s, 13 * DAY), "its days are up and nothing of it waits: Archived");
    }

    #[test]
    fn a_worktree_that_hasnt_gone_keeps_it_done_past_its_days() {
        let due = archived(Some(10 * DAY), Some(None));
        assert!(is_done(&due, 20 * DAY), "due, and the sweep hasn't taken it yet");
        let held = archived(Some(10 * DAY), Some(Some("its pull request is open")));
        assert_eq!(held.done.as_ref().and_then(|d| d.held.as_deref()), Some("its pull request is open"));
        assert!(is_done(&held, 40 * DAY));
    }

    #[test]
    fn archiving_alone_or_coming_back_keeps_nothing() {
        let plain = archived(None, None);
        assert_eq!(plain.done, None);
        assert!(!is_done(&plain, 0), "Archive cleans up at once: Archived");
        // Marked done, taken back, then archived: the worktree the sweep still has from then
        // doesn't make it Done, nor bring it back on its PR's news.
        let archived_after = archived(None, Some(Some("its pull request is open")));
        assert_eq!(archived_after.done, None);
        assert!(!is_done(&archived_after, 0));
        let mut back = session("a");
        apply_done(&mut back, Some(10 * DAY), 3 * DAY, Some(None));
        assert_eq!(back.done, None, "taken out of the archive, it's no longer done");
        assert!(!is_done(&back, 10 * DAY));
    }

    #[test]
    fn kept_at_once_is_archived_at_once() {
        // `[sessions] keep_done_worktrees = 0`: Mark as done keeps nothing.
        let mut s = Session { archived: true, ..session("a") };
        apply_done(&mut s, Some(10 * DAY), 0, None);
        assert!(!is_done(&s, 10 * DAY));
    }
}
