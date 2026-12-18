//! What a running session is switched to (`Switch`), as the engine's send.rs asks it of the
//! session's harness. It names nothing above it, so the harnesses' modules, acp.rs among them, take
//! it from here; the engine's harness.rs re-exports it where it was.

/// What a running session is switched to, for it alone (the engine's send.rs `switch_model` and
/// `switch_effort`, through its harness's `Adapter::type_switch` or acp.rs `switch`): another of its
/// account's models, or effort levels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Switch<'a> {
    Model(&'a str),
    Effort(&'a str),
}

impl Switch<'_> {
    /// The model or the level, as its harness takes it.
    pub fn value(&self) -> &str {
        match self {
            Switch::Model(v) | Switch::Effort(v) => v,
        }
    }

    /// What's switched, as a sentence names it.
    pub fn what(&self) -> &'static str {
        match self {
            Switch::Model(_) => "model",
            Switch::Effort(_) => "effort",
        }
    }
}
