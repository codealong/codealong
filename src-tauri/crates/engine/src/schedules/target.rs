//! Target resolution and replacement for schedules that send to an existing session (`To::Session`)
//! or keep one going (`To::Thread`).
//!
//! - `target` / `target_in_index`: finds the session a schedule's runs go to across both the live
//!   `Board` and its extracted `ArchivedIndex`, following moves (`origins.json`) and bot handovers.
//!   A `To::Thread` schedule treats an archived session as over (returns `None` so the next run
//!   starts fresh); a `To::Session` schedule still resolves Done and Archived sessions so the
//!   runner can bring them back (`runner::bring_back`) and deliver the run.
//! - `in_place_of`: builds the replacement session when a `To::Session` target is truly gone (or
//!   locked inside an app's own archive). When the schedule's saved worktree has been removed,
//!   falls back to a surviving checkout of the same repo (preferring its main checkout) or a chat.
//! - `active_session_targets`: keys that harness readers keep loaded past the 14-day window while
//!   an unfinished `To::Session` schedule still points at them.
//! - `targeting_note` / `targeting_note_many`: concise warnings for Mark as done and Archive when
//!   active `To::Session` schedules still target the session being put away.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::archived::ArchivedIndex;
use crate::model::{Board, Lane, Origin, Session};
use crate::util::{expand, tilde};

use super::rule::Zone;
use super::runner::{self, Step};
use super::{clock_text, load_all_in, place, spent, Checkout, File, Item, Runs, Schedule, To, Track, WHAT_RUNS};

/// Why `in_place_of` is starting a new session instead of sending to the original target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReplaceReason {
    /// The target session is no longer on the board or in the archive (deleted or aged out).
    Gone,
    /// Unarchiving succeeded in Codealong, yet its harness (e.g. Claude app) still keeps it
    /// archived so it cannot be woken directly.
    LockedInArchive,
}

/// Looks up `key` on the live `board` first, then in its extracted `archived` index.
pub(crate) fn find<'a>(board: &'a Board, archived: &'a ArchivedIndex, key: &str) -> Option<(&'a Lane, &'a Session)> {
    board.session(key).or_else(|| archived.get(key))
}

/// The session a schedule's runs go to, as the board and its archive index have it now: its thread
/// or its session, followed to where it moved. A thread whose session (where it moved to) has been
/// archived, by Mark as done or `session done`, is over as one that left the board is, and its next
/// run starts a new one; a session the schedule was told to send to (`To::Session`) still gets its
/// runs, archived or not.
pub(crate) fn target(board: &Board, archived: &ArchivedIndex, s: &Schedule, track: Option<&Track>) -> Option<String> {
    target_in(board, archived, s, track, &crate::origins::current())
}

/// `target`, with the record of where sessions moved: a test's own.
pub(crate) fn target_in(board: &Board, archived: &ArchivedIndex, s: &Schedule, track: Option<&Track>, origins: &crate::origins::Store) -> Option<String> {
    target_in_index(board, archived, s, track, &origins.move_index())
}

/// `target`, reusing a prebuilt move index (`schedules::items`).
pub(crate) fn target_in_index(board: &Board, archived: &ArchivedIndex, s: &Schedule, track: Option<&Track>, moves: &crate::origins::MoveIndex<'_>) -> Option<String> {
    let key = match s.run.to {
        To::New | To::Command | To::Bot => return None,
        To::Thread => track.and_then(|t| t.thread.clone())?,
        // Once a resume or replacement has gone on with it as a copy, follow that copy even if it
        // has since been marked Done or Archived.
        To::Session => {
            let session = s.run.session.trim();
            track
                .filter(|t| t.follows.as_deref() == Some(session))
                .and_then(|t| t.thread.clone())
                .filter(|k| find(board, archived, k).is_some())
                .unwrap_or_else(|| session.to_string())
        }
    };
    let key = moves.moved_to(&key, |k| find(board, archived, k).is_some()).unwrap_or(key);
    // One of a bot's sessions that another has taken over from, sent to by name (a `--to me`
    // follow-up made before it was a bot's): the bot's session now.
    let key = match (s.run.to, find(board, archived, &key).filter(|(_, x)| !x.archived)) {
        (To::Session, None) => crate::bots::had(board, &key).and_then(|b| b.session.clone()).unwrap_or(key),
        _ => key,
    };
    let (_, session) = find(board, archived, &key)?;
    (s.run.to != To::Thread || !session.archived).then_some(key)
}

/// Every session the schedules' runs go to, bots' among them, on the board or off it: the one a
/// schedule names, the one its record has it keeping going, and where that moved to. Once it's off
/// the board the next run starts a new one, told to read this one's conversation (`in_place`), so
/// that stays (retention.rs).
pub(crate) fn all_sent_to(board: &Board, archived: &ArchivedIndex, file: &File, runs: &Runs, origins: &crate::origins::Store) -> HashSet<String> {
    let moves = origins.move_index();
    let mut keys = HashSet::new();
    for s in &file.schedules {
        let track = runs.of.get(&s.id);
        keys.extend(Some(s.run.session.trim()).filter(|k| s.run.to == To::Session && !k.is_empty()).map(String::from));
        keys.extend(track.and_then(|t| t.thread.clone()));
        keys.extend(target_in_index(board, archived, s, track, &moves));
    }
    keys
}

/// Session keys that harness readers keep loaded past the 14-day window (`engine/readers.rs`):
/// unfinished `To::Session` schedules (including paused ones, which may resume later), their
/// follow-on copy in `track.thread`, and any move destination recorded in `origins.json`.
pub(crate) fn active_session_targets(file: &File, runs: &Runs, origins: &crate::origins::Store, now: i64, zone: &dyn Zone) -> HashSet<String> {
    let moves = origins.move_index();
    let mut keys = HashSet::new();
    for s in &file.schedules {
        if s.run.to != To::Session || s.finished_at.is_some() {
            continue;
        }
        let track = runs.of.get(&s.id);
        if spent(s, track, now, zone).is_some() {
            continue;
        }
        let session = s.run.session.trim();
        let mut add = |k: &str| {
            if k.is_empty() {
                return;
            }
            keys.insert(k.to_string());
            if let Some(dest) = moves.moved_to(k, |_| true) {
                keys.insert(dest);
            }
        };
        add(session);
        if let Some(t) = track.filter(|t| t.follows.as_deref() == Some(session)).and_then(|t| t.thread.as_deref()) {
            add(t);
        }
    }
    keys
}

/// The session `key` went on as `copy`, which takes its place (actions.rs `hand_over`): each
/// schedule whose runs went to it, as its thread or as the session it sends to, goes to the copy
/// from now on. Not left to `target`, which follows only a move to another account: a copy in the
/// same account (a Claude Code background job's) can't be told from a fork you made there.
pub fn copy_takes_place(board: &Board, key: &str, copy: &str) -> anyhow::Result<()> {
    let origins = crate::origins::current();
    // A record from before moves took their place here names the session it moved from.
    copy_takes_place_in(&crate::config::support_dir(), key, copy, |k: &str| origins.moved_to(k, |m| board.session(m).is_some()))
}

/// `copy_takes_place` for the schedules and runs in `support`.
pub(super) fn copy_takes_place_in(support: &Path, key: &str, copy: &str, moved: impl Fn(&str) -> Option<String>) -> anyhow::Result<()> {
    // The bots among them: a bot's session goes on as a copy as any kept session does.
    let file = load_all_in(support)?;
    crate::store::change(&support.join("schedule-runs.json"), WHAT_RUNS, |runs: &mut Runs| follow_copy(&file, runs, key, copy, moved))?;
    Ok(())
}

/// `copy_takes_place` in `runs`, whether it changed anything, with `moved` saying where a session
/// moved to (`origins::Store::moved_to`). A schedule with no record yet has sent nothing to `key`,
/// and is left to arm as it would.
pub(super) fn follow_copy(file: &File, runs: &mut Runs, key: &str, copy: &str, moved: impl Fn(&str) -> Option<String>) -> bool {
    let mut changed = false;
    for s in &file.schedules {
        let Some(t) = runs.of.get_mut(&s.id) else { continue };
        let goes_to = match s.run.to {
            To::New | To::Command | To::Bot => continue,
            To::Thread => t.thread.clone(),
            To::Session => {
                let session = s.run.session.trim();
                Some(t.thread.clone().filter(|_| t.follows.as_deref() == Some(session)).unwrap_or_else(|| session.to_string()))
            }
        };
        let Some(goes_to) = goes_to else { continue };
        if goes_to != key && moved(&goes_to).as_deref() != Some(key) {
            continue;
        }
        t.thread = Some(copy.to_string());
        if s.run.to == To::Session {
            t.follows = Some(s.run.session.trim().to_string());
        }
        changed = true;
    }
    changed
}

/// A surviving local checkout of the repo whose worktree `s.run.folder` belonged to, once that
/// worktree has been removed: prefers the repo's main checkout (by `s.checkout`, then by path),
/// else the most recently active local worktree of the same repo. None when no checkout of that
/// repo is on the board.
pub(crate) fn replacement_lane<'a>(s: &Schedule, board: &'a Board) -> Option<&'a Lane> {
    let local = || board.lanes.iter().filter(|l| l.device.is_none());
    if let Some(c) = &s.checkout {
        let main = local().filter(|l| l.origin == Origin::Main && Checkout::of_repo(l, &c.repo)).max_by_key(|l| l.last_activity);
        if main.is_some() {
            return main;
        }
        let any = local().filter(|l| Checkout::of_repo(l, &c.repo)).max_by_key(|l| l.last_activity);
        if any.is_some() {
            return any;
        }
    }
    let dir: PathBuf = expand(s.run.folder.trim()).components().collect();
    if dir.as_os_str().is_empty() {
        return None;
    }
    // Worktrees kept under `<repo>/.codealong/worktrees/<slug>` or `<repo>/.claude/worktrees/<slug>`.
    let nested = local()
        .filter(|l| {
            let root = Path::new(&l.path);
            dir.starts_with(root.join(".codealong").join("worktrees")) || dir.starts_with(root.join(".claude").join("worktrees"))
        })
        .max_by_key(|l| (l.origin == Origin::Main, l.path.len()));
    if nested.is_some() {
        return nested;
    }
    // Sibling worktree named `<main>-*` / `<main>_*` / `<main>.*`, or a harness worktree whose
    // folder uniquely matches one main checkout's name (mirrors `board::SeedIndex::removed_worktree`).
    let mains: Vec<(&Path, &str, &Lane)> = local()
        .filter(|l| l.origin == Origin::Main)
        .filter_map(|l| {
            let p = Path::new(&l.path);
            Some((p.parent()?, p.file_name()?.to_str()?, l))
        })
        .collect();
    fn named(d: &Path) -> Option<&str> {
        d.file_name().and_then(|n| n.to_str())
    }
    let beside = |d: &Path| {
        let (parent, name) = (d.parent()?, named(d)?);
        let after = |main: &str| name.strip_prefix(main).and_then(|rest| rest.chars().next()).is_some_and(|c| matches!(c, '-' | '_' | '.'));
        mains.iter().filter(|(p, main, _)| *p == parent && after(main)).max_by_key(|(_, main, _)| main.len()).map(|(_, _, l)| *l)
    };
    let alike = |d: &Path| {
        let name = named(d)?;
        let mut found = mains.iter().filter(|(_, main, _)| *main == name);
        match (found.next(), found.next()) {
            (Some((_, _, l)), None) => Some(*l),
            _ => None,
        }
    };
    let ancestors: Vec<&Path> = dir.ancestors().collect();
    ancestors.iter().copied().find_map(beside).or_else(|| ancestors.into_iter().rev().find_map(alike))
}

/// A run for a session that's no longer on the board (or locked in its app's archive): a new
/// session in its place, in the schedule's folder (falling back to a surviving checkout of its repo
/// or a chat when its worktree was removed), on the account the session was on while that's yours
/// and not turned off (else as a new schedule's would), told whose place it takes and where that
/// session's conversation is, if its harness still keeps it. Its later runs go to the new one
/// (`Track::follows`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn in_place_of(
    board: &Board,
    cfg: &crate::config::Config,
    s: &Schedule,
    track: &Track,
    prompt: &str,
    todos: &[&crate::todos::Todo],
    now: i64,
    home: &Path,
    reason: ReplaceReason,
) -> Step {
    let (mut fresh, mut prompt) = in_place_with(cfg, s, track, prompt, reason, |a, was| crate::harness::adapter(was.harness).records(a, was).into_iter().find(|p| p.is_file()));
    let folder = s.run.folder.trim();
    if !folder.is_empty() && place(s, board).is_none() {
        let orig = tilde(&expand(folder));
        match replacement_lane(s, board) {
            Some(lane) => {
                fresh.run.folder = lane.path.clone();
                prompt.push_str(&format!(" Its worktree ({orig}) was removed, so you were started in {}.", tilde(Path::new(&lane.path))));
            }
            None => {
                fresh.run.folder.clear();
                prompt.push_str(&format!(" Its worktree ({orig}) was removed and no checkout of that repo is on the board, so you were started in a chat."));
            }
        }
    }
    runner::start_step(board, cfg, &fresh, &prompt, todos, now, home)
}

/// `in_place_of`'s new session, as a schedule to start and its prompt, with `record` finding a
/// session's conversation on an account.
#[cfg(test)]
pub(super) fn in_place(cfg: &crate::config::Config, s: &Schedule, track: &Track, prompt: &str, record: impl Fn(&crate::config::AccountCfg, &Session) -> Option<PathBuf>) -> (Schedule, String) {
    in_place_with(cfg, s, track, prompt, ReplaceReason::Gone, record)
}

fn in_place_with(
    cfg: &crate::config::Config,
    s: &Schedule,
    track: &Track,
    prompt: &str,
    reason: ReplaceReason,
    record: impl Fn(&crate::config::AccountCfg, &Session) -> Option<PathBuf>,
) -> (Schedule, String) {
    let session = s.run.session.trim();
    // The copy it went on as, where it did: the latest it sent to.
    let gone = track.thread.clone().filter(|_| track.follows.as_deref() == Some(session)).unwrap_or_else(|| session.to_string());
    let mut parts = gone.splitn(3, ':');
    let (harness, account, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let theirs = cfg.accounts.iter().find(|a| a.name == account && !a.disabled && a.harness == harness);
    let kept = theirs.filter(|_| !id.is_empty()).and_then(|a| record(a, &Session::new(crate::model::Harness::from_config(harness), account, id)));
    let why = match reason {
        ReplaceReason::Gone => "is gone",
        ReplaceReason::LockedInArchive => "is archived in its app and couldn't be reopened",
    };
    let said = match (kept, reason) {
        (Some(path), _) => format!("This schedule sends to the session {gone}, which {why}, so it started you in its place and sends its later runs to you. That session's conversation is in {}: read what you need of it first.", path.display()),
        (None, ReplaceReason::Gone) => format!("This schedule sends to the session {gone}, which is gone, its conversation with it, so it started you in its place and sends its later runs to you."),
        (None, ReplaceReason::LockedInArchive) => format!("This schedule sends to the session {gone}, which {why}, so it started you in its place and sends its later runs to you."),
    };
    let mut fresh = s.clone();
    if let Some(a) = theirs {
        fresh.run.account = a.name.clone();
    }
    (fresh, format!("{}\n\n{said}", prompt.trim_end()))
}

/// Active (unpaused, unfinished) `To::Session` schedules currently pointing at `key`, using the
/// resolved `Item::thread` (which follows moves and copies) when present.
pub fn targeting<'a>(schedules: &'a [Item], key: &str) -> Vec<&'a Item> {
    schedules
        .iter()
        .filter(|i| {
            !i.schedule.paused
                && i.finished.is_none()
                && i.schedule.run.to == To::Session
                && i.thread.as_deref().unwrap_or(i.schedule.run.session.trim()) == key
        })
        .collect()
}

/// A concise, non-blocking note for Mark as done or Archive when one or more active `To::Session`
/// schedules still point at `key` and will wake it on their next run.
pub fn targeting_note(schedules: &[Item], key: &str, zone: &dyn Zone) -> Option<String> {
    format_targeting_note(&targeting(schedules, key), "this session", zone)
}

/// Like `targeting_note`, deduplicated across a batch of archived session keys.
pub fn targeting_note_many(schedules: &[Item], keys: &[&str], zone: &dyn Zone) -> Option<String> {
    let mut seen = HashSet::new();
    let matched: Vec<&Item> = keys
        .iter()
        .flat_map(|k| targeting(schedules, k))
        .filter(|i| seen.insert(i.schedule.id.as_str()))
        .collect();
    let what = if keys.len() == 1 { "this session" } else { "these sessions" };
    format_targeting_note(&matched, what, zone)
}

fn format_targeting_note(matched: &[&Item], what: &str, zone: &dyn Zone) -> Option<String> {
    match matched {
        [] => None,
        [one] => {
            let when = match one.next_at {
                Some(at) => format!(" (next {})", clock_text(at, zone)),
                None => " when it runs".to_string(),
            };
            Some(format!("The schedule “{}” still sends to {what} and will wake it{when}.", one.schedule.name.trim()))
        }
        [a, b] => Some(format!("The schedules “{}” and “{}” still send to {what} and will wake them.", a.schedule.name.trim(), b.schedule.name.trim())),
        more => Some(format!("{} schedules (“{}”, “{}”, and {} more) still send to {what} and will wake them.", more.len(), more[0].schedule.name.trim(), more[1].schedule.name.trim(), more.len() - 2)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{Harness, Status};
    use crate::schedules::rule::tests::{ms, Fake};
    use crate::schedules::{Run, When};

    fn sched_to(id: &str, session_key: &str, folder: &str) -> Schedule {
        Schedule {
            id: id.into(),
            name: id.into(),
            when: When::Fired,
            run: Run { to: To::Session, session: session_key.into(), folder: folder.into(), prompt: "Check back".into(), ..Run::default() },
            ..Schedule::default()
        }
    }

    fn claude_cfg() -> crate::config::Config {
        let mut cfg = crate::config::Config::default();
        cfg.accounts = vec![crate::config::AccountCfg {
            name: "work".into(),
            harness: "claude".into(),
            home: "~/.claude-work".into(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        }];
        cfg
    }

    #[test]
    fn target_resolves_archived_to_session_from_extracted_index_but_treats_archived_thread_as_over() {
        let mut sess = session("claude:work:s1");
        sess.status = Status::Idle;
        sess.archived = true;
        let mut board = Board { lanes: vec![lane("/repo", vec![sess])], ..Board::default() };
        let archived = ArchivedIndex::extract(&mut board);
        assert!(board.session("claude:work:s1").is_none(), "production extract removes archived sessions from lanes");
        assert!(archived.contains("claude:work:s1"));

        let to_sess = sched_to("s1", "claude:work:s1", "/repo");
        assert_eq!(target(&board, &archived, &to_sess, None).as_deref(), Some("claude:work:s1"));

        let to_thread = Schedule {
            id: "t1".into(),
            name: "t1".into(),
            when: When::Fired,
            run: Run { to: To::Thread, folder: "/repo".into(), prompt: "Check".into(), ..Run::default() },
            ..Schedule::default()
        };
        let track = Track { armed_at: 1, thread: Some("claude:work:s1".into()), ..Track::default() };
        assert_eq!(target(&board, &archived, &to_thread, Some(&track)), None);
    }

    #[test]
    fn target_follows_move_even_when_destination_is_archived_in_extracted_index() {
        let mut orig = session("claude:work:orig");
        orig.status = Status::Idle;
        orig.archived = true;
        let mut copy = session("codex:codex:copy");
        copy.status = Status::Idle;
        copy.archived = true;
        let mut board = Board { lanes: vec![lane("/repo", vec![orig, copy])], ..Board::default() };
        let archived = ArchivedIndex::extract(&mut board);
        let entry = crate::origins::Entry { from: "claude:work:orig".into(), how: crate::model::OriginHow::Fork, at: 150, helper: false, report: false, known: true };
        let origins = crate::origins::Store { sessions: [("codex:codex:copy".into(), entry)].into(), ..crate::origins::Store::default() };

        let s = sched_to("s1", "claude:work:orig", "/repo");
        assert_eq!(target_in(&board, &archived, &s, None, &origins).as_deref(), Some("codex:codex:copy"));
    }

    #[test]
    fn in_place_of_falls_back_to_surviving_repo_checkout_or_chat_when_worktree_removed() {
        let cfg = claude_cfg();
        let main = Lane { id: "/repos/web".into(), path: "/repos/web".into(), repo_slug: Some("acme/web".into()), origin: Origin::Main, last_activity: 50, ..lane("/repos/web", vec![]) };
        let other_wt = Lane { id: "/repos/web/.codealong/worktrees/other".into(), path: "/repos/web/.codealong/worktrees/other".into(), repo_slug: Some("acme/web".into()), origin: Origin::ClaudeApp, last_activity: 90, ..lane("/repos/web/.codealong/worktrees/other", vec![]) };
        let board = Board { lanes: vec![main.clone(), other_wt.clone()], ..Board::default() };

        // 1. Matches by `Schedule::checkout` and prefers main checkout over another worktree.
        let mut s = sched_to("s1", "claude:work:gone", "/repos/web/.codealong/worktrees/deleted-wt");
        s.checkout = Some(Checkout { repo: "acme/web".into(), branch: Some("feat".into()) });
        let step = in_place_of(&board, &cfg, &s, &Track::default(), "Follow up", &[], 1_000, Path::new("/home/me"), ReplaceReason::Gone);
        let Step::Start { spec } = step else { panic!("expected Step::Start, got {step:?}") };
        assert_eq!(spec.lane_id, "/repos/web");
        assert!(spec.prompt.contains("was removed, so you were started in /repos/web"));

        // 2. Without `checkout`, matches `<main>/.codealong/worktrees/<slug>` by path.
        let s_no_co = sched_to("s2", "claude:work:gone", "/repos/web/.claude/worktrees/deleted-wt");
        let Step::Start { spec } = in_place_of(&board, &cfg, &s_no_co, &Track::default(), "Follow up", &[], 1_000, Path::new("/home/me"), ReplaceReason::Gone) else { panic!("expected Step::Start") };
        assert_eq!(spec.lane_id, "/repos/web");

        // 3. When no main checkout survives, uses the most recently active surviving worktree of the repo.
        let wt_only = Board { lanes: vec![other_wt], ..Board::default() };
        let Step::Start { spec } = in_place_of(&wt_only, &cfg, &s, &Track::default(), "Follow up", &[], 1_000, Path::new("/home/me"), ReplaceReason::Gone) else { panic!("expected Step::Start") };
        assert_eq!(spec.lane_id, "/repos/web/.codealong/worktrees/other");

        // 4. When no checkout of the repo survives at all, falls back to a chat instead of failing.
        let empty = Board::default();
        let Step::Start { spec } = in_place_of(&empty, &cfg, &s, &Track::default(), "Follow up", &[], 1_000, Path::new("/home/me"), ReplaceReason::Gone) else { panic!("expected Step::Start") };
        assert_eq!(spec.lane_id, crate::config::chats_dir().to_string_lossy());
        assert!(spec.prompt.contains("started in a chat"));
    }

    #[test]
    fn active_session_targets_keeps_unfinished_and_moved_targets_and_skips_finished_or_spent() {
        let z = Fake::utc();
        let now = ms(&z, 2027, 1, 5, 12, 0);
        let active = sched_to("a", "claude:work:active", "/repo");
        let mut paused = sched_to("p", "claude:work:paused", "/repo");
        paused.paused = true;
        let mut finished = sched_to("f", "claude:work:finished", "/repo");
        finished.finished_at = Some(now - 1_000);
        let spent_once = Schedule {
            id: "o".into(),
            name: "o".into(),
            when: When::Time { rule: "once 2027-01-04 9:00".into() },
            run: Run { to: To::Session, session: "claude:work:spent".into(), prompt: "Hi".into(), ..Run::default() },
            created_at: ms(&z, 2027, 1, 1, 9, 0),
            ..Schedule::default()
        };
        let moved = sched_to("m", "claude:work:orig", "/repo");
        let copied = sched_to("c", "claude:work:before-copy", "/repo");

        let entry = crate::origins::Entry { from: "claude:work:orig".into(), how: crate::model::OriginHow::Fork, at: now - 5_000, helper: false, report: false, known: true };
        let origins = crate::origins::Store { sessions: [("codex:codex:moved".into(), entry)].into(), ..crate::origins::Store::default() };

        let mut runs = Runs::default();
        runs.of.insert("o".into(), Track { armed_at: ms(&z, 2027, 1, 1, 9, 0), last_due: Some(ms(&z, 2027, 1, 4, 9, 0)), ..Track::default() });
        runs.of.insert("c".into(), Track { armed_at: 1, follows: Some("claude:work:before-copy".into()), thread: Some("claude:work:after-copy".into()), ..Track::default() });

        let file = File { schedules: vec![active, paused, finished, spent_once, moved, copied], ..File::default() };
        let keep = active_session_targets(&file, &runs, &origins, now, &z);
        assert!(keep.contains("claude:work:active"));
        assert!(keep.contains("claude:work:paused"), "paused schedules may resume later");
        assert!(keep.contains("claude:work:orig"));
        assert!(keep.contains("codex:codex:moved"), "move destination stays loaded past 14d");
        assert!(keep.contains("claude:work:before-copy"));
        assert!(keep.contains("claude:work:after-copy"), "follow-on copy stays loaded past 14d");
        assert!(!keep.contains("claude:work:finished"));
        assert!(!keep.contains("claude:work:spent"));
    }

    #[test]
    fn targeting_note_lists_active_schedules_and_ignores_paused_or_finished() {
        let z = Fake::utc();
        let next = ms(&z, 2027, 1, 5, 9, 0);
        let item = |id: &str, name: &str, key: &str, thread: Option<&str>, paused: bool, finished: Option<i64>, next_at: Option<i64>| Item {
            schedule: Schedule { id: id.into(), name: name.into(), paused, run: Run { to: To::Session, session: key.into(), ..Run::default() }, ..Schedule::default() },
            thread: thread.map(String::from),
            finished,
            next_at,
            ..Item::default()
        };
        let list = vec![
            item("s1", "Morning check", "claude:work:k1", None, false, None, Some(next)),
            item("s2", "Paused check", "claude:work:k1", None, true, None, None),
            item("s3", "Done check", "claude:work:k1", None, false, Some(1), None),
            item("s4", "Moved check", "claude:work:old", Some("claude:work:k2"), false, None, None),
        ];
        assert_eq!(
            targeting_note(&list, "claude:work:k1", &z).as_deref(),
            Some("The schedule “Morning check” still sends to this session and will wake it (next Tue 2027-01-05 9:00).")
        );
        assert_eq!(
            targeting_note(&list, "claude:work:k2", &z).as_deref(),
            Some("The schedule “Moved check” still sends to this session and will wake it when it runs.")
        );
        assert_eq!(targeting_note(&list, "claude:work:old", &z), None, "already followed to k2");
        assert_eq!(
            targeting_note_many(&list, &["claude:work:k1", "claude:work:k2"], &z).as_deref(),
            Some("The schedules “Morning check” and “Moved check” still send to these sessions and will wake them.")
        );
    }

    #[test]
    fn locked_in_archive_reason_explains_why_replacement_started() {
        let cfg = claude_cfg();
        let s = sched_to("s1", "claude:work:app1", "/repo");
        let (_, prompt) = in_place_with(&cfg, &s, &Track::default(), "Check in", ReplaceReason::LockedInArchive, |_, _| None);
        assert!(prompt.contains("is archived in its app and couldn't be reopened"));
        let _ = Harness::Claude;
    }
}
