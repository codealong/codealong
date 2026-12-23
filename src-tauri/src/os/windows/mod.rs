//! The windows: the panels that float over other apps (panel.rs has what kind each is and when
//! each step happens, and re-exports these), and what's asked of any window's page beyond what
//! Tauri gives. macOS's are AppKit and WebKit through objc2, `macos.rs`; Linux's are Tauri and
//! GTK, `linux.rs`, and Windows' Tauri and Win32, `windows.rs`, where much of it has nothing to do.

use std::time::Duration;

use super::Os;
use crate::geometry::Rect;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::*;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
pub use windows::*;

/// Whether the desktop shows the items apps put in its menu bar or tray (menubar.rs). A Mac's
/// menu bar always does. On Linux an item is a StatusNotifierItem, shown by a host (KDE's panel,
/// GNOME's with its AppIndicator extension, most others) that has told the session bus's
/// StatusNotifierWatcher it's there; a watcher can run with no host, which shows nothing. Asked of
/// the watcher with `gdbus`, which GLib has wherever GTK is, so it waits on a program: off the
/// main thread. A desktop with only an old XEmbed tray is taken for one without. Windows' taskbar
/// always has its notification area.
pub fn tray_shown() -> bool {
    match super::current() {
        Os::MacOs | Os::Windows => true,
        Os::Linux => {
            let asked = [
                "call",
                "--session",
                "--dest",
                "org.kde.StatusNotifierWatcher",
                "--object-path",
                "/StatusNotifierWatcher",
                "--method",
                "org.freedesktop.DBus.Properties.Get",
                "org.kde.StatusNotifierWatcher",
                "IsStatusNotifierHostRegistered",
            ];
            crate::procs::run("gdbus", &asked, None, Duration::from_secs(2)).is_ok_and(|answer| host_registered(&answer))
        }
    }
}

/// `gdbus`'s answer for the watcher's IsStatusNotifierHostRegistered: `(<true>,)` or
/// `(<false>,)`. With no watcher the call fails, and there's no answer to read.
fn host_registered(answer: &str) -> bool {
    answer.trim() == "(<true>,)"
}

/// Whether macOS's `AppleShowScrollBars` preference should be overridden in-process to
/// `"WhenScrolling"` so a connected wheel mouse doesn't switch the app's panes to permanent 17px
/// legacy tracks. Unset and `"Automatic"` mean macOS's automatic mouse/trackpad mode; an explicit
/// `"Always"` (often chosen for accessibility) or `"WhenScrolling"` is left as the user set it.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn should_force_overlay(current: Option<&str>) -> bool {
    matches!(current, None | Some("Automatic"))
}

/// What the OS and its webview's drawing side say of a page, as the pointer probe compares them
/// (pointer.rs): the page's box on the screen, where the pointer is, the drawing side's scrolling
/// tree as text, the window's frame, and whether Codealong is active and the window key.
pub struct PageView {
    pub host: Rect,
    pub pointer: (f64, f64),
    pub scrolling_tree: Option<String>,
    pub window: Rect,
    pub active: bool,
    pub key: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tray_is_there_when_a_host_is_registered_with_its_watcher() {
        assert!(host_registered("(<true>,)\n"));
        assert!(!host_registered("(<false>,)\n"));
        assert!(!host_registered(""));
        let _mac = crate::os::AsIf::new(Os::MacOs);
        assert!(tray_shown());
    }

    #[test]
    fn overlay_scrollbars_are_preferred_only_when_macos_is_on_automatic() {
        assert!(should_force_overlay(None));
        assert!(should_force_overlay(Some("Automatic")));
        assert!(!should_force_overlay(Some("Always")));
        assert!(!should_force_overlay(Some("WhenScrolling")));
        assert!(!should_force_overlay(Some("other")));
    }
}
