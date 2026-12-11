//! `codealong browser mcp`: Chrome DevTools MCP for a session on any account and harness, with
//! the pages it drives on its card. The harness runs it as an MCP server over stdio; it runs
//! chrome-devtools-mcp (`devtools::VERSION`, by npx) connected to the Chrome that's open once the
//! session first calls one of its tools, answering for it until then (`Relay`,
//! devtools/standin.rs), passes every line between the two as it is, and tells the server the
//! pages the session drove as they change (devtools.rs `Driven`). Nothing the server says or doesn't say holds a line up: a
//! server that isn't running, or doesn't know the session yet, is asked again a little later.
//! And the server's side, `browser_pages_on`: which session sent them, found as `whoami` finds
//! it, or by the call it just made where no process above this one is the session's.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{json, Value};

use crate::devtools::standin::{self, Standin, Step};
use crate::devtools::{Call, Driven, Page};
use crate::engine;
use crate::rpc::{Client, Heard, Stderr, Wire};
use crate::store;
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
/// stops. The exit code is 0 for the first, 1 for the second. chrome-devtools-mcp starts with the
/// session's first call of a tool, or with the session where what it answers isn't known yet
/// (devtools/standin.rs).
pub(super) fn browser_mcp(extra: &[String]) -> i32 {
    let given = std::env::var("PATH").unwrap_or_default();
    let args = extra.to_vec();
    let mut start = move || command(&args, &given, fallback_path);
    let at = standin::path();
    let relay = Relay::new(extra, store::read_or_default(&at), at, Arc::new(Mutex::new(std::io::stdout())), reporter(), Arc::new(|| std::process::exit(1)));
    relay.run(std::io::stdin().lock(), &mut start)
}

/// The harness's end: what's written to it, from the thread that reads it and the one that reads
/// chrome-devtools-mcp.
type Out = Arc<Mutex<dyn Write + Send>>;

fn write_out(out: &Out, line: &Value) {
    let mut out = out.lock().unwrap_or_else(|e| e.into_inner());
    // The harness is gone when its end of the pipe is: stdin ends, and that's handled there.
    let _ = writeln!(out, "{line}").and_then(|_| out.flush());
}

/// What chrome-devtools-mcp answered Codealong's own request, or its last stderr lines when it
/// stopped first.
type Own = std::result::Result<Value, Vec<String>>;

/// How long a chrome-devtools-mcp being started has to answer: npx may fetch it first.
const START_WAIT: Duration = Duration::from_secs(120);

/// How long chrome-devtools-mcp has to stop once its input closes.
const END_GRACE: Duration = Duration::from_secs(2);

/// What starts chrome-devtools-mcp: `command`, or a stand-in for it in the tests.
type Start<'a> = &'a mut dyn FnMut() -> std::io::Result<std::process::Command>;

/// `codealong browser mcp` between the harness and chrome-devtools-mcp, which it starts once its
/// stand-in can't answer for it.
struct Relay {
    standin: Arc<Mutex<Standin>>,
    out: Out,
    driven: Arc<Mutex<Driven>>,
    report: Sender<Update>,
    /// browser-mcp.json, where what chrome-devtools-mcp answered is kept.
    known_at: PathBuf,
    /// Where the answers to Codealong's own requests go while a server is being started.
    own: Arc<Mutex<Option<Sender<Own>>>>,
    /// The server runs and has been told what the harness said: its stopping now is the end.
    up: Arc<AtomicBool>,
    /// What's done when a server that was up stops: the process exits, so the harness sees its
    /// server gone.
    gone: Arc<dyn Fn() + Send + Sync>,
    client: Option<Client>,
}

impl Relay {
    fn new(extra: &[String], known: standin::Known, known_at: PathBuf, out: Out, report: Sender<Update>, gone: Arc<dyn Fn() + Send + Sync>) -> Relay {
        let standin = Arc::new(Mutex::new(Standin::new(extra, known)));
        Relay { standin, out, driven: Arc::default(), report, known_at, own: Arc::default(), up: Arc::default(), gone, client: None }
    }

    /// Takes the harness's lines until its input ends, or a line can't go on; the exit code.
    fn run(mut self, input: impl BufRead, start: Start) -> i32 {
        let mut code = 0;
        for line in input.lines() {
            let Ok(line) = line else { break };
            // MCP's stdio is a JSON message a line; anything else isn't for the server.
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            if let Some(end) = self.take(&v, start) {
                code = end;
                break;
            }
        }
        // Its stopping now is this one's doing.
        self.up.store(false, Ordering::SeqCst);
        if let Some(client) = self.client.take() {
            client.end(END_GRACE);
        }
        code
    }

    /// Takes a line the harness sent: the exit code when it's the last.
    fn take(&mut self, v: &Value, start: Start) -> Option<i32> {
        lock(&self.driven).sent(v);
        if let Some(call) = Call::of(v) {
            let _ = self.report.send(Update::Call(call));
        }
        let step = lock(&self.standin).sent(v);
        match step {
            Step::Answer(answer) => write_out(&self.out, &answer),
            Step::Drop => {}
            Step::Pass => return self.pass(v, start),
        }
        None
    }

    fn pass(&mut self, v: &Value, start: Start) -> Option<i32> {
        if self.client.is_none() {
            if let Err(e) = self.start(start) {
                return self.unstarted(v, &e);
            }
        }
        let sent = self.client.as_ref().map(|c| c.send(v));
        sent.is_none_or(|s| s.is_err()).then_some(0)
    }

    /// Starts chrome-devtools-mcp, and tells it what the harness was answered for it.
    fn start(&mut self, start: Start) -> std::result::Result<(), String> {
        let client = start().and_then(|cmd| Client::spawn(cmd, Stderr::Tail, Wire::JsonRpc2, self.heard())).map_err(|e| e.to_string())?;
        let lazy = {
            let mut s = lock(&self.standin);
            s.started();
            s.lazy()
        };
        if lazy {
            if let Err(e) = self.hello_again(&client) {
                lock(&self.standin).stopped();
                client.end(END_GRACE);
                return Err(e);
            }
        }
        self.up.store(true, Ordering::SeqCst);
        self.client = Some(client);
        Ok(())
    }

    /// A line chrome-devtools-mcp couldn't be started for: a session's `initialize`, before any
    /// was answered here, ends it, as a server that doesn't start does; a request is told why,
    /// and the next one starts it again.
    fn unstarted(&self, v: &Value, e: &str) -> Option<i32> {
        let why = format!("Couldn't start chrome-devtools-mcp with npx (Node.js has it): {e}");
        let Some(id) = v.get("id").filter(|id| !id.is_null()) else { return None };
        match v.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                eprintln!("{why}");
                return Some(1);
            }
            Some("tools/call") => write_out(&self.out, &json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": why }], "isError": true } })),
            _ => write_out(&self.out, &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": why } })),
        }
        None
    }

    /// Tells a server started after the harness was answered here what the harness said, and asks
    /// its tools: when they aren't what the harness was told, the harness is told they changed.
    fn hello_again(&self, client: &Client) -> std::result::Result<(), String> {
        let (tx, rx) = channel();
        *lock(&self.own) = Some(tx);
        let told = (|| {
            let hello = lock(&self.standin).hello_again().ok_or("the harness said no initialize")?;
            let initialize = ask(client, &rx, &hello)?;
            client.notify("notifications/initialized", Value::Null).map_err(|e| e.to_string())?;
            let tools = ask(client, &rx, &json!({ "jsonrpc": "2.0", "id": standin::TOOLS_ID, "method": "tools/list" }))?;
            Ok::<_, String>((initialize, tools))
        })();
        *lock(&self.own) = None;
        let (initialize, tools) = told?;
        let (changed, keep) = lock(&self.standin).check(initialize, tools, now_ms());
        if changed {
            write_out(&self.out, &json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
        }
        if let Some((key, answers)) = keep {
            save_known(&self.known_at, &key, answers);
        }
        Ok(())
    }

    /// What's done with what chrome-devtools-mcp writes.
    fn heard(&self) -> impl FnMut(&crate::rpc::Link, Heard<'_>) + Send + 'static {
        let (out, driven, report, standin, own, up, gone, known_at) =
            (self.out.clone(), self.driven.clone(), self.report.clone(), self.standin.clone(), self.own.clone(), self.up.clone(), self.gone.clone(), self.known_at.clone());
        move |_, h| match h {
            Heard::Line(line) => {
                if line.get("id").and_then(Value::as_str).is_some_and(|id| id.starts_with(standin::OWN)) {
                    if let Some(tx) = lock(&own).as_ref() {
                        let _ = tx.send(Ok(line.clone()));
                    }
                    return;
                }
                // Kept before the harness has them, so a session started once it has finds them.
                if let Some((key, answers)) = lock(&standin).heard(line, now_ms()) {
                    save_known(&known_at, &key, answers);
                }
                write_out(&out, line);
                let mut d = lock(&driven);
                if d.heard(line, now_ms()) {
                    let _ = report.send(Update::Pages(d.pages().to_vec()));
                }
            }
            Heard::Closed(tail) => {
                if let Some(tx) = lock(&own).as_ref() {
                    let _ = tx.send(Err(tail.to_vec()));
                }
                if up.load(Ordering::SeqCst) {
                    for l in tail {
                        eprintln!("{l}");
                    }
                    gone();
                }
            }
        }
    }
}

fn lock<T: ?Sized>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sends a request of Codealong's own to a chrome-devtools-mcp being started, and waits for its
/// answer: its result.
fn ask(client: &Client, answers: &Receiver<Own>, request: &Value) -> std::result::Result<Value, String> {
    client.send(request).map_err(|e| e.to_string())?;
    match answers.recv_timeout(START_WAIT) {
        Ok(Ok(answer)) => answer.get("result").cloned().ok_or_else(|| format!("it answered {}", answer.get("error").unwrap_or(&answer))),
        Ok(Err(tail)) => Err(format!("it stopped: {}", tail.join("\n"))),
        Err(_) => Err(format!("it didn't answer in {} seconds", START_WAIT.as_secs())),
    }
}

/// Keeps what chrome-devtools-mcp answered for the next session, in browser-mcp.json. It's a
/// cache: one that doesn't read is started over, and one that can't be written costs the next
/// session only its server starting with it.
fn save_known(at: &std::path::Path, key: &str, answers: standin::Answers) {
    let _lock = store::lock(at);
    let mut known: standin::Known = store::read_or_default(at);
    standin::keep(&mut known, key, answers);
    let _ = store::save(at, &known);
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

    /// The harness's end of a `Relay` running on a thread of its own: lines go to it as they're
    /// sent, and what it writes comes back a line at a time.
    struct Lines {
        rx: Receiver<String>,
        line: Vec<u8>,
        at: usize,
    }

    impl std::io::Read for Lines {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.at == self.line.len() {
                let Ok(next) = self.rx.recv() else { return Ok(0) };
                (self.line, self.at) = ((next + "\n").into_bytes(), 0);
            }
            let n = buf.len().min(self.line.len() - self.at);
            buf[..n].copy_from_slice(&self.line[self.at..self.at + n]);
            self.at += n;
            Ok(n)
        }
    }

    struct Said(Sender<Value>, Vec<u8>);

    impl Write for Said {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.1.extend_from_slice(buf);
            while let Some(i) = self.1.iter().position(|b| *b == b'\n') {
                let line: Vec<u8> = self.1.drain(..=i).collect();
                let _ = self.0.send(serde_json::from_slice(&line).expect("a line of JSON"));
            }
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// What chrome-devtools-mcp answers `initialize` with, as far as the harness reads it.
    const SERVED: &str = r#"{"protocolVersion":"2025-06-18","capabilities":{"logging":{},"tools":{"listChanged":true}},"serverInfo":{"name":"chrome_devtools","version":"1.15.0"}}"#;
    const TOOLS: &str = r#"{"tools":[{"name":"new_page"},{"name":"take_snapshot"}]}"#;

    /// A stand-in for chrome-devtools-mcp: it writes a line to `started` as it starts and each
    /// line it's sent to `got`, and answers each request as the real one would, its tools
    /// `tools`.
    fn fake(dir: &std::path::Path, tools: &str) -> std::process::Command {
        let file = |name: &str| dir.join(name).to_string_lossy().replace('\\', "/");
        let script = r#"echo started >> 'STARTED'
while IFS= read -r line; do
  printf '%s\n' "$line" >> 'GOT'
  case "$line" in *'"id":'*) ;; *) continue ;; esac
  id=${line#*\"id\":}; id=${id%%,*}; id=${id%%\}*}
  method=${line#*\"method\":\"}; method=${method%%\"*}
  case "$method" in
    initialize) result='SERVED' ;;
    tools/list) result='TOOLS' ;;
    tools/call) result='{"content":[{"type":"text","text":"called"}]}' ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done"#;
        let script = script.replace("STARTED", &file("started")).replace("GOT", &file("got")).replace("SERVED", SERVED).replace("TOOLS", tools);
        let mut cmd = std::process::Command::new(crate::procs::posix_tool("sh"));
        cmd.args(["-c", &script]);
        cmd
    }

    /// A session's harness talking to `codealong browser mcp`, whose chrome-devtools-mcp is
    /// `fake`, with browser-mcp.json in a scratch folder.
    struct Talk {
        dir: crate::fixtures::Scratch,
        to: Option<Sender<String>>,
        from: Receiver<Value>,
        starts: Arc<std::sync::atomic::AtomicUsize>,
        done: Option<std::thread::JoinHandle<i32>>,
    }

    impl Talk {
        /// One whose chrome-devtools-mcp answers with `tools`, and fails to start with `broken`.
        fn new(dir: crate::fixtures::Scratch, tools: &'static str, broken: bool) -> Talk {
            let (to, rx) = channel::<String>();
            let (said, from) = channel();
            let starts = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let at = dir.join("browser-mcp.json");
            let (known, folder, counted) = (store::read_or_default(&at), dir.to_path_buf(), starts.clone());
            let done = std::thread::spawn(move || {
                let mut start = move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    if broken { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) } else { Ok(fake(&folder, tools)) }
                };
                let (report, _pages) = channel();
                let relay = Relay::new(&[], known, at, Arc::new(Mutex::new(Said(said, Vec::new()))), report, Arc::new(|| {}));
                relay.run(std::io::BufReader::new(Lines { rx, line: Vec::new(), at: 0 }), &mut start)
            });
            Talk { dir, to: Some(to), from, starts, done: Some(done) }
        }

        fn send(&self, line: Value) {
            self.to.as_ref().unwrap().send(line.to_string()).unwrap();
        }

        fn heard(&self) -> Value {
            self.from.recv_timeout(Duration::from_secs(30)).expect("codealong browser mcp said nothing")
        }

        /// Sends request `id` and waits for its answer, passing over what comes before it.
        fn ask(&self, id: i64, method: &str, params: Value) -> (Value, Vec<Value>) {
            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
            let mut before = Vec::new();
            loop {
                let line = self.heard();
                if line["id"] == id {
                    return (line, before);
                }
                before.push(line);
            }
        }

        fn hello(&self) -> Value {
            let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "harness", "version": "1" } });
            let (answer, _) = self.ask(0, "initialize", params);
            self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
            answer
        }

        fn call(&self, id: i64) -> (Value, Vec<Value>) {
            self.ask(id, "tools/call", json!({ "name": "take_snapshot", "arguments": {} }))
        }

        fn starts(&self) -> usize {
            self.starts.load(Ordering::SeqCst)
        }

        /// The fake's starts as it counted them.
        fn started(&self) -> usize {
            std::fs::read_to_string(self.dir.join("started")).unwrap_or_default().lines().count()
        }

        fn got(&self) -> Vec<Value> {
            std::fs::read_to_string(self.dir.join("got")).unwrap_or_default().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
        }

        /// The harness lets go: the exit code, and the folder.
        fn end(mut self) -> (i32, crate::fixtures::Scratch) {
            self.to = None;
            let code = self.done.take().unwrap().join().unwrap();
            (code, self.dir)
        }
    }

    /// browser-mcp.json as chrome-devtools-mcp answered a harness before, in a new scratch folder.
    fn knowing(tag: &str, tools: &str) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(tag);
        let answers = standin::Answers { initialize: serde_json::from_str(SERVED).unwrap(), tools: serde_json::from_str(tools).unwrap(), at: now_ms() };
        save_known(&dir.join("browser-mcp.json"), &standin::key(&[], "2025-06-18"), answers);
        dir
    }

    #[test]
    fn a_session_that_never_calls_a_tool_never_starts_the_server() {
        let s = Talk::new(knowing("browser-lazy-never", TOOLS), TOOLS, false);
        assert_eq!(s.hello()["result"], serde_json::from_str::<Value>(SERVED).unwrap());
        assert_eq!(s.ask(1, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(s.ask(2, "ping", json!({})).0["result"], json!({}));
        assert_eq!((s.starts(), s.started()), (0, 0));
        let (code, dir) = s.end();
        assert_eq!(code, 0);
        assert!(!dir.join("started").exists(), "no chrome-devtools-mcp ran");
    }

    #[test]
    fn the_first_call_starts_the_server_and_later_ones_use_it() {
        let s = Talk::new(knowing("browser-lazy-first", TOOLS), TOOLS, false);
        s.hello();
        s.ask(1, "tools/list", json!({}));
        assert_eq!(s.starts(), 0, "no server before the first call");
        let (answer, before) = s.call(2);
        assert_eq!(answer["result"]["content"][0]["text"], "called");
        assert!(before.is_empty(), "its tools are what the harness was told: {before:?}");
        assert_eq!((s.starts(), s.started()), (1, 1));
        // It was told what the harness said, under ids of Codealong's own, before the call.
        let got = s.got();
        let said: Vec<(&Value, &Value)> = got.iter().map(|l| (&l["method"], &l["id"])).collect();
        assert_eq!(said, [(&json!("initialize"), &json!("codealong:initialize")), (&json!("notifications/initialized"), &Value::Null), (&json!("tools/list"), &json!("codealong:tools")), (&json!("tools/call"), &json!(2))]);
        assert_eq!(got[0]["params"]["clientInfo"]["name"], "harness");
        // Later calls go to the same one.
        assert_eq!(s.call(3).0["result"]["content"][0]["text"], "called");
        assert_eq!(s.ask(4, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!((s.starts(), s.started()), (1, 1));
        assert_eq!(s.end().0, 0);
    }

    #[test]
    fn tells_the_harness_when_the_started_servers_tools_changed() {
        const FEWER: &str = r#"{"tools":[{"name":"take_snapshot"}]}"#;
        let s = Talk::new(knowing("browser-lazy-changed", TOOLS), FEWER, false);
        s.hello();
        let (answer, before) = s.call(1);
        assert_eq!(answer["result"]["content"][0]["text"], "called");
        assert_eq!(before, [json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })]);
        let (_, dir) = s.end();
        // The next session is told the new ones.
        let known: standin::Known = store::read_or_default(&dir.join("browser-mcp.json"));
        assert_eq!(known.values().map(|a| a.tools.clone()).collect::<Vec<_>>(), [serde_json::from_str::<Value>(FEWER).unwrap()]);
    }

    /// The first session after a new version starts the server with it, as before, and the next
    /// is answered with what it said.
    #[test]
    fn starts_with_the_session_where_its_answers_are_not_known_yet() {
        let s = Talk::new(crate::fixtures::scratch("browser-lazy-unknown"), TOOLS, false);
        assert_eq!(s.hello()["result"], serde_json::from_str::<Value>(SERVED).unwrap());
        assert_eq!(s.starts(), 1);
        s.ask(1, "tools/list", json!({}));
        let (code, dir) = s.end();
        assert_eq!(code, 0);
        let next = Talk::new(dir, TOOLS, false);
        next.hello();
        assert_eq!(next.ask(1, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(next.starts(), 0);
        assert_eq!(next.started(), 1, "only the first session's");
        next.end();
    }

    /// A server that won't start (no Node.js) says why to the call, and the next call tries again.
    #[test]
    fn a_call_is_told_why_the_server_did_not_start() {
        let s = Talk::new(knowing("browser-lazy-broken", TOOLS), TOOLS, true);
        s.hello();
        let (answer, _) = s.call(1);
        assert_eq!(answer["result"]["isError"], true);
        assert!(answer["result"]["content"][0]["text"].as_str().unwrap().starts_with("Couldn't start chrome-devtools-mcp with npx"), "{answer}");
        s.call(2);
        assert_eq!(s.starts(), 2);
        assert_eq!(s.end().0, 0);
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
