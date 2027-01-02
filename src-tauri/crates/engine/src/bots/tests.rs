use std::collections::HashSet;

use super::*;
use crate::fixtures::{lane, session};
use crate::model::{Session, Status};
use crate::schedules::rule::tests::{ms, Fake};
use crate::schedules::runner::{self, Job, Note, Step};
use crate::schedules::{took_over, Ended, PastSession, Queued, RunRecord, Track};
use crate::util::DAY_MS;

/// A folder of its own for a test's bots.json and schedule-runs.json.
fn support(name: &str) -> crate::fixtures::Scratch {
    crate::fixtures::scratch(&format!("bots-{name}"))
}

fn bot(id: &str, slug: &str) -> Bot {
    Bot { id: id.into(), slug: slug.into(), name: format!("Bot {slug}"), prompt: "Keep watch.".into(), ..Bot::default() }
}

pub(super) fn atlas() -> Config {
    let account = crate::config::AccountCfg { name: "atlas".into(), harness: "claude".into(), home: "/Users/me/.atlas".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
    Config { accounts: vec![account], ..Config::default() }
}

#[test]
fn stopping_a_bot_asking_first_is_its_users_and_no_other_edit_is() {
    let asks = Bot { asks_first: true, ..bot("b-1", "one") };
    let not = Bot { asks_first: false, ..asks.clone() };
    assert!(lets_unasked(Some(&asks), &not));
    assert!(!lets_unasked(Some(&not), &asks) && !lets_unasked(Some(&asks), &asks) && !lets_unasked(None, &not));
}

#[test]
fn a_name_makes_a_slug_of_lowercase_letters_digits_and_dashes() {
    assert_eq!(slug_of("Security obligations"), "security-obligations");
    assert_eq!(slug_of("  Release  Captain!! "), "release-captain");
    assert_eq!(slug_of("v2 — deploys"), "v2-deploys");
    assert_eq!(slug_of("!!!"), "");
}

#[test]
fn a_bot_in_no_project_has_one_folder_for_all_its_sessions() {
    let chats = std::path::Path::new("/c/chats");
    assert_eq!(chat_folder_in(chats, "b-12ab"), chats.join("bot-12ab"));
    assert_ne!(chat_folder_in(chats, "b-12ab"), chat_folder_in(chats, "b-34cd"));
}

#[test]
fn a_bot_is_found_by_its_id_its_slug_written_either_way_or_its_name() {
    let file = File { bots: vec![Bot { name: "Security obligations".into(), ..bot("b-1", "security") }, bot("b-2", "release")] };
    for name in ["b-1", "security", "bot:security", "SECURITY", "security obligations", " Security Obligations ", "codealong://bot/security", "codealong://bot/b-1", "Codealong://Bot/bot:security/?x=1"] {
        assert_eq!(file.find(name).map(|b| b.id.as_str()), Some("b-1"), "{name}");
    }
    assert!(file.find("bot:nothing").is_none());
    assert!(file.find("codealong://bot/").is_none());
}

#[test]
fn a_bot_needs_a_name_a_slug_and_a_standing_prompt() {
    let cfg = Config::default();
    assert!(check(&bot("b-1", "security"), &cfg).is_ok());
    assert!(check(&Bot { name: " ".into(), ..bot("b-1", "security") }, &cfg).unwrap_err().contains("name"));
    assert!(check(&Bot { prompt: "".into(), ..bot("b-1", "security") }, &cfg).unwrap_err().contains("standing prompt"));
    for slug in ["", "Security", "-x", "a b", "bot:x"] {
        assert!(check(&bot("b-1", slug), &cfg).is_err(), "{slug:?}");
    }
    assert!(check(&Bot { fresh_after: "soon".into(), ..bot("b-1", "security") }, &cfg).unwrap_err().contains("soon"));
    assert!(check(&Bot { fresh_after: "".into(), ..bot("b-1", "security") }, &cfg).is_ok(), "empty is never");
    assert!(check(&Bot { account: "nobody".into(), ..bot("b-1", "security") }, &cfg).unwrap_err().contains("nobody"));
}

#[test]
fn a_new_bot_keeps_one_quiet_session_and_may_start_and_send_but_not_wake() {
    let b = Bot::default();
    assert_eq!(b.fresh_after, "", "one session, compacted as it fills, unless it's set to start afresh");
    assert!(b.heard.is_normal() && b.may.send && b.may.start && !b.may.wake && !b.paused);
}

#[test]
fn a_bot_runs_as_a_schedule_that_keeps_one_session_going_with_notes() {
    let b = Bot { folder: "/r".into(), account: "atlas".into(), model: Some("opus".into()), fresh_after: "12h".into(), heard: Heard::Quiet, paused: true, ..bot("b-1", "security") };
    let s = schedule(&b);
    assert_eq!((s.id.as_str(), s.name.as_str(), s.bot.as_deref()), ("b-1", "Bot security", Some("security")));
    assert_eq!(s.run.to, To::Thread);
    assert_eq!(s.when, When::Fired);
    assert_eq!((s.run.folder.as_str(), s.run.account.as_str(), s.run.model.as_deref(), s.run.fresh_after.as_str(), s.run.prompt.as_str()), ("/r", "atlas", Some("opus"), "12h", "Keep watch."));
    assert!(s.notes && s.quiet && s.paused && s.created_by.is_none());
    // The scheduler has them with the schedules, and nothing writes them to schedules.json.
    let all = with_bots(schedules::File { schedules: vec![Schedule { id: "s-1".into(), ..Schedule::default() }], ..schedules::File::default() }, &File { bots: vec![b] });
    assert_eq!(all.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s-1", "b-1"]);
    let written = serde_json::to_string(&all.schedules[1]).unwrap();
    assert!(!written.contains("\"bot\""), "{written}");
}

#[test]
fn saving_a_bot_names_it_once_and_refuses_another_by_the_same_name() {
    let dir = support("save");
    let cfg = Config::default();
    let saved = match apply_op_in(&dir, Op::Save { bot: Bot { name: "Security obligations".into(), prompt: "Keep the obligations.".into(), ..Bot::default() } }, None, None, &cfg, 100).unwrap() {
        OpResult::Bot(b) => b,
        other => panic!("{other:?}"),
    };
    assert!(saved.id.starts_with("b-") && saved.slug == "security-obligations" && saved.created_at == 100 && saved.created_by.is_none());
    let again = apply_op_in(&dir, Op::Save { bot: Bot { name: "security obligations".into(), prompt: "x".into(), ..Bot::default() } }, None, None, &cfg, 101);
    assert!(again.unwrap_err().to_string().contains("named"));
    let slugged = apply_op_in(&dir, Op::Save { bot: Bot { name: "Other".into(), slug: "bot:security-obligations".into(), prompt: "x".into(), ..Bot::default() } }, None, None, &cfg, 102);
    assert!(slugged.unwrap_err().to_string().contains("bot:security-obligations"));
    // Asked before a picture picked for it is kept (calls.rs `bot_op`), as a save would say it.
    let alike = Bot { name: "Other".into(), slug: "bot:security-obligations".into(), prompt: "x".into(), ..Bot::default() };
    assert!(wont_save_in(&dir, &alike, &cfg).is_some_and(|w| w.contains("bot:security-obligations")));
    assert!(wont_save_in(&dir, &Bot { name: "Other".into(), prompt: "x".into(), ..Bot::default() }, &cfg).is_none());
    assert!(wont_save_in(&dir, &Bot { name: "Other".into(), ..Bot::default() }, &cfg).is_some(), "no standing prompt");
    // An edit keeps when and by whom it was made.
    let edited = match apply_op_in(&dir, Op::Save { bot: Bot { prompt: "Keep them all.".into(), created_at: 0, ..saved.clone() } }, Some("claude:claude:x"), None, &cfg, 200).unwrap() {
        OpResult::Bot(b) => b,
        other => panic!("{other:?}"),
    };
    assert_eq!((edited.created_at, edited.updated_at, edited.created_by.as_deref(), edited.prompt.as_str()), (100, 200, None, "Keep them all."));
    let paused = apply_op_in(&dir, Op::Pause { id: "bot:security-obligations".into(), paused: true }, None, None, &cfg, 300).unwrap();
    assert!(matches!(paused, OpResult::Bot(b) if b.paused));
}

#[test]
fn an_incognito_session_writes_to_no_bot() {
    let dir = support("send-incognito");
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    let key = "claude:atlas:root";
    let board = |incognito: Option<&str>| Board { lanes: vec![crate::fixtures::lane("/r", vec![crate::model::Session { incognito: incognito.map(String::from), ..crate::fixtures::session(key) }])], ..Board::default() };
    let send = |board: Board, by: Option<&str>| apply_op_in(&dir, Op::Send { id: "security".into(), text: "Look at this.".into() }, by, Some(&board), &Config::default(), 10);
    assert_eq!(send(board(Some(key)), Some(key)).unwrap_err().to_string(), crate::incognito::OUTSIDE);
    assert!(send(board(None), Some(key)).is_ok() && send(board(Some(key)), None).is_ok(), "another session, and you");
}

#[test]
fn what_you_send_a_bot_is_yours_and_another_sessions_is_codealongs() {
    let dir = support("send");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    let yours = match apply_op_in(&dir, Op::Send { id: "security".into(), text: "  Look at the new advisory. ".into() }, None, None, &cfg, 10).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert_eq!((yours.schedule.as_str(), yours.title.as_str(), yours.text.as_str()), ("b-1", "From you", "Look at the new advisory."));
    assert!(yours.by_hand && !yours.codealong && !yours.fresh);
    let board = Board { lanes: vec![lane("/r", vec![Session { title: "Fix the login".into(), ..session("claude:claude:x") }])], ..Board::default() };
    let theirs = match apply_op_in(&dir, Op::Send { id: "b-1".into(), text: "Done with the keys.".into() }, Some("claude:claude:x"), Some(&board), &cfg, 11).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert!(theirs.codealong && theirs.by_hand);
    assert_eq!(theirs.text, "From the session “Fix the login” (claude:claude:x):\n\nDone with the keys.");
    assert!(apply_op_in(&dir, Op::Send { id: "b-1".into(), text: " ".into() }, None, None, &cfg, 12).is_err());
    let fresh = match apply_op_in(&dir, Op::Fresh { id: "b-1".into() }, None, None, &cfg, 13).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert!(fresh.fresh && fresh.by_hand);
    let runs = schedules::load_runs_in(&dir).unwrap();
    assert_eq!(runs.fired.iter().map(|f| f.id.clone()).collect::<Vec<_>>(), vec![yours.id, theirs.id, fresh.id]);
    // What you wrote goes in its conversation as it's sent; another session's doesn't.
    let log = voice::read_in(&dir, "b-1");
    assert_eq!(log.iter().map(|e| (e.kind, e.text.as_str(), e.at)).collect::<Vec<_>>(), [(voice::Kind::You, "Look at the new advisory.", 10)]);
}

/// Only a bot's current session speaks for it: what it says goes in its conversation, with what
/// it's about, and its status line is kept beside it.
#[test]
fn a_bots_session_says_something_in_its_conversation_and_sets_its_status() {
    let dir = support("say");
    let cfg = atlas();
    let of = |n: u32, current: bool| crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), n, current, ..Default::default() };
    let board = Board {
        lanes: vec![lane("/r", vec![Session { bot: Some(of(14, true)), ..session("claude:claude:now") }, Session { bot: Some(of(13, false)), ..session("claude:claude:before") }, session("claude:claude:plain")])],
        ..Board::default()
    };
    let said = match apply_op_in(&dir, Op::Say { text: " The staging keys are rotated. ".into(), about: vec!["t-1".into(), " ".into()] }, Some("claude:claude:now"), Some(&board), &cfg, 20).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    assert_eq!((said.kind, said.text.as_str(), said.session.as_str(), said.n, said.about.clone()), (voice::Kind::Post, "The staging keys are rotated.", "claude:claude:now", 14, vec!["t-1".to_string()]));
    assert_eq!(voice::read_in(&dir, "b-1"), vec![said]);
    let status = match apply_op_in(&dir, Op::Status { line: "  2 at work \n· next sweep 9:00 ".into() }, Some("claude:claude:now"), Some(&board), &cfg, 21).unwrap() {
        OpResult::Status(s) => s,
        other => panic!("{other:?}"),
    };
    assert_eq!(status.line, "2 at work · next sweep 9:00");
    assert_eq!(voice::status_in(&dir, "b-1"), Some(status));
    // Not from you, a session it had before, another session, or with nothing to say.
    for (by, text) in [(None, "Hi"), (Some("claude:claude:before"), "Hi"), (Some("claude:claude:plain"), "Hi"), (Some("claude:claude:now"), "  ")] {
        assert!(apply_op_in(&dir, Op::Say { text: text.into(), about: vec![] }, by, Some(&board), &cfg, 22).is_err(), "{by:?} {text:?}");
    }
    assert_eq!(voice::read_in(&dir, "b-1").len(), 1);
}

/// A wake this version can't read (schedules/unread.rs) is one of the bot's: named when it holds the
/// bot back, removed with it, and it keeps the bot here, as a move would leave it waking a bot that's
/// gone.
#[test]
fn a_wake_this_version_cant_read_goes_with_its_bot_and_keeps_it_here() {
    let dir = support("remove-unread");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    let other = serde_json::to_string(&Schedule { id: "s-9".into(), name: "Nightly".into(), ..Schedule::default() }).unwrap();
    std::fs::write(dir.join("schedules.json"), format!(r#"{{"schedules": [{other}, {{"id": "s-3", "name": "Later", "run": {{"to": "bot", "bot": "b-1"}}, "when": {{"kind": "someday"}}}}]}}"#)).unwrap();
    schedules::change_runs_in(&dir, |r| {
        r.of.insert("s-3".into(), Track::default());
    })
    .unwrap();
    // Its other wakes still list, for its settings on another machine; a move is refused.
    assert!(transfer::wakes(&dir, "b-1").unwrap().is_empty());
    let moving = transfer::kept_here(&dir, "b-1").unwrap_err().to_string();
    assert_eq!(moving, "Its wake “Later” can't be read by this version of Codealong: move it from a version that reads it.");
    let refused = apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: false, shown: None }, None, None, &cfg, 1).unwrap_err().to_string();
    assert!(refused.starts_with("“Later” wakes it"), "{refused}");
    // Asked about, it goes with the bot; not asked about, nothing goes.
    let unasked = apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: true, shown: Some(Vec::new()) }, None, None, &cfg, 2).unwrap_err().to_string();
    assert!(unasked.starts_with("Since you were asked, “Later” began to wake"), "{unasked}");
    assert_eq!(schedules::load_in(&dir).unwrap().unread.len(), 1);
    apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: true, shown: Some(vec!["s-3".into()]) }, None, None, &cfg, 2).unwrap();
    let file = schedules::load_in(&dir).unwrap();
    assert_eq!((file.schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), file.unread.len()), (vec!["s-9"], 0));
    assert!(schedules::load_runs_in(&dir).unwrap().of.is_empty());
    // One this version reads with the same id (it was copied by hand) that wakes nothing stays.
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    std::fs::write(dir.join("schedules.json"), format!(r#"{{"schedules": [{other}, {{"id": "s-9", "name": "Later", "run": {{"to": "bot", "bot": "b-1"}}, "when": {{"kind": "someday"}}}}]}}"#)).unwrap();
    schedules::change_runs_in(&dir, |r| {
        r.of.insert("s-9".into(), Track::default());
    })
    .unwrap();
    apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: true, shown: Some(vec!["s-9".into()]) }, None, None, &cfg, 3).unwrap();
    let file = schedules::load_in(&dir).unwrap();
    assert_eq!((file.schedules.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), file.unread.len()), (vec!["Nightly"], 0));
    assert!(schedules::load_runs_in(&dir).unwrap().of.contains_key("s-9"));
}

#[test]
fn a_bot_a_schedule_wakes_is_removed_only_once_the_schedule_is_gone() {
    let dir = support("remove");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    schedules::change_in(&dir, |f| {
        f.schedules.push(Schedule { id: "s-1".into(), name: "Weekday sweep".into(), run: schedules::Run { to: To::Bot, bot: "b-1".into(), ..schedules::Run::default() }, ..Schedule::default() });
        Ok(())
    })
    .unwrap();
    schedules::change_runs_in(&dir, |r| {
        r.of.insert("b-1".into(), Track { thread: Some("k".into()), ..Track::default() });
        r.fired.push(Fired { id: "f".into(), schedule: "b-1".into(), ..Fired::default() });
    })
    .unwrap();
    let refused = apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: false, shown: None }, None, None, &cfg, 1).unwrap_err().to_string();
    assert!(refused.contains("“Weekday sweep” wakes it") && refused.contains("--with-schedules"), "{refused}");
    // Asked to take them along (Delete bot…), they go first, with what they ran, then the bot.
    schedules::change_in(&dir, |f| {
        f.schedules.push(Schedule { id: "s-2".into(), name: "Nightly".into(), ..Schedule::default() });
        Ok(())
    })
    .unwrap();
    schedules::change_runs_in(&dir, |r| {
        r.of.insert("s-1".into(), Track::default());
    })
    .unwrap();
    // One that began to wake it since you were shown the others stops it, with nothing deleted.
    let shown = |ids: &[&str]| Some(ids.iter().map(|i| i.to_string()).collect());
    let since = apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: true, shown: shown(&[]) }, None, None, &cfg, 2).unwrap_err().to_string();
    assert!(since.contains("Since you were asked, “Weekday sweep” began to wake"), "{since}");
    assert_eq!((load_in(&dir).unwrap().bots.len(), schedules::load_in(&dir).unwrap().schedules.len()), (1, 2));
    assert!(matches!(apply_op_in(&dir, Op::Remove { id: "security".into(), with_schedules: true, shown: shown(&["s-1"]) }, None, None, &cfg, 2).unwrap(), OpResult::Removed { removed } if removed == "b-1"));
    assert!(load_in(&dir).unwrap().bots.is_empty());
    assert_eq!(schedules::load_in(&dir).unwrap().schedules.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), vec!["s-2"], "one that wakes something else stays");
    let runs = schedules::load_runs_in(&dir).unwrap();
    assert!(runs.of.is_empty() && runs.fired.is_empty());
}

#[test]
fn a_schedule_that_wakes_a_bot_names_it_by_its_id_and_runs_here_alone() {
    let dir = support("wakes");
    let cfg = Config::default();
    let z = Fake::utc();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    let mut s = Schedule { name: "Weekday sweep".into(), when: When::Fired, run: schedules::Run { to: To::Bot, bot: "bot:security".into(), prompt: "Sweep.".into(), ..schedules::Run::default() }, ..Schedule::default() };
    let saved = crate::schedules::save_in(&dir, s.clone(), None, None, &cfg, 5, &z).unwrap();
    assert_eq!(saved.run.bot, "b-1");
    s.run.bot = "nobody".into();
    assert!(crate::schedules::save_in(&dir, s.clone(), None, None, &cfg, 5, &z).unwrap_err().to_string().contains("no bot named nobody"));
    let shared = Schedule { runs_on: schedules::RunsOn::Every, run: schedules::Run { bot: "b-1".into(), ..s.run.clone() }, ..s };
    assert!(schedules::check(&shared, &cfg, 5, &z).unwrap_err().contains("this machine alone"));
}

#[test]
fn a_new_session_taking_over_puts_the_one_before_on_the_list_and_counts_on() {
    let mut t = Track::default();
    took_over(&mut t, "a", None, false, 10);
    assert_eq!((t.n, t.was.len()), (1, 0));
    (t.thread, t.thread_since) = (Some("a".into()), Some(10));
    took_over(&mut t, "a", Some(Ended::Stale), false, 15);
    assert_eq!((t.n, t.was.len()), (1, 0), "the session it has already takes nothing over");
    took_over(&mut t, "b", Some(Ended::Stale), false, 20);
    assert_eq!(t.n, 2);
    assert_eq!(t.was, vec![PastSession { key: "a".into(), n: 1, from: 10, to: 20, ended: Ended::Stale, ..Default::default() }]);
    (t.thread, t.thread_since) = (Some("b".into()), Some(20));
    for i in 0..60 {
        let key = format!("k{i}");
        took_over(&mut t, &key, None, false, 30 + i);
        (t.thread, t.thread_since) = (Some(key), Some(30 + i));
    }
    assert_eq!(t.was.len(), KEEP_PAST);
    assert_eq!(t.n, 62);
    assert_eq!(t.was.last().map(|p| (p.n, p.ended)), Some((61, Ended::Gone)));
}

#[test]
fn a_shown_start_takes_over_with_why_the_one_before_was_taken_over_from() {
    let mut runs = Runs::default();
    let pending = schedules::RunRecord { at: 50, outcome: schedules::Outcome::Started, pending: Some(schedules::Pending { lane: "/r".into(), account: "atlas".into(), at: 50 }), ends: Some(Ended::Fresh), ..Default::default() };
    runs.of.insert("b-1".into(), Track { thread: Some("old".into()), thread_since: Some(5), n: 3, runs: vec![pending], ..Track::default() });
    runner::apply(&mut runs, &Note::Shown { id: "b-1".into(), run_at: 50, key: "new".into(), thread: true });
    let t = &runs.of["b-1"];
    assert_eq!(t.thread.as_deref(), Some("new"));
    assert_eq!(t.n, 4);
    assert_eq!(t.was.iter().map(|p| (p.key.as_str(), p.n, p.ended)).collect::<Vec<_>>(), vec![("old", 3, Ended::Fresh)]);
}

#[test]
fn a_bots_sessions_are_its_own_the_latest_its_current_one() {
    let file = File { bots: vec![Bot { emoji: "🛡️".into(), ..bot("b-1", "security") }] };
    let t = Track { thread: Some("now".into()), n: 3, was: vec![PastSession { key: "one".into(), n: 1, ..Default::default() }, PastSession { key: "two".into(), n: 2, ..Default::default() }], ..Track::default() };
    let runs = Runs { of: [("b-1".to_string(), t)].into(), ..Runs::default() };
    let by = sessions(&file, &runs);
    assert_eq!(by["now"].n, 3);
    assert!(by["now"].current && !by["two"].current && by["one"].n == 1);
    assert_eq!(by["now"].emoji.as_deref(), Some("🛡️"));
    // What's sent to an earlier one of its sessions goes to the one it keeps going now.
    let (found, now) = of_session(&file, &runs, "one").unwrap();
    assert_eq!((found.id.as_str(), now.as_deref()), ("b-1", Some("now")));
    assert!(of_session(&file, &runs, "someone-else").is_none());
}

#[test]
fn what_is_sent_to_a_session_a_bot_has_gone_on_without_goes_to_the_bot() {
    let file = File { bots: vec![bot("b-1", "security")] };
    let t = Track { thread: Some("now".into()), n: 2, was: vec![PastSession { key: "one".into(), n: 1, ..Default::default() }], ..Track::default() };
    let runs = Runs { of: [("b-1".to_string(), t)].into(), ..Runs::default() };
    let unasked = || -> Result<bool> { panic!("the board isn't read for it") };
    let id = |b: Result<Option<&Bot>>| b.unwrap().map(|b| b.id.clone());
    assert_eq!(id(passes_on(&file, &runs, "one", unasked)), Some("b-1".into()), "an earlier one");
    assert_eq!(id(passes_on(&file, &runs, "now", || Ok(true))), None, "the one it keeps going, there");
    // Its last, marked done (archived sessions are off the board): the bot, which starts one.
    assert_eq!(id(passes_on(&file, &runs, "now", || Ok(false))), Some("b-1".into()));
    assert_eq!(id(passes_on(&file, &runs, "someone-else", unasked)), None);
    // A board that can't be read is said, not taken for the session gone.
    assert!(passes_on(&file, &runs, "now", || Err(anyhow::anyhow!("no board"))).is_err());
}

#[test]
fn the_session_a_bot_kept_going_is_still_its_own_once_marked_done() {
    let item = Item { bot: bot("b-1", "security"), kept: Some("now".into()), past: vec![PastSession { key: "one".into(), n: 1, ..Default::default() }], ..Item::default() };
    // As the board is published: the archived session is off it.
    let mut board = Board { lanes: vec![lane("/r", vec![Session { archived: true, ..session("now") }, session("other")])], bots: vec![item], ..Board::default() };
    crate::archived::ArchivedIndex::extract(&mut board);
    assert!(board.session("now").is_none());
    assert_eq!(had(&board, "now").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert_eq!(had(&board, "one").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert!(had(&board, "other").is_none());
    // It has gone on from both, so what's written to them goes to it.
    assert_eq!(gone_on_from(&board, "now").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert_eq!(gone_on_from(&board, "one").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert!(gone_on_from(&board, "other").is_none());
}

#[test]
fn a_bot_has_not_gone_on_from_the_session_it_keeps_going() {
    let item = Item { bot: bot("b-1", "security"), session: Some("now".into()), kept: Some("now".into()), past: vec![PastSession { key: "one".into(), n: 1, ..Default::default() }], ..Item::default() };
    let moved_past = Session { bot: Some(crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), n: 1, current: false, ..Default::default() }), ..session("one-copy") };
    let archived_copy = Session { archived: true, ..Session { bot: moved_past.bot.clone(), ..session("one-copy-archived") } };
    let mut board = Board { lanes: vec![lane("/r", vec![session("now"), moved_past, archived_copy])], bots: vec![item], ..Board::default() };
    let archived = crate::archived::ArchivedIndex::extract(&mut board);
    assert!(gone_on_from(&board, "now").is_none());
    assert_eq!(gone_on_from(&board, "one").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert_eq!(had(&board, "one-copy").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert_eq!(gone_on_from(&board, "one-copy").map(|b| b.bot.id.as_str()), Some("b-1"));
    assert_eq!(gone_on_from_in(&board, &archived, "one-copy-archived").map(|b| b.bot.id.as_str()), Some("b-1"));
    // An unarchived `kept` session on the board is still live even if `Item::session` wasn't set.
    let kept_only = Board {
        lanes: vec![lane("/r", vec![session("now")])],
        bots: vec![Item { bot: bot("b-1", "security"), kept: Some("now".into()), ..Item::default() }],
        ..Board::default()
    };
    assert!(gone_on_from(&kept_only, "now").is_none());
}

#[test]
fn an_agents_bot_is_sent_as_codealongs_and_its_sessions_are_the_bots() {
    assert_eq!(runner::sender_for(&schedule(&bot("b-1", "security")), false), crate::send::Sender::You);
    let maker = "claude:claude:maker";
    let theirs = Bot { created_by: Some(maker.into()), account: "atlas".into(), ..bot("b-2", "release") };
    assert_eq!(runner::sender_for(&schedule(&theirs), false), crate::send::Sender::Codealong);
    // Its sessions aren't its maker's, as an agent's own schedule's are.
    let board = Board { lanes: vec![lane("/r", vec![session(maker)])], github_polled: true, ..Board::default() };
    let from = |s: &Schedule| match runner::step(&board, &crate::archived::ArchivedIndex::default(), &atlas(), s, &Track::default(), "x", &[], DAY_MS) {
        Step::Start { spec } => spec.from,
        _ => panic!("no start"),
    };
    assert_eq!(from(&schedule(&theirs)), None);
    assert_eq!(from(&Schedule { bot: None, ..schedule(&theirs) }).as_deref(), Some(maker));
}

/// Only your user lets a bot wake sessions, so what's asked of an edit is whether it could before
/// and can after: turning `send` back on for one whose `wake` stayed on lets it too.
#[test]
fn letting_a_bot_wake_sessions_goes_by_what_it_can_do() {
    let with = |send: bool, wake: bool| Bot { may: May { send, start: true, wake }, ..bot("b-1", "security") };
    assert!(lets_wake(None, &with(true, true)), "a new bot that wakes");
    assert!(!lets_wake(None, &with(true, false)));
    assert!(lets_wake(Some(&with(true, false)), &with(true, true)), "wake turned on");
    assert!(lets_wake(Some(&with(false, true)), &with(true, true)), "send turned on again under a wake left on");
    assert!(!lets_wake(Some(&with(true, true)), &with(true, true)), "it could already");
    assert!(!lets_wake(Some(&with(true, true)), &with(false, true)), "turning send off");
    assert!(!lets_wake(Some(&with(true, true)), &with(true, false)), "turning wake off");
    assert!(!lets_wake(Some(&with(false, false)), &with(false, true)), "wake with no send wakes nothing");
}

#[test]
fn only_your_user_makes_a_bot_loud_or_no_longer_and_anyone_quiets_it() {
    let heard = |heard| Bot { heard, ..bot("b-1", "security") };
    let (quiet, normal, loud) = (heard(Heard::Quiet), heard(Heard::Normal), heard(Heard::Loud));
    assert!(changes_loud(None, &loud) && changes_loud(Some(&normal), &loud) && changes_loud(Some(&quiet), &loud));
    assert!(changes_loud(Some(&loud), &normal) && changes_loud(Some(&loud), &quiet), "agents take it off no more than they put it on");
    assert!(!changes_loud(None, &normal) && !changes_loud(None, &quiet) && !changes_loud(Some(&loud), &loud));
    assert!(!changes_loud(Some(&normal), &quiet) && !changes_loud(Some(&quiet), &normal));
}

#[test]
fn a_bot_never_merges_and_starts_or_sends_only_where_it_may() {
    use codealong_peer::api;
    let all = May { send: true, start: true, wake: false };
    // A refusal gives the bot the same instructions as its prompt.
    assert!(refused(api::PR_MERGE, "Security", "security", all).is_some_and(|w| w.contains(merge::GUIDANCE)));
    assert!(refused(api::PR_REVIEW, "Security", "security", all).is_some());
    assert!(refused(api::WORKTREE_REMOVE, "Security", "security", all).is_some());
    assert!(refused(api::SESSION_ARCHIVE, "Security", "security", all).is_some());
    assert!(refused(api::START, "Security", "security", all).is_none());
    assert!(refused(api::SESSION_SEND, "Security", "security", all).is_none());
    let none = May::default();
    assert!(refused(api::START, "Security", "security", none).is_some_and(|w| w.contains("codealong bot edit security --may-start")));
    assert!(refused(api::SESSION_SEND, "Security", "security", none).is_some_and(|w| w.contains("--may-send")));
    assert!(refused(api::SESSION_DONE, "Security", "security", none).is_none(), "marking its helper done is its to do");
}

#[test]
fn a_bots_session_that_has_gone_on_long_enough_is_taken_over_from_only_once_its_turn_ends() {
    let s = schedule(&Bot { account: "atlas".into(), fresh_after: "1d".into(), ..bot("b-1", "security") });
    let now = 3 * DAY_MS;
    let track = Track { thread: Some("k".into()), thread_since: Some(DAY_MS), n: 3, armed_at: 1, ..Track::default() };
    let on = |status: Status| Board { lanes: vec![lane("/r", vec![Session { status, account: "atlas".into(), ..session("k") }])], github_polled: true, ..Board::default() };
    let cfg = atlas();
    let no_arch = crate::archived::ArchivedIndex::default();
    assert!(matches!(runner::step(&on(Status::Working), &no_arch, &cfg, &s, &track, "x", &[], now), Step::Wait { key, needs_you: false } if key == "k"));
    assert!(matches!(runner::step(&on(Status::Needs), &no_arch, &cfg, &s, &track, "x", &[], now), Step::Wait { key, needs_you: true } if key == "k"));
    assert!(matches!(runner::step(&on(Status::Idle), &no_arch, &cfg, &s, &track, "x", &[], now), Step::Start { .. }));
    // Not a day on, it's sent to.
    let lately = Track { thread_since: Some(now - 1000), ..track.clone() };
    assert!(matches!(runner::step(&on(Status::Idle), &no_arch, &cfg, &s, &lately, "x", &[], now), Step::Send { key } if key == "k"));
    // A new bot's goes on for good, its harness compacting it: two days on, it's sent to.
    let kept = schedule(&Bot { account: "atlas".into(), ..bot("b-1", "security") });
    assert!(matches!(runner::step(&on(Status::Idle), &no_arch, &cfg, &kept, &track, "x", &[], now), Step::Send { key } if key == "k"));
}

#[test]
fn what_was_sent_to_a_bot_goes_in_one_run_yours_even_while_its_paused() {
    let z = Fake::utc();
    let now = ms(&z, 2026, 12, 4, 9, 0);
    let s = schedule(&bot("b-1", "security"));
    let sent = vec![
        Fired { id: "f1".into(), schedule: "b-1".into(), title: "From you".into(), text: "Hello".into(), by_hand: true, ..Fired::default() },
        Fired { id: "f2".into(), schedule: "b-1".into(), title: "Weekday sweep: 9:00".into(), text: "Sweep.".into(), codealong: true, scheduled: true, ..Fired::default() },
    ];
    let runs = Runs { of: [("b-1".to_string(), Track { armed_at: 1, ..Track::default() })].into(), fired: sent.clone(), ..Runs::default() };
    let file = schedules::File { schedules: vec![s.clone()], ..schedules::File::default() };
    let board = Board { github_polled: true, ..Board::default() };
    let (jobs, _) = runner::plan(&file, &runs, &board, &HashSet::new(), now, &z);
    match jobs.as_slice() {
        [Job::Fire { id, cause }] => {
            assert_eq!(id, "b-1");
            assert_eq!(cause.found.iter().map(|f| f.text.as_str()).collect::<Vec<_>>(), vec!["Hello", "Sweep."]);
            assert!(cause.codealong && cause.by_hand && !cause.fresh);
            assert_eq!(cause.why, "2 messages");
        }
        other => panic!("{other:?}"),
    }
    // Paused, what a schedule passed it is dropped, and what you sent goes.
    let paused = schedules::File { schedules: vec![Schedule { paused: true, ..s }], ..schedules::File::default() };
    let (jobs, notes) = runner::plan(&paused, &runs, &board, &HashSet::new(), now, &z);
    assert!(notes.contains(&Note::Dropped { fired: vec!["f2".into()] }), "{notes:?}");
    assert!(matches!(jobs.as_slice(), [Job::Fire { cause, .. }] if cause.found.len() == 1 && cause.why == "From you"));
}

/// What others send a bot you paused waits, neither sent nor dropped, while what you send it goes
/// by itself; resumed, it gets all that waited in one run. A schedule's run you asked for with Run
/// now is yours, whoever made the schedule.
#[test]
fn what_others_send_a_paused_bot_waits_until_its_resumed() {
    let z = Fake::utc();
    let now = ms(&z, 2026, 12, 4, 9, 0);
    let dir = support("pause-holds");
    let paused = Bot { paused: true, ..bot("b-1", "security") };
    change_in(&dir, |f| {
        f.bots.push(paused.clone());
        Ok(())
    })
    .unwrap();
    // A helper's report, another session's message and Codealong's own.
    let sent = hold_in(&dir, &paused, " The checks failed. ", 5).unwrap();
    assert!(sent.to_bot && sent.message == "Bot security is paused, so this waits until its user resumes it.", "{sent:?}");
    send_in(&dir, &paused, "The build is green.", Some("claude:a:x"), None, 6).unwrap();
    // An agent on a linked machine is told so too.
    assert_eq!((sent_words(&paused), sent_words(&Bot { paused: false, ..paused.clone() })), (sent.message, "Sent to Bot security.".to_string()));
    schedules::change_runs_in(&dir, |r| {
        r.of.insert("b-1".into(), Track { armed_at: 1, ..Track::default() });
    })
    .unwrap();
    let board = Board { github_polled: true, ..Board::default() };
    let plan = |bot: &Bot| {
        let file = schedules::File { schedules: vec![schedule(bot)], ..schedules::File::default() };
        runner::plan(&file, &schedules::load_runs_in(&dir).unwrap(), &board, &HashSet::new(), now, &z)
    };
    let (jobs, notes) = plan(&paused);
    assert!(jobs.is_empty() && !notes.iter().any(|n| matches!(n, Note::Dropped { .. })), "{jobs:?} {notes:?}");
    // Yours goes, and only yours.
    send_in(&dir, &paused, "How is it going?", None, None, 7).unwrap();
    let texts = |jobs: &[Job]| match jobs {
        [Job::Fire { cause, .. }] => cause.found.iter().map(|f| f.text.clone()).collect::<Vec<_>>(),
        other => panic!("{other:?}"),
    };
    let (jobs, notes) = plan(&paused);
    assert_eq!(texts(&jobs), ["How is it going?"]);
    assert!(!notes.iter().any(|n| matches!(n, Note::Dropped { .. })), "{notes:?}");
    // Run now on a schedule an agent made.
    let by_hand = Fired { id: "f-run".into(), schedule: "b-1".into(), text: "Sweep.".into(), by_hand: true, codealong: true, scheduled: true, ..Fired::default() };
    schedules::change_runs_in(&dir, |r| r.fired.push(by_hand)).unwrap();
    assert_eq!(texts(&plan(&paused).0), ["How is it going?", "Sweep."]);
    // Resumed, it gets everything.
    let (jobs, _) = plan(&Bot { paused: false, ..paused.clone() });
    assert_eq!(texts(&jobs), ["The checks failed.", "From another session:\n\nThe build is green.", "How is it going?", "Sweep."]);
}

#[test]
fn the_windows_have_each_bot_with_its_sessions_triggers_and_what_waits() {
    let z = Fake::utc();
    let now = ms(&z, 2026, 12, 4, 9, 0);
    let bots = File { bots: vec![bot("b-1", "security")] };
    let trigger = Schedule { id: "s-1".into(), name: "Weekday sweep".into(), when: When::Time { rule: "weekdays 9:00".into() }, run: schedules::Run { to: To::Bot, bot: "b-1".into(), ..schedules::Run::default() }, ..Schedule::default() };
    let other = Schedule { id: "s-2".into(), ..Schedule::default() };
    let file = schedules::File { schedules: vec![trigger, other], ..schedules::File::default() };
    let t = Track { thread: Some("k".into()), thread_since: Some(now - 60_000), n: 2, was: vec![PastSession { key: "a".into(), n: 1, ..Default::default() }], queued: Some(Queued { messages: vec!["one".into(), "two".into()], ..Queued::default() }), ..Track::default() };
    let runs = Runs { of: [("b-1".to_string(), t)].into(), fired: vec![Fired { schedule: "b-1".into(), ..Fired::default() }, Fired { schedule: "b-1".into(), fresh: true, ..Fired::default() }], ..Runs::default() };
    let board = Board { lanes: vec![lane("/r", vec![session("k")])], ..Board::default() };
    let items = items(&bots, &file, &runs, &board, &Config::default(), now, &z);
    let item = &items[0];
    assert_eq!(item.session.as_deref(), Some("k"));
    assert_eq!(item.kept.as_deref(), Some("k"));
    assert_eq!((item.n, item.since), (2, Some(now - 60_000)));
    assert_eq!(item.triggers, vec!["s-1".to_string()]);
    assert_eq!(item.waiting, 3, "two waiting for its turn, one asked of it, and a start afresh isn't a message");
    assert_eq!(item.past.iter().map(|p| p.key.as_str()).collect::<Vec<_>>(), vec!["a"]);
    assert!(item.next_at.is_some_and(|at| at > now));
    assert!(std::path::Path::new(&item.notes).ends_with(std::path::Path::new("b-1").join("notes.md")), "{}", item.notes);
}

/// What was sent to a bot of a boundary group, waiting for its session, is cut for a reader the
/// group keeps out: how many wait, and why each came, stay.
#[test]
fn what_waits_for_a_bot_inside_a_boundary_is_cut_for_a_reader_outside() {
    use crate::config::{BoundaryCfg, GroupMemberCfg, RoutingGroupCfg};
    let mut cfg = Config::default();
    let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
    cfg.boundaries = vec![BoundaryCfg { name: "authorized".into(), accounts: vec!["claude-work".into()], ..BoundaryCfg::default() }];
    cfg.routing.groups = vec![RoutingGroupCfg { name: "authorized".into(), members: vec![member("claude-work")], ..RoutingGroupCfg::default() }];
    let queued = schedules::Queued { at: 1, why: vec!["Its helpers".into()], messages: vec!["The key is in vault/prod.".into()], ..schedules::Queued::default() };
    let status = voice::StatusLine { line: "3 wait on you · the auth migration at risk".into(), at: 1, session: "k".into() };
    let ask = voice::OpenAsk {
        id: "ask-1".into(),
        at: 2,
        questions: vec![codealong_peer::api::Question { question: "Rotate the prod key now?".into(), header: None, options: vec![], multi_select: false, form: None }],
        ..Default::default()
    };
    let item = |account: &str| Item { bot: Bot { id: "b-1".into(), account: account.into(), ..Bot::default() }, waiting: 1, queued: Some(queued.clone()), status: Some(status.clone()), asks: vec![ask.clone()], ..Item::default() };
    let outside = crate::boundary::Reader { account: "claude".into(), qualifies: true };
    let inside = crate::boundary::Reader { account: "claude-work".into(), qualifies: true };
    let mut items = vec![item("authorized"), item("claude-work"), item("claude")];
    veil(&cfg, Some(&outside), &mut items);
    for i in &items[..2] {
        let q = i.queued.as_ref().unwrap();
        assert!(q.messages.is_empty() && q.why == ["Its helpers"] && i.waiting == 1, "{q:?}");
        assert!(i.status.is_none() && i.asks.is_empty(), "what it's at, and what it asks");
    }
    assert!(items[2].status.is_some() && !items[2].asks.is_empty());
    assert_eq!(items[2].queued.as_ref().unwrap().messages.len(), 1, "a bot outside every boundary keeps its");
    let mut items = vec![item("authorized")];
    veil(&cfg, Some(&inside), &mut items);
    assert_eq!(items[0].queued.as_ref().unwrap().messages.len(), 1, "a reader inside reads it");
    assert!(items[0].status.is_some() && !items[0].asks.is_empty());
    veil(&cfg, None, &mut items);
    assert_eq!(items[0].queued.as_ref().unwrap().messages.len(), 1, "your own terminal reads it");
    // An Auto bot (no account) whose session ran inside the boundary: by its sessions' accounts.
    let on = |status_by: &str, keeps: Option<&str>| Item { status: Some(voice::StatusLine { session: status_by.into(), ..status.clone() }), session: keeps.map(str::to_string), kept: keeps.map(str::to_string), ..item("") };
    let mut items = vec![on("claude:claude-work:s1", Some("claude:claude-work:s1")), on("claude:claude:s2", Some("claude:claude-work:s3")), on("claude:claude:s4", Some("claude:claude:s4"))];
    veil(&cfg, Some(&outside), &mut items);
    for i in &items[..2] {
        assert!(i.status.is_none() && i.asks.is_empty() && i.queued.as_ref().unwrap().messages.is_empty(), "an Auto bot's, written inside");
    }
    assert!(items[2].status.is_some() && !items[2].asks.is_empty(), "an Auto bot's, written outside every boundary");
    let mut items = vec![on("claude:claude-work:s1", Some("claude:claude-work:s1"))];
    veil(&cfg, Some(&inside), &mut items);
    assert!(items[0].status.is_some() && !items[0].asks.is_empty(), "a reader inside reads an Auto bot's");
    // Taken over by a session outside every group, which set its status: what the session before
    // asked, inside one, is still an open question; and a session it had inside one before
    // shows in none of what it says now.
    let asked = voice::OpenAsk { session: "claude:claude-work:s1".into(), ..ask.clone() };
    let past = vec![PastSession { key: "claude:claude-work:s0".into(), n: 1, ..Default::default() }];
    let mut items = vec![Item { asks: vec![asked], ..on("claude:claude:s2", Some("claude:claude:s2")) }, Item { past, ..on("claude:claude:s2", Some("claude:claude:s2")) }];
    veil(&cfg, Some(&outside), &mut items);
    assert!(items.iter().all(|i| i.status.is_none() && i.asks.is_empty()), "{items:?}");
    // Attached helpers inside a boundary are veiled for an outside reader, even on an open bot.
    let mut attached_items = vec![
        Item { attached: vec!["claude:claude-work:h1".into()], ..item("authorized") },
        Item { attached: vec!["claude:claude-work:h1".into(), "claude:claude:h2".into()], ..item("claude") },
    ];
    veil(&cfg, Some(&outside), &mut attached_items);
    assert!(attached_items[0].attached.is_empty());
    assert_eq!(attached_items[1].attached, vec!["claude:claude:h2"]);
}


/// What a bot's sessions kept watch over is each session's (`watched_of`): the one it keeps going
/// and those before, noted once each, a session to come included; and deleting the bot keeps it
/// theirs.
#[test]
fn a_bots_sessions_keep_what_they_kept_watch_over_even_once_the_bot_is_gone() {
    let mut runs = crate::schedules::Runs::default();
    let t = runs.of.entry("b-1".into()).or_default();
    (t.thread, t.watched) = (Some("now".into()), vec![Some("Docs".into())]);
    t.was = vec![PastSession { key: "then".into(), n: 1, watched: vec![Some("Web".into()), None], ..Default::default() }];
    let of = watched_of(&runs);
    assert_eq!((of["now"].clone(), of["then"].clone()), (vec![Some("Docs".to_string())], vec![Some("Web".to_string()), None]));
    crate::schedules::watched(&mut runs, "b-1", &crate::schedules::orchestrate::Orchestrates::of(Some("Docs")));
    assert_eq!(runs.of["b-1"].watched.len(), 1, "noted once");
    // A bot with no session yet: the one it starts has it.
    crate::schedules::watched(&mut runs, "b-2", &crate::schedules::orchestrate::Orchestrates::of(Some("Docs")));
    assert_eq!(runs.of["b-2"].watched, vec![Some("Docs".to_string())]);

    // Deleted, its sessions keep it.
    let dir = support("watched-kept");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.push(Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), prompt: "x".into(), ..Default::default() });
        Ok(())
    })
    .unwrap();
    crate::schedules::change_runs_in(&dir, |r| *r = runs.clone()).unwrap();
    apply_op_in(&dir, Op::Remove { id: "b-1".into(), with_schedules: false, shown: None }, None, None, &cfg, 1).unwrap();
    let after = crate::schedules::load_runs_in(&dir).unwrap();
    assert!(!after.of.contains_key("b-1"));
    let of = watched_of(&after);
    assert_eq!((of["now"].clone(), of["then"].clone()), (vec![Some("Docs".to_string())], vec![Some("Web".to_string()), None]));
    // Its session goes with it, to be marked done once its turn is over (runner.rs `leaving`);
    // the one before it was marked done as "now" took over.
    assert_eq!(after.leaving, vec![Leaving { key: "now".into(), at: 1, ..Leaving::default() }]);
}

/// Deleted while its next session is starting, one its harness doesn't name as it starts, a bot's
/// start goes with it as its session does, to be found once it shows (runner.rs `leaving`).
#[test]
fn a_bot_deleted_while_its_next_session_starts_takes_that_one_too() {
    let dir = support("remove-starting");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.push(Bot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), prompt: "x".into(), ..Default::default() });
        Ok(())
    })
    .unwrap();
    let pending = crate::schedules::Pending { lane: "/r".into(), account: "codex".into(), at: 5 };
    crate::schedules::change_runs_in(&dir, |r| {
        let t = r.of.entry("b-1".into()).or_default();
        t.thread = Some("old".into());
        t.runs = vec![RunRecord { at: 5, pending: Some(pending.clone()), ..Default::default() }];
    })
    .unwrap();
    apply_op_in(&dir, Op::Remove { id: "b-1".into(), with_schedules: false, shown: None }, None, None, &cfg, 7).unwrap();
    let after = crate::schedules::load_runs_in(&dir).unwrap();
    assert_eq!(after.leaving, vec![Leaving { key: "old".into(), at: 7, ..Leaving::default() }, Leaving { pending: Some(pending), at: 7, ..Leaving::default() }]);
}

/// A bot given its id before it's saved gets one no bot has: one taken would make its save an edit
/// of that bot.
#[test]
fn a_new_bot_is_given_an_id_no_bot_has() {
    let file = File { bots: vec![Bot { id: "b-1".into(), ..Default::default() }], ..Default::default() };
    let mut made = ["b-1", "b-1", "b-2"].into_iter().map(String::from);
    assert_eq!(unused_id(&file, || made.next().unwrap()), "b-2");
    assert!(unused_id(&file, new_id).starts_with("b-"));
}

/// A bot's session says its bot's status line as what it's doing, unless it waits on you; nor does
/// another session, or a visitor's copy of it in another worktree.
#[test]
fn a_bots_session_says_its_status_line_unless_it_waits_on_you() {
    let status = voice::StatusLine { line: "2 at work · 1 asks you".into(), at: 1, session: "claude:claude:k".into() };
    let item = Item { session: Some("k".into()), status: Some(status), ..Item::default() };
    let own = |st: Status| Session { status: st, detail: Some("Bash · `npm test`".into()), ..session("k") };
    let visitor = Session { visitor: Some("worked in it".into()), ..own(Status::Working) };
    let mut lanes = vec![lane("/r/a", vec![own(Status::Working), Session { detail: Some("Its own".into()), ..session("other") }]), lane("/r/b", vec![visitor])];
    mark_status(&mut lanes, std::slice::from_ref(&item));
    assert_eq!(lanes[0].sessions[0].detail.as_deref(), Some("2 at work · 1 asks you"));
    assert_eq!(lanes[0].sessions[1].detail.as_deref(), Some("Its own"));
    assert_eq!(lanes[1].sessions[0].detail.as_deref(), Some("Bash · `npm test`"), "a visitor's copy");
    for st in [Status::Needs, Status::Error] {
        let mut waits = vec![lane("/r/a", vec![own(st)])];
        mark_status(&mut waits, std::slice::from_ref(&item));
        assert_eq!(waits[0].sessions[0].detail.as_deref(), Some("Bash · `npm test`"), "{st:?}: what it waits on you for");
    }
    let blank = Item { status: Some(voice::StatusLine { line: "  ".into(), ..voice::StatusLine::default() }), ..item };
    let mut lanes = vec![lane("/r/a", vec![own(Status::Idle)])];
    mark_status(&mut lanes, &[blank]);
    assert_eq!(lanes[0].sessions[0].detail.as_deref(), Some("Bash · `npm test`"));
}

/// A bot's session now has the bot's own tools, numbered as the bot counts it, as its agent reads
/// it again; one taken over from, and any other session, has none.
#[test]
fn a_bots_session_now_has_its_tools_as_its_agent_reads_it_again() {
    let file = File { bots: vec![bot("b-sec", "security")] };
    let mut runs = Runs::default();
    let t = runs.of.entry("b-sec".into()).or_default();
    (t.thread, t.n) = (Some("claude:claude:now".into()), 14);
    t.was.push(PastSession { key: "claude:claude:before".into(), n: 13, ..PastSession::default() });
    assert_eq!(tools::tools_in(&file, &runs, "claude:claude:now"), Some(tools::BotTools { bot: "b-sec".into(), n: 14, asks_first: false }));
    assert_eq!(tools::tools_in(&file, &runs, "claude:claude:before"), None);
    assert_eq!(tools::tools_in(&file, &runs, "claude:claude:other"), None);
}

/// The number a bot's next session is started with, which its tools and its prompt say, is the
/// one it has once it shows and takes over.
#[test]
fn a_bots_next_session_is_started_with_the_number_it_takes_over_with() {
    let mut t = Track::default();
    for (i, key) in ["a", "b", "c"].iter().enumerate() {
        let next = schedules::next_n(&t);
        took_over(&mut t, key, None, false, 10 + i as i64);
        assert_eq!(t.n, next, "{key}");
        (t.thread, t.thread_since) = (Some((*key).into()), Some(10 + i as i64));
    }
    assert_eq!(schedules::next_n(&t), 4);
    // Its session gone (marked done), the next goes on from the last it had.
    t.was.push(PastSession { key: "c".into(), n: 3, ..PastSession::default() });
    t.thread = None;
    let next = schedules::next_n(&t);
    took_over(&mut t, "d", None, false, 20);
    assert_eq!((next, t.n), (4, 4));
}

/// A bot's session asks you one or more questions; several asks can stay open concurrently,
/// normal chat messages leave open asks open, answering closes only the targeted ask and formats
/// the picks back to the bot, and dismissing closes it (sending a quiet FYI when done by you, and
/// no self-wake when withdrawn by the bot).
#[test]
fn a_bots_session_asks_you_and_your_answer_goes_to_it_with_the_question() {
    let dir = support("ask");
    let cfg = atlas();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "security"));
        Ok(())
    })
    .unwrap();
    let of = |n: u32, current: bool| crate::model::SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), n, current, ..Default::default() };
    let board = Board {
        lanes: vec![lane("/r", vec![Session { bot: Some(of(14, true)), ..session("claude:claude:now") }, Session { bot: Some(of(13, false)), ..session("claude:claude:before") }, session("claude:claude:plain")])],
        ..Board::default()
    };
    let ask = |question: &str, by: &str| {
        apply_op_in(
            &dir,
            Op::Ask { title: String::new(), text: String::new(), question: question.into(), choices: vec!["Upgrade now".into(), " ".into(), "Pin v4".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] },
            Some(by),
            Some(&board),
            &cfg,
            20,
        )
    };
    let asked = match ask(" Upgrade to v5 now, or pin v4? ", "claude:claude:now").unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    assert!(asked.id.starts_with("ask-"));
    assert_eq!((asked.kind, asked.questions.len(), asked.questions[0].question.as_str(), asked.questions[0].options.len(), asked.n), (voice::Kind::Ask, 1, "Upgrade to v5 now, or pin v4?", 2, 14));
    assert!(asked.speaks());
    let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
    assert_eq!(open.len(), 1);
    assert_eq!((open[0].id.as_str(), open[0].at, open[0].questions[0].question.as_str(), open[0].questions[0].options.len()), (asked.id.as_str(), 20, "Upgrade to v5 now, or pin v4?", 2));
    assert!(ask("Hi?", "claude:claude:before").is_err() && ask("Hi?", "claude:claude:plain").is_err() && ask("  ", "claude:claude:now").is_err());

    // A normal clarifying chat message from you does NOT close an ID-keyed open ask.
    voice::heard_in(&dir, "b-1", "", 0, "What changed in v5?", 25).unwrap();
    assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 1, "normal chat keeps open ask open");

    let answer = |text: &str, ask_id: Option<&str>, at: i64, by: Option<&str>| {
        apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: ask_id.map(str::to_string), at, answers: BTreeMap::new(), text: text.into() }, by, Some(&board), &cfg, 30)
    };
    assert!(answer("Pin v4", Some(&asked.id), 20, Some("claude:claude:plain")).is_err(), "another session's");
    assert!(answer("Pin v4", Some("ask-nope"), 0, None).is_err(), "a question it didn't ask");
    assert!(answer("  ", Some(&asked.id), 20, None).is_err());
    let sent = match answer(" Pin v4 ", Some(&asked.id), 20, None).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert_eq!((sent.text.as_str(), sent.codealong, sent.by_hand), (format!("Your user answered your question “Upgrade to v5 now, or pin v4?” ({}):\n\nPin v4", asked.id).as_str(), false, true));
    let log = voice::read_in(&dir, "b-1");
    assert_eq!(log.last().map(|e| (e.kind, e.text.as_str(), e.reply_to.as_deref(), e.at)), Some((voice::Kind::You, "Pin v4", Some(asked.id.as_str()), 30)));
    assert!(voice::open_asks(&log).is_empty(), "answered");
    assert!(answer("Upgrade now", Some(&asked.id), 20, None).is_err(), "answered already");

    // Several concurrent asks (including a multi-question ask) stay open together, oldest first.
    let q_multi = vec![
        codealong_peer::api::Question {
            question: "Apply cap at 8?".into(),
            header: Some("Worker cap".into()),
            options: vec![
                codealong_peer::api::Choice { label: "Apply now".into(), description: Some("Two-line change".into()), recommended: true, preview: None },
                codealong_peer::api::Choice { label: "Leave".into(), description: None, recommended: false, preview: None },
            ],
            multi_select: false,
            form: None,
        },
        codealong_peer::api::Question {
            question: "Push both UI fixes?".into(),
            header: Some("UI fixes".into()),
            options: vec![codealong_peer::api::Choice { label: "Push both".into(), description: None, recommended: true, preview: None }],
            multi_select: false,
            form: None,
        },
    ];
    // Multi-question ask without a title is rejected.
    assert!(apply_op_in(&dir, Op::Ask { title: "".into(), text: "".into(), question: "".into(), choices: vec![], questions: q_multi.clone(), about: vec![], merge: None, archive: None, helpers: vec![] }, Some("claude:claude:now"), Some(&board), &cfg, 40).is_err());
    let ask_a = match apply_op_in(&dir, Op::Ask { title: "Low disk".into(), text: "".into(), question: "Clear Nx cache?".into(), choices: vec!["Clear".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] }, Some("claude:claude:now"), Some(&board), &cfg, 40).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    let ask_b = match apply_op_in(&dir, Op::Ask { title: "Log triage".into(), text: "From morning run.".into(), question: "".into(), choices: vec![], questions: q_multi, about: vec!["claude:claude:h1".into()], merge: None, archive: None, helpers: vec![] }, Some("claude:claude:now"), Some(&board), &cfg, 41).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    let open = voice::open_asks(&voice::read_in(&dir, "b-1"));
    assert_eq!(open.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec![ask_a.id.as_str(), ask_b.id.as_str()], "oldest first, neither supersedes the other");
    // Incomplete multi-question answer (blank second question) is rejected and leaves the ask open.
    let mut partial = BTreeMap::new();
    partial.insert("Apply cap at 8?".into(), vec!["Apply now".into()]);
    assert!(apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: Some(ask_b.id.clone()), at: 0, answers: partial, text: String::new() }, None, Some(&board), &cfg, 49).is_err(), "incomplete multi-question answer");
    assert!(apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: Some(ask_b.id.clone()), at: 0, answers: BTreeMap::new(), text: "Apply now".into() }, None, Some(&board), &cfg, 49).is_err(), "plain text cannot close a multi-question ask");
    assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 2, "ask_b stays open after rejected partial answer");

    // Answer ask_b with structured answers; ask_a stays open.
    let mut ans = BTreeMap::new();
    ans.insert("Apply cap at 8?".into(), vec!["Apply now".into()]);
    ans.insert("Push both UI fixes?".into(), vec!["Push both".into()]);
    let sent_b = match apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: Some(ask_b.id.clone()), at: 0, answers: ans, text: String::new() }, None, Some(&board), &cfg, 50).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert!(sent_b.text.contains("- Worker cap: Apply now\n- UI fixes: Push both"), "{}", sent_b.text);
    assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), vec![ask_a.id.as_str()], "only answered ask closed");

    // Dismissing ask_a as the user closes it and posts a quiet codealong FYI (no Kind::You).
    let dismissed = match apply_op_in(&dir, Op::DismissAsk { id: "b-1".into(), ask_id: Some(ask_a.id.clone()), at: 0, reason: "Cleared manually".into() }, None, Some(&board), &cfg, 55).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    assert_eq!((dismissed.kind, dismissed.reply_to.as_deref()), (voice::Kind::Dismiss, Some(ask_a.id.as_str())));
    assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty());
    let queued = crate::schedules::load_runs_in(&dir).unwrap().fired;
    assert!(queued.iter().any(|f| f.codealong && !f.by_hand && f.text.contains("dismissed your ask") && f.text.contains("Cleared manually")));

    // A bot can withdraw its own open ask (both unnamed and naming itself) without queueing a
    // self-wake; another session naming the bot is rejected and cannot spoof a user dismissal.
    let ask_c = match apply_op_in(&dir, Op::Ask { title: "#alerts".into(), text: "".into(), question: "Post?".into(), choices: vec!["Post".into()], questions: vec![], about: vec![], merge: None, archive: None, helpers: vec![] }, Some("claude:claude:now"), Some(&board), &cfg, 60).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    let fired_before = crate::schedules::load_runs_in(&dir).unwrap().fired.len();
    assert!(apply_op_in(&dir, Op::DismissAsk { id: "security".into(), ask_id: Some(ask_c.id.clone()), at: 0, reason: "Spoofed".into() }, Some("claude:claude:plain"), Some(&board), &cfg, 60).is_err(), "another session naming the bot cannot dismiss");
    assert_eq!(voice::open_asks(&voice::read_in(&dir, "b-1")).len(), 1, "rejected dismissal leaves ask open");
    assert!(apply_op_in(&dir, Op::DismissAsk { id: "security".into(), ask_id: Some(ask_c.id.clone()), at: 0, reason: "Auto-resolved".into() }, Some("claude:claude:now"), Some(&board), &cfg, 61).is_ok(), "bot's own session may withdraw by name");
    assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty());
    assert_eq!(crate::schedules::load_runs_in(&dir).unwrap().fired.len(), fired_before, "bot self-dismiss posts no self-wake");

    // visible_asks_in applies boundary veiling to authorized vs outside readers.
    let bdir = support("asks-veil");
    let mut bcfg = Config::default();
    bcfg.boundaries = vec![crate::config::BoundaryCfg {
        name: "authorized".into(),
        accounts: vec!["claude-work".into()],
        ..Default::default()
    }];
    bcfg.routing.groups = vec![crate::config::RoutingGroupCfg {
        name: "authorized".into(),
        members: vec![crate::config::GroupMemberCfg { account: "claude-work".into(), model: String::new(), effort: String::new() }],
        ..Default::default()
    }];
    change_in(&bdir, |f| {
        f.bots.push(Bot { id: "b-sec".into(), slug: "sec".into(), name: "Sec".into(), account: "authorized".into(), ..Bot::default() });
        Ok(())
    })
    .unwrap();
    voice::append_in(
        &bdir,
        "b-sec",
        &[voice::Entry {
            kind: voice::Kind::Ask,
            at: 100,
            id: "ask-secret".into(),
            title: "Rotate prod key".into(),
            questions: vec![codealong_peer::api::Question { question: "Rotate now?".into(), header: None, options: vec![], multi_select: false, form: None }],
            about: vec!["claude:claude-work:h1".into()],
            ..Default::default()
        }],
    )
    .unwrap();
    let inside = crate::boundary::Reader { account: "claude-work".into(), qualifies: true };
    let outside = crate::boundary::Reader { account: "claude".into(), qualifies: true };
    let unqual = crate::boundary::Reader { account: "claude-work".into(), qualifies: false };
    assert_eq!(visible_asks_in(&bdir, &bcfg, None, "b-sec").unwrap().len(), 1, "user terminal reads it");
    assert_eq!(visible_asks_in(&bdir, &bcfg, Some(&inside), "b-sec").unwrap().len(), 1, "authorized reader inside boundary reads it");
    assert!(visible_asks_in(&bdir, &bcfg, Some(&outside), "b-sec").unwrap().is_empty(), "reader outside boundary is veiled");
    assert!(visible_asks_in(&bdir, &bcfg, Some(&unqual), "b-sec").unwrap().is_empty(), "unqualified reader is veiled");

    // What it keeps in its folder, its notes among it, goes by the same boundary.
    let notes = |bot: &Bot, reader: Option<&crate::boundary::Reader>, me: Option<&str>| may_read_folder_in(&bdir, &bcfg, reader, me, bot).unwrap();
    let sec = load_in(&bdir).unwrap().bots[0].clone();
    assert!(notes(&sec, None, None) && notes(&sec, Some(&inside), Some("claude:claude-work:s1")));
    assert!(!notes(&sec, Some(&outside), Some("claude:claude:s1")) && !notes(&sec, Some(&unqual), None));
    // An Auto bot that ran inside once keeps what it wrote then, but its own session now, outside,
    // goes on from it.
    let auto = Bot { id: "b-auto".into(), slug: "auto".into(), ..Bot::default() };
    assert!(notes(&auto, Some(&outside), Some("claude:claude:s1")), "one that has run nowhere yet");
    crate::schedules::change_runs_in(&bdir, |r| {
        let t = r.of.entry(auto.id.clone()).or_default();
        t.was.push(crate::schedules::PastSession { key: "claude:claude-work:s0".into(), n: 1, ..Default::default() });
        t.thread = Some("claude:claude:s2".into());
    })
    .unwrap();
    assert!(!notes(&auto, Some(&outside), Some("claude:claude:s1")));
    assert!(notes(&auto, Some(&outside), Some("claude:claude:s2")));
    // One whose session inside is in none of its past sessions any more, only in what it asked then,
    // answered since.
    let moved = Bot { id: "b-moved".into(), slug: "moved".into(), ..Bot::default() };
    crate::schedules::change_runs_in(&bdir, |r| r.of.entry(moved.id.clone()).or_default().thread = Some("claude:claude:s4".into())).unwrap();
    assert!(notes(&moved, Some(&outside), Some("claude:claude:s1")));
    let asked = voice::Entry { kind: voice::Kind::Ask, at: 100, session: "claude:claude-work:s3".into(), text: "Rotate now?".into(), choices: vec!["Yes".into()], ..Default::default() };
    let answered = voice::Entry { kind: voice::Kind::You, at: 101, session: "claude:claude:s4".into(), text: "Yes".into(), ..Default::default() };
    voice::append_in(&bdir, &moved.id, &[asked, answered]).unwrap();
    assert!(!notes(&moved, Some(&outside), Some("claude:claude:s1")));
    assert!(notes(&moved, Some(&outside), Some("claude:claude:s4")) && notes(&moved, Some(&inside), None));

    // Legacy asks (written without an id) keep legacy semantics and remain answerable by `at`.
    voice::append_in(&dir, "b-1", &[voice::Entry { kind: voice::Kind::Ask, at: 70, text: "Legacy question?".into(), choices: vec!["Yes".into()], ..Default::default() }]).unwrap();
    let legacy = voice::open_asks(&voice::read_in(&dir, "b-1"));
    assert_eq!(legacy.len(), 1);
    assert_eq!((legacy[0].id.as_str(), legacy[0].questions[0].question.as_str()), ("", "Legacy question?"));
    assert!(apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: None, at: 70, answers: BTreeMap::new(), text: "Yes".into() }, None, Some(&board), &cfg, 71).is_ok());
    assert!(voice::open_asks(&voice::read_in(&dir, "b-1")).is_empty());
}

#[test]
fn check_attach_enforces_eligibility_and_boundaries_and_posts_handoff() {
    let dir = crate::fixtures::scratch("bots-attach");
    let cfg: Config = toml::from_str(
        r#"
[[accounts]]
name = "claude"
harness = "claude"
home = "/tmp/c"
[[accounts]]
name = "work"
harness = "codex"
home = "/tmp/w"
[[boundaries]]
name = "Work"
accounts = ["work"]
"#,
    )
    .unwrap();
    let bot_item = Item {
        bot: Bot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), account: "claude".into(), may: May { send: false, start: true, wake: false }, ..Bot::default() },
        session: Some("claude:claude:bot1".into()),
        ..Item::default()
    };
    let mut s_ok = session("claude:claude:fix");
    s_ok.title = "Fix flaky build".into();
    s_ok.branch = Some("fix-build".into());
    let mut s_archived = session("claude:claude:arch");
    s_archived.archived = true;
    let mut s_headless = session("claude:claude:run");
    s_headless.headless = true;
    let mut s_bot = session("claude:claude:bot1");
    s_bot.bot = Some(crate::model::SessionBot { id: "b-1".into(), slug: "sec".into(), name: "Security".into(), n: 1, current: true, ..Default::default() });
    let mut s_bounded = session("codex:work:secret");
    s_bounded.account = "work".into();
    let mut l_local = lane("/r/app", vec![s_ok.clone(), s_archived, s_headless, s_bot, s_bounded]);
    l_local.callsign = "codealong-fix".into();
    let mut l_remote = lane("/r/other", vec![session("claude:claude:away")]);
    l_remote.device = Some(crate::model::DeviceTag { name: "Mini".into(), short: "mini".into(), color: "teal".into(), online: true, last_seen: None });

    let board = Board { lanes: vec![l_local.clone(), l_remote], bots: vec![bot_item.clone()], ..Board::default() };
    assert_eq!(check_attach(&board, &cfg, "bot:sec", "claude:claude:fix", 100).unwrap().3, Vec::<String>::new());
    assert!(check_attach(&board, &cfg, "nope", "claude:claude:fix", 100).is_err());
    assert!(check_attach(&board, &cfg, "sec", "claude:claude:away", 100).unwrap_err().contains("on this Mac"));
    assert!(check_attach(&board, &cfg, "sec", "claude:claude:arch", 100).unwrap_err().contains("Unarchive"));
    assert!(check_attach(&board, &cfg, "sec", "claude:claude:run", 100).unwrap_err().contains("headless"));
    assert!(check_attach(&board, &cfg, "sec", "claude:claude:bot1", 100).unwrap_err().contains("own session"));
    // A session inside a boundary isn't hard-blocked: check_attach names the boundary so the caller
    // can keep it inside or record a user-approved override.
    assert_eq!(check_attach(&board, &cfg, "sec", "codex:work:secret", 100).unwrap().3, vec!["Work".to_string()]);

    // Already under this bot: refused so we don't duplicate handoff messages.
    let mut already = board.clone();
    already.bots[0].attached.push("claude:claude:fix".into());
    assert!(check_attach(&already, &cfg, "sec", "claude:claude:fix", 100).unwrap_err().contains("already under"));

    // Stand-in key lookup via `had`.
    assert_eq!(had(&board, &stand_in_key("b-1")).map(|b| b.bot.id.as_str()), Some("b-1"));

    // Handoff message includes details, optional note, send-permission caveat, and boundary wording.
    let msg = attach_message(&l_local, &s_ok, Some("Watch CI"), false, &[], false);
    assert!(msg.contains("Fix flaky build") && msg.contains("codealong-fix") && msg.contains("branch fix-build"), "{msg}");
    assert!(msg.contains("What they asked of you:\nWatch CI"), "{msg}");
    assert!(msg.contains("may not message sessions directly"), "{msg}");
    let kept_msg = attach_message(&l_local, &s_ok, None, true, &["Work".into()], false);
    assert!(kept_msg.contains("runs inside the boundary Work") && kept_msg.contains("session transcript claude:claude:fix"), "{kept_msg}");
    let allowed_msg = attach_message(&l_local, &s_ok, None, true, &["Work".into()], true);
    assert!(allowed_msg.contains("let you read this session across the boundary Work") && allowed_msg.contains("session transcript claude:claude:fix"), "{allowed_msg}");
    let fired = post_attached(&dir, "b-1", &l_local, &s_ok, Some("Watch CI"), true, &[], false, 200).unwrap();
    assert!(fired.codealong && fired.by_hand && fired.schedule == "b-1");
    assert!(!fired.text.contains("may not message sessions"));
    assert_eq!(schedules::load_runs_in(&dir).unwrap().fired.len(), 1);
}

/// Your session made a bot goes on as the bot's first: numbered 1, its conversation beginning now
/// rather than with what it said as yours, and asked for its notes, once. Only you do it, of a
/// session that's yours alone; and with nothing taken, no bot is left.
#[test]
fn a_session_of_yours_made_a_bot_goes_on_as_its_first() {
    let dir = support("adopt");
    let cfg = Config::default();
    let mut mine = session("claude:claude:epic");
    mine.title = "Move checkout to the new API".into();
    let mut helper = session("claude:claude:help");
    helper.helper = Some(crate::model::Helper { parent: Some("claude:claude:epic".into()), pr: None, report: true, yours: false });
    let mut run = session("claude:claude:run");
    run.headless = true;
    // Yours to talk to, but still its PR's reviewer; and two nothing can be sent to.
    let mut reviewer = session("claude:claude:rev");
    reviewer.helper = Some(crate::model::Helper { parent: None, pr: Some("northwind/app#7".into()), report: false, yours: true });
    let mut hosted = session("claude:claude:hosted");
    hosted.host_app = Some(crate::model::SessionHostApp { name: "Atlas Desktop".into(), ..Default::default() });
    let mut moved = session("claude:claude:moved");
    moved.moved_to = Some("claude:work:copy".into());
    let board = Board { lanes: vec![lane("/r/app", vec![mine, helper, run, reviewer, hosted, moved, session("claude:claude:kept")])], ..Board::default() };
    let of = |key: &str, name: &str| Op::Adopt { bot: Bot { name: name.into(), prompt: "Run the move.".into(), ..Bot::default() }, session: key.into() };

    assert!(apply_op_in(&dir, of("claude:claude:epic", "Checkout"), Some("claude:claude:x"), Some(&board), &cfg, 100).unwrap_err().to_string().contains("Only your user"));
    assert!(apply_op_in(&dir, of("claude:claude:help", "Checkout"), None, Some(&board), &cfg, 100).unwrap_err().to_string().contains("works for another session"));
    assert!(apply_op_in(&dir, of("claude:claude:run", "Checkout"), None, Some(&board), &cfg, 100).unwrap_err().to_string().contains("headless"));
    for (key, why) in [("claude:claude:rev", "reviews a pull request"), ("claude:claude:hosted", "Atlas Desktop"), ("claude:claude:moved", "has moved")] {
        let refused = apply_op_in(&dir, of(key, "Checkout"), None, Some(&board), &cfg, 100).unwrap_err().to_string();
        assert!(refused.contains(why), "{refused}");
    }
    assert!(schedules::load_runs_in(&dir).unwrap().fired.is_empty());
    assert!(apply_op_in(&dir, of("claude:claude:gone", "Checkout"), None, Some(&board), &cfg, 100).is_err());
    schedules::change_runs_in(&dir, |r| r.of.entry("s-1".into()).or_default().thread = Some("claude:claude:kept".into())).unwrap();
    assert!(apply_op_in(&dir, of("claude:claude:kept", "Checkout"), None, Some(&board), &cfg, 100).unwrap_err().to_string().contains("keeps"));
    assert!(apply_op_in(&dir, of("claude:claude:epic", " "), None, Some(&board), &cfg, 100).is_err(), "it needs a name");
    assert!(load_in(&dir).unwrap().bots.is_empty(), "nothing refused leaves a bot");

    // A reminder that only sent to it, done or not, doesn't keep it.
    schedules::change_runs_in(&dir, |r| {
        let t = r.of.entry("s-2".into()).or_default();
        (t.thread, t.follows) = (Some("claude:claude:epic".into()), Some("claude:claude:epic".into()));
    })
    .unwrap();
    let OpResult::Bot(b) = apply_op_in(&dir, of("claude:claude:epic", "Checkout"), None, Some(&board), &cfg, 100).unwrap() else { panic!() };
    let runs = schedules::load_runs_in(&dir).unwrap();
    let t = &runs.of[&b.id];
    assert_eq!((t.thread.as_deref(), t.thread_since, t.n, t.adopted), (Some("claude:claude:epic"), Some(100), 1, true));
    assert!(matches!(runs.fired.as_slice(), [f] if f.schedule == b.id && f.codealong && f.text.contains("once your notes are written")), "{:?}", runs.fired);
    let now = sessions(&load_in(&dir).unwrap(), &runs);
    assert!(now["claude:claude:epic"].current && now["claude:claude:epic"].n == 1);
    let log = voice::read_in(&dir, &b.id);
    assert!(log[0].text.contains("Move checkout to the new API"), "{log:?}");
    assert_eq!(voice::known(&log, "claude:claude:epic", 1), voice::Known::Read(100), "what it said as yours isn't the bot's");
    assert!(apply_op_in(&dir, of("claude:claude:epic", "Again"), None, Some(&board), &cfg, 101).unwrap_err().to_string().contains("keeps"), "it's one bot's");
}

/// Named from its session, a bot keeps what it's named by in a command, and takes no other's name.
#[test]
fn a_bot_is_named_as_its_session_is() {
    let dir = support("rename");
    let cfg = Config::default();
    change_in(&dir, |f| {
        f.bots.extend([bot("b-1", "security"), bot("b-2", "release")]);
        Ok(())
    })
    .unwrap();
    let named = rename_in(&dir, "b-1", "Lookout", &cfg, 50).unwrap();
    assert_eq!((named.name.as_str(), named.slug.as_str(), named.updated_at), ("Lookout", "security", 50));
    let other = load_in(&dir).unwrap().bots[1].name.clone();
    assert!(rename_in(&dir, "b-1", &other, &cfg, 60).is_err());
    assert_eq!(load_in(&dir).unwrap().bots[0], named);
}

#[test]
fn archive_blocks_wakes_and_restore_keeps_the_thread_and_skips_missed_runs() {
    let dir = support("archive");
    let cfg = Config::default();
    let b = bot("b-1", "atlas");
    change_in(&dir, |f| {
        f.bots.push(b.clone());
        Ok(())
    }).unwrap();
    schedules::change_in(&dir, |f| {
        f.schedules.push(Schedule { id: "s-1".into(), name: "Daily".into(), when: When::Fired, run: schedules::Run { to: To::Bot, bot: b.id.clone(), prompt: "Check".into(), ..Default::default() }, ..Default::default() });
        Ok(())
    }).unwrap();
    schedules::change_runs_in(&dir, |r| {
        r.of.insert(b.id.clone(), Track { thread: Some("k".into()), n: 2, ..Default::default() });
        for id in ["s-1", "b-1"] {
            r.fired.push(Fired { id: id.into(), schedule: id.into(), text: "Check".into(), by_hand: true, ..Default::default() });
        }
    }).unwrap();
    let apply = |op, at| apply_op_in(&dir, op, None, None, &cfg, at);
    let archive = |archived| Op::Archive { id: b.id.clone(), archived };
    let send = || Op::Send { id: b.id.clone(), text: "Hello".into() };
    apply(archive(true), 10).unwrap();
    apply(archive(true), 11).unwrap();
    assert_eq!(load_in(&dir).unwrap().find("atlas").unwrap().archived_at, Some(10));
    for op in [send(), Op::Fresh { id: b.id.clone() }, Op::Pause { id: b.id.clone(), paused: true }, Op::Save { bot: b.clone() }] {
        assert!(apply(op, 20).unwrap_err().to_string().contains("archived"));
    }
    assert!(home::schedule_edit(&dir, &schedules::Op::Run { id: "s-1".into() }).is_err());
    let file = schedules::load_all_in(&dir).unwrap();
    let runs = schedules::load_runs_in(&dir).unwrap();
    assert!(file.schedules.iter().all(|s| s.paused && s.bot_archived));
    assert!(runner::plan(&file, &runs, &Board::default(), &HashSet::new(), 30, &Fake::utc()).0.is_empty());
    apply(archive(false), 40).unwrap();
    let runs = schedules::load_runs_in(&dir).unwrap();
    assert_eq!(runs.of["b-1"].thread.as_deref(), Some("k"));
    assert_eq!(runs.of["s-1"].last_due, Some(40));
    assert_eq!(runs.fired.len(), 1);
    assert_eq!(runs.fired[0].schedule, "b-1", "a message accepted before archive stays");
    assert!(schedules::load_all_in(&dir).unwrap().schedules.iter().all(|s| !s.paused && !s.bot_archived));
    apply(send(), 50).unwrap();
    apply(Op::Pause { id: b.id.clone(), paused: true }, 60).unwrap();
    apply(archive(true), 70).unwrap();
    apply(archive(false), 80).unwrap();
    assert!(load_in(&dir).unwrap().find("atlas").unwrap().paused);
}

/// An ask can be for the bot's helpers, its earlier sessions' and their helpers' too, never another
/// session's: it links to them, the bot is told its answer goes to them, and what they get is your
/// answer under the question it answers. It can't also merge a PR.
#[test]
fn a_bots_ask_for_its_helpers_names_only_its_own_and_tells_it_they_get_your_answer() {
    let dir = support("ask-for-helpers");
    let cfg = atlas();
    change_in(&dir, |f| {
        f.bots.push(bot("b-1", "review"));
        Ok(())
    })
    .unwrap();
    let of = |n: u32| crate::model::SessionBot { id: "b-1".into(), slug: "review".into(), name: "Review".into(), n, current: true, ..Default::default() };
    let helper = |key: &str, parent: &str| Session { helper: Some(crate::model::Helper { parent: Some(parent.into()), report: true, ..Default::default() }), ..session(key) };
    let board = Board {
        lanes: vec![lane(
            "/r",
            vec![
                Session { bot: Some(of(26)), ..session("claude:claude:now") },
                // Started by an earlier session of the bot's, archived and off the board.
                helper("claude:claude:paid", "claude:claude:old"),
                helper("claude:claude:nested", "claude:claude:paid"),
                helper("claude:claude:theirs", "claude:claude:plain"),
                session("claude:claude:plain"),
            ],
        )],
        bots: vec![crate::bots::Item { bot: bot("b-1", "review"), session: Some("claude:claude:now".into()), past: vec![crate::schedules::PastSession { key: "claude:claude:old".into(), ..Default::default() }], ..Default::default() }],
        ..Board::default()
    };
    assert!(helps_bot(&board, "b-1", "claude:claude:paid") && helps_bot(&board, "b-1", "claude:claude:nested"));
    assert!(!helps_bot(&board, "b-1", "claude:claude:theirs") && !helps_bot(&board, "b-1", "claude:claude:plain"));
    let ask = |helpers: &[&str], merge: Option<codealong_peer::bots::AskMerge>| {
        let op = Op::Ask { title: String::new(), text: String::new(), question: "Finish the paid test within $3?".into(), choices: vec!["Finish it".into(), "Stop".into()], questions: vec![], about: vec![], merge, archive: None, helpers: helpers.iter().map(|h| h.to_string()).collect() };
        apply_op_in(&dir, op, Some("claude:claude:now"), Some(&board), &cfg, 20)
    };
    assert!(ask(&["claude:claude:theirs"], None).is_err(), "another session's helper");
    assert!(ask(&["claude:claude:gone"], None).is_err(), "a session Codealong doesn't know");
    let merging = codealong_peer::bots::AskMerge { option: "Finish it".into(), repo: "o/r".into(), number: 1, head: "abc".into(), ..Default::default() };
    assert!(ask(&["claude:claude:paid"], Some(merging)).is_err(), "an ask for helpers merges nothing");
    let asked = match ask(&["claude:claude:paid", " claude:claude:paid ", "claude:claude:nested"], None).unwrap() {
        OpResult::Said(e) => e,
        other => panic!("{other:?}"),
    };
    assert_eq!(asked.helpers, ["claude:claude:paid", "claude:claude:nested"]);
    assert_eq!(asked.about, ["claude:claude:paid", "claude:claude:nested"], "it links to them");
    let open = open_ask_in(&dir, "b-1", Some(&asked.id), 0).unwrap();
    assert_eq!(open.helpers, asked.helpers);
    let words = answer_for_helpers(&open, "bot:review", BTreeMap::new(), " Finish it ").unwrap();
    assert_eq!(words, format!("Your user answered “Finish the paid test within $3?” ({}), which bot:review asked them for you:\n\nFinish it", asked.id));
    let sent = match apply_op_in(&dir, Op::Answer { id: "b-1".into(), ask_id: Some(asked.id.clone()), at: 0, answers: BTreeMap::new(), text: "Finish it".into() }, None, Some(&board), &cfg, 30).unwrap() {
        OpResult::Sent(f) => f,
        other => panic!("{other:?}"),
    };
    assert!(sent.text.ends_with("Codealong passes this answer on to [claude:claude:paid](codealong://session/claude:claude:paid), [claude:claude:nested](codealong://session/claude:claude:nested) as your user's own words: don't send it to them again."), "{}", sent.text);
    assert!(open_ask_in(&dir, "b-1", Some(&asked.id), 0).is_none(), "answered");
}

#[test]
fn start_under_validates_boundaries_and_queues_non_waking_notice() {
    let dir = support("start-under-bot");
    let mut cfg = atlas();
    cfg.accounts.push(crate::config::AccountCfg { name: "corp".into(), ..cfg.accounts[0].clone() });
    cfg.boundaries.push(crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["corp".into()], require_commercial: false, ..Default::default() });
    let active = crate::bots::Item { bot: Bot { account: "atlas".into(), ..bot("b-1", "coord") }, ..Default::default() };
    let archived = crate::bots::Item { bot: Bot { archived_at: Some(100), ..bot("b-2", "old") }, ..Default::default() };
    let board = Board { bots: vec![active, archived], ..Board::default() };

    assert_eq!(check_start_under(&board, &cfg, "b-1", "atlas", 200).unwrap().1, Vec::<String>::new());
    assert!(check_start_under(&board, &cfg, "missing", "atlas", 200).is_err());
    assert!(check_start_under(&board, &cfg, "b-2", "atlas", 200).unwrap_err().contains("archived"));
    assert_eq!(check_start_under(&board, &cfg, "b-1", "corp", 200).unwrap().1, vec!["work".to_string()]);

    queue_started_under(&dir, "b-1", "claude:atlas:h1", "api (main)", Some("claude:atlas:h1"), None, &[], false).unwrap();
    queue_started_under(&dir, "b-1", "claude:atlas:h1", "api (main)", Some("claude:atlas:h1"), None, &[], false).unwrap();
    queue_started_under(&dir, "b-1", "ticket:abc", "api", None, Some("mini"), &[], false).unwrap();
    queue_started_under(&dir, "b-1", "claude:corp:kept", "api (main)", Some("claude:corp:kept"), None, &["work".into()], false).unwrap();
    queue_started_under(&dir, "b-1", "claude:corp:ok", "api (main)", Some("claude:corp:ok"), None, &["work".into()], true).unwrap();
    let runs = schedules::load_runs_in(&dir).unwrap();
    assert!(runs.fired.is_empty(), "must not wake the bot on start");
    let notices = &runs.of["b-1"].next_wake;
    assert_eq!(notices.len(), 4);
    assert!(notices[0].text.contains("codealong://session/claude:atlas:h1"));
    assert!(notices[0].text.contains("in api (main)"));
    assert!(notices[1].text.contains("in api on mini"));
    assert!(notices[2].text.contains("runs inside the boundary work") && notices[2].text.contains("session transcript claude:corp:kept"));
    assert!(notices[3].text.contains("let you read it across the boundary work") && notices[3].text.contains("session transcript claude:corp:ok"));
}
