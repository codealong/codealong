//! Folder picker on Windows: `IFileOpenDialog` through `rfd`, run on a thread of its own so the
//! main thread stays responsive while the modal dialog is up.

use std::path::PathBuf;

use tauri::Window;

/// Shows a folder picker attached to `window`, calling `done` once closed.
pub(super) fn open(window: Window, start: Option<PathBuf>, picks: super::Picks, done: impl FnOnce(Vec<PathBuf>) + Send + 'static) -> Result<(), String> {
    let mut dialog = rfd::FileDialog::new().set_title(picks.title).set_parent(&window);
    if let Some(dir) = start {
        dialog = dialog.set_directory(dir);
    }
    std::thread::spawn(move || {
        let picked = if picks.many { dialog.pick_folders() } else { dialog.pick_folder().map(|f| vec![f]) };
        done(picked.unwrap_or_default());
    });
    Ok(())
}
