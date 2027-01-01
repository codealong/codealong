//! Asking one linked device for something: the request, and, where no answer comes, whether the
//! device ever had it (`NoAnswer`), since what it may have done isn't asked twice. And what a
//! message you let out of a boundary for a session there (letout/there.rs) goes by beside that: the
//! session as its device's feed last had it.

use super::*;

/// Why a request to another device has no answer of its own.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NoAnswer {
    /// It wasn't done: the device isn't there to ask, or turned it down.
    Not(String),
    /// It went, and the device went away or didn't say in time: it may have done it.
    Lost(String),
}

impl NoAnswer {
    pub(crate) fn words(self) -> String {
        match self {
            NoAnswer::Not(why) | NoAnswer::Lost(why) => why,
        }
    }
}

/// A session on another device, or a bot of its, as its feed last had it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Found {
    /// The key it has there, a bot's by its id.
    pub(crate) own: String,
    pub(crate) title: String,
    /// The account it's on there; empty for a bot.
    pub(crate) account: String,
    pub(crate) archived: bool,
    /// It isn't running, and takes a message only by being resumed.
    pub(crate) stopped: bool,
}

impl Peers {
    /// `ask`, saying of one without an answer whether the device ever had it (`NoAnswer`), for
    /// what mustn't be asked twice.
    pub(crate) fn ask_sure(&self, short: &str, method: &str, params: Value, timeout: Duration) -> std::result::Result<Value, NoAnswer> {
        let inner = &self.0;
        let (id, rx, name) = {
            let mut st = inner.lock();
            let Some(key) = st.linked.iter().find(|l| short_of(&l.key) == short).map(|l| l.key.clone()) else {
                return Err(NoAnswer::Not("That device isn't linked with this one any more.".into()));
            };
            let name = inner.name_of(&st, &key);
            let Some(tx) = st.conns.get(&key).map(|c| c.tx.clone()) else {
                let seen = st.replicas.get(&key).map(|c| c.last_seen).filter(|t| *t > 0);
                return Err(NoAnswer::Not(match seen {
                    Some(t) => format!("{name} isn't connected; it was last seen {}.", crate::util::ago_words(t, now_ms())),
                    None => format!("{name} isn't connected."),
                }));
            };
            let id = inner.ids.fetch_add(1, Ordering::SeqCst);
            let (s, r) = channel();
            st.pending.insert(id, (key, PendingTx::One(s)));
            let _ = tx.send(Msg::Req { id, method: method.to_string(), params });
            (id, r, name)
        };
        match rx.recv_timeout(timeout) {
            Ok(r) => r,
            Err(_) => {
                inner.lock().pending.remove(&id);
                Err(NoAnswer::Lost(format!("{name} didn't answer in time.")))
            }
        }
    }

    /// The session `own` of the linked device `short`, by the key that device knows it by, or its
    /// bot `bot:<id or slug>`.
    pub(crate) fn find_there(&self, short: &str, own: &str) -> Option<Found> {
        let st = self.0.lock();
        let link = st.linked.iter().find(|l| short_of(&l.key) == short && !l.watches())?;
        let cached = st.replicas.get(&link.key)?;
        if let Some(bot) = own.strip_prefix(crate::bots::PREFIX) {
            let b = cached.replica.bots.iter().find(|b| b.id == bot || b.slug == bot)?;
            return Some(Found { own: format!("{}{}", crate::bots::PREFIX, b.id), title: b.name.clone(), account: String::new(), archived: false, stopped: false });
        }
        let s = cached.display().lanes.iter().flat_map(|l| &l.sessions).find(|s| s.key == own)?;
        Some(Found { own: own.to_string(), title: s.title.clone(), account: s.account.clone(), archived: s.archived, stopped: !s.live && !s.hosted && s.host_app.is_none() })
    }

    /// Whether your other devices may send this one's sessions anything: remote control, here.
    pub(crate) fn takes_messages(&self) -> bool {
        self.0.lock().cfg.remote_control
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::actions::{self, From, On};
    use crate::config::{self, AccountCfg, BoundaryCfg, Config};
    use crate::engine::Handle;
    use crate::model::{Session, Status};
    use crate::peers::tests::{device, join, key_of, lane, link, session, until, Device};
    use codealong_peer::api::{self, KeptThere, Pending};

    const FORMS: &str = "codex:work:forms";
    const HERO: &str = "claude:lab:hero";
    const PAYROLL: &str = "codex:work:payroll";

    /// A machine whose engine answers for it, with remote control on.
    fn machine(name: &str, sessions: Vec<Session>) -> (Device, Handle) {
        let d = device(name, vec![lane("/Users/sam/site", sessions)]);
        let on = DevicesCfg { remote_control: true, ..d.peers.0.lock().cfg.clone() };
        d.board.lock().unwrap().devices = on.clone();
        d.peers.configure(&on);
        let engine = Handle::for_tests_extracted(d.board.lock().unwrap().clone());
        *d.engine.lock().unwrap() = Some(engine.clone());
        (d, engine)
    }

    /// Between two machines, through the requests the command and the windows make: a boundary's
    /// message is held here and goes as the agent's own once you send it, into a boundary there
    /// too, and the session it went to may answer, which another may not. Both machines are this
    /// process, so they share its settings and its stores.
    #[test]
    fn a_message_let_out_goes_to_another_machine_and_its_answer_comes_back() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-let-there-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["peers::reach::tests::a_message_let_out_goes_to_another_machine_and_its_answer_comes_back", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            std::fs::remove_dir_all(&home).unwrap();
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), PathBuf::from(own), "never the real home folder");
        let account = |name: &str, harness: &str| AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        // An account called what a harness is, as most are, in the boundary: a message from another
        // machine's session on that harness isn't taken for its.
        let boundary = |send_to_machines| BoundaryCfg { name: "northwind".into(), accounts: vec!["work".into(), "codex".into()], require_commercial: false, send_to_machines, ..Default::default() };
        let set = |on: bool| {
            let mut cfg = Config { accounts: vec![account("work", "codex"), account("codex", "codex"), account("lab", "claude")], boundaries: vec![boundary(on)], ..Default::default() };
            cfg.sessions.resume_for_any_session = false;
            let _ = std::fs::remove_file(config::config_path());
            config::write(&cfg).unwrap();
        };
        set(false);

        // Nothing on either runs, so a message to one waits there for Resume & send, with who it's from.
        let stopped = |key: &str, account: &str, title: &str| Session { live: false, pid: None, account: account.into(), title: title.into(), ..session(key, Status::Stopped) };
        let (book, here) = machine("Book", vec![stopped(FORMS, "work", "Contact form")]);
        let (mini, there) = machine("Mini", vec![stopped(HERO, "lab", "Redo the hero"), stopped(PAYROLL, "work", "Payroll")]);
        join(&book, &mini);
        link(&book, &mini);
        until("each to list the other's sessions", || book.peers.view().lanes.len() == 1 && mini.peers.view().lanes.len() == 1);
        let (to_mini, to_book) = (short_of(&key_of(&mini)).to_string(), short_of(&key_of(&book)).to_string());
        crate::letout::start(Some(book.peers.clone()));
        crate::wakeask::start(there.clone());

        let says = |engine: &Handle, d: &Device, from: &str, to: &str, text: &str| actions::run_as(engine, &d.peers, &From::Command(Some(from.into())), api::AGENT_MESSAGE, On::Key(to), json!({ "text": text, "letOut": true }));
        let card = |engine: &Handle, d: &Device, key: &str| -> Option<Pending> { actions::typed(actions::run(engine, &d.peers, api::SESSION_PENDING, key, json!({})).unwrap()).unwrap() };
        let send = |id: &str| actions::run(&here, &book.peers, api::SESSION_ANSWER, FORMS, json!({ "id": id, "answer": "allow" }));
        let asked = || mini.asked.lock().unwrap().iter().filter(|(m, _)| m == api::AGENT_MESSAGE).map(|(_, v)| v["params"].clone()).collect::<Vec<_>>();
        let (hero, payroll) = (remote_key(&to_mini, HERO), remote_key(&to_mini, PAYROLL));

        // Off, it's turned down, saying where to turn it on; on, a helper there still is.
        let e = says(&here, &book, FORMS, &hero, "The API changed.").unwrap_err();
        assert!(e.contains("nothing was sent") && e.contains("Settings › Boundaries › northwind"), "{e}");
        set(true);
        let e = actions::run_as(&here, &book.peers, &From::Command(Some(FORMS.into())), api::HELPER_START, On::Key(&hero), json!({})).unwrap_err();
        assert_eq!(e, "A session in a boundary keeps its work on this machine.");

        // Held: nothing has gone, and the card says where it would.
        let said = says(&here, &book, FORMS, &hero, "The API changed.").unwrap();
        assert!(said["message"].as_str().unwrap().contains("holds your message for your user to read and send"), "{said}");
        assert!(asked().is_empty());
        let p = card(&here, &book, FORMS).unwrap();
        assert_eq!((p.label.as_str(), p.input.as_deref()), ("Send to “Redo the hero” on Mini · leaves northwind", Some("The API changed.")));
        let at = p.leaves.unwrap();
        assert_eq!(at.key, hero);
        let at = at.there.unwrap();
        assert_eq!((at.machine.as_str(), at.account.as_str(), at.kept, at.stopped, at.failed), ("Mini", "lab", KeptThere::None, true, None));

        // Sent, it's there as the agent's: its words, its session to answer, nothing of yours.
        send(&p.id).unwrap();
        let went = asked();
        assert_eq!((went.len(), &went[0]["text"], &went[0]["author"]["session"], &went[0]["letOut"]), (1, &json!("The API changed."), &json!(FORMS), &json!(true)));
        let held = card(&there, &mini, HERO).expect("it waits there to be resumed with it");
        assert_eq!((held.from_key.as_deref(), held.input.as_deref(), held.message), (Some(remote_key(&to_book, FORMS).as_str()), Some("The API changed."), true));
        assert!(send(&p.id).is_err() && asked().len() == 1, "once");

        // The session it went to may answer, here, where a boundary turns down any other's.
        let forms = remote_key(&to_book, FORMS);
        set(true);
        let e = says(&there, &mini, HERO, &forms, "Switched over.").map(|v| v["message"].clone()).unwrap();
        assert!(e.as_str().unwrap().contains("isn't running"), "{e}");
        assert_eq!(card(&here, &book, FORMS).and_then(|p| p.input).as_deref(), Some("Switched over."));
        // Payroll's own boundary holds its message there; another's from outside is turned down.
        let other = stopped("claude:lab:other", "lab", "Another");
        mini.board.lock().unwrap().lanes[0].sessions.push(other);
        let there = Handle::for_tests_extracted(mini.board.lock().unwrap().clone());
        *mini.engine.lock().unwrap() = Some(there.clone());
        let e = says(&there, &mini, "claude:lab:other", &forms, "Let me in.").unwrap_err();
        assert!(e.contains("in the boundary northwind"), "what an agent says of itself lets nothing in: {e}");

        // Into a boundary there, which the card names, it goes because you sent it.
        says(&here, &book, FORMS, &payroll, "The form is done.").unwrap();
        let p = card(&here, &book, FORMS).unwrap();
        let p = if p.leaves.is_some() { p } else { panic!("its card: {p:?}") };
        assert_eq!(p.leaves.unwrap().there.unwrap().kept, KeptThere::Same { name: "northwind".into() });
        send(&p.id).unwrap();
        assert_eq!(card(&there, &mini, PAYROLL).and_then(|p| p.input).as_deref(), Some("The form is done."));

        // One that doesn't promise `letOut` is its user's isn't believed.
        let conn = key_of(&book);
        mini.peers.0.lock().conns.get_mut(&conn).unwrap().knows.retain(|k| k != peerproto::LET_OUT);
        says(&here, &book, FORMS, &payroll, "And the footer.").unwrap();
        let p = card(&here, &book, FORMS).unwrap();
        let e = send(&p.id).unwrap_err();
        assert!(e.contains("in the boundary northwind") && e.contains("held for you still"), "{e}");

        // Away, it's held still, and goes once the machine is back.
        book.peers.0.lock().conns.get(&key_of(&mini)).unwrap().close.close("it slept");
        until("Mini to go", || book.peers.view().devices.iter().all(|d| !d.online));
        let before = asked().len();
        let e = send(&p.id).unwrap_err();
        assert!(e.contains("isn't connected") && e.contains("held for you still"), "{e}");
        assert_eq!(asked().len(), before);
        assert!(card(&here, &book, FORMS).unwrap().leaves.unwrap().there.unwrap().failed.unwrap().contains("isn't connected"));

        for d in [&book, &mini] {
            let _ = std::fs::remove_dir_all(&d.dir);
        }
        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    fn remote_key(short: &str, key: &str) -> String {
        peerfeed::remote_key(short, key)
    }
}
