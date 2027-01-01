//! File and folder picker on macOS: `NSOpenPanel` attached as a sheet to the calling window.

use std::cell::RefCell;
use std::path::PathBuf;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::{msg_send, ClassType, MainThreadMarker};
use objc2_app_kit::{NSModalResponse, NSModalResponseOK, NSOpenPanel, NSWindow};
use objc2_foundation::{NSString, NSURL};
use tauri::Window;

/// Shows a picker attached to `window`, calling `done` once closed.
pub(super) fn open(window: Window, start: Option<PathBuf>, picks: super::Picks, done: impl FnOnce(Result<Vec<PathBuf>, String>) + Send + 'static) -> Result<(), String> {
    let win = window.clone();
    window
        .run_on_main_thread(move || {
            if MainThreadMarker::new().is_none() {
                done(Ok(Vec::new()));
                return;
            }
            // AppKit gives none where it can't reach the service that draws it, as once the app's
            // bundle has been replaced under it (an update put in place, not restarted into yet;
            // wry 0.58's own file panel guards against it). objc2's `openPanel` would stop the app.
            // SAFETY: `+[NSOpenPanel openPanel]` takes nothing and returns an NSOpenPanel or nil, and
            // this is the main thread.
            let Some(panel): Option<Retained<NSOpenPanel>> = (unsafe { msg_send![NSOpenPanel::class(), openPanel] }) else {
                done(Err("macOS couldn't open its file picker. Restart Codealong and try again.".into()));
                return;
            };
            panel.setCanChooseFiles(picks.files);
            panel.setCanChooseDirectories(!picks.files);
            panel.setAllowsMultipleSelection(picks.many);
            panel.setCanCreateDirectories(!picks.many);
            panel.setTitle(Some(&NSString::from_str(picks.title)));
            panel.setPrompt(Some(&NSString::from_str(picks.button)));
            if let Some(dir) = start {
                let url = NSURL::fileURLWithPath(&NSString::from_str(&dir.to_string_lossy()));
                panel.setDirectoryURL(Some(&url));
            }
            let done = RefCell::new(Some(done));
            let urls_panel = panel.clone();
            let handler = RcBlock::new(move |response: NSModalResponse| {
                let paths = if response == NSModalResponseOK {
                    urls_panel.URLs().iter().filter_map(|u| u.path().map(|p| PathBuf::from(p.to_string()))).collect()
                } else {
                    Vec::new()
                };
                if let Some(done) = done.borrow_mut().take() {
                    done(Ok(paths));
                }
            });
            let ns = win.ns_window().ok().and_then(|ptr| {
                // SAFETY: Tauri hands out the window's own NSWindow, which lives as long as the
                // window, and we are on the main thread.
                unsafe { (ptr as *const NSWindow).as_ref() }
            });
            match ns {
                Some(ns) => panel.beginSheetModalForWindow_completionHandler(ns, &handler),
                None => panel.beginWithCompletionHandler(&handler),
            }
        })
        .map_err(|e| e.to_string())
}
