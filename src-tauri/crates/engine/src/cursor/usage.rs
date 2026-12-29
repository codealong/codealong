//! Cursor privacy mode and plan usage readings.

use super::*;
use super::{app_db, auth, Cursor};
use crate::harness::Accounts as _;
use crate::config::AccountCfg;
use crate::util::file_name;

/* ---- Privacy Mode ---- */

/// Where a person changes it by hand.
pub(super) const PRIVACY_PAGE: &str = "https://cursor.com/dashboard?tab=settings&openPrivacy=true";
/// Privacy Mode as the Settings picker sets it: not trained on, though code may be kept for
/// features that need it (Background Agents). `PRIVACY_MODE_NO_STORAGE` (Legacy) is offered only
/// to accounts already on it.
pub(super) const NO_TRAINING: &str = "PRIVACY_MODE_NO_TRAINING";

/// Where the account stands from `GetUserPrivacyMode`'s answer: `privacyMode`, and
/// `isEnforcedByTeam` when a team sets it. Fields at their defaults are left out.
pub(super) fn privacy_training(account: &AccountCfg, v: &Value) -> crate::training::Training {
    use crate::training::{State, Training};
    let team = v.get("isEnforcedByTeam").and_then(Value::as_bool).unwrap_or(false);
    let reading = match v.get("privacyMode").and_then(Value::as_str).unwrap_or("PRIVACY_MODE_UNSPECIFIED") {
        "PRIVACY_MODE_NO_TRAINING" => Training::new(account, State::Off, "Privacy Mode is on: Cursor doesn't train on your code."),
        "PRIVACY_MODE_NO_STORAGE" => Training::new(account, State::Off, "Privacy Mode (Legacy) is on: Cursor doesn't train on or keep your code."),
        "PRIVACY_MODE_USAGE_DATA_TRAINING_ALLOWED" => Training::new(account, State::On, "Share Data is on: Cursor keeps and trains on your prompts, edits and usage.").stoppable(),
        "PRIVACY_MODE_USAGE_CODEBASE_TRAINING_ALLOWED" => Training::new(account, State::On, "Share Data is on: Cursor keeps and trains on your prompts, edits, usage and codebase.").stoppable(),
        _ => Training::new(account, State::Unset, "Cursor has no Privacy Mode set for this account. Turning training off sets it.").stoppable(),
    }
    .at(PRIVACY_PAGE);
    if team {
        // A team's setting can't be changed from a member's account.
        return Training { can_stop: false, note: format!("{} Your team sets it.", reading.note), ..reading };
    }
    reading
}

pub(super) fn read_privacy(account: &AccountCfg) -> crate::training::Training {
    use crate::training::Training;
    match auth::call_dashboard(&account.home_path(), "GetUserPrivacyMode", &serde_json::json!({})) {
        Ok(reply) => privacy_training(account, &reply.value),
        Err(auth::TokenErr::Missing { app_encrypted: true }) => Training::unknown(account, format!("Cursor encrypts its app sign-in. Run {} so Codealong can check Privacy Mode.", code(&format!("{} login", cli_command(account))))).at(PRIVACY_PAGE),
        Err(auth::TokenErr::Missing { app_encrypted: false }) => Training::unknown(account, "Not signed in to Cursor.").at(PRIVACY_PAGE),
        Err(auth::TokenErr::Api(why)) => Training::unknown(account, format!("Couldn't read its Privacy Mode: {why}.")).at(PRIVACY_PAGE),
    }
}

pub(super) fn stop_privacy(account: &AccountCfg) -> anyhow::Result<()> {
    auth::call_dashboard(&account.home_path(), "SetUserPrivacyMode", &serde_json::json!({ "privacyMode": NO_TRAINING })).map_err(|e| match e {
        auth::TokenErr::Missing { app_encrypted: true } => anyhow::anyhow!("Cursor encrypts its app sign-in. Run {} first.", code(&format!("{} login", cli_command(account)))),
        auth::TokenErr::Missing { app_encrypted: false } => anyhow::anyhow!("{} isn't signed in to Cursor.", account.name),
        auth::TokenErr::Api(why) => anyhow::anyhow!("Couldn't turn on Privacy Mode for {}: {why}.", account.name),
    })?;
    Ok(())
}

/* ---- Plan usage ---- */

/// The account's usage this billing period, as Cursor's Settings and the usage line under its
/// chat box read it (3.22.7): `GetCurrentPeriodUsage` on the same API, asked `{}`, and the
/// plan's name from `GetPlanInfo` (`planInfo.planName`, `Pro+`). Blocks for a second or so;
/// call it off the engine thread.
pub(super) fn read_usage(account: &AccountCfg, now: i64) -> crate::model::Usage {
    use crate::harness::Accounts as _;
    let home = account.home_path();
    read_usage_with(
        account,
        now,
        || auth::call_dashboard(&home, "GetCurrentPeriodUsage", &serde_json::json!({})),
        |token| auth::dashboard(token, "GetPlanInfo", &serde_json::json!({})),
        || {
            let user_home = crate::util::home();
            Cursor.missing_cli(account, &user_home).is_none() && Cursor.cli_unavailable(account, &user_home).is_none()
        },
        || super::app_email(&home),
    )
}

pub(super) fn read_usage_with(
    account: &AccountCfg,
    now: i64,
    usage_call: impl FnOnce() -> Result<auth::DashboardReply, auth::TokenErr>,
    plan_call: impl FnOnce(&str) -> Result<Value, String>,
    has_cli: impl FnOnce() -> bool,
    app_email: impl FnOnce() -> Option<String>,
) -> crate::model::Usage {
    let mut u = crate::model::Usage { loading: false, ..crate::usage::loading(account) };
    match usage_call() {
        Ok(reply) => {
            u.as_of = Some(now);
            u.meters = usage_meters(&reply.value, usage_display(&account.home_path()));
            if u.meters.is_empty() {
                u.error = Some("Cursor reports no usage limits for this plan.".to_string());
            }
            // Only the name, which nothing waits on: a plan read that fails leaves it out.
            u.plan = plan_call(&reply.token).ok().and_then(|p| p.pointer("/planInfo/planName")?.as_str().map(str::to_string)).filter(|n| !n.is_empty());
            // Only attribute the desktop app's cached email when the dashboard actually accepted
            // the app's own plaintext token, not after falling back to a CLI token.
            if reply.source == auth::TokenSource::App {
                u.signed_in_as = app_email().map(|email| crate::model::SignedInAs { email: Some(email), ..Default::default() });
            }
        }
        Err(auth::TokenErr::Missing { app_encrypted }) => {
            if app_encrypted && !has_cli() {
                u.no_limits = true;
                u.error = Some("Cursor encrypts its app sign-in. Install cursor-agent and run `cursor-agent login` so Codealong can read usage.".to_string());
            } else {
                u.needs_sign_in = true;
                u.error = Some(if app_encrypted {
                    format!("Cursor encrypts its app sign-in: run {} to sign in", code(&format!("{} login", cli_command(account))))
                } else {
                    "Not signed in to Cursor".to_string()
                });
            }
        }
        Err(auth::TokenErr::Api(why)) => {
            u.needs_sign_in = why == auth::EXPIRED;
            u.error = Some(format!("Couldn't read usage: {why}"));
        }
    }
    u
}

/// How Cursor shows an account's usage, as its Settings decides it (3.22.7's `usageDisplay`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum UsageDisplay {
    /// One limit for everything the plan includes, the share of each kind of model beneath it.
    Total,
    /// A plan that spills over (Pro+ here): a limit for Cursor's own models, and one for the
    /// models you name, which a Cursor model's use spills into past its own.
    Split,
    /// The Express plan: only Cursor's own models.
    CursorModelsOnly,
}

/// The display the app's settings give the signed-in account: `membershipType` `express` is
/// Cursor's models only; `hasTieredSelfServeTeamSpillover`, or `hasAutoSpillover` on a plan other
/// than Enterprise, is split; anything else, and an account without the app's settings, total.
pub(super) fn usage_display(home: &Path) -> UsageDisplay {
    let Some(db) = app_db(home).and_then(|p| crate::harness::open_database(&p)) else { return UsageDisplay::Total };
    let got = db.query_row(
        "SELECT json_extract(t, '$.membershipType'), json_extract(t, '$.hasAutoSpillover'), json_extract(t, '$.hasTieredSelfServeTeamSpillover') \
         FROM (SELECT CAST(value AS TEXT) AS t FROM ItemTable WHERE key = ?1)",
        [APPLICATION_USER],
        |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<i64>>(1)?, r.get::<_, Option<i64>>(2)?)),
    );
    let Ok((membership, auto, tiered)) = got else { return UsageDisplay::Total };
    display_of(membership.as_deref(), auto == Some(1), tiered == Some(1))
}

pub(super) fn display_of(membership: Option<&str>, auto_spillover: bool, tiered_spillover: bool) -> UsageDisplay {
    match membership {
        Some("express") => UsageDisplay::CursorModelsOnly,
        _ if tiered_spillover || (auto_spillover && membership != Some("enterprise")) => UsageDisplay::Split,
        _ => UsageDisplay::Total,
    }
}

/// A meter for each limit in `GetCurrentPeriodUsage`'s answer as Cursor shows it (`display`):
/// `{billingCycleStart, billingCycleEnd, planUsage, spendLimitUsage…}`, times as strings of epoch
/// milliseconds, spends in cents, percents out of 100. Split, Cursor Models (Auto, Composer and
/// its own Grok) are `autoPercentUsed` and Other Models, the ones you name, `apiPercentUsed`,
/// as the usage line under its chat box says them; Express has the first alone. Total is
/// `totalPercentUsed`, as Settings shows it, else what's spent of what the plan includes
/// (`includedSpend` of `limit`). On-demand spend past the plan counts against a limit of its own
/// once you set one (`spendLimitUsage.individualLimit`). Each resets as the billing cycle ends.
pub(super) fn usage_meters(v: &Value, display: UsageDisplay) -> Vec<crate::model::Meter> {
    let Some(plan) = v.get("planUsage") else { return Vec::new() };
    let resets_at = v.get("billingCycleEnd").and_then(|e| e.as_str().and_then(|s| s.parse().ok()).or_else(|| e.as_i64()));
    let meter = |key: &str, label: &str, window: &str, percent: f64, model: Option<&str>| crate::model::Meter {
        key: key.to_string(),
        label: label.to_string(),
        window: window.to_string(),
        percent: percent.clamp(0.0, 100.0),
        resets_at,
        severity: crate::usage::severity(None, percent),
        model: model.map(str::to_string),
    };
    let number = |v: &Value, key: &str| v.get(key).and_then(Value::as_f64);
    let mut out = Vec::new();
    let cursor_models = || meter("model:Cursor", "Cursor", "Monthly, Cursor models (Auto, Composer and Cursor Grok)", number(plan, "autoPercentUsed").unwrap_or(0.0), Some("Cursor"));
    match display {
        UsageDisplay::Split => {
            out.push(cursor_models());
            out.push(meter("model:Other", "Other", "Monthly, other models", number(plan, "apiPercentUsed").unwrap_or(0.0), Some("Other")));
        }
        UsageDisplay::CursorModelsOnly => out.push(cursor_models()),
        UsageDisplay::Total => {
            let limit = number(plan, "limit").unwrap_or(0.0);
            let spent = (limit > 0.0).then(|| number(plan, "includedSpend").unwrap_or(0.0) / limit * 100.0);
            out.extend(number(plan, "totalPercentUsed").or(spent).map(|p| meter("month", "Month", "Monthly, included usage", p, None)));
        }
    }
    if let Some(spend) = v.get("spendLimitUsage").filter(|s| number(s, "individualLimit").is_some_and(|l| l > 0.0)) {
        let (used, limit) = (number(spend, "individualUsed").unwrap_or(0.0), number(spend, "individualLimit").unwrap_or(0.0));
        out.push(meter("spend", "On-demand", "On-demand spend", used / limit * 100.0, None));
    }
    out
}

impl crate::harness::Limits for Cursor {
    /// Usage is asked of Cursor's servers with the app's sign-in or the command line's (`auth.json`
    /// or the OS secret store).
    fn no_limits(&self, account: &AccountCfg) -> Option<&'static str> {
        (!self.polls_usage(account)).then_some("Codealong reads Cursor's usage with Cursor's sign-in, which this account doesn't have.")
    }

    fn polls_usage(&self, account: &AccountCfg) -> bool {
        let home = account.home_path();
        app_db(&home).is_some_and(|db| db.is_file())
            || auth::auth_file_paths(&home).iter().any(|p| p.is_file())
            || (file_name(&home) == ".cursor" && self.missing_cli(account, &crate::util::home()).is_none())
    }

    fn read_usage(&self, account: &AccountCfg, now: i64) -> crate::model::Usage {
        read_usage(account, now)
    }
}

impl crate::harness::Training for Cursor {
    fn training_label(&self) -> &'static str {
        "Privacy Mode"
    }

    /// Privacy Mode, in the account's settings on Cursor's servers.
    fn training(&self, account: &AccountCfg) -> crate::training::Training {
        read_privacy(account)
    }

    /// Turns Privacy Mode on, as Cursor's Settings does.
    fn stop_training(&self, account: &AccountCfg) -> anyhow::Result<()> {
        stop_privacy(account)
    }

    fn local_privacy(&self, account: &AccountCfg, _shell: &crate::training::ShellEnv) -> Vec<crate::training::PrivacyCheck> {
        super::privacy::read_local(account)
    }

    fn fix_local_privacy(&self, account: &AccountCfg, level: crate::config::PrivacyLevel) -> anyhow::Result<()> {
        super::privacy::fix_local(account, level)
    }

    fn privacy_paths(&self, account: &AccountCfg) -> Vec<std::path::PathBuf> {
        super::privacy::paths(account)
    }
}

