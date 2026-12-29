//! Whether an account's provider may train its models on what the account sends, and its local
//! privacy settings (error reporting, feedback, telemetry, sharing, update checks), as the board
//! shows them: the engine's training.rs reads them and fixes them.

use serde::{Deserialize, Serialize};

use crate::config_types::{AccountCfg, PrivacyLevel};
use codealong_sys::util::now_ms;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts-bindings", ts(rename = "TrainingState"))]
#[serde(rename_all = "lowercase")]
pub enum State {
    /// The setting is on (data may be shared/trained on/reported).
    On,
    /// It is off, or the plan/terms guarantee it is off.
    Off,
    /// The account hasn't chosen yet; turning it off now settles it.
    Unset,
    /// Codealong can't tell: `note` says why.
    Unknown,
}

/// One privacy setting checked for an account (cloud model training or a local harness setting).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PrivacyCheck {
    /// Stable identifier within an account (`training`, `error-reporting`, `feedback-survey`, …).
    pub id: String,
    /// Plain-word label shown in Settings and the status-bar popover.
    pub label: String,
    /// Lowest `PrivacyLevel` at which this check must be `State::Off`.
    pub level: PrivacyLevel,
    pub state: State,
    /// Why it stands where it does and where the setting lives.
    pub note: String,
    /// Notable side effect of turning this setting off (e.g. Claude `DISABLE_TELEMETRY` disabling
    /// Remote Control and live feature flags).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub side_effect: Option<String>,
    /// True when Codealong can fix this setting itself.
    #[serde(default)]
    pub can_fix: bool,
    /// Optional provider page where a person can change it by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub url: Option<String>,
    /// True for local file/env checks (fast, offline); false for cloud provider checks.
    #[serde(default)]
    pub local: bool,
}

impl PrivacyCheck {
    pub fn new(id: impl Into<String>, label: impl Into<String>, level: PrivacyLevel, state: State, note: impl Into<String>) -> PrivacyCheck {
        PrivacyCheck {
            id: id.into(),
            label: label.into(),
            level,
            state,
            note: note.into(),
            side_effect: None,
            can_fix: false,
            url: None,
            local: false,
        }
    }

    pub fn local(self) -> PrivacyCheck {
        PrivacyCheck { local: true, ..self }
    }

    pub fn fixable(self) -> PrivacyCheck {
        PrivacyCheck { can_fix: true, ..self }
    }

    pub fn at(self, url: impl Into<String>) -> PrivacyCheck {
        PrivacyCheck { url: Some(url.into()), ..self }
    }

    pub fn side_effect(self, text: impl Into<String>) -> PrivacyCheck {
        PrivacyCheck { side_effect: Some(text.into()), ..self }
    }

    /// Whether this check is required by `effective` and currently failing (`On` or `Unset`).
    pub fn fails_at(&self, effective: PrivacyLevel) -> bool {
        effective != PrivacyLevel::Off && self.level <= effective && matches!(self.state, State::On | State::Unset)
    }
}

/// Where one account's privacy settings stand, for the board.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Training {
    pub account: String,
    /// Cloud model-training setting's own state (also represented as the `training` entry in
    /// `checks`).
    pub state: State,
    /// Why, in words: what the setting is called and where it is, or why the plan is never
    /// trained on, or why it couldn't be read.
    pub note: String,
    /// Codealong can turn training off itself (`Adapter::stop_training`).
    pub can_stop: bool,
    /// The provider's page where a person changes it by hand.
    pub url: Option<String>,
    /// When the cloud setting was read. A read that couldn't tell keeps the last answer that
    /// could, and its time, with why in `stale`.
    pub as_of: Option<i64>,
    /// Why the latest cloud read couldn't tell, when this is an older answer kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
    /// Effective privacy level applied to this account (`[privacy] level` or its boundary's).
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub level: PrivacyLevel,
    /// Name of the boundary overriding `level`, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub boundary: Option<String>,
    /// All privacy checks for this account (cloud model training + local harness settings).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub checks: Vec<PrivacyCheck>,
    /// True only on the return value of `fix_privacy` / `stop_training` when Codealong asked the
    /// provider to turn training off and the follow-up read returned `State::Unknown` (so the UI
    /// reports an unverified turn-off rather than silently treating `unknown` as success).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub stop_unverified: bool,
}

impl Training {
    pub fn new(account: &AccountCfg, state: State, note: impl Into<String>) -> Training {
        Training {
            account: account.name.clone(),
            state,
            note: note.into(),
            can_stop: false,
            url: None,
            as_of: Some(now_ms()),
            stale: None,
            level: PrivacyLevel::default(),
            boundary: None,
            checks: Vec::new(),
            stop_unverified: false,
        }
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
