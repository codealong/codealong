//! Apps: the ones running, by bundle ID on macOS (whether one is active, asking it to come
//! forward, which is in front), Codealong's own (hiding it, its Dock icon, whether macOS opened
//! it, and the links macOS opens with it), and an app's icon for a menu.
//! Headless queries live in `codealong_sys::os::app_info` and are re-exported here; Tauri-bound
//! controls (`hide`, `set_dock_icon`, `opened_links`, `claim_links`) stay in this module.

pub use codealong_sys::os::app_info::*;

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
