//! Native file and folder picker dialogs: AppKit's `NSOpenPanel` on macOS, GTK's
//! `FileChooserNative` on Linux, and Windows' `IFileOpenDialog`.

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

/// What a picker is for, in its own words.
pub struct Picks {
    pub title: &'static str,
    /// The button that picks.
    pub button: &'static str,
    /// Whether more than one can be picked.
    pub many: bool,
    /// Whether it picks files, not folders.
    pub files: bool,
}

/// Folders to add to Codealong.
pub const TO_ADD: Picks = Picks { title: "Add folder", button: "Add", many: true, files: false };
/// The folder a copy of a file goes in.
pub const TO_SAVE_IN: Picks = Picks { title: "Save a copy in", button: "Save here", many: false, files: false };
/// Files to attach to what's being written.
pub const TO_ATTACH: Picks = Picks { title: "Attach files", button: "Attach", many: true, files: true };

/// Opens a native picker attached to `window`, starting in `start` when given (else where you last
/// were), and resolves with what was picked (empty when cancelled).
pub async fn pick(window: Window, start: Option<PathBuf>, picks: Picks) -> Result<Vec<PathBuf>, String> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    imp::open(window, start, picks, move |picked| {
        let _ = tx.try_send(picked);
    })?;
    rx.recv().await.unwrap_or_else(|| Ok(Vec::new()))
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

    /// Windows' picker said Open where the others say Attach, Add or Save here: it was never given
    /// the button's name, which only a build for Windows could tell. Read here, so any machine can.
    #[test]
    fn every_os_shows_all_of_what_a_picker_is_for() {
        // A part added to `Picks` has to be named here to compile, and so in the list.
        let Picks { title: _, button: _, many: _, files: _ } = TO_ADD;
        for (os, code) in [("macos", include_str!("macos.rs")), ("linux", include_str!("linux.rs")), ("windows", include_str!("windows.rs"))] {
            for part in ["title", "button", "many", "files"] {
                assert!(code.contains(&format!("picks.{part}")), "{os}.rs never reads a picker's `{part}`");
            }
        }
    }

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
