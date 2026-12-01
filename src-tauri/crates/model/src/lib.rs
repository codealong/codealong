//! Shared board core model (`core`), pure configuration schema (`config_types`), and page zoom
//! scale (`zoom_scale`) for Codealong.
//!
//! Sits cleanly between `codealong-sys`/`codealong-peer` and higher-level workspace crates
//! (`codealong-engine`, future `codealong-github`/`codealong-board`/`codealong-harnesses`) so
//! shared data types compile once and carry zero engine or Tauri dependencies.

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod config_types;
pub mod core;
pub mod zoom_scale;

pub use core::*;
