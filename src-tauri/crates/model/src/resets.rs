//! The limit resets an account holds, and what using one did, as the board and the windows show
//! them: the engine's resets.rs reads them and uses one.

use serde::{Deserialize, Serialize};

use crate::config_types::AccountCfg;

/// The resets one account holds, for the board.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Resets {
    pub account: String,
    /// How many it holds. The provider may list fewer of them in `credits`.
    pub available: u32,
    /// The ones listed, the first to expire first.
    pub credits: Vec<ResetCredit>,
    /// Codealong can use one itself (`Adapter::use_reset`).
    pub can_use: bool,
    /// Why there's nothing to show: the harness grants none Codealong can read, or the read
    /// failed, in words.
    pub note: Option<String>,
    /// When it was read; none when it couldn't be. A read that couldn't tell keeps the last
    /// answer that could, and its time, with why in `stale`.
    pub as_of: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stale: Option<String>,
    /// When Codealong uses the first to expire by itself, shortly before it's lost (the engine's
    /// expiring.rs); none when it won't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uses_at: Option<i64>,
    /// You said to let the first to expire go unused.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts-bindings", ts(optional, as = "Option<bool>"))]
    pub let_expire: bool,
    /// The last one Codealong used by itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub used: Option<UsedByItself>,
}

/// A reset Codealong used by itself before it expired.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UsedByItself {
    /// The credit's id.
    pub credit: String,
    pub title: Option<String>,
    pub at: i64,
}

/// One reset, as its provider describes it.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResetCredit {
    /// The provider's own id for it, which using one can name.
    pub id: String,
    /// `Full reset`.
    pub title: Option<String>,
    /// Why it was granted, in the provider's words.
    pub description: Option<String>,
    pub granted_at: Option<i64>,
    /// When it can no longer be used; none when it doesn't expire.
    pub expires_at: Option<i64>,
}

/// How using one went, in words for the window's toast.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ResetUsed {
    pub account: String,
    /// A reset was spent and the limits are back to empty.
    pub reset: bool,
    pub message: String,
    /// What the account holds after, read again.
    pub after: Resets,
}

impl Resets {
    /// An account read just now.
    pub fn held(account: &AccountCfg, credits: Vec<ResetCredit>, available: u32, now: i64) -> Resets {
        let mut credits = credits;
        credits.sort_by_key(|c| c.expires_at.unwrap_or(i64::MAX));
        Resets { account: account.name.clone(), available: available.max(credits.len() as u32), credits, can_use: true, note: None, as_of: Some(now), stale: None, uses_at: None, let_expire: false, used: None }
    }

    /// An account with nothing Codealong can read, and why.
    pub fn none(account: &AccountCfg, note: impl Into<String>) -> Resets {
        Resets { account: account.name.clone(), available: 0, credits: Vec::new(), can_use: false, note: Some(note.into()), as_of: None, stale: None, uses_at: None, let_expire: false, used: None }
    }

    /// An account whose harness grants them, whose read failed, and why: it keeps the last read
    /// that worked.
    pub fn failed(account: &AccountCfg, why: impl Into<String>) -> Resets {
        Resets { can_use: true, ..Resets::none(account, why) }
    }
}
