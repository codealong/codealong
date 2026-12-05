//! Glass (`[appearance] glass`, Settings › Appearance, on by default): the board's windows (the main
//! one and a project's) show what's behind them through macOS's own material, as the Finder's
//! sidebar does. It's Tauri's window effects (window-vibrancy): Liquid Glass (NSGlassEffectView)
//! from macOS 26, and before it, where that isn't there, the sidebar's vibrancy
//! (NSVisualEffectView). Either is a view put behind the page, which shows only where the window
//! and the page draw nothing: so the window is made see-through, as Tauri's `transparent` makes
//! one at its start, and the page draws what was gray see-through with the board's `glass` (the
//! `is-glass` class, `src/glass.ts`).
//!
//! As the zoom is (zoom.rs), it follows config.toml: the engine puts it on the board, the board's
//! publisher sets it on the windows (`follow`), and a project window just made gets it (`fit`). A
//! window that never had it is never touched, so with it off nothing is as it was before it.
//! macOS only: Linux has no material behind a window, and Windows' Mica hasn't been tried, so the
//! page never draws see-through there either.
//!
//! The quick panel has glass too, only under its card, as its window has room round the card for
//! the card's shadow that the glass mustn't frost (`panel::set_glass_under`, quick.rs
//! `fit_glass`); its page lets it through at the bar along the card's foot. The floating bar does
//! the same under its pill (bar.rs `fit_glass`), never while docked in the notch.
//!
//! A board window in full screen has none: its Space has nothing behind the window, so the glass
//! showed black, and the light theme's see-through chrome went a washed-out gray on it. macOS
//! sends a window a resize as it goes into full screen and as it comes out (`on_window_event`),
//! and the page hears `full-screen` to stop drawing see-through (`src/glass.ts`).
//!
//! The setting changes on the board publisher's thread and full screen on the main thread, so a
//! window's glass is only ever set on the main thread, by a step that reads both as it runs
//! (`apply`): Tauri sets a window's effects at once there and queues them from any other thread,
//! so a value worked out on the publisher's thread could land after a newer one and stay.

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{Emitter, Manager, Window, WindowEvent};

use crate::os::{self, Os};

/// Whether glass is on, and which board windows are in full screen.
struct State {
    /// Whether the board's windows have glass now: set from config.toml on the board publisher's
    /// thread, read on any.
    shown: AtomicBool,
    /// The board windows in full screen, by label: noted on the main thread.
    full_screen: Mutex<BTreeSet<String>>,
}

static STATE: State = State::new();

impl State {
    const fn new() -> State {
        State { shown: AtomicBool::new(false), full_screen: Mutex::new(BTreeSet::new()) }
    }

    /// Turns glass on or off; true when that's a change.
    fn turn(&self, on: bool) -> bool {
        self.shown.swap(on, Ordering::AcqRel) != on
    }

    fn shown(&self) -> bool {
        self.shown.load(Ordering::Acquire)
    }

    /// Notes whether a window is in full screen; true when that's a change.
    fn note(&self, label: &str, full: bool) -> bool {
        self.full_screen.lock().map(|mut set| note(&mut set, label, full)).unwrap_or(false)
    }

    /// The glass a board window is to have as things are now: read by the main-thread step that
    /// sets it, never ahead of it (the module's header).
    fn glass_for(&self, label: &str) -> bool {
        let full = self.full_screen.lock().map(|set| set.contains(label)).unwrap_or(false);
        wanted(self.shown(), full)
    }
}

/// Puts glass on every board window, and under the quick panel's card, or takes it off, when they
/// don't have it that way.
pub fn follow(app: &tauri::AppHandle, on: bool) {
    if !STATE.turn(on) {
        return;
    }
    let windows: Vec<_> = app.webview_windows().into_iter().filter(|(label, _)| crate::shows_board(label)).map(|(_, w)| w).collect();
    let _ = app.run_on_main_thread(move || windows.iter().for_each(apply));
    crate::quick::fit_glass(app);
    crate::bar::fit_glass(app);
}

/// Whether the windows have glass now.
pub fn shown() -> bool {
    STATE.shown()
}

/// Gives a board window just made the glass the others have.
pub fn fit(window: &tauri::WebviewWindow) {
    let w = window.clone();
    let _ = window.run_on_main_thread(move || {
        if shown() {
            apply(&w);
        }
    });
}

/// Sets a board window's glass to what it's to have now. Only on the main thread (the module's
/// header), where whichever step runs last leaves what the setting and full screen call for.
fn apply(window: &tauri::WebviewWindow) {
    set(window, STATE.glass_for(window.label()));
}

/// Takes a board window's glass off as it goes into full screen, and puts it back as it comes
/// out, telling its page either way. On the main thread.
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let label = window.label();
    if !crate::shows_board(label) {
        return;
    }
    let full = match event {
        WindowEvent::Resized(_) => window.is_fullscreen().unwrap_or(false),
        WindowEvent::Destroyed => false,
        _ => return,
    };
    if !STATE.note(label, full) || matches!(event, WindowEvent::Destroyed) {
        return;
    }
    let _ = window.emit_to(label, "full-screen", full);
    if let (true, Some(w)) = (shown(), window.app_handle().get_webview_window(label)) {
        apply(&w);
    }
}

/// Notes whether a window is in full screen; true when that's a change.
fn note(set: &mut BTreeSet<String>, label: &str, full: bool) -> bool {
    if full {
        set.insert(label.to_string())
    } else {
        set.remove(label)
    }
}

/// Whether a board window has glass: when it's on, and the window isn't in full screen.
fn wanted(on: bool, full_screen: bool) -> bool {
    on && !full_screen
}

fn set(window: &tauri::WebviewWindow, on: bool) {
    match os::current() {
        Os::MacOs => {
            // The window's background and the webview's: clear, or back as they were. Tauri sets
            // both, the webview's through WebKit's `drawsBackground`.
            if let Err(e) = window.set_background_color(on.then_some(Color(0, 0, 0, 0))) {
                eprintln!("Couldn't make {} see-through: {e}", window.label());
            }
            os::windows::set_opaque(window, !on);
            // The first of the two that this macOS has: Liquid Glass falls back to the vibrancy.
            let effects = on.then(|| EffectsBuilder::new().effects([Effect::LiquidGlassRegular, Effect::Sidebar]).build());
            if let Err(e) = window.set_effects(effects) {
                eprintln!("Couldn't {} {}: {e}", if on { "put glass on" } else { "take glass off" }, window.label());
            }
        }
        // See the module's header: the page stays opaque there too (`src/glass.ts`).
        Os::Linux | Os::Windows => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_in_full_screen_has_no_glass() {
        assert!(wanted(true, false));
        assert!(!wanted(true, true));
        assert!(!wanted(false, false));
        assert!(!wanted(false, true));
    }

    #[test]
    fn a_window_gets_the_glass_wanted_when_its_step_runs_not_when_it_was_queued() {
        // Glass off and the window in full screen. Glass is turned on, which queues a step for
        // the main thread, and the window comes out of full screen before that step runs: the
        // resize's step gives it glass, and the queued one, run after, must leave it so.
        let state = State::new();
        assert!(state.note("main", true));
        assert!(state.turn(true));
        assert!(state.note("main", false));
        assert!(state.glass_for("main"));
        assert!(state.glass_for("main"));
        // And the other way: the window goes back into full screen before a step queued while it
        // was out runs. Neither leaves it glass.
        assert!(state.note("main", true));
        assert!(!state.glass_for("main"));
        // Glass off again while it's in full screen: still none once it comes out.
        assert!(state.turn(false));
        assert!(state.note("main", false));
        assert!(!state.glass_for("main"));
        assert!(!state.turn(false));
    }

    #[test]
    fn only_going_into_full_screen_or_out_of_it_is_a_change() {
        let mut set = BTreeSet::new();
        // Resizes in a window that isn't in full screen change nothing.
        assert!(!note(&mut set, "main", false));
        assert!(note(&mut set, "main", true));
        // Nor do the resizes that come while it's in full screen.
        assert!(!note(&mut set, "main", true));
        assert!(!note(&mut set, "project-acme-37036cd8", false));
        assert!(note(&mut set, "main", false));
        assert!(set.is_empty());
    }
}
