use std::io::Write;

use super::*;
use crate::model::{Session, SessionBot};
use crate::transcript::item;

/// A turn you started (what you sent came before its prompt) is closed by its reply, its last
/// words; one a helper's report started by a note of that, its words in brief, which says nothing.
#[test]
fn a_turn_of_yours_is_closed_by_its_reply_and_any_other_by_a_note_of_what_woke_it() {
    let report = "Your helper “Rotate the keys” (claude:claude:h) ended its turn: `codealong session wait claude:claude:h` prints its reply.";
    let items = vec![
        item(1_000, "codealong", report),
        item(2_000, "tool", "Bash · `codealong session wait claude:claude:h`"),
        item(3_000, "agent", "The keys are rotated.\n\nThe old ones are revoked."),
        item(10_000, "you", "Is anything due this month?"),
        item(11_000, "agent", "Looking."),
        item(12_000, "tool", "Bash · `codealong todo list`"),
        item(13_000, "agent", "One: the signing key, due 12-27."),
    ];
    let got = closing(&items, &[(9_500, "Is anything due this month?".into())], &[], "claude:claude:s", 14, false);
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!((got[0].kind, got[0].text.as_str(), got[0].from, got[0].to, got[0].n), (Kind::Turn, "The keys are rotated.", Some(1_000), Some(3_000), 14));
    assert!(got[0].cause.contains("Rotate the keys"), "{}", got[0].cause);
    assert!(!got[0].speaks());
    assert_eq!((got[1].kind, got[1].text.as_str(), got[1].heard, got[1].at), (Kind::Reply, "One: the signing key, due 12-27.", Some(9_500), 13_000));
    assert!(got[1].speaks());
}

/// Prompts in a row are one turn, whatever woke it (a schedule you made goes as yours, its line
/// saying which); a turn that posted or failed speaks; what ended a turn read before is passed
/// over; and what you sent while it worked is answered by the turn after, not the one going on.
#[test]
fn a_turn_that_posted_or_failed_speaks_and_what_you_sent_meanwhile_is_answered_next() {
    let sched = "Sweep the obligations.\n\nThis comes from the schedule “Weekday sweep”: run by hand.";
    let pr = "On your PR #61 “Rotate keys” (https://github.com/o/r/pull/61):\n- ken approved it.\nReady to merge. Not a go-ahead to merge.";
    let items = vec![
        item(500, "agent", "The end of a turn read before."),
        item(1_000, "you", sched),
        item(1_200, "peer", "Can you look at #61?"),
        item(9_000, "agent", "Two need you."),
        item(20_000, "codealong", pr),
        item(21_000, "agent", "Noted."),
        item(30_000, "you", "And the lodash one?"),
        item(31_000, "agent", "Its helper asks you."),
    ];
    let got = closing(&items, &[(8_000, "And the lodash one?".into())], &[1_500], "k", 3, true);
    assert_eq!(got.iter().map(|e| e.kind).collect::<Vec<_>>(), [Kind::Turn, Kind::Turn, Kind::Reply]);
    assert!(got[0].cause.starts_with("Weekday sweep") && got[0].cause.ends_with("A message from another session"), "{}", got[0].cause);
    assert_eq!((got[0].posts, got[0].failed), (1, false));
    assert!(got[0].speaks(), "it posted");
    assert!(got[1].cause.contains("ken approved"), "{}", got[1].cause);
    assert!(!got[1].speaks());
    assert_eq!((got[2].heard, got[2].failed), (Some(8_000), true), "sent at 8s, while the sweep's turn went on");
    // An agent's bot sends your words with Codealong's line: its turn is yours by your words.
    let headed = vec![item(1_000, "codealong", "Is anything due?"), item(2_000, "agent", "No.")];
    assert_eq!(closing(&headed, &[(900, "Is anything due?".into())], &[], "k", 1, false)[0].kind, Kind::Reply);
    assert_eq!(closing(&headed, &[(900, "Something else".into())], &[], "k", 1, false)[0].kind, Kind::Turn);
}

#[test]
fn a_bots_log_knows_how_far_it_read_each_session() {
    let you = Entry { kind: Kind::You, at: 1, text: "Hi".into(), ..Entry::default() };
    let replied = Entry { kind: Kind::Reply, at: 50, session: "k1".into(), n: 1, to: Some(50), ..Entry::default() };
    let posted = Entry { kind: Kind::Post, at: 60, session: "k1".into(), ..Entry::default() };
    let log = vec![you.clone(), replied, posted];
    assert_eq!(known(&log, "k1", 1), Known::Read(50));
    assert_eq!(known(&log, "k2", 2), Known::New, "another session of a bot it knows: read from its start");
    assert_eq!(known(&log, "k1-copy", 1), Known::Read(50), "a copy keeps its session's number, and goes on from it");
    // What you wrote before any session was there, still to be answered: the session that takes
    // it is read from its start, however late it's first seen.
    assert_eq!(known(std::slice::from_ref(&you), "k1", 1), Known::New);
    let answered = Entry { kind: Kind::Reply, heard: Some(1), ..Entry::default() };
    assert_eq!(known(&[you, answered], "k1", 1), Known::Nothing, "answered by a session it doesn't name: a bot whose log has no session");
    assert_eq!(known(&[], "k1", 1), Known::Nothing);
}

/// The first message to a new bot starts its session, which may be idle again by the first look:
/// its reply is read all the same, from the session's start.
#[test]
fn a_new_bots_first_reply_is_read_even_once_its_session_is_idle() {
    let mut v = Voice::default();
    let log = vec![Entry { kind: Kind::You, at: 500, text: "Look at the advisory.".into(), ..Entry::default() }];
    let jobs = v.due(&board(vec![bot_session("k1", 1, Status::Unread, 3_000)]), |_, key, n| known(&log, key, n), |_| last_session(&log));
    assert_eq!(jobs, vec![Job::Read { bot: "b-1".into(), key: "k1".into(), n: 1, from: 0, last: 3_000, failed: false }]);
}

/// A turn longer than a page is read back to where the last look left off, and makes one reply.
#[test]
fn a_turn_longer_than_a_page_is_read_whole() {
    let page = |items: Vec<Item>, before: Option<u64>| crate::transcript::Page { items, before, after: 0 };
    let mut asked = Vec::new();
    let read = |before: Option<u64>| {
        asked.push(before);
        Ok(match before {
            None => page((0..3).map(|i| item(5_000 + i, "tool", "Bash · `cargo test`")).chain([item(6_000, "agent", "Done: all green.")]).collect(), Some(7)),
            Some(7) => page(vec![item(900, "agent", "The last turn's end."), item(1_000, "you", "Run the tests."), item(1_100, "agent", "Running.")], Some(3)),
            Some(_) => panic!("read back past where it left off"),
        })
    };
    let items = since(read, 950).unwrap();
    assert_eq!(asked, [None, Some(7)]);
    assert_eq!(items.first().map(|i| i.at), Some(1_000));
    let got = closing(&items, &[(990, "Run the tests.".into())], &[], "k", 1, false);
    assert_eq!(got.iter().map(|e| (e.kind, e.text.as_str())).collect::<Vec<_>>(), [(Kind::Reply, "Done: all green.")]);
    // A session's start ends the reading back, as does a page that reaches where it left off.
    let mut pages = 0;
    since(|_| { pages += 1; Ok(page(vec![item(10, "you", "Hi")], None)) }, 0).unwrap();
    assert_eq!(pages, 1);
}

fn bot_session(key: &str, n: u32, status: Status, last: i64) -> Session {
    let mut s = crate::fixtures::session(key);
    s.bot = Some(SessionBot { id: "b-1".into(), slug: "security".into(), name: "Security".into(), n, current: true, ..SessionBot::default() });
    s.status = status;
    s.last_activity = last;
    s.status_since = Some(last - 100);
    s
}

fn board(sessions: Vec<Session>) -> Board {
    Board { lanes: vec![crate::fixtures::lane("/r/app", sessions)], ..Board::default() }
}

/// A bot's session is read once its turn ends, from where its log left off (a bot new to this,
/// from now: no backfill), once while a look goes on; and a session taking over is noted, and read
/// from its start.
#[test]
fn a_look_reads_a_bots_session_as_its_turns_end_and_notes_one_taking_over() {
    let mut v = Voice::default();
    let new_here = |_: &str, _: &str, _: u32| Known::Nothing;
    assert!(v.due(&board(vec![bot_session("k1", 1, Status::Idle, 1_000)]), new_here, |_| None).is_empty(), "what it did before isn't read");
    assert_eq!(v.due(&board(vec![bot_session("k1", 1, Status::Working, 2_000)]), new_here, |_| None), vec![Job::Hush { key: "k1".into() }]);
    let ended = board(vec![bot_session("k1", 1, Status::Unread, 3_000)]);
    assert_eq!(v.due(&ended, new_here, |_| None), vec![Job::Read { bot: "b-1".into(), key: "k1".into(), n: 1, from: 1_000, last: 3_000, failed: false }]);
    assert!(v.due(&ended, new_here, |_| None).is_empty(), "once while it's read");
    v.looked("k1", Some(3_000));
    assert!(v.due(&ended, new_here, |_| None).is_empty(), "nothing new since");
    // Read through its last activity as the board had it, though its record's last item is
    // earlier: the same board again asks no read.
    let mut w = Voice::default();
    let late = board(vec![bot_session("k1", 1, Status::Unread, 3_000)]);
    let jobs = w.due(&late, |_, _, _| Known::Read(1_000), |_| Some(("k1".into(), 1)));
    let Some(Job::Read { last, .. }) = jobs.first() else { panic!("{jobs:?}") };
    w.looked("k1", Some(2_500_i64.max(*last)));
    assert!(w.due(&late, |_, _, _| Known::Read(1_000), |_| Some(("k1".into(), 1))).is_empty());
    // A turn that failed says so.
    let failed = board(vec![bot_session("k1", 1, Status::Error, 4_000)]);
    assert!(matches!(&v.due(&failed, new_here, |_| None)[..], [Job::Read { failed: true, from: 3_000, .. }]));
    v.looked("k1", Some(4_000));
    // Another session takes over.
    let jobs = v.due(&board(vec![bot_session("k2", 2, Status::Unread, 5_000)]), |_, _, _| Known::New, |_| None);
    assert_eq!(jobs[0], Job::TookOver { bot: "b-1".into(), key: "k2".into(), n: 2, at: 5_000 });
    assert!(matches!(&jobs[1], Job::Read { key, from: 0, n: 2, .. } if key == "k2"), "{jobs:?}");
    // After a restart, the log says which session it last had.
    let mut after = Voice::default();
    let jobs = after.due(&board(vec![bot_session("k2", 2, Status::Idle, 5_000)]), |_, _, _| Known::Read(5_000), |_| Some(("k2".into(), 2)));
    assert!(jobs.is_empty(), "{jobs:?}");
    // Another bot's session, or one it had before, isn't its conversation's.
    let mut earlier = bot_session("k0", 0, Status::Unread, 9_000);
    earlier.bot.as_mut().unwrap().current = false;
    assert!(Voice::default().due(&board(vec![earlier, crate::fixtures::session("plain")]), new_here, |_| None).is_empty());
}

#[test]
fn a_bots_conversation_is_only_added_to_and_a_torn_line_is_passed_over() {
    let dir = crate::fixtures::scratch("bot-voice");
    heard_in(&dir, "b-1", "", 0, "  Is anything due?  ", 1_000).unwrap();
    append_in(&dir, "b-1", &[Entry { kind: Kind::Post, at: 2_000, text: "Two are due.".into(), session: "k1".into(), n: 1, about: vec!["t-1".into()], ..Entry::default() }]).unwrap();
    std::fs::OpenOptions::new().append(true).open(path_in(&dir, "b-1")).unwrap().write_all(b"{\"kind\":\"rep").unwrap();
    let log = read_in(&dir, "b-1");
    assert_eq!(log.iter().map(|e| (e.kind, e.text.as_str())).collect::<Vec<_>>(), [(Kind::You, "Is anything due?"), (Kind::Post, "Two are due.")]);
    assert_eq!(log[1].about, ["t-1"]);
    assert!(read_in(&dir, "b-none").is_empty());
    assert_eq!(status_in(&dir, "b-1"), None);
    let line = StatusLine { line: "2 at work · next sweep 9:00".into(), at: 3_000, session: "k1".into() };
    set_status_in(&dir, "b-1", &line).unwrap();
    assert_eq!(status_in(&dir, "b-1"), Some(line));
}

/// A stopped session resumed as a copy takes its place under a key of its own and keeps its
/// number: it goes on from where its original was read, and no session took over.
#[test]
fn a_copy_of_a_bots_session_goes_on_from_its_original() {
    let mut v = Voice::default();
    let read_to = |_: &str, key: &str, _: u32| if key == "k1" { Known::Read(3_000) } else { Known::New };
    assert!(v.due(&board(vec![bot_session("k1", 4, Status::Idle, 3_000)]), read_to, |_| Some(("k1".into(), 4))).is_empty());
    let jobs = v.due(&board(vec![bot_session("k1-copy", 4, Status::Unread, 5_000)]), read_to, |_| Some(("k1".into(), 4)));
    assert_eq!(jobs, vec![Job::Read { bot: "b-1".into(), key: "k1-copy".into(), n: 4, from: 3_000, last: 5_000, failed: false }]);
    // After a restart, the log knows it by its number.
    let log = vec![Entry { kind: Kind::Turn, at: 3_000, session: "k1".into(), n: 4, to: Some(3_000), ..Entry::default() }];
    let jobs = Voice::default().due(&board(vec![bot_session("k1-copy", 4, Status::Unread, 5_000)]), |_, key, n| known(&log, key, n), |_| last_session(&log));
    assert!(matches!(&jobs[..], [Job::Read { from: 3_000, .. }]), "{jobs:?}");
}

/// A session a schedule started while a message of yours waits isn't your reply: only a turn with
/// your words, or one that goes as yours, takes it.
#[test]
fn a_session_a_schedule_started_doesnt_take_what_you_wrote() {
    let dir = crate::fixtures::scratch("bot-voice-opening");
    let sched = "Sweep.\n\nThis comes from the schedule “Weekday sweep”: its 9:00 run.";
    let opening = crate::bots::prompt::start("Security", "security", "Keep watch.", &dir.join("notes.md"), 2, None, &[], &[sched.into()]);
    let items = vec![item(1_000, "codealong", opening.clone()), item(2_000, "agent", "Swept.")];
    assert_eq!(closing(&items, &[(900, "Is anything due?".into())], &[], "k", 2, false)[0].kind, Kind::Turn);
    // One that what you wrote started has it word for word.
    let yours = crate::bots::prompt::start("Security", "security", "Keep watch.", &dir.join("notes.md"), 2, None, &[], &["Is anything due?".into()]);
    let items = vec![item(1_000, "codealong", yours), item(2_000, "agent", "No.")];
    assert_eq!(closing(&items, &[(900, "Is anything due?".into())], &[], "k", 2, false)[0].kind, Kind::Reply);
    // What you wrote is taken by its own paragraphs, not by words of it within another's: a bot's
    // instructions name `codealong bot status`.
    let items = vec![item(1_000, "codealong", opening), item(2_000, "agent", "Swept.")];
    assert_eq!(closing(&items, &[(900, "status".into())], &[], "k", 2, false)[0].kind, Kind::Turn);
    let started = crate::bots::prompt::start("Security", "security", "Keep watch.", &dir.join("notes.md"), 2, None, &[], &["status".into()]);
    let items = vec![item(1_000, "codealong", started), item(2_000, "agent", "2 at work.")];
    assert_eq!(closing(&items, &[(900, "status".into())], &[], "k", 2, false)[0].kind, Kind::Reply);
    assert!(holds("status", " status ") && holds("Waited.\n\nstatus", "status") && !holds("Use `codealong bot status` for it.", "status") && !holds("yes it is", "yes"));
}

/// What you write goes in the conversation of the bot whose session it is now; one it had before
/// isn't read into it, so what you write there isn't noted as waiting on an answer.
#[test]
fn what_you_write_to_a_session_a_bot_had_before_isnt_noted() {
    let mut earlier = bot_session("k0", 1, Status::Idle, 1_000);
    earlier.bot.as_mut().unwrap().current = false;
    let b = board(vec![earlier, bot_session("k1", 2, Status::Idle, 2_000), crate::fixtures::session("plain")]);
    assert_eq!(speaks_for(&b, "k1").map(|bot| (bot.id, bot.n)), Some(("b-1".into(), 2)));
    assert!(speaks_for(&b, "k0").is_none() && speaks_for(&b, "plain").is_none() && speaks_for(&b, "gone").is_none());
}
