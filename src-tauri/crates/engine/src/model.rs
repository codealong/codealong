//! The board as the UI sees it: `Board`, and the core model types it's made of (summaries,
//! accounts, notices, PR items, automatic reviews, and peer types), are codealong-model's
//! (board.rs, core.rs), with the wire types of the engine's features it carries, so they compile
//! below the engine. The engine names them here.

pub use codealong_model::board::*;
pub use codealong_model::core::*;
