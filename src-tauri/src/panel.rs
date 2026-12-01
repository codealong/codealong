//! The panels: the one place Codealong talks to the window system about the windows that float
//! over other apps. The bar, its peek, the quick panel, the sessions kept on the desktop, the
//! cards pinned there and the lines between them are each a Tauri window made into a panel here:
//! on macOS a non-activating NSPanel, the only kind macOS puts on another app's full-screen Space,
//! and on Linux a borderless window kept on top through Tauri and GTK (os/windows). Here is
//! how one is made, shown, given the keyboard and has it taken, hidden, and given back its class
//! and destroyed (`dispose`), with the level each floats at (`Level`), which the outline flash.rs
//! draws goes by too. A window's own module says what kind of panel it is (`Config`) and when
//! each of these happens; it never reaches AppKit or GTK itself.
//!
//! Nearly everything in os/windows/macos.rs is odd for a reason, found by the plain way failing,
//! and much of it can only be checked by hand in the running app: `.claude/rules/windows.md` says
//! what was, when, and what hasn't been yet.
//!
//! All of it is the main thread's. Off it these functions do nothing and answer nothing, and a
//! debug build stops to say so (`main_thread`).

// How each is done, on each OS.
pub use crate::os::windows::*;

use std::sync::{mpsc, OnceLock};
use std::time::Duration;

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

use crate::geometry::Screen;

/// How often a window that stays up checks that it is (macOS can leave one off the Space in
/// front) and writes down where it was moved to: the bar, the cards and the sessions kept on the
/// desktop.
pub const CHECK_EVERY: Duration = Duration::from_secs(1);
/// How often a window dragged from here is put where the pointer has taken it: a card dragged
/// onto the desktop, the peek dragged by its header.
pub const DRAG_EVERY: Duration = Duration::from_millis(16);
/// How long a panel that's going away stays hidden before it's destroyed (`dispose`): long enough
/// for WebKit to stop refreshing its page, which takes a frame or two once nothing draws.
const SETTLE: Duration = Duration::from_secs(1);

/// The level a window floats at, lowest first. Two windows at one level go by which was ordered
/// front last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// The lines between cards: just under the cards pinned to the desktop (and the floating
    /// bar), over other apps' windows.
    Lines,
    /// A card pinned to the desktop: the status item level, as the floating bar.
    Card,
    /// A session kept on the desktop: with the cards there.
    Kept,
    /// The floating bar: the status item level, still under menus. `always_on_top` alone is
    /// AppKit's floating level, where other apps' floating panels can cover a window.
    FloatingBar,
    /// The outline round a terminal that came forward on another screen (flash.rs): with the
    /// floating bar. Only macOS draws one.
    #[allow(dead_code)]
    Outline,
    /// The bar's peek: over the floating bar it opens by.
    Peek,
    /// The bar docked in the notch: over the menu bar (level 24) and its status items (25), as
    /// the notch apps do.
    DockedBar,
    /// The quick panel: above other apps' windows and the bar, floating or docked. The docked
    /// bar's window reaches well down the screen while it shows a session, so the panel is one
    /// above that: opened from a session in the notch, it's over it.
    Quick,
}


/// How a panel answers AppKit about the keyboard. None ever becomes the main window, so a board
/// window behind one stays the one menu commands are for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    /// Key only while it's asked to be (`take_keys`), so the board keeps the keyboard and its
    /// place, but it says it's key when asked. WebKit treats a page whose window isn't key as
    /// inactive: it sends such a page's mouse moves only to scrollbars, so pills never showed
    /// hover, `:hover` stayed on whatever was last clicked, and no tooltip ever appeared. Keys
    /// still go to the app's real key window, and menu commands skip these windows
    /// (`front_window` in lib.rs). While it has the keyboard or is taking it, it answers
    /// truthfully, so AppKit sees a panel that isn't key yet and makes it so. The bar is asked
    /// only docked, while it shows a session to answer; floating, it never is, nor are the cards
    /// on the desktop and the lines between them.
    WhenAsked,
    /// Key whenever AppKit offers, which a click in it does, and while it isn't it says it is, as
    /// the floating bar's does and for the same reason: its page would otherwise get no pointer
    /// moves, so nothing in it would show hover and no tooltip would appear. Taking the keyboard
    /// (`take_keys`, `present`) turns that off first, so AppKit sees the panel isn't key yet and
    /// makes it so. The peek and the sessions kept on the desktop.
    OnClick,
    /// Key whenever AppKit offers, and truthful about it always: the quick panel, which takes
    /// the keyboard as it shows and hides when it loses it.
    Always,
}

/// Which Spaces a panel is on. All are on every Space and over full-screen apps, and kept out
/// of ⌘`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spaces {
    /// Left in place by Mission Control: the windows that stay up.
    Stationary,
    /// Coming and going: Mission Control doesn't show it as a window of its own.
    Transient,
}


/// The steps `make` takes. The panels were made by copies of one piece of code before they
/// shared this one, and two of the copies told AppKit the same things in different orders.
/// Nobody could check the windows by hand when they were folded together (2026-10-02), so each
/// window is still made exactly as it was; either order should do for any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Steps {
    /// As bar.rs made the bar, the cards and the lines: first the panel, which says at once that
    /// it allows tooltips, then its level and Spaces, which a window that couldn't be made a
    /// panel gets too, as the plain window it is.
    Two,
    /// As peek.rs made the peek and the sessions kept on the desktop, and quick.rs the quick
    /// panel: all of it in one, with tooltips allowed last, and none of it for a window that
    /// couldn't be made a panel.
    One,
}

/// What kind of panel a window is made into (`make`). GTK's windows take none of it: every one is
/// on top, and the window manager says which has the keyboard (os/windows/linux.rs).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub struct Config {
    pub keys: Keys,
    /// The level it starts at (`set_level` moves it).
    pub level: Level,
    pub spaces: Spaces,
    /// Where it's put is where it goes: AppKit doesn't move its frame onto the screen. Docked,
    /// the bar sits over the menu bar, which AppKit would otherwise keep a window below.
    pub unconstrained: bool,
    /// Tooltips show in it while Codealong is in the background, which is nearly always while
    /// one of these is up: macOS shows a background app's tooltips only in windows that allow
    /// them.
    pub tooltips: bool,
    pub steps: Steps,
}

/// What a window's page is, and what a click does to it, for `builder`.
pub struct Page<'a> {
    pub title: &'a str,
    /// Run before the page's own scripts: tells index.html which window it's in.
    pub script: &'a str,
    /// The window's size before its page has measured itself.
    pub size: (f64, f64),
    /// A click may give it the keyboard, as tao sees it: false for the windows that never take
    /// it on a click.
    pub focusable: bool,
    /// The click that would bring it forward counts as a click in the page.
    pub first_mouse: bool,
}

/// The window every panel starts as: borderless, clear, no shadow of its own, fixed in size, on
/// top and on every Space, not focused and not yet visible. It's shown only once it's a panel
/// (`make`): a window once shown as a window stays off full-screen Spaces after the swap.
pub fn builder<'a>(app: &'a AppHandle, label: &str, page: Page<'_>) -> WebviewWindowBuilder<'a, Wry, AppHandle> {
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .title(page.title)
        .initialization_script(page.script)
        .inner_size(page.size.0, page.size.1)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .resizable(false)
        .maximizable(false)
        .minimizable(false)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .skip_taskbar(true);
    if !page.focusable {
        builder = builder.focusable(false);
    }
    builder = builder.focused(false);
    if page.first_mouse {
        builder = builder.accept_first_mouse(true);
    }
    builder
        // WebKit slows a page's timers and drawing while its app isn't frontmost, which for a
        // window that's up over other apps is nearly always: updates and hovers came late.
        .background_throttling(tauri::utils::config::BackgroundThrottlingPolicy::Disabled)
        .visible(false)
}

/// Takes a panel away for good: hidden at once, its class given back if it was made one
/// (`unmake`), and destroyed once its page has stopped drawing (`SETTLE`). WebKit 7624 (macOS
/// 26.6) can crash the whole app when a page closes while it's drawing: a display refresh that
/// comes after the close reaches the page's torn-down scrolling coordinator (a null
/// `ScrollingTree` in `takePendingScrollUpdates`; WebKit bug 327576, fixed in WebKit's own code
/// in 2026-10). Putting a popped-out side conversation back did, on 2026-11-19, its window
/// destroyed in the turn after it was ordered out. A page whose window is ordered out draws no
/// more frames, and WebKit stops refreshing it at the first refresh with nothing to draw, so after
/// a moment hidden none is left to come. On the main thread.
pub fn dispose(window: WebviewWindow, original: Option<Original>) {
    match original {
        Some(original) => unmake(&window, original),
        None => hide(&window),
    }
    let app = window.app_handle().clone();
    std::thread::spawn(move || {
        std::thread::sleep(SETTLE);
        // The app is quitting when its main thread takes nothing more, and the window goes with it.
        let _ = app.run_on_main_thread(move || {
            let _ = window.destroy();
        });
    });
}

/// Looks at something every `every` for as long as `going` says to: the pointer, while a window
/// follows it or waits for it to leave. The waiting is on a thread of its own and each look,
/// `step`, on the main thread, where the pointer and the windows are read. The first look is one
/// wait from now. It ends when `going` says no, which is asked before each look, or once the app
/// takes nothing more for its main thread.
pub fn poll(app: &AppHandle, every: Duration, going: impl Fn(&AppHandle) -> bool + Send + 'static, step: impl Fn(&AppHandle) + Send + Copy + 'static) {
    let handle = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(every);
        if !going(&handle) {
            break;
        }
        let app = handle.clone();
        if handle.run_on_main_thread(move || step(&app)).is_err() {
            break;
        }
    });
}

/// Runs a panel state save off the UI main thread, serialized in FIFO order on one worker thread
/// so a later position write never overtakes an earlier one.
pub fn save_later(job: impl FnOnce() + Send + 'static) {
    static TX: OnceLock<mpsc::Sender<Box<dyn FnOnce() + Send>>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Box<dyn FnOnce() + Send>>();
        let _ = std::thread::Builder::new().name("codealong-panel-save".into()).spawn(move || {
            for job in rx {
                job();
            }
        });
        tx
    });
    let _ = tx.send(Box::new(job));
}

/// Runs all floating panels' periodic `keep_up` checks on one shared watchdog thread instead of
/// spawning a separate 1-second loop per panel subsystem.
pub fn start_watchdog(app: &AppHandle, steps: &'static [fn(&AppHandle)]) -> std::io::Result<()> {
    let handle = app.clone();
    std::thread::Builder::new().name("codealong-panels".into()).spawn(move || loop {
        std::thread::sleep(CHECK_EVERY);
        let app = handle.clone();
        if handle
            .run_on_main_thread(move || {
                for step in steps {
                    step(&app);
                }
            })
            .is_err()
        {
            break;
        }
    })?;
    Ok(())
}

/// The top of a screen, as a notch is found from it: the safe area the screen keeps from its
/// top, and how wide the menu bar is on either side of the camera (`auxiliaryTopLeftArea` and
/// `…RightArea`). A screen without a notch has no safe area and empty sides. `id` names the
/// display the same way each time it's connected, for the notch to go back to it (bar.rs).
#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub screen: Screen,
    pub safe_top: f64,
    pub sides: (f64, f64),
    pub id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_later_runs_off_caller_thread_in_fifo_order() {
        let caller = std::thread::current().id();
        let (tx, rx) = mpsc::channel();
        for i in 0..8usize {
            let tx = tx.clone();
            save_later(move || {
                let _ = tx.send((i, std::thread::current().id()));
            });
        }
        let got: Vec<_> = (0..8).map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap()).collect();
        assert_eq!(got.iter().map(|(i, _)| *i).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>());
        assert!(got.iter().all(|(_, tid)| *tid != caller));
    }
}
