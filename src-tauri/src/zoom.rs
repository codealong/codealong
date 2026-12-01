//! Zooming the board's windows as VS Code and a browser do: ⌘= (or ⌘+) bigger, ⌘- smaller, ⌘0
//! back to actual size, from the page's keys (`src/mainKeys.ts`) or the View menu. Every board
//! window (the main one and a project's) draws at one zoom, kept in config.toml as `[appearance]
//! zoom`, a percent, so it lasts and can be written by hand.
//!
//! A step reads the file, moves to the next of `ZOOMS` and writes it back (`config::step_zoom`),
//! then the engine puts it on the board, and the board's publisher sets it on the windows
//! (`follow`): so a change by hand in config.toml reaches them the same way. It's the webview's
//! own page zoom (WKWebView's `pageZoom`), as a browser's ⌘+ is: the page lays out in fewer CSS
//! pixels and everything in it agrees, events and `devicePixelRatio` too (2.5 on a Retina screen
//! at 125%, checked in a WKWebView on 2026-10-06). A spot the page hands the window in points is
//! scaled where it crosses (`src/api.ts` `popupMenu`).
//!
//! The windows that float (the bar, the notch, the peek, a kept session, the waiting window, cards
//! on the desktop) are the size and shape of their pages, in points (the notch's closed shape is
//! the camera's), so their pages stay at actual size. What they show of a session or a PR to
//! review zooms instead: the card zooms itself with CSS `zoom` and takes the keys too
//! (`src/zoom.ts` `cardZoom`, SessionCard.tsx, PrCard.tsx), and the peek (`peek::place`) and the
//! notch's open card (`src/bar.ts` `notchSizes`) open as much bigger, so as much of it shows.

use std::sync::atomic::{AtomicU32, Ordering};

use tauri::{Emitter, Manager};

pub use crate::zoom_scale::factor;
use crate::zoom_scale::{Step, MAX, MIN};

/// The zoom the board's windows draw at now; 0 before the first is set.
static SHOWN: AtomicU32 = AtomicU32::new(0);

/// Sets `percent` on every board window, when it isn't the zoom they have.
pub fn follow(app: &tauri::AppHandle, percent: u32) {
    let percent = percent.clamp(MIN, MAX);
    if SHOWN.swap(percent, Ordering::AcqRel) == percent {
        return;
    }
    for (label, w) in app.webview_windows() {
        if crate::shows_board(&label) {
            set(&w, percent);
        }
    }
}

/// Sets the board windows' zoom on a board window just made.
pub fn fit(window: &tauri::WebviewWindow) {
    let percent = SHOWN.load(Ordering::Acquire);
    if percent != 0 {
        set(window, percent);
    }
}

fn set(window: &tauri::WebviewWindow, percent: u32) {
    if let Err(e) = window.set_zoom(f64::from(percent) / 100.0) {
        eprintln!("Couldn't zoom {}: {e}", window.label());
    }
}

/// Puts Actual size (⌘0), Zoom in (⌘=) and Zoom out (⌘-) at the top of the View menu, as a
/// browser has them. Choosing one asks the front board window to zoom, as its keys do, so what
/// goes wrong shows there; with another window in front (the waiting window), the engine steps it
/// itself. The page has the keys before the menu does: WebKit sends a key equivalent to the page
/// first, and to the menu only when the page doesn't prevent it (checked in a WKWebView on
/// 2026-10-06). So a press zooms once, and the canvas keeps ⌘= and ⌘- for its own zoom.
pub fn add_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, PredefinedMenuItem};
    let Some(menu) = app.menu() else { return Ok(()) };
    let view = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(s) if s.text().is_ok_and(|t| t == "View") => Some(s),
        _ => None,
    });
    let Some(view) = view else { return Ok(()) };
    let actual = MenuItem::with_id(app, MENU_ACTUAL, "Actual size", true, Some("CmdOrCtrl+0"))?;
    let bigger = MenuItem::with_id(app, MENU_IN, "Zoom in", true, Some("CmdOrCtrl+="))?;
    let smaller = MenuItem::with_id(app, MENU_OUT, "Zoom out", true, Some("CmdOrCtrl+-"))?;
    view.prepend_items(&[&actual, &bigger, &smaller, &PredefinedMenuItem::separator(app)?])?;
    app.on_menu_event(|app, event| {
        let (step, name) = match event.id().as_ref() {
            MENU_ACTUAL => (Step::Actual, "actual"),
            MENU_IN => (Step::In, "in"),
            MENU_OUT => (Step::Out, "out"),
            _ => return,
        };
        if let Some(w) = crate::front_window(app) {
            // `emit_to`, not a window's `emit`: that one reaches every window.
            let _ = app.emit_to(w.label(), "zoom", name);
        } else {
            // The server saves it to config.toml, and every window follows through the board; off
            // the main thread, as it's asked over the socket.
            std::thread::spawn(move || {
                if let Err(e) = crate::view::call("zoom", serde_json::json!({ "step": step })) {
                    eprintln!("Couldn't zoom: {e}");
                }
            });
        }
    });
    Ok(())
}

const MENU_ACTUAL: &str = "zoom-actual";
const MENU_IN: &str = "zoom-in";
const MENU_OUT: &str = "zoom-out";
