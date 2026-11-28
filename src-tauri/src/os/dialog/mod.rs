//! Native folder picker dialogs: AppKit's `NSOpenPanel` sheet on macOS, GTK's
//! `FileChooserNative` on Linux, and Windows' `IFileOpenDialog` through `rfd`.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use tauri::Window;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows as imp;

/// Opens a native folder picker attached to `window`, starting in `start` when given, and
/// resolves with the folders picked (empty when cancelled).
pub async fn pick_folders(window: Window, start: Option<PathBuf>) -> Result<Vec<PathBuf>, String> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    imp::open(window, start, move |paths| {
        let _ = tx.try_send(paths);
    })?;
    Ok(rx.recv().await.unwrap_or_default())
}

/// Formats picked folders as `config.toml`'s `scan` writes them: `~` for `home`, no trailing
/// slash (except `/` itself), and duplicates dropped in order.
pub fn tilde_paths(paths: Vec<PathBuf>, home: &Path) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        let s = crate::util::tilde_in(&p, home);
        let trimmed = if s.len() > 1 && !s.ends_with(":\\") { s.trim_end_matches(['/', '\\']).to_string() } else { s };
        if !trimmed.is_empty() && seen.insert(trimmed.clone()) {
            out.push(trimmed);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picked_paths_use_tilde_and_drop_duplicates() {
        let home = Path::new("/Users/me");
        let got = tilde_paths(
            vec![
                PathBuf::from("/Users/me/src/"),
                PathBuf::from("/Users/me/src"),
                PathBuf::from("/Users/me"),
                PathBuf::from("/opt/repos/"),
                PathBuf::from("/"),
            ],
            home,
        );
        assert_eq!(got, vec!["~/src", "~", "/opt/repos", "/"]);
    }
}
