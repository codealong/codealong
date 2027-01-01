use super::super::tests::Told;
use super::*;
use crate::fixtures::{lane, session};

const FROM: &str = "codex:work:h1";
const TO: &str = "@9f8e7d6c5b:claude:lab:hero";

fn ask(id: &str, text: &str, at: i64) -> Ask {
    let there = There { machine: "Mini".into(), account: "lab".into(), ..There::default() };
    Ask { id: format!("letout-{id}"), asker: FROM.into(), key: TO.into(), title: "Redo the hero".into(), group: "northwind".into(), text: Some(text.into()), fyi: false, asker_title: "Contact form".into(), question: None, there: Some(there), at }
}

fn sends(on: bool) -> Config {
    Config { boundaries: vec![BoundaryCfg { name: "northwind".into(), accounts: vec!["work".into()], require_commercial: false, send_to_machines: on, ..Default::default() }], ..Default::default() }
}

/// Runs the test `name` of this module in a process with a home of its own, where the store is a
/// file: true in that process, which says it ran by `ran`.
fn in_its_own_home(name: &str) -> bool {
    if let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") {
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        return true;
    }
    let home = std::env::temp_dir().join(format!("codealong-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args([&format!("letout::there::tests::{name}"), "--exact", "--nocapture"])
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("CODEALONG_TEST_HOME", &home)
        .output()
        .unwrap();
    let ran = home.join("ran").exists();
    std::fs::remove_dir_all(&home).unwrap();
    assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
    false
}

fn ran() {
    std::fs::write(crate::util::home().join("ran"), "").unwrap();
}

#[test]
fn one_going_is_on_no_card_and_goes_once() {
    let mut st = Store::default();
    st.ask(ask("1", "The API changed.", 1_000));
    assert_eq!(st.start_sending(FROM, "letout-1", 2_000).map(|a| a.id), Some("letout-1".into()));
    assert!(st.start_sending(FROM, "letout-1", 2_001).is_none(), "a second Send finds nothing");
    assert!(st.answer(FROM, "letout-1", false, 2_001).is_none(), "nor does a Don't send from the phone meanwhile");
    assert!(st.first_for(FROM, None, 2_001).is_none());
    assert_eq!(st.ask(ask("2", "The API changed.", 2_002)), Asked::Already, "its agent sending it again holds nothing more");

    assert!(st.back("letout-1", "Mini isn't connected.", None, 3_000), "its first failure");
    assert!(!st.back("letout-1", "Mini isn't connected.", None, 3_001), "not told each time");
    assert_eq!(st.first_for(FROM, None, 3_002).and_then(|a| a.there.as_ref()?.failed.as_deref()), Some("Mini isn't connected."));
    assert!(st.start_sending(FROM, "letout-1", 1_001 + KEEP_MS).is_none(), "not once it's a day old");
}

#[test]
fn a_picture_that_changed_is_another_ask() {
    let mut st = Store::default();
    st.ask(ask("1", "See the picture.", 1_000));
    st.start_sending(FROM, "letout-1", 2_000);
    let files = vec![Going { file: FileGoing { name: "error.png".into(), path: "images/0123456789abcdef.png".into(), size: 3 }, sha256: "ab".into() }];
    st.back("letout-1", "A picture changed.", Some(files.clone()), 2_500);
    assert!(st.start_sending(FROM, "letout-1", 3_000).is_none(), "what you allowed was the other");
    let now = st.first_for(FROM, None, 3_000).unwrap();
    assert!(is_id(&now.id) && now.id != "letout-1");
    assert_eq!((now.at, &now.there.as_ref().unwrap().files), (1_000, &files), "it goes after the same day");
}

/// Whom you let write is who may answer, and only to the one they were written by, while the
/// boundary still sends to machines.
#[test]
fn letting_one_out_lets_that_session_answer_it() {
    let mut st = Store::default();
    st.ask(ask("1", "Can you switch it over?", 1_000));
    let (from, other) = ([TO.to_string()], ["@9f8e7d6c5b:claude:lab:other".to_string()]);
    assert!(!st.lets_reply(&sends(true), &from, FROM), "held, nothing is let in");
    st.went("letout-1", FROM, 2_000);
    assert!(st.asks.is_empty());
    assert!(st.lets_reply(&sends(true), &from, FROM));
    assert!(!st.lets_reply(&sends(true), &other, FROM) && !st.lets_reply(&sends(true), &from, "codex:work:h2"));
    assert!(!st.lets_reply(&sends(false), &from, FROM));
    st.ask(ask("2", "And the footer?", 3_000));
    st.went("letout-2", FROM, 3_500);
    assert_eq!(st.replies.len(), 1, "once, however many go");
    let back: Store = serde_json::from_str(&serde_json::to_string(&st).unwrap()).unwrap();
    assert_eq!(back, st, "kept for the next server");
}

/// One left for a day wasn't sent; one a server before this was sending may have been. An ask for
/// this machine isn't touched, nor one on its way now.
#[test]
fn what_lapses_says_whether_it_may_have_gone() {
    let mut st = Store::default();
    for (id, text) in [("old", "a"), ("cut", "b"), ("going", "c"), ("waits", "d")] {
        st.ask(ask(id, text, if id == "old" { 1_000 } else { KEEP_MS }));
    }
    st.ask(Ask { there: None, key: "claude:lab:here".into(), ..ask("here", "e", 1_000) });
    st.start_sending(FROM, "letout-cut", KEEP_MS + 10);
    st.start_sending(FROM, "letout-going", KEEP_MS + 30);
    let (old, cut) = st.lapsed(1_001 + KEEP_MS, KEEP_MS + 20);
    let ids = |v: &[Ask]| v.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
    assert_eq!((ids(&old), ids(&cut)), (vec!["letout-old".to_string()], vec!["letout-cut".to_string()]));
    assert_eq!(ids(&st.asks), ["letout-going", "letout-waits", "letout-here"]);
    // Taking in another ask doesn't drop a lapsed one before its sender is told.
    st.ask(ask("late", "f", 1_000));
    st.prune(&Board::default(), |_| false, 2_000 + KEEP_MS);
    assert!(ids(&st.asks).contains(&"letout-late".to_string()) && !ids(&st.asks).contains(&"letout-here".to_string()));
}

#[test]
fn its_line_says_the_machine_for_a_device_that_knows_no_more() {
    let p = ask("1", "The API changed.", 1_000).pending(None);
    assert_eq!(p.label, "Send to “Redo the hero” on Mini · leaves northwind");
    assert_eq!(p.input.as_deref(), Some("The API changed."));
    let there = p.leaves.unwrap().there.unwrap();
    assert_eq!((there.machine.as_str(), there.account.as_str(), there.kept, there.until), ("Mini", "lab", KeptThere::Unsaid, 1_000 + KEEP_MS));
    // What a later version says of the boundary there reads as not said.
    assert_eq!(serde_json::from_str::<KeptThere>(r#"{"is":"shared","name":"x"}"#).unwrap(), KeptThere::Unsaid);
}

/// What's answered by whom, and what its agent is told of each end a message comes to.
#[test]
fn only_you_send_it_and_its_agent_hears_what_came_of_it() {
    if !in_its_own_home("only_you_send_it_and_its_agent_hears_what_came_of_it") {
        return;
    }
    super::super::start(None);
    let engine = Handle::for_tests_extracted(Board { lanes: vec![lane("/tmp/forms", vec![Session { account: "work".into(), ..session(FROM) }])], ..Default::default() });
    let says = Told::default();
    let answer = |id: &str, from: &From, answer: api::Answer| {
        let params = serde_json::json!({});
        answer_with(&engine, &Call { key: FROM, params: &params, from }, FROM, id, answer, None, &says)
    };
    let hold = |id: &str, text: &str| assert_eq!(keep(&engine, ask(id, text, now_ms())), Ok(Asked::Asked));
    let waits = || pending_for(&engine.board(), FROM).map(|p| p.id);

    // Neither its agent, a command of anyone's nor another Mac answers it, yes or no.
    hold("1", "The API changed.");
    for from in [From::Device, From::Command(None), From::Command(Some(FROM.into()))] {
        for a in [api::Answer::Allow, api::Answer::Deny] {
            assert!(answer("letout-1", &from, a).is_err(), "{from:?} {a:?}");
        }
    }
    // The command is turned down before that, a no too, which it may say to other asks.
    let no = |id: &str| crate::actions::deny_only(&serde_json::json!({ "id": id, "answer": "deny" }));
    assert!(no("letout-1").is_err() && no("letout-none").is_ok() && no("call-1").is_ok());
    assert!(answer("letout-1", &From::Here, api::Answer::Always).is_err(), "each is answered once");
    assert!(says.take().is_empty() && says.crossed.lock().unwrap().is_empty());
    assert_eq!(waits().as_deref(), Some("letout-1"));

    // Not reached, it's held still, and its agent is told once; then it goes, as it was held.
    *says.across.lock().unwrap() = vec![Err(NoAnswer::Not("Mini isn't connected.".into())), Err(NoAnswer::Not("Mini isn't connected.".into())), Ok("Sent to “Redo the hero”.".into())];
    assert!(answer("letout-1", &From::Phone, api::Answer::Allow).unwrap_err().contains("held for you still"));
    let told = says.take();
    assert!(told.len() == 1 && told[0].0 == FROM && told[0].1.contains("couldn't be sent: Mini isn't connected.") && told[0].1.contains("Don't send it again"), "{told:?}");
    assert_eq!(pending_for(&engine.board(), FROM).unwrap().leaves.unwrap().there.unwrap().failed.as_deref(), Some("Mini isn't connected."));
    assert!(answer("letout-1", &From::Here, api::Answer::Allow).is_err() && says.take().is_empty(), "not told again");
    assert_eq!(answer("letout-1", &From::Here, api::Answer::Allow).unwrap(), "Sent it to “Redo the hero” on Mini.");
    assert!(says.crossed.lock().unwrap().iter().all(|c| *c == (TO.to_string(), "The API changed.".to_string())));
    let told = says.take();
    assert!(told.len() == 1 && told[0].1.contains("it was sent, as yours. Mini says: Sent to “Redo the hero”. If it answers"), "{told:?}");
    assert!(answer("letout-1", &From::Here, api::Answer::Allow).is_err(), "once");
    assert!(lets_reply(&sends(true), &[TO.into()], FROM));

    // Asked and never heard of, it isn't held to go twice.
    hold("2", "And the footer?");
    says.across.lock().unwrap().push(Err(NoAnswer::Lost("Mini went away.".into())));
    assert!(answer("letout-2", &From::Here, api::Answer::Allow).unwrap_err().contains("may have arrived"));
    assert!(waits().is_none());
    assert!(says.take()[0].1.contains("couldn't tell whether it arrived. Don't send it again"));

    // Kept in, nothing goes.
    hold("3", "Never mind.");
    answer("letout-3", &From::Here, api::Answer::Deny).unwrap();
    assert!(says.take()[0].1.contains("it wasn't sent") && waits().is_none());
    assert_eq!(says.crossed.lock().unwrap().len(), 4);
    let kept: Store = serde_json::from_str(&std::fs::read_to_string(path()).unwrap()).unwrap();
    assert!(kept.asks.is_empty() && kept.replies.len() == 1);
    ran();
}

/// A picture goes as you saw it: changed in its place since, or gone, the message stays, and what
/// you then see is asked about anew.
#[test]
fn a_picture_changed_since_you_were_asked_keeps_the_message_here() {
    if !in_its_own_home("a_picture_changed_since_you_were_asked_keeps_the_message_here") {
        return;
    }
    super::super::start(None);
    let png = |last: u8| [b"\x89PNG\r\n\x1a\n".as_slice(), &[last]].concat();
    let images = crate::attachments::images_dir();
    std::fs::create_dir_all(&images).unwrap();
    let file = images.join("0123456789abcdef.png");
    std::fs::write(&file, png(1)).unwrap();
    let text = "It fails so:\n![error.png](images/0123456789abcdef.png)";
    let files = going(text, "Mini").unwrap();
    assert_eq!((files[0].file.name.as_str(), files[0].file.size), ("error.png", 9));
    // What's in any other file isn't what you'd read on the card, so one is never held.
    let log = crate::attachments::files_dir().join("0123456789abcdef");
    std::fs::create_dir_all(&log).unwrap();
    std::fs::write(log.join("a.log"), "x").unwrap();
    assert!(going("[a.log](files/0123456789abcdef/a.log)", "Mini").unwrap_err().contains("“a.log” is a file, and only images go to Mini"));

    let engine = Handle::for_tests_extracted(Board { lanes: vec![lane("/tmp/forms", vec![session(FROM)])], ..Default::default() });
    let mut a = ask("1", text, now_ms());
    a.there.as_mut().unwrap().files = files;
    keep(&engine, a).unwrap();
    let says = Told::default();
    let yes = |id: &str| send(&engine, &says, FROM, id);
    std::fs::write(&file, png(2)).unwrap();
    assert!(yes("letout-1").unwrap_err().contains("A picture in it changed"));
    assert!(yes("letout-1").is_err(), "that approval was for the other picture");
    let p = pending_for(&engine.board(), FROM).unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(yes(&p.id).is_err() && says.crossed.lock().unwrap().is_empty());
    std::fs::write(&file, png(2)).unwrap();
    says.across.lock().unwrap().push(Ok(String::new()));
    yes(&pending_for(&engine.board(), FROM).unwrap().id).unwrap_err();
    yes(&pending_for(&engine.board(), FROM).unwrap().id).unwrap();
    assert_eq!(says.crossed.lock().unwrap().len(), 1);
    ran();
}
