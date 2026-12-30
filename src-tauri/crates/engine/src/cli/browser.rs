//! `codealong browser mcp`: Chrome DevTools MCP for a session on any account and harness, with
//! the pages it drives on its card. The harness runs it as an MCP server over stdio; it runs
//! chrome-devtools-mcp (`devtools::VERSION`, by npx) connected to the Chrome that's open once the
//! session first calls one of its tools, answering for it until then (`Relay`,
//! devtools/standin.rs), passes every line between the two as it is, and tells the server the
//! pages the session drove as they change (devtools.rs `Driven`). Nothing the server says or doesn't say holds a line up: a
//! server that isn't running, or doesn't know the session yet, is asked again a little later.
//! The server's side, which session sent them, is devtools.rs `browser_pages_on`. Where settings
//! say which of Chrome's profiles sessions reach, chrome-devtools-mcp connects to Chrome through a
//! gate that leaves the others out (`Profiles`, devtools/gate.rs).

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::devtools::gate::link::{Link, Outside};
use crate::devtools::reach::{self, Reach};
use crate::devtools::standin::{self, Standin, Step};
use crate::devtools::{Call, Driven, Page};
use crate::rpc::{Client, Heard, Stderr, Wire};
use crate::store;
use crate::server::{self, Request};
use crate::start;
use crate::util::now_ms;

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

/// chrome-devtools-mcp's command line, with `extra` (what follows `--`) after Codealong's, and
/// connected to `gate` in place of Chrome where there's one.
/// Usage statistics are off (it sends them to Google by default), and the pages it opens open
/// behind the window you're in. npx is looked for in `given`, the PATH the harness ran this
/// with, so the Node.js a session has is the one it runs, and then in `fallback` (`fallback_path`):
/// an agent in an app opened from the Dock can have only the system's folders, where a Node.js a
/// version manager (fnm, nvm) installed isn't. An empty `given` is passed over, since a PATH of
/// nothing would find an npx in the session's folder. Not found in either fails as `exec` would:
/// No such file or directory.
fn command(extra: &[String], gate: Option<&str>, given: &str, fallback: impl FnOnce() -> String) -> std::io::Result<std::process::Command> {
    let not_given = || Err(std::io::Error::from(std::io::ErrorKind::NotFound));
    let first = if given.is_empty() { not_given() } else { crate::procs::command(npx(), given, None) };
    let mut cmd = first.or_else(|_| crate::procs::command(npx(), &fallback(), None))?;
    cmd.args(["-y", &format!("chrome-devtools-mcp@{}", crate::devtools::VERSION), "--no-usage-statistics", "--backgroundNewPages"]);
    match gate {
        Some(at) => {
            cmd.arg(format!("--wsEndpoint={at}")).args(crate::devtools::without_connecting(extra));
        }
        None if crate::devtools::picks_a_browser(extra) => {
            cmd.args(extra);
        }
        None => {
            cmd.arg(CONNECT).args(extra);
        }
    }
    Ok(cmd)
}

/// Which of Chrome's profiles the session reaches, held by a gate between chrome-devtools-mcp and
/// Chrome (devtools/gate.rs) once settings say so (`boundary::chrome_ruled`).
struct Profiles {
    /// Whether settings hold this session to some of them now.
    ruled: Box<dyn Fn() -> bool + Send + Sync>,
    link: Mutex<Option<Link>>,
    /// The server started last connects to Chrome itself.
    direct: AtomicBool,
    who: Arc<Mutex<Who>>,
}

/// Whose relay this is, as far as the reporter knows: the session the server found, and the call it
/// made before that.
#[derive(Clone, Default)]
struct Who {
    session: Option<String>,
    call: Option<Call>,
}

/// How often, and how many times, the server is asked what a session reaches that it hasn't found
/// yet: a thread with no process of its own is found by its call, in its record a moment later.
const FIND_AGAIN: Duration = Duration::from_millis(500);
const FIND_TRIES: usize = 12;

impl Default for Profiles {
    fn default() -> Profiles {
        Profiles::ruled_by(|| false)
    }
}

impl Profiles {
    /// The profiles of the Chrome you have open, where chrome-devtools-mcp with arguments `extra`
    /// connects to that one. Settings that can't be read may say anything, so they hold it.
    fn new(extra: &[String]) -> Profiles {
        let yours = crate::devtools::connects_to_yours(extra);
        Profiles::ruled_by(move || yours && crate::config::current().map_or(true, |cfg| crate::boundary::chrome_ruled(&cfg)))
    }

    fn ruled_by(ruled: impl Fn() -> bool + Send + Sync + 'static) -> Profiles {
        Profiles { ruled: Box::new(ruled), link: Mutex::default(), direct: AtomicBool::new(false), who: Arc::default() }
    }

    /// The gate a server being started connects to, or none where nothing holds it.
    fn gate(&self) -> std::io::Result<Option<String>> {
        let ruled = (self.ruled)();
        self.direct.store(!ruled, Ordering::SeqCst);
        if !ruled {
            return Ok(None);
        }
        let mut link = lock(&self.link);
        if link.is_none() {
            let who = self.who.clone();
            let outside = Outside { reach: Box::new(move || reached(&who)), open: Box::new(open_in), data: crate::chrome::data_dir(), kept: crate::config::support_dir().join("browser-contexts.json") };
            *link = Some(Link::listen(outside)?);
        }
        Ok(link.as_ref().map(|l| l.endpoint().to_string()))
    }

    /// Whether the running server was started before settings held it to anything: it's connected
    /// to all of Chrome.
    fn outgrown(&self) -> bool {
        self.direct.load(Ordering::SeqCst) && (self.ruled)()
    }

    fn trouble(&self) -> Option<String> {
        lock(&self.link).as_ref()?.take_trouble()
    }
}

/// What the session reaches, as the server says; with none to say, or one that doesn't know the
/// question, what a session outside every boundary does.
fn reached(who: &Mutex<Who>) -> Reach {
    let mut last = None;
    for _ in 0..FIND_TRIES {
        let Who { session, call } = lock(who).clone();
        let said = server::ask_within(&Request::BrowserReach { pid: std::process::id(), session, call }, ASK_WAIT);
        let Some(Ok(answer)) = said else { break };
        let Ok(answer) = serde_json::from_value::<reach::Answer>(answer) else { break };
        if answer.found {
            return answer.reach;
        }
        last = Some(answer.reach);
        std::thread::sleep(FIND_AGAIN);
    }
    last.unwrap_or_else(|| crate::config::current().map_or_else(|e| Reach { why: format!("{e:#}"), ..Reach::default() }, |cfg| reach::reach_now(&cfg, None)))
}

/// Opens a page in the profile of Chrome's whose folder is `dir`.
fn open_in(dir: &str, url: &str) -> Result<(), String> {
    let profile = crate::chrome::profiles().into_iter().find(|p| p.dir == dir).ok_or_else(|| format!("Chrome has no profile {dir}."))?;
    crate::chrome::open_background(url, &profile).map_err(|e| format!("{e:#}"))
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
/// (devtools/standin.rs), and is stopped while it sits idle (`REST_AFTER`).
pub(super) fn browser_mcp(extra: &[String]) -> i32 {
    let given = std::env::var("PATH").unwrap_or_default();
    let args = extra.to_vec();
    let profiles = Arc::new(Profiles::new(extra));
    let held = profiles.clone();
    let mut start = move || command(&args, held.gate()?.as_deref(), &given, fallback_path);
    let at = standin::path();
    let args = extra.to_vec();
    let config = move || standin::config_file(&args, |k| std::env::var(k).ok(), &crate::util::home()).and_then(|f| std::fs::read(f).ok());
    let standin = Standin::new(extra, config(), store::read_or_default(&at));
    let asks = crate::devtools::asks_to_connect(extra);
    let rest = Rest { after: REST_AFTER, shut_out: Box::new(move || asks && crate::launch::screen_locked()) };
    let relay = Relay::new(standin, Box::new(config), at, Arc::new(Mutex::new(std::io::stdout())), reporter(profiles.who.clone()), Arc::new(|| std::process::exit(1)), rest).held_by(profiles);
    relay.run(std::io::BufReader::new(std::io::stdin()), &mut start)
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

/// How long after a session's last browser call chrome-devtools-mcp is stopped, for the next call
/// to start again: the 15 minutes an idle Codex adapter gets (acp/handover/idle.rs). Of 4,251
/// pauses between browser calls in 93 sessions (2026-12-11), 2.7% were longer than 15 minutes and
/// 2.2% longer than 30, so waiting longer saves few restarts. While the next one couldn't be let
/// in, it's left for as long again (`Relay::rest`).
const REST_AFTER: Duration = Duration::from_secs(15 * 60);

/// How long a call of a tool goes unanswered before the server is told chrome-devtools-mcp may
/// be waiting on Chrome's prompt (`Update::Connecting`): one that lost Chrome connects again at
/// its next call, and Chrome asks again. A server's first call tells it at once.
const ASKING_AFTER: Duration = Duration::from_secs(3);

/// What starts chrome-devtools-mcp: `command`, or a stand-in for it in the tests.
type Start<'a> = &'a mut dyn FnMut() -> std::io::Result<std::process::Command>;

/// What the relay waits on: the harness's next line, the end of its input, a server started, or
/// a request the server answered, and whether it did what it was asked.
enum Event {
    Line(Value),
    End,
    Started(std::result::Result<Client, String>),
    Answered { id: Value, ok: bool },
}

/// One chrome-devtools-mcp, as the thread that reads it and the relay both see it. Each has its
/// own: one stopped while idle may still be ending as the next one starts.
#[derive(Default)]
struct Server {
    stage: Mutex<Stage>,
    /// Where the answers to Codealong's own requests go while it's being started.
    own: Mutex<Option<Sender<Own>>>,
}

#[derive(Clone, Copy, Default, PartialEq)]
enum Stage {
    #[default]
    Starting,
    /// It has been told what the harness said: its stopping now is the end.
    Up,
    /// The relay let go of it: what it still writes is nobody's, and its stopping is expected.
    Left,
}

/// A request the server has and hasn't answered, and the tool it calls, if it's a call: when it
/// went, and whether the server was told it may be waiting on Chrome's prompt.
struct Open {
    id: Value,
    tool: Option<String>,
    sent: Instant,
    told: bool,
}

/// What the relay's threads share: the one that reads the harness, the one that starts
/// chrome-devtools-mcp, and the one that reads it.
struct Shared {
    standin: Mutex<Standin>,
    /// chrome-devtools-mcp's config file's text as it is now, read again as a server starts.
    config: Box<dyn Fn() -> Option<Vec<u8>> + Send + Sync>,
    out: Out,
    driven: Mutex<Driven>,
    report: Sender<Update>,
    /// browser-mcp.json, where what chrome-devtools-mcp answered is kept.
    known_at: PathBuf,
    profiles: Arc<Profiles>,
    /// What's done when a server that was up stops: the process exits, so the harness sees its
    /// server gone.
    gone: Arc<dyn Fn() + Send + Sync>,
}

/// `codealong browser mcp` between the harness and chrome-devtools-mcp, which it starts once its
/// stand-in can't answer for it. A server is started on a thread of its own, the harness read
/// meanwhile: what's for the server waits for it, and a call the harness cancels while it waits,
/// or leaves by closing its end, is never sent. One that has had no call for `Rest::after`, with
/// nothing unanswered, is stopped, and the stand-in answers for it again.
struct Relay {
    shared: Arc<Shared>,
    server: Arc<Server>,
    client: Option<Client>,
    /// What waits for a server being started, in order.
    starting: Option<Vec<Value>>,
    open: Vec<Open>,
    /// When the server last started, was given a call or answered one, or was left running though
    /// idle (`rest`).
    used: Instant,
    /// The running server has been given a call of a tool, which connects it to Chrome.
    called: bool,
    rest: Rest,
    events: (Sender<Event>, Receiver<Event>),
}

/// When an idle server is stopped.
struct Rest {
    after: Duration,
    /// Whether the next server couldn't connect to Chrome now: Chrome asks you to allow each
    /// connection, and with the screen locked nobody can answer.
    shut_out: Box<dyn Fn() -> bool + Send>,
}

impl Relay {
    fn new(standin: Standin, config: Box<dyn Fn() -> Option<Vec<u8>> + Send + Sync>, known_at: PathBuf, out: Out, report: Sender<Update>, gone: Arc<dyn Fn() + Send + Sync>, rest: Rest) -> Relay {
        let shared = Shared { standin: Mutex::new(standin), config, out, driven: Mutex::default(), report, known_at, profiles: Arc::default(), gone };
        Relay { shared: Arc::new(shared), server: Arc::default(), client: None, starting: None, open: Vec::new(), used: Instant::now(), called: false, rest, events: channel() }
    }

    /// The relay, with the session held to `profiles`.
    fn held_by(mut self, profiles: Arc<Profiles>) -> Relay {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.profiles = profiles;
        }
        self
    }

    /// Takes the harness's lines until its input ends, or a line can't go on; the exit code.
    fn run(mut self, input: impl BufRead + Send + 'static, start: Start) -> i32 {
        let lines = self.events.0.clone();
        std::thread::spawn(move || {
            for line in input.lines() {
                let Ok(line) = line else { break };
                // MCP's stdio is a JSON message a line; anything else isn't for the server.
                let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
                if lines.send(Event::Line(v)).is_err() {
                    return;
                }
            }
            let _ = lines.send(Event::End);
        });
        let code = loop {
            let wakes_in = [self.rests_in(), self.asking_in()].into_iter().flatten().min();
            let event = match wakes_in {
                None => self.events.1.recv().map_err(|_| RecvTimeoutError::Disconnected),
                // What came already goes first, however long it waited.
                Some(wait) => self.events.1.recv_timeout(wait),
            };
            let event = match event {
                Ok(event) => event,
                Err(RecvTimeoutError::Timeout) => {
                    if self.rests_in().is_some_and(|d| d.is_zero()) {
                        self.rest();
                    }
                    self.tell_asking();
                    continue;
                }
                // The relay holds a sender of its own, so there's always a next one.
                Err(RecvTimeoutError::Disconnected) => break 0,
            };
            let end = match event {
                Event::Line(v) => self.take(v, start),
                Event::End => Some(0),
                Event::Started(started) => self.started(started),
                Event::Answered { id, ok } => {
                    self.answered(&id, ok);
                    None
                }
            };
            if let Some(code) = end {
                break code;
            }
        };
        // Its stopping now is this one's doing. A server still being started is let go of with
        // what waited for it: dropped, it's ended.
        if let Some(client) = self.let_go() {
            client.end(END_GRACE);
        }
        code
    }

    /// Takes the running server from the relay, to be ended: what it writes from now on is
    /// nobody's, and its stopping isn't the end. One still being started isn't let go of so: its
    /// answers are what its start waits for.
    fn let_go(&mut self) -> Option<Client> {
        let client = self.client.take()?;
        *lock(&self.server.stage) = Stage::Left;
        Some(client)
    }

    /// How long the server has left before it's stopped for sitting idle. None with none running,
    /// with a request of the harness's it hasn't answered, or where the stand-in couldn't answer
    /// for it.
    fn rests_in(&self) -> Option<Duration> {
        let idle = self.client.is_some() && self.open.is_empty() && lock(&self.shared.standin).can_rest();
        idle.then(|| self.rest.after.saturating_sub(self.used.elapsed()))
    }

    /// How long until a call that's still unanswered has waited `ASKING_AFTER`, for the server
    /// to be told. None with none that hasn't been.
    fn asking_in(&self) -> Option<Duration> {
        self.open.iter().filter(|o| o.tool.is_some() && !o.told).map(|o| ASKING_AFTER.saturating_sub(o.sent.elapsed())).min()
    }

    /// Tells the server chrome-devtools-mcp may be waiting on Chrome's prompt, once for the calls
    /// that have waited `ASKING_AFTER`.
    fn tell_asking(&mut self) {
        let mut asking = false;
        for o in self.open.iter_mut().filter(|o| o.tool.is_some() && !o.told && o.sent.elapsed() >= ASKING_AFTER) {
            (o.told, asking) = (true, true);
        }
        if asking {
            let _ = self.shared.report.send(Update::Connecting);
        }
    }

    /// Stops the idle server, on a thread of its own: the harness is read meanwhile, and its next
    /// call starts another. One connected to a Chrome that wouldn't let the next one in is left
    /// running, and looked at again once it has been idle as long again: stopped, it left a
    /// scheduled session without Chrome for the rest of a night (2026-12-20).
    fn rest(&mut self) {
        if self.called && (self.rest.shut_out)() {
            self.used = Instant::now();
            return;
        }
        self.stop();
    }

    /// Stops the server, for the harness's next call to start another.
    fn stop(&mut self) {
        let Some(client) = self.let_go() else { return };
        lock(&self.shared.standin).rest();
        lock(&self.shared.driven).restarted();
        std::thread::spawn(move || client.end(END_GRACE));
    }

    /// A call for a server connected to all of Chrome, settings holding the session to some of its
    /// profiles since: the server is stopped, and one behind the gate takes the call. Where that
    /// can't be (it has calls to answer, or the stand-in couldn't answer for it), what the call is
    /// told instead.
    fn outgrown(&mut self, v: &Value) -> Option<Value> {
        if self.client.is_none() || Call::of(v).is_none() || !self.shared.profiles.outgrown() {
            return None;
        }
        if self.open.is_empty() && lock(&self.shared.standin).can_rest() {
            self.stop();
            return None;
        }
        Some(called(v.get("id")?, "Codealong's settings now say which Chrome profiles sessions reach, and this session's connection is from before. Try again once its other browser calls are answered; if it still says this, start the session's MCP servers again."))
    }

    /// Sends a line to the server, noting what it has to answer; false when it can't take it.
    fn send(&mut self, v: &Value) -> bool {
        let Some(client) = &self.client else { return false };
        let tool = Call::of(v).map(|c| c.tool);
        match (v.get("method").and_then(Value::as_str), v.get("id").filter(|id| !id.is_null())) {
            (Some(_), Some(id)) => {
                // Pings and lists don't keep it: a harness may send those by itself.
                let first = tool.is_some() && !self.called;
                if tool.is_some() {
                    (self.used, self.called) = (Instant::now(), true);
                }
                // Its first call connects the server to Chrome, which asks at once.
                if first {
                    let _ = self.shared.report.send(Update::Connecting);
                }
                self.open.push(Open { id: id.clone(), tool, sent: Instant::now(), told: first });
            }
            // One that's cancelled gets no answer, though the server may be a while letting go.
            (Some("notifications/cancelled"), None) => {
                let id = v.pointer("/params/requestId");
                self.open.retain(|o| Some(&o.id) != id);
                self.used = Instant::now();
            }
            _ => {}
        }
        client.send(v).is_ok()
    }

    /// The server answered request `id`.
    fn answered(&mut self, id: &Value, ok: bool) {
        let Some(i) = self.open.iter().position(|o| o.id == *id) else { return };
        let Some(tool) = self.open.remove(i).tool else { return };
        self.used = Instant::now();
        if ok && standin::lists_pages(&tool) {
            lock(&self.shared.standin).relisted();
        }
    }

    /// Takes a line the harness sent: the exit code when it's the last.
    fn take(&mut self, v: Value, start: Start) -> Option<i32> {
        if let Some(waiting) = &mut self.starting {
            if withdrawn(waiting, &v) {
                return None;
            }
            // An answer to what the server asked as it started is the server's.
            if v.get("method").is_none() {
                waiting.push(v);
                return None;
            }
        }
        if let Some(told) = self.outgrown(&v) {
            write_out(&self.shared.out, &told);
            return None;
        }
        let step = lock(&self.shared.standin).sent(&v);
        match step {
            Step::Answer(answer) => write_out(&self.shared.out, &answer),
            Step::Drop => {}
            Step::Pass => return self.pass(v, start),
        }
        None
    }

    fn pass(&mut self, v: Value, start: Start) -> Option<i32> {
        lock(&self.shared.driven).sent(&v);
        if let Some(call) = Call::of(&v) {
            let _ = self.shared.report.send(Update::Call(call));
        }
        if let Some(waiting) = &mut self.starting {
            waiting.push(v);
            return None;
        }
        if self.client.is_none() {
            return self.start(v, start);
        }
        (!self.send(&v)).then_some(0)
    }

    /// Starts chrome-devtools-mcp for `first`, on a thread of its own, and tells it what the
    /// harness was answered for it (`hello_again`).
    fn start(&mut self, first: Value, start: Start) -> Option<i32> {
        let cmd = match start() {
            Ok(cmd) => cmd,
            Err(e) => return self.unstarted(&first, &e.to_string()),
        };
        self.starting = Some(vec![first]);
        self.server = Arc::default();
        let (shared, server, done) = (self.shared.clone(), self.server.clone(), self.events.0.clone());
        let heard = heard(shared.clone(), server.clone(), done.clone());
        std::thread::spawn(move || {
            let started = Client::spawn(cmd, Stderr::Tail, Wire::JsonRpc2, heard).map_err(|e| e.to_string()).and_then(|client| {
                // Where the harness's `initialize` waits to go to it, nothing was answered here.
                if !lock(&shared.standin).lazy() {
                    return Ok(client);
                }
                match hello_again(&shared, &server, &client) {
                    Ok(()) => Ok(client),
                    Err(e) => {
                        client.end(END_GRACE);
                        Err(e)
                    }
                }
            });
            // A relay that ended meanwhile drops it, and with it the server.
            let _ = done.send(Event::Started(started));
        });
        None
    }

    /// A server started, or didn't: what waited for it goes to it, or is told why not.
    fn started(&mut self, started: std::result::Result<Client, String>) -> Option<i32> {
        let waiting = self.starting.take().unwrap_or_default();
        let client = match started {
            Ok(client) => client,
            Err(e) => return waiting.iter().find_map(|v| self.unstarted(v, &e)),
        };
        lock(&self.shared.standin).started();
        *lock(&self.server.stage) = Stage::Up;
        (self.client, self.used, self.called) = (Some(client), Instant::now(), false);
        let sent = waiting.iter().all(|v| self.send(v));
        (!sent).then_some(0)
    }

    /// A line chrome-devtools-mcp couldn't be started for: a session's `initialize`, before any
    /// was answered here, ends it, as a server that doesn't start does; a request is told why,
    /// and the next one starts it again.
    fn unstarted(&self, v: &Value, e: &str) -> Option<i32> {
        let why = format!("Couldn't start chrome-devtools-mcp with npx (Node.js has it): {e}");
        let Some(id) = v.get("id").filter(|id| !id.is_null()) else { return None };
        let out = &self.shared.out;
        match v.get("method").and_then(Value::as_str) {
            Some("initialize") => {
                eprintln!("{why}");
                return Some(1);
            }
            Some("tools/call") => write_out(out, &called(id, &why)),
            Some(_) => write_out(out, &json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": why } })),
            // An answer to something the server asked before it stopped.
            None => {}
        }
        None
    }
}

/// A tool call `id` answered with an error, in words.
fn called(id: &Value, why: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "result": { "content": [{ "type": "text", "text": why }], "isError": true } })
}

/// A tool's error with why the gate couldn't connect it to Chrome after chrome-devtools-mcp's own
/// words, which only say the connection failed. None for any other line.
fn explained(line: &Value, profiles: &Profiles) -> Option<Value> {
    if line.pointer("/result/isError").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let why = profiles.trouble()?;
    let mut line = line.clone();
    line.pointer_mut("/result/content")?.as_array_mut()?.push(json!({ "type": "text", "text": why }));
    Some(line)
}

/// Whether `v` cancels a request that waits for a server being started (`notifications/cancelled`
/// and its `requestId`), which is then let go of: neither goes to the server, and the cancelled
/// one gets no answer, as MCP has it.
fn withdrawn(waiting: &mut Vec<Value>, v: &Value) -> bool {
    if v.get("method").and_then(Value::as_str) != Some("notifications/cancelled") {
        return false;
    }
    let Some(id) = v.pointer("/params/requestId") else { return false };
    let Some(i) = waiting.iter().position(|w| w.get("method").is_some() && w.get("id") == Some(id)) else { return false };
    waiting.remove(i);
    true
}

/// Tells a server started after the harness was answered here what the harness said, and asks
/// its tools: when they aren't what the harness was told, the harness is told they changed.
fn hello_again(shared: &Shared, server: &Server, client: &Client) -> std::result::Result<(), String> {
    let hello = lock(&shared.standin).hello_again().ok_or("the harness said no initialize")?;
    // As near as can be to what the server reads as it starts.
    let config = (shared.config)();
    let (tx, rx) = channel();
    *lock(&server.own) = Some(tx);
    let told = (|| {
        let initialize = ask(client, &rx, &hello)?;
        client.notify("notifications/initialized", Value::Null).map_err(|e| e.to_string())?;
        let tools = ask(client, &rx, &json!({ "jsonrpc": "2.0", "id": standin::TOOLS_ID, "method": "tools/list" }))?;
        Ok::<_, String>((initialize, tools))
    })();
    *lock(&server.own) = None;
    let (initialize, tools) = told?;
    let (changed, keep) = lock(&shared.standin).check(initialize, tools, config, now_ms());
    if let Some((key, answers)) = keep {
        save_known(&shared.known_at, &key, answers);
    }
    if changed {
        write_out(&shared.out, &json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" }));
    }
    Ok(())
}

/// What's done with what chrome-devtools-mcp writes.
fn heard(shared: Arc<Shared>, server: Arc<Server>, events: Sender<Event>) -> impl FnMut(&crate::rpc::Link, Heard<'_>) + Send + 'static {
    move |_, h| match h {
        Heard::Line(_) if *lock(&server.stage) == Stage::Left => {}
        Heard::Line(line) => {
            // Only the answer to a request of Codealong's own while it waits for one: a harness
            // may name its own requests as it likes.
            let mine = line.get("method").is_none() && line.get("id").and_then(Value::as_str).is_some_and(standin::is_own);
            if let Some(tx) = lock(&server.own).as_ref().filter(|_| mine) {
                let _ = tx.send(Ok(line.clone()));
                return;
            }
            // Kept before the harness has them, so a session started once it has finds them.
            if let Some((key, answers)) = lock(&shared.standin).heard(line, now_ms()) {
                save_known(&shared.known_at, &key, answers);
            }
            let mut d = lock(&shared.driven);
            if d.heard(line, now_ms()) {
                let _ = shared.report.send(Update::Pages(d.pages().to_vec()));
            }
            drop(d);
            // Told before the harness has it, so the relay knows of it by the harness's next line.
            if let (None, Some(id)) = (line.get("method"), line.get("id")) {
                let ok = line.get("result").is_some_and(|r| r.get("isError").and_then(Value::as_bool) != Some(true));
                let _ = events.send(Event::Answered { id: id.clone(), ok });
            }
            write_out(&shared.out, explained(line, &shared.profiles).as_ref().unwrap_or(line));
        }
        Heard::Closed(tail) => {
            if let Some(tx) = lock(&server.own).as_ref() {
                let _ = tx.send(Err(tail.to_vec()));
            }
            if *lock(&server.stage) == Stage::Up {
                for l in tail {
                    eprintln!("{l}");
                }
                (shared.gone)();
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
/// cache: one that doesn't read is started over, and one that can't be written, or whose lock
/// can't be had, costs the next session only its server starting with it.
fn save_known(at: &std::path::Path, key: &str, answers: standin::Answers) {
    let Ok(_lock) = store::lock(at) else { return };
    let mut known: standin::Known = store::read_or_default(at);
    standin::keep(&mut known, key, answers);
    let _ = store::save(at, &known);
}

/// What the reporter is told: the session's pages as they are now, a call the harness made, or
/// that chrome-devtools-mcp may be connecting to Chrome, which then asks whether to let it in
/// (devtools/allow.rs).
enum Update {
    Pages(Vec<Page>),
    Call(Call),
    Connecting,
}

/// What the reporter has for the server, and the session the server found for it.
#[derive(Default)]
struct Report {
    pages: Vec<Page>,
    /// The latest call, until a session is found: the server looks for it in the records of
    /// sessions no process above this one is (devtools.rs `browser_pages_on`).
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
            Update::Connecting => return,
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
/// no session was found for them. `who` is kept as it knows it.
fn reporter(who: Arc<Mutex<Who>>) -> Sender<Update> {
    let (tx, rx) = channel::<Update>();
    let instance = format!("{}-{}", std::process::id(), now_ms());
    let session_var = std::env::var(start::SESSION_VAR).ok();
    std::thread::spawn(move || {
        let mut report = Report::default();
        loop {
            let next = if report.due { rx.recv_timeout(AGAIN_AFTER) } else { rx.recv().map_err(|_| RecvTimeoutError::Disconnected) };
            match next {
                Ok(update) => std::iter::once(update).chain(rx.try_iter()).for_each(|u| match u {
                    // Asked at once, beside what's reported: the prompt waits on it.
                    Update::Connecting => {
                        std::thread::spawn(|| server::ask_within(&Request::BrowserAllow, ASK_WAIT));
                    }
                    u => {
                        report.take(u);
                        lock(&who).call.clone_from(&report.call);
                    }
                }),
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
            lock(&who).session.clone_from(&report.session);
        }
    });
    tx
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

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
        let cmd = command(&[], None, &path_of(&node), || unreachable!("the harness's PATH had npx")).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        // An app opened from the Dock gave only the system's folders: the login shell's has it,
        // and chrome-devtools-mcp runs with that PATH, so npx finds the node beside it.
        let cmd = command(&[], None, &path_of(&bare), || path_of(&node)).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        assert_eq!(env_path(&cmd), Some(path_of(&node)));
        // No PATH at all isn't the session's folder: it's the fallback's turn.
        let cmd = command(&[], None, "", || path_of(&node)).unwrap();
        assert_eq!(std::path::Path::new(cmd.get_program()), node.join(npx()));
        // Neither has it: it fails as exec would, which browser_mcp says.
        let err = command(&[], None, &path_of(&bare), || path_of(&bare)).unwrap_err();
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
        let command = |extra: &[String]| command(extra, None, &path_of(&node), String::new).unwrap();
        let plain = args(&command(&[]));
        assert_eq!(plain[..2], ["-y".to_string(), format!("chrome-devtools-mcp@{}", crate::devtools::VERSION)]);
        assert!(plain.contains(&"--autoConnect".to_string()) && plain.contains(&"--no-usage-statistics".to_string()));
        for extra in [vec!["--isolated".to_string()], vec!["--browser-url=http://127.0.0.1:9222".to_string()], vec!["-u".to_string(), "http://127.0.0.1:9222".to_string()]] {
            let a = args(&command(&extra));
            assert!(!a.contains(&"--autoConnect".to_string()), "{a:?}");
            assert!(a.ends_with(&extra));
        }
        // Behind the gate, it's all it's told to connect to.
        let gated = args(&super::command(&["--auto-connect".to_string(), "--slim".to_string()], Some("ws://127.0.0.1:9/x"), &path_of(&node), String::new).unwrap());
        assert!(gated.ends_with(&["--wsEndpoint=ws://127.0.0.1:9/x".to_string(), "--slim".to_string()]), "{gated:?}");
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
    const TOOLS: &str = r#"{"tools":[{"name":"list_pages"},{"name":"new_page"},{"name":"take_snapshot"}]}"#;

    /// A stand-in for chrome-devtools-mcp: it writes a line to `started` as it starts and each
    /// line it's sent to `got`, and answers each request as the real one would, its tools
    /// `tools`; `initialize` only once there's a file `release`, as one slow to start, and a call only once
    /// there's no file `hold`. It writes a line to `ended` as it leaves, its input closed.
    fn fake(dir: &std::path::Path, tools: &str) -> std::process::Command {
        let file = |name: &str| dir.join(name).to_string_lossy().replace('\\', "/");
        let script = r#"echo started >> 'STARTED'
while IFS= read -r line; do
  printf '%s\n' "$line" >> 'GOT'
  case "$line" in *'"id":'*) ;; *) continue ;; esac
  id=${line#*\"id\":}; id=${id%%,*}; id=${id%%\}*}
  method=${line#*\"method\":\"}; method=${method%%\"*}
  case "$method" in
    initialize) while [ ! -f 'RELEASE' ]; do sleep 0.05; done; result='SERVED' ;;
    tools/list) result='TOOLS' ;;
    tools/call) while [ -f 'HOLD' ]; do sleep 0.05; done; result='{"content":[{"type":"text","text":"called"}]}' ;;
    *) result='{}' ;;
  esac
  printf '{"jsonrpc":"2.0","id":%s,"result":%s}\n' "$id" "$result"
done
echo ended >> 'ENDED'"#;
        let script = script.replace("STARTED", &file("started")).replace("GOT", &file("got")).replace("RELEASE", &file("release")).replace("HOLD", &file("hold")).replace("ENDED", &file("ended")).replace("SERVED", SERVED).replace("TOOLS", tools);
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
        starts: Arc<AtomicUsize>,
        /// How often the relay took a server's stopping for the end.
        gone: Arc<AtomicUsize>,
        done: Option<std::thread::JoinHandle<i32>>,
        /// What the relay told its reporter, and how many times it said Chrome may be asking.
        reports: Receiver<Update>,
        connecting: std::cell::Cell<usize>,
    }

    impl Talk {
        /// One whose chrome-devtools-mcp answers with `tools`, and fails to start with `broken`.
        fn new(dir: crate::fixtures::Scratch, tools: &'static str, broken: bool) -> Talk {
            std::fs::write(dir.join("release"), "").unwrap();
            Talk::held(dir, tools, broken)
        }

        /// One whose chrome-devtools-mcp doesn't answer `initialize` until `release`.
        fn held(dir: crate::fixtures::Scratch, tools: &'static str, broken: bool) -> Talk {
            Talk::resting(dir, tools, broken, Rest { after: REST_AFTER, shut_out: Box::new(|| false) })
        }

        /// One whose chrome-devtools-mcp is stopped as soon as it may be.
        fn restless(dir: crate::fixtures::Scratch) -> Talk {
            std::fs::write(dir.join("release"), "").unwrap();
            Talk::resting(dir, TOOLS, false, Rest { after: Duration::ZERO, shut_out: Box::new(|| false) })
        }

        /// One that's stopped once it has been idle a moment, but while the screen is `locked`;
        /// `looks` counts how often that was asked.
        fn behind_a_lock(dir: crate::fixtures::Scratch, locked: &Arc<AtomicBool>, looks: &Arc<AtomicUsize>) -> Talk {
            std::fs::write(dir.join("release"), "").unwrap();
            let (locked, looks) = (locked.clone(), looks.clone());
            let shut_out = move || {
                looks.fetch_add(1, Ordering::SeqCst);
                locked.load(Ordering::SeqCst)
            };
            Talk::resting(dir, TOOLS, false, Rest { after: Duration::from_millis(20), shut_out: Box::new(shut_out) })
        }

        fn resting(dir: crate::fixtures::Scratch, tools: &'static str, broken: bool, rest: Rest) -> Talk {
            Talk::held_to(dir, tools, broken, rest, Arc::default())
        }

        /// One whose session is held to `profiles`.
        fn held_to(dir: crate::fixtures::Scratch, tools: &'static str, broken: bool, rest: Rest, profiles: Arc<Profiles>) -> Talk {
            let (to, rx) = channel::<String>();
            let (said, from) = channel();
            let starts = Arc::new(AtomicUsize::new(0));
            let at = dir.join("browser-mcp.json");
            let (known, folder, counted) = (store::read_or_default(&at), dir.to_path_buf(), starts.clone());
            let gone = Arc::new(AtomicUsize::new(0));
            let lost = gone.clone();
            // chrome-devtools-mcp's config file is `config.json` here.
            let file = folder.join("config.json");
            let (report, reports) = channel();
            let done = std::thread::spawn(move || {
                let mut start = move || {
                    counted.fetch_add(1, Ordering::SeqCst);
                    if broken { Err(std::io::Error::from(std::io::ErrorKind::NotFound)) } else { Ok(fake(&folder, tools)) }
                };
                let config = move || std::fs::read(&file).ok();
                let relay = Relay::new(Standin::new(&[], config(), known), Box::new(config), at, Arc::new(Mutex::new(Said(said, Vec::new()))), report, Arc::new(move || { lost.fetch_add(1, Ordering::SeqCst); }), rest).held_by(profiles);
                relay.run(std::io::BufReader::new(Lines { rx, line: Vec::new(), at: 0 }), &mut start)
            });
            Talk { dir, to: Some(to), from, starts, gone, done: Some(done), reports, connecting: std::cell::Cell::new(0) }
        }

        /// How many times the relay has said chrome-devtools-mcp may be waiting on Chrome's prompt.
        fn connecting(&self) -> usize {
            let more = self.reports.try_iter().filter(|u| matches!(u, Update::Connecting)).count();
            self.connecting.set(self.connecting.get() + more);
            self.connecting.get()
        }

        fn release(&self) {
            std::fs::write(self.dir.join("release"), "").unwrap();
        }

        /// Waits until chrome-devtools-mcp has started.
        fn until_started(&self) {
            let since = std::time::Instant::now();
            while self.started() == 0 {
                assert!(since.elapsed() < Duration::from_secs(30), "chrome-devtools-mcp never started");
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        /// Waits until `n` of the chrome-devtools-mcps it started have left.
        fn until_ended(&self, n: usize) {
            let since = Instant::now();
            while self.ended() < n {
                assert!(since.elapsed() < Duration::from_secs(30), "{} of {n} servers ended", self.ended());
                std::thread::sleep(Duration::from_millis(20));
            }
        }

        fn ended(&self) -> usize {
            std::fs::read_to_string(self.dir.join("ended")).unwrap_or_default().lines().count()
        }

        fn calls(&self) -> Vec<Value> {
            self.got().into_iter().filter(|l| l["method"] == "tools/call").map(|l| l["id"].clone()).collect()
        }

        fn send(&self, line: Value) {
            self.to.as_ref().unwrap().send(line.to_string()).unwrap();
        }

        fn heard(&self) -> Value {
            self.from.recv_timeout(Duration::from_secs(30)).expect("codealong browser mcp said nothing")
        }

        /// Sends request `id` and waits for its answer, passing over what comes before it.
        fn ask(&self, id: impl Into<Value>, method: &str, params: Value) -> (Value, Vec<Value>) {
            let id = id.into();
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

        /// What a harness opens with: it asks for the newer protocol first, and `initialize`s once
        /// that's refused.
        fn hello(&self) -> Value {
            assert_eq!(self.ask("server-discover-probe-1", "server/discover", json!({})).0["error"]["code"], -32601);
            let params = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "harness", "version": "1" } });
            let (answer, _) = self.ask(0, "initialize", params);
            self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
            answer
        }

        /// What a call of `tool` was answered: its text, and whether it's an error.
        fn tool(&self, id: i64, tool: &str) -> (String, bool) {
            let result = self.ask(id, "tools/call", json!({ "name": tool, "arguments": {} })).0["result"].clone();
            (result["content"][0]["text"].as_str().unwrap().to_string(), result["isError"] == true)
        }

        fn call(&self, id: impl Into<Value>) -> (Value, Vec<Value>) {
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
            assert_eq!(self.gone.load(Ordering::SeqCst), 0, "a server it stopped itself isn't one that was lost");
            (code, self.dir)
        }
    }

    /// browser-mcp.json as chrome-devtools-mcp answered a harness before, in a new scratch folder.
    fn knowing(tag: &str, tools: &str) -> crate::fixtures::Scratch {
        knowing_with(tag, tools, None)
    }

    /// `knowing`, with chrome-devtools-mcp's config file `config`.
    fn knowing_with(tag: &str, tools: &str, config: Option<&[u8]>) -> crate::fixtures::Scratch {
        let dir = crate::fixtures::scratch(tag);
        if let Some(config) = config {
            std::fs::write(dir.join("config.json"), config).unwrap();
        }
        let answers = standin::Answers { initialize: serde_json::from_str(SERVED).unwrap(), tools: serde_json::from_str(tools).unwrap(), at: now_ms() };
        save_known(&dir.join("browser-mcp.json"), &standin::key(&[], config, "2025-06-18"), answers);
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

    /// A server connected before settings said which profiles sessions reach has them all: the
    /// next call goes to one that's behind the gate, and pages are listed again first.
    #[test]
    fn a_server_from_before_the_profiles_were_held_takes_no_more_calls() {
        let ruled = Arc::new(AtomicBool::new(false));
        let held = ruled.clone();
        let profiles = Arc::new(Profiles::ruled_by(move || held.load(Ordering::SeqCst)));
        // It started connected to Chrome itself.
        assert_eq!(profiles.gate().unwrap(), None);
        let dir = knowing("browser-outgrown", TOOLS);
        std::fs::write(dir.join("release"), "").unwrap();
        let s = Talk::held_to(dir, TOOLS, false, Rest { after: REST_AFTER, shut_out: Box::new(|| false) }, profiles.clone());
        s.hello();
        s.tool(1, "list_pages");
        s.tool(2, "list_pages");
        assert_eq!(s.starts(), 1);
        ruled.store(true, Ordering::SeqCst);
        assert_eq!(s.tool(3, "list_pages"), ("called".to_string(), false));
        assert_eq!(s.starts(), 2);
        s.until_ended(1);
        // The one behind the gate isn't outgrown.
        assert!(profiles.gate().unwrap().is_some_and(|at| at.starts_with("ws://127.0.0.1:")));
        s.tool(4, "list_pages");
        assert_eq!(s.starts(), 2);
        s.end();
    }

    #[test]
    fn a_failed_call_says_why_the_gate_let_nothing_in() {
        let line = called(&json!(1), "Unexpected server response: 503");
        assert_eq!(explained(&line, &Profiles::default()), None);
        let shut = |_: &str, _: &str| Ok(());
        let dir = crate::fixtures::scratch("browser-explained");
        let outside = Outside { reach: Box::new(|| Reach { why: "None is open to it.".into(), ..Reach::default() }), open: Box::new(shut), data: dir.to_path_buf(), kept: dir.join("contexts.json") };
        let profiles = Profiles { link: Mutex::new(Some(Link::listen(outside).unwrap())), ..Profiles::default() };
        let at = lock(&profiles.link).as_ref().unwrap().endpoint().replace("ws://", "");
        let (host, path) = at.split_once('/').unwrap();
        let mut stream = std::net::TcpStream::connect(host).unwrap();
        write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
        let mut said = String::new();
        std::io::Read::read_to_string(&mut stream, &mut said).unwrap();
        assert!(said.starts_with("HTTP/1.1 503"), "{said}");
        // It's kept as the connection's thread ends, just after it's turned away.
        let since = Instant::now();
        let told = loop {
            if let Some(told) = explained(&line, &profiles) {
                break told;
            }
            assert!(since.elapsed() < Duration::from_secs(30), "nothing said why");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(told["result"]["content"][1]["text"], "None is open to it.");
        assert_eq!(explained(&json!({ "id": 2, "result": { "content": [] } }), &profiles), None);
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

    /// A call the harness cancels while the server starts for it is never sent, and the harness
    /// is answered meanwhile what's answered without it.
    #[test]
    fn a_call_cancelled_while_the_server_starts_is_never_sent() {
        let s = Talk::held(knowing("browser-lazy-cancel", TOOLS), TOOLS, false);
        s.hello();
        s.send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "new_page", "arguments": { "url": "https://example.com/" } } }));
        s.until_started();
        s.send(json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 2, "reason": "Esc" } }));
        // Answered while it starts, after the cancel was read.
        assert_eq!(s.ask(3, "ping", json!({})).0["result"], json!({}));
        s.release();
        let (answer, before) = s.call(4);
        assert_eq!(answer["result"]["content"][0]["text"], "called");
        assert!(before.iter().all(|l| l["id"] != 2), "no answer to the cancelled call: {before:?}");
        assert_eq!(s.calls(), [json!(4)]);
        assert!(!s.got().iter().any(|l| l["method"] == "notifications/cancelled"));
        s.end();
    }

    /// A harness that lets go while the server starts leaves nothing for it to do.
    #[test]
    fn a_call_left_when_the_harness_goes_while_the_server_starts_is_never_sent() {
        let s = Talk::held(knowing("browser-lazy-gone", TOOLS), TOOLS, false);
        s.hello();
        s.send(json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": { "name": "new_page", "arguments": {} } }));
        s.until_started();
        let (code, dir) = s.end();
        assert_eq!(code, 0);
        // What was started meanwhile finishes starting, and is ended with nothing more sent.
        std::fs::write(dir.join("release"), "").unwrap();
        let got = || std::fs::read_to_string(dir.join("got")).unwrap_or_default();
        let since = std::time::Instant::now();
        while !got().contains("codealong:tools") {
            assert!(since.elapsed() < Duration::from_secs(30), "it never finished starting: {}", got());
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!got().contains("tools/call"), "{}", got());
    }

    /// A harness may name its requests as it likes, Codealong's own way too.
    #[test]
    fn a_request_named_like_codealongs_own_is_answered() {
        let s = Talk::new(knowing("browser-lazy-ids", TOOLS), TOOLS, false);
        s.hello();
        assert_eq!(s.call("codealong:1").0["result"]["content"][0]["text"], "called");
        assert_eq!(s.ask("codealong:tools", "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(s.end().0, 0);
    }

    /// A config file edited after a session began is what its server reads: what it answers is
    /// kept for the edited one, and the config the session began with keeps its own.
    #[test]
    fn a_config_edited_before_the_first_call_keeps_its_answers_apart() {
        const FEWER: &str = r#"{"tools":[{"name":"take_snapshot"}]}"#;
        let (before, after) = (br#"{"categoryNetwork":true}"#, br#"{"categoryNetwork":false}"#);
        let s = Talk::new(knowing_with("browser-lazy-edited", TOOLS, Some(before)), FEWER, false);
        s.hello();
        std::fs::write(s.dir.join("config.json"), after).unwrap();
        let (_, told) = s.call(1);
        assert_eq!(told, [json!({ "jsonrpc": "2.0", "method": "notifications/tools/list_changed" })]);
        let (_, dir) = s.end();
        let known: standin::Known = store::read_or_default(&dir.join("browser-mcp.json"));
        let tools = |config: &[u8]| known.get(&standin::key(&[], Some(config), "2025-06-18")).map(|a| a.tools.clone());
        assert_eq!(tools(before), Some(serde_json::from_str(TOOLS).unwrap()));
        assert_eq!(tools(after), Some(serde_json::from_str(FEWER).unwrap()));
    }

    /// A server that sat idle is stopped and answered for; the next call starts another, and one
    /// on a page waits until the agent has had that one's ids.
    #[test]
    fn an_idle_server_is_stopped_and_the_next_call_starts_another() {
        let s = Talk::restless(knowing("browser-rest", TOOLS));
        s.hello();
        assert_eq!(s.tool(1, "list_pages"), ("called".into(), false));
        s.until_ended(1);
        // Answered without it, and a call with an old page id too.
        assert_eq!(s.ask(2, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(s.ask(3, "ping", json!({})).0["result"], json!({}));
        let (why, failed) = s.tool(4, "take_snapshot");
        assert!(failed && why.contains("list_pages"), "{why}");
        assert_eq!(s.starts(), 1);
        // The next one watches its config file now, so it stays, and the list lets calls by.
        std::fs::write(s.dir.join("config.json"), r#"{"watchConfig":true}"#).unwrap();
        assert_eq!(s.tool(5, "list_pages"), ("called".into(), false));
        assert_eq!(s.tool(6, "take_snapshot"), ("called".into(), false));
        assert_eq!((s.starts(), s.started(), s.ended()), (2, 2, 1));
        assert_eq!(s.calls(), [json!(1), json!(5), json!(6)]);
        assert_eq!(s.end().0, 0);
    }

    /// The reporter hears that chrome-devtools-mcp may be waiting on Chrome's prompt at a server's
    /// first call, which connects it, and at a call that waits a while, as one that lost Chrome
    /// connects again at its next call; not at a quick call, a list or a ping.
    #[test]
    fn the_server_is_told_when_chrome_may_be_asking() {
        let s = Talk::new(knowing("browser-asking", TOOLS), TOOLS, false);
        s.hello();
        assert_eq!(s.ask(1, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(s.ask(2, "ping", json!({})).0["result"], json!({}));
        assert_eq!(s.connecting(), 0);
        assert_eq!(s.tool(3, "list_pages"), ("called".into(), false));
        assert_eq!(s.connecting(), 1);
        assert_eq!(s.tool(4, "take_snapshot"), ("called".into(), false));
        assert_eq!(s.connecting(), 1, "a quick call");
        std::fs::write(s.dir.join("hold"), "").unwrap();
        s.send(json!({ "jsonrpc": "2.0", "id": 5, "method": "tools/call", "params": { "name": "take_snapshot", "arguments": {} } }));
        let since = Instant::now();
        while s.connecting() < 2 {
            assert!(since.elapsed() < Duration::from_secs(30), "a call that waits is never told");
            std::thread::sleep(Duration::from_millis(50));
        }
        std::fs::remove_file(s.dir.join("hold")).unwrap();
        assert_eq!(s.heard()["id"], 5);
        assert_eq!(s.connecting(), 2, "told once for it");
        assert_eq!(s.end().0, 0);

        // A server started again after it rested is told at its first call too.
        let s = Talk::restless(knowing("browser-asking-again", TOOLS));
        s.hello();
        assert_eq!(s.tool(1, "list_pages"), ("called".into(), false));
        s.until_ended(1);
        assert_eq!(s.tool(2, "list_pages"), ("called".into(), false));
        assert_eq!((s.starts(), s.connecting()), (2, 2));
        assert_eq!(s.end().0, 0);
    }

    /// With the screen locked nobody can allow the next server's connection to Chrome, so an idle
    /// one that has connected is kept, its ids good, until the screen is unlocked. One that hasn't
    /// connected has nothing to lose.
    #[test]
    fn an_idle_server_connected_to_chrome_is_kept_while_the_screen_is_locked() {
        let (locked, looks) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
        let s = Talk::behind_a_lock(knowing("browser-rest-locked", TOOLS), &locked, &looks);
        s.hello();
        assert_eq!(s.tool(1, "list_pages"), ("called".into(), false));
        let since = Instant::now();
        while looks.load(Ordering::SeqCst) < 3 {
            assert!(since.elapsed() < Duration::from_secs(30), "an idle server is never looked at");
            assert_eq!(s.ended(), 0);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.tool(2, "take_snapshot"), ("called".into(), false));
        assert_eq!((s.starts(), s.ended()), (1, 0));
        locked.store(false, Ordering::SeqCst);
        s.until_ended(1);
        assert_eq!(s.end().0, 0);

        // Started with its session, for what it answers, and given no call.
        let (locked, looks) = (Arc::new(AtomicBool::new(true)), Arc::new(AtomicUsize::new(0)));
        let s = Talk::behind_a_lock(crate::fixtures::scratch("browser-rest-locked-first"), &locked, &looks);
        s.hello();
        s.ask(1, "tools/list", json!({}));
        s.until_ended(1);
        assert_eq!(s.end().0, 0);
    }

    /// However long a call takes, its server isn't idle until it's answered.
    #[test]
    fn a_server_with_a_call_unanswered_is_not_stopped() {
        let s = Talk::restless(knowing("browser-rest-busy", TOOLS));
        s.hello();
        std::fs::write(s.dir.join("hold"), "").unwrap();
        s.send(json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "new_page", "arguments": {} } }));
        let since = Instant::now();
        while s.calls().is_empty() {
            assert!(since.elapsed() < Duration::from_secs(30), "the call never came");
            std::thread::sleep(Duration::from_millis(20));
        }
        // Answered by the relay, which so has looked whether to stop the server, twice.
        for probe in ["p1", "p2"] {
            assert_eq!(s.ask(probe, "server/discover", json!({})).0["error"]["code"], -32601);
        }
        assert_eq!(s.ended(), 0);
        std::fs::remove_file(s.dir.join("hold")).unwrap();
        let answer = s.heard();
        assert_eq!((&answer["id"], &answer["result"]["content"][0]["text"]), (&json!(1), &json!("called")));
        s.until_ended(1);
        assert_eq!(s.end().0, 0);
    }

    /// The first session of a new version starts its server to learn what it answers, and
    /// doesn't keep it either.
    #[test]
    fn a_server_started_with_its_session_is_stopped_once_its_answers_are_kept() {
        let s = Talk::restless(crate::fixtures::scratch("browser-rest-first"));
        s.hello();
        assert_eq!(s.ended(), 0, "not before its tools are known");
        s.ask(1, "tools/list", json!({}));
        s.until_ended(1);
        assert_eq!(s.ask(2, "tools/list", json!({})).0["result"], serde_json::from_str::<Value>(TOOLS).unwrap());
        assert_eq!(s.starts(), 1);
        assert_eq!(s.end().0, 0);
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
}
