//! Which of an account's limits a session's model spends, and whether the account is near one:
//! what Auto picks an account by (the engine's start/auto.rs, which re-exports it), and what says
//! whether a session at a limit can go on (the board's overlays, exhausted.rs).

use crate::model::{Meter, Severity, Usage};

/// An account this close to any limit could stall a new session.
pub const NEAR_LIMIT: f64 = 90.0;

/// A limit with no room to start or move a session onto.
pub fn near(m: &Meter, cap: Option<u8>) -> bool {
    match cap {
        Some(c) => m.percent >= f64::from(c),
        None => m.severity == Severity::Critical || m.percent >= NEAR_LIMIT,
    }
}

/// Whether an account's meters say it's near a limit a session on `model` spends, against `cap`
/// (`NEAR_LIMIT` when None).
pub fn near_limit(u: &Usage, model: Option<&str>, cap: Option<u8>) -> bool {
    u.meters.iter().any(|m| spends(model, m.model.as_deref(), &u.meters) && near(m, cap))
}

/// The families of models with weekly limits of their own on Claude plans.
pub const FAMILIES: [&str; 4] = ["fable", "opus", "sonnet", "haiku"];

/// The families a limit for `limit_model` is for: one, or several joined by ` & ` as
/// Antigravity's `Claude & GPT` is, lowercased.
fn families_of(limit_model: &str) -> impl Iterator<Item = String> + '_ {
    limit_model.split(" & ").map(|f| f.trim().to_lowercase()).filter(|f| !f.is_empty())
}

/// Whether a session on `model` spends a limit for `limit_model` (None: every model), one of an
/// account's `meters`: the model's name has one of the limit's families. A model whose name has
/// none of Claude's families nor any the account's limits are for could be any of them, so it
/// spends every limit. `src/start/auto.ts`'s `metersFor` has the same rule, for the
/// meters beside an account.
pub fn spends(model: Option<&str>, limit_model: Option<&str>, meters: &[Meter]) -> bool {
    let m = model.unwrap_or("").to_lowercase();
    let Some(limit) = limit_model else { return true };
    if families_of(limit).any(|f| m.contains(&f)) {
        return true;
    }
    let named = FAMILIES.iter().any(|f| m.contains(f)) || meters.iter().filter_map(|x| x.model.as_deref()).flat_map(families_of).any(|f| m.contains(&f));
    !named
}
