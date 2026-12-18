//! Which subscription an account is signed in to, as `account check`, boundary groups and
//! Settings have it: the engine's signin.rs reads it from the account's files and its provider.

use serde::{Deserialize, Serialize};

/// Where an account's sign-in stands, for `account check`, boundary groups and Settings.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub account: String,
    pub email: Option<String>,
    pub organization: Option<String>,
    pub organization_name: Option<String>,
    pub plan: Option<String>,
    pub commercial: bool,
    /// Read from the provider with the account's own sign-in; false when only its files answered.
    pub verified: bool,
    /// When the provider said it, or when the files were read.
    pub as_of: Option<i64>,
    /// Why it isn't verified, or why an older answer is kept, in words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl SignIn {
    /// Who it says, for your other devices; none when it says no one.
    pub fn signed_in_as(&self) -> Option<crate::core::SignedInAs> {
        let who = crate::core::SignedInAs { email: self.email.clone(), organization: self.organization.clone(), organization_name: self.organization_name.clone() };
        (who != crate::core::SignedInAs::default()).then_some(who)
    }

    /// The sign-in may be let into a boundary group: its provider says it's commercial.
    pub fn qualifies(&self) -> bool {
        self.commercial && self.verified
    }
}
