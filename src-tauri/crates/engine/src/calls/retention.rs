//! What only your user may say of how long conversations are kept (`[sessions]
//! keep_conversations`, retention.rs): calls.rs `save_config` and `save_config_text` refuse an
//! agent's change to it, and `keep_conversations`, your click in Settings, is the one that agrees to
//! it, once it has shown what goes: a save of days it hasn't shown is turned back here, whatever the
//! window made of them.

use super::archive_checks::check_archive_policy_change;
use super::{app_only, user_only, words, Ctx};
use crate::config::{self, support_dir, Config};
use crate::retention;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const REFUSED: &str = "Only your user can change how long conversations are kept: in Settings › Automation, which shows what would be deleted.";

/// Refuses an agent's save of settings (`save_config`, `save_config_text`) that would change what's
/// only your user's to say: transcript archiving, and how long conversations are kept.
pub(super) fn check_settings_change(c: &Ctx, current: &Config, next: &Config) -> Result<(), String> {
    check_archive_policy_change(c, current, next)?;
    check_change(c, current, next)
}

/// Refuses an agent's save of settings that would keep conversations for other days than now.
pub(super) fn check_change(c: &Ctx, current: &Config, next: &Config) -> Result<(), String> {
    let days = |cfg: &Config| (cfg.sessions.keep_conversations, cfg.sessions.keep_conversations_for.clone());
    if days(current) != days(next) { user_only(c, REFUSED) } else { Ok(()) }
}

/// What Settings asks about keeping conversations for some days.
#[derive(Deserialize, Clone, Debug)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum KeepAsk {
    /// Which accounts' days you haven't agreed to.
    Check,
    /// What they would delete now, by account, deleting none.
    Plan,
    /// Keep them that long from now on. `shown` is the days of each account whose plan you clicked
    /// on; where another's need it too, nothing is saved and `KeepAnswer::to_show` names it.
    Save { shown: BTreeMap<String, u32> },
}

#[derive(Serialize, Clone, Debug, Default)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct KeepAnswer {
    /// The accounts whose days delete nothing until you've been shown what they would.
    pub to_show: Vec<String>,
    pub plan: Vec<retention::AccountPlan>,
}

pub(super) fn keep(c: &Ctx, days: u32, days_for: BTreeMap<String, u32>, ask: KeepAsk) -> Result<KeepAnswer, String> {
    let current = config::current().map_err(words)?;
    let mut cfg = (*current).clone();
    (cfg.sessions.keep_conversations, cfg.sessions.keep_conversations_for) = (days, days_for);
    config::check_keep_conversations(&cfg)?;
    let to_show = |days: BTreeMap<String, u32>| KeepAnswer { to_show: days.into_keys().collect(), ..KeepAnswer::default() };
    let shown = match ask {
        KeepAsk::Check => return retention::unagreed(&support_dir(), &cfg.sessions, &cfg.accounts).map(to_show).map_err(words),
        KeepAsk::Plan => {
            let (board, archived) = c.engine.snapshot();
            let plan = retention::plan(&cfg.sessions, &cfg, &board, &archived, crate::util::now_ms()).map_err(words)?;
            return Ok(KeepAnswer { plan, ..KeepAnswer::default() });
        }
        KeepAsk::Save { shown } => shown,
    };
    app_only(c, REFUSED)?;
    let unseen = retention::to_show(&support_dir(), &current.sessions, &cfg.sessions, &cfg.accounts, &shown).map_err(words)?;
    if !unseen.is_empty() {
        return Ok(to_show(unseen));
    }
    retention::agree(&support_dir(), &cfg.sessions, &cfg.accounts, &shown).map_err(words)?;
    c.engine.save_config(&cfg).map_err(words)?;
    Ok(KeepAnswer::default())
}
