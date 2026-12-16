//! A session's terminals of Codealong's own, for another device (codealong-peer's `terminal`):
//! listed, watched, read, typed into, opened, sized and closed there as the drawer under the
//! session's box does here, whose window does it itself through calls.rs. Watching one is reading
//! it; its frames go to the devices watching it through peers.rs (peers/terms.rs). Only you type
//! into one, open, size or close one: from your phone, or from another of your Macs' windows,
//! which peers.rs lets through only from a Mac that says `proto::MAC_TERMINALS`, whose command
//! never asks them (`terminal_is_yours`); never the command, here or there, where an agent may
//! have asked, and would be answering its own command's question as you. Another Mac's windows
//! show this one's terminals through remote_terminals.rs there.

use super::*;
use codealong_peer::terminal::{self as term, Tab};

use crate::terminals::{self, Glance};

/// What every device's watch is called among a terminal's watchers (`terminals::watch`): peers.rs
/// keeps it on while any device watches the terminal (peerterms.rs).
const DEVICES: &str = "devices";

/// `api::SESSION_TERMINALS`: the session's terminals, the one whose question it waits on you for
/// marked, and listed even when it's another session's run the session waits on.
pub(super) fn session_terminals(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let (waits, runs) = runs_of(engine, key)?;
    let mut tabs: Vec<Tab> = terminals::glances().remove(key).unwrap_or_default().into_iter().map(|g| tab(g, waits.as_deref())).collect();
    let others = terminals::list().into_iter().filter(|g| g.session != key && runs.contains(&g.id));
    // Another session's run is listed only where that session may be read.
    tabs.extend(others.filter(|g| owner_may(engine, c.from, g).is_ok()).map(|g| tab(g, waits.as_deref())));
    to_value(tabs)
}

/// `api::TERMINAL_WATCH`, as peers.rs asks it for every device at once: it keeps a terminal's
/// frames coming while any device watches it, and the ones each is sent are its own to keep.
pub(super) fn terminal_watch(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::TerminalWatch = c.read()?;
    let g = of_session(engine, c.from, key, &p.id)?;
    terminals::watch(&g.id, DEVICES, p.on)?;
    Ok(Value::Null)
}

/// `api::TERMINAL_INPUT`: keys and text in order, then a paste, into a terminal whose process
/// hasn't ended. False when the paste was held back because it would run commands as it's pasted
/// (the drawer asks first then too).
pub(super) fn terminal_input(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    yours(c.from)?;
    let p: params::TerminalInput = c.read()?;
    let g = of_session(engine, c.from, key, &p.id)?;
    if !g.running {
        return Err("That terminal's process has ended.".into());
    }
    let inputs = p.inputs.into_iter().map(input).collect::<Result<Vec<_>, _>>()?;
    if !inputs.is_empty() {
        terminals::input(&g.id, inputs)?;
    }
    let pasted = match p.paste.filter(|t| !t.is_empty()) {
        Some(text) => terminals::paste(&g.id, text, p.force)?,
        None => true,
    };
    to_value(pasted)
}

/// `api::TERMINAL_OPEN`: a shell under the session, in the folder it works in, at the device's
/// size when it says one, as the drawer's New terminal opens one.
pub(super) fn terminal_open(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    yours(c.from)?;
    let p: params::TerminalOpen = c.read()?;
    let (lane, s) = engine.find_session(key).ok_or("Codealong doesn't list that session.")?;
    let folder = std::path::PathBuf::from(crate::board::session_folder(&lane.path, &s.cwd));
    let opened = terminals::open(terminals::Open { session: key.to_string(), folder, size: p.size.map(|s| size(s, p.cell)), close_on_exit: true, ..Default::default() })?;
    to_value(tab(opened, None))
}

/// `api::TERMINAL_RESIZE`: a terminal at the device's size, which a window showing it here then
/// shows it at too, until it sizes it again.
pub(super) fn terminal_resize(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    yours(c.from)?;
    let p: params::TerminalResize = c.read()?;
    let g = of_session(engine, c.from, key, &p.id)?;
    terminals::size_for(&g.id, size(p.size, p.cell))?;
    Ok(Value::Null)
}

/// `api::TERMINAL_READ`: what's selected in a terminal, or everything it holds, as a window's Copy
/// and Add to the session's box read it. Read as its screen is.
pub(super) fn terminal_read(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    let p: params::TerminalRead = c.read()?;
    let g = of_session(engine, c.from, key, &p.id)?;
    if p.all {
        to_value(terminals::text(&g.id)?)
    } else {
        to_value(terminals::copy(&g.id)?)
    }
}

/// `api::TERMINAL_CLOSE`: a terminal beside the session, hung up on as the drawer's × does. Not the
/// one the session runs in, whose end is the session's: Done ends that.
pub(super) fn terminal_close(engine: &Handle, c: &Call) -> Result<Value, String> {
    let key = c.session()?;
    yours(c.from)?;
    let p: params::TerminalClose = c.read()?;
    let g = of_session(engine, c.from, key, &p.id)?;
    if g.hosts {
        return Err("The session runs in that terminal: mark it done to end it.".into());
    }
    terminals::close(&g.id)?;
    Ok(Value::Null)
}

/// The command may list a session's terminals but not watch, read, type into, open, size or close
/// them, here or on another Mac: an agent typing into one would be answering its own command's
/// question as you. Another Mac takes these from this one only because it never asks them for the
/// command (`proto::MAC_TERMINALS`).
pub(super) fn terminal_is_yours(_: &Value) -> Result<(), String> {
    Err("A session's terminals are typed into by its user, in Codealong or from their phone. `codealong terminal attach` shows one in your own terminal.".into())
}

/// The requests that act in a terminal as you (`yours`), which a Mac asks another for only from its
/// windows (actions.rs `elsewhere`).
pub(crate) const TYPED: [&str; 4] = [api::TERMINAL_INPUT, api::TERMINAL_OPEN, api::TERMINAL_RESIZE, api::TERMINAL_CLOSE];

/// Those and reading a terminal's text, which peers.rs takes from another Mac only when it says
/// `proto::MAC_TERMINALS`: one from before would pass them on from its command, which knew nothing
/// of them to turn down.
pub(crate) const FROM_A_MAC: [&str; 5] = [api::TERMINAL_INPUT, api::TERMINAL_OPEN, api::TERMINAL_RESIZE, api::TERMINAL_CLOSE, api::TERMINAL_READ];

/// Only you: here, from your phone, or from another of your Macs' windows (`TYPED`), never the
/// command.
fn yours(from: &From) -> Result<(), String> {
    match from {
        From::Here | From::Phone | From::Device => Ok(()),
        From::Command(_) => Err("A session's terminal is typed into by its user, in Codealong or from their phone.".into()),
    }
}

/// The id of the terminal whose question the session `key` waits on you for, if one is, and the
/// terminals the runs it waits on are in, asking or not.
fn runs_of(engine: &Handle, key: &str) -> Result<(Option<String>, Vec<String>), String> {
    let (_, s) = engine.find_session(key).ok_or("Codealong doesn't list that session.")?;
    let now = now_ms();
    Ok((crate::terminal::input_terminal(&s, now, terminals::asking).map(|(id, _, _)| id), crate::terminal::run_terminals(&s, now)))
}

/// The terminal `id`, when it's one of the session's, or one a run it waits on is in, which
/// stays the session's to answer after its question goes, and is read only where its own
/// session may be.
fn of_session(engine: &Handle, from: &From, key: &str, id: &str) -> Result<Glance, String> {
    let g = terminals::list().into_iter().find(|g| g.id == id).ok_or("That terminal has closed.")?;
    if g.session == key {
        return Ok(g);
    }
    if !runs_of(engine, key)?.1.iter().any(|r| r == id) {
        return Err("That terminal isn't one of the session's.".into());
    }
    owner_may(engine, from, &g)?;
    Ok(g)
}

/// Whether `from` may read the session a terminal is under, as reading that session's
/// conversation would be (a boundary group's, from another Mac).
fn owner_may(engine: &Handle, from: &From, g: &Glance) -> Result<(), String> {
    if g.session.is_empty() {
        return Ok(());
    }
    super::boundary_may(engine, from, api::TERMINAL_WATCH, &g.session)
}

/// A terminal as another device lists it.
fn tab(g: Glance, waits: Option<&str>) -> Tab {
    Tab {
        waits: waits == Some(g.id.as_str()),
        id: g.id,
        title: g.title,
        shell: g.shell,
        command: g.command,
        folder: crate::util::tilde(std::path::Path::new(&g.folder)),
        program: g.program,
        started_at: g.started_at,
        running: g.running,
        exit: g.exit,
        asks: g.asks,
        hosts: g.hosts,
        runner: g.runner,
        busy: g.busy,
    }
}

/// What a device typed, as the terminal reads what a window sends: the same JSON.
fn input(i: term::Input) -> Result<terminals::Input, String> {
    serde_json::to_value(i).and_then(serde_json::from_value).map_err(|e| format!("That isn't something a terminal takes: {e}"))
}

/// A device's size in cells, with its cells' pixels as a Mac's window says them (which its mouse's
/// places are in), else a window's here.
fn size(s: term::Size, cell: Option<term::Cell>) -> terminals::Size {
    let d = terminals::DEFAULT_SIZE;
    let cell = cell.filter(|c| c.width > 0 && c.height > 0).map_or((d.cell_width, d.cell_height), |c| (c.width, c.height));
    terminals::Size { cols: s.cols, rows: s.rows, cell_width: cell.0, cell_height: cell.1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a phone types reads as what the drawer sends: each kind the phone sends, as the
    /// terminal's own type has it.
    #[test]
    fn what_a_phone_types_reads_as_the_drawers_input() {
        use term::{Input as T, KeyAction, Mods, ScrollTo};
        let ctrl = Mods { ctrl: true, ..Default::default() };
        let key = |code: &str, text: Option<&str>, mods| T::Key { code: code.into(), text: text.map(String::from), unshifted: None, mods, action: KeyAction::Press };
        assert!(matches!(input(key("Enter", None, Mods::default())).unwrap(), terminals::Input::Key { ref code, text: None, .. } if code == "Enter"));
        assert!(matches!(input(key("KeyC", Some("c"), ctrl)).unwrap(), terminals::Input::Key { ref code, mods, .. } if code == "KeyC" && mods.ctrl && !mods.shift));
        assert!(matches!(input(T::Text { text: "y".into() }).unwrap(), terminals::Input::Text { ref text } if text == "y"));
        assert!(matches!(input(T::Wheel { rows: -3.0, x: 0.0, y: 0.0, mods: Mods::default() }).unwrap(), terminals::Input::Wheel { rows, .. } if rows == -3.0));
        assert!(matches!(input(T::Scroll { to: ScrollTo::PageUp }).unwrap(), terminals::Input::Scroll { .. }));
    }

    /// What another Mac's window sends goes through as its window wrote it: each kind its drawer
    /// sends, written out by the terminal's own type there and read back by it here, unchanged.
    #[test]
    fn what_another_macs_window_types_reads_as_this_ones() {
        let window: Vec<terminals::Input> = serde_json::from_value(json!([
            { "kind": "key", "code": "KeyQ", "text": "a", "unshifted": "a", "mods": { "ctrl": true }, "action": "repeat" },
            { "kind": "key", "code": "KeyQ", "unshifted": "a", "mods": {}, "action": "release" },
            { "kind": "text", "text": "é" },
            { "kind": "mouse", "action": "down", "button": "left", "x": 14.5, "y": 30.0, "mods": { "shift": true } },
            { "kind": "mouse", "action": "move", "x": 80.0, "y": 30.0, "mods": {} },
            { "kind": "wheel", "rows": 2.0, "x": 1.0, "y": 2.0, "mods": { "alt": true } },
            { "kind": "focus", "on": false },
            { "kind": "scroll", "to": "bottom" },
            { "kind": "select", "all": true },
        ]))
        .unwrap();
        let sent: Vec<term::Input> = serde_json::from_value(serde_json::to_value(&window).unwrap()).unwrap();
        let read = sent.into_iter().map(input).collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(read, window);
    }

    #[test]
    fn only_you_type_open_size_or_close() {
        assert!(yours(&From::Phone).is_ok());
        assert!(yours(&From::Here).is_ok());
        // Another Mac's window, once peers.rs has checked it says it never asks for its command.
        assert!(yours(&From::Device).is_ok());
        assert!(yours(&From::Command(Some("claude:claude:a".into()))).unwrap_err().contains("by its user"));
        assert!(yours(&From::Command(None)).is_err());
        assert!(terminal_is_yours(&Value::Null).is_err());
    }

    /// A Mac's window says the pixels of its cells, which its mouse's places are in; a phone
    /// doesn't, and the terminal keeps a window's here.
    #[test]
    fn a_size_takes_the_cells_a_mac_says() {
        let s = term::Size { cols: 120, rows: 30 };
        assert_eq!(size(s, Some(term::Cell { width: 9, height: 19 })), terminals::Size { cols: 120, rows: 30, cell_width: 9, cell_height: 19 });
        let d = terminals::DEFAULT_SIZE;
        assert_eq!(size(s, None), terminals::Size { cols: 120, rows: 30, cell_width: d.cell_width, cell_height: d.cell_height });
        assert_eq!(size(s, Some(term::Cell { width: 0, height: 19 })).cell_width, d.cell_width, "a cell with no width is none");
    }

    #[test]
    fn a_tab_says_where_it_is_and_whether_the_session_waits_on_it() {
        let folder = crate::util::home().join("northwind");
        let g: Glance = serde_json::from_value(json!({ "id": "t-1", "session": "claude:claude:a", "title": "", "shell": "zsh", "folder": folder, "startedAt": 1, "running": true, "asks": "Continue? [y/N]" })).unwrap();
        let t = tab(g.clone(), Some("t-1"));
        assert_eq!((t.folder.as_str(), t.waits, t.asks.as_deref()), ("~/northwind", true, Some("Continue? [y/N]")));
        assert!(!tab(g, Some("t-2")).waits);
    }
}
