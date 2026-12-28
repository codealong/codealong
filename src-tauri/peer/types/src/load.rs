//! How busy a machine is and how much room its disk has, as every device sees it: the engine
//! reads them (its load.rs), the board carries them (model.rs re-exports them), and a device's
//! feed sends them to the devices it's linked with, which show them beside the machine.

use serde::{Deserialize, Serialize};

/// How busy a machine is, as it reads itself every half a minute (the engine's load.rs): what a
/// session started there would share it with. Its numbers are rounded, so it changes, and goes to
/// your other machines, only when they move.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Load {
    pub level: LoadLevel,
    /// Its load average over the last five minutes for each of its CPUs: at 1 every CPU is busy,
    /// at 3 two more threads wait for each. None where the OS keeps no load average (Windows).
    /// It can be high with CPUs to spare, so `cpu_level` goes by it only where `cpu_idle` is None.
    pub per_cpu: Option<f64>,
    pub cpus: u32,
    /// How much of its memory is free, in percent, as the OS counts it.
    pub memory_free: Option<u32>,
    /// macOS says memory is getting short (its memory pressure isn't normal).
    #[serde(default)]
    pub memory_short: bool,
    /// The levels its CPUs and its memory each put it at (`level` is the higher), which the
    /// windows color their bars by. None where not measured, or from an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_level: Option<LoadLevel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_level: Option<LoadLevel>,
    /// How much of their time its CPUs sat idle over the last five minutes, in percent, in steps
    /// of 5: what `cpu_level` goes by. None in a server's first half a minute, where it couldn't
    /// be read, or from an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_idle: Option<u32>,
    /// The disk its home is on. None where not read, or from an older build.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disk: Option<Disk>,
}

/// How much room a machine's disk has: the one its home, repos, worktrees and builds are on.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Disk {
    /// What's free on it for you, in bytes, to two figures so it changes only when it moves.
    pub free: u64,
    pub size: u64,
    /// Busy as it gets full, strained when almost full and what's written there may fail. Kept out
    /// of the machine's `level`: a full disk doesn't slow what starts there, it stops its writes.
    pub level: LoadLevel,
}

/// A machine's load in a word, from the most room to the least.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum LoadLevel {
    /// CPUs to spare and memory enough: a session started there gets going at once.
    Calm,
    /// CPUs mostly in use, or memory getting short, but keeping up.
    Busy,
    /// Next to no CPU time left, or memory critical: everything there waits, a new session too.
    Strained,
}
