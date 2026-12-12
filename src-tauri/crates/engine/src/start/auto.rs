//! Which account Auto starts a session on, by its usage (start.rs `resolve_group` and the quick
//! panel ask it): how near each is to a limit and to its cap, the room a buffer keeps, the accounts
//! a limit refused lately, the model to fall back to once an account's own is at its cap, and the
//! one picked and why.

use serde::Serialize;

use crate::config::AccountCfg;
use crate::model::{Harness, Meter, Session, Severity, Usage};

/// Why Auto starts the account it does: its weekly limit resets soonest, so its room is the
/// first to be lost (`reset`); it has the most room (`room`); or there are no numbers to go by
/// (`first`).
#[derive(Serialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum AutoReason {
    Reset,
    Room,
    First,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct AutoPick {
    pub account: String,
    pub reason: AutoReason,
    /// The weekly reset, for `reset`.
    pub resets_at: Option<i64>,
}

/// An account Auto could start: whether it's preferred (see `preferred_names`), the model it
/// would start on (None when that could be any), its usage cap (`AccountCfg::usage_cap`) and the
/// room below it left for the sessions running there (`[routing] buffer`).
pub struct Candidate<'a> {
    pub name: &'a str,
    pub preferred: bool,
    pub model: Option<&'a str>,
    pub usage_cap: Option<u8>,
    pub buffer: Option<u8>,
}

/// An account this close to any limit could stall a new session.
const NEAR_LIMIT: f64 = 90.0;

/// The room below an account's cap that Auto leaves on the account whose week resets soonest,
/// and a fallback group on each member in turn, rather than spend it first: the sessions already
/// running there go on using it, and with every start sent their way too they'd run into the
/// limit mid-turn (asked 2026-10-12). `[routing] buffer` sets another.
pub const BUFFER: u8 = 5;

fn cap_pct(cap: Option<u8>) -> f64 {
    cap.map(f64::from).unwrap_or(NEAR_LIMIT)
}

/// Where an account's buffer starts: below it, a start there leaves the sessions running on it
/// their room.
fn buffer_line(cap: Option<u8>, buffer: Option<u8>) -> f64 {
    (cap_pct(cap) - f64::from(buffer.unwrap_or(BUFFER))).max(0.0)
}

/// A limit with no room to start or move a session onto.
fn near(m: &Meter, cap: Option<u8>) -> bool {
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

/// Whether an account's meters say a session on `model` would start within its buffer: a limit
/// it spends is past `cap` less `buffer`.
pub(super) fn in_buffer(u: &Usage, model: Option<&str>, cap: Option<u8>, buffer: Option<u8>) -> bool {
    let line = buffer_line(cap, buffer);
    u.meters.iter().any(|m| spends(model, m.model.as_deref(), &u.meters) && m.percent >= line)
}

/// How long a refusal at a limit counts as word that its account is out: a month covers a
/// monthly spend limit, which says nothing of when it lifts.
const REFUSED_FOR: i64 = 31 * 24 * 3_600_000;

/// The accounts a usage limit has stopped, by what their sessions' last turns say: a session of
/// it was refused (`Session::limit`), the limit hasn't lifted by its harness's word, and no
/// session of it has ended a turn without one since. The meters can't say this alone: a spend
/// limit has none, and they're read every few minutes.
pub fn refused_accounts(sessions: &[Session], now: i64) -> std::collections::HashSet<String> {
    let mut refused: std::collections::HashMap<&str, i64> = std::collections::HashMap::new();
    for s in sessions {
        let Some(l) = s.limit.as_ref().filter(|l| !l.resets_at.is_some_and(|r| r <= now) && now - l.at < REFUSED_FOR) else { continue };
        let at = refused.entry(s.account.as_str()).or_insert(l.at);
        *at = (*at).max(l.at);
    }
    // A working session hasn't said yet whether it got through.
    let through = |acct: &str, at: i64| sessions.iter().any(|s| s.account == acct && s.limit.is_none() && s.status != crate::model::Status::Working && s.last_activity > at);
    refused.into_iter().filter(|&(acct, at)| !through(acct, at)).map(|(acct, _)| acct.to_string()).collect()
}

/// For each session a usage limit stopped, the account it could move or hand off to and go on
/// (`SessionLimit::move_to`): first another account of its own harness with room (lossless move),
/// else any other startable account with room (cross-provider handoff), chosen as Auto chooses
/// (`auto_pick`) among those with room by their meters and that no limit has stopped by what
/// their sessions say (`refused_accounts`). None when no account has room, or the limit has
/// lifted, when it can go on where it is. `can_target` says which accounts can start sessions on
/// this machine. `may_take` says whether a session on one account may go on at another, given the
/// bot it's a session of: never out of its boundary group (boundary.rs), whose conversation would
/// go with it, nor a bot's out of the bot's routing group (bots/switch.rs `in_group`).
///
/// Each is asked once for the whole board: `can_target` once an account, `may_take` once a
/// pair of accounts and bot (by its id), however many sessions stopped. Both read the accounts'
/// files (start.rs `places_of`, the sign-in a boundary group asks for), and the board's stopped
/// sessions include archived ones: asked again for each, six sessions one week's limit stopped
/// cost every compose some 30 ms until it lifted (2026-12-11).
pub fn limit_moves(sessions: &mut [Session], accounts: &[AccountCfg], buffer: Option<u8>, usages: &[Usage], can_target: impl Fn(&AccountCfg) -> bool, may_take: impl Fn(&str, &str, Option<&crate::model::SessionBot>) -> bool, now: i64) {
    let refused = refused_accounts(sessions, now);
    let targets = std::cell::RefCell::new(std::collections::HashMap::<String, bool>::new());
    let can_target = |a: &AccountCfg| once(&targets, a.name.clone(), || can_target(a));
    let takes = std::cell::RefCell::new(std::collections::HashMap::<(String, String, Option<String>), bool>::new());
    let may_take = |from: &str, to: &str, bot: Option<&crate::model::SessionBot>| once(&takes, (from.to_string(), to.to_string(), bot.map(|b| b.id.clone())), || may_take(from, to, bot));
    for s in sessions.iter_mut() {
        let Some(limit) = s.limit.as_mut() else { continue };
        limit.move_to = None;
        if limit.resets_at.is_some_and(|r| r <= now) {
            continue;
        }
        let model = limit.model.as_deref();
        let eligible = |same_harness: bool| -> Vec<Candidate> {
            let m = if same_harness { model } else { None };
            accounts
                .iter()
                .filter(|a| {
                    a.name != s.account
                        && !a.disabled
                        && (Harness::from_config(&a.harness) == s.harness) == same_harness
                        && !refused.contains(&a.name)
                        && can_target(a)
                        && may_take(&s.account, &a.name, s.bot.as_ref())
                })
                .filter(|a| !usages.iter().any(|u| u.account == a.name && (u.needs_sign_in || near_limit(u, m, a.usage_cap))))
                .map(|a| Candidate { name: &a.name, preferred: true, model: m, usage_cap: a.usage_cap, buffer })
                .collect()
        };
        let same = eligible(true);
        limit.move_to = auto_pick(&same, usages, now)
            .or_else(|| {
                let other = eligible(false);
                auto_pick(&other, usages, now)
            })
            .map(|p| p.account);
    }
}

/// `ask`'s answer for `key`, asked only the first time: `limit_moves`'s answers for the board.
fn once<K: std::hash::Hash + Eq>(answers: &std::cell::RefCell<std::collections::HashMap<K, bool>>, key: K, ask: impl FnOnce() -> bool) -> bool {
    if let Some(&known) = answers.borrow().get(&key) {
        return known;
    }
    let answer = ask();
    answers.borrow_mut().insert(key, answer);
    answer
}

/// The accounts Auto prefers among those that can start sessions (`startable`, in config
/// order): those of the first account's harness, so Auto keeps to one agent until its accounts
/// are out of room. `src/start.ts`'s `preferredNames` has the same rule.
pub fn preferred_names<'a>(startable: &[&'a AccountCfg]) -> Vec<&'a str> {
    let first = startable.first().map(|a| a.harness.as_str());
    startable.iter().filter(|a| Some(a.harness.as_str()) == first).map(|a| a.name.as_str()).collect()
}

/// The families of models with weekly limits of their own on Claude plans.
pub(super) const FAMILIES: [&str; 4] = ["fable", "opus", "sonnet", "haiku"];

/// What Auto falls back to, best first, when an account's own model is nearly used up.
const FALLBACK: [&str; 2] = ["opus", "sonnet"];

/// The model Auto starts an account on: None for its own (`default`), unless that model's own
/// limit is at the account's cap, as Fable's week can be while the account has room; then the
/// best other model with room, with the default's context size. `src/start.ts`'s `autoModel` has
/// the same rule.
pub fn auto_model(default: Option<&str>, u: Option<&Usage>, cap: Option<u8>) -> Option<String> {
    let (default, u) = (default?.to_lowercase(), u?);
    let family = FAMILIES.iter().copied().find(|f| default.contains(f))?;
    let meter = |f: &str| u.meters.iter().find(|m| m.model.as_deref().is_some_and(|x| x.eq_ignore_ascii_case(f)));
    if !meter(family).is_some_and(|m| near(m, cap)) {
        return None;
    }
    let long = default.ends_with("[1m]");
    FALLBACK.iter().filter(|f| **f != family).find(|f| !meter(f).is_some_and(|m| near(m, cap))).map(|f| if long { format!("{f}[1m]") } else { f.to_string() })
}

/// The families a limit for `limit_model` is for: one, or several joined by ` & ` as
/// Antigravity's `Claude & GPT` is, lowercased.
fn families_of(limit_model: &str) -> impl Iterator<Item = String> + '_ {
    limit_model.split(" & ").map(|f| f.trim().to_lowercase()).filter(|f| !f.is_empty())
}

/// Whether a session on `model` spends a limit for `limit_model` (None: every model), one of an
/// account's `meters`: the model's name has one of the limit's families. A model whose name has
/// none of Claude's families nor any the account's limits are for could be any of them, so it
/// spends every limit. `src/start.ts`'s `metersFor` has the same rule.
pub fn spends(model: Option<&str>, limit_model: Option<&str>, meters: &[Meter]) -> bool {
    let m = model.unwrap_or("").to_lowercase();
    let Some(limit) = limit_model else { return true };
    if families_of(limit).any(|f| m.contains(&f)) {
        return true;
    }
    let named = FAMILIES.iter().any(|f| m.contains(f)) || meters.iter().filter_map(|x| x.model.as_deref()).flat_map(families_of).any(|f| m.contains(&f));
    !named
}

/// The account Auto starts, from `candidates` in config order. Only the limits each one's model
/// spends count, and an account at its usage cap (`usage_cap`, default 90%) of one of them has no
/// room. Preferred accounts with room go first, then a preferred one without numbers yet, then the
/// others the same way, and only when all are near a limit the least full of them. Among accounts
/// with room, the one whose weekly limit resets soonest wins, so no week's room goes unused, while
/// its fullest limit is under its cap less its buffer (`BUFFER`); without such a reset, the one
/// whose fullest limit is least full. Signed-out accounts are passed over. `src/start.ts`'s
/// `autoPick` has the same rule.
pub fn auto_pick(candidates: &[Candidate], usages: &[Usage], now: i64) -> Option<AutoPick> {
    auto_pick_indexed(candidates, usages, now).map(|(_, p)| p)
}

/// Whether `m` is a weekly limit whose upcoming reset Auto spends before it expires: `"week"`, or
/// a weekly `"model:<name>"` meter. Shorter per-model windows (Antigravity's `model:Gemini:5h`,
/// Codex's `"5h window, …"`) and monthly billing limits (Cursor's `"Monthly, …"`) still count
/// toward fullness and caps, not weekly reset ordering. `src/start.ts` `isWeeklyReset` has the
/// same rule.
fn is_weekly_reset(m: &Meter) -> bool {
    if m.key == "week" {
        return true;
    }
    let Some(rest) = m.key.strip_prefix("model:") else { return false };
    if rest.contains(':') {
        return false;
    }
    let w = m.window.trim().to_ascii_lowercase();
    w.starts_with("weekly") || w.is_empty() || m.window == m.key
}

pub(super) fn auto_pick_indexed(candidates: &[Candidate], usages: &[Usage], now: i64) -> Option<(usize, AutoPick)> {
    struct Measured<'a> {
        idx: usize,
        name: &'a str,
        preferred: bool,
        full: f64,
        line: f64,
        near: bool,
        reset: Option<i64>,
    }
    let mut measured: Vec<Measured> = Vec::new();
    let mut unknown: Vec<(usize, &Candidate)> = Vec::new();
    for (idx, c) in candidates.iter().enumerate() {
        let u = usages.iter().find(|u| u.account == c.name);
        if u.is_some_and(|u| u.needs_sign_in) {
            continue;
        }
        let meters: Vec<&Meter> = u.map(|u| u.meters.iter().filter(|m| spends(c.model, m.model.as_deref(), &u.meters)).collect()).unwrap_or_default();
        if meters.is_empty() {
            unknown.push((idx, c));
            continue;
        }
        measured.push(Measured {
            idx,
            name: c.name,
            preferred: c.preferred,
            full: meters.iter().map(|m| m.percent).fold(0.0, f64::max),
            line: buffer_line(c.usage_cap, c.buffer),
            near: meters.iter().any(|m| near(m, c.usage_cap)),
            reset: meters.iter().filter(|m| is_weekly_reset(m)).filter_map(|m| m.resets_at).filter(|&at| at > now).min(),
        });
    }
    let least_full = |pool: &[&Measured]| pool.iter().min_by(|a, b| a.full.total_cmp(&b.full)).map(|m| (m.idx, AutoPick { account: m.name.to_string(), reason: AutoReason::Room, resets_at: None }));
    let best = |pool: Vec<&Measured>| {
        let soonest = pool.iter().filter(|m| m.reset.is_some() && m.full < m.line).min_by(|a, b| a.reset.cmp(&b.reset).then(a.full.total_cmp(&b.full)));
        match soonest {
            Some(m) => Some((m.idx, AutoPick { account: m.name.to_string(), reason: AutoReason::Reset, resets_at: m.reset })),
            None => least_full(&pool),
        }
    };
    let first = |(idx, c): (usize, &Candidate)| (idx, AutoPick { account: c.name.to_string(), reason: AutoReason::Reset.into_first(), resets_at: None });
    for preferred in [true, false] {
        let roomy: Vec<&Measured> = measured.iter().filter(|m| m.preferred == preferred && !m.near).collect();
        if !roomy.is_empty() {
            return best(roomy);
        }
        if let Some(&u) = unknown.iter().find(|(_, c)| c.preferred == preferred) {
            return Some(first(u));
        }
    }
    let all: Vec<&Measured> = measured.iter().collect();
    least_full(&all).or_else(|| candidates.iter().enumerate().find(|(_, c)| c.preferred).or_else(|| candidates.first().map(|c| (0, c))).map(first))
}

impl AutoReason {
    fn into_first(self) -> Self {
        AutoReason::First
    }
}
