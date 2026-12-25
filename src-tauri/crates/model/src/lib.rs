//! Shared board core model (`core`), pure configuration schema (`config_types`), and page zoom
//! scale (`zoom_scale`) for Codealong, with the wire types of the engine's features that the
//! board carries, a module an area (`training`, `starting`, `listen`, `nudges`…): the engine's
//! module of the same name re-exports them and does the work.
//!
//! Sits cleanly between `codealong-sys`/`codealong-peer-types` and higher-level workspace crates
//! (`codealong-engine`, future `codealong-github`/`codealong-board`/`codealong-harnesses`) so
//! shared data types compile once and carry zero engine or Tauri dependencies.

const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

pub mod barfeed;
pub mod board;
pub mod cliversion;
pub mod bots;
pub mod config_types;
pub mod core;
pub mod dashboards;
pub mod ear;
pub mod experiments;
pub mod improve_model;
pub mod listen;
pub mod mcp;
pub mod meetings;
pub mod neighbours;
pub mod nudges;
pub mod resets;
pub mod schedules;
pub mod shared;
pub mod side;
pub mod signin;
pub mod starting;
pub mod teamfile;
pub mod terminals;
pub mod todos;
pub mod training;
pub mod transcript_archive;
pub mod zoom_scale;

pub use core::*;
