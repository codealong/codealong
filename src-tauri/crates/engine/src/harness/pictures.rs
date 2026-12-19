//! Pictures a harness draws with its own image generation, for session emblems. Asked by
//! emblems.rs, and by the windows through caps.rs (`HarnessCaps::draws`).
//!
//! A capability an adapter has or hasn't: `Adapter::pictures` gives it where the harness draws
//! them, and a harness without it can't, which `DrawsOn::None` says to the windows.

use std::path::Path;

use anyhow::Result;

use super::{Ctx, DrawsOn};

/// A picture an account drew (`Pictures::draw`).
pub struct Drawn {
    /// The picture, as the harness wrote it (a PNG).
    pub image: Vec<u8>,
    /// What its agent answered after drawing it.
    pub said: String,
}

/// Pictures a harness draws with its own image generation, for session emblems.
pub trait Pictures {
    /// Which platforms this harness can draw session emblems on (`draw`). `dyn Adapter::draws` and
    /// `src/harness.ts` `draws` both derive from this so the engine and UI cannot diverge.
    fn draws_on(&self) -> DrawsOn;

    /// Draws one picture as `prompt` asks, with the account's own image generation, in a
    /// throwaway run in `cwd` that may only look and keeps no record: what it drew, and what it
    /// answered once it had. It spends the account's usage (emblems.rs).
    fn draw(&self, ctx: &Ctx, cwd: &Path, prompt: &str) -> Result<Drawn>;
}
