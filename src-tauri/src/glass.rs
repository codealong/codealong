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

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::window::{Color, Effect, EffectsBuilder};
use tauri::{Emitter, Manager, Window, WindowEvent};

use crate::os::{self, Os};

/// Whether the board's windows have glass now.
static SHOWN: AtomicBool = AtomicBool::new(false);

/// The board windows in full screen, by label.
static FULL_SCREEN: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Puts glass on every board window, and under the quick panel's card, or takes it off, when they
/// don't have it that way.
pub fn follow(app: &tauri::AppHandle, on: bool) {
    if SHOWN.swap(on, Ordering::AcqRel) == on {
        return;
    }
    for (label, w) in app.webview_windows() {
        if crate::shows_board(&label) {
            set(&w, wanted(on, in_full_screen(&label)));
        }
    }
    crate::quick::fit_glass(app);
    crate::bar::fit_glass(app);
}

/// Whether the windows have glass now.
pub fn shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// Gives a board window just made the glass the others have.
pub fn fit(window: &tauri::WebviewWindow) {
    if SHOWN.load(Ordering::Acquire) {
        set(window, true);
    }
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
    let changed = FULL_SCREEN.lock().map(|mut set| note(&mut set, label, full)).unwrap_or(false);
    if !changed || matches!(event, WindowEvent::Destroyed) {
        return;
    }
    let _ = window.emit_to(label, "full-screen", full);
    if let (true, Some(w)) = (shown(), window.app_handle().get_webview_window(label)) {
        set(&w, wanted(true, full));
    }
}

fn in_full_screen(label: &str) -> bool {
    FULL_SCREEN.lock().map(|set| set.contains(label)).unwrap_or(false)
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
