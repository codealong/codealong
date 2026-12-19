//! Questions a session's agent asks without waiting on them, which your next message answers.
//! Asked by actions/aside.rs, acp_answers.rs and the reader that shows them.
//!
//! A capability an adapter has or hasn't: `Adapter::asks_aside` gives it where its agent asks so,
//! and a harness without it never does.

use std::path::PathBuf;

use anyhow::Result;

use super::{Ctx, Pending};
use crate::model::Session;

/// Questions a session's agent asks without waiting on them, which your next message answers.
pub trait AsksAside {
    /// The questions its agent asked without waiting on them that no message has answered, as
    /// the panel shows them (`asks_aside`). A session Codealong runs is answered from here, with
    /// the message `aside_reply` writes; one elsewhere says where (`Pending::cannot`).
    fn asked_aside(&self, ctx: &Ctx, session: &Session) -> Option<Pending>;

    /// Checked single-read version of `asked_aside`, distinguishing an open question (`Ok(Some)`),
    /// no open question (`Ok(None)`), and a temporarily missing/unreadable session record
    /// (`Err(AsideRecordUnavailable)`) without re-reading the record.
    fn asked_aside_checked(&self, ctx: &Ctx, session: &Session) -> Result<Option<Pending>> {
        Ok(self.asked_aside(ctx, session))
    }

    /// Whether `id` has the prefix/format of an async aside question owned by this harness.
    fn recognizes_aside_id(&self, id: &str) -> bool;

    /// The message that answers the questions asked aside `id` with `answers`, by question, or
    /// declines them (none); None when `id` names nothing asked aside.
    fn aside_reply(&self, ctx: &Ctx, session: &Session, id: &str, answers: Option<&serde_json::Value>) -> Option<Result<String>>;

    /// Resolved path to the session's record file backing `aside_reply`, resolved once BEFORE
    /// acquiring an RPC writer lock so pre-write guards can check file metadata/deltas in O(1)
    /// without walking session directories or reparsing full rollouts under the writer lock.
    fn aside_record_path(&self, ctx: &Ctx, session: &Session) -> Option<PathBuf>;
}
