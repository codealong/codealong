//! File and folder picker on Linux: GTK's `FileChooserNative` on Tauri's own GTK main thread, which uses
//! the desktop portal when available and falls back to the GTK dialog.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use ::gtk::prelude::*;
use tauri::Window;

/// Shows a picker attached to `window`, calling `done` once closed.
pub(super) fn open(window: Window, start: Option<PathBuf>, picks: super::Picks, done: impl FnOnce(Result<Vec<PathBuf>, String>) + Send + 'static) -> Result<(), String> {
    let win = window.clone();
    window
        .run_on_main_thread(move || {
            let parent = win.gtk_window().ok();
            let action = if picks.files { ::gtk::FileChooserAction::Open } else { ::gtk::FileChooserAction::SelectFolder };
            let dialog = ::gtk::FileChooserNative::new(Some(picks.title), parent.as_ref(), action, Some(picks.button), Some("Cancel"));
            // `show()` doesn't set modality on its own (`run()` does), so mark it modal explicitly
            // for both the GTK fallback dialog and the desktop portal.
            dialog.set_modal(true);
            dialog.set_select_multiple(picks.many);
            if let Some(dir) = start {
                dialog.set_current_folder(&dir);
            }
            let done = RefCell::new(Some(done));
            // NativeDialog is a GObject rather than a widget in GTK's window list, so keep a
            // reference alive until its response fires.
            let keep = Rc::new(RefCell::new(Some(dialog.clone())));
            let held = keep.clone();
            dialog.connect_response(move |d, resp| {
                let paths = if resp == ::gtk::ResponseType::Accept { d.filenames() } else { Vec::new() };
                if let Some(done) = done.borrow_mut().take() {
                    done(Ok(paths));
                }
                d.destroy();
                let _ = held.borrow_mut().take();
            });
            dialog.show();
        })
        .map_err(|e| e.to_string())
}
