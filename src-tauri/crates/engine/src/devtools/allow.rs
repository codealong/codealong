//! Pressing Allow on Chrome's "Allow remote debugging?" for Codealong's own connections, with
//! `[browser] allow_own_connections` on. Chrome asks each time a program connects to the Chrome
//! you have open (`--autoConnect`), and nothing remembers the answer (.claude/rules/chrome.md):
//! with a chrome-devtools-mcp for each session, stopped while idle, that's a prompt for every
//! session and every return from idle.
//!
//! A `codealong browser mcp` tells the server when its chrome-devtools-mcp may be connecting: at
//! the first call of a tool it passes on, and at one that goes unanswered a while, as a server
//! that lost Chrome connects again (cli/browser.rs `Update::Connecting`). The server knows it by
//! the socket's other end, which can't be made up, and takes it only from a process whose command
//! line is `codealong browser mcp` (`is_relay`). For `WATCH` after, it looks for Chrome's prompt
//! (os/accessibility.rs), and presses Allow only when every connection Chrome holds open on its
//! debugging port comes from a chrome-devtools-mcp a `codealong browser mcp` started (`ours`). A
//! connection from anything else, or from a process it can't see (another user's), leaves the
//! prompt for you, and so does the setting turned off meanwhile. Where settings say which of
//! Chrome's profiles sessions reach, the relay itself connects, for the gate it holds
//! chrome-devtools-mcp to (devtools/gate.rs), and nothing else is let in. That holds what's let in to what goes through the relay, whose pages show on a session's
//! card; anything running as you could start one, as it could any program.
//!
//! It goes by the prompt's English words: Chrome in another language is never pressed. Pressing
//! takes Accessibility for the app the server runs from (System Settings › Privacy & Security ›
//! Accessibility): until it's on, macOS is asked once to ask you, and a notice says why nothing is
//! pressed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::engine::{Handle, Trouble};
use crate::os::accessibility::{self, Pressed};
use crate::procs::{PsLine, Socket};

/// What Chrome's prompt says, as Chrome 144 and later have it in English (seen on Chrome 154,
/// 2026-12-13): a sheet on the window in front, with this heading and the buttons "Turn off in
/// settings", "Cancel" and "Allow".
pub const HEADING: &str = "Allow remote debugging?";
pub const ALLOW: &str = "Allow";

/// How long after a relay asks the server looks for the prompt: chrome-devtools-mcp connects as
/// soon as it has the call, and Chrome asks at once.
const WATCH: Duration = Duration::from_secs(20);

/// How often it looks meanwhile, and how long after pressing it looks again: the sheet takes a
/// moment to go, and a second connection's prompt follows the first.
const EVERY: Duration = Duration::from_millis(500);
const AFTER_PRESSING: Duration = Duration::from_secs(1);

/// How many looks in a row may find Allow and have it go before it's pressed: a prompt answered
/// meanwhile goes once, so one that's there again each time can't be pressed.
const MOST_GONE: usize = 3;

/// How far up from a connection's process its relay is looked for: chrome-devtools-mcp's node is
/// two below it (`codealong browser mcp` › `npm exec` › `chrome-devtools-mcp`).
const MOST_UP: usize = 8;

/// How long the one `ps` that lists the processes may take.
const PS_WAIT: Duration = Duration::from_secs(5);

/// Whether a command line is `codealong browser mcp`'s, by any path to it (a link to the app's
/// binary, the binary in the app) and with any arguments after. `ps` ends it with a newline.
pub fn is_relay(command: &str) -> bool {
    let Some((program, rest)) = command.trim().split_once(" browser mcp") else { return false };
    (rest.is_empty() || rest.starts_with(' ')) && (program == "codealong" || program.ends_with("/codealong"))
}

/// Whether a command line is chrome-devtools-mcp's: the name its node process gives itself, as
/// `ps` lists it, or node running it from its package.
fn is_devtools_mcp(command: &str) -> bool {
    let Some((program, rest)) = crate::util::program_and_rest(command) else { return false };
    match crate::util::program_name(program) {
        "chrome-devtools-mcp" => true,
        "node" => rest.split_whitespace().next().is_some_and(|script| script.contains("/chrome-devtools-mcp/")),
        _ => false,
    }
}

/// A process's name without its arguments, which can hold what's private (a token, an address).
fn name_of(command: &str) -> &str {
    crate::util::program_and_rest(command).map_or("", |(program, _)| crate::util::program_name(program))
}

/// Whether process `pid` is a chrome-devtools-mcp with a relay above it, by the processes `procs`
/// lists, or a relay itself, whose gate connects in its place (devtools/gate.rs). Where settings
/// hold sessions to some of Chrome's profiles (`gated`), only the gate's: a server that connects
/// by itself, one started before they did say, has them all.
fn started_by_relay(pid: u32, procs: &[PsLine], gated: bool) -> bool {
    let line = |pid: u32| procs.iter().find(|p| p.pid == pid);
    if line(pid).is_some_and(|p| is_relay(&p.command)) {
        return true;
    }
    if gated || !line(pid).is_some_and(|p| is_devtools_mcp(&p.command)) {
        return false;
    }
    let mut at = pid;
    for _ in 0..=MOST_UP {
        let Some(p) = line(at) else { return false };
        if is_relay(&p.command) {
            return true;
        }
        if p.ppid <= 1 {
            return false;
        }
        at = p.ppid;
    }
    false
}

/// Whether Allow may be pressed: every connection Chrome holds open on `port` has at its other end
/// a socket of a chrome-devtools-mcp a relay started, or of a relay's gate, which alone will do
/// where it's `gated` (`started_by_relay`). The processes, or why not, which names a process by its
/// program alone.
pub fn ours(port: u16, sockets: &[Socket], procs: &[PsLine], gated: bool) -> Result<Vec<u32>, String> {
    let held: Vec<&Socket> = sockets.iter().filter(|s| s.open && s.local.port() == port).collect();
    if held.is_empty() {
        return Err("no connection to Chrome is open".into());
    }
    let mut from = Vec::new();
    for s in held {
        let Some(client) = sockets.iter().find(|c| c.local == s.remote && c.remote == s.local) else {
            return Err(format!("the connection from {} is no process of yours", s.remote));
        };
        if !started_by_relay(client.pid, procs, gated) {
            let name = procs.iter().find(|p| p.pid == client.pid).map_or("a process that has gone", |p| name_of(&p.command));
            return Err(format!("the connection from process {} ({name}) {}", client.pid, if gated { "isn't held to the Chrome profiles your settings let sessions reach" } else { "isn't Codealong's chrome-devtools-mcp" }));
        }
        from.push(client.pid);
    }
    Ok(from)
}

/// Until when the server looks for the prompt, and whether a thread is looking.
#[derive(Debug, Default)]
pub struct Watch {
    until: Option<Instant>,
    looking: bool,
}

impl Watch {
    /// A relay asked at `now`: whether a thread has to be started to look.
    pub fn on_asked(&mut self, now: Instant) -> bool {
        self.until = Some(self.until.map_or(now + WATCH, |u| u.max(now + WATCH)));
        !std::mem::replace(&mut self.looking, true)
    }

    /// Whether to look again at `now`, with the setting `on` or not: no once the watch is over or
    /// the setting is off, when the thread stops.
    pub fn on_look(&mut self, now: Instant, on: bool) -> bool {
        let go_on = on && self.until.is_some_and(|u| now < u);
        if !go_on {
            (self.until, self.looking) = (None, false);
        }
        go_on
    }

    /// The thread ended without saying so (it panicked): the next ask starts another.
    pub fn on_lost(&mut self) {
        self.looking = false;
    }
}

static WATCHING: Mutex<Watch> = Mutex::new(Watch { until: None, looking: false });

fn watching() -> std::sync::MutexGuard<'static, Watch> {
    WATCHING.lock().unwrap_or_else(|e| e.into_inner())
}

/// The server's side of a relay's ask: `pid` is the process at the socket's other end. Watches
/// for the prompt when the setting is on and the asker is a relay; says why not otherwise.
pub fn asked(engine: &Handle, pid: Option<u32>) -> Result<(), String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    // A notice from before it was turned off goes with it.
    if !cfg.browser.allow_own_connections {
        engine.went(Trouble::ChromeAllow, Ok(()));
        return Ok(());
    }
    let pid = pid.ok_or("Only a caller the socket names may ask.")?;
    if !crate::procs::command_line(pid).is_some_and(|c| is_relay(&c)) {
        return Err("Only codealong browser mcp asks this.".into());
    }
    if !crate::os::is_macos() {
        let why = crate::os::only_on_macos("Answering Chrome's prompt for Codealong's own connections");
        engine.went(Trouble::ChromeAllow, Err(why.to_string()));
        return Ok(());
    }
    if !accessibility::trusted(false) {
        static ASKED: AtomicBool = AtomicBool::new(false);
        // macOS asks once a run: it lists the app in System Settings with its switch off.
        if !ASKED.swap(true, Ordering::Relaxed) {
            eprintln!("{}", untrusted());
            accessibility::trusted(true);
        }
        engine.went(Trouble::ChromeAllow, Err(untrusted()));
        return Ok(());
    }
    engine.went(Trouble::ChromeAllow, Ok(()));
    if watching().on_asked(Instant::now()) {
        eprintln!("Looking for Chrome's remote debugging prompt, for codealong browser mcp (process {pid}).");
        let engine = engine.clone();
        crate::throttle::background("chrome-allow", move || look(&engine), |done| {
            if done.is_none() {
                watching().on_lost();
            }
        });
    }
    Ok(())
}

fn untrusted() -> String {
    let app = app_name();
    format!("Codealong can't press Allow when Chrome asks to let its sessions debug it: turn on {app} in System Settings › Privacy & Security › Accessibility.")
}

/// The app the server runs from, as System Settings lists it: Codealong, or Codealong Dev.
fn app_name() -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    exe.ancestors().find_map(|p| p.file_name()?.to_str()?.strip_suffix(".app").map(str::to_string)).unwrap_or_else(|| "Codealong".into())
}

/// What one look for the prompt came to.
#[derive(Debug)]
enum Looked {
    /// Chrome shows no prompt.
    NotShown,
    /// Allow was pressed, for these processes.
    Allowed(Vec<u32>),
    /// It's left for you, and why.
    Left(String),
    /// Allow went before it could be pressed: you answered it, or an earlier press only then took.
    Gone,
}

/// How many looks in a row found Allow gone as it was to be pressed.
#[derive(Debug, Default)]
struct Gone(usize);

impl Gone {
    /// Why the prompt wasn't answered, when a look says it's there and can't be pressed. A button
    /// that went leaves nothing to answer, so it's looked for again, up to `MOST_GONE` times.
    fn on_looked(&mut self, looked: &anyhow::Result<Looked>) -> Option<String> {
        self.0 = if matches!(looked, Ok(Looked::Gone)) { self.0 + 1 } else { 0 };
        match looked {
            Err(e) => Some(format!("Accessibility didn't press Allow in Chrome's prompt: {e:#}.")),
            Ok(_) if self.0 >= MOST_GONE => Some("Accessibility didn't press Allow in Chrome's prompt: the button went each time it was to be pressed.".into()),
            Ok(_) => None,
        }
    }
}

/// Whether `[browser] allow_own_connections` is on now.
fn turned_on() -> bool {
    crate::config::current().is_ok_and(|c| c.browser.allow_own_connections)
}

/// Looks for the prompt until the watch is over, or the setting is turned off.
fn look(engine: &Handle) {
    let mut left: Option<String> = None;
    let mut gone = Gone::default();
    while watching().on_look(Instant::now(), turned_on()) {
        let looked = look_once();
        if let Some(why) = gone.on_looked(&looked) {
            let why = if accessibility::trusted(false) { why } else { untrusted() };
            engine.went(Trouble::ChromeAllow, Err(why));
        }
        let wait = match looked {
            Ok(Looked::Allowed(from)) => {
                eprintln!("Allowed Chrome's remote debugging for Codealong's chrome-devtools-mcp (process {from:?}).");
                engine.went(Trouble::ChromeAllow, Ok(()));
                AFTER_PRESSING
            }
            // Said once a watch: it's looked at again until the watch is over.
            Ok(Looked::Left(why)) => {
                if left.as_ref() != Some(&why) {
                    eprintln!("Left Chrome's remote debugging prompt for you: {why}.");
                    left = Some(why);
                }
                EVERY
            }
            Ok(Looked::NotShown | Looked::Gone) | Err(_) => EVERY,
        };
        std::thread::sleep(wait);
    }
}

/// One look for the prompt, pressing Allow where it may be. Fails when it can't be pressed.
fn look_once() -> anyhow::Result<Looked> {
    let Some(port) = crate::chrome::debugging_port() else { return Ok(Looked::NotShown) };
    let Some(chrome) = crate::procs::sockets_on(port).into_iter().find(|s| s.listening).map(|s| s.pid) else { return Ok(Looked::NotShown) };
    let mut verdict = Err(String::new());
    let pressed = accessibility::press_on_sheet(chrome, HEADING, ALLOW, || {
        if !turned_on() {
            verdict = Err("allow_own_connections is off".into());
            return false;
        }
        // As they are with the prompt shown: the connection it asks about is open.
        let listed = crate::procs::list(PS_WAIT);
        let gated = crate::config::current().map_or(true, |cfg| crate::boundary::chrome_ruled(&cfg));
        verdict = ours(port, &crate::procs::sockets_on(port), &listed.lines, gated);
        verdict.is_ok()
    })?;
    Ok(match (pressed, verdict) {
        (Pressed::NotShown, _) => Looked::NotShown,
        (Pressed::Gone, _) => Looked::Gone,
        (_, Ok(from)) => Looked::Allowed(from),
        (_, Err(why)) => Looked::Left(why),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pid: u32, ppid: u32, command: &str) -> PsLine {
        PsLine { pid, ppid, tty: "??".into(), cpu: None, command: command.into() }
    }

    fn socket(pid: u32, local: &str, remote: &str) -> Socket {
        Socket { pid, local: local.parse().unwrap(), remote: remote.parse().unwrap(), listening: false, open: true }
    }

    /// The processes chrome-devtools-mcp runs as under a relay, as `ps` listed them (2026-12-13),
    /// and a script of yours beside them.
    fn procs() -> Vec<PsLine> {
        vec![
            line(1712, 1, "/Applications/Northwind.app/Contents/MacOS/northwind"),
            line(31611, 1712, "/Users/me/.local/bin/codealong browser mcp"),
            line(42084, 31611, "npm exec chrome-devtools-mcp@1.15.0 --no-usage-statistics --backgroundNewPages --autoConnect"),
            line(42119, 42084, "chrome-devtools-mcp"),
            line(500, 1712, "node /Users/me/projects/atlas/scrape.js"),
            line(4775, 1, "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
        ]
    }

    #[test]
    fn a_relay_is_codealong_browser_mcp_by_any_path() {
        assert!(is_relay("/Users/me/.local/bin/codealong browser mcp"));
        assert!(is_relay("/Applications/Codealong Dev.app/Contents/MacOS/codealong browser mcp -- --isolated"));
        assert!(is_relay("codealong browser mcp"));
        // As `ps -o command=` prints the one install.rs writes.
        assert!(is_relay("/Users/me/.local/bin/codealong browser mcp\n"));
        assert!(!is_relay("/usr/local/bin/notcodealong browser mcp"));
        assert!(!is_relay("codealong browser mcpx"));
        assert!(!is_relay("codealong browser"));
        assert!(!is_relay("node scrape.js codealong browser mcp"));
    }

    /// Chrome's end of each connection is matched to the process at the other: one a relay
    /// started may be let in, and with anything else open on the port, nothing is.
    /// With settings holding sessions to some of Chrome's profiles, what isn't behind the gate has
    /// all of them: a chrome-devtools-mcp started before they did is left for you to let in.
    #[test]
    fn only_the_relays_own_connection_will_do_where_profiles_are_held() {
        let chrome = Socket { listening: true, open: false, ..socket(4775, "127.0.0.1:9222", "0.0.0.0:0") };
        let to = |pid: u32| [chrome.clone(), socket(4775, "127.0.0.1:9222", "127.0.0.1:50001"), socket(pid, "127.0.0.1:50001", "127.0.0.1:9222")];
        assert_eq!(ours(9222, &to(31611), &procs(), true), Ok(vec![31611]));
        assert_eq!(ours(9222, &to(31611), &procs(), false), Ok(vec![31611]));
        assert!(ours(9222, &to(42119), &procs(), true).unwrap_err().contains("isn't held to the Chrome profiles"));
        assert!(ours(9222, &to(500), &procs(), true).is_err());
    }

    #[test]
    fn only_connections_a_relay_started_are_ours() {
        let listener = Socket { pid: 4775, local: "127.0.0.1:9222".parse().unwrap(), remote: "0.0.0.0:0".parse().unwrap(), listening: true, open: false };
        let relays = vec![listener.clone(), socket(4775, "127.0.0.1:9222", "127.0.0.1:63707"), socket(42119, "127.0.0.1:63707", "127.0.0.1:9222")];
        assert_eq!(ours(9222, &relays, &procs(), false), Ok(vec![42119]));

        // A script of yours connected too: the prompt may be for it.
        let mut with_script = relays.clone();
        with_script.extend([socket(4775, "127.0.0.1:9222", "127.0.0.1:50001"), socket(500, "127.0.0.1:50001", "127.0.0.1:9222")]);
        let why = ours(9222, &with_script, &procs(), false).unwrap_err();
        assert!(why.contains("process 500 (node)"), "{why}");
        assert!(!why.contains("scrape.js"), "its arguments are left out: {why}");

        // One whose other end isn't to be seen: another user's process.
        let mut unseen = relays.clone();
        unseen.push(socket(4775, "127.0.0.1:9222", "127.0.0.1:50002"));
        assert!(ours(9222, &unseen, &procs(), false).unwrap_err().contains("127.0.0.1:50002 is no process of yours"));

        // One whose process went before `ps` listed it.
        let gone = vec![listener.clone(), socket(4775, "127.0.0.1:9222", "127.0.0.1:50003"), socket(600, "127.0.0.1:50003", "127.0.0.1:9222")];
        assert!(ours(9222, &gone, &procs(), false).unwrap_err().contains("a process that has gone"));

        // A closing connection on Chrome's side asks nothing; with none open there's none to let in.
        let closing = Socket { open: false, ..socket(4775, "127.0.0.1:9222", "127.0.0.1:50004") };
        assert!(ours(9222, &[listener.clone(), closing], &procs(), false).is_err());

        // Over IPv6 alike, and a connection to another port is none of its business.
        let v6 = vec![socket(4775, "[::1]:9222", "[::1]:63800"), socket(42119, "[::1]:63800", "[::1]:9222"), socket(500, "127.0.0.1:50005", "127.0.0.1:3000")];
        assert_eq!(ours(9222, &v6, &procs(), false), Ok(vec![42119]));
    }

    /// Only chrome-devtools-mcp counts, under a relay no further up than it ever is: not
    /// another process the relay's children started, and a loop in the listing ends.
    #[test]
    fn only_chrome_devtools_mcp_under_a_relay_counts() {
        assert!(started_by_relay(42119, &procs(), false));
        let mut under = procs();
        under.push(line(700, 42084, "/bin/sh -c curl http://127.0.0.1:9222/json"));
        under.push(line(701, 31611, "node /Users/me/projects/atlas/scrape.js"));
        under.push(line(702, 31611, "node /Users/me/.npm/_npx/c0b2/node_modules/chrome-devtools-mcp/build/src/index.js --autoConnect"));
        assert!(!started_by_relay(700, &under, false), "another of the relay's descendants");
        assert!(!started_by_relay(701, &under, false));
        assert!(started_by_relay(702, &under, false), "node running chrome-devtools-mcp's package");
        assert!(!started_by_relay(500, &under, false), "one no relay started");
        let mut deep: Vec<PsLine> = vec![line(10, 1, "codealong browser mcp")];
        deep.extend((11..=20).map(|p| line(p, p - 1, "sh")));
        deep.extend([line(21, 11, "chrome-devtools-mcp"), line(22, 20, "chrome-devtools-mcp")]);
        assert!(started_by_relay(21, &deep, false));
        assert!(!started_by_relay(22, &deep, false), "too far down");
        assert!(!started_by_relay(7, &[line(7, 8, "chrome-devtools-mcp"), line(8, 7, "b")], false));
    }

    /// A prompt that went as Allow was to be pressed is nothing to answer, so nothing is said; one
    /// that can't be pressed is, and so is one whose button goes at every look.
    #[test]
    fn a_prompt_that_went_is_no_trouble() {
        let mut gone = Gone::default();
        for _ in 0..MOST_GONE * 2 {
            assert_eq!(gone.on_looked(&Ok(Looked::Gone)), None);
            assert_eq!(gone.on_looked(&Ok(Looked::NotShown)), None, "it isn't in a row with the next");
        }
        assert_eq!(gone.on_looked(&Ok(Looked::Allowed(vec![42119]))), None);
        assert_eq!(gone.on_looked(&Ok(Looked::Left("no connection to Chrome is open".into()))), None, "left for you is said in the log");

        let why = gone.on_looked(&Err(anyhow::anyhow!("Accessibility didn't press Allow (error -25204)"))).unwrap();
        assert!(why.contains("error -25204"), "{why}");

        for _ in 1..MOST_GONE {
            assert_eq!(gone.on_looked(&Ok(Looked::Gone)), None);
        }
        assert!(gone.on_looked(&Ok(Looked::Gone)).is_some(), "there again each time");
    }

    /// A watch lasts `WATCH` from the last ask, one thread looking; once over, the next ask
    /// starts another.
    #[test]
    fn a_watch_lasts_from_the_last_ask() {
        let t0 = Instant::now();
        let mut w = Watch::default();
        assert!(w.on_asked(t0));
        assert!(!w.on_asked(t0 + Duration::from_secs(10)), "one thread looks");
        assert!(w.on_look(t0 + WATCH + Duration::from_secs(5), true));
        assert!(!w.on_look(t0 + WATCH + Duration::from_secs(10), true));
        assert!(w.on_asked(t0 + WATCH + Duration::from_secs(11)), "the thread stopped");
        w.on_lost();
        assert!(w.on_asked(t0 + WATCH + Duration::from_secs(12)), "a thread that panicked is started again");
        // Turned off during a watch, the thread stops at its next look, and the next ask starts
        // another.
        assert!(!w.on_look(t0 + WATCH + Duration::from_secs(13), false));
        assert!(w.on_asked(t0 + WATCH + Duration::from_secs(14)));
    }
}
