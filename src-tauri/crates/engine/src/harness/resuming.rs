//! Going on with a session that isn't running, or whose turn a lost connection ended. Asked by
//! start.rs `resume`, engine/open.rs, hibernate.rs, reconnect.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::{Base, StartAsk};
use crate::config::AccountCfg;
use crate::model::Session;

/// Going on with a session that isn't running, or whose turn a lost connection ended.
pub trait Resuming: Base {
    /// What a new terminal types to go on with a session that isn't running (`start::resume`),
    /// on the prompt, model and effort `ask` has where there are any, and the environment that
    /// carries the prompt: typed through the shell, as a new session's is, so no quoting of
    /// yours can break the command. `ask.session_id` is the session's own.
    fn resume(&self, _account: &AccountCfg, _session: &Session, _ask: &StartAsk) -> Result<(String, Vec<(String, String)>)> {
        bail!("{} can't go on with a session from a prompt.", self.harness().word())
    }

    /// What a new terminal types to open a session that isn't running, as a click on it does:
    /// the command that resumes it (`Session::resume_command`), which its header shows and its
    /// menu copies for you to run yourself, unless the harness opens it otherwise when Codealong
    /// does.
    fn resume_typed(&self, _account: &AccountCfg, session: &Session) -> Option<String> {
        session.resume_command.clone()
    }

    /// The modes a session of `account`'s can go on in at its command line, in a terminal or under
    /// its background service, where its flags name one (`StartAsk::mode`), and the one it goes on
    /// in without. None where Codealong asks for none, or where the account's own command already
    /// says one.
    fn resume_modes(&self, _account: &AccountCfg) -> Option<codealong_peer::api::ResumeModes> {
        None
    }

    /// Extra environment variables for `resume_typed` when Codealong opens a stopped session in a
    /// terminal (`engine/open.rs`), e.g. suppressing Claude Code's account-mismatch dialog on a
    /// session Codealong moved from another account.
    fn resume_env(&self, _account: &AccountCfg, _session: &Session) -> Vec<(String, String)> {
        Vec::new()
    }

    /// Of the places its accounts start sessions in, the ones a session of its that isn't
    /// running can go on in (`start::resume`): a terminal, where `resume` says what to type
    /// (Background then a terminal behind your windows, or the background service where there's
    /// one: `resume_in_background`), its app (`app_way`), and Codealong, whose adapter loads a
    /// session by its ID (acp.rs).
    fn resumes_in(&self, _place: crate::start::Place) -> bool {
        false
    }

    /// The way its app goes on with a session that isn't running (`resumes_in` its app): the app
    /// opens it, and takes the prompt the way it takes one, when there is one.
    fn app_way(&self) -> Option<super::sending::Route> {
        None
    }

    /// Where its sessions' requests go, as `host:port`: a session whose turn a lost connection
    /// ended (`Session::connection_lost`) is told to carry on once this can be reached
    /// (reconnect.rs). None where its sessions are never marked so.
    fn api_address(&self) -> Option<&'static str> {
        None
    }
}
