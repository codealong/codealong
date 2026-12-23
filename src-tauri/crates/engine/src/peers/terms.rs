//! The terminals of Codealong's own here that linked devices watch (`api::TERMINAL_WATCH`), each
//! connection's own: which, until when, and the frames waiting to go to it. A program that prints
//! makes a frame every 16 ms (codealong-terminals' `FRAME_EVERY`), and a phone may be reaching this
//! Mac through a relay, so a connection's frames of a terminal are merged into one
//! (`Frame::then`) and sent at most every `SEND_EVERY`, from the feed loop. A connection is sent
//! nothing of a terminal until a whole frame of it comes, which its watch asks the terminal for.
//!
//! The terminal itself is watched for every device at once (actions/terminals.rs): on while any
//! does, said again as each says it again, so it keeps making frames.

use super::*;
use codealong_peer::terminal::{self as term, Frame};

/// The most often a connection is sent a terminal's frames.
const SEND_EVERY: Duration = Duration::from_millis(100);

/// The terminals each connection watches, by the device's key.
#[derive(Default)]
pub(super) struct Watches {
    by: HashMap<String, Conn>,
}

/// One connection's terminals.
#[derive(Default)]
struct Conn {
    serial: u64,
    terminals: HashMap<String, Watch>,
    sent_at: Option<Instant>,
}

struct Watch {
    /// Its watch lapses then, unless it's said again.
    until: Instant,
    /// The sessions it's read as: the one it was asked for, and the one the terminal is under
    /// when that's another's, whose run it waits on. A device whose reads are checked is sent a
    /// frame only while it may read each (`send_terminals`).
    sessions: Vec<String>,
    /// A whole frame has come since it began watching: what changed means something to it.
    whole: bool,
    /// What's waiting to go to it, merged.
    waiting: Option<Frame>,
}

impl Watches {
    /// Connection `serial` of `device` watches terminal `id` from `now` (or stops, `on` false). Says
    /// whether any connection still watches it, which the terminal's own watch goes by.
    fn on_watch(&mut self, device: &str, serial: u64, id: &str, on: Option<Vec<String>>, now: Instant) -> bool {
        let conn = self.by.entry(device.to_string()).or_default();
        if conn.serial != serial {
            *conn = Conn { serial, ..Default::default() };
        }
        if let Some(sessions) = on {
            let w = conn.terminals.entry(id.to_string()).or_insert(Watch { until: now, sessions: Vec::new(), whole: false, waiting: None });
            (w.until, w.sessions) = (now + term::WATCH_FOR, sessions);
        } else {
            conn.terminals.remove(id);
        }
        self.watched(id, now)
    }

    /// A device no longer linked watches nothing.
    pub(super) fn forget(&mut self, device: &str) {
        self.by.remove(device);
    }

    /// Whether any connection watches terminal `id`.
    pub(super) fn watched(&self, id: &str, now: Instant) -> bool {
        self.by.values().any(|c| c.terminals.get(id).is_some_and(|w| w.until > now))
    }

    /// A frame of a terminal, for each connection watching it: merged into what waits to go to it,
    /// or dropped for one that hasn't had a whole frame yet, which it couldn't draw.
    fn on_frame(&mut self, f: &Frame, now: Instant) {
        for w in self.by.values_mut().filter_map(|c| c.terminals.get_mut(&f.id)).filter(|w| w.until > now) {
            if !(w.whole || f.full) {
                continue;
            }
            w.whole = true;
            w.waiting = Some(match w.waiting.take() {
                Some(before) => before.then(f.clone()),
                None => f.clone(),
            });
        }
    }

    /// The frames due to go now, by connection (the device's key and serial), each connection's
    /// at most every `SEND_EVERY`; and how long until the next are due, when some wait. Watches
    /// that lapsed are let go.
    #[allow(clippy::type_complexity)]
    fn due(&mut self, now: Instant) -> (Vec<(String, u64, Vec<(Frame, Vec<String>)>)>, Option<Duration>) {
        let (mut due, mut next) = (Vec::new(), None::<Duration>);
        self.by.retain(|_, c| {
            c.terminals.retain(|_, w| w.until > now);
            !c.terminals.is_empty()
        });
        for (device, c) in &mut self.by {
            if !c.terminals.values().any(|w| w.waiting.is_some()) {
                continue;
            }
            let wait = c.sent_at.map_or(Duration::ZERO, |t| SEND_EVERY.saturating_sub(now.duration_since(t)));
            if !wait.is_zero() {
                next = Some(next.map_or(wait, |n| n.min(wait)));
                continue;
            }
            c.sent_at = Some(now);
            due.push((device.clone(), c.serial, c.terminals.values_mut().filter_map(|w| w.waiting.take().map(|f| (f, w.sessions.clone()))).collect()));
        }
        (due, next)
    }
}

/// A frame as codealong-vt makes it for the windows, as another device reads it.
fn frame(f: &crate::terminals::Frame) -> Frame {
    Frame {
        id: f.id.clone(),
        seq: f.seq,
        cols: f.cols,
        rows: f.rows,
        full: f.full,
        lines: f.lines.iter().map(|l| term::Line { y: l.y, runs: l.runs.iter().map(|r| term::Run { x: r.x, look: r.look, cells: r.cells.clone() }).collect() }).collect(),
        looks: f.looks.iter().map(|l| term::Look { fg: l.fg, bg: l.bg, ul: l.ul, flags: l.flags }).collect(),
        cursor: f.cursor.map(|c| term::Caret { x: c.x, y: c.y, shape: c.shape.to_string(), blink: c.blink, color: c.color, password: c.password }),
        fg: f.fg,
        bg: f.bg,
        scroll: term::Scroll { total: f.scroll.total, offset: f.scroll.offset, len: f.scroll.len },
        mouse: f.mouse,
    }
}

impl Peers {
    /// A frame of one of Codealong's terminals here, for the devices watching it.
    pub fn terminal(&self, f: &crate::terminals::Frame) {
        let now = Instant::now();
        let mut st = self.0.lock();
        if !st.terminals.watched(&f.id, now) {
            return;
        }
        st.terminals.on_frame(&frame(f), now);
        drop(st);
        self.0.wake.notify_all();
    }
}

impl Inner {
    /// A device's `api::TERMINAL_WATCH`, on the connection `serial`: a device that reads frames
    /// (`peerproto::TERMINALS`) and may read the session. The terminal is watched for every device
    /// at once while any does (actions/terminals.rs), which checks it's the session's.
    pub(super) fn watch_terminal(&self, device: &str, serial: u64, params: Value) -> Result<(), String> {
        let p = codealong_peer::api::params::TerminalWatch::deserialize(&params).map_err(|e| format!("The request doesn't read: {e}"))?;
        let yours = {
            let mut st = self.lock();
            let Some(c) = st.conns.get(device).filter(|c| c.serial == serial && Self::is_linked(&st, device)) else {
                return Err(format!("{} isn't linked with this device.", self.my_name(&st)));
            };
            if !c.knows.iter().any(|k| k == peerproto::TERMINALS) {
                return Err("Update Codealong on this device to watch a terminal from it.".into());
            }
            let by_window = crate::actions::asked_by_window(codealong_peer::api::TERMINAL_WATCH, &params, &c.knows);
            if by_window {
                st.by_window.insert(device.to_string());
            }
            by_window || st.linked.iter().find(|l| l.key == device).is_some_and(Linked::watches)
        };
        self.may_read_session(yours, &p.key)?;
        // Read as the session it's under too, when that's another's (actions/terminals.rs).
        let owner = crate::terminals::list().into_iter().find(|g| g.id == p.id).map(|g| g.session).filter(|s| !s.is_empty() && *s != p.key);
        let sessions = std::iter::once(p.key.clone()).chain(owner).collect();
        // Noted before the terminal's asked for a whole frame, so that frame isn't missed.
        let any = self.lock().terminals.on_watch(device, serial, &p.id, p.on.then_some(sessions), Instant::now());
        let on = codealong_peer::api::params::TerminalWatch { on: any, ..p.clone() };
        let asked = (self.hooks.answer)(codealong_peer::api::TERMINAL_WATCH, serde_json::to_value(on).unwrap_or_default(), yours).map(|_| ());
        if asked.is_err() && p.on {
            self.lock().terminals.on_watch(device, serial, &p.id, None, Instant::now());
        }
        asked
    }

    /// Sends each connection the frames due to it, and says how long until the next are due: to
    /// a device still linked, and to one whose reads are checked (another Mac whose windows haven't
    /// said they ask, `State::by_window`) only while it may read the sessions a terminal is under, as
    /// the replies streamed to it are.
    pub(super) fn send_terminals<'a>(&'a self, mut st: MutexGuard<'a, State>, now: Instant) -> (MutexGuard<'a, State>, Option<Duration>) {
        let (due, next) = st.terminals.due(now);
        let linked: HashMap<String, bool> = st.linked.iter().map(|l| (l.key.clone(), l.watches() || st.by_window.contains(&l.key))).collect();
        let checked = if due.iter().any(|(device, ..)| linked.get(device) == Some(&false)) {
            drop(st);
            let checked = (self.config().ok(), (self.hooks.snapshot)());
            st = self.lock();
            Some(checked)
        } else {
            None
        };
        let may = |k: &str| checked.as_ref().is_some_and(|(cfg, (b, a))| cfg.as_deref().is_some_and(|c| crate::actions::boundary_may_read_in(c, b, a, &crate::actions::From::Device, k).is_ok()));
        for (device, serial, frames) in due {
            let Some(&trusted) = linked.get(&device) else {
                st.terminals.forget(&device);
                continue;
            };
            let Some(c) = st.conns.get(&device).filter(|c| c.serial == serial) else { continue };
            for (f, _) in frames.into_iter().filter(|(_, sessions)| trusted || sessions.iter().all(|k| may(k))) {
                let _ = c.tx.send(Msg::Terminal(f));
            }
        }
        (st, next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(full: bool, y: u16, text: &str) -> Frame {
        Frame { id: "t-1".into(), cols: 10, rows: 3, full, lines: vec![term::Line { y, runs: vec![term::Run { x: 0, look: 0, cells: text.chars().map(String::from).collect() }] }], looks: vec![term::Look::default()], ..Default::default() }
    }

    #[test]
    fn a_connection_gets_nothing_before_a_whole_frame_then_what_changed_merged() {
        let t0 = Instant::now();
        let mut w = Watches::default();
        assert!(w.on_watch("phone", 1, "t-1", on(), t0));
        // A frame of what changed, made before the whole one the watch asked for: it couldn't be drawn.
        w.on_frame(&frame(false, 0, "early"), t0);
        assert!(w.due(t0).0.is_empty());
        w.on_frame(&frame(true, 0, "$ ls"), t0);
        let (due, _) = w.due(t0);
        assert_eq!(due.len(), 1);
        assert!(due[0].2[0].0.full);
        // Two more within SEND_EVERY go as one, after it.
        let t1 = t0 + Duration::from_millis(20);
        w.on_frame(&frame(false, 1, "a"), t1);
        w.on_frame(&frame(false, 2, "b"), t1);
        let (due, next) = w.due(t1);
        assert!(due.is_empty());
        assert_eq!(next, Some(Duration::from_millis(80)));
        let (due, next) = w.due(t0 + SEND_EVERY);
        assert_eq!((due.len(), due[0].2.len(), next), (1, 1, None));
        assert_eq!(due[0].2[0].0.lines.iter().map(|l| l.y).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(due[0].2[0].1, ["claude:claude:s2"], "with the sessions it's read as");
    }

    #[test]
    fn a_watch_lapses_unless_said_again_and_a_new_connection_starts_over() {
        let t0 = Instant::now();
        let mut w = Watches::default();
        w.on_watch("phone", 1, "t-1", on(), t0);
        assert!(w.watched("t-1", t0 + Duration::from_secs(19)));
        assert!(!w.watched("t-1", t0 + term::WATCH_FOR));
        // Said again, it holds on.
        w.on_watch("phone", 1, "t-1", on(), t0 + Duration::from_secs(10));
        assert!(w.watched("t-1", t0 + term::WATCH_FOR));
        // Another device still watching keeps the terminal's watch on as one stops.
        w.on_watch("tablet", 4, "t-1", on(), t0);
        assert!(w.on_watch("phone", 1, "t-1", None, t0));
        assert!(!w.on_watch("tablet", 4, "t-1", None, t0));
        // The phone's next connection has to wait for a whole frame again.
        w.on_watch("phone", 1, "t-1", on(), t0);
        w.on_frame(&frame(true, 0, "x"), t0);
        w.on_watch("phone", 2, "t-1", on(), t0);
        w.on_frame(&frame(false, 1, "y"), t0);
        assert!(w.due(t0).0.is_empty());
        // Unlinked, it watches nothing.
        w.forget("phone");
        assert!(!w.watched("t-1", t0));
    }

    fn on() -> Option<Vec<String>> {
        Some(vec!["claude:claude:s2".into()])
    }

    /// What the windows are sent is what another device is: the same JSON, read as the peer
    /// crate's frame.
    #[test]
    fn a_frame_reads_on_another_device_as_the_windows_get_it() {
        use crate::terminals::screen;
        let f = screen::Frame {
            id: "t-1".into(),
            seq: 4,
            cols: 80,
            rows: 2,
            full: true,
            lines: vec![screen::Line { y: 1, runs: vec![screen::Run { x: 2, look: 1, cells: vec!["o".into(), "k".into()] }] }],
            looks: vec![screen::Look::default(), screen::Look { fg: Some(0xff0000), bg: None, ul: Some(1), flags: screen::BOLD }],
            cursor: Some(screen::Caret { x: 4, y: 1, shape: "bar", blink: true, color: None, password: true }),
            fg: 0xeeeeee,
            bg: 0x111111,
            scroll: screen::Scroll { total: 30, offset: 28, len: 2 },
            mouse: true,
        };
        let read: Frame = serde_json::from_value(serde_json::to_value(&f).unwrap()).unwrap();
        assert_eq!(read, super::frame(&f));
    }
}
