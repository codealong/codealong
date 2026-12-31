//! What only your user may say of how long conversations are kept (`[sessions]
//! keep_conversations`, retention.rs): calls.rs `save_config` and `save_config_text` refuse an
//! agent's change to it, and `keep_conversations`, your click in Settings once it has shown what
//! goes, is the one that agrees to it.

use super::archive_checks::check_archive_policy_change;
use super::{app_only, user_only, words, Ctx};
use crate::config::{self, Config};
use crate::retention;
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

pub(super) fn keep(c: &Ctx, days: u32, days_for: BTreeMap<String, u32>, dry_run: bool) -> Result<Vec<retention::AccountPlan>, String> {
    let mut cfg = (*config::current().map_err(words)?).clone();
    (cfg.sessions.keep_conversations, cfg.sessions.keep_conversations_for) = (days, days_for);
    config::check_keep_conversations(&cfg)?;
    if dry_run {
        let (board, archived) = c.engine.snapshot();
        return retention::plan(&cfg.sessions, &cfg, &board, &archived, crate::util::now_ms()).map_err(words);
    }
    app_only(c, REFUSED)?;
    retention::agree(&cfg.sessions, &cfg.accounts).map_err(words)?;
    c.engine.save_config(&cfg).map_err(words)?;
    Ok(Vec::new())
}
