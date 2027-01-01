//! Mark as done and Archive: a session ends as far as Codealong can end it without ending more
//! than it (`idle::ending`), is marked seen and archived, and what was made for it (its worktree,
//! its helpers) goes as `finish` says. The two differ only in when the worktree made for it goes
//! (`Leave`): Mark as done keeps it a while, so the session is Done and can come back whole;
//! Archive removes it now, so the session is Archived at once (board/done.rs). The endings they
//! share with an agent's own `session done me` (`end_after_turn`) and with a session on another
//! device that won't end it (`done_anyway`).

use super::*;

/// How a session leaves your lists (`finish`): what becomes of what was made for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Leave {
    /// Mark as done: the worktree made for it stays `[sessions] keep_done_worktrees` days, to go
    /// later where nothing in it would be lost (worktree_sweep.rs), and the session is Done until
    /// it has (`ArchivedSession::done`), then Archived.
    Done,
    /// Archive: the worktree made for it goes now, where nothing in it would be lost, as Clean up
    /// worktree… does, and the session is Archived at once.
    Archive,
    /// Delete: as Archive, and then its conversation goes too, where its harness keeps it
    /// (`Adapter::delete`), so nothing of it is left to list or resume. Only from a window here,
    /// once you've said so (actions.rs `DELETE`).
    Delete,
}

impl Leave {
    /// What a window or another device asked for (`params::Done::clean_up`).
    fn asked(p: &params::Done) -> Leave {
        if p.clean_up { Leave::Archive } else { Leave::Done }
    }

    /// Whether the worktree made for it stays a while rather than going now: with
    /// `[sessions] keep_done_worktrees = 0` Mark as done removes it at once, as Archive does.
    fn keeps(self, cfg: &config::Config) -> bool {
        self == Leave::Done && cfg.sessions.keep_done_worktrees > 0
    }

    /// Notes sessions it has just archived as done, where it keeps what was made for them: the
    /// time of the board that shows it. `by_starter` when the session that started them asked
    /// (`done_for_agent`), whose next message brings them back.
    fn archived(self, engine: &Handle, keys: Vec<String>, by_starter: bool) -> Option<i64> {
        match self {
            Leave::Done => engine.mark_done(keys, by_starter),
            Leave::Archive | Leave::Delete => None,
        }
    }

    /// How dismissed.rs notes it.
    fn what(self) -> crate::dismissed::What {
        match self {
            Leave::Done => crate::dismissed::What::Done,
            Leave::Archive | Leave::Delete => crate::dismissed::What::Archive,
        }
    }

    /// Delete hangs a session up rather than have its harness exit it, which might ask about its
    /// worktree and leave it waiting: Codealong removes the worktree itself, as for a job.
    fn hangs_up(self) -> bool {
        self == Leave::Delete
    }

    /// Why Delete deletes nothing of `s`, which it tried to end: it's running still. Not where
    /// there was nothing to end (`idle`): a session Codealong runs whose agent holds on to it while
    /// it's idle (Codex's), which its harness's delete lets go of itself, refusing one at work.
    fn still_running(self, s: &crate::model::Session, ended: Option<&str>, note: Option<&str>, idle: bool) -> Option<String> {
        (self == Leave::Delete && s.live && ended.is_none() && !idle).then(|| [Some(format!("“{}” is still running, so nothing of it is deleted.", s.title)), note.map(str::to_string)].into_iter().flatten().collect::<Vec<_>>().join(" "))
    }

    /// Delete's last step, once the session has ended and been archived: its conversation goes
    /// where its harness keeps it, the harness's reader reads its archive again so it's gone from
    /// the lists at once, and Codealong's record of where it came from goes too, or a copy moved
    /// from another account would be made up again from that one's (claude/reader.rs
    /// `closed_copies`). One that stays is said as archived, not deleted.
    fn delete_conversation(self, engine: &Handle, account: &config::AccountCfg, s: &crate::model::Session) -> Deleted {
        if self != Leave::Delete {
            return Deleted { said_as: self, ..Deleted::default() };
        }
        match delete_session_record(engine, account, s) {
            Ok(said) => Deleted { said_as: self, words: Some(said), stayed: false },
            Err(why) => Deleted { said_as: Leave::Archive, words: Some(format!("Its conversation isn't deleted: {why}")), stayed: true },
        }
    }
}

/// Deletes `s`'s conversation where its harness keeps it, asks its reader to refresh its archive,
/// and forgets its origin record so a moved copy isn't re-attributed to it. Shared by deleting a
/// session (`Leave::delete_conversation`) and deleting its helpers (`delete_helpers_of`).
fn delete_session_record(engine: &Handle, account: &config::AccountCfg, s: &crate::model::Session) -> Result<String, String> {
    let said = harness::adapter(s.harness).delete(&harness::Ctx::of(account), s).map_err(words)?;
    engine.deleted(s.harness);
    if let Err(e) = crate::origins::forget(&s.key) {
        eprintln!("Deleted {}, but couldn't forget where it came from: {e:#}", s.key);
    }
    Ok(said)
}

/// Delete, from its menu in a window here once you've said so: it ends as Archive ends it, the
/// worktree made for it removed where nothing in it would be lost, its chosen helpers deleted with
/// it (`delete_helpers_of`), and then its conversation is deleted where its harness keeps it
/// (`Leave::Delete`). Work under way is stopped, as you were told. Says what happened, as `done`
/// does.
pub(super) fn delete(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Delete = c.read()?;
    finish(engine, c, c.session()?, Leave::Delete, p.stop, Helpers::Delete(DeleteChosen { delete: &p.delete_helpers, keep: &p.keep_helpers }), None)
}

/// Done with it, from its menu, its key or the strip: it ends as far as Codealong can end it
/// without ending more than it (`idle::ending`), and is marked seen and archived, so it leaves
/// every list but Done & Archived. The worktree made for it stays a few days, to go later where
/// nothing in it would be lost (worktree_sweep.rs), or with `clean_up` (Archive), or `[sessions]
/// keep_done_worktrees = 0`, goes now (`Leave`): one its harness made it exits from by its
/// harness's own exit, which cleans that up. Work under way holds it unless `stop` ends that too: then nothing is
/// done, and the answer's `done` is false, with what's under way. Its helpers go with it, but
/// for those whose work isn't over that you didn't choose to end (`finish_helpers`). Says what
/// happened, with the time of the board that shows it, as `archive` does. From the command it
/// goes by what an agent may mark done (`done_for_agent`).
pub(super) fn done(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::Done = c.read()?;
    let key = c.session()?;
    if let From::Command(by) = c.from {
        return done_for_agent(engine, c, by.as_deref(), key, !p.keep_unread);
    }
    finish(engine, c, key, Leave::asked(&p), p.stop, Helpers::Sort(Chosen { end: &p.end_helpers, keep: &p.keep_helpers }), None)
}

/// Arms or disarms marking a session done once its current turn finishes without follow-up work
/// (`api::SESSION_DONE_AFTER`, agentdone.rs). Refuses archived, bot, orchestrator, or idle
/// sessions when arming; disarming always succeeds cleanly.
pub(super) fn done_after(engine: &Handle, c: &Call) -> Result<Value, String> {
    let p: params::DoneAfter = c.read()?;
    let key = c.session()?;
    if !p.armed {
        engine.set_done_after(key, None);
        return Ok(Value::String("Won’t mark done automatically.".into()));
    }
    let board = engine.board();
    let (_, s) = board.session(key).ok_or_else(|| "Codealong doesn’t list that session.".to_string())?;
    if s.archived {
        return Err("That session is already archived.".into());
    }
    if s.bot.as_ref().is_some_and(|b| b.current) || s.orchestrator.is_some() {
        return Err("Bots and orchestrators stay open across turns.".into());
    }
    let busy = crate::automate::in_turn(s)
        || s.waits_at_a_prompt()
        || s.background.is_some()
        || s.running.is_some()
        || !s.agents.is_empty()
        || s.waiting_helpers.is_some()
        || !s.queued.is_empty()
        || s.queued_at.is_some();
    if !busy {
        return Err("It isn’t working right now — use Mark as done to finish it now.".into());
    }
    engine.set_done_after(
        key,
        Some(crate::state::DoneAfterEntry {
            at: crate::util::now_ms(),
            archive: true,
            by_user: true,
            prompt_at: s.last_prompt_at,
            ..Default::default()
        }),
    );
    Ok(Value::String("Marks done once this turn finishes without follow-up.".into()))
}

/// Mark as done from the command (agentdone.rs): its own session is ended once its turn ends and
/// marked seen and Done unless follow-up work is detected (`archive: true`, the default), or
/// closed with its last reply left in Your turn when `--keep-unread` (`archive: false`) is given;
/// a session it started is marked done now, as from a window but never ending work under way,
/// and saying which session did it. One put away already stays as it was left: done again, what
/// you marked done or archived would be its agent's, to bring back with a message.
pub(super) fn done_for_agent(engine: &Handle, c: &Call, by: Option<&str>, key: &str, archive: bool) -> Result<Value, String> {
    use crate::agentdone::{may, Whose};
    let (board, archived_idx) = engine.snapshot();
    let (_, s) = board.session(key).or_else(|| archived_idx.get(key)).ok_or("That session isn't on the board any more.")?;
    match may(&board, by, s)? {
        // Not `done`, which the main window would tell of with an Undo that takes it back out.
        Whose::Started if s.archived => to_value(api::Done { done: false, message: format!("“{}” is done with already, so it's left as it is.", s.title), noted: false }),
        Whose::Own => {
            engine.set_done_after(
                key,
                Some(crate::state::DoneAfterEntry {
                    at: crate::util::now_ms(),
                    archive,
                    by_user: false,
                    prompt_at: s.last_prompt_at,
                    ..Default::default()
                }),
            );
            let schedule_note = archive.then(|| crate::schedules::targeting_note(&board.schedules, key, &crate::schedules::rule::Local)).flatten();
            let mut message = if archive {
                "This session will be marked done once this turn finishes cleanly (closed, marked seen, and moved to Done). If there is follow-up work, an error, or something doesn't close cleanly, it stays in Your turn for its user to see.".to_string()
            } else {
                "This session ends once this turn does: its terminal closes, and its last reply stays in Your turn for its user to read and mark done.".to_string()
            };
            if let Some(note) = &schedule_note {
                message = format!("{message} {note}");
            }
            to_value(api::Done { done: false, message, noted: schedule_note.is_some() })
        }
        Whose::Started => {
            let mine = by.and_then(|k| board.session(k).or_else(|| archived_idx.get(k))).map(|(_, me)| me.title.clone()).unwrap_or_else(|| "A session".into());
            finish(engine, c, key, Leave::Done, false, Helpers::Sort(Chosen::default()), Some(&mine))
        }
    }
}

/// Ends `key` as far as `idle::ending` says, marks it seen and archives it (`done`), the worktree
/// made for it kept or removed as `leave` says, and handles its helpers as `helpers` says
/// (`Helpers::Sort` runs `finish_helpers`, `Helpers::Delete` runs `delete_helpers_of`, while
/// `Helpers::Leave` keeps them untouched for a bot handoff). `by` names the session that asked
/// for it from the command, which the message says.
pub(super) fn finish(engine: &Handle, c: &Call, key: &str, leave: Leave, stop: bool, helpers: Helpers, by: Option<&str>) -> Result<Value, String> {
    let cfg = cfg()?;
    finish_with_cfg(engine, &cfg, c, key, leave, stop, helpers, by)
}

pub(super) fn finish_with_cfg(engine: &Handle, cfg: &config::Config, c: &Call, key: &str, leave: Leave, stop: bool, helpers: Helpers, by: Option<&str>) -> Result<Value, String> {
    let (board, archived_idx) = engine.snapshot();
    let (s, account) = crate::archived::find_with(&board, &archived_idx, cfg, key).map_err(words)?;
    // The worktree made for it stays a few days (worktree_sweep.rs), unless it's archived or
    // config.toml says to remove it as it's done.
    let leaves = leave.keeps(cfg);
    // Where helpers you chose to keep (or a bot handoff) may work in its worktree, though one
    // finished its turn as you chose, it's left to them.
    let ends = match crate::idle::ending_in(&board, &archived_idx, s, stop) {
        Ok(ends) => hang_up_instead(ends, leaves || helpers.keeps_any() || leave.hangs_up()),
        Err(busy) => return to_value(api::Done { done: false, message: busy, noted: false }),
    };
    let (exits, stops_turn) = (matches!(ends, crate::idle::Ending::Exit(_)), matches!(ends, crate::idle::Ending::Turn));
    // A session Codealong runs, idle, whose agent can't close one session alone: nothing to end.
    let idle = matches!(ends, crate::idle::Ending::Nothing(None)) && s.runs() == crate::model::Runs::Hosted;
    let who = stops::who(&board, c.from);
    // A move it waited to make goes before its turn is stopped, or the board that shows it ended
    // would move it as it's archived (placemove.rs).
    let Some(_moving) = crate::placemove::claim(key) else {
        return to_value(api::Done { done: false, message: format!("“{}” is moving to another place: try again once it has.", s.title), noted: false });
    };
    if s.moving_to.is_some() {
        engine.move_when_free(key, None);
    }
    // How it stands now, before anything of it is ended (dismissed.rs): noted once it's archived.
    // Not a bot's session another has taken over from: its bot goes on with what it left open.
    let leaving = if helpers.hands_over() { None } else { crate::dismissed::leaving(&board, s, leave.what(), c.from) };
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, &who, Some(leave), leaving.clone());
    if let Some(why) = leave.still_running(s, ended.as_deref(), note.as_deref(), idle) {
        return to_value(api::Done { done: false, message: why, noted: true });
    }
    let left_worktree = left_after(left_worktree, leaves || leave.hangs_up(), ended.is_some());
    // Its harness asks first, something Codealong couldn't answer: it stays where you'll see the
    // question, and is archived once it has exited (`end`, `idle::finish_when_ended`). Archived
    // now, a terminal of Codealong's own would close with it (`Handle::archive`), hanging the
    // question up, or the session, where it was called off as Codealong waited. Its helpers'
    // work is done either way.
    if exits && crate::idle::exit_noted(key) {
        engine.set_done_after(key, None);
        let helped = helpers.apply(engine, cfg, key, leave, &who);
        let message = [note, helped.said].into_iter().flatten().collect::<Vec<_>>().join(" ");
        return to_value(api::Done { done: false, message, noted: true });
    }
    if stops_turn && ended.is_none() {
        return Err(note.unwrap_or_else(|| "Its turn didn't stop.".into()));
    }
    let title = s.title.clone();
    let schedule_note = (leave != Leave::Delete && !helpers.hands_over()).then(|| crate::schedules::targeting_note(&board.schedules, key, &crate::schedules::rule::Local)).flatten();
    engine.mark_seen(vec![key.to_string()]);
    let archived = engine.archive(key, true).map_err(words)?;
    let marked = leave.archived(engine, vec![key.to_string()], by.is_some());
    // Left with work undone, it says how it stood, which a list it has left can't.
    let hint = leaving.as_ref().and_then(|l| {
        l.note();
        l.hint()
    });
    // For Delete, helpers go before the parent's conversation and worktree: parent origins stay
    // intact while walking helpers, child conversations go before the parent's, and helpers in
    // the parent's worktree leave it before cleanup checks occupancy.
    let (deleted, worktree, helped) = if leave == Leave::Delete {
        let helped = helpers.apply(engine, cfg, key, leave, &who);
        let deleted = leave.delete_conversation(engine, &account, s);
        let worktree = worktree_after(engine, cfg, s, left_worktree, leaves);
        (deleted, worktree, helped)
    } else {
        let deleted = leave.delete_conversation(engine, &account, s);
        let worktree = worktree_after(engine, cfg, s, left_worktree, leaves);
        let helped = helpers.apply(engine, cfg, key, leave, &who);
        (deleted, worktree, helped)
    };
    let mut message = finished_words(deleted.said_as, &title, ended.as_deref(), by);
    if let Some(note) = &note {
        message = format!("{message} {note}");
    }
    // Archived in Codealong only, it's still in its harness's own list, which says why.
    if let Some(kept) = &archived.kept {
        message = format!("{message} {kept}");
    }
    if let Some((words, _)) = &worktree {
        message = format!("{message} {words}");
    }
    let at = helped.at.or(marked).or(archived.at);
    if let Some(words) = &helped.said {
        message = format!("{message} {words}");
    }
    if let Some(hint) = hint {
        message = format!("{message} {hint}.");
    }
    if let Some(words) = &deleted.words {
        message = format!("{message} {words}");
    }
    if let Some(words) = &schedule_note {
        message = format!("{message} {words}");
    }
    // Helpers made yours are worth saying where the session leaving its list says the rest: a
    // window that couldn't ask what becomes of them says it.
    let noted = note.is_some() || hint.is_some() || archived.kept.is_some() || worktree.is_some_and(|(_, noted)| noted) || helped.noted || deleted.stayed || schedule_note.is_some();
    let mut answer = to_value(api::Done { done: true, message, noted })?;
    answer["at"] = shown_at(c, at);
    Ok(answer)
}

/// What came of Delete's last step (`Leave::delete_conversation`): what to say the session was
/// (Archived where its conversation stayed), what to add, and whether that's worth saying.
pub(super) struct Deleted {
    said_as: Leave,
    words: Option<String>,
    stayed: bool,
}

impl Default for Deleted {
    fn default() -> Deleted {
        Deleted { said_as: Leave::Done, words: None, stayed: false }
    }
}

/// What `finish` says it did with `title`: `ended` says what ended it, and `by` the session that
/// marked it done from the command.
pub(super) fn finished_words(leave: Leave, title: &str, ended: Option<&str>, by: Option<&str>) -> String {
    match (leave, ended) {
        (Leave::Done, ended) => {
            let what = ended.map_or_else(|| "it's archived.".to_string(), |what| format!("{what} and it's archived."));
            match by {
                Some(by) => format!("“{by}” marked “{title}” done: {what}"),
                None => format!("Done with “{title}”: {what}"),
            }
        }
        (Leave::Archive, Some(what)) => format!("Archived “{title}”: {what}."),
        (Leave::Archive, None) => format!("Archived “{title}”."),
        (Leave::Delete, Some(what)) => format!("Deleted “{title}”: {what}."),
        (Leave::Delete, None) => format!("Deleted “{title}”."),
    }
}

/// What became of a session's helpers as it was marked done (`finish_helpers`).
#[derive(Default)]
pub(super) struct Helped {
    /// What to say of them.
    said: Option<String>,
    /// The time of the board that shows the last one archived or made yours.
    at: Option<i64>,
    /// Some were made yours, or are still listed in their harness: worth saying wherever the
    /// session marked done is.
    noted: bool,
}

/// How `finish` treats a session's helpers when retiring or marking it done.
#[derive(Clone, Copy)]
pub(super) enum Helpers<'a> {
    /// Sort helpers as Mark as done does: end finished ones, make unfinished ones yours (with
    /// `end`/`keep` overrides from the UI).
    Sort(Chosen<'a>),
    /// Delete the helpers you chose in the Delete dialog (`delete_helpers_of`), archiving or
    /// making yours the rest.
    Delete(DeleteChosen<'a>),
    /// Leave helpers untouched: a bot's session is handing over to a successor, so its helpers
    /// stay attached to the bot and re-parent onto the new session (`schedules::successor`).
    Leave,
}

impl Helpers<'_> {
    /// Whether the session goes because its bot went on in another, not because anyone was done
    /// with it.
    fn hands_over(self) -> bool {
        matches!(self, Self::Leave)
    }

    fn keeps_any(self) -> bool {
        match self {
            Self::Sort(c) => !c.keep.is_empty(),
            Self::Delete(c) => !c.keep.is_empty(),
            Self::Leave => true,
        }
    }

    fn apply(self, engine: &Handle, cfg: &config::Config, key: &str, leave: Leave, who: &str) -> Helped {
        match self {
            Self::Sort(chosen) => finish_helpers(engine, cfg, key, leave, chosen, who),
            Self::Delete(chosen) => delete_helpers_of(engine, cfg, key, chosen, who),
            Self::Leave => Helped::default(),
        }
    }
}

/// What you chose for a session's helpers as it's deleted, by their keys
/// (`params::Delete::delete_helpers`, `keep_helpers`).
#[derive(Clone, Copy, Default)]
pub(super) struct DeleteChosen<'a> {
    pub(super) delete: &'a [String],
    pub(super) keep: &'a [String],
}

/// What Delete does to a helper `h` of the session being deleted (`plan_delete_helper`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DeleteHelper {
    /// Stop/end (if live), archive (if not already), delete its conversation, remove its worktree.
    Delete,
    /// Make it a session of your own (`make_own`), leaving its own helpers attached to it.
    MakeOwn,
    /// End and archive it (keeping its conversation), remove its worktree as Archive does.
    Archive,
    /// Already archived and not chosen to delete: leave untouched.
    LeaveArchived,
}

/// Decides what Delete does to helper `h`: helpers explicitly in `keep` stay yours (or archived
/// if already archived); helpers explicitly in `delete` (what the dialog showed and you left
/// checked) are deleted for good; any helper not named by the dialog takes the safe default
/// (unfinished becomes yours, finished is archived, archived stays archived) so nothing unseen is
/// wiped without your say-so.
pub(super) fn plan_delete_helper(h: &crate::model::Session, chosen: DeleteChosen) -> DeleteHelper {
    if chosen.keep.contains(&h.key) {
        return if h.archived { DeleteHelper::LeaveArchived } else { DeleteHelper::MakeOwn };
    }
    if chosen.delete.contains(&h.key) {
        return DeleteHelper::Delete;
    }
    if h.archived {
        DeleteHelper::LeaveArchived
    } else if h.unfinished() {
        DeleteHelper::MakeOwn
    } else {
        DeleteHelper::Archive
    }
}

/// What you chose for a session's helpers as it's marked done, by their keys
/// (`params::Done::end_helpers`, `keep_helpers`).
#[derive(Clone, Copy, Default)]
pub(super) struct Chosen<'a> {
    pub(super) end: &'a [String],
    pub(super) keep: &'a [String],
}

/// Whether the helper `h` ends with its session as that's marked done (`finish_helpers`), else
/// it's made yours: one you chose to keep is, one you chose to end isn't, and of the rest, one
/// whose work isn't over (`Session::unfinished`: at work, or waiting on you) is, rather than be
/// cut off or left working for a session that's gone.
pub(super) fn ends_with_it(h: &crate::model::Session, chosen: Chosen) -> bool {
    !chosen.keep.contains(&h.key) && (chosen.end.contains(&h.key) || !h.unfinished())
}

/// Marks done the helpers of `key`, a session just marked done: the work they did was for it.
/// One that ends with it (`ends_with_it`) ends as Mark as done ends a session, its work stopped,
/// and is archived; then its own helpers are sorted so too, as they worked for it. The rest are
/// made sessions of your own (`Handle::make_own`), in your lists, their turns waiting on you, and
/// so is one you chose to end whose work couldn't be stopped (an app's thread, a job that didn't
/// stop), saying why. The windows ask first, naming what you chose (menus.ts `doneHelpers`).
/// Each is read from the board as it is when its turn comes: ending the one before can take a
/// while, and one may go back to work meanwhile. `who` marked `key` done, or archived it, and its
/// helpers' worktrees go as `leave` says for its own.
pub(super) fn finish_helpers(engine: &Handle, cfg: &config::Config, key: &str, leave: Leave, chosen: Chosen, who: &str) -> Helped {
    let (mut done, mut left, mut at) = (0, 0, None);
    // Kept as yours, and why for those you chose to end that couldn't be.
    let (mut kept, mut why_kept) = (Vec::new(), Vec::new());
    // What's said of those archived in Codealong only, which their harness still lists, and of
    // worktrees of theirs that stayed or didn't all go.
    let (mut still_listed, mut worktrees_kept) = (Vec::new(), Vec::new());
    let mut parents = vec![key.to_string()];
    while let Some(parent) = parents.pop() {
        let helpers: Vec<String> = crate::board::helpers_of(&engine.board().lanes, &parent).iter().map(|h| h.key.clone()).collect();
        for helper in helpers {
            // Still its helper: not archived meanwhile, nor made yours.
            let (board, archived_idx) = engine.snapshot();
            let Some((_, h)) = board.session(&helper).filter(|(_, h)| !h.archived && h.helper.as_ref().and_then(|x| x.parent.as_deref()) == Some(parent.as_str())) else { continue };
            if !ends_with_it(h, chosen) {
                kept.push(helper);
                continue;
            }
            let Some(account) = harness::account_of(cfg, h) else { continue };
            let unfinished = h.unfinished();
            // Its worktree stays a while as its session's does: one it shares with its session
            // most of all, which would go at once with it otherwise.
            let leaves = leave.keeps(cfg);
            match crate::idle::ending_in(&board, &archived_idx, h, unfinished) {
                Ok(ends) => {
                    let ends = hang_up_instead(ends, leaves);
                    let exits = matches!(ends, crate::idle::Ending::Exit(_));
                    let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, Some(leave), None);
                    let left_worktree = left_after(left_worktree, leaves, ended.is_some());
                    // What didn't go for one whose work was over is left unsaid: it's archived
                    // either way, and its own panel says how it stands. Work that goes on isn't:
                    // an app's thread or a job that didn't stop, and a command you ran for it in
                    // a terminal app of yours, which nothing here closes (one in Codealong's own
                    // closes as it's archived).
                    let goes_on = h.running.as_ref().filter(|r| r.yours && r.terminal != crate::terminal::OWN).map(|r| format!("`{}` goes on in {}", r.command, r.terminal));
                    if let Some(why) = goes_on.or(note.filter(|_| ended.is_none())).filter(|_| unfinished) {
                        why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
                        kept.push(helper);
                        continue;
                    }
                    // Its harness asks first: it's archived once that's answered, as a session is.
                    if exits && crate::idle::exit_noted(&h.key) {
                        left += 1;
                        continue;
                    }
                    // Archived first: one its harness won't archive is said, and made yours
                    // rather than left under a session that's gone.
                    match engine.archive(&helper, true) {
                        Ok(shown) => {
                            engine.mark_seen(vec![helper.clone()]);
                            done += 1;
                            at = leave.archived(engine, vec![helper.clone()], false).or(shown.at).or(at);
                            if let Some(kept) = shown.kept {
                                still_listed.push(format!("“{}” is archived in Codealong only. {kept}", h.title));
                            }
                            parents.push(helper.clone());
                            // Its worktree goes once it's archived, or is noted to go later, as a
                            // session's is; one that stays, or didn't all go, is said, as it is for
                            // the session.
                            if let Some((words, true)) = worktree_after(engine, cfg, h, left_worktree, leaves) {
                                worktrees_kept.push(format!("“{}”: {words}", h.title));
                            }
                        }
                        Err(e) => {
                            why_kept.push(format!("“{}” couldn't be archived ({}), so it's a session of your own now.", h.title, words(e).trim_end_matches('.')));
                            kept.push(helper.clone());
                        }
                    }
                }
                Err(_) => left += 1,
            }
        }
    }
    let made_own = kept.len();
    if made_own > 0 {
        at = engine.make_own(kept).or(at);
    }
    let noted = made_own > 0 || !still_listed.is_empty() || !worktrees_kept.is_empty();
    let said = [helpers_done_words(done, made_own - why_kept.len(), left)].into_iter().flatten().chain(why_kept).chain(still_listed).chain(worktrees_kept).collect::<Vec<_>>().join(" ");
    Helped { said: (!said.is_empty()).then_some(said), at, noted }
}

/// One helper ended and archived (or already archived) waiting for its conversation and worktree
/// to be deleted once its own descendants have been deleted (`delete_helpers_of`).
struct PendingHelperDelete {
    account: config::AccountCfg,
    session: crate::model::Session,
    left_worktree: bool,
    was_archived: bool,
    kept_in_harness: Option<String>,
}

#[derive(Default)]
struct DeleteHelpersState {
    deleted: usize,
    archived: usize,
    left: usize,
    at: Option<i64>,
    kept: Vec<String>,
    why_kept: Vec<String>,
    not_deleted: Vec<String>,
    still_listed: Vec<String>,
    worktrees_kept: Vec<String>,
    to_delete: Vec<PendingHelperDelete>,
}

/// Direct local helpers of `parent`, active (`board.lanes`) and archived (`archived_idx`),
/// skipping visitors and duplicates.
fn direct_helpers_all(board: &crate::model::Board, archived: &crate::archived::ArchivedIndex, parent: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    let mut push = |s: &crate::model::Session| {
        if s.visitor.is_none() && s.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(parent) && seen.insert(s.key.clone()) {
            out.push(s.key.clone());
        }
    };
    for lane in &board.lanes {
        for s in &lane.sessions {
            push(s);
        }
    }
    for (_, s) in archived.iter() {
        push(s);
    }
    out
}

/// Looks up helper `key` in `board` or `archived` while it is still parented to `parent`.
fn find_helper<'a>(board: &'a crate::model::Board, archived: &'a crate::archived::ArchivedIndex, key: &str, parent: &str) -> Option<&'a crate::model::Session> {
    board
        .session(key)
        .or_else(|| archived.get(key))
        .map(|(_, s)| s)
        .filter(|s| s.visitor.is_none() && s.helper.as_ref().and_then(|h| h.parent.as_deref()) == Some(parent))
}

/// Ends and archives an unarchived helper that was not chosen to delete (`DeleteHelper::Archive`).
/// Returns true when traversal should descend into its own helpers.
fn archive_helper_only(
    engine: &Handle,
    cfg: &config::Config,
    board: &crate::model::Board,
    archived_idx: &crate::archived::ArchivedIndex,
    h: &crate::model::Session,
    who: &str,
    state: &mut DeleteHelpersState,
) -> bool {
    let Some(account) = harness::account_of(cfg, h) else { return false };
    let Ok(ends) = crate::idle::ending_in(board, archived_idx, h, false) else {
        state.left += 1;
        return false;
    };
    let exits = matches!(ends, crate::idle::Ending::Exit(_));
    let stops_turn = matches!(ends, crate::idle::Ending::Turn);
    let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, Some(Leave::Archive), None);
    let left_worktree = left_after(left_worktree, false, ended.is_some());
    if stops_turn && ended.is_none() {
        let why = note.unwrap_or_else(|| "Its turn didn't stop.".into());
        state.why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
        state.kept.push(h.key.clone());
        return false;
    }
    if exits && crate::idle::exit_noted(&h.key) {
        state.left += 1;
        return false;
    }
    match engine.archive(&h.key, true) {
        Ok(shown) => {
            engine.mark_seen(vec![h.key.clone()]);
            state.archived += 1;
            state.at = shown.at.or(state.at);
            if let Some(kept) = shown.kept {
                state.still_listed.push(format!("“{}” is archived in Codealong only. {kept}", h.title));
            }
            if let Some((words, true)) = own_worktree_after(engine, cfg, h, left_worktree) {
                state.worktrees_kept.push(format!("“{}”: {words}", h.title));
            }
            true
        }
        Err(e) => {
            state.why_kept.push(format!("“{}” couldn't be archived ({}), so it's a session of your own now.", h.title, words(e).trim_end_matches('.')));
            state.kept.push(h.key.clone());
            false
        }
    }
}

/// Ends and (when active) archives a helper chosen for deletion (`DeleteHelper::Delete`), queueing
/// it in `state.to_delete` so conversations are removed leaves-first. Returns true when traversal
/// should descend into its own helpers.
fn prepare_helper_delete(
    engine: &Handle,
    cfg: &config::Config,
    board: &crate::model::Board,
    archived_idx: &crate::archived::ArchivedIndex,
    h: &crate::model::Session,
    who: &str,
    state: &mut DeleteHelpersState,
) -> bool {
    let Some(account) = harness::account_of(cfg, h) else {
        state.not_deleted.push(format!("“{}” isn't deleted: its account isn't in config.toml.", h.title));
        if !h.archived {
            state.kept.push(h.key.clone());
        }
        return false;
    };
    if h.archived {
        let ends = match crate::idle::ending_in(board, archived_idx, h, true) {
            Ok(ends) => hang_up_instead(ends, true),
            Err(why) => {
                state.not_deleted.push(format!("“{}” isn't deleted: {why}", h.title));
                return false;
            }
        };
        let stops_turn = matches!(ends, crate::idle::Ending::Turn);
        let idle = matches!(ends, crate::idle::Ending::Nothing(None)) && h.runs() == crate::model::Runs::Hosted;
        let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, Some(Leave::Delete), None);
        if stops_turn && ended.is_none() {
            state.not_deleted.push(format!("“{}” isn't deleted: {}", h.title, note.unwrap_or_else(|| "Its turn didn't stop.".into())));
            return false;
        }
        if let Some(why) = Leave::Delete.still_running(h, ended.as_deref(), note.as_deref(), idle) {
            state.not_deleted.push(why);
            return false;
        }
        let left_worktree = left_after(left_worktree, true, ended.is_some())
            || (!h.live && h.own_worktree.as_deref().is_some_and(|w| crate::worktree::is_tracked(w) || h.done.is_some()));
        state.to_delete.push(PendingHelperDelete { account: account.into_owned(), session: h.clone(), left_worktree, was_archived: true, kept_in_harness: None });
        return true;
    }

    let unfinished = h.unfinished();
    let ends = match crate::idle::ending_in(board, archived_idx, h, true) {
        Ok(ends) => hang_up_instead(ends, true),
        Err(why) => {
            state.why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
            state.kept.push(h.key.clone());
            return false;
        }
    };
    let stops_turn = matches!(ends, crate::idle::Ending::Turn);
    let idle = matches!(ends, crate::idle::Ending::Nothing(None)) && h.runs() == crate::model::Runs::Hosted;
    let Ended { what: ended, note, left_worktree } = end(engine, h, &account, ends, who, Some(Leave::Delete), None);
    let goes_on = h.running.as_ref().filter(|r| r.yours && r.terminal != crate::terminal::OWN).map(|r| format!("`{}` goes on in {}", r.command, r.terminal));
    if let Some(why) = goes_on.filter(|_| unfinished) {
        state.why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
        state.kept.push(h.key.clone());
        return false;
    }
    if stops_turn && ended.is_none() {
        let why = note.unwrap_or_else(|| "Its turn didn't stop.".into());
        state.why_kept.push(format!("“{}” couldn't be ended ({}), so it's a session of your own now.", h.title, why.trim_end_matches('.')));
        state.kept.push(h.key.clone());
        return false;
    }
    if let Some(why) = Leave::Delete.still_running(h, ended.as_deref(), note.as_deref(), idle) {
        state.why_kept.push(format!("{why} It's a session of your own now."));
        state.kept.push(h.key.clone());
        return false;
    }
    match engine.archive(&h.key, true) {
        Ok(shown) => {
            engine.mark_seen(vec![h.key.clone()]);
            state.at = shown.at.or(state.at);
            state.to_delete.push(PendingHelperDelete {
                account: account.into_owned(),
                session: h.clone(),
                left_worktree: left_after(left_worktree, true, ended.is_some()),
                was_archived: false,
                kept_in_harness: shown.kept,
            });
            true
        }
        Err(e) => {
            state.why_kept.push(format!("“{}” couldn't be archived ({}), so it's a session of your own now.", h.title, words(e).trim_end_matches('.')));
            state.kept.push(h.key.clone());
            false
        }
    }
}

/// Deletes a session's helpers as you chose in the Delete dialog (`DeleteChosen`): active and
/// archived helpers in `delete` are ended, archived, and deleted from their harness (deepest
/// descendants first, before their parents), with their worktrees removed unless something would
/// be lost; helpers in `keep` (and any unseen unfinished helpers) become sessions of your own;
/// remaining finished helpers are archived without deleting their conversations.
pub(super) fn delete_helpers_of(engine: &Handle, cfg: &config::Config, key: &str, chosen: DeleteChosen, who: &str) -> Helped {
    let mut state = DeleteHelpersState::default();
    let mut seen = std::collections::HashSet::from([key.to_string()]);
    let mut parents = std::collections::VecDeque::from([key.to_string()]);
    while let Some(parent) = parents.pop_front() {
        let (board, archived_idx) = engine.snapshot();
        for helper in direct_helpers_all(&board, &archived_idx, &parent) {
            if !seen.insert(helper.clone()) {
                continue;
            }
            let (board, archived_idx) = engine.snapshot();
            let Some(h) = find_helper(&board, &archived_idx, &helper, &parent) else { continue };
            match plan_delete_helper(h, chosen) {
                DeleteHelper::MakeOwn => state.kept.push(helper),
                DeleteHelper::LeaveArchived => parents.push_back(helper),
                DeleteHelper::Archive => {
                    if archive_helper_only(engine, cfg, &board, &archived_idx, h, who, &mut state) {
                        parents.push_back(helper);
                    }
                }
                DeleteHelper::Delete => {
                    if prepare_helper_delete(engine, cfg, &board, &archived_idx, h, who, &mut state) {
                        parents.push_back(helper);
                    }
                }
            }
        }
    }
    // Delete conversations deepest-first so a child never outlives or blocks its parent.
    while let Some(item) = state.to_delete.pop() {
        match delete_session_record(engine, &item.account, &item.session) {
            Ok(_) => state.deleted += 1,
            Err(why) => {
                let verb = if item.was_archived { "isn't deleted" } else { "is archived, not deleted" };
                state.not_deleted.push(format!("“{}” {verb}: {why}", item.session.title));
                if let Some(kept) = item.kept_in_harness {
                    state.still_listed.push(format!("“{}” is archived in Codealong only. {kept}", item.session.title));
                }
            }
        }
        if let Some((words, true)) = own_worktree_after(engine, cfg, &item.session, item.left_worktree) {
            state.worktrees_kept.push(format!("“{}”: {words}", item.session.title));
        }
    }
    let made_own = state.kept.len();
    if made_own > 0 {
        state.at = engine.make_own(state.kept).or(state.at);
    }
    let noted = made_own > 0 || !state.not_deleted.is_empty() || !state.still_listed.is_empty() || !state.worktrees_kept.is_empty();
    let said = [helpers_deleted_words(state.deleted, state.archived, made_own.saturating_sub(state.why_kept.len()), state.left)]
        .into_iter()
        .flatten()
        .chain(state.why_kept)
        .chain(state.not_deleted)
        .chain(state.still_listed)
        .chain(state.worktrees_kept)
        .collect::<Vec<_>>()
        .join(" ");
    Helped { said: (!said.is_empty()).then_some(said), at: state.at, noted }
}

/// What Delete says of a session's helpers: the ones deleted with it, the ones archived instead,
/// the unfinished ones made your own, and any left to finish.
pub(super) fn helpers_deleted_words(deleted: usize, archived: usize, made_own: usize, left: usize) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    match deleted {
        0 => {}
        1 => said.push("Its helper is deleted too".into()),
        n => said.push(format!("Its {n} helpers are deleted too")),
    }
    let first = said.is_empty();
    match (archived, first) {
        (0, _) => {}
        (1, true) => said.push("Its helper is archived".into()),
        (n, true) => said.push(format!("Its {n} helpers are archived")),
        (1, false) => said.push("one is archived".into()),
        (n, false) => said.push(format!("{n} are archived")),
    }
    let first = said.is_empty();
    match (made_own, first) {
        (0, _) => {}
        (1, true) => said.push("Its unfinished helper is a session of your own now".into()),
        (n, true) => said.push(format!("Its {n} unfinished helpers are sessions of your own now")),
        (1, false) => said.push("one unfinished is a session of your own now".into()),
        (n, false) => said.push(format!("{n} unfinished are sessions of your own now")),
    }
    let first = said.is_empty();
    match (left, first) {
        (0, _) => {}
        (1, true) => said.push("Its helper is left to finish".into()),
        (n, true) => said.push(format!("Its {n} helpers are left to finish")),
        (1, false) => said.push("one is left to finish".into()),
        (n, false) => said.push(format!("{n} are left to finish")),
    }
    (!said.is_empty()).then(|| format!("{}.", said.join("; ")))
}

/// What Mark as done says of a session's helpers: the ones marked done with it, the ones whose
/// work wasn't over made your own, and the ones left to finish (one whose harness asks before it
/// exits, or that went back to work meanwhile).
pub(super) fn helpers_done_words(done: usize, made_own: usize, left: usize) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    match done {
        0 => {}
        1 => said.push("Its helper is done too".into()),
        n => said.push(format!("Its {n} helpers are done too")),
    }
    let first = said.is_empty();
    match (made_own, first) {
        (0, _) => {}
        (1, true) => said.push("Its unfinished helper is a session of your own now".into()),
        (n, true) => said.push(format!("Its {n} unfinished helpers are sessions of your own now")),
        (1, false) => said.push("one unfinished is a session of your own now".into()),
        (n, false) => said.push(format!("{n} unfinished are sessions of your own now")),
    }
    let first = said.is_empty();
    match (left, first) {
        (0, _) => {}
        (1, true) => said.push("Its helper is left to finish".into()),
        (n, true) => said.push(format!("Its {n} helpers are left to finish")),
        (1, false) => said.push("one is left to finish".into()),
        (n, false) => said.push(format!("{n} are left to finish")),
    }
    (!said.is_empty()).then(|| format!("{}.", said.join("; ")))
}

/// What ending a session did (`end`).
pub(super) struct Ended {
    /// What ended, in words.
    what: Option<String>,
    /// What's worth saying besides: why nothing ended, or what didn't go.
    note: Option<String>,
    /// It ended, and the worktree its harness made for it is left for Codealong to remove where
    /// nothing in it would be lost (`own_worktree_after`): its background job stopped, or its
    /// harness exited keeping it, Mark as done having answered Keep (`idle::exit`).
    left_worktree: bool,
}

impl Ended {
    fn said(what: Option<String>, note: Option<String>) -> Ended {
        Ended { what, note, left_worktree: false }
    }
}

/// Ends a session as `ends` says: what ended, and what's worth saying besides (why nothing did,
/// or what didn't go). `who` asked, for stops.log: closing its terminal, stopping its job or
/// stopping its turn while work is under way is a stop (`stopping`). `archive`: what ends it
/// archives it as it says, which an exit its harness asks about first does once its process has
/// ended (`idle::finish_when_ended`), noting then how it stood when it was asked (`leaving`).
pub(super) fn end(engine: &Handle, s: &crate::model::Session, account: &config::AccountCfg, ends: crate::idle::Ending, who: &str, archive: Option<Leave>, leaving: Option<crate::dismissed::Leaving>) -> Ended {
    use crate::idle::{Ending, Exited};
    let ctx = harness::Ctx::of(account);
    let adapter = harness::adapter(s.harness);
    let codealong_tree = s.own_worktree.as_deref().is_some_and(crate::worktree::is_tracked);
    match ends {
        Ending::Terminal(pid) => {
            let close = || match crate::launch::close_session_terminals(&[(pid, std::path::Path::new(&s.cwd))]).pop() {
                Some(Ok(())) => Ok(()),
                Some(Err(e)) => Err(format!("Its terminal didn't close: {}", words(e))),
                None => Err("Its terminal didn't close.".to_string()),
            };
            match stopping(s, who, close) {
                Ok(()) => Ended { what: Some("its terminal is closed".into()), note: None, left_worktree: codealong_tree },
                Err(e) => Ended::said(None, Some(e)),
            }
        }
        Ending::Exit(pid) => {
            let word = adapter.harness().word();
            let worktree = s.own_worktree.as_deref().map(|w| crate::util::file_name(std::path::Path::new(w))).unwrap_or_default();
            match crate::idle::exit(s, account, pid) {
                Ok(Exited::Ended { removed: true, closed: Ok(()) }) => Ended::said(Some(format!("{word} removed its worktree, its terminal is closed")), None),
                Ok(Exited::Ended { removed: true, closed: Err(e) }) => Ended::said(Some(format!("{word} removed its worktree")), Some(format!("Its terminal didn't close: {e}"))),
                // Kept by Codealong's answer: what becomes of the worktree is said once Codealong
                // has tried to remove it.
                Ok(Exited::Kept { closed }) => Ended {
                    what: closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    note: closed.err().map(|e| format!("Its terminal didn't close: {e}")),
                    left_worktree: true,
                },
                // Kept otherwise, answered in its terminal as Codealong waited: that's kept.
                Ok(Exited::Ended { removed: false, closed }) => Ended::said(
                    closed.is_ok().then(|| "it exited and its terminal is closed".to_string()),
                    Some(format!("{word} kept its worktree, {worktree}.{}", closed.err().map(|e| format!(" Its terminal didn't close: {e}")).unwrap_or_default())),
                ),
                Ok(Exited::Asks) => {
                    // However it's answered, here or in its terminal, it's finished once it has
                    // exited, as it would have been had its harness not asked.
                    let (engine, key) = (engine.clone(), s.key.clone());
                    crate::idle::finish_when_ended(s, move |closed| {
                        // One whose tab didn't close stays where you'll see it, as an agent's
                        // `session done me` leaves one (`end_after_turn`); one that wasn't
                        // archived stays in its list, which says as much.
                        if let (Some(leave), Ok(())) = (archive, &closed) {
                            engine.mark_seen(vec![key.clone()]);
                            if engine.archive(&key, true).is_ok() {
                                leave.archived(&engine, vec![key.clone()], false);
                                if let Some(leaving) = &leaving {
                                    leaving.note();
                                }
                            }
                        }
                    });
                    Ended::said(None, Some(format!("{word} asks something before it exits that Codealong couldn't answer, about its worktree, {worktree}: the session waits on your answer.")))
                }
                Ok(Exited::Removing) => Ended::said(None, Some(format!("{word} is still removing its worktree, {worktree}, so its terminal stays open."))),
                Ok(Exited::Keeping) => Ended::said(None, Some(format!("{word} kept its worktree, {worktree}, but hasn't finished exiting, so its terminal stays open and the worktree with it."))),
                Err(e) => Ended::said(None, Some(format!("{e} It's still open, its worktree with it."))),
            }
        }
        Ending::Job => match stopping(s, who, || adapter.stop(&ctx, s)) {
            Ok(_) => Ended { what: Some("its background job is stopped".into()), note: None, left_worktree: true },
            Err(e) => Ended::said(None, Some(format!("Its background job didn't stop: {}", words(e)))),
        },
        Ending::Hosted => match stopping(s, who, || crate::acp::close(&s.key, s.harness)) {
            Ok(true) => Ended { what: Some("its session is closed".into()), note: None, left_worktree: codealong_tree },
            Ok(false) => Ended { what: None, note: None, left_worktree: codealong_tree },
            Err(e) => Ended::said(None, Some(format!("Its session didn't close: {}", words(e)))),
        },
        Ending::Turn => match stopping(s, who, || if acp::hosts(&s.key) { acp::cancel_and_wait(&s.key).and_then(|()| crate::idle::wait_turn_stopped(engine, &s.key, std::time::Duration::from_secs(10))).map(|()| String::new()) } else { adapter.interrupt(&ctx, s) }) {
            Ok(_) => Ended::said(Some("its turn is stopped".into()), None),
            Err(e) => Ended::said(None, Some(format!("Its turn didn't stop: {}", words(e)))),
        },
        Ending::Nothing(why) => Ended { what: None, note: why.clone(), left_worktree: why.is_none() && !s.live && codealong_tree },
    }
}

/// Does `act`, which ends the session `s`, and logs it as Mark as done's stop in stops.log when
/// it ends work under way: a turn running, one waiting on you to allow a call, or a command or
/// agents its turn left running. `who` asked.
pub(super) fn stopping<T, E: std::fmt::Display>(s: &crate::model::Session, who: &str, act: impl FnOnce() -> Result<T, E>) -> Result<T, E> {
    if s.live && (harness::turn_running(s) || send::waits_on_you(s) || s.left_running()) {
        stops::noted(Stop::Done, &s.key, &s.title, who, act)
    } else {
        act()
    }
}

/// Ends a session that asked from the command to be ended once its turn ended (agentdone.rs), as
/// Mark as done ends one, but leaves it unseen and unarchived: its last reply is its user's to
/// read. With `archive` (its user asked it to close, and agentdone.rs found its reply asks them
/// nothing) it's then archived and marked seen, its helpers with it, as `finish` does, unless
/// ending it didn't go as asked: a terminal left open, a background job still running, a
/// worktree kept or an archive its harness refused is its user's to see, in Your turn. That it
/// can't be closed at all (an app's session, a terminal another session shows, one no longer
/// running) is no reason to keep it, as for Mark as done. Says what happened, or why nothing did.
pub fn end_after_turn(engine: &Handle, key: &str, archive: bool) -> Result<String, String> {
    let cfg = cfg()?;
    let (board, archived_idx) = engine.snapshot();
    let (s, account) = crate::archived::find_with(&board, &archived_idx, &cfg, key).map_err(words)?;
    // As Mark as done: the worktree made for it stays a few days, which its harness's own exit would
    // remove at once when clean, so it hangs up instead.
    let leaves = Leave::Done.keeps(&cfg);
    let ends = hang_up_instead(crate::idle::ending_in(&board, &archived_idx, s, false)?, leaves);
    let can_end = !matches!(ends, crate::idle::Ending::Nothing(_));
    let by_user = s.done_after.as_ref().is_some_and(|d| d.by_user);
    let who = if by_user { "Done after turn" } else { "its own agent, with the codealong command" };
    let from = if by_user { From::Here } else { From::Command(Some(key.to_string())) };
    let leaving = crate::dismissed::leaving(&board, s, crate::dismissed::What::Done, &from);
    let Ended { what: ended, note, left_worktree } = end(engine, s, &account, ends, who, archive.then_some(Leave::Done), leaving.clone());
    let left_worktree = left_after(left_worktree, leaves, ended.is_some());
    let worktree = worktree_after(engine, &cfg, s, left_worktree, leaves);
    let went_wrong = (can_end && note.is_some()) || worktree.as_ref().is_some_and(|(_, partly)| *partly);
    let kept_why = note.clone().or_else(|| worktree.as_ref().filter(|(_, partly)| *partly).map(|(w, _)| w.clone()));
    let mut said: Vec<String> = [ended.map(|e| format!("“{}”: {e}.", s.title)), note, worktree.map(|(words, _)| words)].into_iter().flatten().collect();
    if archive && went_wrong {
        engine.set_done_after_kept(
            key,
            Some(crate::model::DoneAfterKept { at: crate::util::now_ms(), why: kept_why.unwrap_or_else(|| "Couldn't close cleanly".into()) }),
        );
        said.push("It stays in Your turn, not archived, for its user to see.".into());
    } else if archive {
        // Archived first: one its harness won't archive stays unread, in Your turn.
        if let Err(e) = engine.archive(key, true) {
            let why = format!("It wasn't archived: {}", words(e));
            engine.set_done_after_kept(key, Some(crate::model::DoneAfterKept { at: crate::util::now_ms(), why: why.clone() }));
            said.push(format!("{why}, so it stays in Your turn."));
            return Ok(said.join(" "));
        }
        engine.mark_seen(vec![key.to_string()]);
        Leave::Done.archived(engine, vec![key.to_string()], false);
        if let Some(leaving) = &leaving {
            leaving.note();
        }
        said.push("It's marked seen and archived, as its user asked.".into());
        if let Some(helped) = finish_helpers(engine, &cfg, key, Leave::Done, Chosen::default(), who).said {
            said.push(helped);
        }
    } else {
        engine.set_done_after(key, None);
    }
    Ok(said.join(" "))
}

/// Archive from the `codealong` command (agentdone.rs `archive_batch`), once its batch is
/// archived: `key` ends as Archive from a window ends it (`finish`), its terminal closed or its job
/// stopped, and the worktree made for it goes now where nothing in it would be lost. The command
/// archives only sessions with no work under way, and each is read again as its turn comes
/// (`cleans_up`), so nothing it ends is cut short. `who` asked, for stops.log. What's worth saying
/// of it, if anything, to follow its title and a colon.
pub fn clean_up_archived(engine: &Handle, key: &str, who: &str) -> Option<String> {
    let cfg = cfg().ok()?;
    // As it is now: cleaning up the ones before it can take minutes.
    let (board, archived_idx) = engine.snapshot();
    let (s, account) = crate::archived::find_with(&board, &archived_idx, &cfg, key).ok()?;
    if let Err(why) = cleans_up(s) {
        return Some(why.into());
    }
    let ends = crate::idle::ending_in(&board, &archived_idx, s, false).ok()?;
    let Ended { what, note, left_worktree } = end(engine, s, &account, ends, who, None, None);
    let worktree = own_worktree_after(engine, &cfg, s, left_after(left_worktree, false, what.is_some()));
    let said: Vec<String> = [what.map(|w| format!("{w}.")), note, worktree.map(|(words, _)| words)].into_iter().flatten().collect();
    (!said.is_empty()).then(|| said.join(" "))
}

/// Whether the command's Archive goes on to clean `s` up, as it is when its turn comes: not once
/// it's been taken out of the archive, or has gone back to work, meanwhile.
pub(super) fn cleans_up(s: &crate::model::Session) -> Result<(), &'static str> {
    if !s.archived {
        return Err("it was taken out of the archive meanwhile, so it's left as it is.");
    }
    if s.unfinished() || s.left_running() {
        return Err("it went back to work meanwhile, so it's left open.");
    }
    Ok(())
}

/// Sessions something else ended and archived as Mark as done would (`sessions close-idle
/// --archive`, idle.rs `close_on`), noted as done: the worktree made for each one that `ended`
/// names is left to go in a few days, as Mark as done leaves it, and they're Done until it has.
pub(crate) fn done_after_close(engine: &Handle, cfg: &config::Config, archived: &[crate::model::Session], ended: &[String]) {
    let keeps = Leave::Done.keeps(cfg);
    for s in archived {
        worktree_after(engine, cfg, s, ended.contains(&s.key), keeps);
    }
    Leave::Done.archived(engine, archived.iter().map(|s| s.key.clone()).collect(), false);
}

/// How Mark as done ends a session when its harness's own exit would remove the worktree it made
/// for it at once, if clean, and that worktree is to stay (`keeps`: a while, or for helpers you
/// kept): it hangs up instead, leaving the worktree.
pub(super) fn hang_up_instead(ends: crate::idle::Ending, keeps: bool) -> crate::idle::Ending {
    match ends {
        crate::idle::Ending::Exit(pid) if keeps => crate::idle::Ending::Terminal(pid),
        ends => ends,
    }
}

/// Whether a session Mark as done ended left the worktree made for it to what comes after:
/// `left` as its ending had it (a background job stopped, say). Where it stays a while
/// (`leaves`), any ending that went leaves it, a hang-up and a terminal closed on one at work
/// too, as nothing else would take it then.
pub(super) fn left_after(left: bool, leaves: bool, ended: bool) -> bool {
    left || (leaves && ended)
}

/// What becomes of the worktree made for `s`, which Mark as done or Archive ended (`left`, as
/// `left_after` has it): noted to go in a few days where it `keeps` (`Leave::keeps`), or removed
/// now. What to say of it, and whether that's worth saying.
fn worktree_after(engine: &Handle, cfg: &config::Config, s: &crate::model::Session, left: bool, keeps: bool) -> Option<(String, bool)> {
    match keeps {
        true => crate::worktree_sweep::leave_after(engine, cfg, s, left),
        false => own_worktree_after(engine, cfg, s, left),
    }
}

/// Mark as done on a session that holds the worktree its harness made for it, once it has ended
/// and left it (`left`, `Ended::left_worktree`): a background job stopped, or a terminal session
/// whose harness asked whether to keep it, answered Keep (`idle::exit`). The worktree goes too
/// when nothing in it would be lost, a job's record with it, or stays (cleanup.rs `after_end`):
/// Codealong's own check decides, not what the harness asked about. One that didn't ask goes as
/// its harness exits it (`idle::Ending::Exit`). What to say of it, and whether that's worth
/// saying where the session leaving its list says the rest: it stayed, or not all of it went.
pub(super) fn own_worktree_after(engine: &Handle, cfg: &config::Config, s: &crate::model::Session, left: bool) -> Option<(String, bool)> {
    if !left {
        return None;
    }
    // The board as it is when its turn comes, not as it was before the session ended.
    Some(match crate::cleanup::after_end(&|| engine.snapshot(), cfg, s) {
        // One the board doesn't list here stays as it is, and is said to, where it's still there.
        None => {
            let own = s.own_worktree.as_deref().map(std::path::Path::new).filter(|w| w.exists())?;
            (format!("Its worktree, {}, stays: it isn't on the board here.", crate::util::file_name(own)), true)
        }
        Some(Ok(gone)) => (gone.said, gone.partly),
        Some(Err(words)) => (words, true),
    })
}

/// Done with a session on another device that won't end it (`why`): Codealong there is from
/// before it could be asked to, or has remote control off. What any linked device may ask still
/// goes: it's marked seen and archived there, and the rest is left as it is. For one that isn't
/// running, that's all Done would have done.
pub(super) fn done_anyway(engine: &Handle, peers: &Peers, device: &str, own: &str, why: &str) -> Result<Value, String> {
    let unknown_done = why == format!("Codealong on this device {UNKNOWN} {} yet; update it here.", api::SESSION_DONE);
    if !unknown_done && !why.starts_with(crate::peers::REMOTE_CONTROL_OFF) {
        return Err(why.to_string());
    }
    let ask_for = |name: &str, params: Value| ask(peers, find(name).expect("what any linked device may ask is in the table"), device, params);
    ask_for(api::MARK_SEEN, to_value(params::Keys { keys: vec![own.to_string()] })?)?;
    ask_for(api::SESSION_ARCHIVE, to_value(params::Archive { key: own.to_string(), archived: true })?)?;
    let (title, live, mac) = engine.read(|b| match b.session(&peerfeed::remote_key(device, own)) {
        Some((lane, s)) => (s.title.clone(), s.live, lane.device.as_ref().map(|d| d.name.clone())),
        None => (String::new(), true, None),
    });
    if !live {
        return to_value(api::Done { done: true, message: format!("Done with “{title}”: it's archived."), noted: false });
    }
    let mac = mac.unwrap_or_else(|| "its machine".into());
    let why = if unknown_done { format!("Codealong there is from before it could be asked to close it: update it on {mac}.") } else { why.to_string() };
    let message = format!("Done with “{title}”: it's archived, but still open on {mac}. {why}");
    to_value(api::Done { done: true, message, noted: true })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_cleans_up_at_once_where_mark_as_done_keeps_a_while() {
        let three: config::Config = toml::from_str("").unwrap();
        let none: config::Config = toml::from_str("[sessions]\nkeep_done_worktrees = 0\n").unwrap();
        assert!(Leave::Done.keeps(&three));
        assert!(!Leave::Done.keeps(&none), "kept no days, Mark as done cleans up at once too");
        assert!(!Leave::Archive.keeps(&three));
        assert!(!Leave::Delete.keeps(&three));
        // A window's Archive asks for it; an older build's request, or the command's, is Mark as done.
        assert_eq!(Leave::asked(&params::Done { clean_up: true, ..Default::default() }), Leave::Archive);
        assert_eq!(Leave::asked(&params::Done::default()), Leave::Done);
        assert_eq!(Leave::asked(&serde_json::from_value(json!({ "key": "k", "stop": false, "cleanUp": true })).unwrap()), Leave::Archive);
    }

    #[test]
    fn the_commands_archive_cleans_up_only_what_is_still_archived_and_idle() {
        let idle = crate::model::Session { archived: true, live: true, status: crate::model::Status::Idle, ..crate::fixtures::session("a") };
        assert_eq!(cleans_up(&idle), Ok(()));
        // Idle as its batch was archived, at work by the time its turn came.
        let working = crate::model::Session { status: crate::model::Status::Working, ..idle.clone() };
        assert!(cleans_up(&working).unwrap_err().contains("went back to work"));
        let asks = crate::model::Session { status: crate::model::Status::Needs, ..idle.clone() };
        assert!(cleans_up(&asks).is_err());
        let back = crate::model::Session { archived: false, ..idle };
        assert!(cleans_up(&back).unwrap_err().contains("taken out of the archive"));
    }

    #[test]
    fn delete_deletes_nothing_of_a_session_that_didnt_end() {
        let live = crate::model::Session { live: true, title: "Fix".into(), ..crate::fixtures::session("a") };
        // Its terminal didn't close: still running, so nothing goes, and why it didn't is said.
        let why = Leave::Delete.still_running(&live, None, Some("Its terminal didn't close: no tab."), false).unwrap();
        assert_eq!(why, "“Fix” is still running, so nothing of it is deleted. Its terminal didn't close: no tab.");
        // Ended, or not running at all, it goes; and Archive never asks.
        assert_eq!(Leave::Delete.still_running(&live, Some("its terminal is closed"), None, false), None);
        assert_eq!(Leave::Delete.still_running(&crate::model::Session { live: false, ..live.clone() }, None, None, false), None);
        assert_eq!(Leave::Archive.still_running(&live, None, None, false), None);
        // Codex's, idle, that Codealong runs: its agent holds it with nothing to end, and Codex's
        // delete lets go of it, so it goes.
        let hosted = crate::model::Session { hosted: true, harness: crate::model::Harness::Codex, ..live.clone() };
        assert_eq!(hosted.runs(), crate::model::Runs::Hosted);
        assert_eq!(Leave::Delete.still_running(&hosted, None, None, true), None);
        // Delete hangs up rather than have its harness ask about the worktree.
        assert!(Leave::Delete.hangs_up() && !Leave::Archive.hangs_up() && !Leave::Done.hangs_up());
        assert!(matches!(hang_up_instead(crate::idle::Ending::Exit(7), Leave::Delete.hangs_up()), crate::idle::Ending::Terminal(7)));
    }

    #[test]
    fn what_finishing_says_names_done_or_archived() {
        assert_eq!(finished_words(Leave::Done, "Fix", Some("its terminal is closed"), None), "Done with “Fix”: its terminal is closed and it's archived.");
        assert_eq!(finished_words(Leave::Done, "Fix", None, Some("Lead")), "“Lead” marked “Fix” done: it's archived.");
        assert_eq!(finished_words(Leave::Archive, "Fix", Some("its terminal is closed"), None), "Archived “Fix”: its terminal is closed.");
        assert_eq!(finished_words(Leave::Archive, "Fix", None, None), "Archived “Fix”.");
        assert_eq!(finished_words(Leave::Delete, "Fix", Some("its terminal is closed"), None), "Deleted “Fix”: its terminal is closed.");
    }

    #[test]
    fn delete_helper_plan_respects_choices_and_protects_unseen_helpers() {
        let mk = |id: &str, status: crate::model::Status, archived: bool| crate::model::Session { status, archived, ..crate::fixtures::session(id) };
        let fin = mk("fin", crate::model::Status::Idle, false);
        let arch = mk("arch", crate::model::Status::Idle, true);
        let busy = mk("busy", crate::model::Status::Working, false);

        // Explicit delete deletes finished, archived, and unfinished helpers alike.
        let all = vec![fin.key.clone(), arch.key.clone(), busy.key.clone()];
        let del = DeleteChosen { delete: &all, keep: &[] };
        assert_eq!(plan_delete_helper(&fin, del), DeleteHelper::Delete);
        assert_eq!(plan_delete_helper(&arch, del), DeleteHelper::Delete);
        assert_eq!(plan_delete_helper(&busy, del), DeleteHelper::Delete);

        // Explicit keep wins even if a helper finished after the dialog opened.
        let keep = vec![fin.key.clone(), busy.key.clone(), arch.key.clone()];
        let kept = DeleteChosen { delete: &all, keep: &keep };
        assert_eq!(plan_delete_helper(&fin, kept), DeleteHelper::MakeOwn);
        assert_eq!(plan_delete_helper(&busy, kept), DeleteHelper::MakeOwn);
        assert_eq!(plan_delete_helper(&arch, kept), DeleteHelper::LeaveArchived);

        // Unseen helpers (not named in delete or keep) are never silently wiped.
        let none = DeleteChosen::default();
        assert_eq!(plan_delete_helper(&fin, none), DeleteHelper::Archive);
        assert_eq!(plan_delete_helper(&arch, none), DeleteHelper::LeaveArchived);
        assert_eq!(plan_delete_helper(&busy, none), DeleteHelper::MakeOwn);
    }

    #[test]
    fn helpers_deleted_words_covers_all_outcomes() {
        assert_eq!(helpers_deleted_words(0, 0, 0, 0), None);
        assert_eq!(helpers_deleted_words(1, 0, 0, 0).as_deref(), Some("Its helper is deleted too."));
        assert_eq!(helpers_deleted_words(2, 0, 0, 0).as_deref(), Some("Its 2 helpers are deleted too."));
        assert_eq!(helpers_deleted_words(1, 1, 1, 0).as_deref(), Some("Its helper is deleted too; one is archived; one unfinished is a session of your own now."));
        assert_eq!(helpers_deleted_words(0, 2, 0, 0).as_deref(), Some("Its 2 helpers are archived."));
        assert_eq!(helpers_deleted_words(0, 0, 1, 0).as_deref(), Some("Its unfinished helper is a session of your own now."));
    }

    #[test]
    fn delete_removes_chosen_active_archived_and_nested_helpers_while_preserving_kept_and_unchecked() {
        use crate::model::{Harness, Helper, Session, Status, Surface};
        let home = crate::fixtures::scratch("delete-with-helpers");
        let write_claude = |id: &str| {
            let p = home.join(format!("projects/-Users-me-app/{id}.jsonl"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "{}").unwrap();
            p
        };
        let cfg: config::Config = toml::from_str(&format!(
            "[[accounts]]\nname = \"claude\"\nharness = \"claude\"\nhome = {:?}\n[[accounts]]\nname = \"cursor\"\nharness = \"cursor\"\nhome = {:?}\n",
            home.to_string_lossy(),
            home.to_string_lossy(),
        ))
        .unwrap();

        let mk = |harness: Harness, acct: &str, id: &str, title: &str, status: Status, archived: bool, parent: Option<&str>| Session {
            id: id.into(),
            key: Session::key_for(harness, acct, id),
            harness,
            account: acct.into(),
            title: title.into(),
            status,
            archived,
            live: false,
            helper: parent.map(|p| Helper { parent: Some(p.into()), ..Default::default() }),
            ..crate::fixtures::session(id)
        };

        let boss = mk(Harness::Claude, "claude", "boss-1", "Ship feature", Status::Idle, false, None);
        let h_fin = mk(Harness::Claude, "claude", "h-fin", "Finished helper", Status::Idle, false, Some(&boss.key));
        let h_arch = mk(Harness::Claude, "claude", "h-arch", "Archived helper", Status::Idle, true, Some(&boss.key));
        let h_sub = mk(Harness::Claude, "claude", "h-sub", "Nested helper", Status::Idle, true, Some(&h_arch.key));
        let h_unchecked_fin = mk(Harness::Claude, "claude", "h-unch-fin", "Unchecked finished", Status::Idle, false, Some(&boss.key));
        let h_unchecked_arch = mk(Harness::Claude, "claude", "h-unch-arch", "Unchecked archived", Status::Idle, true, Some(&boss.key));
        let h_keep = mk(Harness::Claude, "claude", "h-keep", "Kept working", Status::Working, false, Some(&boss.key));
        let h_keep_child = mk(Harness::Claude, "claude", "h-keep-child", "Kept child", Status::Idle, false, Some(&h_keep.key));
        let h_cursor = mk(Harness::Cursor, "cursor", "h-cur", "Cursor helper", Status::Idle, false, Some(&boss.key));
        // Live helpers in the app can't be closed by Codealong: Delete must leave both transcripts untouched.
        let h_live_app = Session { live: true, surface: Surface::App, ..mk(Harness::Claude, "claude", "h-live-app", "Open app helper", Status::Idle, false, Some(&boss.key)) };
        let h_arch_live_app = Session { live: true, surface: Surface::App, ..mk(Harness::Claude, "claude", "h-arch-live", "Archived open helper", Status::Idle, true, Some(&boss.key)) };

        let files = [
            ("boss-1", write_claude("boss-1")),
            ("h-fin", write_claude("h-fin")),
            ("h-arch", write_claude("h-arch")),
            ("h-sub", write_claude("h-sub")),
            ("h-unch-fin", write_claude("h-unch-fin")),
            ("h-unch-arch", write_claude("h-unch-arch")),
            ("h-keep", write_claude("h-keep")),
            ("h-keep-child", write_claude("h-keep-child")),
            ("h-live-app", write_claude("h-live-app")),
            ("h-arch-live", write_claude("h-arch-live")),
        ];

        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane(
                "/Users/me/app",
                vec![boss.clone(), h_fin.clone(), h_arch.clone(), h_sub.clone(), h_unchecked_fin.clone(), h_unchecked_arch.clone(), h_keep.clone(), h_keep_child.clone(), h_cursor.clone(), h_live_app.clone(), h_arch_live_app.clone()],
            )],
            ..Default::default()
        };
        let engine = Handle::for_tests_extracted(board);
        let delete_keys = vec![h_fin.key.clone(), h_arch.key.clone(), h_sub.key.clone(), h_cursor.key.clone(), h_live_app.key.clone(), h_arch_live_app.key.clone()];
        let keep_keys = vec![h_keep.key.clone()];
        let params = Value::Null;
        let call = Call { key: &boss.key, params: &params, from: &From::Here };
        let res: api::Done = serde_json::from_value(
            finish_with_cfg(
                &engine,
                &cfg,
                &call,
                &boss.key,
                Leave::Delete,
                true,
                Helpers::Delete(DeleteChosen { delete: &delete_keys, keep: &keep_keys }),
                None,
            )
            .unwrap(),
        )
        .unwrap();

        assert!(res.done, "{:?}", res);
        // Deleted from disk: boss, finished helper, archived helper, nested helper.
        for id in ["boss-1", "h-fin", "h-arch", "h-sub"] {
            let p = &files.iter().find(|(k, _)| *k == id).unwrap().1;
            assert!(!p.exists(), "{id} should be deleted from disk");
        }
        // Preserved on disk: unchecked finished, unchecked archived, kept working, kept child, and both still-running helpers.
        for id in ["h-unch-fin", "h-unch-arch", "h-keep", "h-keep-child", "h-live-app", "h-arch-live"] {
            let p = &files.iter().find(|(k, _)| *k == id).unwrap().1;
            assert!(p.exists(), "{id} should stay on disk");
        }
        // Kept working helper and active still-running helper were promoted to own; kept child stays active.
        let (after, archived) = engine.snapshot();
        let (_, kept_s) = after.session(&h_keep.key).expect("kept working stays active");
        assert!(kept_s.helper.is_none(), "kept working helper becomes own session");
        assert!(after.session(&h_keep_child.key).is_some(), "kept helper's child stays active");
        let (_, live_s) = after.session(&h_live_app.key).expect("still-running active helper stays active");
        assert!(live_s.helper.is_none(), "still-running active helper becomes own session");
        assert!(archived.contains(&h_arch_live_app.key), "still-running archived helper stays archived");
        // Unchecked finished helper was archived (not kept active, not deleted).
        assert!(archived.contains(&h_unchecked_fin.key), "unchecked finished is archived");
        // Non-deletable Cursor helper was archived and reported as not deleted.
        assert!(archived.contains(&h_cursor.key), "cursor helper falls back to archived");
        assert!(res.message.contains("Its 3 helpers are deleted too"), "{}", res.message);
        assert!(res.message.contains("one is archived"), "{}", res.message);
        assert!(res.message.contains("one unfinished is a session of your own now"), "{}", res.message);
        assert!(res.message.contains("“Cursor helper” is archived, not deleted"), "{}", res.message);
        assert!(res.message.contains("“Open app helper” is still running, so nothing of it is deleted."), "{}", res.message);
        assert!(res.message.contains("“Archived open helper” is still running, so nothing of it is deleted."), "{}", res.message);
    }

    fn delete_helper_with_unstopped_turn(account: &str, archived: bool) -> (api::Done, std::path::PathBuf, Handle, String, crate::fixtures::Scratch) {
        use crate::model::{Harness, Helper, Session, Status};
        let home = crate::fixtures::scratch(&format!("delete-unstopped-{account}"));
        let write_claude = |id: &str| {
            let p = home.join(format!("projects/-Users-me-app/{id}.jsonl"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "{}").unwrap();
            p
        };
        let cfg: config::Config = toml::from_str(&format!(
            "[[accounts]]\nname = {:?}\nharness = \"claude\"\nhome = {:?}\n",
            account,
            home.to_string_lossy(),
        ))
        .unwrap();
        let boss = Session {
            id: "boss".into(),
            key: Session::key_for(Harness::Claude, account, "boss"),
            harness: Harness::Claude,
            account: account.into(),
            title: "Ship feature".into(),
            status: Status::Idle,
            archived: false,
            live: false,
            ..crate::fixtures::session("boss")
        };
        let helper = Session {
            id: "pickup".into(),
            key: Session::key_for(Harness::Claude, account, "pickup"),
            harness: Harness::Claude,
            account: account.into(),
            title: "Claimed helper".into(),
            status: Status::Idle,
            archived,
            live: false,
            hosted: true,
            helper: Some(Helper { parent: Some(boss.key.clone()), ..Default::default() }),
            ..crate::fixtures::session("pickup")
        };
        let _boss_file = write_claude("boss");
        let helper_file = write_claude("pickup");
        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/Users/me/app", vec![boss.clone(), helper.clone()])],
            ..Default::default()
        };
        let engine = Handle::for_tests_extracted(board);
        let delete_keys = vec![helper.key.clone()];
        let params = Value::Null;
        let call = Call { key: &boss.key, params: &params, from: &From::Here };
        let mut out = None;
        crate::acp::with_held_running_for_test(account, &helper.key, || {
            let res: api::Done = serde_json::from_value(
                finish_with_cfg(
                    &engine,
                    &cfg,
                    &call,
                    &boss.key,
                    Leave::Delete,
                    true,
                    Helpers::Delete(DeleteChosen { delete: &delete_keys, keep: &[] }),
                    None,
                )
                .unwrap(),
            )
            .unwrap();
            out = Some(res);
            true
        });
        (out.unwrap(), helper_file, engine, helper.key, home)
    }

    #[test]
    fn delete_keeps_active_helper_whose_claimed_turn_does_not_stop() {
        let (res, helper_file, engine, helper_key, _home) = delete_helper_with_unstopped_turn("delete-unstopped-active", false);
        assert!(res.done, "{:?}", res);
        assert!(helper_file.exists(), "active helper with unstopped claimed turn must stay on disk: {:?}", res);
        let (after, archived) = engine.snapshot();
        let (_, kept) = after.session(&helper_key).expect("active helper stays active");
        assert!(kept.helper.is_none(), "active helper becomes its own session");
        assert!(!archived.contains(&helper_key));
        assert!(res.message.contains("“Claimed helper” couldn't be ended (Its turn didn't stop"), "{}", res.message);
    }

    #[test]
    fn delete_keeps_archived_helper_whose_claimed_turn_does_not_stop() {
        let (res, helper_file, engine, helper_key, _home) = delete_helper_with_unstopped_turn("delete-unstopped-archived", true);
        assert!(res.done, "{:?}", res);
        assert!(helper_file.exists(), "archived helper with unstopped claimed turn must stay on disk: {:?}", res);
        let (_, archived) = engine.snapshot();
        assert!(archived.contains(&helper_key), "archived helper stays archived");
        assert!(res.message.contains("“Claimed helper” isn't deleted: Its turn didn't stop"), "{}", res.message);
    }

    #[test]
    fn mark_done_and_archive_note_active_schedules_targeting_the_session() {
        use crate::model::{Harness, Session, Status};
        let s = Session {
            id: "sched-target".into(),
            key: Session::key_for(Harness::Claude, "claude", "sched-target"),
            harness: Harness::Claude,
            account: "claude".into(),
            title: "Check deploy".into(),
            status: Status::Idle,
            live: false,
            ..crate::fixtures::session("sched-target")
        };
        let mut cfg = config::Config::default();
        cfg.accounts.push(config::AccountCfg {
            name: "claude".into(),
            harness: "claude".into(),
            home: crate::fixtures::scratch("done-sched-note").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
        let sched = crate::schedules::Item {
            schedule: crate::schedules::Schedule {
                id: "s-follow".into(),
                name: "Deploy follow-up".into(),
                run: crate::schedules::Run { to: crate::schedules::To::Session, session: s.key.clone(), ..Default::default() },
                ..Default::default()
            },
            ..Default::default()
        };
        let board = crate::model::Board {
            lanes: vec![crate::fixtures::lane("/Users/me/app", vec![s.clone()])],
            schedules: vec![sched],
            ..Default::default()
        };
        let engine = Handle::for_tests_extracted(board);
        let params = Value::Null;
        let call = Call { key: &s.key, params: &params, from: &From::Here };
        let res: api::Done = serde_json::from_value(
            finish_with_cfg(&engine, &cfg, &call, &s.key, Leave::Done, false, Helpers::Sort(Chosen::default()), None).unwrap(),
        )
        .unwrap();
        assert!(res.done);
        assert!(res.noted, "schedule note should mark the toast worth showing");
        assert!(res.message.contains("The schedule “Deploy follow-up” still sends to this session and will wake it when it runs."), "{}", res.message);
    }
}
