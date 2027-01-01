//! Who asks for what Codealong does to a session or a worktree, which the engine's requests
//! (actions.rs, which re-exports it) go by for what each may do and how it's said to be from.

/// Who's asking.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum From {
    /// A window on this device: you, at this Mac.
    Here,
    /// A linked device, whose request peers.rs has let through (`api::reach`); or the engine's
    /// `--snapshot`, which like a device isn't you at a window: what it sends claims nothing of
    /// yours, since an agent on another Mac may have asked it, and nothing is left for someone
    /// here to finish.
    Device,
    /// A linked phone or tablet, which only watches (`Linked::watches`): it runs no agents, so
    /// what it sends is yours, as a window's is; and a read that one of another Mac's windows asks
    /// for, or a call one makes (`asked_by_window`), yours too. Otherwise as a device: nothing is
    /// left for someone here to finish.
    Phone,
    /// The `codealong` command on this device, where an agent may have typed it: with the key
    /// of the session that ran it, when the command found one. It gets what a window has less
    /// what is its user's alone to do (each request's `command`), and what it sends says it's
    /// an agent's.
    Command(Option<String>),
}
