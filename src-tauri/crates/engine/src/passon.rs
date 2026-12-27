//! Your own words, passed on to a helper by the session you wrote them to (`codealong session send
//! <helper> --yours`). A message one session sends another is never its user's word (send.rs
//! `Sender::Agent`): a helper told to wait for your go-ahead is right not to take its parent's
//! "they approved" for one. So when you tell the parent itself that its helper may go ahead, the
//! parent names your words, and Codealong looks for them in what you wrote it and sends them to
//! the helper headed as yours (`Sender::Given`), with when and to whom you wrote them, and nothing
//! of the parent's with them.
//!
//! What you wrote a bot is its conversation's (bots/voice.rs: what a window or `bot send` noted as
//! yours, your answers to its asks among them), since an agent's bot sends even your words with
//! Codealong's line. What you wrote another session is its record's prompts that its harness's
//! reader takes for yours (`Adapter::turn_step`, turns.rs `Source::You`): not one Codealong or
//! another session sent, which their lines mark, nor, for a session another session or a schedule
//! started, the prompt it was started with, which that one wrote.
//!
//! Only a helper of the session passing them on gets them (`helper_of`), or, with work a bot hands
//! to another of your bots, that bot (bots/handover.rs), and only words written in
//! the last two days (`WITHIN_MS`), whole (`pick`): a part of a message could say what the whole
//! didn't. They stay in the sending session's boundary group as what it says does (send.rs
//! `leaves_boundary`, by `Sender::Given`'s `from`).
//!
//! Not told apart: a prompt another session's agent gave a copy it made (`codealong session fork
//! <key> "<prompt>"`), which goes in unmarked, among the copied lines of the conversation, which
//! are yours; so a copy an agent made can pass that prompt on as yours. Only an agent that means to
//! does it, and the line says which session the words were given to.

use anyhow::{bail, Result};

use crate::config::Config;
use crate::model::{Board, OriginHow, Session};
use crate::schedules::Runs;
use crate::turns::{Came, Source, State};

/// How far back your words can be to be passed on: a go-ahead is for the work at hand.
pub const WITHIN_MS: i64 = 2 * 24 * 60 * 60 * 1000;

/// Something you wrote the session passing it on, and when.
#[derive(Debug, Clone, PartialEq)]
pub struct Yours {
    pub at: i64,
    pub text: String,
}

/// Your words as a helper gets them (`Sender::Given`): who you gave them to, for the line over
/// them, and the text.
#[derive(Debug, Clone, PartialEq)]
pub struct Given {
    pub to: String,
    pub text: String,
}

/// Whether the session `key` is a helper the session `from` started, or a helper of one of its
/// helpers; for a bot's session, a helper of any of its bot's sessions (bots/mod.rs `helps_bot`).
pub fn helper_of(board: &Board, from: &str, key: &str) -> bool {
    if let Some(bot) = board.session(from).and_then(|(_, s)| s.bot.as_ref()) {
        if crate::bots::helps_bot(board, &bot.id, key) {
            return true;
        }
    }
    let mut at = key.to_string();
    let mut seen = std::collections::HashSet::new();
    while seen.insert(at.clone()) {
        let Some(parent) = board.session(&at).and_then(|(_, s)| s.helper.as_ref()).and_then(|h| h.parent.clone()) else { return false };
        if parent == from {
            return true;
        }
        at = parent;
    }
    false
}

/// Whitespace aside, the text as written: what a record keeps of a message can differ in its
/// line breaks from what was typed.
fn normalized(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The message of yours `wanted` names, whole, or with none named, your latest.
pub fn pick<'a>(yours: &'a [Yours], wanted: &str) -> Option<&'a Yours> {
    let wanted = normalized(wanted);
    if wanted.is_empty() {
        return yours.iter().filter(|y| !y.text.trim().is_empty()).max_by_key(|y| y.at);
    }
    yours.iter().filter(|y| normalized(&y.text) == wanted).max_by_key(|y| y.at)
}

/// What you wrote a bot since `since`, as its conversation has it: what you sent it and your
/// answers to its asks.
pub fn from_bot(entries: &[crate::bots::voice::Entry], since: i64) -> Vec<Yours> {
    entries.iter().filter(|e| e.kind == crate::bots::voice::Kind::You && e.at >= since).map(|e| Yours { at: e.at, text: e.text.clone() }).collect()
}

/// What you wrote a session since `since`, of what came in to it (`cames`, oldest first, as its
/// record has them): what's yours, typed or answering a question it asked, but the prompt it was
/// started with when something else started it (`started_by_another`), which that one wrote.
pub fn from_record(cames: &[Came], started_by_another: bool, since: i64) -> Vec<Yours> {
    let first_prompt = cames.iter().position(|c| c.kind == "prompt");
    cames
        .iter()
        .enumerate()
        .filter(|(i, c)| c.source == Source::You && matches!(c.kind, "prompt" | "answer") && !(started_by_another && Some(*i) == first_prompt))
        .filter(|(_, c)| c.at >= since)
        .map(|(_, c)| Yours { at: c.at, text: c.text.clone() })
        .collect()
}

/// Whether something else started `s`, whose first prompt is its, not yours: another session (a
/// helper, an automatic review, which is one, or `codealong start` run from one) or a schedule,
/// which starts a session with no origin and notes it with its runs (`schedules::started`). A copy
/// has the first prompt of the session it copies, so it goes by what started that one: a schedule's
/// later run can go on as a copy, and the session it copies be gone from the board. One that began
/// on a first message of yours instead copied none (`origins::Store::afresh`).
fn started_by_another(board: &Board, runs: &Runs, origins: &crate::origins::Store, s: &Session) -> bool {
    if s.helper.is_some() {
        return true;
    }
    let mut at = s.key.clone();
    let mut origin = s.origin.clone();
    let mut seen = std::collections::HashSet::new();
    while !origins.afresh.contains(&at) && seen.insert(at.clone()) {
        if crate::schedules::started(runs, &at) {
            return true;
        }
        match origin {
            None => return false,
            Some(o) if o.how == OriginHow::Started => return true,
            Some(o) => {
                origin = board.session(&o.key).and_then(|(_, s)| s.origin.clone()).or_else(|| origins.origin_of(&o.key));
                at = o.key;
            }
        }
    }
    false
}

/// What came in to session `s` since `since`, from its harness's records: the files its reader
/// takes line by line, and the messages a harness keeps in a database.
fn came_in(board: &Board, cfg: &Config, s: &Session, since: i64) -> Result<Vec<Came>> {
    let (_, account) = crate::harness::find(board, cfg, &s.key)?;
    let adapter = crate::harness::adapter(s.harness);
    let mut cames = Vec::new();
    for (path, key) in adapter.turn_files(&account, since) {
        if key != s.key {
            continue;
        }
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let mut state = State { session: key.clone(), ..State::default() };
        for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
            if let Some(came) = adapter.turn_step(line, &mut state) {
                if !state.sub {
                    cames.push(came);
                }
            }
        }
    }
    for m in adapter.said(&account, since, 0) {
        if crate::model::Session::key_for(adapter.harness(), &account.name, &m.session) != s.key || !m.you {
            continue;
        }
        let (source, sender) = crate::turns::whose(&m.text);
        cames.push(Came { id: m.id, at: m.at, source, kind: if source == Source::You { "prompt" } else { "message" }, sender, mid: false, text: crate::send::past_sender_lines(&m.text).trim().to_string(), picked: None });
    }
    cames.sort_by_key(|c| c.at);
    Ok(cames)
}

/// Your words `wanted` (or your latest, with none) that the session `from` passes on to `key`
/// (`session send --yours`), as `key` gets them: refused unless `key` is a helper of `from`'s and
/// you wrote `from` those words whole in the last two days. `support` is where a bot's
/// conversation is kept, and what says where a session came from: one of those files that doesn't
/// read refuses too, since what started `from` can't be told.
pub fn given(board: &Board, cfg: &Config, support: &std::path::Path, from: &str, key: &str, wanted: &str, now: i64) -> Result<Given> {
    if board.session(from).is_some() && !helper_of(board, from, key) {
        bail!("{key} isn't a helper this session started: --yours passes your user's words only to your own helpers (`codealong start --helper`).");
    }
    words_of(board, cfg, support, from, wanted, now)
}

/// Your words `wanted` (or your latest, with none) as you wrote them to the session `from`, whole
/// and in the last two days, quoted for whoever it passes them on to: a helper of its (`given`),
/// or the bot its bot hands work to (bots/handover.rs).
pub(crate) fn words_of(board: &Board, cfg: &Config, support: &std::path::Path, from: &str, wanted: &str, now: i64) -> Result<Given> {
    let Some((_, s)) = board.session(from) else { bail!("Codealong doesn't know the session running this command ({from}), so it can't find what your user wrote it.") };
    let since = now - WITHIN_MS;
    let (yours, to) = match s.bot.as_ref() {
        Some(bot) => (from_bot(&crate::bots::voice::read_in(support, &bot.id), since), format!("{}{}", crate::bots::PREFIX, bot.slug)),
        None => {
            let (runs, origins) = (crate::schedules::load_runs_in(support)?, crate::origins::current_checked_at(&support.join("origins.json"))?);
            (from_record(&came_in(board, cfg, s, since)?, started_by_another(board, &runs, &origins, s), since), format!("{} ({})", crate::send::quoted(&s.title), s.key))
        }
    };
    let Some(y) = pick(&yours, wanted) else {
        if wanted.trim().is_empty() {
            bail!("Your user hasn't written to this session in the last two days, so there's nothing of theirs to pass on.");
        }
        bail!("Your user didn't write that to this session in the last two days: --yours passes on a message of theirs whole, as they wrote it (leave the message out for their latest). Ask them, or say it in your own words, without --yours.");
    };
    Ok(Given { text: given_text(&to, y), to })
}

/// What a helper is told of your words `y`, which you wrote to `to`: when, and the words, quoted.
fn given_text(to: &str, y: &Yours) -> String {
    let when = crate::schedules::clock_text(y.at, &crate::schedules::rule::Local);
    let quoted = y.text.trim().lines().map(|l| format!("> {l}")).collect::<Vec<_>>().join("\n");
    format!("Your user wrote this to {to} ({when}), which passed it on to you:\n\n{quoted}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{lane, session};
    use crate::origins::Store;
    use crate::schedules::{change_runs_in, drop_runs, load_runs_in, note_run, runner, Outcome, RunRecord, Track};

    fn came(at: i64, source: Source, kind: &'static str, text: &str) -> Came {
        Came { id: format!("c{at}"), at, source, kind, sender: None, mid: false, text: text.into(), picked: None }
    }

    /// Your latest message is passed on when none is named; a named one only whole, whitespace
    /// aside, never a part of one.
    #[test]
    fn a_message_of_yours_is_picked_whole_or_your_latest() {
        let yours = vec![Yours { at: 1, text: "Hold off on the paid runs.".into() }, Yours { at: 2, text: "yes approved,\nup to $3".into() }];
        assert_eq!(pick(&yours, "").map(|y| y.at), Some(2));
        assert_eq!(pick(&yours, "  yes approved, up to $3 ").map(|y| y.at), Some(2));
        assert_eq!(pick(&yours, "Hold off on the paid runs.").map(|y| y.at), Some(1));
        assert_eq!(pick(&yours, "approved"), None, "a part of a message isn't passed on");
        assert_eq!(pick(&[], ""), None);
    }

    /// Of what came in to a session, only what's yours counts, from the last two days, and not the
    /// prompt another session started it with.
    #[test]
    fn only_what_you_wrote_a_session_is_yours() {
        let cames = [
            came(10, Source::You, "prompt", "Find out why the test stopped."),
            came(20, Source::Agent, "message", "Helper report: it needs a yes."),
            came(30, Source::Codealong, "message", "PR #12 merged."),
            came(40, Source::You, "answer", "Spend up to $3"),
            came(50, Source::You, "prompt", "yes approved"),
            came(60, Source::Itself, "task", "background task done"),
        ];
        let texts = |v: Vec<Yours>| v.into_iter().map(|y| y.text).collect::<Vec<_>>();
        assert_eq!(texts(from_record(&cames, false, 0)), ["Find out why the test stopped.", "Spend up to $3", "yes approved"]);
        // Started by another session: its first prompt is that session's.
        assert_eq!(texts(from_record(&cames, true, 0)), ["Spend up to $3", "yes approved"]);
        assert_eq!(texts(from_record(&cames, false, 45)), ["yes approved"]);
    }

    /// What you wrote a bot is what its conversation noted as yours.
    #[test]
    fn what_you_wrote_a_bot_is_its_conversations() {
        use crate::bots::voice::{Entry, Kind};
        let entries = [
            Entry { kind: Kind::You, at: 5, text: "old".into(), ..Entry::default() },
            Entry { kind: Kind::Reply, at: 6, text: "Both PRs wait on you.".into(), ..Entry::default() },
            Entry { kind: Kind::You, at: 7, text: "yes, finish both tests".into(), ..Entry::default() },
            Entry { kind: Kind::Post, at: 8, text: "Approved, it says.".into(), ..Entry::default() },
        ];
        assert_eq!(from_bot(&entries, 6), vec![Yours { at: 7, text: "yes, finish both tests".into() }]);
    }

    /// A helper of the sending session's, or of one of its helpers, gets your words; its parent or
    /// another session's helper doesn't.
    #[test]
    fn only_a_helper_of_the_sender_gets_your_words() {
        let mut helper = session("claude:claude:h1");
        helper.helper = Some(crate::model::Helper { parent: Some("claude:claude:boss".into()), ..Default::default() });
        let mut nested = session("claude:claude:h2");
        nested.helper = Some(crate::model::Helper { parent: Some("claude:claude:h1".into()), ..Default::default() });
        let mut theirs = session("claude:claude:h3");
        theirs.helper = Some(crate::model::Helper { parent: Some("claude:claude:other".into()), ..Default::default() });
        let board = Board { lanes: vec![lane("/r/app", vec![session("claude:claude:boss"), helper, nested, theirs, session("claude:claude:other")])], ..Board::default() };
        assert!(helper_of(&board, "claude:claude:boss", "claude:claude:h1"));
        assert!(helper_of(&board, "claude:claude:boss", "claude:claude:h2"));
        assert!(!helper_of(&board, "claude:claude:boss", "claude:claude:h3"));
        assert!(!helper_of(&board, "claude:claude:h1", "claude:claude:boss"));
        assert!(!helper_of(&board, "claude:claude:boss", "claude:claude:other"));
    }

    /// A session another session, a review or a schedule started has its first prompt from it, not
    /// from you; one you started has its own, though a schedule sent to it since.
    #[test]
    fn what_started_a_session_tells_whose_its_first_prompt_is() {
        let mut helper = session("claude:claude:h1");
        helper.helper = Some(crate::model::Helper { parent: Some("claude:claude:boss".into()), ..Default::default() });
        let mut review = session("claude:claude:rev");
        review.helper = Some(crate::model::Helper { pr: Some("o/r#7".into()), ..Default::default() });
        let mut started = session("claude:claude:st");
        started.origin = Some(crate::model::SessionOrigin { key: "claude:claude:boss".into(), how: OriginHow::Started });
        let scheduled = session("claude:claude:sched");
        let yours = session("claude:claude:mine");
        // Runs from before the sessions schedules start were noted by themselves.
        let run = |outcome, key: &str| RunRecord { outcome, session: Some(key.into()), ..Default::default() };
        let sent = [Outcome::Sent, Outcome::Resumed, Outcome::Queued, Outcome::Failed].map(|o| run(o, "claude:claude:mine"));
        let track = Track { runs: [run(Outcome::Started, "claude:claude:sched")].into_iter().chain(sent).collect(), ..Default::default() };
        // And one kept going since before then, whose start its later runs have pushed out.
        let kept = session("claude:claude:kept");
        let going = Track { confirmed_start: Some(kept.key.clone()), runs: vec![run(Outcome::Sent, &kept.key)], ..Default::default() };
        let runs = Runs { of: [("s-1".to_string(), track), ("s-2".to_string(), going)].into(), ..Runs::default() };
        let by_another = |s: &Session| started_by_another(&Board::default(), &runs, &Store::default(), s);
        for s in [&helper, &review, &started, &scheduled, &kept] {
            assert!(by_another(s), "{}", s.key);
        }
        assert!(!by_another(&yours));
    }

    /// A session a schedule started stays one however many times that has run since, and once it's
    /// deleted, for as long as its prompt could be passed on; one it only sent to never is.
    #[test]
    fn a_schedules_session_is_its_own_past_its_runs_and_the_schedule_itself() {
        let dir = crate::fixtures::scratch("passon-started");
        let change = |f: &dyn Fn(&mut Runs)| change_runs_in(&dir, |r| f(r)).unwrap();
        let ran = |id: &str, outcome, key: &str| {
            let record = RunRecord { at: crate::util::now_ms(), outcome, session: Some(key.into()), ..Default::default() };
            change(&|r| runner::apply_done(r, id, runner::Done { record: Some(record.clone()), ..Default::default() }));
        };
        ran("s-busy", Outcome::Started, "claude:claude:first");
        // One whose harness names it as it shows, matched to its run then.
        let at = crate::util::now_ms() - 1000;
        change(&|r| note_run(r.of.get_mut("s-busy").unwrap(), RunRecord { at, outcome: Outcome::Started, pending: Some(Default::default()), ..Default::default() }));
        change(&|r| runner::apply(r, &runner::Note::Shown { id: "s-busy".into(), run_at: at, key: "codex:codex:shown".into(), thread: false }));
        ran("s-busy", Outcome::Sent, "claude:claude:mine");
        for i in 0..40 {
            ran("s-busy", Outcome::Started, &format!("claude:claude:later{i}"));
        }
        ran("s-gone", Outcome::Started, "claude:claude:orphan");
        change(&|r| drop_runs(r, &["s-gone".to_string()].into()));
        let runs = load_runs_in(&dir).unwrap();
        assert!(!runs.of.contains_key("s-gone") && !runs.of["s-busy"].runs.iter().any(|r| r.session.as_deref() == Some("claude:claude:first")));
        let by_another = |key: &str| started_by_another(&Board::default(), &runs, &Store::default(), &session(key));
        for key in ["claude:claude:first", "codex:codex:shown", "claude:claude:orphan", "claude:claude:later39"] {
            assert!(by_another(key), "{key}");
        }
        assert!(!by_another("claude:claude:mine"));
    }

    /// A copy opens with the prompt of the session it copies, so what started that one tells whose
    /// it is, through a copy of a copy and with the first gone from the board.
    #[test]
    fn a_copys_first_prompt_is_from_what_started_the_session_it_copies() {
        let from = |key: &str, how| Some(crate::model::SessionOrigin { key: key.into(), how });
        let copy_of = |key: &str, of: &str| Session { origin: from(of, OriginHow::Fork), ..session(key) };
        let entry = |of: &str, how| crate::origins::Entry { from: of.into(), how, at: 1, helper: false, report: false, known: true };
        let mut origins = Store::default();
        // Gone from the board: a copy of the schedule's session, and one an agent started.
        origins.sessions.insert("claude:claude:copy".into(), entry("claude:claude:sched", OriginHow::Fork));
        origins.sessions.insert("claude:claude:agents".into(), entry("claude:claude:boss", OriginHow::Started));
        // A copy of itself by way of another, which ends all the same.
        origins.sessions.insert("claude:claude:round".into(), entry("claude:claude:loop", OriginHow::Fork));
        origins.sessions.insert("claude:claude:edited".into(), entry("claude:claude:sched", OriginHow::Fork));
        origins.afresh.insert("claude:claude:edited".into());
        let runs = Runs { started: [("claude:claude:sched".to_string(), 1)].into(), ..Runs::default() };
        let board = Board { lanes: vec![lane("/r/app", vec![copy_of("claude:claude:again", "claude:claude:copy"), session("claude:claude:mine")])], ..Board::default() };
        let by_another = |s: &Session| started_by_another(&board, &runs, &origins, s);
        assert!(by_another(&copy_of("claude:claude:c1", "claude:claude:sched")));
        assert!(by_another(&copy_of("claude:claude:c2", "claude:claude:again")));
        assert!(by_another(&copy_of("claude:claude:c3", "claude:claude:agents")));
        assert!(!by_another(&copy_of("claude:claude:c4", "claude:claude:mine")));
        assert!(!by_another(&copy_of("claude:claude:loop", "claude:claude:round")));
        // Forks that began on a first message of yours in place of the schedule's, and a copy of one.
        assert!(!by_another(&copy_of("claude:claude:edited", "claude:claude:sched")));
        assert!(!by_another(&copy_of("claude:claude:c5", "claude:claude:edited")));
    }

    /// The helper is told whose words they are, when they were written and to whom, quoted.
    #[test]
    fn the_helper_is_told_where_your_words_came_from() {
        let text = given_text("bot:submittal-review", &Yours { at: 1_797_990_000_000, text: "yes approved\nboth".into() });
        assert!(text.starts_with("Your user wrote this to bot:submittal-review ("), "{text}");
        assert!(text.ends_with("which passed it on to you:\n\n> yes approved\n> both"), "{text}");
    }
}
