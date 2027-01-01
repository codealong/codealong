//! An account's plan limits: its usage, and the resets its provider grants. Asked by usage.rs,
//! engine/polls.rs, engine/publish.rs, resets.rs.
//!
//! A capability of every harness's adapter (`Adapter` extends it).

use anyhow::{bail, Result};

use super::Base;
use crate::config::AccountCfg;
use crate::model::{Harness, Usage};

/// An account's plan limits: its usage, and the resets its provider grants.
pub trait Limits: Base {
    /// Why an account has no plan limits to show, when it keeps none Codealong can read.
    fn no_limits(&self, _account: &AccountCfg) -> Option<&'static str> {
        None
    }

    /// Whether an account's plan usage is somewhere slow to ask (`read_usage`), which the
    /// engine asks every couple of minutes off its thread. Usage that comes with the sessions
    /// is the reader's to say (`Reader::usage`).
    fn polls_usage(&self, _account: &AccountCfg) -> bool {
        false
    }

    /// Reads an account's plan usage where `polls_usage` says it is. It can take seconds.
    fn read_usage(&self, account: &AccountCfg, _now: i64) -> Usage {
        loading(account)
    }

    /// The limit resets the account holds, as its provider says now (resets.rs). It can take
    /// seconds.
    fn resets(&self, account: &AccountCfg) -> crate::resets::Resets {
        crate::resets::Resets::none(account, format!("Codealong can't read {}'s limit resets.", self.harness().word()))
    }

    /// Uses one of the account's resets, `credit` when it names one, where `resets` says
    /// Codealong can.
    fn use_reset(&self, account: &AccountCfg, _credit: Option<&str>) -> Result<Outcome> {
        bail!("Codealong can't use {}'s limit resets.", account.name)
    }
}

/// What the provider said to a use.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// One was spent and the limits it covers were reset.
    Reset,
    /// No limit was far enough along to reset, and nothing was spent.
    NothingToReset,
    /// The account had none left.
    NoCredit,
    /// The same attempt had already gone through.
    AlreadyRedeemed,
}

pub fn loading(account: &AccountCfg) -> Usage {
    Usage {
        account: account.name.clone(),
        harness: Harness::from_config(&account.harness),
        plan: None,
        meters: Vec::new(),
        as_of: None,
        error: None,
        needs_sign_in: false,
        loading: true,
        no_limits: false,
        preferred: false,
        rate_limited: false,
        extra_usable: None,
        signed_in_as: None,
    }
}
