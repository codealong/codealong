//! Orchestrators: a bot that keeps watch over your sessions for you, and the schedule that wakes it
//! to look (`Schedule::orchestrates`), one for a project, and one for All projects that takes every
//! project without one of its own and the sessions in none (Elsewhere). Its bot (bots/mod.rs,
//! `bot`) keeps one session going, compacted as it fills (with its notes kept between sessions, a
//! new one taking over from them past `bots::CONTEXT_CAP`, and a periodic fresh start optional), quiet
//! unless it asks you something, named as any bot is (`bot:orchestrator`) and doing only what a bot
//! may. Its schedule (`To::Bot`, `schedule`) wakes it only when something it keeps watch over needs
//! a look (`Event::Changes`): a session newly waiting on you, a
//! PR of yours that waits on you with no session told of it, two agents in one worktree. It runs
//! at most once every `GAP_MS`, what comes meanwhile waiting for that run. Nothing runs while
//! nothing changes, so an orchestrator costs no usage in a quiet hour, and one per project costs no
//! more than what happens in them. A finished turn, a PR opened or merged, aren't a run of their
//! own: Codealong shows them already, and the next run reads them (`codealong changes`).
//!
//! Each of a project's sessions is its project's orchestrator's when that one is on, else All
//! projects' (`owner`): two orchestrators never read, tag or suggest for one session. An
//! orchestrator's own sessions are listed first in the Sessions of what it keeps watch over, under
//! no worktree (`Session::orchestrator`, `mark`), and never among what it watches.
//!
//! What it does each run is the codealong skill's references/orchestrate.md: what its session is
//! told is a pointer to that, with what it found and its notes (runner.rs `prompt_of`).

use super::*;
use crate::model::{Lane, Session, Status};
pub use codealong_model::schedules::{Orchestrates, ALL};

/// How long a non-bot, non-helper session sits idle (or stopped) before an orchestrator is woken
/// to look at it and suggest archiving it if ready or revisiting it if waiting on work.
pub const IDLE_AFTER_MS: i64 = 12 * 60 * 60_000;
/// An orchestrator runs at most this often for what it finds: what comes meanwhile waits for its
/// next run, which takes it all at once, so a burst of sessions waiting on you is one run rather
/// than one each (`resting`). Most runs, one for each event, found nothing to tell you.
pub const GAP_MS: i64 = 15 * 60_000;
/// How what `shared` finds is told apart: two agents in one worktree, which don't wait out the gap.
const SHARED: &str = "shared:";
/// How a PR's move is told apart (`found`): one that's yours doesn't wait out the gap either, as
/// its states in between would go unnoted, and the one it ends at be told against the last.
const PR_MOVE: &str = "pr:";
/// How long its session goes on, as a new bot's does (bots/mod.rs `FRESH_AFTER`): its harness
/// compacting it as it fills, until it outgrows `bots::CONTEXT_CAP` or it's set to start afresh.
pub const FRESH_AFTER: &str = crate::bots::FRESH_AFTER;

/// Whether a schedule is an orchestrator that runs: one that's paused or finished keeps watch over
/// nothing, and what it kept watch over goes to All projects'.
pub fn on(s: &Schedule) -> bool {
    s.orchestrates.is_some() && !s.paused && s.finished_at.is_none()
}

/// The id of the bot an orchestrator from before they were bots becomes (`adopt_in`): the same
/// each time, so an adoption taken over partway goes on with the bot it made.
fn adopted_id(schedule: &str) -> String {
    format!("b-{}", schedule.trim_start_matches("s-"))
}

/// The bot made to keep watch when none is named (`orchestrator start`, and what Bot settings fills
/// in for a new bot that keeps watch, calls.rs `bot_template`): who keeps watch, with its session,
/// its notes and what it may do, its schedule being when it looks. Orchestrator
/// (`bot:orchestrator`) for All projects' and "Northwind orchestrator" for a project's, or with a
/// number where a bot of yours has that name; its sessions start among Codealong's chats, in no
/// project, quiet, compacted as they fill (`FRESH_AFTER`). Any bot can keep watch instead (`Op::Orchestrate`'s `bot`).
pub fn bot(scope: &Orchestrates, account: &str, model: Option<String>, may: crate::bots::May, bots: &crate::bots::File) -> crate::bots::Bot {
    let (name, slug) = free_name(&name(scope), bots);
    crate::bots::Bot {
        slug,
        name,
        emoji: EMOJI.to_string(),
        prompt: standing(scope),
        account: account.trim().to_string(),
        model: model.filter(|m| !m.trim().is_empty()),
        fresh_after: FRESH_AFTER.to_string(),
        may,
        ..crate::bots::Bot::default()
    }
}

/// A name and a slug no bot has: `base` and its slug, else with a number after each. The slug
/// leaves room for the number, as one cut at its 40 characters would be the same for every number.
fn free_name(base: &str, bots: &crate::bots::File) -> (String, String) {
    let stem = crate::bots::slug_of(base);
    let numbered = |n: usize| {
        let tail = format!("-{n}");
        (format!("{base} {n}"), format!("{}{tail}", stem.chars().take(40 - tail.len()).collect::<String>().trim_end_matches('-')))
    };
    let taken = |(name, slug): &(String, String)| bots.bots.iter().any(|b| b.name.eq_ignore_ascii_case(name) || &b.slug == slug);
    std::iter::once((base.to_string(), stem.clone())).chain((2..1000).map(numbered)).find(|c| !taken(c)).unwrap_or_else(|| {
        let id = crate::bots::new_id();
        (format!("{base} {id}"), id)
    })
}

/// An orchestrator's bot's emoji, a compass, as on Sessions' bar.
pub const EMOJI: &str = "🧭";

/// What its bot's sessions start from: who it is. Each look tells it to run a tick (`prompt`).
pub fn standing(scope: &Orchestrates) -> String {
    format!("{PROMPT_OPENS} {}: you keep watch over {} for your user. Each time you're woken, run a tick as the codealong skill's references/orchestrate.md says, from *Each tick*.", scope.words(), over(scope))
}

/// What an orchestrator keeps watch over, in words.
fn over(scope: &Orchestrates) -> String {
    match &scope.project {
        Some(p) => format!("the {p} project's sessions"),
        None => "every project's sessions that hasn't an orchestrator of its own, and the sessions in no project".to_string(),
    }
}

/// Orchestrators from before they woke a bot, each keeping a session of its own (`To::Thread`),
/// made what one is now: a bot (`bot`) with the session it kept going, its earlier ones and its
/// notes, and its schedule waking it (`schedule`), the account, model and what it may do going with
/// the bot. Once, as the server starts; one taken over partway goes on from there. What it came to:
/// the orchestrators made so.
pub fn adopt() {
    // Not against settings that don't read, which would have its account seem gone: the next start does it.
    let cfg = match crate::config::current() {
        Ok(cfg) => cfg,
        Err(e) => return eprintln!("codealong: left the orchestrators as they were for now: {e:#}"),
    };
    match adopt_in(&crate::config::support_dir(), &cfg, crate::util::now_ms()) {
        Ok(0) => {}
        Ok(n) => eprintln!("codealong: {n} orchestrator(s) now wake a bot"),
        Err(e) => eprintln!("codealong: couldn't make the orchestrators bots: {e:#}"),
    }
}

pub(crate) fn adopt_in(support: &std::path::Path, cfg: &Config, now: i64) -> anyhow::Result<usize> {
    let old: Vec<Schedule> = load_in(support)?.schedules.into_iter().filter(|s| s.orchestrates.is_some() && s.run.to == To::Thread).collect();
    for s in &old {
        let scope = s.orchestrates.clone().unwrap_or_default();
        let id = adopted_id(&s.id);
        // What it's told each look: what you wrote in its place, else what one is told now.
        let mut waking = schedule(scope.clone(), &id);
        if !s.run.prompt.trim().is_empty() && s.run.prompt.trim() != waking.run.prompt.trim() {
            waking.run.prompt = s.run.prompt.clone();
        }
        waking.name = s.name.clone();
        let bots = crate::bots::load_in(support)?;
        if !bots.bots.iter().any(|b| b.id == id) {
            // What it was let do, said on its schedule then, is its bot's.
            let may = crate::bots::May { send: scope.send, start: scope.start, wake: false };
            let mut b = crate::bots::Bot { id: id.clone(), effort: s.run.effort.clone(), place: s.run.place, fresh_after: s.run.fresh_after.clone(), ..bot(&scope, &s.run.account, s.run.model.clone(), may, &bots) };
            // An account it ran on that's gone since: Auto picks one at each start.
            if crate::bots::check(&b, cfg).is_err() {
                (b.account, b.model, b.effort) = (String::new(), None, None);
            }
            crate::bots::save_in(support, b, None, cfg, now)?;
        }
        // The session it kept going and those before go with it, for the bot to keep going.
        crate::schedules::change_runs_in(support, |runs| {
            let mut had = runs.of.get_mut(&s.id).map(std::mem::take).unwrap_or_default();
            // A look that waited for its session's turn to end goes to the bot as what it would
            // have been told, its findings and notes named: a bot's waiting is what it's sent.
            let queued = had.queued.take().map(|q| match q.messages.is_empty() {
                true => Queued { messages: vec![crate::schedules::runner::prompt_of(&waking, &q.why, &q.files, &[], &Board::default(), support, now)], codealong: true, ..q },
                false => q,
            });
            let kept = Track { thread: had.thread.take(), thread_since: had.thread_since.take(), queued, n: std::mem::take(&mut had.n), was: std::mem::take(&mut had.was), ..Track::default() };
            // What it ran stays the schedule's: when it last looked, and what it has seen.
            runs.of.insert(s.id.clone(), had);
            let to = runs.of.entry(id.clone()).or_default();
            // One from before sessions were counted has its first.
            if to.thread.is_none() && kept.thread.is_some() {
                (to.thread, to.thread_since, to.queued, to.n) = (kept.thread, kept.thread_since, kept.queued, to.n.max(kept.n).max(1));
            }
            to.was.extend(kept.was);
        })?;
        let (from, to) = (support.join("schedules").join(&s.id).join("notes.md"), crate::bots::folder_in(support, &id).join("notes.md"));
        if from.is_file() && !to.exists() {
            std::fs::create_dir_all(crate::bots::folder_in(support, &id))?;
            std::fs::rename(&from, &to)?;
        }
        crate::schedules::change_in(support, |file| {
            if let Some(x) = file.schedules.iter_mut().find(|x| x.id == s.id) {
                (x.run, x.quiet, x.notes) = (waking.run.clone(), waking.quiet, waking.notes);
            }
            Ok(())
        })?;
    }
    Ok(old.len())
}

/// The orchestrator for a scope, on or not.
pub fn find<'a>(file: &'a File, scope: &Orchestrates) -> Option<&'a Schedule> {
    file.schedules.iter().find(|s| s.orchestrates.as_ref().is_some_and(|o| o.same(scope)))
}

/// Whether an orchestrator runs, as `file` has it: on (`on`), and its bot's schedules not paused
/// (`Bot::paused`), which skips every look its schedule would wake it for. `file` is the
/// scheduler's list, the bots among it (`load_all`, bots/mod.rs `with_bots`); one without them
/// says nothing of its bot.
pub fn on_in(file: &File, s: &Schedule) -> bool {
    on(s) && !bot_paused(file, s)
}

/// Whether the bot an orchestrator wakes has its schedules paused, as `file` (the scheduler's
/// list, the bots among it) has it.
pub fn bot_paused(file: &File, s: &Schedule) -> bool {
    s.run.to == To::Bot && file.schedules.iter().any(|b| b.bot.is_some() && b.id == s.run.bot && b.paused)
}

/// The orchestrator a project's sessions are for (`Lane::project`, Elsewhere among them): its own,
/// while that's on, else All projects', while that's on; none when neither is.
pub fn owner<'a>(file: &'a File, project: &str) -> Option<&'a Schedule> {
    let own = Orchestrates::of(Some(project));
    let runs = |scope: &Orchestrates| find(file, scope).filter(|s| on_in(file, s));
    runs(&own).or_else(|| runs(&Orchestrates::default()))
}

/// The projects whose sessions an orchestrator keeps watch over are told by these: its own, for a
/// project's; every project but these, for All projects'.
pub fn told_elsewhere(file: &File, s: &Schedule) -> Vec<String> {
    match s.orchestrates.as_ref() {
        Some(Orchestrates { project: None, .. }) => file
            .schedules
            .iter()
            .filter(|o| on_in(file, o))
            .filter_map(|o| o.orchestrates.as_ref()?.project.clone())
            .collect(),
        _ => Vec::new(),
    }
}

/// Whether a project's sessions are an orchestrator's to keep watch over.
pub fn keeps(file: &File, s: &Schedule, project: &str) -> bool {
    owner(file, project).is_some_and(|o| o.id == s.id)
}

/// How its session's prompt opens, by which a thread of an orchestrator's is known after its
/// schedule moved on to another (decisions.rs `projects_of`).
pub const PROMPT_OPENS: &str = "You're Codealong's orchestrator for";

/// What its bot's session is told each look, before what it found and its notes.
pub fn prompt(scope: &Orchestrates) -> String {
    format!("{PROMPT_OPENS} {}: you keep watch over {} for your user. Run a tick as the codealong skill's references/orchestrate.md says, from *Each tick*.", scope.words(), over(scope))
}

/// Its schedule's and session's name: "Orchestrator" for All projects, "Northwind orchestrator"
/// for a project's, so each reads apart in Sessions, Schedules, Archived, and `codealong schedule`.
pub fn name(scope: &Orchestrates) -> String {
    match &scope.project {
        Some(p) => format!("{p} orchestrator"),
        None => NAME.to_string(),
    }
}

/// The default name for the All-projects orchestrator.
pub const NAME: &str = "Orchestrator";

/// The name of the schedule that wakes a bot to keep watch, as its Woken by lists it: "Watch over
/// Northwind", "Watch over All projects". One named as an orchestrator was (`name`) takes it when
/// another bot takes the watch over.
pub fn watch_name(scope: &Orchestrates) -> String {
    format!("Watch over {}", scope.words())
}

/// When it runs, in words.
pub fn when_words(scope: &Orchestrates) -> String {
    match &scope.project {
        Some(p) => format!("When something in {p} needs a look"),
        None => "When something needs a look".to_string(),
    }
}

/// A new watch's schedule, as `orchestrator start`, `bot edit --watch` and Bot settings make one
/// (`Op::Orchestrate`): it wakes the bot that keeps watch, by its id, when something it keeps
/// watch over needs a look, telling it what it found and where its notes are, on this machine.
pub fn schedule(scope: Orchestrates, bot: &str) -> Schedule {
    Schedule {
        name: watch_name(&scope),
        when: When::Event { event: Event::Changes, repo: String::new(), label: String::new(), mine: false },
        run: Run { to: To::Bot, bot: bot.to_string(), prompt: prompt(&scope), ..Run::default() },
        notes: true,
        catch_up: CatchUp::Skip,
        orchestrates: Some(scope),
        ..Schedule::default()
    }
}

/// Why an orchestrator can't be saved as it is.
pub fn check(s: &Schedule, cfg: &Config) -> std::result::Result<(), String> {
    let Some(scope) = &s.orchestrates else { return Ok(()) };
    if let Some(p) = &scope.project {
        if !cfg.projects.iter().any(|c| c.name.eq_ignore_ascii_case(p)) {
            return Err(format!("There's no project named {p} in Settings › Projects."));
        }
    }
    if !matches!(s.when, When::Event { event: Event::Changes, .. }) {
        return Err("An orchestrator runs when something it keeps watch over needs a look.".into());
    }
    if s.run.to != To::Bot {
        return Err("An orchestrator wakes the bot that keeps watch.".into());
    }
    // Your other machines would keep a copy, and one of a build from before orchestrators
    // couldn't read its event, nor the schedules beside it; and what it keeps watch over is read
    // from this machine's board alone.
    if s.runs_on.shared() {
        return Err("An orchestrator runs on this machine alone, for now.".into());
    }
    Ok(())
}

/// Why an orchestrator's session may not ask for a request (actions.rs, as the `codealong`
/// command it runs asks it), past what any agent may not: merging, reviewing or approving a PR,
/// and removing a worktree are never its to do, whoever told it to, since they reach other people
/// or can't be undone; messaging and starting sessions are only once you've let it (`send`,
/// `start`). Reading, tagging, suggesting, moving to the top and marking its own turns seen are
/// what it's for, and always allowed.
pub fn refused(request: &str, may: &Orchestrates) -> Option<String> {
    use codealong_peer::api;
    let words = may.words();
    let let_it = |what: &str, flag: &str| {
        format!(
            "The orchestrator for {words} may not {what}: its user can let it in its schedule (Schedules, {}), or with `codealong orchestrator start{} {flag}`.",
            name(may),
            may.project.as_deref().map(|p| format!(" {p}")).unwrap_or_default()
        )
    };
    match request {
        api::PR_MERGE => Some("An orchestrator never merges a PR: that's its user's to do.".into()),
        api::PR_REVIEW => Some("An orchestrator never reviews or approves a PR: that's its user's to do.".into()),
        api::WORKTREE_REMOVE => Some("An orchestrator never removes a worktree: a schedule of its user's can (`codealong schedule add`).".into()),
        api::SESSION_ARCHIVE | crate::actions::AGENT_ARCHIVE => Some("An orchestrator never archives sessions: archiving is for its user, or a session they asked to clean up.".into()),
        api::AGENT_MESSAGE | api::SESSION_SEND | api::SESSION_STEER | api::SESSION_RESUME if !may.send => Some(let_it("message sessions", "--may-send")),
        api::HELPER_START | api::START | api::SESSION_FORK | api::SESSION_EDIT if !may.start => Some(let_it("start sessions", "--may-start")),
        _ => None,
    }
}

/// Why the session `caller` may not ask for `request`, when it's an orchestrator's (`refused`), by
/// what its schedule as written lets it: actions.rs asks it of what the `codealong` command it
/// runs asks for, and the command itself of what it asks with no session named (a start, a fork,
/// removing a worktree). A schedule that doesn't read lets it only what it may without leave.
pub fn refused_to(board: &Board, caller: &str, request: &str) -> Option<String> {
    refused_to_in(board, &crate::archived::ArchivedIndex::default(), caller, request)
}

pub fn refused_to_in(board: &Board, archived: &crate::archived::ArchivedIndex, caller: &str, request: &str) -> Option<String> {
    let (_, s) = board.session(caller).or_else(|| archived.get(caller))?;
    refused_for_session(s, request)
}

pub fn refused_for_session(s: &crate::model::Session, request: &str) -> Option<String> {
    // A bot's session goes by its bot's rules (bots.rs `refused`).
    if s.bot.is_some() {
        return crate::bots::refused_for_session(s, request);
    }
    let theirs = s.orchestrator.as_ref()?;
    let may = load().ok().and_then(|f| f.schedules.into_iter().find(|sc| sc.id == theirs.schedule)).and_then(|sc| sc.orchestrates).unwrap_or_else(|| Orchestrates::of(theirs.project.as_deref()));
    refused(request, &may)
}

/// The project as Settings › Projects spells it, for one named in another case.
pub fn spelled(cfg: &Config, project: Option<&str>) -> Option<String> {
    let p = project?.trim();
    Some(cfg.projects.iter().find(|c| c.name.eq_ignore_ascii_case(p)).map_or_else(|| p.to_string(), |c| c.name.clone())).filter(|p| !p.is_empty())
}

/// Why another orchestrator can't be saved beside the ones there are: one per project, and one for
/// All projects, and a bot keeps watch over one thing, whichever way it's saved (Bot settings,
/// the schedule's dialog, `schedule edit --to-bot`).
pub fn clash(file: &File, s: &Schedule) -> Option<String> {
    let scope = s.orchestrates.as_ref()?;
    if let Some(o) = file.schedules.iter().find(|o| o.id != s.id && o.orchestrates.as_ref().is_some_and(|x| x.same(scope))) {
        return Some(format!("{} keeps watch over {} already.", o.name, scope.words()));
    }
    let watches = |o: &&Schedule| o.id != s.id && o.orchestrates.is_some() && s.run.to == To::Bot && o.run.to == To::Bot && o.run.bot == s.run.bot;
    file.schedules.iter().find(watches).map(|o| {
        let over = o.orchestrates.as_ref().map(Orchestrates::words).unwrap_or_default();
        format!("Its bot keeps watch over {over} already (“{}”), and a bot keeps watch over one thing: Keeps watch over, in its settings, moves its watch.", o.name)
    })
}

/// A session that an orchestrator's notes and runs aren't about: its own, another orchestrator's,
/// one that's archived or only visits, a headless run (what ran it reads it), a helper that
/// doesn't need you (what it helps reads it), and an incognito one, which no other session's
/// agent is told of (incognito.rs).
fn watched(s: &Session) -> bool {
    s.orchestrator.is_none() && s.incognito.is_none() && !s.archived && s.visitor.is_none() && !s.headless && !s.listening && !s.helping()
}

/// When an idle or stopped session last had activity or entered its current status (e.g. woke
/// from a snooze), whichever is later: how long it has sat idle untouched.
pub fn idle_since(s: &Session) -> i64 {
    s.last_activity.max(s.status_since.unwrap_or(0))
}

/// Whether `s` is a non-bot, non-helper session of yours that has sat idle (or stopped) for at
/// least `IDLE_AFTER_MS` with nothing running, queued, waiting on helpers, or snoozed: eligible
/// for its project's watching bot to review for archiving or revisiting.
pub fn stale_idle(s: &Session, now: i64) -> bool {
    watched(s)
        && s.bot.is_none()
        && !s.held_back()
        && !s.waiting_on_helpers()
        && matches!(s.status, Status::Idle | Status::Stopped)
        && s.background.is_none()
        && s.running.is_none()
        && s.stalled_since.is_none()
        && s.queued_at.is_none()
        && s.queued.is_empty()
        && {
            let since = idle_since(s);
            since > 0 && now - since >= IDLE_AFTER_MS
        }
}

/// Brief context line for a stale idle session in an orchestrator's wake findings.
fn idle_text(s: &Session, now: i64) -> String {
    let mut parts = Vec::new();
    if let Some(f) = &s.finished {
        let label = if f.sure { "Finished" } else { "Looks finished" };
        if f.why.is_empty() {
            parts.push(label.to_string());
        } else {
            parts.push(format!("{label}: {}", f.why.join(", ")));
        }
    }
    if let Some(e) = s.excerpt.as_deref() {
        let line = crate::board::excerpt_at(e, now);
        if !line.trim().is_empty() {
            parts.push(line);
        }
    }
    parts.join(" · ")
}

/// Whether what a session waits on you for is a bot's own question to you (`codealong bot ask`, or
/// its reply to you): it's put to you in the bot's conversation, with its choices, and only you
/// answer it, so a look at it finds nothing to do (196 of one project's 860 looks in three weeks
/// were for another bot's, 2026-12-26). A bot's call to allow, an error or a turn gone quiet is
/// still found.
fn own_ask(s: &Session) -> bool {
    s.bot.is_some() && matches!(s.need(), Some(crate::model::Need::Reply | crate::model::Need::Question))
}

/// Whether an orchestrator looked too lately to run again now for what it found (`GAP_MS`): what
/// it found stays unseen, and its first run after the gap takes it with whatever else came. Two
/// agents in one linked worktree (`shared`) don't wait: they overwrite each other's work
/// meanwhile. Nor does a PR's move that's yours: noted only by its run, the states it went through
/// while it waited would be lost (approved, sent back and approved again, told as nothing new).
pub fn resting(runs: &[RunRecord], found: &[Found], now: i64) -> bool {
    !found.iter().any(|f| f.id.starts_with(SHARED) || f.id.starts_with(PR_MOVE)) && looked_at(runs.iter()).is_some_and(|at| now - at < GAP_MS)
}

/// What an orchestrator finds on the board to look at now, each by an id of its own that a run
/// notes as seen, so each is told once: a session of its own that waits on you (a call to allow, a
/// question, an error; not a bot's own question, `own_ask`), a PR its sessions worked on, or of yours, that waits on you (approved, sent
/// back, or with failing checks) where no session of its own is told of it (nudges.rs `tells`), a linked
/// worktree two agents work in at once, and a teammate's shared session (`team`) that's plainly the
/// same work as one of its own (sharing/overlaps.rs). A finished turn, and a PR opened, merged or closed, aren't
/// found: Codealong shows them already, its next run reads them (`codealong changes`), and a run
/// for each was most of what an orchestrator ran for, to find nothing to tell you. `seen` is what
/// it was told of already, which a PR's moves count by.
pub fn found(board: &Board, file: &File, s: &Schedule, team: &[TeamSessionSummary], now: i64, seen: &[String]) -> Vec<Found> {
    let mut out = Vec::new();
    let keeps = |project: &str| keeps(file, s, project);
    // What a boundary group's session says isn't for an orchestrator that may run outside it
    // (boundary.rs): it gets the session's title and what it waits on, not its words.
    let cfg = crate::config::current().ok();
    let qualifies = |name: &str| cfg.as_ref().and_then(|c| c.accounts.iter().find(|a| a.name == name)).is_some_and(|a| crate::signin::current(a, now, crate::signin::Ask::Never).qualifies());
    // The account it would start on, and the ones its sessions run on now, which a move can
    // have taken elsewhere.
    let on: Vec<&str> = board.lanes.iter().flat_map(|l| &l.sessions).filter(|x| x.orchestrator.as_ref().is_some_and(|o| o.schedule == s.id)).map(|x| x.account.as_str()).collect();
    let reads = |account: &str| {
        cfg.as_ref().is_none_or(|c| {
            let reader = |a: &str| crate::boundary::Reader { account: a.to_string(), qualifies: qualifies(a) };
            crate::boundary::start_may_read(c, &s.run.account, account, qualifies) && on.iter().all(|a| crate::boundary::may_read(c, Some(&reader(a)), account))
        })
    };
    for lane in board.lanes.iter().filter(|l| l.device.is_none() && keeps(&l.project)) {
        for x in lane.sessions.iter().filter(|x| watched(x) && !x.held_back() && !own_ask(x)) {
            if let Some(what) = match x.status {
                Status::Needs => Some(need_words(x)),
                Status::Error => Some("stopped with an error".to_string()),
                _ => None,
            } {
                out.push(Found {
                    id: format!("waits:{}:{}", x.key, x.status_since.unwrap_or(x.last_activity)),
                    title: format!("“{}” {what}", x.title),
                    text: x.excerpt.as_deref().filter(|_| reads(&x.account)).map(|e| crate::board::excerpt_at(e, now)).unwrap_or_default(),
                    ..Found::default()
                });
            } else if stale_idle(x, now) {
                let since = idle_since(x);
                out.push(Found {
                    id: format!("idle:{}:{since}", x.key),
                    title: format!("“{}” has been idle for {}", x.title, crate::idle::span(now - since)),
                    text: if reads(&x.account) { idle_text(x, now) } else { String::new() },
                    ..Found::default()
                });
            }
        }
        if let Some(found) = shared(lane, now) {
            out.push(found);
        }
    }
    // One each: told again only when another of yours turns out to be the same work as theirs. What
    // they wrote stays in its text, which goes to the bot as data: its title is put in the prompt.
    out.extend(team.iter().filter(|t| keeps(&t.project)).filter_map(|t| {
        let o = crate::sharing::overlaps::overlap(board, t, now)?;
        let title = t.title.as_deref().map_or_else(|| "shared session".to_string(), |x| format!("“{x}”"));
        let place = t.branch.as_deref().map_or_else(|| t.repo.clone(), |b| format!("{} on {b}", t.repo));
        Some(Found { id: format!("team:{}:{}", t.id, o.key), title: format!("“{}” and a teammate’s session may be the same work", o.title), text: format!("{}’s {title}, {place}: {}", t.person, o.same.words()), ..Found::default() })
    }));
    for p in board.prs.iter().filter(|p| keeps(&p.project) && (p.mine || !p.sessions.is_empty())) {
        use crate::model::PrState;
        use crate::nudges::{tells, Why};
        // What of it waits on you, and what its nudge would be telling its session.
        let (state, said, yours) = match p.state {
            PrState::Draft => ("draft", "opened as a draft", None),
            PrState::Open => ("open", "open for review", None),
            PrState::Approved => ("approved", "approved", Some(Why { approved: true, ..Why::default() })),
            PrState::Changes => ("changes", "sent back with changes asked for", Some(Why { changes: true, ..Why::default() })),
            PrState::Merged => ("merged", "merged", None),
            PrState::Closed => ("closed", "closed without merging", None),
        };
        // Each move is noted once, against the state last noted, so one it comes back to
        // (approved again after a push took its approval away, sent back again) is news again,
        // and a push while it's in one isn't. By when it was first seen there, which no id kept
        // from before can be, however many the list keeps. Only a move to what waits on you, of
        // which no session of its own is told (nudges.rs `tells`), is a run; the rest are noted
        // without one (`Found::quiet`).
        let prefix = format!("{PR_MOVE}{}:", p.key);
        let last = seen.iter().filter_map(|x| x.strip_prefix(&prefix)?.split_once(':')).filter_map(|(at, was)| Some((at.parse::<i64>().ok()?, was))).max_by_key(|(at, _)| *at);
        if last.map(|(_, was)| was) != Some(state) {
            let quiet = !yours.is_some_and(|why| !tells(board, p, &why));
            out.push(Found { id: format!("{prefix}{now}:{state}"), title: format!("#{} {} in {}: {said}", p.number, p.title, p.repo_slug), url: p.url.clone(), quiet, ..Found::default() });
        }
        if p.state.is_open() && p.checks.failed > 0 {
            let failing = Why { failed: if p.checks.failing.is_empty() { vec![String::new()] } else { p.checks.failing.clone() }, ..Why::default() };
            out.push(Found {
                id: format!("checks:{}@{}", p.key, p.head_oid.as_deref().unwrap_or(&p.head)),
                title: format!("#{} {} in {}: checks failing", p.number, p.title, p.repo_slug),
                url: p.url.clone(),
                text: if p.checks.failing.is_empty() { String::new() } else { format!("Failing: {}", p.checks.failing.join(", ")) },
                quiet: tells(board, p, &failing),
                ..Found::default()
            });
        }
    }
    out
}

/// What a session that needs you waits on, in words.
fn need_words(s: &Session) -> String {
    use crate::model::Need;
    match s.need() {
        Some(Need::Approval) => "waits on you to allow something",
        Some(Need::Question) => "asks you a question",
        Some(Need::Reply) => "asks you something in its reply",
        Some(Need::Message) => "holds another session's message for you",
        Some(Need::Stuck) => "looks stuck",
        Some(Need::Input) => "waits for you to type in its terminal",
        Some(Need::Start) => "waits on a screen of its own before it starts",
        _ => "needs you",
    }
    .to_string()
}

/// A linked worktree two agents or more work in at once, by them: in a linked one it's nearly
/// always a mistake, as they overwrite each other's files, branch and builds. Not a main checkout,
/// which some repos work in that way, nor an app's chats, listed together for having no folder.
fn shared(lane: &Lane, now: i64) -> Option<Found> {
    if lane.chats || lane.origin == crate::model::Origin::Main {
        return None;
    }
    const ACTIVE_MS: i64 = 60 * 60_000;
    let here: Vec<&Session> = lane
        .sessions
        .iter()
        .filter(|s| watched(s) && !s.helps_an_agent() && (matches!(s.status, Status::Working | Status::Needs | Status::Error) || (s.live && now - s.last_activity < ACTIVE_MS)))
        .collect();
    if here.len() < 2 {
        return None;
    }
    let mut keys: Vec<&str> = here.iter().map(|s| s.key.as_str()).collect();
    keys.sort();
    let titles: Vec<String> = here.iter().map(|s| format!("“{}”", s.title)).collect();
    Some(Found { id: format!("{SHARED}{}:{}", lane.id, keys.join(",")), title: format!("{} work in {} at once", titles.join(" and "), lane.callsign), text: lane.path.clone(), ..Found::default() })
}

/// Each orchestrator's session by its key, as its bot's runs have it (`Track::thread`), with when
/// it last looked: for the engine to mark its session before reading and composing it
/// (engine/sessions.rs `with_orchestrators`), so what Jev reads and the board works out from it go
/// by it. `mark` puts it on again once the bots' items have it as their next messages find it.
pub fn sessions(file: &File, runs: &Runs) -> std::collections::HashMap<String, crate::model::Orchestrator> {
    let mut out = std::collections::HashMap::new();
    for s in &file.schedules {
        let Some(scope) = &s.orchestrates else { continue };
        let Some(key) = runs.of.get(&s.run.bot).and_then(|t| t.thread.clone()) else { continue };
        let looked_at = runs.of.get(&s.id).and_then(|t| looked_at(t.runs.iter()));
        out.insert(key, crate::model::Orchestrator { schedule: s.id.clone(), project: scope.project.clone(), paused: s.paused || bot_paused(file, s), looked_at });
    }
    out
}

/// When an orchestrator last looked: its latest run that went to a session.
fn looked_at<'a>(runs: impl Iterator<Item = &'a RunRecord>) -> Option<i64> {
    runs.filter(|r| matches!(r.outcome, Outcome::Started | Outcome::Sent | Outcome::Resumed | Outcome::Queued)).map(|r| r.at).max()
}

/// Marks each orchestrator's session as its own (`Session::orchestrator`): the one its bot keeps
/// going, as its next message finds it, with when it last looked (its latest run that went to a
/// session), which every window and device then says without the schedules.
pub fn mark(lanes: &mut [Lane], items: &[Item], bots: &[crate::bots::Item]) {
    for i in items {
        let Some(scope) = &i.schedule.orchestrates else { continue };
        let Some(key) = bots.iter().find(|b| b.bot.id == i.schedule.run.bot).and_then(|b| b.session.as_ref()) else { continue };
        let looked_at = looked_at(i.runs.iter());
        for s in lanes.iter_mut().flat_map(|l| l.sessions.iter_mut()).filter(|s| &s.key == key) {
            s.orchestrator = Some(crate::model::Orchestrator { schedule: i.schedule.id.clone(), project: scope.project.clone(), paused: i.schedule.paused || i.bot_paused, looked_at });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_orchestrator_is_named_with_its_project_prefix_and_all_projects_is_orchestrator() {
        let project = Orchestrates { project: Some("Northwind".into()), ..Default::default() };
        assert_eq!(name(&project), "Northwind orchestrator");
        assert_eq!(name(&Orchestrates::default()), "Orchestrator");
    }
    use crate::model::{Harness, PrItem, PrState};
    use crate::schedules::{File, Item, Runs, Track};

    const NOW: i64 = 1_800_000_000_000;

    fn orch(id: &str, project: Option<&str>) -> Schedule {
        Schedule { id: id.into(), ..schedule(Orchestrates::of(project), &format!("b-{id}")) }
    }

    fn lane(project: &str, path: &str, sessions: Vec<Session>) -> Lane {
        Lane { path: path.into(), callsign: path.trim_start_matches('/').into(), sessions, ..Lane::new(path, project, "web") }
    }

    fn session(id: &str, status: Status, since: i64) -> Session {
        Session { status, status_since: Some(since), last_activity: since, title: id.into(), ..Session::new(Harness::Claude, "claude", id) }
    }

    fn pr(project: &str, state: PrState) -> PrItem {
        PrItem { project: project.into(), mine: true, head_oid: Some("abc".into()), ..crate::schedules::tests::pr("acme/web#4", state, None) }
    }

    fn ids(found: Vec<Found>) -> Vec<String> {
        found.into_iter().map(|f| f.id).collect()
    }

    #[test]
    fn a_projects_own_orchestrator_keeps_its_sessions_and_all_projects_the_rest() {
        let mut file = File { schedules: vec![orch("all", None), orch("web", Some("Web"))], ..File::default() };
        assert_eq!(owner(&file, "web").map(|s| s.id.as_str()), Some("web"));
        assert_eq!(owner(&file, "Docs").map(|s| s.id.as_str()), Some("all"));
        assert_eq!(owner(&file, crate::board::ELSEWHERE).map(|s| s.id.as_str()), Some("all"));
        assert_eq!(told_elsewhere(&file, &file.schedules[0]), vec!["Web".to_string()]);
        // Paused, its project goes back to All projects'.
        file.schedules[1].paused = true;
        assert_eq!(owner(&file, "Web").map(|s| s.id.as_str()), Some("all"));
        assert!(told_elsewhere(&file, &file.schedules[0]).is_empty());
        file.schedules[0].paused = true;
        assert!(owner(&file, "Web").is_none());
    }

    #[test]
    fn one_orchestrator_for_each_scope() {
        let file = File { schedules: vec![orch("all", None), orch("web", Some("Web"))], ..File::default() };
        assert!(clash(&file, &orch("", Some("web"))).is_some());
        assert!(clash(&file, &orch("", None)).is_some());
        assert!(clash(&file, &orch("", Some("Docs"))).is_none());
        // Saved again as itself, it's no clash.
        assert!(clash(&file, &file.schedules[1]).is_none());
    }

    #[test]
    fn finds_what_waits_on_you_and_not_a_finished_turn() {
        let file = File { schedules: vec![orch("web", Some("Web"))], ..File::default() };
        let s = &file.schedules[0];
        let quiet = Some(crate::board::stalled_excerpt(NOW - 131 * 60_000, None));
        let asks = Session { excerpt: quiet, ..session("asks", Status::Needs, NOW - 1000) };
        let failed = session("failed", Status::Error, NOW - 2000);
        let ended = session("ended", Status::Unread, NOW - 60 * 60_000);
        let working = session("working", Status::Working, NOW - 1000);
        // A main checkout, where two agents at once aren't news.
        let board = Board { lanes: vec![Lane { origin: crate::model::Origin::Main, ..lane("Web", "/w", vec![asks, failed, ended, working]) }], ..Board::default() };
        assert_eq!(ids(found(&board, &file, s, &[], NOW, &[])), vec![format!("waits:claude:claude:asks:{}", NOW - 1000), format!("waits:claude:claude:failed:{}", NOW - 2000)]);
        // What one says is in words, not the mark the windows count a live time up from.
        assert_eq!(found(&board, &file, s, &[], NOW, &[])[0].text, "No activity for 2h 11m");
    }

    #[test]
    fn a_bots_own_question_isnt_found_but_its_errors_and_calls_to_allow_are() {
        let file = File { schedules: vec![orch("web", Some("Web"))], ..File::default() };
        let bots = |status: Status, excerpt: &str, asks: bool| {
            let bot = Some(crate::model::SessionBot { id: "b-ops".into(), slug: "ops".into(), name: "Ops".into(), current: true, ..Default::default() });
            let board = Board { lanes: vec![lane("Web", "/w", vec![Session { bot, asks, excerpt: Some(excerpt.into()), ..session("ops", status, NOW - 1000) }])], ..Board::default() };
            found(&board, &file, &file.schedules[0], &[], NOW, &[]).into_iter().map(|f| f.title).collect::<Vec<_>>()
        };
        // Its open asks, laid over its session (board/overlays.rs `apply_bot_asks`), and a question
        // its harness holds for you.
        assert!(bots(Status::Needs, "Asks you · Which PR carries the deploy?", true).is_empty());
        assert!(bots(Status::Needs, "Asks you · Which PR carries the deploy?", false).is_empty());
        assert_eq!(bots(Status::Needs, "Bash: terraform plan", false), ["“ops” waits on you to allow something"]);
        assert_eq!(bots(Status::Error, "API error", false), ["“ops” stopped with an error"]);
        // A session of yours that asks the same is still told.
        let mine = Session { asks: true, excerpt: Some("Asks you · Which PR carries the deploy?".into()), ..session("mine", Status::Needs, NOW - 1000) };
        let board = Board { lanes: vec![lane("Web", "/w", vec![mine])], ..Board::default() };
        assert_eq!(found(&board, &file, &file.schedules[0], &[], NOW, &[]).len(), 1);
    }

    #[test]
    fn a_teammates_session_on_the_same_work_is_told_once_to_the_orchestrator_of_its_project() {
        let file = File { schedules: vec![orch("web", Some("Web")), orch("all", None)], ..File::default() };
        let mut l = lane("Web", "/w", vec![session("ours", Status::Working, NOW - 1000)]);
        (l.repo_slug, l.sessions[0].title) = (Some("acme/web".into()), "Checkout retries for #4".into());
        let mut board = Board { lanes: vec![l], ..Board::default() };
        let theirs = |project: &str, title: &str| TeamSessionSummary {
            id: "teammate:1".into(), project: project.into(), person: "Sam".into(), repo: "acme/web".into(), branch: Some("retries".into()),
            pr: None, title: Some(title.into()), status: Status::Idle, last_activity: NOW - 1000, offline: false,
        };
        let team = [theirs("Web", "Retry checkouts (#4)"), TeamSessionSummary { id: "teammate:2".into(), ..theirs("Web", "Search page") }];
        let told = found(&board, &file, &file.schedules[0], &team, NOW, &[]);
        assert_eq!(told.iter().map(|f| (f.id.as_str(), f.title.as_str(), f.text.as_str())).collect::<Vec<_>>(), [(
            "team:teammate:1:claude:claude:ours",
            "“Checkout retries for #4” and a teammate’s session may be the same work",
            "Sam’s “Retry checkouts (#4)”, acme/web on retries: both name #4",
        )]);
        // It waits out the gap between looks, as a session that waits on you does.
        assert!(resting(&[RunRecord { at: NOW - 60_000, outcome: Outcome::Sent, ..RunRecord::default() }], &told, NOW));
        // Another project's orchestrator isn't told, nor of a team in a project that isn't its own.
        assert!(found(&board, &file, &file.schedules[1], &team, NOW, &[]).is_empty());
        assert!(found(&board, &file, &file.schedules[0], &[theirs("Docs", "Retry checkouts (#4)")], NOW, &[]).is_empty());
        // Four is a pull request: one of them is on the other's.
        board.prs = vec![PrItem { mine: false, ..pr("Web", PrState::Open) }];
        assert!(found(&board, &file, &file.schedules[0], &team, NOW, &[]).is_empty());
    }

    #[test]
    fn it_rests_between_runs_unless_two_agents_share_a_worktree() {
        let ran = |at: i64, outcome: Outcome| RunRecord { at, outcome, ..RunRecord::default() };
        let waits = vec![Found { id: "waits:k:1".into(), ..Found::default() }];
        // Looked five minutes ago: what it found waits for the gap to pass.
        assert!(resting(&[ran(NOW - 5 * 60_000, Outcome::Sent)], &waits, NOW));
        assert!(resting(&[ran(NOW - 5 * 60_000, Outcome::Queued)], &waits, NOW), "a run waiting for its session's turn to end looked too");
        // Once it has, or when it never looked, or only skipped, it runs.
        assert!(!resting(&[ran(NOW - GAP_MS, Outcome::Sent)], &waits, NOW));
        assert!(!resting(&[], &waits, NOW));
        assert!(!resting(&[ran(NOW - 60_000, Outcome::Skipped)], &waits, NOW));
        // Two agents in one worktree don't wait, nor a PR's move that's yours.
        let shared = vec![Found { id: format!("{SHARED}/w:a,b"), ..Found::default() }];
        assert!(!resting(&[ran(NOW - 60_000, Outcome::Sent)], &shared, NOW));
        let approved = vec![Found { id: format!("{PR_MOVE}acme/web#4:{NOW}:approved"), ..Found::default() }];
        assert!(!resting(&[ran(NOW - 60_000, Outcome::Sent)], &approved, NOW));
    }

    #[test]
    fn leaves_out_what_isnt_its_to_watch() {
        let file = File { schedules: vec![orch("web", Some("Web")), orch("all", None)], ..File::default() };
        let mut own = session("own", Status::Needs, NOW);
        own.orchestrator = Some(crate::model::Orchestrator { schedule: "web".into(), project: Some("Web".into()), ..Default::default() });
        let mut snoozed = session("snoozed", Status::Needs, NOW);
        snoozed.snoozed_until = Some(NOW + 1000);
        let mut headless = session("headless", Status::Unread, 0);
        headless.headless = true;
        let mut finished = session("finished", Status::Unread, 0);
        finished.finished = Some(Default::default());
        let mut incognito = session("incognito", Status::Needs, NOW);
        incognito.incognito = Some("incognito".into());
        let elsewhere = session("other", Status::Needs, NOW);
        let board = Board { lanes: vec![lane("Web", "/w", vec![own, snoozed, headless, finished, incognito]), lane("Docs", "/d", vec![elsewhere])], ..Board::default() };
        assert!(found(&board, &file, &file.schedules[0], &[], NOW, &[]).is_empty());
        // Docs has no orchestrator of its own: All projects' keeps it.
        assert_eq!(found(&board, &file, &file.schedules[1], &[], NOW, &[]).len(), 1);
    }

    /// What a run is for, and what's only noted, by their ids.
    fn runs_and_notes(found: Vec<Found>) -> (Vec<String>, Vec<String>) {
        let (quiet, runs): (Vec<Found>, Vec<Found>) = found.into_iter().partition(|f| f.quiet);
        (ids(runs), ids(quiet))
    }

    #[test]
    fn a_prs_moves_are_noted_once_and_only_what_waits_on_you_is_a_run() {
        let file = File { schedules: vec![orch("web", Some("Web"))], ..File::default() };
        let s = &file.schedules[0];
        let at = |state: PrState| Board { prs: vec![pr("Web", state)], ..Board::default() };
        let told = |state: PrState, seen: &[String], now: i64| runs_and_notes(found(&at(state), &file, s, &[], now, seen));
        let none: Vec<String> = Vec::new();
        // Opened, a draft, merged or closed: only noted, as Codealong shows it and the next run
        // reads it.
        assert_eq!(told(PrState::Open, &[], 10), (none.clone(), vec!["pr:acme/web#4:10:open".to_string()]));
        assert_eq!(told(PrState::Merged, &[], 10), (none.clone(), vec!["pr:acme/web#4:10:merged".to_string()]));
        assert_eq!(told(PrState::Approved, &[], 10), (vec!["pr:acme/web#4:10:approved".to_string()], none.clone()));
        // Noted already, it isn't again, a push while it's approved too.
        let mut seen = vec!["pr:acme/web#4:10:approved".to_string()];
        assert_eq!(told(PrState::Approved, &seen, 20), (none.clone(), none.clone()));
        let mut pushed = at(PrState::Approved);
        pushed.prs[0].head_oid = Some("def".into());
        assert!(found(&pushed, &file, s, &[], 20, &seen).is_empty());
        // A push takes the approval away (noted), and an approval comes again: a run.
        assert_eq!(told(PrState::Open, &seen, 20), (none.clone(), vec!["pr:acme/web#4:20:open".to_string()]));
        seen.push("pr:acme/web#4:20:open".into());
        assert_eq!(told(PrState::Approved, &seen, 30).0, vec!["pr:acme/web#4:30:approved"]);
        // Sent back, its review dismissed, and sent back again: each time a run.
        let back = vec!["pr:acme/web#4:10:changes".to_string(), "pr:acme/web#4:20:open".to_string()];
        assert_eq!(told(PrState::Changes, &back, 30).0, vec!["pr:acme/web#4:30:changes"]);
        // With its oldest moves trimmed from the list, a move is still told, by an id none kept has.
        let trimmed = vec!["pr:acme/web#4:20:closed".to_string(), "pr:acme/web#4:30:open".to_string()];
        assert_eq!(told(PrState::Closed, &trimmed, 40).1, vec!["pr:acme/web#4:40:closed"]);
        let mut failing = at(PrState::Open);
        failing.prs[0].checks.failed = 1;
        assert_eq!(runs_and_notes(found(&failing, &file, s, &[], NOW, &["pr:acme/web#4:1:open".to_string()])), (vec!["checks:acme/web#4@abc".to_string()], none.clone()));
        // One whose running primary session its nudge tells of it is that session's to see to,
        // and only noted; what its nudge leaves out (an approval, failing checks, by
        // `nudge_about`) is still a run.
        let primary = Session { live: true, ..session("p", Status::Idle, NOW) };
        let nudged = |state: PrState, about: crate::config::NudgeAbout| {
            let mut b = Board { lanes: vec![lane("Web", "/w", vec![primary.clone()])], nudge_about: about, ..failing.clone() };
            (b.prs[0].state, b.prs[0].nudge, b.prs[0].primary) = (state, true, Some(primary.key.clone()));
            runs_and_notes(found(&b, &file, s, &[], NOW, &[]))
        };
        assert_eq!(nudged(PrState::Approved, crate::config::NudgeAbout::Everything), (none.clone(), vec![format!("pr:acme/web#4:{NOW}:approved"), "checks:acme/web#4@abc".to_string()]));
        assert_eq!(nudged(PrState::Approved, crate::config::NudgeAbout::Feedback), (vec![format!("pr:acme/web#4:{NOW}:approved"), "checks:acme/web#4@abc".to_string()], none.clone()));
        assert_eq!(nudged(PrState::Changes, crate::config::NudgeAbout::Feedback), (vec!["checks:acme/web#4@abc".to_string()], vec![format!("pr:acme/web#4:{NOW}:changes")]));
        // One whose primary has stopped, and isn't resumed for its news, is yours too.
        let mut stopped = Board { nudge_about: crate::config::NudgeAbout::Everything, ..failing.clone() };
        (stopped.prs[0].nudge, stopped.prs[0].primary) = (true, Some("claude:claude:gone".into()));
        assert_eq!(runs_and_notes(found(&stopped, &file, s, &[], NOW, &["pr:acme/web#4:1:open".to_string()])).0, vec!["checks:acme/web#4@abc"]);
        // Another project's PR, or one neither yours nor worked on here, isn't its.
        assert!(found(&Board { prs: vec![pr("Docs", PrState::Approved)], ..Board::default() }, &file, s, &[], NOW, &[]).is_empty());
        let mut theirs = at(PrState::Approved);
        theirs.prs[0].mine = false;
        assert!(found(&theirs, &file, s, &[], NOW, &[]).is_empty());
    }

    #[test]
    fn two_agents_in_a_linked_worktree_are_found_once_for_who_they_are() {
        let file = File { schedules: vec![orch("web", Some("Web"))], ..File::default() };
        let s = &file.schedules[0];
        let two = vec![session("a", Status::Working, NOW), session("b", Status::Working, NOW)];
        let linked = Board { lanes: vec![Lane { origin: crate::model::Origin::Script, ..lane("Web", "/w", two.clone()) }], ..Board::default() };
        assert_eq!(ids(found(&linked, &file, s, &[], NOW, &[])), vec!["shared:/w:claude:claude:a,claude:claude:b"]);
        let main = Board { lanes: vec![Lane { origin: crate::model::Origin::Main, ..lane("Web", "/w", two) }], ..Board::default() };
        assert!(found(&main, &file, s, &[], NOW, &[]).is_empty());
    }

    #[test]
    fn its_session_is_known_from_its_runs_before_the_board_is() {
        let file = File { schedules: vec![orch("web", Some("Web")), orch("plain", None)], ..File::default() };
        let ran = |at: i64, outcome: Outcome| RunRecord { at, outcome, ..RunRecord::default() };
        // Its session is its bot's, and when it looked its own runs say.
        let runs = Runs {
            of: [("b-web".to_string(), Track { thread: Some("claude:claude:t".into()), ..Track::default() }), ("web".to_string(), Track { runs: vec![ran(10, Outcome::Sent), ran(20, Outcome::Skipped)], ..Track::default() })].into(),
            ..Runs::default()
        };
        let by = sessions(&file, &runs);
        assert_eq!(by.len(), 1, "one with no session yet has none");
        let o = &by["claude:claude:t"];
        assert_eq!((o.schedule.as_str(), o.project.as_deref(), o.looked_at), ("web", Some("Web"), Some(10)));
    }

    /// An orchestrator whose bot's schedules are paused keeps watch over nothing, as one turned off:
    /// All projects' takes its sessions, and its session says it's off.
    #[test]
    fn an_orchestrator_whose_bots_schedules_are_paused_is_off() {
        let (web, all) = (orch("web", Some("Web")), orch("all", None));
        let bot = |id: &str, paused| crate::bots::schedule(&crate::bots::Bot { id: id.into(), slug: id.into(), name: id.into(), prompt: "Keep watch.".into(), paused, ..Default::default() });
        let file = |paused| File { schedules: vec![web.clone(), all.clone(), bot("b-web", paused), bot("b-all", false)], ..File::default() };
        assert!(on_in(&file(false), &web) && !on_in(&file(true), &web));
        assert_eq!(owner(&file(false), "Web").map(|s| s.id.as_str()), Some("web"));
        assert_eq!(owner(&file(true), "Web").map(|s| s.id.as_str()), Some("all"), "All projects' takes its sessions");
        assert_eq!(told_elsewhere(&file(false), &all), ["Web"]);
        assert!(told_elsewhere(&file(true), &all).is_empty());
        let runs = Runs { of: [("b-web".to_string(), Track { thread: Some("claude:claude:t".into()), ..Track::default() })].into(), ..Runs::default() };
        assert!(sessions(&file(true), &runs)["claude:claude:t"].paused, "its session says it's off");
        assert!(!sessions(&file(false), &runs)["claude:claude:t"].paused);
        // A list without the bots says nothing of them.
        assert!(on_in(&File { schedules: vec![web.clone()], ..File::default() }, &web));
    }

    #[test]
    fn its_session_is_marked_as_its_own() {
        let s = orch("web", Some("Web"));
        let ran = |at: i64, outcome: Outcome| RunRecord { at, outcome, ..RunRecord::default() };
        let item = Item { schedule: s, runs: vec![ran(30, Outcome::Skipped), ran(20, Outcome::Sent), ran(10, Outcome::Started)], ..Item::default() };
        // The session its bot keeps going, as its next message finds it.
        let bot = crate::bots::Item { bot: crate::bots::Bot { id: "b-web".into(), ..Default::default() }, session: Some("claude:claude:t".into()), ..Default::default() };
        let mut lanes = vec![lane("Web", "/w", vec![session("t", Status::Idle, 0), session("u", Status::Idle, 0)])];
        mark(&mut lanes, &[item], &[bot]);
        assert_eq!(lanes[0].sessions[0].orchestrator.as_ref().map(|o| o.schedule.as_str()), Some("web"));
        // When it last looked: a run that went to its session, not one skipped since.
        assert_eq!(lanes[0].sessions[0].orchestrator.as_ref().and_then(|o| o.looked_at), Some(20));
        assert!(lanes[0].sessions[1].orchestrator.is_none());
        // Off while its bot's schedules are paused.
        let item = Item { bot_paused: true, schedule: orch("web", Some("Web")), ..Item::default() };
        let bot = crate::bots::Item { bot: crate::bots::Bot { id: "b-web".into(), paused: true, ..Default::default() }, session: Some("claude:claude:t".into()), ..Default::default() };
        mark(&mut lanes, &[item], &[bot]);
        assert!(lanes[0].sessions[0].orchestrator.as_ref().is_some_and(|o| o.paused));
    }

    #[test]
    fn an_orchestrator_never_merges_and_messages_or_starts_only_when_let() {
        use codealong_peer::api;
        let mut may = Orchestrates::of(Some("Web"));
        assert!(refused(api::PR_MERGE, &may).is_some());
        assert!(refused(api::PR_REVIEW, &may).is_some());
        assert!(refused(api::WORKTREE_REMOVE, &may).is_some());
        assert!(refused(api::SESSION_ARCHIVE, &may).is_some());
        assert!(refused(crate::actions::AGENT_ARCHIVE, &may).is_some());
        assert!(refused(api::AGENT_MESSAGE, &may).is_some_and(|w| w.contains("--may-send")));
        assert!(refused(api::HELPER_START, &may).is_some_and(|w| w.contains("--may-start")));
        assert!(refused(api::SESSION_SEND, &may).is_some_and(|w| w.contains("--may-send")));
        assert!(refused(api::START, &may).is_some_and(|w| w.contains("--may-start")));
        assert!(refused(api::SESSION_SUGGEST, &may).is_none());
        assert!(refused(api::SESSION_TAG, &may).is_none());
        (may.send, may.start) = (true, true);
        assert!(refused(api::SESSION_SEND, &may).is_none());
        assert!(refused(api::START, &may).is_none());
        assert!(refused(api::PR_MERGE, &may).is_some(), "letting it send lets it merge nothing");
    }

    #[test]
    fn an_orchestrator_is_checked_for_its_project_and_its_shape() {
        let cfg = Config { projects: vec![crate::config::ProjectCfg { name: "Web".into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }], ..Config::default() };
        assert!(check(&orch("web", Some("web")), &cfg).is_ok());
        assert!(check(&orch("docs", Some("Docs")), &cfg).is_err());
        let mut new_each = orch("all", None);
        new_each.run.to = To::New;
        assert!(check(&new_each, &cfg).is_err());
        // One keeping a session of its own is from before orchestrators woke a bot (`adopt`).
        let mut kept = orch("all", None);
        kept.run.to = To::Thread;
        assert!(check(&kept, &cfg).is_err());
        let mut shared = orch("all", None);
        shared.runs_on = RunsOn::One { prefer: String::new() };
        assert!(check(&shared, &cfg).is_err());
    }

    /// A new orchestrator's bot is named for what it keeps watch over, or with a number where a bot
    /// of yours has that name, wears a compass, uses `FRESH_AFTER`, and may do what
    /// was asked; its schedule, named for the watch, wakes it.
    #[test]
    fn an_orchestrators_bot_is_named_as_it_is_and_may_do_what_was_asked() {
        let scope = Orchestrates::of(Some("Web"));
        let may = crate::bots::May { send: true, start: false, wake: false };
        let none = crate::bots::File::default();
        let b = bot(&scope, "codex", Some("gpt-6".into()), may, &none);
        assert_eq!((b.name.as_str(), b.slug.as_str(), b.emoji.as_str(), b.account.as_str(), b.model.as_deref()), ("Web orchestrator", "web-orchestrator", EMOJI, "codex", Some("gpt-6")));
        assert!(b.heard.is_normal() && b.fresh_after == FRESH_AFTER && b.may.send && !b.may.start && b.folder.is_empty());
        assert!(b.prompt.starts_with(PROMPT_OPENS) && b.prompt.contains("orchestrate.md"));
        let mine = crate::bots::File { bots: vec![crate::bots::Bot { name: "Web Orchestrator".into(), slug: "mine".into(), ..Default::default() }] };
        assert_eq!(bot(&scope, "", None, may, &mine).name, "Web orchestrator 2");
        // A project's name long enough that its slug is cut short: the number still tells it apart.
        let long = Orchestrates::of(Some("Northwind customer onboarding portal"));
        let first = bot(&long, "", None, may, &none);
        assert_eq!(first.slug.len(), 40);
        let second = bot(&long, "", None, may, &crate::bots::File { bots: vec![first.clone()] });
        assert!(second.slug.ends_with("-2") && second.slug.len() <= 40 && second.slug != first.slug, "{}", second.slug);
        assert_eq!(second.name, "Northwind customer onboarding portal orchestrator 2");
        assert!(crate::bots::check(&second, &Config::default()).is_ok());
        let third = bot(&long, "", None, may, &crate::bots::File { bots: vec![first, second.clone()] });
        assert!(third.slug.ends_with("-3"), "{}", third.slug);
        let s = schedule(scope.clone(), "b-1");
        assert_eq!((s.run.to, s.run.bot.as_str(), s.run.prompt.as_str()), (To::Bot, "b-1", prompt(&scope).as_str()));
        assert!(s.notes && s.orchestrates == Some(scope));
        assert_eq!((s.name.as_str(), watch_name(&Orchestrates::default()).as_str()), ("Watch over Web", "Watch over All projects"));
    }

    /// Any bot can keep watch. Named, it takes a project's watch over from the bot that kept it,
    /// the runs and what it has seen going on, and the watch's orchestrator name becoming the
    /// watch's; it keeps watch over nothing else, and looks at once unless its schedules are
    /// paused. With no bot named, the one there is goes on, resumed, or the template's is made.
    #[test]
    fn a_bot_takes_a_projects_watch_over_and_keeps_watch_over_one_thing() {
        let dir = crate::fixtures::scratch("orchestrate-watch");
        let project = |name: &str| crate::config::ProjectCfg { name: name.into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        let cfg = Config { projects: vec![project("Web"), project("Docs")], ..Config::default() };
        let zone = crate::schedules::rule::Local;
        let watch = |project: Option<&str>, bot: Option<&str>| super::super::Watch { project: project.map(str::to_string), bot: bot.map(str::to_string), ..Default::default() };
        let orchestrate = |w, now| match super::super::orchestrate_in(&dir, w, None, None, &cfg, now, &zone).unwrap() {
            OpResult::Orchestrated { schedule, added } => (schedule, added),
            other => panic!("{other:?}"),
        };
        let looks = |id: &str| crate::schedules::load_runs_in(&dir).unwrap().fired.iter().filter(|f| f.schedule == id).count();

        // Web's orchestrator, as `orchestrator start web` makes one, said in Settings' spelling.
        let (web, added) = orchestrate(watch(Some("web"), None), 10);
        let made = crate::bots::load_in(&dir).unwrap().bots[0].clone();
        assert!(added && web.run.bot == made.id && made.name == "Web orchestrator" && !made.may.send && !made.may.start);
        assert_eq!((web.name.as_str(), web.orchestrates.as_ref().and_then(|o| o.project.as_deref()), looks(&web.id)), ("Watch over Web", Some("Web"), 1));
        crate::schedules::change_runs_in(&dir, |r| r.of.entry(web.id.clone()).or_default().seen.push("s:claude:a".into())).unwrap();

        // Your bot takes it over: the same schedule, its runs, waking it now; the bot it woke
        // keeps its session and notes, and keeps watch over nothing.
        let mine = crate::bots::save_in(&dir, crate::bots::Bot { name: "Web helper".into(), prompt: "Look after Web.".into(), ..Default::default() }, None, &cfg, 20).unwrap();
        let (taken, added) = orchestrate(watch(Some("Web"), Some("bot:web-helper")), 30);
        assert!(!added && taken.id == web.id && taken.run.bot == mine.id && taken.run.to == To::Bot);
        assert_eq!(crate::schedules::load_runs_in(&dir).unwrap().of[&web.id].seen, vec!["s:claude:a".to_string()], "what it has seen goes on");
        assert_eq!(looks(&web.id), 2);
        // One named as an orchestrator was is named for the watch once another bot takes it.
        crate::schedules::change_in(&dir, |f| {
            f.schedules[0].name = name(&Orchestrates::of(Some("Web")));
            f.schedules[0].run.bot = made.id.clone();
            Ok(())
        })
        .unwrap();
        assert_eq!(orchestrate(watch(Some("Web"), Some(&mine.id)), 40).0.name, "Watch over Web");
        // One you named yourself keeps its name.
        crate::schedules::change_in(&dir, |f| {
            f.schedules[0].name = "Web's eyes".into();
            f.schedules[0].run.bot = made.id.clone();
            Ok(())
        })
        .unwrap();
        assert_eq!(orchestrate(watch(Some("Web"), Some(&mine.id)), 50).0.name, "Web's eyes");

        // Set to keep watch over Docs, it stops keeping watch over Web: one thing at a time.
        let (docs, added) = orchestrate(watch(Some("Docs"), Some(&mine.id)), 60);
        let file = crate::schedules::load_in(&dir).unwrap();
        assert!(added && docs.run.bot == mine.id && docs.name == "Watch over Docs");
        assert_eq!(file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec![docs.id.as_str()]);
        assert!(!crate::schedules::load_runs_in(&dir).unwrap().of.contains_key(&web.id), "its runs go with it");

        // A bot whose schedules are paused keeps watch from when they're resumed: no look now.
        crate::bots::save_in(&dir, crate::bots::Bot { paused: true, ..crate::bots::load_in(&dir).unwrap().find(&mine.id).unwrap().clone() }, None, &cfg, 70).unwrap();
        let (all, _) = orchestrate(watch(None, Some(&mine.id)), 80);
        assert_eq!((all.orchestrates.clone(), looks(&all.id)), (Some(Orchestrates::default()), 0));
        assert!(crate::bots::load_in(&dir).unwrap().find(&mine.id).unwrap().paused, "keeping watch doesn't resume it");
        // Started as an orchestrator, with no bot named, the one that keeps watch is resumed, and looks.
        let (again, added) = orchestrate(watch(None, None), 90);
        assert!(!added && again.id == all.id && !crate::bots::load_in(&dir).unwrap().find(&mine.id).unwrap().paused);
        assert_eq!(looks(&all.id), 1);
        // A bot that isn't there is said so.
        assert!(super::super::orchestrate_in(&dir, watch(Some("Web"), Some("bot:nobody")), None, None, &cfg, 100, &zone).is_err());
    }

    /// The watch and its bot are checked before either is saved: an account that isn't one, or
    /// leave only your user may give, changes nothing. And a bot keeps watch over one thing however
    /// its watch is saved.
    #[test]
    fn a_watch_turned_down_is_left_as_it_was_and_a_bot_keeps_watch_over_one_thing() {
        let dir = crate::fixtures::scratch("orchestrate-watch-checked");
        let project = |name: &str| crate::config::ProjectCfg { name: name.into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        let cfg = Config { projects: vec![project("Web"), project("Docs")], ..Config::default() };
        let zone = crate::schedules::rule::Local;
        let ask = |w: super::super::Watch, by: Option<&str>| super::super::orchestrate_in(&dir, w, by, None, &cfg, 10, &zone);
        let watch = |bot: &str| super::super::Watch { project: Some("Web".into()), bot: Some(bot.into()), ..Default::default() };
        ask(super::super::Watch { project: Some("Web".into()), ..Default::default() }, None).unwrap();
        crate::schedules::change_in(&dir, |f| {
            f.schedules[0].paused = true;
            Ok(())
        })
        .unwrap();
        let had = crate::schedules::load_in(&dir).unwrap().schedules[0].clone();
        let mine = crate::bots::save_in(&dir, crate::bots::Bot { name: "Web helper".into(), prompt: "Look after Web.".into(), may: crate::bots::May { send: false, start: true, wake: true }, ..Default::default() }, None, &cfg, 20).unwrap();
        let unchanged = || {
            assert_eq!(crate::schedules::load_in(&dir).unwrap().schedules, vec![had.clone()], "the watch as it was: its bot's, paused");
            assert_eq!(crate::bots::load_in(&dir).unwrap().find(&mine.id), Some(&mine));
        };
        assert!(ask(super::super::Watch { account: "nobody".into(), ..watch(&mine.id) }, None).unwrap_err().to_string().contains("nobody isn't one of the accounts"));
        unchanged();
        // An agent may not let it message sessions again while it may wake them: that would let its
        // messages go as your user's (`bots::lets_wake`). Your user may.
        let err = ask(super::super::Watch { send: Some(true), ..watch(&mine.id) }, Some("claude:claude:agent")).unwrap_err().to_string();
        assert!(err.contains("Only your user"), "{err}");
        unchanged();
        ask(super::super::Watch { send: Some(true), ..watch(&mine.id) }, None).unwrap();
        assert!(crate::bots::load_in(&dir).unwrap().find(&mine.id).unwrap().wakes());
        // A second watch for it, saved as a schedule (its dialog, `schedule edit --to-bot`), is turned down.
        let docs = schedule(Orchestrates::of(Some("Docs")), &mine.id);
        let err = crate::schedules::save_in(&dir, docs, None, None, &cfg, 30, &zone).unwrap_err().to_string();
        assert!(err.contains("a bot keeps watch over one thing"), "{err}");
    }

    /// What a bot's session kept watch over is noted on its track as it takes a watch, moves it or
    /// hands it to another bot, so its words of each stay under that project's word
    /// (decisions.rs `projects_of`); and a watch that wouldn't save, named as another schedule
    /// is, leaves the one the bot had, with its runs.
    #[test]
    fn what_a_bots_session_watched_stays_noted_and_a_refused_move_leaves_its_watch() {
        let dir = crate::fixtures::scratch("orchestrate-watched");
        let project = |name: &str| crate::config::ProjectCfg { name: name.into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        let cfg = Config { projects: vec![project("Web"), project("Docs")], ..Config::default() };
        let zone = crate::schedules::rule::Local;
        let ask = |project: &str, bot: &str| super::super::orchestrate_in(&dir, super::super::Watch { project: Some(project.into()), bot: Some(bot.into()), ..Default::default() }, None, None, &cfg, 10, &zone);
        let save = |name: &str| crate::bots::save_in(&dir, crate::bots::Bot { name: name.into(), prompt: "Look after it.".into(), ..Default::default() }, None, &cfg, 1).unwrap();
        let (mine, theirs) = (save("Mine"), save("Theirs"));
        // Each has a session going.
        crate::schedules::change_runs_in(&dir, |r| {
            for b in [&mine.id, &theirs.id] {
                r.of.entry(b.clone()).or_default().thread = Some(format!("claude:claude:{b}"));
            }
        })
        .unwrap();
        let track = |b: &str| crate::schedules::load_runs_in(&dir).unwrap().of.get(b).cloned().unwrap_or_default();
        ask("Web", &mine.id).unwrap();
        assert_eq!(track(&mine.id).watched, vec![Some("Web".to_string())]);
        // Another schedule has the name its watch over Docs would take: nothing changes.
        crate::schedules::change_in(&dir, |f| {
            f.schedules.push(Schedule { id: "s-x".into(), name: "Watch over Docs".into(), ..Schedule::default() });
            Ok(())
        })
        .unwrap();
        let web = crate::schedules::load_in(&dir).unwrap().schedules.iter().find(|s| s.name == "Watch over Web").unwrap().id.clone();
        crate::schedules::change_runs_in(&dir, |r| r.of.entry(web.clone()).or_default().seen.push("s:claude:a".into())).unwrap();
        assert!(ask("Docs", &mine.id).unwrap_err().to_string().contains("There's a schedule named Watch over Docs already"));
        assert!(crate::schedules::load_in(&dir).unwrap().schedules.iter().any(|s| s.id == web), "the watch it had stays");
        assert_eq!(track(&web).seen, vec!["s:claude:a".to_string()], "with its runs");
        crate::schedules::change_in(&dir, |f| {
            f.schedules.retain(|s| s.id != "s-x");
            Ok(())
        })
        .unwrap();
        // Moved to Docs: Web stays noted beside it.
        ask("Docs", &mine.id).unwrap();
        assert_eq!(track(&mine.id).watched, vec![Some("Web".to_string()), Some("Docs".to_string())]);
        // Docs taken over by another bot: noted on both.
        ask("Docs", &theirs.id).unwrap();
        assert_eq!(track(&theirs.id).watched, vec![Some("Docs".to_string())]);
        assert_eq!(track(&mine.id).watched.len(), 2);
        // A new session of its takes over: the old one keeps what it watched, and the new one,
        // which goes on from its notes and gets the look queued for it, has it too.
        crate::schedules::change_runs_in(&dir, |r| {
            let t = r.of.get_mut(&mine.id).unwrap();
            crate::schedules::took_over(t, "claude:claude:next", None, false, 20);
            t.thread = Some("claude:claude:next".into());
        })
        .unwrap();
        let t = track(&mine.id);
        assert!(t.watched.len() == 2 && t.was.last().is_some_and(|p| p.watched.len() == 2), "{t:?}");
        let of = crate::bots::watched_of(&crate::schedules::load_runs_in(&dir).unwrap());
        assert_eq!(of["claude:claude:next"], vec![Some("Web".to_string()), Some("Docs".to_string())], "the session that takes over");
        // A runs file that can't be written stops a watch changing hands before it does, so what
        // the bot that had it watched is noted once it goes (here, a session from before notes).
        crate::schedules::change_runs_in(&dir, |r| r.of.get_mut(&theirs.id).unwrap().watched.clear()).unwrap();
        let third = save("Third");
        let lock = dir.join("schedule-runs.json.lock");
        let _ = std::fs::remove_file(&lock);
        std::fs::create_dir(&lock).unwrap();
        assert!(ask("Docs", &mine.id).is_err());
        let docs_of = || crate::schedules::load_in(&dir).unwrap().schedules.iter().find(|s| s.name == "Watch over Docs").map(|s| s.run.bot.clone());
        assert_eq!(docs_of(), Some(theirs.id.clone()), "the watch stays where it was");
        // A first watch, over a project nobody watches, isn't saved either.
        assert!(ask("Web", &third.id).is_err());
        assert!(!crate::schedules::load_in(&dir).unwrap().schedules.iter().any(|s| s.name == "Watch over Web"), "no watch over Web");
        std::fs::remove_dir(&lock).unwrap();
        ask("Docs", &mine.id).unwrap();
        assert_eq!(docs_of(), Some(mine.id.clone()));
        assert_eq!(track(&theirs.id).watched, vec![Some("Docs".to_string())], "noted on the one it left");
        // Schedules that can't be written stop it too, with nothing noted on the bot it'd go to.
        let lock = dir.join("schedules.json.lock");
        let _ = std::fs::remove_file(&lock);
        std::fs::create_dir(&lock).unwrap();
        assert!(ask("Docs", &third.id).is_err());
        std::fs::remove_dir(&lock).unwrap();
        assert_eq!(docs_of(), Some(mine.id.clone()), "the watch stays where it was");
        assert!(track(&third.id).watched.is_empty(), "{:?}", track(&third.id));
        // With its runs file unreadable, moving its watch changes nothing: Docs stays watched.
        let docs = crate::schedules::load_in(&dir).unwrap().schedules.iter().find(|s| s.name == "Watch over Docs").unwrap().id.clone();
        std::fs::write(dir.join("schedule-runs.json"), "{ not json").unwrap();
        assert!(ask("Web", &theirs.id).is_err());
        let left = crate::schedules::load_in(&dir).unwrap().schedules;
        assert!(left.iter().any(|s| s.id == docs) && !left.iter().any(|s| s.name == "Watch over Web"), "{left:?}");
    }

    /// A watch asked for with no bot named makes one only once it's taken: refused (named as
    /// another schedule is, or its runs file can't be written), it leaves no bot behind, and
    /// asked again it's the one bot, by its own name, that keeps it.
    #[test]
    fn a_watch_refused_leaves_no_bot_made_for_it() {
        let dir = crate::fixtures::scratch("orchestrate-made");
        let project = |name: &str| crate::config::ProjectCfg { name: name.into(), repos: Vec::new(), folders: Vec::new(), chrome_profile: None, default: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None };
        let cfg = Config { projects: vec![project("Web")], ..Config::default() };
        let zone = crate::schedules::rule::Local;
        let ask = || super::super::orchestrate_in(&dir, super::super::Watch { project: Some("Web".into()), ..Default::default() }, None, None, &cfg, 10, &zone);
        let bots = || crate::bots::load_in(&dir).unwrap().bots;
        // Another schedule has the name its watch would take.
        crate::schedules::change_in(&dir, |f| {
            f.schedules.push(Schedule { id: "s-x".into(), name: "Watch over Web".into(), ..Schedule::default() });
            Ok(())
        })
        .unwrap();
        assert!(ask().unwrap_err().to_string().contains("There's a schedule named Watch over Web already"));
        assert!(bots().is_empty(), "{:?}", bots());
        crate::schedules::change_in(&dir, |f| {
            f.schedules.clear();
            Ok(())
        })
        .unwrap();
        // Its runs file can be read but not written.
        crate::schedules::change_runs_in(&dir, |_| ()).unwrap();
        let lock = dir.join("schedule-runs.json.lock");
        let _ = std::fs::remove_file(&lock);
        std::fs::create_dir(&lock).unwrap();
        assert!(ask().is_err());
        assert!(bots().is_empty(), "{:?}", bots());
        std::fs::remove_dir(&lock).unwrap();
        // Its schedules can't be written: the bot made for it goes again.
        let lock = dir.join("schedules.json.lock");
        let _ = std::fs::remove_file(&lock);
        std::fs::create_dir(&lock).unwrap();
        assert!(ask().is_err());
        assert!(bots().is_empty(), "{:?}", bots());
        std::fs::remove_dir(&lock).unwrap();
        // Asked again, one bot keeps it, by its own name.
        ask().unwrap();
        let made = bots();
        assert_eq!(made.iter().map(|b| b.slug.as_str()).collect::<Vec<_>>(), vec!["web-orchestrator"]);
        let watch = crate::schedules::load_in(&dir).unwrap().schedules.into_iter().find(|s| s.name == "Watch over Web").unwrap();
        assert_eq!((watch.run.to, watch.run.bot), (To::Bot, made[0].id.clone()));
    }

    /// An orchestrator from before they woke a bot becomes one that does: its bot has the session
    /// it kept going, its earlier ones, its notes, its model and what it may do; its schedule wakes
    /// the bot and keeps its own runs; and once done, or done partway, it's done once.
    #[test]
    fn an_orchestrator_from_before_bots_is_adopted_by_a_bot_once() {
        let dir = crate::fixtures::scratch("orchestrate-adopt");
        let cfg = Config::default();
        let scope = Orchestrates { project: Some("Web".into()), send: true, start: false };
        let old = Schedule {
            id: "s-web1".into(),
            name: name(&scope),
            when: When::Event { event: Event::Changes, repo: String::new(), label: String::new(), mine: false },
            run: Run { to: To::Thread, model: Some("opus".into()), prompt: "Look over Web's sessions; say nothing of drafts.".into(), fresh_after: FRESH_AFTER.into(), ..Run::default() },
            quiet: true,
            notes: true,
            orchestrates: Some(scope.clone()),
            ..Schedule::default()
        };
        crate::schedules::change_in(&dir, |f| {
            f.schedules.push(old.clone());
            Ok(())
        })
        .unwrap();
        let past = crate::schedules::PastSession { key: "claude:claude:t0".into(), n: 1, ..Default::default() };
        let ran = RunRecord { at: 10, outcome: Outcome::Sent, ..RunRecord::default() };
        crate::schedules::change_runs_in(&dir, |r| {
            // A look that waited for its session's turn to end, with what it found.
            let waited = Queued { at: 9, why: vec!["a session waits on you".into()], files: vec!["[schedule-s-web1.md](files/ab/schedule-s-web1.md)".into()], ..Queued::default() };
            r.of.insert("s-web1".into(), Track { thread: Some("claude:claude:t1".into()), thread_since: Some(5), n: 2, was: vec![past.clone()], runs: vec![ran.clone()], queued: Some(waited), ..Track::default() });
        })
        .unwrap();
        std::fs::create_dir_all(dir.join("schedules/s-web1")).unwrap();
        std::fs::write(dir.join("schedules/s-web1/notes.md"), "What I know.").unwrap();
        // A bot of yours has the name its bot would have.
        crate::bots::save_in(&dir, crate::bots::Bot { name: "Web orchestrator".into(), prompt: "Mine.".into(), ..Default::default() }, None, &cfg, 1).unwrap();

        assert_eq!(adopt_in(&dir, &cfg, 100).unwrap(), 1);
        let b = crate::bots::load_in(&dir).unwrap().bots.into_iter().find(|b| b.id == "b-web1").expect("its bot");
        assert_eq!((b.name.as_str(), b.model.as_deref(), b.may.send, b.may.start), ("Web orchestrator 2", Some("opus"), true, false));
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        let kept = &runs.of["b-web1"];
        assert_eq!((kept.thread.as_deref(), kept.thread_since, kept.n, kept.was.len()), (Some("claude:claude:t1"), Some(5), 2, 1));
        assert!(runs.of["s-web1"].thread.is_none() && runs.of["s-web1"].queued.is_none() && runs.of["s-web1"].runs == vec![ran], "what it ran stays its own");
        // What waited goes to the bot once, as what it would have been told: your prompt, why,
        // where what it found is, and its notes, now the bot's.
        let q = kept.queued.as_ref().expect("the look that waited");
        assert_eq!(q.messages.len(), 1);
        let told = &q.messages[0];
        assert!(told.starts_with("Look over Web's sessions; say nothing of drafts."), "{told}");
        assert!(told.contains("a session waits on you") && told.contains("files/ab/schedule-s-web1.md") && told.contains(&dir.join("bots/b-web1/notes.md").display().to_string()), "{told}");
        assert!(q.codealong);
        assert_eq!(std::fs::read_to_string(dir.join("bots/b-web1/notes.md")).unwrap(), "What I know.");
        let file = load_in(&dir).unwrap();
        let s = file.schedules.iter().find(|s| s.id == "s-web1").unwrap();
        assert_eq!((s.run.to, s.run.bot.as_str(), s.notes, s.orchestrates.clone()), (To::Bot, "b-web1", true, Some(scope.clone())));
        assert_eq!(s.run.prompt, "Look over Web's sessions; say nothing of drafts.", "what you had it told stays");
        assert_eq!(sessions(&file, &runs)["claude:claude:t1"].schedule, "s-web1", "its session is still known as the orchestrator's");
        // Done: nothing more to do.
        assert_eq!(adopt_in(&dir, &cfg, 200).unwrap(), 0);
        // Taken over partway, its schedule not woken yet: it goes on with the bot it made.
        crate::schedules::change_in(&dir, |f| {
            f.schedules[0].run.to = To::Thread;
            Ok(())
        })
        .unwrap();
        assert_eq!(adopt_in(&dir, &cfg, 300).unwrap(), 1);
        assert_eq!(crate::bots::load_in(&dir).unwrap().bots.len(), 2);
        let runs = crate::schedules::load_runs_in(&dir).unwrap();
        assert_eq!((runs.of["b-web1"].thread.as_deref(), runs.of["b-web1"].was.len(), runs.of["b-web1"].queued.as_ref().map(|q| q.messages.len())), (Some("claude:claude:t1"), 1, Some(1)), "nothing twice");
        assert_eq!(load_in(&dir).unwrap().schedules[0].run.to, To::Bot);
        // One told what a new one is told is told what one is told now.
        crate::schedules::change_in(&dir, |f| {
            (f.schedules[0].run.to, f.schedules[0].run.prompt) = (To::Thread, prompt(&scope));
            Ok(())
        })
        .unwrap();
        adopt_in(&dir, &cfg, 400).unwrap();
        assert_eq!(load_in(&dir).unwrap().schedules[0].run.prompt, prompt(&scope));
    }

    #[test]
    fn finds_stale_idle_and_stopped_sessions_past_threshold_once_per_idle_stretch() {
        let file = File { schedules: vec![orch("web", Some("Web"))], ..File::default() };
        let s = &file.schedules[0];
        let fresh = session("fresh", Status::Idle, NOW - IDLE_AFTER_MS + 60_000);
        let stale_idle = Session {
            finished: Some(crate::model::Finished { sure: false, why: vec!["its reply reads as done".into()] }),
            excerpt: Some("Build folder moved.".into()),
            ..session("stale", Status::Idle, NOW - IDLE_AFTER_MS)
        };
        let stale_stopped = session("stopped", Status::Stopped, NOW - 2 * IDLE_AFTER_MS);
        let bot = Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), current: true, ..Default::default() }), ..session("bot", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let snoozed = Session { snoozed_until: Some(NOW + 60_000), ..session("snoozed", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let helper = Session { helper: Some(crate::model::Helper { parent: Some("claude:claude:stale".into()), report: true, ..Default::default() }), ..session("helper", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let waiting_helpers = Session { waiting_helpers: Some(crate::model::WaitingHelpers { working: 1, waiting: 0, since: NOW - 60_000 }), ..session("coord", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let background = Session { background: Some("npm run dev".into()), ..session("bg", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let zero = Session { last_activity: 0, status_since: None, ..session("zero", Status::Idle, 0) };
        // A session whose status_since moved forward recently (e.g. woke from snooze) waits 12h from then.
        let woke = Session { last_activity: NOW - 2 * IDLE_AFTER_MS, status_since: Some(NOW - 60_000), ..session("woke", Status::Idle, NOW - 2 * IDLE_AFTER_MS) };
        let board = Board {
            lanes: vec![Lane { origin: crate::model::Origin::Main, ..lane("Web", "/w", vec![fresh, stale_idle, stale_stopped, bot, snoozed, helper, waiting_helpers, background, zero, woke]) }],
            ..Board::default()
        };
        let told = found(&board, &file, s, &[], NOW, &[]);
        assert_eq!(ids(told.clone()), vec![format!("idle:claude:claude:stale:{}", NOW - IDLE_AFTER_MS), format!("idle:claude:claude:stopped:{}", NOW - 2 * IDLE_AFTER_MS)]);
        assert!(told[0].title.contains("has been idle for 12 hours"), "{}", told[0].title);
        assert_eq!(told[0].text, "Looks finished: its reply reads as done · Build folder moved.");
        // Idle findings wait out the 15-minute gap between looks.
        assert!(resting(&[RunRecord { at: NOW - 60_000, outcome: Outcome::Sent, ..RunRecord::default() }], &told, NOW));
    }
}
