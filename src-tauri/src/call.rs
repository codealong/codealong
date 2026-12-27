//! The window a call is made from (the engine's call.rs, Call.tsx): a small card that floats over
//! every other app for as long as you're talking, with who you're on with, what's said as
//! captions, Mute and End. It has the microphone and plays the voice, over WebRTC between its
//! page and the voice's provider, so it's a window of its own: a call goes on while the board's
//! windows close, reload or show something else, and what's being heard is never out of sight.
//!
//! WebKit gives a page the microphone only once the page is visible (tried in a WKWebView on the
//! app's scheme, macOS 27.2, 2026-12-25: `getUserMedia` waits for good in a window that isn't on
//! the screen, asking nobody), so the window is up before its page asks. From then on the call
//! goes on even with the window put away. Its echo is taken out by WebKit (`echoCancellation`).
//! macOS judges the microphone as Codealong's own, as it does hold-to-talk's.
//!
//! It's a panel as the cards pinned to the desktop are (desktop.rs): a click in it leaves the app
//! you're in active and never takes the keyboard. It's made at the first call and kept.

use std::sync::{Arc, Mutex};

use anyhow::Result;
use tauri::{AppHandle, Emitter, Manager, WebviewWindow, Window, WindowEvent};

use crate::frames::Place;
use crate::geometry::{screen_at, Rect, EDGE, TOP_GAP};
use crate::panel;

pub const LABEL: &str = "call";
/// The card, 320 by 200, and 12 points around it for its shadow (Call.css `.ca-call`).
const SIZE: (f64, f64) = (344.0, 224.0);
/// How much taller it is for a talk with your queue, which says what it's about to do.
const QUEUE_MORE: f64 = 96.0;
const PANEL: panel::Config = panel::Config { keys: panel::Keys::WhenAsked, level: panel::Level::Kept, spaces: panel::Spaces::Stationary, unconstrained: false, tooltips: true, steps: panel::Steps::Two };

struct CallWindow {
    /// Who the latest call is to, which a page that comes up after it reads (`asked`).
    asked: Mutex<Option<String>>,
    place: Arc<Place>,
}

pub fn setup(app: &AppHandle) {
    app.manage(CallWindow { asked: Mutex::default(), place: Place::load("call.json") });
}

/// Brings the window up to call `with`: a session's key, or a bot's stand-in. Its page asks the
/// server for the call, and says so when one is on already. Off the main thread, which making a
/// window waits on.
pub fn open(app: &AppHandle, with: String) -> Result<()> {
    let Some(state) = app.try_state::<CallWindow>() else { return Ok(()) };
    if let Ok(mut asked) = state.asked.lock() {
        *asked = Some(with.clone());
    }
    let made = app.get_webview_window(LABEL).is_some();
    if !made {
        let page = panel::Page { title: "Talk", script: "window.__CODEALONG_CALL__ = true;", size: SIZE, focusable: false, first_mouse: true };
        panel::builder(app, LABEL, page).build()?;
    }
    let handle = app.clone();
    app.run_on_main_thread(move || {
        let (Some(state), Some(w)) = (handle.try_state::<CallWindow>(), handle.get_webview_window(LABEL)) else { return };
        if !made {
            // A panel before it's first shown. It's never destroyed, so the class it had isn't kept.
            let _ = panel::make(&w, PANEL);
            put(&w, &state.place);
        }
        if let Some(frame) = panel::frame(&w) {
            panel::set_frame(&w, sized(frame, &with));
        }
        panel::show(&w);
        // A page still loading reads who it's to as it comes up.
        let _ = handle.emit_to(LABEL, "call-open", with);
    })?;
    Ok(())
}

/// Puts the window where it was left, or the first time at the top right of the screen you're at.
fn put(w: &WebviewWindow, place: &Place) {
    if place.kept() {
        place.restore(w);
        return;
    }
    let screens = panel::screens();
    if let Some(screen) = panel::pointer().and_then(|p| screen_at(p, &screens)).or(screens.first().copied()) {
        panel::set_frame(w, corner(screen.visible));
    }
}

/// The window where it is, as tall as who it calls needs: its top stays.
fn sized(at: Rect, with: &str) -> Rect {
    let queue = with.split(':').next() == Some(codealong_peer::calls::QUEUE);
    Rect::from_top_left(at.x, at.top(), SIZE.0, SIZE.1 + if queue { QUEUE_MORE } else { 0.0 })
}

/// The top right of a screen's usable part, its shadow's room taken off the gap.
fn corner(screen: Rect) -> Rect {
    Rect::from_top_left(screen.right() - EDGE - SIZE.0, screen.top() - TOP_GAP, SIZE.0, SIZE.1)
}

/// Who the latest call is to, for the page as it comes up; taken, so a page that reloads doesn't
/// call them again.
pub fn asked(app: &AppHandle) -> Option<String> {
    app.try_state::<CallWindow>().and_then(|s| s.asked.lock().ok().and_then(|mut a| a.take()))
}

/// Puts the window away. On the main thread.
pub fn close(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        panel::hide(&w);
    }
}

/// Where it's dragged to is kept for the next call.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != LABEL || !matches!(event, WindowEvent::Moved(_)) {
        return;
    }
    let app = window.app_handle();
    if let (Some(state), Some(w)) = (app.try_state::<CallWindow>(), app.get_webview_window(LABEL)) {
        state.place.note(&w);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_call_is_at_the_top_right() {
        let screen = Rect { x: 0.0, y: 0.0, w: 1512.0, h: 944.0 };
        let r = corner(screen);
        assert_eq!((r.right(), r.top(), r.w, r.h), (1512.0 - EDGE, 944.0 - TOP_GAP, SIZE.0, SIZE.1));
    }

    #[test]
    fn a_talk_with_the_queue_is_taller_from_the_same_top() {
        let at = corner(Rect { x: 0.0, y: 0.0, w: 1512.0, h: 944.0 });
        for with in ["queue", "queue:Northwind"] {
            let r = sized(at, with);
            assert_eq!((r.x, r.top(), r.w, r.h), (at.x, at.top(), at.w, at.h + QUEUE_MORE), "{with}");
            assert_eq!(sized(r, "claude:claude:s1"), at, "and as it was for a session");
        }
    }
}
