//! What was said in its sessions, for search and analytics. Asked by search.rs, turns.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use std::path::PathBuf;

use super::{Base, Said};
use crate::config::AccountCfg;

/// What was said in its sessions, for search and analytics.
pub trait Search: Base {
    /// An account's session records that are files of lines, each with its session's key and
    /// when it last wrote: search reads them whole once, then on from where it stopped.
    fn search_files(&self, _account: &AccountCfg, _since: i64) -> Vec<(PathBuf, String, i64)> {
        Vec::new()
    }

    /// The prose on one line of such a record, if it has any: when, whether it's yours, and
    /// the text. Tool calls and their output stay out: they're most of a record and would match
    /// nearly anything, so a line that can hold no prose is passed over before it's parsed.
    fn prose(&self, _line: &[u8]) -> Option<(i64, bool, String)> {
        None
    }

    /// Its records of what came in to each session, for turns.rs: files of lines that only
    /// grow, written since `since`, each with its session's key. The ones search reads, unless
    /// the harness keeps some of its sessions' records where search doesn't look.
    fn turn_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String)> {
        self.search_files(account, since).into_iter().map(|(path, key, _)| (path, key)).collect()
    }

    /// What one line of a record `turn_files` lists says came in to its session from outside
    /// its agent, and who from, for turns.rs; `state` carries what earlier lines said (what the
    /// agent last said, a stop, a turn under way) from line to line and from one read to the
    /// next. Without a reader of its own a harness is read through its `prose`, where the line
    /// Codealong leads a message with tells an agent's and its own from yours
    /// (`turns::from_prose`).
    fn turn_step(&self, line: &[u8], state: &mut crate::turns::State) -> Option<crate::turns::Came> {
        let (at, you, text) = self.prose(line)?;
        crate::turns::from_prose(state, at, you, &text)
    }

    /// What was said, in sessions active since `since`, in the messages written after
    /// `after`, where the harness keeps them in a database rather than files.
    fn said(&self, _account: &AccountCfg, _since: i64, _after: i64) -> Vec<Said> {
        Vec::new()
    }

    /// What was said in the messages written after `after`, each message once, for turns.rs:
    /// `said` over every session, unless the harness keeps a message in more than one place (a
    /// fork's copies), where it's the session's that had it first.
    fn said_once(&self, account: &AccountCfg, after: i64) -> Vec<Said> {
        self.said(account, 0, after)
    }
}
