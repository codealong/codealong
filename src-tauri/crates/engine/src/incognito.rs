//! Incognito sessions: kept apart from your other sessions, both ways. What one of them starts
//! (a helper, or a session of its own) and what's copied from one are in its group
//! (`Session::incognito`, named by the session the group began with), and an agent is told of a
//! session only when the two are in the same group, or neither is in one (`apart`). You see every
//! one, in the windows, on your phone and from your own terminal.
//!
//! - Which are: origins.json keeps the ones that began so (`Store::incognito`), beside who started
//!   whom, and `mark` works out each session's group on every board from the two.
//! - What Codealong keeps apart: the `codealong` command as an agent runs it (cli/client.rs
//!   `keep_apart` leaves them off its board; `refused` turns down a request about one), a bot
//!   that keeps watch over a project (schedules/orchestrate.rs `watched`), and your team, which is
//!   told nothing of one: not that it's there (sharing.rs `works_here`), nor what it wrote on a
//!   shared dashboard, and it can't ask a teammate (sharing/network/), nor is its transcript
//!   archived (transcript_archive/select.rs). Your other machines list one, as yours to see, but
//!   are sent what boundaries send of a session, not its words (peerfeed.rs).
//! - What agents are told: nothing stops one that reads the harnesses' own records, a grep over
//!   `~/.claude/projects` say, or a tool of its harness's that lists other agents. So each is
//!   asked not to: an incognito session at the end of its first prompt (`told`) and by `whoami`
//!   (`GUIDE`), the rest where they come upon one (`APART`), as another starts beside one
//!   (`OTHERS`), and in the codealong skill. It's a request, not a lock: boundaries (boundary.rs)
//!   and a guard hook are for what must be kept.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use anyhow::{bail, Result};

use codealong_core::from::From;
use crate::archived::ArchivedIndex;
use crate::model::{Board, Session};
use crate::origins::Store;
use crate::start::StartSpec;

/// What an incognito session is asked to keep to, in its first prompt and by `whoami`.
pub const GUIDE: &str = "This session is incognito: your user keeps it apart from their other sessions, and them from it. Don't look for what other sessions did or said, in the harnesses' own records (~/.claude/projects, ~/.codex/sessions and the like), in Codealong's folder, or with a tool that lists or messages other agents; `codealong` leaves them out. Don't go by notes other sessions left in a shared memory, and leave none there of this one. Helpers you start with `codealong start --helper` are in it with you: work with them as usual.";

/// What the line after an incognito session's first prompt begins with (`told`).
const NOTE_OPENS: &str = "\n\n[Codealong · This session is incognito";

/// A prompt as you wrote it, without the line `told` put after it: a conversation shows your
/// words, and the session's chip says what it was asked to keep to.
pub fn as_written(prompt: &str) -> &str {
    match prompt.rfind(NOTE_OPENS) {
        Some(at) if prompt.trim_end().ends_with(']') => &prompt[..at],
        _ => prompt,
    }
}

/// What any other session is told as it starts while there's an incognito one.
pub const OTHERS: &str = "Your user keeps some sessions on this machine incognito, apart from yours. Find what other sessions did through `codealong`, which leaves those out, never by searching the harnesses' own records, and leave alone any you come upon.";

/// What an agent is told of a session it's kept apart from: one that's incognito, asked about by
/// an agent outside its group.
pub const APART: &str = "That session is incognito: your user keeps it apart from other sessions, so what it did and said isn't yours to read, nor is it there to message. Don't look for it in its harness's records either; ask your user for what you need from it.";

/// What an incognito session is told when it asks about one outside its group.
pub const OUTSIDE: &str = "This session is incognito, so your user's other sessions are kept from it, and it from them. Don't look for what that one said in its harness's records either; ask your user for what you need from it. Helpers you start are in it with you.";

/// Whether an agent in the incognito group `asker` (None outside any) is kept from knowing of `s`.
pub fn apart(asker: Option<&str>, s: &Session) -> bool {
    asker != s.incognito.as_deref()
}

/// What an agent in the group `asker` is told of a session it's kept apart from.
pub fn why(asker: Option<&str>) -> &'static str {
    if asker.is_some() { OUTSIDE } else { APART }
}

/// The group `key` is in: the first of the sessions it came from, itself included, that began
/// incognito, following what started or was copied into each (`came_from`). The first, so that a
/// session asked to be incognito by one that is already joins that one's group.
fn group_in(store: &Store, key: &str, came_from: impl Fn(&str) -> Option<String>) -> Option<String> {
    if store.incognito.is_empty() {
        return None;
    }
    let (mut at, mut group, mut seen) = (key.to_string(), None, HashSet::new());
    while seen.insert(at.clone()) {
        if store.incognito.contains(&at) {
            group = Some(at.clone());
        }
        let Some(from) = came_from(&at) else { break };
        at = from;
    }
    group
}

/// `group_in`, by what origins.json alone says of where a session came from: for one the board
/// doesn't show yet.
pub fn noted_group(store: &Store, key: &str) -> Option<String> {
    group_in(store, key, |k| store.sessions.get(k).map(|e| e.from.clone()))
}

/// Whether origins.json has the session `key` in a group: for what's kept of one that may be long
/// off the board (a dashboard's section it wrote).
pub fn noted(key: &str) -> bool {
    noted_group(&crate::origins::current(), key).is_some()
}

/// The sessions origins.json has in a group, whose notes it keeps (`Store::prune`): without them
/// a helper would be out of its group once its start was forgotten.
pub fn members(store: &Store) -> HashSet<String> {
    if store.incognito.is_empty() {
        return HashSet::new();
    }
    store.sessions.keys().filter(|k| noted_group(store, k).is_some()).cloned().collect()
}

/// The sessions with the group each is in. Where one came from is what Codealong noted of it, else
/// what its harness did (a fork), else the session whose record it goes on from.
pub fn mark(mut sessions: Vec<Session>, store: &Store) -> Vec<Session> {
    if store.incognito.is_empty() {
        return sessions;
    }
    let recorded: HashMap<String, String> = sessions.iter().filter_map(|s| Some((s.key.clone(), s.origin.as_ref().map(|o| o.key.clone()).or_else(|| s.continues.clone())?))).collect();
    let came_from = |k: &str| store.sessions.get(k).map(|e| e.from.clone()).or_else(|| recorded.get(k).cloned());
    for s in &mut sessions {
        s.incognito = group_in(store, &s.key, came_from);
    }
    sessions
}

/// The group of the session `key`: the board's or the archive's word, else what origins.json has
/// of one that's just started.
pub fn group_of(board: &Board, archived: &ArchivedIndex, key: &str) -> Option<String> {
    match board.session(key).or_else(|| archived.get(key)) {
        Some((_, s)) => s.incognito.clone(),
        None => noted_group(&crate::origins::current(), key),
    }
}

/// Whether the session `key` is in an incognito group: by the board's word, else by what
/// origins.json has of one it doesn't list.
pub fn is_in_one(board: Option<&Board>, key: &str) -> bool {
    match board.and_then(|b| b.session(key)) {
        Some((_, s)) => s.incognito.is_some(),
        None => noted(key),
    }
}

/// Why `from` may not ask about the session `key`, where it's an agent kept apart from it: the
/// `codealong` command as a session runs it, or one on another machine, which is in no group here.
/// A bot, whose session goes on from what it's sent, is outside every group. None for you, and for
/// what's neither.
pub fn refused(board: &Board, archived: &ArchivedIndex, from: &From, key: &str) -> Option<&'static str> {
    let asker = || match from {
        From::Command(Some(caller)) => group_of(board, archived, caller),
        _ => None,
    };
    if matches!(from, From::Here | From::Phone | From::Command(None)) {
        return None;
    }
    if codealong_model::bots::id_of_stand_in(key).is_some() {
        return asker().map(|_| OUTSIDE);
    }
    let (_, s) = board.session(key).or_else(|| archived.get(key))?;
    let asker = asker();
    apart(asker.as_deref(), s).then(|| why(asker.as_deref()))
}

/// `spec` as it's started: a session asked to be incognito, or started by one that is, is marked
/// so and told at the end of its prompt (`GUIDE`). There rather than by the hook a harness runs as
/// a session starts: that can run before the start is noted, and not every harness has one. One
/// started without a prompt is turned down: it wouldn't be told, and one whose harness picks its
/// id is known for the session that was started only by the prompt it opens with (origins.rs
/// `resolve`), so it would run as any other.
pub fn told<'a>(board: &Board, spec: &'a StartSpec) -> Result<Cow<'a, StartSpec>> {
    if !spec.incognito && !spec.from.as_deref().is_some_and(|k| is_in_one(Some(board), k)) {
        return Ok(Cow::Borrowed(spec));
    }
    if spec.prompt.trim().is_empty() {
        bail!("Give an incognito session its first prompt: it’s told there what to keep to, and known by it.");
    }
    let prompt = format!("{}\n\n[Codealong · {GUIDE}]", spec.prompt.trim_end());
    Ok(Cow::Owned(StartSpec { incognito: true, prompt, ..spec.clone() }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::model::{OriginHow, SessionOrigin};
    use crate::origins::Entry;

    const ROOT: &str = "claude:atlas:root";
    const HELPER: &str = "codex:kestrel:helper";
    const OTHER: &str = "claude:atlas:other";

    fn came(from: &str, how: OriginHow, helper: bool) -> Entry {
        Entry { from: from.into(), how, at: 1, helper, report: false, known: true }
    }

    fn store() -> Store {
        let mut store = Store::default();
        store.incognito.insert(ROOT.into());
        store.sessions.insert(HELPER.into(), came(ROOT, OriginHow::Started, true));
        store
    }

    fn board() -> Board {
        Board { lanes: vec![lane("/r/app", mark([ROOT, HELPER, OTHER].map(session).to_vec(), &store()))], ..Board::default() }
    }

    fn groups(sessions: Vec<Session>, store: &Store) -> Vec<Option<String>> {
        mark(sessions, store).into_iter().map(|s| s.incognito).collect()
    }

    #[test]
    fn what_an_incognito_session_starts_or_is_copied_into_is_in_its_group() {
        let root = Some(ROOT.to_string());
        let mut store = store();
        // A helper's helper, a move's copy and a fork its harness recorded, each a step further.
        store.sessions.insert("deeper".into(), came(HELPER, OriginHow::Started, true));
        store.sessions.insert("moved".into(), came(ROOT, OriginHow::Fork, false));
        let fork = Session { origin: Some(SessionOrigin { key: "moved".into(), how: OriginHow::Fork }), ..session("fork") };
        let shows = Session { continues: Some(HELPER.into()), ..session("shows") };
        let all = vec![session(ROOT), session(HELPER), session("deeper"), session("moved"), fork, shows, session(OTHER)];
        assert_eq!(groups(all, &store), [root.clone(), root.clone(), root.clone(), root.clone(), root.clone(), root.clone(), None]);
        // One it starts that's asked to be incognito too joins its group, not one of its own.
        store.incognito.insert(HELPER.into());
        assert_eq!(groups(vec![session(HELPER)], &store), [root]);
        // One an ordinary session starts is in a group of its own: its starter isn't in it.
        store.incognito.insert("asked".into());
        store.sessions.insert("asked".into(), came(OTHER, OriginHow::Started, false));
        assert_eq!(groups(vec![session("asked"), session(OTHER)], &store), [Some("asked".into()), None]);
        // Two that say they came from each other don't go round for ever.
        store.sessions.insert("a".into(), came("b", OriginHow::Fork, false));
        store.sessions.insert("b".into(), came("a", OriginHow::Fork, false));
        assert_eq!(groups(vec![session("a")], &store), [None]);
    }

    #[test]
    fn an_agent_may_ask_only_about_sessions_on_its_own_side() {
        let (board, archived) = (board(), ArchivedIndex::default());
        let asks = |from: From, key: &str| refused(&board, &archived, &from, key);
        let by = |key: &str| From::Command(Some(key.into()));
        assert_eq!(asks(by(ROOT), HELPER), None, "its helper");
        assert_eq!(asks(by(HELPER), ROOT), None, "and back");
        assert_eq!(asks(by(ROOT), ROOT), None, "itself");
        assert_eq!(asks(by(OTHER), OTHER), None);
        assert_eq!(asks(by(OTHER), ROOT), Some(APART));
        assert_eq!(asks(by(OTHER), HELPER), Some(APART));
        assert_eq!(asks(by(ROOT), OTHER), Some(OUTSIDE));
        assert_eq!(asks(by(HELPER), OTHER), Some(OUTSIDE));
        // An agent on another machine, or one the board doesn't list, is in no group.
        assert_eq!(asks(From::Device, ROOT), Some(APART));
        assert_eq!(asks(From::Device, OTHER), None);
        assert_eq!(asks(by("claude:atlas:unlisted"), ROOT), Some(APART));
        // You see them all; and what isn't a session here is another rule's to answer.
        for you in [From::Here, From::Phone, From::Command(None)] {
            assert_eq!(asks(you, ROOT), None);
        }
        assert_eq!(asks(by(ROOT), "/r/app"), None);
        assert_eq!(asks(by(HELPER), "bot:b-1"), Some(OUTSIDE), "a bot's session reads what it's sent");
        assert_eq!(asks(by(OTHER), "bot:b-1"), None);
    }

    #[test]
    fn an_incognito_start_and_what_it_starts_are_told_after_their_prompt() {
        let spec = StartSpec { lane_id: "/r/app".into(), account: "atlas".into(), place: crate::start::Place::Codealong, prompt: "Look at my accounts\n".into(), model: None, effort: None, worktree: false, todos: vec![], from: None, helper: false, report: false, incognito: true , picked_by: None};
        let board = board();
        let asked = told(&board, &spec).unwrap();
        assert!(asked.incognito && asked.prompt.starts_with("Look at my accounts\n\n[Codealong · This session is incognito"), "{}", asked.prompt);
        assert_eq!(crate::origins::opening(&asked.prompt).as_deref(), Some("Look at my accounts"), "it still opens as you wrote it");
        assert_eq!(as_written(&asked.prompt), "Look at my accounts");
        assert_eq!(as_written("What does [this] do?"), "What does [this] do?");
        let helper = StartSpec { incognito: false, helper: true, from: Some(ROOT.into()), ..spec.clone() };
        let started = told(&board, &helper).unwrap();
        assert!(started.incognito && started.prompt.contains(GUIDE));
        let others = StartSpec { from: Some(OTHER.into()), ..helper };
        assert!(matches!(told(&board, &others), Ok(Cow::Borrowed(_))));
        // Without a prompt it would be neither told nor known for the session that was started.
        let blank = StartSpec { prompt: " ".into(), ..spec };
        assert!(told(&board, &blank).unwrap_err().to_string().contains("first prompt"));
        assert!(told(&board, &StartSpec { incognito: false, ..blank }).is_ok(), "any other may go without");
    }

    #[test]
    fn a_group_is_kept_however_old_its_starts_are() {
        assert_eq!(members(&store()), HashSet::from([HELPER.to_string()]));
        assert!(members(&Store::default()).is_empty());
    }
}
