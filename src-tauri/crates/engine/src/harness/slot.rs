//! The harnesses' adapters, and the one place the interface gets them (`adapters`).
//!
//! An adapter is the harness's own module's (claude/, codex/…), which names the engine's features
//! as it needs to; the interface is what those features ask it through. Naming the adapters here
//! put every feature above the interface below it too. So they come in as acp's answers do
//! (acp/slot.rs, whose header says why at link time and what fails when): the engine defines one
//! function, `codealong_harness_adapters_slot`, with `fill_adapters_slot!` (adapters.rs), and
//! `adapters` calls it through an `extern` declaration. src/conventions.test.ts holds the filling
//! to one outside tests, and the symbol's name to this file.

use super::Adapter;

unsafe extern "Rust" {
    /// Every harness's adapter, which `fill_adapters_slot!` defines once, in the engine.
    safe fn codealong_harness_adapters_slot() -> &'static [&'static dyn Adapter];
}

/// Every harness's adapter, in the order the app lists them.
pub(super) fn adapters() -> &'static [&'static dyn Adapter] {
    codealong_harness_adapters_slot()
}

/// Defines the function `adapters` calls, answering with `$adapters` (a static array of them):
/// once, in the engine.
#[macro_export]
macro_rules! fill_adapters_slot {
    ($adapters:expr) => {
        #[unsafe(no_mangle)]
        fn codealong_harness_adapters_slot() -> &'static [&'static dyn $crate::harness::Adapter] {
            &$adapters
        }
    };
}
