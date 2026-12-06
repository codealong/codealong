//! Signing one of this machine's accounts in for you at another device (Settings › Accounts'
//! Devices line on another Mac, `api::ACCOUNT_SIGN_IN`). The harness's own sign-in runs here on a
//! pseudo-terminal of this module's, which no window, terminal list or agent sees, and what it
//! prints for a browser anywhere (the provider's page, with a code to enter there or a box for the
//! one the page gives) goes back to the device you're at. You sign in on the provider's own page
//! there; the sign-in is made and kept here by the harness itself and never leaves this machine,
//! so it's as if you'd signed in at it. A sign-in copied between machines would renew itself out
//! from under the other copy, which is why Codealong never moves one.
//!
//! Each harness says how its accounts are signed in this way (`Adapter::remote_sign_in`): the
//! command, and how to read the page (and a code) from what it prints. Where a run stands is worked
//! out from what it printed and how it ended (`stand`). One runs per account: asking again starts
//! afresh. One nobody finishes in `LASTS_MS` is stopped.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use codealong_peer::api::{SignInRun, SignInState};

use crate::config::AccountCfg;
use crate::os::pty;
use crate::util::now_ms;

/// How long a sign-in waits for you before it's stopped: as long as Codex's device code lasts.
pub const LASTS_MS: i64 = 15 * 60 * 1000;
/// How much of what a run printed is kept: its last part, where the page and its last words are.
const KEEP_BYTES: usize = 64 * 1024;
/// How many runs at once, so a device that asks again and again doesn't pile them up.
const MOST: usize = 4;

/// How a harness's accounts are signed in from another device (`Adapter::remote_sign_in`).
#[derive(Clone, Copy)]
pub struct Remote {
    /// The command that signs the account in, as typed into a shell, printing a page for a
    /// browser anywhere rather than opening one here.
    pub command: fn(&AccountCfg) -> String,
    /// Set in its environment.
    pub env: &'static [(&'static str, &'static str)],
    /// The page, and a code, in what it has printed (`plain`), once it has.
    pub read: fn(&str) -> Option<Link>,
}

/// What a sign-in printed for a browser elsewhere.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Link {
    pub url: String,
    /// A code to enter on the page.
    pub code: Option<String>,
    /// The page gives a code to hand back.
    pub paste: bool,
}

/// One sign-in, its process and what it printed.
struct Run {
    id: String,
    account: String,
    remote: Remote,
    started: i64,
    /// A code was handed back: how much it had printed by then (`plain`), and the line it asked
    /// for the code with, for telling its asking again.
    coded: Option<(usize, String)>,
    pid: u32,
    input: Option<pty::Master>,
    printed: Arc<Mutex<Vec<u8>>>,
    /// How it ended.
    ended: Arc<Mutex<Option<i32>>>,
    /// `done` was called for it.
    told: bool,
}

static RUNS: Mutex<Vec<Run>> = Mutex::new(Vec::new());

fn runs() -> std::sync::MutexGuard<'static, Vec<Run>> {
    RUNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Starts signing `account` in, stopping one already running for it, and answers once its page is
/// out or `wait` has passed (then `Starting`, for the asker to ask again).
pub fn start(account: &AccountCfg, wait: std::time::Duration, done: &dyn Fn()) -> Result<SignInRun, String> {
    let adapter = crate::harness::of(account).ok_or_else(|| format!("Codealong doesn't know {}'s harness.", account.name))?;
    let remote = adapter.remote_sign_in().ok_or_else(|| format!("{} can't be signed in from another device. Sign it in at this machine.", adapter.harness().word()))?;
    sweep(now_ms());
    stop_where(|r| r.account == account.name);
    if runs().len() >= MOST {
        return Err("Too many sign-ins are waiting on this machine. Finish or close one first.".into());
    }
    let run = spawn(account, remote)?;
    let id = run.id.clone();
    runs().push(run);
    let until = std::time::Instant::now() + wait;
    loop {
        let now = state(&id, done)?;
        if now.state != SignInState::Starting || std::time::Instant::now() >= until {
            return Ok(now);
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
    }
}

/// Runs the harness's sign-in on a terminal of its own, in a login shell as a terminal app's,
/// which finds your PATH, aliases and the account's command.
fn spawn(account: &AccountCfg, remote: Remote) -> Result<Run, String> {
    let shell = crate::os::tty::resolved_login_shell();
    let name = Path::new(&shell).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sh".into());
    let args = vec!["-i".to_string(), "-c".to_string(), (remote.command)(account)];
    let mut env: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !crate::util::is_session_env(k) && !remote.env.iter().any(|(set, _)| set == k)).collect();
    env.extend(remote.env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    env.push(("TERM".into(), "xterm-256color".into()));
    let size = pty::Size { cols: 200, rows: 50, cell_width: 8, cell_height: 16 };
    let home = crate::util::home();
    let opened = pty::Pty::open(&pty::Spawn { program: Path::new(&shell), arg0: &format!("-{name}"), args: &args, cwd: &home, env: &env }, size).map_err(|e| format!("Couldn't start {}'s sign-in: {e}", account.name))?;
    let pid = opened.pid();
    let pty::Pty { master, mut child, .. } = opened;
    let (printed, ended) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(None)));
    let reader = master.try_clone().map_err(|e| format!("Couldn't start {}'s sign-in: {e}", account.name))?;
    {
        let printed = printed.clone();
        std::thread::Builder::new().name("codealong-sign-in-read".into()).spawn(move || read(reader, &printed)).map_err(|e| e.to_string())?;
    }
    {
        let ended = ended.clone();
        // Reaped however the rest goes.
        std::thread::Builder::new()
            .name("codealong-sign-in-wait".into())
            .spawn(move || {
                let code = child.wait().map(|s| pty::exit_code(&s)).unwrap_or(-1);
                *ended.lock().unwrap_or_else(|e| e.into_inner()) = Some(code);
            })
            .map_err(|e| e.to_string())?;
    }
    Ok(Run { id: format!("{:x}", rand_id()), account: account.name.clone(), remote, started: now_ms(), coded: None, pid, input: Some(master), printed, ended, told: false })
}

fn rand_id() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_i64(now_ms());
    h.finish()
}

/// Reads what the run prints until its terminal closes, keeping the last `KEEP_BYTES`.
fn read(mut from: pty::Master, printed: &Mutex<Vec<u8>>) {
    let mut buf = [0u8; 4096];
    loop {
        match from.read(&mut buf) {
            Ok(0) => return,
            Ok(n) => {
                let mut kept = printed.lock().unwrap_or_else(|e| e.into_inner());
                kept.extend_from_slice(&buf[..n]);
                let over = kept.len().saturating_sub(KEEP_BYTES);
                kept.drain(..over);
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            // The process ended and its side of the terminal went (EIO), or it was stopped.
            Err(_) => return,
        }
    }
}

/// Where a sign-in stands, by its id. The first time one is seen done, `done` is called (the
/// engine reads its account's usage again, so your other devices see it signed in).
pub fn state(id: &str, done: &dyn Fn()) -> Result<SignInRun, String> {
    sweep(now_ms());
    let mut all = runs();
    let run = all.iter_mut().find(|r| r.id == id).ok_or_else(gone)?;
    let printed = plain(&run.printed.lock().unwrap_or_else(|e| e.into_inner()));
    let exit = *run.ended.lock().unwrap_or_else(|e| e.into_inner());
    let stood = stand(&printed, exit, run.coded.as_ref(), run.remote.read);
    if stood.state == SignInState::Done && !run.told {
        run.told = true;
        done();
    }
    Ok(SignInRun { id: run.id.clone(), account: run.account.clone(), ..stood })
}

fn gone() -> String {
    "That sign-in isn't running any more. Start it again.".into()
}

/// Hands a running sign-in the code its page gave you, and answers once its harness has taken it
/// (it ends) or asked for it again, or after `wait`.
pub fn code(id: &str, code: &str, wait: std::time::Duration, done: &dyn Fn()) -> Result<SignInRun, String> {
    let code = code.trim();
    if code.is_empty() || code.contains(['\n', '\r']) {
        return Err("Paste the code the page gave you, on one line.".into());
    }
    {
        let mut all = runs();
        let run = all.iter_mut().find(|r| r.id == id).ok_or_else(gone)?;
        let printed = plain(&run.printed.lock().unwrap_or_else(|e| e.into_inner()));
        let asked = printed.lines().map(str::trim).filter(|l| !l.is_empty()).last().unwrap_or_default().to_string();
        let input = run.input.as_mut().ok_or_else(gone)?;
        input.write_all(format!("{code}\r").as_bytes()).map_err(|e| format!("Couldn't hand it the code: {e}"))?;
        run.coded = Some((printed.len(), asked));
    }
    let until = std::time::Instant::now() + wait;
    loop {
        let now = state(id, done)?;
        if now.state != SignInState::SigningIn || std::time::Instant::now() >= until {
            return Ok(now);
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Stops a sign-in, done or not.
pub fn cancel(id: &str) {
    stop_where(|r| r.id == id);
}

fn stop_where(which: impl Fn(&Run) -> bool) {
    let mut all = runs();
    for pid in still_running(&all, &which) {
        pty::hang_up(pid, true);
    }
    all.retain(|r| !which(r));
}

/// The process groups of the runs `which` picks that haven't ended. One that has was reaped as
/// it ended (`spawn`'s waiter), and its pid may be another process's by now: it's only let go.
fn still_running(runs: &[Run], which: &impl Fn(&Run) -> bool) -> Vec<u32> {
    runs.iter().filter(|r| which(r) && r.ended.lock().unwrap_or_else(|e| e.into_inner()).is_none()).map(|r| r.pid).collect()
}

/// Stops the runs nobody finished in `LASTS_MS`.
fn sweep(now: i64) {
    stop_where(|r| now - r.started > LASTS_MS);
}

/// Where a run stands, from what it printed (`plain`), how it ended, and whether a code was handed
/// back (`Run::coded`). A harness that asks with the same line again after a code went in,
/// without ending, turned it down: the line before says why.
fn stand(printed: &str, exit: Option<i32>, coded: Option<&(usize, String)>, read: fn(&str) -> Option<Link>) -> SignInRun {
    let link = read(printed).unwrap_or_default();
    let last = printed.lines().map(str::trim).filter(|l| !l.is_empty()).last().map(str::to_string);
    let (state, said) = match exit {
        Some(0) => (SignInState::Done, None),
        Some(_) => (SignInState::Failed, Some(last.unwrap_or_else(|| "Its sign-in ended before it was done.".into()))),
        None if link.url.is_empty() => (SignInState::Starting, None),
        None => match coded {
            Some((at, asked)) => {
                // What it printed since: the code as it echoed it, then what it made of it.
                let since: Vec<&str> = printed.get(*at..).unwrap_or(printed).lines().map(str::trim).filter(|l| !l.is_empty()).collect();
                if !asked.is_empty() && since.iter().skip(1).any(|l| l == asked) {
                    let why = since.iter().skip(1).rev().find(|l| *l != asked).map(|l| l.to_string());
                    (SignInState::Waiting, why)
                } else {
                    (SignInState::SigningIn, None)
                }
            }
            None => (SignInState::Waiting, None),
        },
    };
    SignInRun { id: String::new(), account: String::new(), state, url: link.url, code: link.code, paste: link.paste, said }
}

/// What a terminal shows of `bytes`, as lines of text: escape sequences (colors, the cursor's
/// moves, links) left out, and a carriage return taken for a new line.
pub fn plain(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters, then a final byte.
                Some('[') => {
                    for c in chars.by_ref() {
                        if ('@'..='~').contains(&c) {
                            break;
                        }
                    }
                }
                // OSC (a title, a link): up to BEL or ST.
                Some(']') => {
                    while let Some(c) = chars.next() {
                        if c == '\u{7}' || (c == '\u{1b}' && chars.peek() == Some(&'\\')) {
                            if c == '\u{1b}' {
                                chars.next();
                            }
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\r' if chars.peek() == Some(&'\n') => {}
            '\r' => out.push('\n'),
            '\n' | '\t' => out.push(c),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The first word in `printed` that starts with `prefix`, as a URL: up to a space or a quote.
pub fn url_from(printed: &str, prefix: &str) -> Option<String> {
    let at = printed.find(prefix)?;
    Some(printed[at..].split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>')).next()?.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(printed: &str) -> Option<Link> {
        url_from(printed, "https://example.com/sign-in").map(|url| Link { url, code: None, paste: true })
    }

    #[test]
    fn what_a_terminal_shows_leaves_colors_moves_and_links_out() {
        let printed = "\u{1b}[1mOpening browser\u{1b}[0m\r\nvisit:\r\n\u{1b}]8;;https://x.test/a\u{7}https://x.test/a\u{1b}]8;;\u{1b}\\\r\nPaste code here > \u{1b}[?25h";
        assert_eq!(plain(printed.as_bytes()), "Opening browser\nvisit:\nhttps://x.test/a\nPaste code here > ");
        assert_eq!(plain(b"50%\r100%\n"), "50%\n100%\n", "a bare carriage return starts a line");
    }

    #[test]
    fn a_url_runs_to_the_first_space_or_quote() {
        assert_eq!(url_from("visit: https://example.com/sign-in?a=1&b=2 now", "https://example.com/").as_deref(), Some("https://example.com/sign-in?a=1&b=2"));
        assert_eq!(url_from("nothing here", "https://example.com/"), None);
    }

    #[test]
    fn a_run_stands_by_what_it_printed_and_how_it_ended() {
        let page = "If the browser didn't open, visit:\nhttps://example.com/sign-in?x=1\nPaste code here if prompted > ";
        let coded = (page.len(), "Paste code here if prompted >".to_string());
        assert_eq!(stand("Opening browser…", None, None, link).state, SignInState::Starting, "no page yet");
        let waiting = stand(page, None, None, link);
        assert_eq!((waiting.state, waiting.url.as_str(), waiting.paste), (SignInState::Waiting, "https://example.com/sign-in?x=1", true));
        assert_eq!(stand(&format!("{page}abc#def\nSigning in…"), None, Some(&coded), link).state, SignInState::SigningIn, "it took the code");
        assert_eq!(stand(&format!("{page}abc#def\nSigning in…\nLogin successful."), Some(0), Some(&coded), link).state, SignInState::Done);
        let failed = stand(&format!("{page}abc#def\nCouldn't log in: That code wasn't accepted."), Some(1), Some(&coded), link);
        assert_eq!((failed.state, failed.said.as_deref()), (SignInState::Failed, Some("Couldn't log in: That code wasn't accepted.")));
        let again = stand(&format!("{page}nope\nThat doesn't look like the full code.\nPaste code here if prompted > "), None, Some(&coded), link);
        assert_eq!((again.state, again.said.as_deref()), (SignInState::Waiting, Some("That doesn't look like the full code.")), "it asks for the code again");
        assert_eq!(stand("", Some(130), None, link).said.as_deref(), Some("Its sign-in ended before it was done."));
    }

    /// By hand, with Claude Code installed (CI has none): `cargo test -p codealong-engine --lib
    /// signs_in_with_claude_code -- --ignored --nocapture`. It starts `claude auth login` in a
    /// throwaway folder, reads its page, hands it a code that isn't one and stops it: nothing
    /// is signed in.
    #[test]
    #[ignore]
    fn signs_in_with_claude_code() {
        let dir = std::env::temp_dir().join(format!("ca-signin-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let account = AccountCfg { name: "throwaway".into(), harness: "claude".into(), home: dir.to_string_lossy().into_owned(), command: Some(format!("CLAUDE_CONFIG_DIR={} claude", dir.display())), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let started = start(&account, std::time::Duration::from_secs(30), &|| {}).unwrap();
        println!("{started:?}");
        assert_eq!(started.state, SignInState::Waiting, "{started:?}");
        assert!(started.url.starts_with("https://claude.") && started.paste, "{started:?}");
        let coded = code(&started.id, "not-a-code", std::time::Duration::from_secs(10), &|| {}).unwrap();
        println!("{coded:?}");
        assert_eq!(coded.state, SignInState::Waiting, "it asks for the code again: {coded:?}");
        assert!(coded.said.is_some(), "saying why: {coded:?}");
        cancel(&started.id);
        assert!(state(&started.id, &|| {}).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_a_run_that_hasnt_ended_is_signalled() {
        let remote = Remote { command: |_| String::new(), env: &[], read: |_| None };
        let run = |id: &str, pid: u32, ended: Option<i32>| Run { id: id.into(), account: "a".into(), remote, started: 0, coded: None, pid, input: None, printed: Arc::default(), ended: Arc::new(Mutex::new(ended)), told: false };
        let all = [run("waiting", 101, None), run("done", 102, Some(0)), run("failed", 103, Some(1))];
        assert_eq!(still_running(&all, &|_: &Run| true), [101], "one reaped already is let go: its pid may be another's");
        assert!(still_running(&all, &|r: &Run| r.id == "done").is_empty());
    }

    #[test]
    fn a_sign_in_it_doesnt_know_is_gone() {
        assert_eq!(state("no-such-sign-in", &|| {}).unwrap_err(), gone());
        assert_eq!(code("no-such-sign-in", "abc#def", std::time::Duration::ZERO, &|| {}).unwrap_err(), gone());
        assert!(code("no-such-sign-in", " ", std::time::Duration::ZERO, &|| {}).unwrap_err().contains("Paste the code"));
    }
}
