//! The quick panel: one input, and what you can do next below it. With nothing typed it lists
//! the sessions that need you; typing finds sessions; its last row starts a new one with what
//! you typed as the prompt. A shortcut that works in every app (`[shortcuts] quick_panel` in
//! config.toml) opens it, and so do ⌘N and New session in the board's windows, at what's
//! selected there; `[shortcuts] chat` opens it set to start a chat in no project, and `[shortcuts]
//! listen` set to listen to a meeting from then on (meetings.rs `now`). Answering what
//! waits on you, one after another, is the waiting window's (waiting.rs), which another shortcut
//! (`[shortcuts] waiting`) brings up, unless the bar is docked in the notch: then the notch does
//! that (`work_through`). Every shortcut that works in any app is kept here (`Keys`), whatever it
//! opens.
//!
//! Like the floating bar it's a non-activating panel: macOS shows only those on another app's
//! full-screen Space, and opening one leaves the app you're in active, with Codealong's windows
//! where they were. Unlike the bar it takes the keyboard. It hides when it loses the keyboard,
//! as Spotlight does, unless it holds a prompt you've written and not sent: then it folds to a
//! chip where its top was, which stays up over every app while you copy from them, until a click
//! on it or the shortcut opens it again as it was, or you send it, press Escape or put it away
//! (`put_aside`, Quick.tsx `__quickFold`).
//!
//! A file dragged from another app has to start with a click in that app, which takes the
//! keyboard: so while the mouse button is down after the panel loses it, the panel stays as it
//! is, and a file let go on it brings the keyboard back with the file attached; folded, one let go
//! on the chip opens it again (`lost_keys`, `dragged`, Quick.tsx `useFileDrop`).
//!
//! The box's + picks files in the system's own dialog, which takes the keyboard: while that's up over
//! the panel, the panel stays as it is under it, and has the keyboard back once it's closed
//! (`picking`).
//!
//! Opening is one script. Codealong runs `window.__quickOpen` in the page with what it opens for
//! and the board; the page lays itself out and returns its height before the script ends
//! (Quick.tsx); only then does the panel show, at that height, so it never flashes what it
//! showed last time. It all happens in the script because WebKit runs a hidden page at
//! background priority except while a script from the app runs in it: when the page read the
//! board itself and drew after the script, a busy Mac held an open back for seconds (2.5 to 25 s
//! at a load of 300, in a WKWebView set up like this one).

use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, DragDropEvent, Emitter, Manager, Window, WindowEvent};
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut};

use crate::geometry::{screen_holding, Rect, Screen};
use crate::start::Place;
use crate::{panel, perf};

pub const LABEL: &str = "quick";
/// The room the page leaves round its card for the card's shadow (useQuickSize.ts `MARGIN`),
/// which is drawn to fit it (`--shadow-quick`).
const MARGIN: f64 = 20.0;
/// The card's corners, and the chip's (`--radius-lg`).
const RADIUS: f64 = 12.0;
/// The window's width: the page's card and the room for its shadow on each side.
const WIDTH: f64 = 720.0 + 2.0 * MARGIN;
/// Its height before the page has said its own: the card at its tallest (useQuickSize.ts
/// `HEIGHT`) and the room for its shadow. The page says its height as it opens and again each
/// time what's in the card makes it another (`ready`).
const START_HEIGHT: f64 = 640.0 + 2.0 * MARGIN;
/// Where its top edge sits: this far down the usable part of the screen, as Spotlight's does.
const TOP: f64 = 0.18;
/// How long an open waits for the page before showing anyway.
const READY_WAIT: Duration = Duration::from_millis(600);
/// The panel takes the keyboard as it shows and says truthfully whether it has it. It's above
/// other apps' windows and the bar, floating or docked in the notch, on whichever Space is in
/// front, full-screen ones too, coming and going. Unlike the others it allows no tooltips while
/// Codealong is in the background: it never has.
const PANEL: panel::Config = panel::Config { keys: panel::Keys::Always, level: panel::Level::Quick, spaces: panel::Spaces::Transient, unconstrained: false, tooltips: false, steps: panel::Steps::One };
/// How often the panel looks at the mouse button while it waits to see whether a file is on its
/// way to it (`lost_keys`).
const LOOK_EVERY: Duration = Duration::from_millis(30);
/// How long it waits once the button is up before it's put aside with no drag over it: a file
/// let go the instant it reached the panel has its drag events still on their way, sent by the
/// app the drag started in once that app sees the button come up, and queued behind the looks.
const SETTLE: Duration = Duration::from_millis(100);
/// How long it waits for a file dragged over it to land once the button is up: the drop comes
/// from the app the drag started in, after that app sees the button come up.
const DROP_WAIT: Duration = Duration::from_millis(500);

#[derive(Default)]
struct Quick {
    /// Where the panel's left and top edges are while it's up, in AppKit points (y grows up).
    anchor: Mutex<Option<(f64, f64)>>,
    /// Counts opens, so a late answer from the page only shows the panel for the latest one.
    opens: Mutex<u64>,
    /// The open the page hasn't answered yet.
    waiting: Mutex<Option<u64>>,
    /// Folded to the chip that holds what you wrote (`put_aside`), with the height it had open.
    folded: Mutex<Option<f64>>,
    /// Whether the page has drawn the card since the panel last folded, which it says by answering
    /// an open with its height (`drew_card`): glass goes under the card only then (`fit_glass`).
    card_drawn: Mutex<bool>,
    lost: Mutex<Lost>,
    /// The dialog the box's + opened is up over the panel (`picking`).
    picking: Mutex<bool>,
    shortcut: Mutex<ShortcutState>,
    chat_shortcut: Mutex<ShortcutState>,
    waiting_shortcut: Mutex<ShortcutState>,
    improve_shortcut: Mutex<ShortcutState>,
    main_shortcut: Mutex<ShortcutState>,
    talk_shortcut: Mutex<ShortcutState>,
    talk_orchestrator_shortcut: Mutex<ShortcutState>,
    listen_shortcut: Mutex<ShortcutState>,
}

/// Codealong's shortcuts that work in every app: the quick panel's, the one that opens it set to a
/// chat in no project, the one that goes through what waits on you, Improve Codealong's
/// (improve.rs), the one that brings the board's window forward (front.rs `toggle_board`), the
/// two held while you talk, to the session you're looking at and to your orchestrator
/// (dictation.rs), and the one that opens the quick panel set to listen to a meeting; voice's
/// three are off until voice is turned on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(rename = "ShortcutKeys"))]
#[serde(rename_all = "lowercase")]
pub enum Keys {
    Quick,
    Chat,
    Waiting,
    Improve,
    Main,
    Talk,
    TalkOrchestrator,
    Listen,
}

impl Keys {
    pub const ALL: [Keys; 8] = [Keys::Quick, Keys::Chat, Keys::Waiting, Keys::Improve, Keys::Main, Keys::Talk, Keys::TalkOrchestrator, Keys::Listen];

    /// Its shortcut as `[shortcuts]` in config.toml has it.
    pub fn in_config(self, cfg: &crate::config::ShortcutsCfg) -> &str {
        match self {
            Keys::Quick => &cfg.quick_panel,
            Keys::Chat => &cfg.chat,
            Keys::Waiting => &cfg.waiting,
            Keys::Improve => &cfg.improve,
            Keys::Main => &cfg.main_window,
            Keys::Talk => &cfg.talk,
            Keys::TalkOrchestrator => &cfg.talk_orchestrator,
            Keys::Listen => &cfg.listen,
        }
    }

    /// Its shortcut as the board has it, which follows config.toml as it's edited.
    pub fn on_board(self, board: &crate::model::Board) -> &str {
        match self {
            Keys::Quick => &board.quick_shortcut,
            Keys::Chat => &board.chat_shortcut,
            Keys::Waiting => &board.waiting_shortcut,
            Keys::Improve => &board.improve_shortcut,
            Keys::Main => &board.main_window_shortcut,
            Keys::Talk => &board.talk_shortcut,
            Keys::TalkOrchestrator => &board.talk_orchestrator_shortcut,
            Keys::Listen => &board.listen_shortcut,
        }
    }
}

impl Quick {
    fn slot(&self, which: Keys) -> &Mutex<ShortcutState> {
        match which {
            Keys::Quick => &self.shortcut,
            Keys::Chat => &self.chat_shortcut,
            Keys::Waiting => &self.waiting_shortcut,
            Keys::Improve => &self.improve_shortcut,
            Keys::Main => &self.main_shortcut,
            Keys::Talk => &self.talk_shortcut,
            Keys::TalkOrchestrator => &self.talk_orchestrator_shortcut,
            Keys::Listen => &self.listen_shortcut,
        }
    }
}

/// The panel lost the keyboard with the mouse button down, and waits to see whether what's held
/// is a file on its way to it before it folds or hides (`lost_keys`).
#[derive(Default)]
struct Lost {
    /// Counts the waits, so a look from one that's over does nothing.
    n: u64,
    waiting: bool,
    /// A drag is over the panel: Tauri said it came in and hasn't said it left or landed.
    over: bool,
    /// When a look first saw the button up.
    released: Option<Instant>,
}

#[derive(Default)]
struct ShortcutState {
    /// As config.toml has it; None until it's first read.
    wanted: Option<String>,
    registered: Option<Shortcut>,
    error: Option<String>,
    /// Off while Settings records a new one, so pressing the current one records it.
    paused: bool,
}

/// A shortcut as Settings shows it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ShortcutStatus {
    pub which: Keys,
    /// As config.toml has it; empty when it's off.
    pub shortcut: String,
    /// Why it isn't working, when it isn't.
    pub error: Option<String>,
}

/// Makes the panel's window, hidden. It's made at launch so that opening never waits for a page
/// to load.
pub fn setup(app: &AppHandle) -> Result<()> {
    app.manage(Quick::default());
    let page = panel::Page { title: "Codealong", script: "window.__CODEALONG_QUICK__ = true;", size: (WIDTH, START_HEIGHT), focusable: true, first_mouse: true };
    let window = panel::builder(app, LABEL, page).build()?;
    // The panel is never destroyed, so the class it had isn't kept.
    let _ = panel::make(&window, PANEL);
    fit_glass(app);
    Ok(())
}

/// With glass on (glass.rs), the panel has it under its card, which its page lets through a
/// little round the box (Quick.css). It fills the window but for the shadow's room, as tall as
/// the page says the card is, so what the page draws stays within the card. None while it's folded, as the page draws the chip in
/// the card's window before the window shrinks round it, and the card's glass would show round
/// the chip meanwhile; and none once it opens again until the page has drawn the card, which an
/// open whose page doesn't answer in time shows the panel without. Called from any thread (glass.rs
/// `follow` is the server's), it decides on the main thread, where folding, opening and the page's
/// answers change what it reads, so a decision is never made from what they've changed since.
pub fn fit_glass(app: &AppHandle) {
    let handle = app.clone();
    on_main(app, move || {
        let (Some(state), Some(window)) = (handle.try_state::<Quick>(), handle.get_webview_window(LABEL)) else { return };
        let drawn = state.card_drawn.lock().is_ok_and(|d| *d);
        let on = crate::glass::shown() && drawn && !is_folded(&state);
        panel::set_glass_under(&window, on.then_some((MARGIN, RADIUS)));
    });
}

/// The page answered the newest open with its height: the card is drawn, not the chip, so the
/// glass can go under it. An answer that comes while it's folded again is too late to say so.
fn drew_card(app: &AppHandle) {
    let Some(state) = app.try_state::<Quick>() else { return };
    if !is_folded(&state) {
        if let Ok(mut drawn) = state.card_drawn.lock() {
            *drawn = true;
        }
    }
    fit_glass(app);
}

/// Opens the panel, or brings it back up, for `context`: what a board window asks it to start
/// in (`laneId`, `project`, `todo`, `prompt`, `opener`), or nothing for the shortcut. On the main
/// thread.
pub fn open(app: &AppHandle, context: Value) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    // Opened while it waited to see whether a file was coming (`lost_keys`): it isn't put aside.
    stop_waiting(&state);
    let id = {
        let Ok(mut opens) = state.opens.lock() else { return };
        *opens += 1;
        *opens
    };
    let t = Instant::now();
    // Folded, it opens again as you left it, unless the open brings a prompt of its own (a todo's,
    // one Codealong writes for you), which then takes the box, what you'd written going to ↑ as
    // any draft does. It takes its size back first: the chip stays where it is in the wider
    // window, and the card the open draws has its width.
    let context = match unfold(&state) {
        Some(height) => {
            if let Some(frame) = frame_for(&state, height) {
                panel::set_frame(&window, frame);
            }
            if brings_a_prompt(&context) {
                context
            } else {
                serde_json::json!({ "keep": true })
            }
        }
        None => context,
    };
    // It opens where you are: on the screen with the pointer, centered, near the top.
    if !panel::is_visible(&window) {
        if let Some(s) = pointer_screen() {
            let anchor = anchor_on(s.visible);
            if let Ok(mut a) = state.anchor.lock() {
                *a = Some(anchor);
            }
        }
    }
    if let Ok(mut w) = state.waiting.lock() {
        *w = Some(id);
    }
    let board = app.try_state::<crate::view::Mirror>().and_then(|m| m.read(|b| serde_json::to_string(b).ok())).unwrap_or_else(|| "null".into());
    if perf::enabled() {
        perf::log(&format!("quick: open {id}, the board's {} KB written in {} ms", board.len() / 1024, t.elapsed().as_millis()));
    }
    let handle = app.clone();
    let asked = window.eval_with_callback(open_script(&with_room(context, room(&state)), &board), move |answer| {
        let height = answer.trim().parse::<f64>().ok().filter(|h| h.is_finite() && *h > 0.0);
        let app = handle.clone();
        on_main(&handle, move || answered(&app, id, height, t));
    });
    if let Err(e) = asked {
        eprintln!("Couldn't open the quick panel's page: {e}");
    }
    // A page that doesn't answer (still loading, say) doesn't keep the panel from showing.
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(READY_WAIT);
        let app = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            let waiting = app.try_state::<Quick>().and_then(|s| s.waiting.lock().ok().map(|w| *w));
            if waiting == Some(Some(id)) {
                if perf::enabled() {
                    perf::log(&format!("quick: open {id} had no answer after {} ms; shown as it was", t.elapsed().as_millis()));
                }
                ready(&app, None);
            }
        });
    });
}

/// The script that opens the page: `__quickOpen` with what for and the board, which returns the
/// page's height once it's laid out. A page that isn't up yet keeps both for when it is, and
/// sends its height then (`quick_ready`).
fn open_script(context: &Value, board: &str) -> String {
    format!(
        "(function (context, board) {{ \
           if (!window.__quickOpen) {{ window.__quickPending = [context, board]; return null; }} \
           try {{ var h = window.__quickOpen(context, board); return typeof h === 'number' && isFinite(h) ? h : null; }} catch (e) {{ return null; }} \
         }})({context}, {board})"
    )
}

/// The page answered the script that opened it: with its height, or with nothing when it wasn't
/// up yet or failed, and then it sends its height itself or the wait runs out. On the main thread.
fn answered(app: &AppHandle, id: u64, height: Option<f64>, since: Instant) {
    let Some(state) = app.try_state::<Quick>() else { return };
    if perf::enabled() {
        let tall = height.map_or_else(|| "no height".to_string(), |h| format!("{h} px"));
        perf::log(&format!("quick: open {id} answered in {} ms ({tall})", since.elapsed().as_millis()));
    }
    let latest = state.waiting.lock().ok().and_then(|w| *w) == Some(id);
    // A later open has the page now, or the panel was closed meanwhile.
    if latest && height.is_some() {
        ready(app, height);
    } else if let Some(h) = height.filter(|_| state.opens.lock().is_ok_and(|o| *o == id)) {
        // The newest open's answer, after its wait ran out and the panel showed without it: the
        // panel takes its height, as it would have, and the glass then goes under the card at it.
        fit(app, h);
        drew_card(app);
    }
}

/// Runs `f` on the main thread: right away when this is it.
fn on_main(app: &AppHandle, f: impl FnOnce() + Send + 'static) {
    if panel::on_main_thread() {
        f();
    } else {
        let _ = app.run_on_main_thread(f);
    }
}

/// The screen the pointer is on, else the first. On the main thread.
fn pointer_screen() -> Option<Screen> {
    let p = panel::pointer();
    let screens = panel::screens();
    p.and_then(|p| screen_holding(p, &screens)).or(screens.first().copied())
}

/// Where a panel opened on this screen sits: centered, its top edge `TOP` of the way down.
fn anchor_on(visible: Rect) -> (f64, f64) {
    let x = visible.x + ((visible.w - WIDTH) / 2.0).max(0.0);
    let top = visible.y + visible.h - (visible.h * TOP).round();
    (x.round(), top)
}

/// The page is laid out for the latest open and measured itself: show the panel at that height
/// and give it the keyboard. On the main thread.
pub fn ready(app: &AppHandle, height: Option<f64>) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    // The page laid out the open (or, at launch, came up and said so): the card is drawn. A wait
    // that ran out says nothing of what the page shows, the chip still, maybe.
    if height.is_some() {
        drew_card(app);
    }
    if let Ok(mut w) = state.waiting.lock() {
        if w.is_none() {
            // Not opening: the card is another height now, or the page answered after its wait ran
            // out and the panel showed anyway.
            drop(w);
            if let Some(h) = height {
                fit(app, h);
            }
            return;
        }
        *w = None;
    }
    let height = height.or_else(|| panel::frame(&window).map(|f| f.h)).unwrap_or(START_HEIGHT);
    if let Some(frame) = frame_for(&state, height) {
        panel::set_frame(&window, frame);
    }
    // It takes the keyboard as it shows, and its webview the keys, so what the page focused
    // gets them.
    panel::present(&window, true);
}

/// How tall the panel can be where it's anchored: from its top edge down to the bottom of the
/// screen's usable part.
fn room(state: &Quick) -> Option<f64> {
    let (x, top) = (*state.anchor.lock().ok()?)?;
    let screen = screen_holding((x + WIDTH / 2.0, top - 1.0), &panel::screens())?;
    Some(top - screen.visible.y)
}

/// What an open tells the page, with the room it has. The page keeps its card within it and
/// scrolls its list, so the panel's bottom, where a new session starts, stays on a short screen.
fn with_room(context: Value, room: Option<f64>) -> Value {
    let Some(room) = room else { return context };
    let mut fields = match context {
        Value::Object(fields) => fields,
        _ => serde_json::Map::new(),
    };
    fields.insert("room".into(), room.into());
    Value::Object(fields)
}

/// The panel's frame at a height, from its anchor, kept on the screen.
fn frame_for(state: &Quick, height: f64) -> Option<Rect> {
    let (x, top) = (*state.anchor.lock().ok()?)?;
    let height = room(state).map_or(height, |r| height.min(r)).max(1.0);
    Some(Rect { x, y: top - height, w: WIDTH, h: height })
}

/// The page said its height after the panel showed: the panel takes it, its top edge where it
/// was. On the main thread.
fn fit(app: &AppHandle, height: f64) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    if !panel::is_visible(&window) || is_folded(&state) {
        return;
    }
    if let Some(frame) = frame_for(&state, height.ceil()) {
        if panel::frame(&window) != Some(frame) {
            panel::set_frame(&window, frame);
        }
    }
}

/// Hides the panel, folded or not. What you typed stays for next time. It doesn't go from under its
/// own file dialog, which the shortcut can ask of it. On the main thread.
pub fn hide(app: &AppHandle) {
    if let Some(state) = app.try_state::<Quick>() {
        if is_picking(&state) {
            return;
        }
        if let Ok(mut w) = state.waiting.lock() {
            *w = None;
        }
        unfold(&state);
        stop_waiting(&state);
    }
    if let Some(window) = app.get_webview_window(LABEL) {
        if panel::is_visible(&window) {
            panel::hide(&window);
            let _ = app.emit_to(LABEL, "quick-hidden", ());
        }
    }
}

/// The shortcut: opens the panel, or closes it when it's up. On the main thread.
pub fn toggle(app: &AppHandle) {
    toggle_for(app, Value::Null);
}

/// The chat shortcut: opens the panel on General chat, for a question that belongs to none of
/// your projects, or, when it's up, goes there or closes it. On the main thread.
pub fn toggle_chat(app: &AppHandle) {
    // Up, the page has the say, as only it knows the project it's on: on another it goes to
    // General chat, and on General chat it puts the panel away (Quick.tsx `onQuickChat`). A page
    // that doesn't hear it stays as it was, which needs no word.
    if is_up(app) {
        let _ = app.emit_to(LABEL, "quick-chat", ());
        return;
    }
    toggle_for(app, serde_json::json!({ "chat": true }));
}

/// The listen shortcut, and Listen now wherever it's asked for (the main window's bar, the menu
/// bar item's menu): opens the panel set to listen to a meeting from then on, or closes the panel
/// when it's up. On the main thread.
pub fn toggle_listen(app: &AppHandle) {
    toggle_for(app, serde_json::json!({ "listen": true }));
}

/// Opens the panel for `context`, or hides it if it's up. Folded, it opens again as it was.
fn toggle_for(app: &AppHandle, context: Value) {
    match app.get_webview_window(LABEL) {
        Some(w) if panel::is_visible(&w) && !app.try_state::<Quick>().is_some_and(|s| is_folded(&s)) => hide(app),
        Some(_) => open(app, context),
        None => {}
    }
}

/// What folding asks the page (Quick.tsx `__quickFold`): to show only the chip that holds what
/// you wrote, and to say how big its window is to be, or nothing when it holds no prompt.
const FOLD_SCRIPT: &str = "(function () { try { return (window.__quickFold && window.__quickFold()) || null; } catch (e) { return null; } })()";

/// The panel lost the keyboard to another window or app. Holding a prompt, it folds to a chip
/// that keeps it, where the panel's top was, over every app; otherwise it hides. The page draws
/// the chip first and the window shrinks round it after, so it doesn't move. On the main thread.
fn put_aside(app: &AppHandle) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    // Hidden already (it lost the keyboard by being put away), or folded already.
    if !panel::is_visible(&window) || is_folded(&state) {
        return;
    }
    // An open of the panel while it's up (the one that unfolds it, say) is done with: the page
    // runs it before it's asked to fold, and what it answers mustn't bring the panel back up.
    if let Ok(mut w) = state.waiting.lock() {
        *w = None;
    }
    let open_height = panel::frame(&window).map_or(START_HEIGHT, |f| f.h);
    if let Ok(mut f) = state.folded.lock() {
        *f = Some(open_height);
    }
    if let Ok(mut drawn) = state.card_drawn.lock() {
        *drawn = false;
    }
    fit_glass(app);
    let handle = app.clone();
    let asked = window.eval_with_callback(FOLD_SCRIPT, move |answer| {
        let size = serde_json::from_str::<(f64, f64)>(answer.trim()).ok().filter(|&(w, h)| w.is_finite() && h.is_finite() && w > 0.0 && h > 0.0);
        let app = handle.clone();
        on_main(&handle, move || folded_to(&app, size));
    });
    if let Err(e) = asked {
        eprintln!("Couldn't ask the quick panel's page to fold: {e}");
        hide(app);
    }
}

/// The panel lost the keyboard to another window or app. With the mouse button down, what's held
/// may be a file on its way to the panel, dragged out of the window the click went to (the
/// Finder's, say): the panel stays as it is until the button comes up, and is put aside a moment
/// after unless a file lands on it (`dragged`, `still_waits`). With the button up it's put aside
/// at once, unless it went to the panel's own file dialog. On the main thread.
fn lost_keys(app: &AppHandle) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    let up = panel::is_visible(&window) && !is_folded(&state);
    match keys_gone(is_picking(&state), up, panel::button_down()) {
        KeysGone::Stays => return,
        KeysGone::PutAside => {
            put_aside(app);
            return;
        }
        KeysGone::Waits => {}
    }
    let n = {
        let Ok(mut lost) = state.lost.lock() else { return };
        lost.n += 1;
        lost.waiting = true;
        lost.over = false;
        lost.released = None;
        lost.n
    };
    panel::poll(app, LOOK_EVERY, move |app| app.try_state::<Quick>().is_some_and(|s| s.lost.lock().is_ok_and(|l| l.waiting && l.n == n)), move |app| look(app, n));
}

/// What the panel does as it loses the keyboard (`lost_keys`).
#[derive(Debug, PartialEq, Eq)]
enum KeysGone {
    /// Stays as it is: its own file dialog has the keyboard.
    Stays,
    /// Waits to see whether a file is on its way to it.
    Waits,
    PutAside,
}

fn keys_gone(picking: bool, up: bool, button_down: bool) -> KeysGone {
    match (picking, up && button_down) {
        (true, _) => KeysGone::Stays,
        (false, true) => KeysGone::Waits,
        (false, false) => KeysGone::PutAside,
    }
}

/// The file dialog the box's + opens is up over the panel until this is dropped: the panel is held
/// as it is meanwhile, and then takes the keyboard back.
pub struct Picking(AppHandle);

/// Says a file dialog is about to open over the panel, before it can take the keyboard.
pub fn picking(app: &AppHandle) -> Picking {
    set_picking(app, true);
    Picking(app.clone())
}

impl Drop for Picking {
    fn drop(&mut self) {
        let app = self.0.clone();
        on_main(&self.0, move || {
            set_picking(&app, false);
            if let Some(window) = app.get_webview_window(LABEL).filter(|_| is_up(&app)) {
                panel::take_keys(&window);
            }
        });
    }
}

fn set_picking(app: &AppHandle, on: bool) {
    if let Some(mut p) = app.try_state::<Quick>().as_ref().and_then(|s| s.picking.lock().ok()) {
        *p = on;
    }
}

fn is_picking(state: &Quick) -> bool {
    state.picking.lock().is_ok_and(|p| *p)
}

/// A look at the mouse button while the panel waits (`lost_keys`). On the main thread.
fn look(app: &AppHandle, n: u64) {
    let Some(state) = app.try_state::<Quick>() else { return };
    let down = panel::button_down();
    {
        let Ok(mut lost) = state.lost.lock() else { return };
        if !lost.waiting || lost.n != n {
            return;
        }
        let released_for = if down { None } else { Some(lost.released.get_or_insert_with(Instant::now).elapsed()) };
        if still_waits(lost.over, released_for) {
            return;
        }
        lost.waiting = false;
    }
    put_aside(app);
}

/// Whether the panel that lost the keyboard with the mouse button down still waits before it's
/// put aside: while the button is down (`released_for` none), and once it's up, until drag
/// events sent as it came up have had time to arrive, and for as long as a file dragged over the
/// panel may still land on it.
fn still_waits(over: bool, released_for: Option<Duration>) -> bool {
    released_for.is_none_or(|t| t < SETTLE || (over && t < DROP_WAIT))
}

/// It's no longer waiting to see whether a file is coming; whether it was.
fn stop_waiting(state: &Quick) -> bool {
    state.lost.lock().is_ok_and(|mut l| std::mem::replace(&mut l.waiting, false))
}

/// A file dragged over the panel from another app, which the page keeps where it's let go
/// (Quick.tsx `useFileDrop`). Let go there, it brings the panel back with the keyboard: one that
/// was waiting to see (`lost_keys`) takes it back, and a folded one opens again as it was. On the
/// main thread.
fn dragged(app: &AppHandle, event: &DragDropEvent) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    match event {
        DragDropEvent::Enter { .. } | DragDropEvent::Over { .. } => {
            if let Ok(mut l) = state.lost.lock() {
                l.over = true;
            }
        }
        DragDropEvent::Leave => {
            if let Ok(mut l) = state.lost.lock() {
                l.over = false;
            }
        }
        DragDropEvent::Drop { .. } => {
            if let Ok(mut l) = state.lost.lock() {
                l.over = false;
            }
            let waited = stop_waiting(&state);
            if is_folded(&state) {
                open(app, serde_json::json!({ "keep": true }));
            } else if waited && panel::is_visible(&window) {
                panel::take_keys(&window);
            }
        }
        _ => {}
    }
}

/// The page drew the chip, `size` with room for its shadow, or holds nothing worth keeping up
/// for. On the main thread.
fn folded_to(app: &AppHandle, size: Option<(f64, f64)>) {
    let (Some(state), Some(window)) = (app.try_state::<Quick>(), app.get_webview_window(LABEL)) else { return };
    // Opened again or put away before the page answered.
    if !is_folded(&state) || !panel::is_visible(&window) {
        return;
    }
    let anchor = state.anchor.lock().ok().and_then(|a| *a);
    match (size, anchor) {
        (Some(size), Some(anchor)) => panel::set_frame(&window, folded_frame(anchor, size)),
        _ => hide(app),
    }
}

/// The folded panel's frame: the chip's window, centered under where the open panel's top edge
/// is, as the page draws the chip centered at the card's top.
fn folded_frame((x, top): (f64, f64), (w, h): (f64, f64)) -> Rect {
    let (w, h) = (w.ceil().min(WIDTH), h.ceil());
    Rect { x: x + ((WIDTH - w) / 2.0).round(), y: top - h, w, h }
}

fn is_folded(state: &Quick) -> bool {
    state.folded.lock().ok().is_some_and(|f| f.is_some())
}

/// It's no longer folded; the height it had open, when it was.
fn unfold(state: &Quick) -> Option<f64> {
    state.folded.lock().ok().and_then(|mut f| f.take())
}

/// Whether an open brings a prompt of its own, which takes the box from what the folded panel
/// holds: a todo's, Improve Codealong's, one Codealong writes for you. The shortcuts, ⌘N and New
/// session bring none, but Listen now: its box is for what a meeting is, and a meeting that's
/// beginning doesn't wait on a prompt you'd left unsent, which ↑ brings back after.
fn brings_a_prompt(context: &Value) -> bool {
    ["prompt", "todo", "todos", "improve", "listen"].iter().any(|k| context.get(k).is_some_and(|v| !v.is_null()))
}

/// The shortcut that goes through what waits on you. Docked in the notch, the bar's page opens
/// the notch on the session that waits, or with nothing waiting on the end of what waits (or puts
/// it away; NotchSession.tsx `workThrough`); otherwise the waiting window comes up (waiting.rs), or
/// goes away when it's the window you're in. On the main thread.
pub fn work_through(app: &AppHandle) {
    if crate::bar::mode_of(app) == crate::bar::Mode::Notch && app.get_webview_window(crate::bar::LABEL).is_some() {
        let _ = app.emit_to(crate::bar::LABEL, "waiting-shortcut", ());
        return;
    }
    crate::waiting::toggle(app);
}

/// One of Codealong's shortcuts was pressed: each opens what it's for, or puts it away when it's
/// up and in front. On the main thread.
pub fn pressed(app: &AppHandle, shortcut: &Shortcut) {
    let Some(state) = app.try_state::<Quick>() else { return };
    let is = |which: Keys| state.slot(which).lock().ok().is_some_and(|s| s.registered.as_ref() == Some(shortcut));
    if is(Keys::Waiting) {
        work_through(app);
    } else if is(Keys::Quick) {
        toggle(app);
    } else if is(Keys::Chat) {
        toggle_chat(app);
    } else if is(Keys::Improve) {
        crate::improve::toggle(app);
    } else if is(Keys::Main) {
        crate::front::toggle_board(app);
    } else if is(Keys::Talk) {
        crate::dictation::press(app, crate::dictation::To::Looking);
    } else if is(Keys::TalkOrchestrator) {
        crate::dictation::press(app, crate::dictation::To::Orchestrator);
    } else if is(Keys::Listen) {
        toggle_listen(app);
    }
}

/// One of Codealong's shortcuts came up: the keys held to talk end what they began. On the main
/// thread.
pub fn released(app: &AppHandle, shortcut: &Shortcut) {
    let Some(state) = app.try_state::<Quick>() else { return };
    let is = |which: Keys| state.slot(which).lock().ok().is_some_and(|s| s.registered.as_ref() == Some(shortcut));
    if is(Keys::Talk) || is(Keys::TalkOrchestrator) {
        crate::dictation::release(app);
    }
}

/// Whether the panel is up, and not folded.
pub fn is_up(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some_and(|w| panel::is_visible(&w)) && !app.try_state::<Quick>().is_some_and(|s| is_folded(&s))
}

/// Window events for the panel: it hides or folds when another window or app takes the keyboard,
/// unless a file may be on its way to it, closing it (⌘W) only hides it, and a file let go on it
/// brings it back. On the main thread.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != LABEL {
        return;
    }
    match event {
        WindowEvent::Focused(false) => lost_keys(window.app_handle()),
        WindowEvent::Focused(true) => {
            if let Some(state) = window.app_handle().try_state::<Quick>() {
                stop_waiting(&state);
            }
        }
        WindowEvent::DragDrop(event) => dragged(window.app_handle(), event),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            hide(window.app_handle());
        }
        _ => {}
    }
}

/// The app a start lands in, by bundle ID, so it can be asked to come forward: a click in the
/// panel leaves Codealong inactive, and the app it started in may be behind the one you were in.
/// `terminal` is the terminal's profile in config.toml.
pub fn start_app(place: Place, terminal: &str) -> Option<&'static str> {
    match place {
        Place::Terminal => crate::launch::bundle_id(terminal),
        // Nothing opens: the session runs with no window.
        Place::Background => None,
        // A harness's own app.
        Place::ClaudeApp | Place::CodexApp => crate::harness::all().find_map(|a| a.place_bundle(place)),
        // It runs here, and shows on the board.
        Place::Codealong => None,
    }
}

/// A shortcut as config.toml writes it (`Option+Cmd+/`), or None when it's off (empty).
/// It needs ⌃, ⌥ or ⌘ unless it's a function key, since the panel would otherwise take a key
/// you type; and ⌘ alone with a key is a menu shortcut in every app.
pub fn parse_shortcut(text: &str) -> std::result::Result<Option<Shortcut>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let macos = crate::os::is_macos();
    let like = if macos { "\"Option+Cmd+/\" or \"Cmd+Ctrl+K\"" } else { "\"Ctrl+Alt+/\" or \"Ctrl+Shift+K\"" };
    let shortcut = Shortcut::from_str(text).map_err(|_| format!("\"{text}\" isn't a shortcut Codealong can read. Write it like {like}."))?;
    let function_key = matches!(
        shortcut.key,
        Code::F1 | Code::F2 | Code::F3 | Code::F4 | Code::F5 | Code::F6 | Code::F7 | Code::F8 | Code::F9 | Code::F10 | Code::F11 | Code::F12
            | Code::F13 | Code::F14 | Code::F15 | Code::F16 | Code::F17 | Code::F18 | Code::F19 | Code::F20
    );
    let mods = shortcut.mods;
    if !function_key && !mods.intersects(Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER) {
        let held = if macos { "Control, Option or Command" } else { "Ctrl, Alt or Super" };
        return Err(format!("\"{text}\" needs {held}, or it would take a key you type."));
    }
    // What switches apps, and the key apps' own shortcuts are made with: ⌘ on macOS, and on Linux
    // Ctrl, as Settings records them there (src/quick.ts `shortcutFromKey`).
    let (switcher, menus) = if macos { (Modifiers::SUPER, Modifiers::SUPER) } else { (Modifiers::ALT, Modifiers::CONTROL) };
    if mods.difference(Modifiers::SHIFT) == switcher && shortcut.key == Code::Tab {
        return Err(if macos { "macOS keeps Cmd+Tab for switching apps." } else { "The desktop keeps Alt+Tab for switching windows." }.into());
    }
    if mods == menus && !matches!(shortcut.key, Code::Space) && !function_key {
        let add = if macos { "Control or Option" } else { "Alt" };
        return Err(format!("\"{text}\" is a menu shortcut in most apps. Add {add}."));
    }
    Ok(Some(shortcut))
}

/// Registers a shortcut config.toml asks for, in place of the one before. Off a background
/// thread only: registering waits on the main thread.
pub fn apply_shortcut(app: &AppHandle, which: Keys, wanted: &str) {
    let Some(state) = app.try_state::<Quick>() else { return };
    let Ok(mut s) = state.slot(which).lock() else { return };
    if s.wanted.as_deref() == Some(wanted) {
        return;
    }
    s.wanted = Some(wanted.to_string());
    register(app, &mut s);
    drop(s);
    let _ = app.emit("quick-shortcut", status(app, which));
}

/// Turns the shortcuts off while Settings records a new one, so pressing any records it, and
/// back on after. Off a background thread only.
pub fn pause_shortcuts(app: &AppHandle, paused: bool) {
    let Some(state) = app.try_state::<Quick>() else { return };
    for which in Keys::ALL {
        if let Ok(mut s) = state.slot(which).lock() {
            if s.paused != paused {
                s.paused = paused;
                register(app, &mut s);
            }
        }
    }
}

fn register(app: &AppHandle, s: &mut ShortcutState) {
    let shortcuts = app.global_shortcut();
    if let Some(old) = s.registered.take() {
        let _ = shortcuts.unregister(old);
    }
    s.error = None;
    if s.paused {
        return;
    }
    let wanted = s.wanted.clone().unwrap_or_default();
    match parse_shortcut(&wanted) {
        Ok(None) => {}
        Ok(Some(shortcut)) => match shortcuts.register(shortcut) {
            Ok(()) => s.registered = Some(shortcut),
            Err(e) => s.error = Some(format!("macOS wouldn't take {}: {e}", wanted.trim())),
        },
        Err(e) => s.error = Some(e),
    }
}

pub fn status(app: &AppHandle, which: Keys) -> ShortcutStatus {
    let none = ShortcutStatus { which, shortcut: String::new(), error: None };
    let Some(state) = app.try_state::<Quick>() else { return none };
    let Ok(s) = state.slot(which).lock() else { return none };
    ShortcutStatus { which, shortcut: s.wanted.as_deref().unwrap_or_default().trim().to_string(), error: s.error.clone() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_shortcuts_as_config_toml_writes_them() {
        let s = parse_shortcut("Option+Shift+Space").unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::SHIFT, Code::Space));
        let s = parse_shortcut(" cmd+ctrl+k ").unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::SUPER | Modifiers::CONTROL, Code::KeyK));
        assert_eq!(parse_shortcut("Alt+`").unwrap().unwrap().key, Code::Backquote);
        // Linux's defaults are Ctrl and Alt, since Super is the desktop's.
        let s = crate::os::as_if(crate::os::Os::Linux, || parse_shortcut(crate::config::default_shortcuts().quick_panel)).unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::CONTROL, Code::Slash));
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        let s = parse_shortcut(crate::config::default_shortcuts().quick_panel).unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::SUPER, Code::Slash));
        let s = parse_shortcut(crate::config::default_shortcuts().waiting).unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::SUPER, Code::Period));
        let s = parse_shortcut(crate::config::default_shortcuts().main_window).unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::SUPER, Code::Semicolon));
        let s = parse_shortcut(crate::config::default_shortcuts().chat).unwrap().unwrap();
        assert_eq!((s.mods, s.key), (Modifiers::ALT | Modifiers::SUPER, Code::Quote));
        assert!(parse_shortcut("").unwrap().is_none());
        assert!(parse_shortcut("  ").unwrap().is_none());
        // A function key can stand alone; Command and Space is allowed, for people who moved Spotlight.
        assert!(parse_shortcut("F18").unwrap().is_some());
        assert!(parse_shortcut("Cmd+Space").unwrap().is_some());
    }

    #[test]
    fn turns_away_shortcuts_that_would_take_typing_or_menus() {
        // Linux's switcher is Alt+Tab and its apps' shortcuts are Ctrl's; Super is the desktop's
        // own to give, so config.toml may name it.
        crate::os::as_if(crate::os::Os::Linux, || {
            for bad in ["K", "Shift+K", "Alt+Tab", "Alt+Shift+Tab", "Ctrl+K"] {
                assert!(parse_shortcut(bad).is_err(), "{bad}");
            }
            assert_eq!(parse_shortcut("Alt+Tab").unwrap_err(), "The desktop keeps Alt+Tab for switching windows.");
            assert!(parse_shortcut("Ctrl+K").unwrap_err().ends_with("Add Alt."));
            assert!(parse_shortcut("Shift+K").unwrap_err().contains("Ctrl, Alt or Super"));
            for ok in ["Ctrl+Alt+/", "Ctrl+Shift+K", "Ctrl+Space", "Super+K", "Cmd+K", "F18"] {
                assert!(parse_shortcut(ok).is_ok(), "{ok}");
            }
        });
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        for bad in ["Space", "K", "Shift+K", "Shift+Space", "Cmd+K", "Cmd+Tab", "Cmd+Shift+Tab", "Option+Shift", "Option+Shift+Spacebar", "Option++Space"] {
            let err = parse_shortcut(bad).unwrap_err();
            assert!(!err.is_empty(), "{bad}");
        }
        assert!(parse_shortcut("Cmd+K").unwrap_err().contains("menu shortcut"));
        assert!(parse_shortcut("Shift+K").unwrap_err().contains("Control, Option or Command"));
    }

    /// Holds the headless config validator (`shortcut::parse`) in step with Tauri's own
    /// `Shortcut::from_str` (`parse_shortcut`) on macOS and Linux, including alias equivalence.
    #[test]
    fn headless_shortcut_parser_matches_tauri() {
        let cases = [
            "",
            "   ",
            "Option+Cmd+/",
            "Alt+Command+Slash",
            "Cmd+Ctrl+K",
            "Ctrl+Alt+/",
            "Ctrl+Shift+K",
            "Ctrl+Space",
            "Super+K",
            "Cmd+K",
            "Cmd+Space",
            "F1",
            "F18",
            "Space",
            "K",
            "Shift+K",
            "Shift+Space",
            "Cmd+Tab",
            "Cmd+Shift+Tab",
            "Alt+Tab",
            "Alt+Shift+Tab",
            "Option+Shift",
            "Option+Shift+Spacebar",
            "Option++Space",
            "Ctrl+K+Alt",
        ];
        for os in [crate::os::Os::MacOs, crate::os::Os::Linux] {
            crate::os::as_if(os, || {
                for text in cases {
                    let tauri_res = parse_shortcut(text);
                    let head_res = crate::shortcut::parse(text);
                    assert_eq!(tauri_res.as_ref().map(|o| o.is_some()), head_res.as_ref().map(|o| o.is_some()), "os={os:?} text={text:?}: tauri={tauri_res:?} headless={head_res:?}");
                }
            });
        }
        crate::os::as_if(crate::os::Os::MacOs, || {
            assert_eq!(crate::shortcut::parse("Option+Cmd+/"), crate::shortcut::parse("Alt+Command+Slash"));
            assert_eq!(crate::shortcut::parse("Ctrl+Cmd+K"), crate::shortcut::parse("Control+Super+KeyK"));
            assert_ne!(crate::shortcut::parse("Option+Cmd+/"), crate::shortcut::parse("Option+Cmd+K"));
        });
    }

    #[test]
    fn opens_centered_near_the_top_of_the_screen() {
        let visible = Rect { x: 0.0, y: 0.0, w: 1512.0, h: 945.0 };
        assert_eq!(anchor_on(visible), (376.0, 945.0 - 170.0));
        // A screen to the left of the main one, in AppKit's coordinates.
        let left = Rect { x: -1920.0, y: 25.0, w: 1920.0, h: 1055.0 };
        assert_eq!(anchor_on(left), (-1340.0, 25.0 + 1055.0 - 190.0));
    }

    #[test]
    fn opens_in_one_script_with_the_board() {
        let script = open_script(&serde_json::json!({ "room": 620.0 }), r#"{"lanes":[]}"#);
        // The board is in the script once, with what the open is for.
        assert!(script.ends_with(r#"({"room":620.0}, {"lanes":[]})"#), "{script}");
        assert_eq!(script.matches("lanes").count(), 1);
        // The page returns its height; a page that isn't up keeps the open for when it is.
        assert!(script.contains("return typeof h === 'number' && isFinite(h) ? h : null;"));
        assert!(script.contains("window.__quickPending = [context, board]; return null;"));
    }

    #[test]
    fn the_glass_has_the_cards_corners() {
        let tokens = include_str!("../../src/styles/tokens.css");
        assert!(tokens.contains(&format!("--radius-lg: {RADIUS}px;")), "RADIUS is the card's --radius-lg");
    }

    #[test]
    fn the_shadow_fits_the_window() {
        // The card and the chip it folds to keep `MARGIN` round them in their window; a shadow
        // reaching further ended there in a hard edge (it was shadow-popover's, 44 under the card).
        for (what, reach) in crate::geometry::shadow_reach("shadow-quick") {
            assert!(reach.side <= MARGIN, "{what} reaches past the sides");
            assert!(reach.over <= MARGIN, "{what} reaches past the top");
            assert!(reach.under <= MARGIN, "{what} reaches past the bottom");
        }
    }

    #[test]
    fn folds_to_a_chip_where_its_top_was() {
        // Centered under the open panel's top edge, which it keeps.
        assert_eq!(folded_frame((376.0, 775.0), (379.4, 84.0)), Rect { x: 376.0 + 190.0, y: 775.0 - 84.0, w: 380.0, h: 84.0 });
        // Never wider than the panel.
        assert_eq!(folded_frame((0.0, 500.0), (900.0, 84.0)).w, WIDTH);
    }

    #[test]
    fn waits_for_a_file_held_on_its_way_to_the_panel() {
        // With the button down, whatever's held may yet come to the panel.
        assert!(still_waits(false, None));
        assert!(still_waits(true, None));
        // Just let go with nothing over the panel yet: a file let go the instant it reached the
        // panel has its drag events still on their way, behind the look that saw the button up.
        assert!(still_waits(false, Some(Duration::ZERO)));
        assert!(still_waits(false, Some(SETTLE / 2)));
        // Then still nothing: a click elsewhere, or a drag let go elsewhere.
        assert!(!still_waits(false, Some(SETTLE)));
        // Let go over the panel, it waits for the drop the other app sends, but not for ever.
        assert!(still_waits(true, Some(SETTLE)));
        assert!(!still_waits(true, Some(DROP_WAIT)));
    }

    #[test]
    fn the_panel_stays_up_under_its_own_file_dialog() {
        // Opened with a click, whose button may still be down as the dialog takes the keyboard.
        assert_eq!(keys_gone(true, true, false), KeysGone::Stays);
        assert_eq!(keys_gone(true, true, true), KeysGone::Stays);
        // The dialog closed, the next app you go to puts it aside as before, and a click that may
        // be the start of a drag still waits.
        assert_eq!(keys_gone(false, true, false), KeysGone::PutAside);
        assert_eq!(keys_gone(false, true, true), KeysGone::Waits);
        // Folded, or hidden already, there's nothing to wait with.
        assert_eq!(keys_gone(false, false, true), KeysGone::PutAside);
    }

    #[test]
    fn only_an_open_with_a_prompt_of_its_own_replaces_what_the_folded_panel_holds() {
        for plain in [Value::Null, serde_json::json!({ "chat": true }), serde_json::json!({ "laneId": "l1", "project": "atlas", "opener": "main" }), serde_json::json!({ "prompt": null })] {
            assert!(!brings_a_prompt(&plain), "{plain}");
        }
        for own in [serde_json::json!({ "prompt": "Set up the iPhone app" }), serde_json::json!({ "todo": "t-1" }), serde_json::json!({ "todos": ["t-1", "t-2"] }), serde_json::json!({ "improve": { "shots": [] } }), serde_json::json!({ "listen": true })] {
            assert!(brings_a_prompt(&own), "{own}");
        }
    }

    #[test]
    fn opens_tell_the_page_its_room() {
        let asked = serde_json::json!({ "laneId": "l1", "prompt": "fix it" });
        assert_eq!(with_room(asked.clone(), Some(620.0)), serde_json::json!({ "laneId": "l1", "prompt": "fix it", "room": 620.0 }));
        // The shortcut asks for nothing in particular.
        assert_eq!(with_room(Value::Null, Some(620.0)), serde_json::json!({ "room": 620.0 }));
        // Off any screen there's no room to tell.
        assert_eq!(with_room(asked.clone(), None), asked);
    }

    #[test]
    fn starts_bring_their_app_forward() {
        let _mac = crate::os::AsIf::new(crate::os::Os::MacOs);
        assert_eq!(start_app(Place::Terminal, "ghostty"), Some("com.mitchellh.ghostty"));
        assert_eq!(start_app(Place::Terminal, "iterm2"), Some("com.googlecode.iterm2"));
        assert_eq!(start_app(Place::Terminal, "kitty"), None);
        assert_eq!(start_app(Place::ClaudeApp, "ghostty"), Some("com.anthropic.claudefordesktop"));
        assert_eq!(start_app(Place::CodexApp, "ghostty"), Some("com.openai.codex"));
    }
}
