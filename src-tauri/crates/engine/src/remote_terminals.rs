//! Another Mac's terminals of Codealong's own, as this Mac's windows show them: the drawer under a
//! session on that Mac lists them, draws them and types into them as it does this Mac's own
//! (src/ui/terminal/), by the ids they have here, the other Mac's with its short id in front
//! (`peerfeed::remote_key`, `@a1b2c3d4e5:t-3`). calls.rs hands a window's terminal call for one
//! here, which asks that Mac (its actions/terminals.rs) through actions.rs, as a request about the
//! session the terminal is under there.
//!
//! What a window types, and opening, sizing, reading and closing one, go only from the windows,
//! and only to a Mac that says `proto::MAC_TERMINALS` (actions.rs `from_a_mac`), with remote
//! control on there. Watching one is reading it: that Mac sends this connection its frames
//! (`proto::Msg::Terminal`), which peers.rs hands here (`frame`) and the windows are sent as
//! their own terminals' are (`terminal-frame`). Each window says again every few seconds that it
//! watches (src/ui/terminal/controller.ts `WATCH_EVERY`), and the other Mac is asked again at most
//! every `ASK_AGAIN` while one does, so a watch that lapsed there (a dropped connection) comes back.
//! Its screen is kept here as its frames draw it, and a window that says it watches is given it,
//! as a terminal here gives a whole frame to each: so a second window starts from a whole one at
//! once, and one that missed a frame has it again. That Mac merges what changed between its sends
//! into one frame, so its frames' numbers skip; here they're numbered again one after another, as
//! a window takes a gap for a frame it missed.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use codealong_peer::api;
use codealong_peer::terminal::{self as term, Frame, Tab};

use crate::actions::{self, params};
use crate::engine::Handle;
use crate::peerfeed::{remote_key, split_remote};
use crate::peers::Peers;
use crate::terminals::{self, Glance};

/// How long a window's word that it watches holds, as a terminal here takes it.
const WATCH_FOR: Duration = Duration::from_secs(20);
/// The least time between asking the other Mac to keep sending a terminal, while windows here say
/// they watch it every few seconds: well within its own `terminal::WATCH_FOR`.
const ASK_AGAIN: Duration = Duration::from_secs(6);

/// The other Macs' terminals the windows here have been shown, by their ids here.
#[derive(Default)]
pub struct Shown {
    by: HashMap<String, Theirs>,
}

struct Theirs {
    /// The session it's under, as its Mac knows it.
    session: String,
    /// The windows watching it, each until when.
    windows: HashMap<String, Instant>,
    /// When its Mac was last asked to send it.
    asked: Option<Instant>,
    /// Its screen as its frames have drawn it, from a whole one.
    screen: Option<Frame>,
    /// The number the last frame the windows were sent had.
    seq: u64,
}

impl Theirs {
    fn under(session: &str) -> Theirs {
        Theirs { session: session.to_string(), windows: HashMap::new(), asked: None, screen: None, seq: 0 }
    }
}

/// What a window's word that it watches a terminal comes to: its Mac asked to send it (`on`) or
/// stop, about the session it's under there; and the screen kept here, for the window.
#[derive(Debug, PartialEq)]
pub struct Watching {
    pub ask: Option<Ask>,
    pub screen: Option<Frame>,
}

#[derive(Debug, PartialEq)]
pub struct Ask {
    pub session: String,
    pub on: bool,
}

impl Shown {
    /// A session's terminals as its Mac (`device`, by short id) listed them: each is known by the
    /// session it's under from then on, and one it no longer lists has closed. A terminal keeps
    /// its id as it moves to another session there (after `/clear`, or a move to another
    /// account: codealong-terminals' `adopt` and `follow`), so one listed under a new session is
    /// asked for under that one, keeping the windows that show it and its screen.
    pub fn on_listed(&mut self, device: &str, session: &str, tabs: &[Tab]) {
        let listed: Vec<String> = tabs.iter().map(|t| remote_key(device, &t.id)).collect();
        self.by.retain(|id, t| t.session != session || split_remote(id).is_some_and(|(d, _)| d != device) || listed.contains(id));
        for id in listed {
            self.by.entry(id).and_modify(|t| t.session = session.to_string()).or_insert_with(|| Theirs::under(session));
        }
    }

    /// Window `window` watches terminal `id` (or stops, `on` false) at `now`. Its Mac is asked to
    /// send it as the first window starts, again every `ASK_AGAIN` while one does, and at once for
    /// a window that starts with no whole screen here to give it (each ask there sends a whole one);
    /// and to stop as the last one does. A window that watches is given the screen kept here.
    pub fn on_watch(&mut self, id: &str, window: &str, on: bool, now: Instant) -> Result<Watching, String> {
        let t = self.by.get_mut(id).ok_or("That terminal has closed.")?;
        t.windows.retain(|_, until| *until > now);
        let was = !t.windows.is_empty();
        if !on {
            t.windows.remove(window);
            if was && t.windows.is_empty() {
                (t.asked, t.screen) = (None, None);
                return Ok(Watching { ask: Some(Ask { session: t.session.clone(), on: false }), screen: None });
            }
            return Ok(Watching { ask: None, screen: None });
        }
        let new = t.windows.insert(window.to_string(), now + WATCH_FOR).is_none();
        let screen = t.screen.clone().filter(|s| s.full);
        let due = t.asked.is_none_or(|at| now.duration_since(at) >= ASK_AGAIN) || (new && screen.is_none());
        if !due {
            return Ok(Watching { ask: None, screen });
        }
        t.asked = Some(now);
        Ok(Watching { ask: Some(Ask { session: t.session.clone(), on: true }), screen })
    }

    /// Asking its Mac failed: the next word from a window asks again.
    pub fn on_ask_failed(&mut self, id: &str) {
        if let Some(t) = self.by.get_mut(id) {
            t.asked = None;
        }
    }

    /// A frame of a terminal on `device`, as its Mac sent it: kept, and for the windows by its id
    /// here and numbered after the last they were sent, while one watches it. One that isn't whole
    /// is only kept on a whole one before it.
    pub fn on_frame(&mut self, device: &str, mut f: Frame, now: Instant) -> Option<Frame> {
        f.id = remote_key(device, &f.id);
        let t = self.by.get_mut(&f.id)?;
        if !t.windows.values().any(|until| *until > now) {
            return None;
        }
        t.seq += 1;
        f.seq = t.seq;
        t.screen = match t.screen.take() {
            Some(before) => Some(before.then(f.clone())),
            None => f.full.then(|| f.clone()),
        };
        Some(f)
    }

    /// The session terminal `id` is under, as its Mac knows it.
    fn session_of(&self, id: &str) -> Result<String, String> {
        self.by.get(id).map(|t| t.session.clone()).ok_or_else(|| "That terminal has closed.".into())
    }

    fn forget(&mut self, id: &str) {
        self.by.remove(id);
    }

    /// The screen kept of terminal `id`.
    #[cfg(test)]
    pub(crate) fn kept(&self, id: &str) -> Option<Frame> {
        self.by.get(id).and_then(|t| t.screen.clone())
    }
}

fn shown() -> MutexGuard<'static, Shown> {
    static SHOWN: OnceLock<Mutex<Shown>> = OnceLock::new();
    SHOWN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner())
}

/// What the windows here are shown of other Macs' terminals, for a test of the path from a linked
/// Mac (peers.rs).
#[cfg(test)]
pub(crate) fn with_shown<T>(f: impl FnOnce(&mut Shown) -> T) -> T {
    f(&mut shown())
}

/// Whether `id` names a terminal on another Mac.
pub fn is_theirs(id: &str) -> bool {
    split_remote(id).is_some()
}

/// The terminals of the session `key` (one on another Mac), as its Mac lists them, by their ids
/// here.
pub fn list(engine: &Handle, peers: &Peers, key: &str) -> Result<Vec<Glance>, String> {
    let (device, own) = split_remote(key).ok_or("That session is on this Mac.")?;
    let tabs: Vec<Tab> = actions::typed(actions::run(engine, peers, api::SESSION_TERMINALS, key, params::Session::default())?)?;
    shown().on_listed(device, own, &tabs);
    Ok(tabs.into_iter().map(|t| glance(device, own, t)).collect())
}

/// A new shell under the session `key` (one on another Mac), in the folder it works in there, at
/// the window's size.
pub fn open(engine: &Handle, peers: &Peers, key: &str, size: Option<terminals::Size>) -> Result<Glance, String> {
    let (device, own) = split_remote(key).ok_or("That session is on this Mac.")?;
    let (size, cell) = size.map(sized).unzip();
    let tab: Tab = actions::typed(actions::run(engine, peers, api::TERMINAL_OPEN, key, params::TerminalOpen { size, cell, ..Default::default() })?)?;
    let mut s = shown();
    s.by.entry(remote_key(device, &tab.id)).or_insert_with(|| Theirs::under(own));
    Ok(glance(device, own, tab))
}

/// Window `window` shows the terminal `id`, or no longer does.
pub fn watch(engine: &Handle, peers: &Peers, id: &str, window: &str, on: bool) -> Result<(), String> {
    let (device, own) = split_remote(id).ok_or("That terminal is on this Mac.")?;
    let w = shown().on_watch(id, window, on, Instant::now())?;
    if let Some(screen) = w.screen {
        crate::views::emit("terminal-frame", &screen);
    }
    let Some(ask) = w.ask else { return Ok(()) };
    let asked = actions::run(engine, peers, api::TERMINAL_WATCH, &remote_key(device, &ask.session), params::TerminalWatch { id: own.to_string(), on: ask.on, ..Default::default() });
    if asked.is_err() {
        shown().on_ask_failed(id);
    }
    asked.map(|_| ())
}

/// A frame of a terminal on `device` (by short id), from peers.rs, for the windows that show it.
pub fn frame(device: &str, f: Frame) {
    let shown_here = shown().on_frame(device, f, Instant::now());
    if let Some(f) = shown_here {
        crate::views::emit("terminal-frame", &f);
    }
}

/// What a window typed or did with the mouse in the terminal `id`, in order, as it wrote it.
pub fn input(engine: &Handle, peers: &Peers, id: &str, inputs: Vec<terminals::Input>) -> Result<(), String> {
    let inputs: Vec<term::Input> = serde_json::to_value(inputs).and_then(serde_json::from_value).map_err(|e| format!("That can't go to another Mac's terminal: {e}"))?;
    typed_into(engine, peers, id, params::TerminalInput { inputs, ..Default::default() }).map(|_| ())
}

/// A paste into the terminal `id`: false when it would run commands as it's pasted, and `force`
/// wasn't given.
pub fn paste(engine: &Handle, peers: &Peers, id: &str, text: String, force: bool) -> Result<bool, String> {
    typed_into(engine, peers, id, params::TerminalInput { paste: Some(text), force, ..Default::default() })
}

fn typed_into(engine: &Handle, peers: &Peers, id: &str, mut p: params::TerminalInput) -> Result<bool, String> {
    let (key, own) = theirs(id)?;
    p.id = own;
    actions::typed(actions::run(engine, peers, api::TERMINAL_INPUT, &key, p)?)
}

/// The terminal `id` at a window's size, in its cells' pixels, which its mouse's places are in.
pub fn resize(engine: &Handle, peers: &Peers, id: &str, size: terminals::Size) -> Result<(), String> {
    let (key, own) = theirs(id)?;
    let (size, cell) = sized(size);
    actions::run(engine, peers, api::TERMINAL_RESIZE, &key, params::TerminalResize { id: own, size, cell: Some(cell), ..Default::default() }).map(|_| ())
}

/// What's selected in the terminal `id`, or with `all` everything it holds.
pub fn read(engine: &Handle, peers: &Peers, id: &str, all: bool) -> Result<Option<String>, String> {
    let (key, own) = theirs(id)?;
    actions::typed(actions::run(engine, peers, api::TERMINAL_READ, &key, params::TerminalRead { id: own, all, ..Default::default() })?)
}

/// Closes the terminal `id`, hanging up on what runs in it there.
pub fn close(engine: &Handle, peers: &Peers, id: &str) -> Result<(), String> {
    let (key, own) = theirs(id)?;
    actions::run(engine, peers, api::TERMINAL_CLOSE, &key, params::TerminalClose { id: own, ..Default::default() })?;
    shown().forget(id);
    Ok(())
}

/// The session key here of the one terminal `id` is under, and the terminal's id on its Mac.
fn theirs(id: &str) -> Result<(String, String), String> {
    let (device, own) = split_remote(id).ok_or("That terminal is on this Mac.")?;
    let session = shown().session_of(id)?;
    Ok((remote_key(device, &session), own.to_string()))
}

/// A window's size as another Mac is told it: in cells, and its cells' pixels.
fn sized(s: terminals::Size) -> (term::Size, term::Cell) {
    (term::Size { cols: s.cols, rows: s.rows }, term::Cell { width: s.cell_width, height: s.cell_height })
}

/// A terminal on `device` under its session `session`, as the windows here list one.
fn glance(device: &str, session: &str, t: Tab) -> Glance {
    Glance {
        id: remote_key(device, &t.id),
        session: remote_key(device, session),
        title: t.title,
        shell: t.shell,
        command: t.command,
        folder: t.folder,
        started_at: t.started_at,
        running: t.running,
        exit: t.exit,
        program: t.program,
        bell_at: None,
        tty: String::new(),
        hosts: t.hosts,
        asks: t.asks,
        asks_since: None,
        runner: t.runner,
        busy: t.busy,
        run_at: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: &str) -> Tab {
        Tab { id: id.into(), shell: "zsh".into(), folder: "~/northwind".into(), running: true, ..Default::default() }
    }

    fn frame(id: &str, seq: u64, full: bool, line: (u16, &str)) -> Frame {
        let run = term::Run { x: 0, look: 0, cells: line.1.chars().map(String::from).collect() };
        Frame { id: id.into(), seq, cols: 20, rows: 3, full, lines: vec![term::Line { y: line.0, runs: vec![run] }], looks: vec![Default::default()], ..Default::default() }
    }

    fn listed(device: &str, session: &str, ids: &[&str]) -> Shown {
        let mut s = Shown::default();
        s.on_listed(device, session, &ids.iter().map(|i| tab(i)).collect::<Vec<_>>());
        s
    }

    #[test]
    fn a_listed_terminal_is_known_by_its_session_until_its_mac_stops_listing_it() {
        let mut s = listed("mini", "claude:claude:a", &["t-1", "t-2"]);
        s.on_listed("studio", "claude:claude:a", &[tab("t-1")]);
        assert_eq!(s.session_of("@mini:t-2").unwrap(), "claude:claude:a");
        // Listed again without t-2: it closed there. Another Mac's, and another session's, stay.
        s.on_listed("mini", "claude:claude:b", &[tab("t-9")]);
        s.on_listed("mini", "claude:claude:a", &[tab("t-1")]);
        assert!(s.session_of("@mini:t-2").is_err());
        assert!(s.session_of("@mini:t-1").is_ok() && s.session_of("@mini:t-9").is_ok() && s.session_of("@studio:t-1").is_ok());
        assert!(s.on_watch("@mini:t-2", "main", true, Instant::now()).unwrap_err().contains("closed"));
    }

    #[test]
    fn a_terminal_listed_under_another_session_is_asked_for_under_that_one() {
        let mut s = listed("mini", "claude:claude:a", &["t-1"]);
        let now = Instant::now();
        s.on_watch("@mini:t-1", "main", true, now).unwrap();
        // `/clear` there: the same terminal, now under b, and a no longer polled from here.
        s.on_listed("mini", "claude:claude:b", &[tab("t-1")]);
        assert_eq!(s.session_of("@mini:t-1").unwrap(), "claude:claude:b");
        let stop = s.on_watch("@mini:t-1", "main", false, now).unwrap();
        assert_eq!(stop.ask, Some(Ask { session: "claude:claude:b".into(), on: false }), "the window that showed it still does, under b");
    }

    #[test]
    fn its_mac_is_asked_as_windows_start_say_again_and_stop() {
        let mut s = listed("mini", "claude:claude:a", &["t-1"]);
        let t0 = Instant::now();
        let on = Some(Ask { session: "claude:claude:a".into(), on: true });
        assert_eq!(s.on_watch("@mini:t-1", "main", true, t0).unwrap().ask, on, "the first window asks");
        // Said again within `ASK_AGAIN`, by it or another window, nothing's asked: each is given the
        // screen kept, so one that starts, or missed a frame, draws it whole.
        s.on_frame("mini", frame("t-1", 1, true, (0, "$ ls")), t0);
        let notch = s.on_watch("@mini:t-1", "notch", true, t0 + Duration::from_secs(1)).unwrap();
        assert_eq!(notch.ask, None);
        assert_eq!(notch.screen.map(|f| (f.id, f.full)), Some(("@mini:t-1".to_string(), true)));
        let again = s.on_watch("@mini:t-1", "main", true, t0 + Duration::from_secs(2)).unwrap();
        assert!(again.ask.is_none() && again.screen.is_some());
        // Past it, the next word asks again, so a watch that lapsed there comes back.
        assert_eq!(s.on_watch("@mini:t-1", "main", true, t0 + ASK_AGAIN + Duration::from_secs(1)).unwrap().ask, on);
        // One window stopping leaves it watched; the last asks its Mac to stop.
        assert_eq!(s.on_watch("@mini:t-1", "notch", false, t0 + Duration::from_secs(8)).unwrap().ask, None);
        assert_eq!(s.on_watch("@mini:t-1", "main", false, t0 + Duration::from_secs(9)).unwrap().ask, Some(Ask { session: "claude:claude:a".into(), on: false }));
        // A failed ask is asked again at the next word.
        assert!(s.on_watch("@mini:t-1", "main", true, t0 + Duration::from_secs(10)).unwrap().ask.is_some());
        s.on_ask_failed("@mini:t-1");
        assert!(s.on_watch("@mini:t-1", "main", true, t0 + Duration::from_secs(11)).unwrap().ask.is_some());
    }

    #[test]
    fn a_window_that_starts_with_no_whole_screen_here_asks_for_one() {
        let mut s = listed("mini", "claude:claude:a", &["t-1"]);
        let t0 = Instant::now();
        assert!(s.on_watch("@mini:t-1", "main", true, t0).unwrap().ask.is_some());
        // Nothing whole came yet: the next window asks at once rather than wait.
        let notch = s.on_watch("@mini:t-1", "notch", true, t0 + Duration::from_secs(1)).unwrap();
        assert!(notch.ask.is_some() && notch.screen.is_none());
    }

    #[test]
    fn frames_go_to_the_windows_by_the_id_here_and_draw_the_screen_kept() {
        let mut s = listed("mini", "claude:claude:a", &["t-1"]);
        let t0 = Instant::now();
        // Nobody watches: nothing's shown or kept.
        assert!(s.on_frame("mini", frame("t-1", 1, true, (0, "before")), t0).is_none());
        s.on_watch("@mini:t-1", "main", true, t0).unwrap();
        // What changed before a whole one goes to the window (which waits for a whole one itself)
        // but isn't kept: nothing could be drawn from it.
        assert_eq!(s.on_frame("mini", frame("t-1", 2, false, (1, "early")), t0).map(|f| f.id), Some("@mini:t-1".into()));
        assert!(s.by["@mini:t-1"].screen.is_none());
        // The Mini merged what changed between its sends, so its numbers skip; the windows' don't,
        // or each would take the gap for a frame it missed.
        let whole = s.on_frame("mini", frame("t-1", 3, true, (0, "Continue? [y/N]")), t0).unwrap();
        let next = s.on_frame("mini", frame("t-1", 9, false, (1, "y")), t0).unwrap();
        assert_eq!((whole.seq, next.seq), (2, 3));
        let kept = s.by["@mini:t-1"].screen.clone().unwrap();
        assert_eq!(kept.seq, 3, "the screen kept goes on from the last the windows were sent");
        let mut screen = term::Screen::default();
        screen.apply(kept.clone());
        assert!(kept.full);
        assert_eq!(screen.text(), ["Continue? [y/N]", "y", ""]);
        // Another Mac's terminal of the same id isn't this one; nor is one never listed.
        assert!(s.on_frame("studio", frame("t-1", 5, true, (0, "x")), t0).is_none());
        // Once the windows' words lapse, its frames stop going to them.
        assert!(s.on_frame("mini", frame("t-1", 6, false, (2, "z")), t0 + WATCH_FOR + Duration::from_secs(1)).is_none());
    }
}
