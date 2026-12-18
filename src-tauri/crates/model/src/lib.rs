//! Shared board core model (`core`), pure configuration schema (`config_types`), and page zoom
//! scale (`zoom_scale`) for Codealong, with the wire types of the engine's features that the
//! board carries, a module an area (`training`, `resets`, `signin`, `mcp`): the engine's module
//! of the same name re-exports them and does the work.
//!
//! Sits cleanly between `codealong-sys`/`codealong-peer` and higher-level workspace crates
//! (`codealong-engine`, future `codealong-github`/`codealong-board`/`codealong-harnesses`) so
//! shared data types compile once and carry zero engine or Tauri dependencies.

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod config_types;
pub mod core;
pub mod mcp;
pub mod resets;
pub mod signin;
pub mod training;
pub mod zoom_scale;

pub use core::*;
