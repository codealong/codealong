//! Who a call is from, and the calls that are only some callers' to make: your user's and never an
//! agent's (`user_only`, and `team_caller` for a project's team), or a click's in one of Codealong's
//! own windows (`app_only`). Each call that isn't anyone's asks one of these first. A request the
//! `codealong` command is refused (actions.rs `Request::command`) is asked through `ask_as_window`,
//! or after `windows_own`, which hold whatever isn't a window to what the command may ask, in the
//! words it's refused in. A call that asks one without a check fails a test here.

use serde::Serialize;
use serde_json::Value;

use super::{Caller, Ctx};
use crate::actions;

/// What the server answers the app for a call only a window makes (`app_only`) that
/// comes while the app isn't connected to it as a view: the server started again, or let the view go
/// for falling behind, and the app connects again within moments. Nothing was done, so the app
/// sends it again then (view.rs `call`).
pub const NOT_CONNECTED: &str = "Codealong's windows aren't connected to its server yet. Try again in a moment.";

/// Refuses calls that only your user may make (putting a session under a bot) when the caller
/// resolves to an agent session or cannot be verified.
pub(super) fn ensure_user_caller(c: &Ctx) -> Result<(), String> {
    user_only(c, "Only your user can put a session under a bot: in Codealong, or with `codealong bot attach` in their own terminal.")
}

pub(super) fn user_only(c: &Ctx, refused: &str) -> Result<(), String> {
    if caller_session(c)?.is_some() { return Err(refused.into()); }
    Ok(())
}

/// Refuses a call that only your click in one of Codealong's own windows makes (a PR's merge box,
/// a bot's ask's merge): from an agent's session, as `user_only` does, and from any process that isn't an app
/// connected to this server as its view (`views::list`), as the server saw it (`views::seen_as_app`),
/// such as a script or a schedule's shell check, which no command of `codealong` stands for.
pub(super) fn app_only(c: &Ctx, refused: &str) -> Result<(), String> {
    user_only(c, refused)?;
    match c.caller {
        Caller::Pid(pid) if !crate::views::is_window(pid) => Err(refused.into()),
        Caller::Connecting(_) => Err(NOT_CONNECTED.into()),
        _ => Ok(()),
    }
}

/// Holds whatever isn't one of Codealong's own windows to what the command may ask of request
/// `name` with these params: what it's refused, only a window asks (`app_only`), and the rest
/// (ending a listening, denying a call) is anyone's.
pub(super) fn windows_own(c: &Ctx, name: &str, params: &Value) -> Result<(), String> {
    actions::command_may(name, params).or_else(|why| app_only(c, &why))
}

/// `actions::run` for a call whose request the command is refused, with some params or any:
/// `windows_own`, then the request.
pub(super) fn ask_as_window(c: &Ctx, name: &str, key: &str, params: impl Serialize) -> Result<Value, String> {
    let params = actions::to_value(params)?;
    windows_own(c, name, &params)?;
    actions::run(&c.engine, &c.peers, name, key, params)
}

/// `ask_as_window`, of another device rather than of a session or worktree.
pub(super) fn ask_device_as_window(c: &Ctx, name: &str, device: &str, params: impl Serialize) -> Result<Value, String> {
    let params = actions::to_value(params)?;
    windows_own(c, name, &params)?;
    actions::run_on(&c.engine, &c.peers, name, Some(device), params)
}

/// Whether `codealong terminal attach` may show a terminal in the one it runs in, which types
/// there as you: in your own terminal, by the process that asks, and never in an agent's session.
pub(crate) fn may_attach(c: &Ctx) -> Result<(), String> {
    user_only(c, "Attaching to one of Codealong's terminals is its user's to do, in their own terminal: what's typed there goes to its program as theirs.")
}

/// Refuses anything about a call (call.rs) that isn't asked in one of Codealong's own windows: it
/// turns the microphone on and sends what it hears to a voice's provider, on an account's plan.
pub(super) fn yours_to_call(c: &Ctx) -> Result<(), String> {
    app_only(c, "A call is yours to make, in Codealong's windows: it turns this Mac's microphone on.")
}

/// Whether the call is one of Codealong's own windows' (`app_only`), for a call that's open to
/// others in part.
pub(super) fn by_app(c: &Ctx) -> bool {
    app_only(c, "").is_ok()
}

pub(super) fn caller_session(c: &Ctx) -> Result<Option<String>, String> {
    match &c.caller {
        Caller::User => Ok(None),
        Caller::Agent(key) => Ok(Some(key.clone())),
        Caller::Unverified => Err("Couldn't verify caller process.".into()),
        Caller::Pid(pid) | Caller::Connecting(pid) => {
            let (board, archived) = c.engine.snapshot();
            crate::caller::caller_session_for_pid(&board, archived.iter().map(|(_, s)| s), *pid)
        }
    }
}

pub(super) fn team_caller(c: &Ctx) -> Result<(), String> {
    ensure_user_caller(c).map_err(|_| "Only a person in Codealong can use project sharing.".into())
}

/// The teammate's session a key names, for a person to read; none for any other key.
pub(super) fn theirs(c: &Ctx, key: &str) -> Result<Option<crate::sharing::teamlanes::Key>, String> {
    let key = crate::sharing::teamlanes::Key::parse(key);
    if key.is_some() { team_caller(c)?; }
    Ok(key)
}

/// `asked` is a click in the app's own windows: whatever else calls the server isn't you, and
/// macOS's question on another machine isn't its to bring up.
pub(super) fn app_only_asked(c: &Ctx, asked: bool) -> Result<(), String> {
    if asked { app_only(c, "A file in a folder macOS protects is shown only by a click in Codealong's windows.") } else { Ok(()) }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use codealong_peer::api;
    use regex::Regex;
    use serde_json::json;

    use super::*;
    use crate::calls::{call, NAMES};
    use crate::{engine, model, peers, views};

    const GONE: &str = "claude:claude:gone";
    const UNVERIFIED: &str = "Couldn't verify caller process.";

    /// Where a call's request may be asked: the calls, and what they hand their peers to.
    const FILES: [(&str, &str); 11] = [
        ("calls", include_str!("../calls.rs")),
        ("who", include_str!("who.rs")),
        ("bots", include_str!("bots.rs")),
        ("terminal", include_str!("terminal.rs")),
        ("retention", include_str!("retention.rs")),
        ("archive_checks", include_str!("archive_checks.rs")),
        ("remote_terminals", include_str!("../remote_terminals.rs")),
        ("home", include_str!("../bots/home.rs")),
        ("linked", include_str!("../actions/linked.rs")),
        ("files", include_str!("../actions/files.rs")),
        ("device", include_str!("../actions/device.rs")),
    ];

    /// Which of them name each other's functions without saying where they are.
    const CALLS: [&str; 6] = ["calls", "who", "bots", "terminal", "retention", "archive_checks"];
    const ACTIONS: [&str; 3] = ["linked", "files", "device"];

    /// The calls that ask for what the command is refused, but aren't the windows' alone, and why.
    const NOT_THE_WINDOWS_ALONE: [(&str, &str); 6] = [
        ("loud_sessions", "`codealong session loud`, in your own terminal"),
        ("bot_home", "`codealong bot move`, in your own terminal"),
        ("bot_schedules", "your user's (`user_only`)"),
        ("remove_worktree", "never with `discard`, so it asks only for what the command may"),
        ("session_picture", "never with `asked`, so it asks only for what the command may"),
        ("bot_op", "by the change: `codealong bot edit` saves a bot with its picture through it"),
    ];

    /// What only a window is let do: each call with arguments the command would be refused for, the
    /// words, and whether it can go on here as a window's without doing anything.
    fn the_windows_own() -> Vec<(&'static str, Value, String, bool)> {
        let why = |name: &str, params: Value| actions::command_may(name, &params).expect_err(name);
        let any = |name: &str| why(name, Value::Null);
        let at = json!({ "cursor": 1, "n": 0, "path": "/w/Notes" });
        let in_protected = "A file in a folder macOS protects is shown only by a click in Codealong's windows.".to_string();
        let under = json!({ "laneId": "/r/app", "account": "claude", "place": "background", "prompt": "hi", "from": "bot:b-gone", "helper": true, "report": true });
        let calling = "A call is yours to make, in Codealong's windows: it turns this Mac's microphone on.".to_string();
        vec![
            ("session_answer", json!({ "key": GONE, "id": "ask-1", "answer": "allow" }), why(api::SESSION_ANSWER, json!({ "id": "ask-1", "answer": "allow" })), true),
            ("session_discard_held", json!({ "key": GONE, "id": "h1" }), any(api::SESSION_DISCARD_HELD), true),
            ("session_use_held", json!({ "key": GONE, "pendingId": "ask-1", "heldId": "h1" }), any(api::SESSION_USE_HELD), true),
            ("set_session_accept_all", json!({ "key": GONE, "on": true }), any(api::SESSION_ACCEPT_ALL), true),
            ("set_session_done_after", json!({ "key": GONE, "armed": true }), any(api::SESSION_DONE_AFTER), true),
            ("send_to_session", json!({ "key": GONE, "text": "hi" }), "Writing to a session as yourself is for Codealong's windows: use `codealong session send` from a terminal or session.".into(), true),
            ("resume_session", json!({ "key": GONE, "resume": { "place": "codealong" }, "prompt": "hi" }), any(api::SESSION_RESUME), true),
            ("switch_session_place", json!({ "key": GONE, "place": "codealong" }), any(actions::SWITCH_PLACE), true),
            ("switch_session_mode", json!({ "key": GONE, "mode": "plan" }), any(api::SESSION_MODE), true),
            ("run_command", json!({ "key": GONE, "folder": "", "text": "true", "block": false }), any(api::SESSION_RUN), true),
            ("move_session", json!({ "key": GONE, "account": "claude" }), any(actions::MOVE), true),
            ("urgent_sessions", json!({ "keys": [], "urgent": true }), any(api::SESSION_URGENT), true),
            ("session_delete", json!({ "key": GONE, "stop": false }), "Deleting a session is its user's to do, in Codealong's windows: it can't be undone.".into(), true),
            ("delete_worktree", json!({ "laneId": "/r/gone", "dryRun": true, "seen": "" }), why(api::WORKTREE_REMOVE, json!({ "discard": true })), true),
            ("side_ask", json!({ "key": GONE, "text": "hi" }), any(api::SIDE_ASK), true),
            ("side_stop", json!({ "key": GONE }), any(api::SIDE_STOP), true),
            ("side_unqueue", json!({ "key": GONE, "id": "q1" }), any(api::SIDE_UNQUEUE), true),
            ("side_steer", json!({ "key": GONE, "id": "q1" }), any(api::SIDE_STEER), true),
            ("side_forget", json!({ "key": GONE, "id": "s1" }), any(api::SIDE_FORGET), true),
            ("side_close", json!({ "key": GONE }), any(api::SIDE_CLOSE), true),
            // A PR's conversation is asked and closed as a session's is. With nothing to ask, none starts.
            ("pr_side_ask", json!({ "key": "acme/app#1", "account": "claude", "text": "" }), any(api::SIDE_ASK), true),
            ("pr_side_close", json!({ "key": "acme/app#1" }), any(api::SIDE_CLOSE), true),
            ("terminal_open", json!({ "key": GONE, "folder": "/" }), any(api::TERMINAL_OPEN), true),
            ("terminal_watch", json!({ "id": "t-gone", "on": true }), any(api::TERMINAL_WATCH), true),
            ("terminal_input", json!({ "id": "t-gone", "inputs": [] }), any(api::TERMINAL_INPUT), true),
            ("terminal_input", json!({ "id": "@a1b2c3d4e5:t-gone", "inputs": [] }), any(api::TERMINAL_INPUT), true),
            ("terminal_paste", json!({ "id": "t-gone", "text": "ls", "force": true }), any(api::TERMINAL_INPUT), true),
            // These two are kept for the next terminal opened too, which other tests open.
            ("terminal_resize", json!({ "id": "t-gone", "size": { "cols": 80, "rows": 24, "cellWidth": 8, "cellHeight": 16 } }), any(api::TERMINAL_RESIZE), false),
            ("terminal_theme", json!({ "id": "t-gone", "theme": { "fg": 0, "bg": 0 } }), any(api::TERMINAL_WATCH), false),
            ("terminal_copy", json!({ "id": "t-gone" }), any(api::TERMINAL_READ), true),
            ("terminal_text", json!({ "id": "t-gone" }), any(api::TERMINAL_READ), true),
            ("terminal_close", json!({ "id": "t-gone" }), any(api::TERMINAL_CLOSE), true),
            ("listen", json!({ "key": GONE, "on": true }), why(actions::LISTEN, json!({ "on": true })), true),
            // The microphone, the calendar and a call would start.
            ("meeting", json!({ "id": "m1", "take": true }), any(actions::MEETING), false),
            ("listen_now", json!({}), any(actions::LISTEN_NOW), false),
            ("calendar_access", json!({}), any(actions::CALENDAR), false),
            ("call_plan", json!({ "with": GONE }), calling.clone(), false),
            ("call_start", json!({ "with": GONE, "offer": "" }), calling.clone(), false),
            ("device_sign_in", json!({ "device": "a1b2c3d4e5", "account": "claude" }), any(api::ACCOUNT_SIGN_IN), true),
            ("device_sign_in_code", json!({ "device": "a1b2c3d4e5", "id": "s1", "code": "1" }), any(api::ACCOUNT_SIGN_IN_CODE), true),
            ("device_sign_in_state", json!({ "device": "a1b2c3d4e5", "id": "s1" }), any(api::ACCOUNT_SIGN_IN_STATE), true),
            ("device_sign_in_cancel", json!({ "device": "a1b2c3d4e5", "id": "s1" }), any(api::ACCOUNT_SIGN_IN_CANCEL), true),
            ("device_report", json!({ "device": "a1b2c3d4e5", "days": 7, "analytics": false }), "Read linked computers in the Analytics window.".into(), true),
            ("device_pulse", json!({ "device": "a1b2c3d4e5" }), "See another machine's heartbeat on its card in Codealong.".into(), true),
            ("device_pulse_card", json!({ "device": "a1b2c3d4e5" }), "See another machine's heartbeat on its card in Codealong.".into(), true),
            ("session_folder", json!({ "key": GONE, "at": at, "asked": true }), in_protected.clone(), true),
            ("session_folder_tree", json!({ "key": GONE, "at": at, "asked": true }), in_protected.clone(), true),
            ("session_file_pull", json!({ "key": GONE, "at": at, "asked": true }), in_protected, true),
            ("bot_settings", json!({ "bot": "@a1b2c3d4e5:b-gone" }), "Change a linked bot in its Bot settings.".into(), true),
            ("bot_notes", json!({ "bot": "@a1b2c3d4e5:b-gone" }), "Read a linked bot's notes in its Bot settings.".into(), true),
            ("bot_op", json!({ "op": { "op": "send", "id": "b-gone", "text": "hi" } }), any(api::BOT_SEND), true),
            ("bot_op", json!({ "op": { "op": "send", "id": "@a1b2c3d4e5:b-gone", "text": "hi" } }), any(api::BOT_SEND), true),
            ("bot_op", json!({ "op": { "op": "make", "bot": { "name": "Triage" }, "wakes": [], "first": "hi" } }), any(api::BOT_SEND), false),
            ("bot_op", json!({ "op": { "op": "make", "bot": { "name": "Triage" }, "wakes": [{ "name": "Triage", "rule": "fri 16:00", "prompt": "hi" }], "first": " " } }), any(api::BOT_SEND), false),
            ("bot_op", json!({ "op": { "op": "hand-over", "hand": { "do": "give", "to": "b-gone", "brief": "hi" } } }), any(api::BOT_SEND), true),
            ("bot_op", json!({ "op": { "op": "hand-over", "hand": { "do": "withdraw", "id": "ho-gone", "reason": "" } } }), any(api::BOT_SEND), true),
            ("bot_op", json!({ "op": { "op": "answer", "id": "b-gone", "ask_id": "a1" } }), any(api::BOT_ANSWER), true),
            ("bot_op", json!({ "op": { "op": "dismiss-ask", "id": "b-gone", "ask_id": "a1" } }), any(api::BOT_DISMISS), true),
            ("bot_op", json!({ "op": { "op": "pause", "id": "b-gone", "paused": true } }), any(api::BOT_PAUSE), true),
            ("bot_op", json!({ "op": { "op": "fresh", "id": "b-gone" } }), any(api::BOT_FRESH), true),
            ("send_to_bot", json!({ "id": "b-gone", "text": "hi" }), "Writing to a bot as yourself is for Codealong's windows: use `codealong bot send` from a terminal or session.".into(), true),
            ("bot_archive", json!({ "bot": "b-gone", "ask": "a1", "keys": [] }), "Sessions a bot's ask offers to archive are archived only by your click on the ask in Codealong.".into(), true),
            ("start_from_quick", json!({ "spec": under }), "Starting a session under a bot from the quick panel is for Codealong's windows: use `codealong start --helper --report` from the bot itself.".into(), true),
        ]
    }

    /// A file's functions by name, without its tests and comments.
    fn functions(file: &str) -> BTreeMap<&str, String> {
        let code = file.split("\n#[cfg(test)]\nmod tests").next().unwrap_or_default();
        let lines: Vec<&str> = code.lines().filter(|l| !l.trim_start().starts_with("//")).collect();
        let named = Regex::new(r"^( *)(?:pub(?:\([a-z]+\))? )?fn (\w+)").unwrap();
        let mut found: BTreeMap<&str, String> = BTreeMap::new();
        for (at, line) in lines.iter().enumerate() {
            let Some(c) = named.captures(line) else { continue };
            let close = format!("{}}}", &c[1]);
            let end = if line.ends_with('}') { at } else { (at..lines.len()).find(|&i| lines[i] == close).unwrap_or_else(|| panic!("where `{line}` ends")) };
            found.entry(c.get(2).unwrap().as_str()).or_default().push_str(&lines[at..=end].join("\n"));
        }
        found
    }

    /// The requests in `actions.rs`'s table that say what the command may ask of them, by the names
    /// of their constants.
    fn refused_requests() -> BTreeSet<&'static str> {
        let (_, table) = include_str!("../actions.rs").split_once("const REQUESTS: &[Request] = &[").expect("the table");
        let (table, _) = table.split_once("\n];").expect("where the table ends");
        let named = |entry: &'static str| entry.split_once("name: ")?.1.split(',').next()?.rsplit("::").next();
        table.split("Request {").filter(|e| e.contains(" command: ")).filter_map(named).collect()
    }

    /// The requests of `refused` that function `name` of `file` asks for, itself or through the
    /// functions of `FILES` it calls.
    fn asked_by(files: &BTreeMap<&str, BTreeMap<&str, String>>, refused: &BTreeSet<&'static str>, file: &str, name: &str, seen: &mut BTreeSet<(String, String)>) -> BTreeSet<String> {
        if !seen.insert((file.into(), name.into())) {
            return BTreeSet::new();
        }
        let body = &files[file][name];
        let mut found: BTreeSet<String> = Regex::new(r"\b(?:api|actions)::([A-Z_]+)\b").unwrap().captures_iter(body).map(|c| c[1].to_string()).filter(|r| refused.contains(r.as_str())).collect();
        let called = Regex::new(r"(\.)?(?:\b(\w+)::)?\b([a-z_]\w*)(?:::<[^(]*>)?\(").unwrap();
        for c in called.captures_iter(body) {
            let (method, of, called) = (c.get(1).is_some(), c.get(2).map(|m| m.as_str()), &c[3]);
            let places = match of {
                _ if method => vec![],
                Some("actions") => ACTIONS.to_vec(),
                Some("calls") => CALLS.to_vec(),
                Some(of) => vec![of],
                None if CALLS.contains(&file) => [&[file][..], &CALLS].concat(),
                None if ACTIONS.contains(&file) => [&[file][..], &ACTIONS].concat(),
                None => vec![file],
            };
            if let Some(place) = places.into_iter().find(|p| files.get(p).is_some_and(|f| f.contains_key(called))) {
                found.extend(asked_by(files, refused, place, called, seen));
                continue;
            }
            let runs = (of == Some("actions") || of.is_none() && ACTIONS.contains(&file)) && ["run", "run_on", "run_keys", "run_keys_heard", "ask_device"].contains(&called);
            let handed = body[c.get(0).unwrap().end()..].split(['(', ')']).next().unwrap_or_default().split(',').any(|a| ["c", "&c.peers", "c.peers", "c.peers.clone", "&c.asker", "c.asker"].contains(&a.trim()));
            assert!(runs || !handed, "{name} hands its peers to {called}, which this test doesn't read: add its file to FILES, so what it asks for is seen.");
        }
        found
    }

    /// A call that asks a request the command is refused (actions.rs `Request::command`) is one
    /// that checks who calls: in `the_windows_own`, where the test after this has others call it, or
    /// with why it's not the windows' alone. A new one fails here until it's in either.
    #[test]
    fn a_call_that_asks_for_what_the_command_is_refused_checks_who_calls() {
        let refused = refused_requests();
        for (name, is) in [("SESSION_RESUME", true), ("TERMINAL_INPUT", true), ("LISTEN", true), ("LEDGER_REPORT", true), ("SESSION_PAGE", false), ("START", false)] {
            assert_eq!(refused.contains(name), is, "{name}");
        }
        let files: BTreeMap<&str, BTreeMap<&str, String>> = FILES.iter().map(|(name, text)| (*name, functions(text))).collect();
        let checked: BTreeSet<&str> = the_windows_own().iter().map(|(name, ..)| *name).collect();
        let excused: BTreeMap<&str, &str> = NOT_THE_WINDOWS_ALONE.into();
        let asks: BTreeMap<&str, BTreeSet<String>> = NAMES.iter().map(|name| (*name, asked_by(&files, &refused, "calls", name, &mut BTreeSet::new()))).filter(|(_, asks)| !asks.is_empty()).collect();
        for (name, asks) in &asks {
            assert!(
                checked.contains(name) || excused.contains_key(name),
                "{name} asks for {asks:?}, which the `codealong` command is refused: have it asked through `ask_as_window` (calls/who.rs), and add it to `the_windows_own`."
            );
        }
        // Codealong's own terminals here, and a PR's side conversation, are reached without a request.
        for name in NAMES.iter().filter(|n| n.starts_with("terminal_") || n.starts_with("pr_side_")) {
            assert!(checked.contains(name), "{name} is a window's own, as the rest named like it are: add it to `the_windows_own`.");
        }
        for name in excused.keys() {
            assert!(asks.contains_key(name), "{name} asks for nothing the command is refused any more: take it out of NOT_THE_WINDOWS_ALONE.");
        }
    }

    fn ctx(board: model::Board, caller: Caller) -> Ctx {
        Ctx { engine: engine::Handle::over(board), peers: peers::Peers::for_tests(), reviews: Default::default(), caller }
    }

    /// A board with a session whose agent is this test's process.
    fn with_agent() -> model::Board {
        let agent = model::Session { live: true, pid: Some(std::process::id()), ..crate::fixtures::session("claude:claude:agent") };
        model::Board { lanes: vec![crate::fixtures::lane("/r/app", vec![agent])], ..Default::default() }
    }

    /// An app connected as a view, which the server saw is this build's (`window`) or didn't
    /// (views.rs `seen_as_app`), while `during` runs with its pid: this test's runner, whose process
    /// is there as an app's is.
    fn connected(window: bool, during: impl FnOnce(u32)) {
        let app = crate::procs::parent_pid(std::process::id()).expect("the test's runner");
        let (server, client) = crate::os::sock::UnixStream::pair().unwrap();
        std::thread::spawn(move || views::serve(server, views::Info { pid: app, since: 1, window, ..Default::default() }, Vec::new));
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !views::list().iter().any(|v| v.pid == app) && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        during(app);
        drop(client);
        views::test_gone(app);
    }

    fn said(c: &Ctx, name: &str, args: &Value) -> Result<Value, String> {
        call(c, name, args.clone()).expect("a call the server knows")
    }

    /// Everything but one of Codealong's own windows is refused them, before anything is looked for:
    /// an agent's session, a process that's no window (a script, your own terminal) or that the
    /// server didn't see as this build's app, and a caller whose process can't be told. A window,
    /// whichever it is, gets past the check.
    #[test]
    fn only_codealongs_windows_ask_for_what_is_theirs() {
        let _t = views::test_turn();
        let me = std::process::id();
        let own = the_windows_own();
        let refused = |c: &Ctx| {
            for (name, args, why, _) in &own {
                assert_eq!(said(c, name, args).unwrap_err(), *why, "{name} {args} from {:?}", c.caller);
            }
        };
        refused(&ctx(with_agent(), Caller::Pid(me)));
        refused(&ctx(with_agent(), Caller::Connecting(me)));
        refused(&ctx(Default::default(), Caller::Agent("claude:claude:agent".into())));
        refused(&ctx(Default::default(), Caller::Pid(me)));
        connected(false, |app| refused(&ctx(Default::default(), Caller::Pid(app))));
        // The app, before its view is connected again, is told to ask again then.
        let (unverified, connecting) = (ctx(Default::default(), Caller::Unverified), ctx(Default::default(), Caller::Connecting(me)));
        for (name, args, ..) in &own {
            assert_eq!(said(&unverified, name, args).unwrap_err(), UNVERIFIED, "{name}");
            assert_eq!(said(&connecting, name, args).unwrap_err(), NOT_CONNECTED, "{name}");
        }
        connected(true, |app| {
            let window = ctx(Default::default(), Caller::Pid(app));
            for (name, args, why, _) in own.iter().filter(|(.., goes_on)| *goes_on) {
                let got = said(&window, name, args);
                assert!(!got.as_ref().is_err_and(|e| e == why || e == NOT_CONNECTED), "{name} {args} from the window: {got:?}");
            }
            for name in [api::TERMINAL_RESIZE, actions::MEETING, actions::LISTEN_NOW, actions::CALENDAR, api::CALL_START] {
                assert_eq!(windows_own(&window, name, &Value::Null), Ok(()), "{name}");
            }
        });
    }

    /// What the command may ask stays anyone's: ending a listening, hearing a recording, denying a
    /// call, a worktree with nothing in it to lose, a file macOS doesn't ask about, a bot's settings.
    #[test]
    fn what_the_command_may_ask_is_still_anyones() {
        let agent = ctx(with_agent(), Caller::Pid(std::process::id()));
        let script = ctx(Default::default(), Caller::Pid(std::process::id()));
        let at = json!({ "cursor": 1, "n": 0, "path": "/w/a.png" });
        let refusals: Vec<String> = the_windows_own().into_iter().map(|(_, _, why, _)| why).collect();
        for c in [&agent, &script] {
            for (name, args) in [
                ("listen", json!({ "key": GONE, "on": false })),
                ("listen", json!({ "key": GONE, "on": true, "ask": { "file": "/w/gone.m4a" } })),
                ("session_answer", json!({ "key": GONE, "id": "ask-1", "answer": "deny" })),
                ("remove_worktree", json!({ "laneId": "/r/gone", "dryRun": true })),
                ("session_folder", json!({ "key": GONE, "at": at, "asked": false })),
                ("bot_op", json!({ "op": { "op": "save", "bot": { "id": "b-gone", "name": "" } } })),
            ] {
                let got = said(c, name, &args);
                assert!(!got.as_ref().is_err_and(|e| refusals.contains(e)), "{name} {args}: {got:?}");
            }
        }
    }

    /// A terminal is attached to in your own terminal, by the process that asks: never in an
    /// agent's session, nor for a process that can't be told.
    #[test]
    fn a_terminal_is_attached_to_by_its_user() {
        let me = Caller::Pid(std::process::id());
        assert_eq!(may_attach(&ctx(Default::default(), me.clone())), Ok(()));
        assert!(may_attach(&ctx(with_agent(), me)).unwrap_err().contains("in their own terminal"));
        assert_eq!(may_attach(&ctx(Default::default(), Caller::Unverified)).unwrap_err(), UNVERIFIED);
    }
}
