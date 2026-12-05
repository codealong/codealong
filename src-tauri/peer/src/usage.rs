//! An account's plan usage, as every device sees it: its limits and how close each is (`Meter`),
//! what reading them came to (`Usage`), and who it's signed in as (`SignedInAs`). The engine reads
//! them (its usage.rs), the board carries them (model.rs re-exports them), and a device's feed sends
//! them to the devices it's linked with.

use serde::{Deserialize, Serialize};

use crate::model::Harness;

/// How close a limit is: the usage endpoint's own word, or ours from the percentage.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Normal,
    Warning,
    Critical,
}

/// One usage limit: the 5-hour session, the week, or a per-model week such as Fable's.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Meter {
    /// `session`, `week`, or `model:<name>`.
    pub key: String,
    /// Short, for the bar: `5h`, `Week`, `Fable`.
    pub label: String,
    /// Long, for the tooltip: `5-hour session`, `Weekly, Fable only`.
    pub window: String,
    pub percent: f64,
    pub resets_at: Option<i64>,
    pub severity: Severity,
    /// Set on a per-model limit: the family of models it's for, or several joined by ` & `
    /// (`Claude & GPT`), as a model's name has them.
    pub model: Option<String>,
}

/// An account's plan limits, in config order on the board.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub account: String,
    pub harness: Harness,
    /// `Max 20x`, `Pro`.
    pub plan: Option<String>,
    pub meters: Vec<Meter>,
    /// When the numbers were read: fetched (Claude), or reported by the last turn (Codex).
    pub as_of: Option<i64>,
    /// Why there are no numbers, in words.
    pub error: Option<String>,
    /// The fix for `error` is signing in again.
    pub needs_sign_in: bool,
    /// True until the first read finishes.
    pub loading: bool,
    /// Its harness keeps no limits Codealong can read, and `error` says why: not a read that
    /// failed, so the bar shows an icon rather than words. Absent from Macs of older builds.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub no_limits: bool,
    /// Its `preferred` setting: Auto starts it over accounts without one while it has room.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub preferred: bool,
    /// The usage endpoint asked us to slow down, so the bar says that rather than that it has
    /// no numbers. Absent from machines of older builds.
    #[serde(default)]
    #[cfg_attr(feature = "ts-bindings", ts(as = "Option<_>", optional))]
    pub rate_limited: bool,
    /// Its extra usage, as the usage read says, can carry a turn past the plan's limits: it's on,
    /// and nothing turns it off (no `disabled_reason`, such as `out_of_credits`). None where the
    /// read doesn't say. Absent from machines of older builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extra_usable: Option<bool>,
    /// Who it's signed in as, as its files say (the engine's signin.rs): what tells the same
    /// subscription on two machines from another, whatever each calls the account. None where its
    /// harness doesn't say, and from machines of older builds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub signed_in_as: Option<SignedInAs>,
}

impl Usage {
    /// Whether it says the account is signed in: it wants signing in, or says who it's signed in
    /// as or brings numbers, which only a sign-in does; None where it can't say (still reading, a
    /// harness with no limits to read, signed in or not). The windows' deviceAccounts.ts
    /// `signedIn` goes by the same rule.
    pub fn signed_in(&self) -> Option<bool> {
        if self.needs_sign_in {
            return Some(false);
        }
        let says_who = self.signed_in_as.as_ref().is_some_and(|w| w.email.is_some() || w.organization.is_some());
        (says_who || (!self.loading && self.error.is_none() && !self.meters.is_empty())).then_some(true)
    }
}

/// Who an account is signed in as: the person, and the provider's organization or workspace,
/// which tells a personal plan from a team's under the same email.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignedInAs {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub email: Option<String>,
    /// The provider's id for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub organization: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts-bindings", ts(optional))]
    pub organization_name: Option<String>,
}
