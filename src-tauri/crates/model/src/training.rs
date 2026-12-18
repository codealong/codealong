//! Whether an account's provider may train its models on what the account sends, as the board
//! shows it: the engine's training.rs reads it and turns it off.

use serde::{Deserialize, Serialize};

use crate::config_types::AccountCfg;
use codealong_sys::util::now_ms;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TrainingState"))]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The provider may train on what the account sends.
    On,
    /// It may not: the setting is off, or the plan is one the provider never trains on.
    Off,
    /// The account hasn't been asked yet, so nothing is chosen: the provider asks the next time
    /// it's used, and turning it off now settles it.
    Unset,
    /// Codealong can't tell: `note` says why.
    Unknown,
}

/// Where one account stands, for the board.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Training {
    pub account: String,
    pub state: State,
    /// Why, in words: what the setting is called and where it is, or why the plan is never
    /// trained on, or why it couldn't be read.
    pub note: String,
    /// Codealong can turn training off itself (`Adapter::stop_training`).
    pub can_stop: bool,
    /// The provider's page where a person changes it by hand.
    pub url: Option<String>,
    /// When it was read. A read that couldn't tell keeps the last answer that could, and its
    /// time, with why in `stale`.
    pub as_of: Option<i64>,
    /// Why the latest read couldn't tell, when this is an older answer kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
}

impl Training {
    pub fn new(account: &AccountCfg, state: State, note: impl Into<String>) -> Training {
        Training { account: account.name.clone(), state, note: note.into(), can_stop: false, url: None, as_of: Some(now_ms()), stale: None }
    }

    pub fn unknown(account: &AccountCfg, note: impl Into<String>) -> Training {
        Training { as_of: None, ..Training::new(account, State::Unknown, note) }
    }

    pub fn at(self, url: &str) -> Training {
        Training { url: Some(url.to_string()), ..self }
    }

    pub fn stoppable(self) -> Training {
        Training { can_stop: true, ..self }
    }
}
