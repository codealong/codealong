//! `codealong browser mcp`: Chrome DevTools MCP for a session on any account and harness, with
//! the pages it drives on its card. The harness runs it as an MCP server over stdio; it runs
//! chrome-devtools-mcp (`devtools::VERSION`, by npx) connected to the Chrome that's open, passes
//! every line between the two as it is, and tells the server the pages the session drove as they
//! change (devtools.rs `Driven`). Nothing the server says or doesn't say holds a line up: a
//! server that isn't running, or doesn't know the session yet, is asked again a little later.
//! And the server's side, `browser_pages_on`: which session sent them, found as `whoami` finds
//! it, or by the call it just made where no process above this one is the session's.

use std::io::{BufRead, Write};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::devtools::{Call, Driven, Page};
use crate::engine;
use crate::rpc::{Client, Heard, Stderr, Wire};
use crate::server::{self, Request};
use crate::start;
use crate::util::now_ms;

use super::*;
use crate::config::Config;

/// What chrome-devtools-mcp is told to connect to when the arguments don't say: the Chrome the
/// user has open, with its sign-ins, once they've turned on remote debugging at
/// chrome://inspect/#remote-debugging and allowed it. Arguments that pick another browser leave
/// it out (`devtools::picks_a_browser`).
const CONNECT: &str = "--autoConnect";

/// How long the server has to take a session's pages, and how often, and how many times, pages no
/// session was found for are sent again: a session the board doesn't show yet shows in seconds,
/// and a call in its session's record a moment after it's made, until its turn ends.
const ASK_WAIT: Duration = Duration::from_secs(5);
const AGAIN_AFTER: Duration = Duration::from_secs(2);
const TRIES: u32 = 60;

/// npx's file name: Windows has it as a batch file.
fn npx() -> &'static str {
    if crate::os::is_windows() { "npx.cmd" } else { "npx" }
}

/// chrome-devtools-mcp's command line, with `extra` (what follows `--`) after Codealong's.
/// Usage statistics are off (it sends them to Google by default), and the pages it opens open
/// behind the window you're in. npx is looked for in `given`, the PATH the harness ran this
/// with, so the Node.js a session has is the one it runs, and then in `fallback` (`fallback_path`):
/// an agent in an app opened from the Dock can have only the system's folders, where a Node.js a
/// version manager (fnm, nvm) installed isn't. An empty `given` is passed over, since a PATH of
/// nothing would find an npx in the session's folder. Not found in either fails as `exec` would:
/// No such file or directory.
fn command(extra: &[String], given: &str, fallback: impl FnOnce() -> String) -> std::io::Result<std::process::Command> {
    let not_given = || Err(std::io::Error::from(std::io::ErrorKind::NotFound));
    let first = if given.is_empty() { not_given() } else { crate::procs::command(npx(), given, None) };
    let mut cmd = first.or_else(|_| crate::procs::command(npx(), &fallback(), None))?;
    cmd.args(["-y", &format!("chrome-devtools-mcp@{}", crate::devtools::VERSION), "--no-usage-statistics", "--backgroundNewPages"]);
    if !crate::devtools::picks_a_browser(extra) {
        cmd.arg(CONNECT);
    }
    cmd.args(extra);
    Ok(cmd)
}

/// Where npx is looked for when the harness's PATH hasn't it: the PATH your terminal has
/// (`terminal_path`), then the one Codealong gives the programs it runs (`procs::user_path`).
fn fallback_path() -> String {
    let paths: Vec<String> = terminal_path().into_iter().chain([crate::procs::user_path().to_string()]).collect();
    std::env::join_paths(paths.iter().flat_map(std::env::split_paths)).map_or_else(|_| crate::procs::user_path().to_string(), |p| p.to_string_lossy().into_owned())
}

/// What's printed on each side of the PATH asked of your shell, whose startup files can print
/// what they like (`marked_path`).
const PATH_MARK: &str = "codealong-path";

/// The PATH your shell has in a terminal: an interactive login shell's, which reads your .zshrc as
/// a terminal does (`detect::shell_finds` asks it the same way). nvm's installer and fnm's setup
/// put their lines there, and a login shell alone, which `procs::user_path` asks, doesn't read it.
/// None when the shell didn't start or answer in time, and on Windows, which has no login shell
/// and gives every program the user's PATH.
fn terminal_path() -> Option<String> {
    if crate::os::is_windows() {
        return None;
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let ask = format!("printf '\\n{PATH_MARK}%s{PATH_MARK}\\n' \"$PATH\"");
    marked_path(&crate::procs::run(&shell, &["-ilc", &ask], None, Duration::from_secs(4)).ok()?)
}

/// The PATH between the marks in what the shell printed (`terminal_path`); None when it printed
/// none, or an empty one.
fn marked_path(said: &str) -> Option<String> {
    said.lines().rev().find_map(|l| l.trim().strip_prefix(PATH_MARK)?.strip_suffix(PATH_MARK)).filter(|p| !p.is_empty()).map(str::to_string)
}

/// Runs the server for the harness until it lets go of it (its stdin ends) or chrome-devtools-mcp
/// stops. The exit code is 0 for the first, 1 for the second.
pub(super) fn browser_mcp(extra: &[String]) -> i32 {
    let driven = Arc::new(Mutex::new(Driven::default()));
    let report = reporter();
    let heard = {
        let (driven, report) = (driven.clone(), report.clone());
        move |_: &crate::rpc::Link, h: Heard<'_>| match h {
            Heard::Line(line) => {
                let mut out = std::io::stdout().lock();
                // The harness is gone when its end of the pipe is: stdin ends, and that's handled there.
                let _ = writeln!(out, "{line}").and_then(|_| out.flush());
                let mut d = driven.lock().unwrap_or_else(|e| e.into_inner());
                if d.heard(line, now_ms()) {
                    let _ = report.send(Update::Pages(d.pages().to_vec()));
                }
            }
            Heard::Closed(tail) => {
                for l in tail {
                    eprintln!("{l}");
                }
                std::process::exit(1);
            }
        }
    };
    let given = std::env::var("PATH").unwrap_or_default();
    let client = match command(extra, &given, fallback_path).and_then(|cmd| Client::spawn(cmd, Stderr::Tail, Wire::JsonRpc2, heard)) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Couldn't start chrome-devtools-mcp with npx (Node.js has it): {e}");
            return 1;
        }
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        // MCP's stdio is a JSON message a line; anything else isn't for the server.
        let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
        driven.lock().unwrap_or_else(|e| e.into_inner()).sent(&v);
        if let Some(call) = Call::of(&v) {
            let _ = report.send(Update::Call(call));
        }
        if client.send(&v).is_err() {
            break;
        }
    }
    client.end(Duration::from_secs(2));
    0
}

/// What the reporter is told: the session's pages as they are now, or a call the harness made.
enum Update {
    Pages(Vec<Page>),
    Call(Call),
}

/// What the reporter has for the server, and the session the server found for it.
#[derive(Default)]
struct Report {
    pages: Vec<Page>,
    /// The latest call, until a session is found: the server looks for it in the records of
    /// sessions no process above this one is (`browser_pages_on`).
    call: Option<Call>,
    /// The session found, which the server is told again with each change: a call finds it only
    /// while it's in its turn.
    session: Option<String>,
    /// There's something to send, and how many times it has been.
    due: bool,
    tries: u32,
}

impl Report {
    fn take(&mut self, update: Update) {
        match update {
            Update::Pages(pages) => self.pages = pages,
            Update::Call(_) if self.session.is_some() => return,
            Update::Call(call) => self.call = Some(call),
        }
        (self.due, self.tries) = (true, 0);
    }

    fn request(&self, instance: &str, session_var: Option<String>) -> Request {
        let (pages, session, call) = (self.pages.clone(), self.session.clone(), self.call.clone());
        Request::BrowserPages { pid: std::process::id(), session_var, instance: instance.to_string(), pages, session, call }
    }

    /// The server's answer: the session that took the pages, or none, when they're sent again
    /// a little later, a few times.
    fn answered(&mut self, found: Option<String>) {
        match found {
            Some(key) => (self.session, self.call, self.due) = (Some(key), None, false),
            None => {
                self.tries += 1;
                self.due = self.tries < TRIES;
            }
        }
    }
}

/// A thread that sends the server a session's pages, or the call it made before it found the
/// session, the latest of what came while it was busy, and sends them again a little later when
/// no session was found for them.
fn reporter() -> Sender<Update> {
    let (tx, rx) = channel::<Update>();
    let instance = format!("{}-{}", std::process::id(), now_ms());
    let session_var = std::env::var(start::SESSION_VAR).ok();
    std::thread::spawn(move || {
        let mut report = Report::default();
        loop {
            let next = if report.due { rx.recv_timeout(AGAIN_AFTER) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match next {
                Ok(update) => std::iter::once(update).chain(rx.try_iter()).for_each(|u| report.take(u)),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            if !report.due {
                continue;
            }
            let found = match server::ask_within(&report.request(&instance, session_var.clone()), ASK_WAIT) {
                Some(Ok(Value::String(key))) => Some(key),
                _ => None,
            };
            report.answered(found);
        }
    });
    tx
}

/// The server's side: the session the command `pid` runs in, found as `whoami` finds it by the
/// board as it is, takes `pages`; else the `session` found for it before, else the one session
/// that could be making `call` now whose turn has it (an app's thread, which has no process of
/// its own and gives its MCP servers none of its environment). Answers its key, or none.
#[allow(clippy::too_many_arguments)]
pub(crate) fn browser_pages_on(engine: &engine::Handle, pid: u32, var: Option<&str>, instance: &str, pages: Vec<Page>, session: Option<&str>, call: Option<&Call>) -> std::result::Result<Option<String>, String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    let key = driving_session(engine, &cfg, pid, var, session, call, now_ms());
    if let Some(key) = &key {
        engine.browser_pages(key.clone(), instance.to_string(), pages);
    }
    Ok(key)
}

#[allow(clippy::too_many_arguments)]
fn driving_session(engine: &engine::Handle, cfg: &Config, pid: u32, var: Option<&str>, session: Option<&str>, call: Option<&Call>, now: i64) -> Option<String> {
    let (board, archived) = engine.snapshot();
    let Ok((key, _)) = session_running_with(&board, archived.iter().map(|(_, s)| s), |k| Ok::<bool, std::convert::Infallible>(archived.contains(k)), cfg, pid, &[], var, now);
    let known = || session.filter(|k| board.session(k).is_some() || archived.contains(k)).map(String::from);
    let making = || call.and_then(|c| making_call_with(&board, archived.iter().map(|(_, s)| s), cfg, |input| c.made_in(input), now));
    key.or_else(known).or_else(making)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Board, Harness, Session, Status};

    fn args(cmd: &std::process::Command) -> Vec<String> {
        cmd.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    /// A folder with a stand-in npx in it.
    fn with_npx(tag: &str) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(tag);
        std::fs::write(dir.join(npx()), "#!/bin/sh\n").unwrap();
        crate::os::files::set_mode(&dir.join(npx()), 0o755).unwrap();
        dir
    }

    fn path_of(dir: &std::path::Path) -> String {
        dir.to_string_lossy().into_owned()
    }

    #[test]
    fn finds_npx_in_the_terminals_path_when_the_harness_gave_only_the_systems() {
        let node = with_npx("browser-npx-node");
        let bare = crate::fixtures::scratch("browser-npx-bare");
        let env_path = |cmd: &std::process::Command| cmd.get_envs().find(|(k, _)| *k == "PATH").and_then(|(_, v)| v).map(|v| v.to_string_lossy().into_owned());
        // The harness's PATH has it: the login shell isn't asked.
        let cmd = command(&[], &path_of(&node), || unreachable!("the harness's PATH had npx")).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        // An app opened from the Dock gave only the system's folders: the login shell's has it,
        // and chrome-devtools-mcp runs with that PATH, so npx finds the node beside it.
        let cmd = command(&[], &path_of(&bare), || path_of(&node)).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        assert_eq!(env_path(&cmd), Some(path_of(&node)));
        // No PATH at all isn't the session's folder: it's the fallback's turn.
        let cmd = command(&[], "", || path_of(&node)).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        // Neither has it: it fails as exec would, which browser_mcp says.
        let err = command(&[], &path_of(&bare), || path_of(&bare)).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
    }

    #[test]
    fn reads_the_terminals_path_from_between_its_marks() {
        // A .zshrc can print a greeting, or a prompt's codes, before the answer.
        let said = |path: &str| format!("Welcome back\n\u{1b}]0;~\u{7}\n{PATH_MARK}{path}{PATH_MARK}\n");
        assert_eq!(marked_path(&said("/opt/fnm/node/bin:/usr/bin")).as_deref(), Some("/opt/fnm/node/bin:/usr/bin"));
        assert_eq!(marked_path(&said("")), None);
        assert_eq!(marked_path("Welcome back\n"), None);
    }

    #[test]
    fn connects_to_the_open_chrome_unless_told_another() {
        let node = with_npx("browser-npx-args");
        let command = |extra: &[String]| command(extra, &path_of(&node), String::new).unwrap();
        let plain = args(&command(&[]));
        assert_eq!(plain[..2], ["-y".to_string(), format!("chrome-devtools-mcp@{}", crate::devtools::VERSION)]);
        assert!(plain.contains(&"--autoConnect".to_string()) && plain.contains(&"--no-usage-statistics".to_string()));
        for extra in [vec!["--isolated".to_string()], vec!["--browser-url=http://127.0.0.1:9222".to_string()], vec!["-u".to_string(), "http://127.0.0.1:9222".to_string()]] {
            let a = args(&command(&extra));
            assert!(!a.contains(&"--autoConnect".to_string()), "{a:?}");
            assert!(a.ends_with(&extra));
        }
        // An argument that only starts like one that picks a browser doesn't count.
        assert!(args(&command(&["--isolatedContext=x".to_string()])).contains(&"--autoConnect".to_string()));
    }

    fn new_page(url: &str) -> Call {
        Call { tool: "new_page".into(), arguments: serde_json::json!({ "url": url }) }
    }

    #[test]
    fn tells_the_server_its_calls_until_it_finds_the_session() {
        let mut r = Report::default();
        let sent = |r: &Report| match r.request("1-1", None) {
            Request::BrowserPages { session, call, .. } => (session, call.map(|c| c.tool)),
            _ => unreachable!(),
        };
        r.take(Update::Call(new_page("https://example.com/")));
        assert!(r.due);
        assert_eq!(sent(&r), (None, Some("new_page".to_string())));
        // Not found yet (the thread hadn't written its call): sent again a little later, a few times.
        r.answered(None);
        assert!(r.due && r.tries == 1);
        r.take(Update::Pages(vec![Page { url: "https://example.com/".into(), ..Page::default() }]));
        assert_eq!(r.tries, 0);
        r.answered(Some("codex:codex:t".into()));
        assert!(!r.due);
        // Once found, its calls aren't news, and its pages go to that session.
        r.take(Update::Call(new_page("https://example.com/b")));
        assert!(!r.due);
        r.take(Update::Pages(vec![]));
        assert_eq!(sent(&r), (Some("codex:codex:t".to_string()), None));
        for _ in 0..TRIES {
            r.answered(None);
        }
        assert!(!r.due);
    }

    /// Two threads of an app's one app-server, neither with a process of its own: the wrapper's
    /// call finds the one whose turn made it.
    #[test]
    fn finds_an_app_thread_by_the_call_in_its_turn() {
        let home = crate::fixtures::scratch("browser-calling");
        let sessions = home.join("sessions");
        std::fs::create_dir_all(&sessions).unwrap();
        let rollout = |id: &str, js: &str| {
            let call = serde_json::json!({ "type": "response_item", "payload": { "type": "custom_tool_call", "call_id": "c", "name": "exec", "input": js } });
            let lines = [r#"{"type":"event_msg","payload":{"type":"task_started"}}"#.to_string(), call.to_string()];
            std::fs::write(sessions.join(format!("rollout-2026-12-04-{id}.jsonl")), lines.join("\n") + "\n").unwrap();
        };
        rollout("one", r#"await tools.mcp__chrome_devtools__new_page({url:"https://a.example.com/"})"#);
        rollout("two", r#"await tools.exec_command({cmd:"cargo test"})"#);
        let cfg = Config {
            accounts: vec![crate::config::AccountCfg {
                name: "codex".into(),
                harness: "codex".into(),
                home: home.to_string_lossy().into_owned(),
                command: None,
                start: None,
                acp: None,
                monthly: None,
                per_token: false,
                usage_cap: None,
                disabled: false,
                chrome_profile: None,
                effort: None,
            }],
            ..Config::default()
        };
        let thread = |id: &str| Session { harness: Harness::Codex, account: "codex".into(), id: id.into(), pid: None, status: Status::Working, last_activity: now_ms(), ..crate::fixtures::session(&format!("codex:codex:{id}")) };
        let board = Board { lanes: vec![crate::fixtures::lane("/p/north", vec![thread("one"), thread("two")])], ..Board::default() };
        let engine = crate::engine::Handle::for_tests_extracted(board);
        let find = |session: Option<&str>, call: Option<&Call>| driving_session(&engine, &cfg, u32::MAX, None, session, call, now_ms());
        assert_eq!(find(None, Some(&new_page("https://a.example.com/"))).as_deref(), Some("codex:codex:one"));
        // A call no thread's turn has, or none: no session; one found before is still the one.
        assert_eq!(find(None, Some(&new_page("https://b.example.com/"))), None);
        assert_eq!(find(None, None), None);
        assert_eq!(find(Some("codex:codex:one"), None).as_deref(), Some("codex:codex:one"));
        assert_eq!(find(Some("codex:codex:gone"), None), None);
        // Both threads made it: neither is taken.
        rollout("two", r#"await tools.mcp__chrome_devtools__new_page({url:"https://a.example.com/"})"#);
        assert_eq!(find(None, Some(&new_page("https://a.example.com/"))), None);
    }
}
