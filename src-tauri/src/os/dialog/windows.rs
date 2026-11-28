//! Folder picker on Windows: `IFileOpenDialog` through `rfd`, run on a thread of its own so the
//! main thread stays responsive while the modal dialog is up.

use std::path::PathBuf;

use tauri::Window;

/// Shows a multi-select folder picker attached to `window`, calling `done` once closed.
pub(super) fn open(window: Window, start: Option<PathBuf>, done: impl FnOnce(Vec<PathBuf>) + Send + 'static) -> Result<(), String> {
    let mut dialog = rfd::FileDialog::new().set_title("Add folder").set_parent(&window);
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    std::thread::spawn(move || {
        done(dialog.pick_folders().unwrap_or_default());
    });
    Ok(())
}
