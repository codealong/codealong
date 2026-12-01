//! Desktop/Tauri app controls on Windows. Headless queries live in `codealong_sys::os::app_info`.

use std::path::Path;

/// No app is hidden whole; the caller hides its windows.
pub fn hide(_app: &tauri::AppHandle) -> bool {
    false
}

/// A taskbar shows the windows' own icon, which stays as it is.
pub fn set_dock_icon(_app: &tauri::AppHandle, _png: &'static [u8]) -> tauri::Result<()> {
    Ok(())
}

/// No link comes this way on Windows: a link opens by starting the program the registry names
/// for its scheme with the link as an argument, and nothing names Codealong for one yet.
pub fn opened_links(_event: &tauri::RunEvent) -> Vec<String> {
    Vec::new()
}

/// Nothing to claim where no link is opened with Codealong (`opened_links`).
pub fn claim_links(_bundle: &Path, _scheme: &str) {}
