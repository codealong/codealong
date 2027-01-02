//! Which of a routing group's accounts starts a session, on which model and effort: the group's
//! strategy over its members that can (`pick_from_group`), by their usage (auto.rs), the sessions
//! running on them and the boundary the group is in; and what Auto comes to, by the group a project
//! has for it, or none (`resolve_group`). This is the one place that picks: the windows show whom
//! each group and Auto would start, in order, as it ranks them (`note_picks`), and a start from
//! one is checked against the boundary again as it goes (`ensure_may_take`).

use std::borrow::{Borrow, Cow};
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};

use super::auto::{auto_model_and_spent, auto_pick_indexed, in_buffer, near_limit, pace_pick_indexed, preferred_names, refused_accounts, AutoPick, AutoReason, Candidate, PaceCandidate, FAMILIES, PACE_ACTIVE_MS};
use super::{harness_of, ordered_places, Place, StartAccount, StartOptions, StartSpec};
use crate::config::{self, AccountCfg, BoundaryCfg, Config, RoutingGroupCfg};
use crate::model::{Board, Harness, Lane, Meter, Session, Usage};
use crate::util::home;

/// An account chosen from a routing group, with the model and effort its member names: None for
/// Auto's model (`auto_model`, which `resolve_group` asks) and the account's own effort.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupPick {
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// The member has room short of its usage limit: a pick that leaves an account out takes
    /// another only when it has (`pick_except`).
    pub roomy: bool,
}

/// A group's pick, with why it's that one (`AutoPick`).
struct Picked {
    pick: GroupPick,
    reason: AutoReason,
    resets_at: Option<i64>,
}

/// What a pick asks of an account beyond its settings: where it starts sessions now, its usual
/// place first, or none when it can't, and the model it starts on with none asked for.
struct Known<'a> {
    places: &'a dyn Fn(&AccountCfg) -> Option<Vec<Place>>,
    default_model: &'a dyn Fn(&AccountCfg) -> Option<String>,
}

/// An account's own model, as its harness's settings say.
fn own_model(a: &AccountCfg) -> Option<String> {
    crate::harness::of(a).and_then(|h| h.default_model(a))
}

/// Whether `a` can start on `model`, a group member's: its command line lists it, or lists none
/// (a list not read yet, or none kept), which says nothing against it.
fn starts_on(a: &AccountCfg, model: &str) -> bool {
    crate::harness::of(a).is_none_or(|h| h.offers_model(a, model) || h.models(a).is_empty())
}

/// The sessions on this Mac's `lanes`, flattened.
pub fn all_sessions(lanes: &[Lane]) -> Vec<Session> {
    here(lanes).into_iter().cloned().collect()
}

fn here(lanes: &[Lane]) -> Vec<&Session> {
    lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).collect()
}

/// The accounts, harnesses and models of sessions on `lanes`, with when each started: review
/// sessions (`Helper::pr`) when `reviews_only` is true, else your own sessions (`helper` none).
pub fn recent_sessions(lanes: &[Lane], reviews_only: bool) -> Vec<(String, Harness, Option<String>, i64)> {
    lanes
        .iter()
        .filter(|l| l.device.is_none())
        .flat_map(|l| &l.sessions)
        .filter(|s| s.visitor.is_none() && if reviews_only { s.helper.as_ref().is_some_and(|h| h.pr.is_some()) } else { s.helper.is_none() })
        .map(|s| (s.account.clone(), s.harness, s.model.clone(), s.started_at.unwrap_or(s.last_activity)))
        .collect()
}

fn model_matches(session_model: &str, member_model: &str) -> bool {
    let sm = session_model.to_ascii_lowercase();
    let mm = member_model.to_ascii_lowercase();
    let sf = FAMILIES.iter().copied().find(|f| sm.contains(f));
    let mf = FAMILIES.iter().copied().find(|f| mm.contains(f));
    sm == mm
        || sm.contains(&mm)
        || mm.contains(&sm)
        || (sf.is_some() && sf == mf && sm.ends_with("[1m]") == mm.ends_with("[1m]"))
}

/// Whether a session on `account` / `session_model` belongs to `target` among `peers` (all group
/// members sharing `account`). Exact case-insensitive matches take precedence over fuzzy aliases,
/// and among fuzzy aliases the longest match wins so overlapping names (`gpt-5.4` vs
/// `gpt-5.4-mini`) don't double-charge one session.
fn member_matches_session(session_model: Option<&str>, target: Option<&str>, peers: &[Option<&str>]) -> bool {
    if peers.len() <= 1 {
        return true;
    }
    let Some(sm) = session_model else {
        return target.is_none();
    };
    if peers.iter().flatten().any(|t| t.eq_ignore_ascii_case(sm)) {
        return target.is_some_and(|t| t.eq_ignore_ascii_case(sm));
    }
    let best_len = peers.iter().flatten().filter(|t| model_matches(sm, t)).map(|t| t.len()).max();
    match (target, best_len) {
        (Some(t), Some(best)) => model_matches(sm, t) && t.len() == best,
        (None, None) => true,
        _ => false,
    }
}

/// Picks an account and model from `group` according to its strategy (`usage`, `pace`,
/// `alternate-harness`, `round-robin` or `fallback`), passing over accounts that are turned off,
/// refused at a limit (`refused_accounts`), or at their `usage_cap`, and keeping off `avoid`
/// whenever another harness in the group can take the start.
#[allow(clippy::too_many_arguments)]
pub fn pick_from_group(
    group: &config::RoutingGroupCfg,
    cfg: &Config,
    usages: &[Usage],
    sessions: &[Session],
    recent: &[(String, Harness, Option<String>, i64)],
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
) -> Option<GroupPick> {
    pick_from_group_in(group, cfg, usages, sessions, recent, places, model, avoid, now, &home(), keep)
}

#[allow(clippy::too_many_arguments)]
pub fn pick_from_group_in(
    group: &config::RoutingGroupCfg,
    cfg: &Config,
    usages: &[Usage],
    sessions: &[Session],
    recent: &[(String, Harness, Option<String>, i64)],
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    now: i64,
    home: &Path,
    keep: impl Fn(&AccountCfg) -> bool,
) -> Option<GroupPick> {
    let known = Known { places: &|a| ordered_places(a, home).ok().filter(|p| !p.is_empty()), default_model: &own_model };
    pick_from_group_with(group, cfg, usages, sessions, recent, places, model, avoid, now, keep, &known).map(|p| p.pick)
}

#[allow(clippy::too_many_arguments)]
fn pick_from_group_with<S: Borrow<Session>>(
    group: &config::RoutingGroupCfg,
    cfg: &Config,
    usages: &[Usage],
    sessions: &[S],
    recent: &[(String, Harness, Option<String>, i64)],
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
    known: &Known,
) -> Option<Picked> {
    struct Member<'a> {
        account: &'a AccountCfg,
        harness: Harness,
        preferred: bool,
        explicit_model: Option<String>,
        check_model: Option<String>,
        effort: Option<String>,
        roomy: bool,
        /// Room short of its buffer, or no numbers yet.
        clear: bool,
        usable: bool,
    }
    fn named(s: &str) -> Option<&str> {
        Some(s.trim()).filter(|s| !s.is_empty())
    }
    let refused = refused_accounts(sessions, now);
    let startable: Vec<(&AccountCfg, Vec<Place>)> = cfg
        .accounts
        .iter()
        .filter(|a| !a.disabled && keep(a))
        .filter_map(|a| (known.places)(a).map(|p| (a, p)))
        .collect();
    let preferred = preferred_names(&startable.iter().map(|(a, _)| *a).collect::<Vec<_>>());
    // A fallback group's order is its preference, so the first harness gets no more.
    let equal = group.strategy == config::RoutingStrategy::Fallback;
    let raw: Vec<(&AccountCfg, &[Place], Option<&str>, Option<&str>, bool)> = if group.members.is_empty() {
        startable.iter().map(|(a, ps)| (*a, ps.as_slice(), None, None, equal || preferred.contains(&a.name.as_str()))).collect()
    } else {
        group
            .members
            .iter()
            .filter_map(|m| {
                let (a, ps) = startable.iter().find(|(a, _)| a.name == m.account)?;
                Some((*a, ps.as_slice(), named(&m.model), named(&m.effort), true))
            })
            .collect()
    };
    let asked_model = model.map(str::trim).filter(|s| !s.is_empty());
    let members: Vec<Member> = raw
        .into_iter()
        .filter(|(a, offered, member_model, _, _)| {
            (places.is_empty() || places.iter().any(|p| offered.contains(p)))
                && match asked_model {
                    Some(m) => crate::harness::of(a).is_some_and(|h| h.offers_model(a, m)),
                    None => member_model.is_none_or(|m| starts_on(a, m)),
                }
        })
        .map(|(a, _, member_model, effort, pref)| {
            let explicit_model = asked_model.or(member_model).map(str::to_string);
            let check_model = explicit_model.clone().or_else(|| (known.default_model)(a));
            let u = usages.iter().find(|u| u.account == a.name);
            let usable = !u.is_some_and(|u| u.needs_sign_in) && !refused.contains(&a.name);
            let roomy = usable && !u.is_some_and(|u| near_limit(u, check_model.as_deref(), a.usage_cap));
            let clear = roomy && !u.is_some_and(|u| in_buffer(u, check_model.as_deref(), a.usage_cap, cfg.routing.buffer));
            Member {
                account: a,
                harness: harness_of(a),
                preferred: pref,
                explicit_model,
                check_model,
                effort: effort.map(str::to_string),
                roomy,
                clear,
                usable,
            }
        })
        .collect();
    if members.is_empty() {
        return None;
    }
    let roomy: Vec<&Member> = members.iter().filter(|m| m.roomy).collect();
    let mut pool = if !roomy.is_empty() {
        roomy
    } else {
        let usable: Vec<&Member> = members.iter().filter(|m| m.usable).collect();
        if !usable.is_empty() { usable } else { members.iter().collect() }
    };
    if let Some(h) = avoid {
        if pool.iter().any(|m| m.harness != h) {
            pool.retain(|m| m.harness != h);
        }
    }
    let picked = |m: &Member, why: AutoPick| Picked { pick: GroupPick { account: m.account.name.clone(), model: m.explicit_model.clone(), effort: m.effort.clone(), roomy: m.roomy }, reason: why.reason, resets_at: why.resets_at };
    // By its turn, or its place in the group.
    let in_turn = |m: &Member| picked(m, AutoPick::default());
    let by_usage = |slice: &[&Member]| -> Option<Picked> {
        let cs: Vec<Candidate> = slice
            .iter()
            .map(|m| Candidate { name: &m.account.name, preferred: m.preferred, model: m.check_model.as_deref(), usage_cap: m.account.usage_cap, buffer: cfg.routing.buffer })
            .collect();
        let (idx, why) = auto_pick_indexed(&cs, usages, now)?;
        slice.get(idx).map(|m| picked(m, why))
    };
    let matches_member = |m: &Member, account: &str, session_model: Option<&str>| {
        if account != m.account.name {
            return false;
        }
        fn target<'b>(x: &'b Member<'_>) -> Option<&'b str> {
            x.explicit_model.as_deref().or(x.check_model.as_deref())
        }
        let peers: Vec<Option<&str>> = pool.iter().filter(|x| x.account.name == m.account.name).map(|x| target(x)).collect();
        member_matches_session(session_model, target(m), &peers)
    };
    let last_member = |m: &Member| recent.iter().filter(|(ra, _, rm, _)| matches_member(m, ra, rm.as_deref())).map(|(_, _, _, at)| *at).max().unwrap_or(0);
    let active_member = |m: &Member| {
        sessions
            .iter()
            .map(|s| s.borrow())
            .filter(|s| s.visitor.is_none() && matches_member(m, &s.account, s.model.as_deref()))
            .filter(|s| {
                let at = s.started_at.unwrap_or(s.last_activity);
                (s.live && s.status == crate::model::Status::Working) || (at > 0 && at <= now && now - at < PACE_ACTIVE_MS)
            })
            .count()
    };
    match group.strategy {
        config::RoutingStrategy::Usage => by_usage(&pool),
        config::RoutingStrategy::Pace => {
            let cs: Vec<PaceCandidate> = pool
                .iter()
                .map(|m| PaceCandidate {
                    name: &m.account.name,
                    model: m.check_model.as_deref(),
                    usage_cap: m.account.usage_cap,
                    buffer: cfg.routing.buffer,
                    active: active_member(m),
                    last_started: last_member(m),
                })
                .collect();
            let (idx, why) = pace_pick_indexed(&cs, usages, now)?;
            pool.get(idx).map(|m| picked(m, why))
        }
        config::RoutingStrategy::AlternateHarness => {
            let mut harnesses: Vec<Harness> = Vec::new();
            for m in &pool {
                if !harnesses.contains(&m.harness) {
                    harnesses.push(m.harness);
                }
            }
            let last_harness = |h: Harness| recent.iter().filter(|(_, rh, _, _)| *rh == h).map(|(_, _, _, at)| *at).max().unwrap_or(0);
            let chosen = *harnesses.iter().min_by_key(|&&h| last_harness(h))?;
            let in_harness: Vec<&Member> = pool.into_iter().filter(|m| m.harness == chosen).collect();
            by_usage(&in_harness)
        }
        config::RoutingStrategy::RoundRobin => pool.iter().min_by_key(|m| last_member(m)).map(|m| in_turn(m)),
        // The members in their order, each until it's within its buffer; once every one is, the
        // buffers are the sessions' running there, so the most room.
        config::RoutingStrategy::Fallback => match pool.iter().find(|m| m.clear) {
            Some(m) => Some(in_turn(m)),
            None => by_usage(&pool),
        },
    }
}

/// Resolves `"auto"` (or empty) or a routing group's name in `cfg.routing.groups` to the account
/// and model it picks; None when `name` is a single account rather than Auto or a group. Auto
/// starts from the group that `project`'s `default` names, else `[routing] auto`'s
/// (`config::auto_group`).
#[allow(clippy::too_many_arguments)]
pub fn resolve_group(
    cfg: &Config,
    board: Option<&Board>,
    name: &str,
    project: Option<&str>,
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    reviews_only: bool,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
) -> Option<std::result::Result<GroupPick, String>> {
    let h = home();
    resolve_group_with(cfg, board, name, project, places, model, avoid, reviews_only, now, keep, |a| ordered_places(a, &h).ok().filter(|p| !p.is_empty()))
}

/// Like `resolve_group`, for a configured `[apps.session_target]` handoff: the receiving app runs
/// the session itself, so an account it lists doesn't need a local CLI installed to be picked.
pub fn resolve_group_for_target(
    cfg: &Config,
    board: Option<&Board>,
    name: &str,
    project: Option<&str>,
    model: Option<&str>,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
) -> Option<std::result::Result<GroupPick, String>> {
    resolve_group_with(cfg, board, name, project, &[], model, None, false, now, keep, |_| Some(Vec::new()))
}

#[allow(clippy::too_many_arguments)]
fn resolve_group_with(
    cfg: &Config,
    board: Option<&Board>,
    name: &str,
    project: Option<&str>,
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    reviews_only: bool,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
    places_for: impl Fn(&AccountCfg) -> Option<Vec<Place>>,
) -> Option<std::result::Result<GroupPick, String>> {
    let group = group_named(cfg, name, project)?;
    Some(resolve_in(cfg, board, &group, places, model, avoid, reviews_only, now, keep, places_for))
}

/// `resolve_group` by Auto's own rule (`autos_own`), whatever group Auto goes by: for a start on
/// an agent that group has none of.
pub fn resolve_own(cfg: &Config, board: Option<&Board>, model: Option<&str>, now: i64, keep: impl Fn(&AccountCfg) -> bool) -> Option<GroupPick> {
    let h = home();
    resolve_in(cfg, board, &autos_own(), &[], model, None, false, now, keep, |a| ordered_places(a, &h).ok().filter(|p| !p.is_empty())).ok()
}

#[allow(clippy::too_many_arguments)]
fn resolve_in(
    cfg: &Config,
    board: Option<&Board>,
    group: &RoutingGroupCfg,
    places: &[Place],
    model: Option<&str>,
    avoid: Option<Harness>,
    reviews_only: bool,
    now: i64,
    keep: impl Fn(&AccountCfg) -> bool,
    places_for: impl Fn(&AccountCfg) -> Option<Vec<Place>>,
) -> std::result::Result<GroupPick, String> {
    let usages = board.map(|b| b.usage.as_slice()).unwrap_or(&[]);
    let sessions = board.map(|b| here(&b.lanes)).unwrap_or_default();
    let recent = board.map(|b| recent_sessions(&b.lanes, reviews_only)).unwrap_or_default();
    let qualifies = |a: &AccountCfg| qualifies_on(board, a, now);
    let bounds = Bounds::of(cfg, group);
    if let Some(b) = bounds.commercial.filter(|_| !cfg.accounts.iter().any(|a| (group.members.is_empty() || group.members.iter().any(|m| m.account.trim() == a.name)) && bounds.takes(a, qualifies))) {
        return Err(format!("no member of the boundary {} is on a sign-in that qualifies now (`codealong config check` says why)", b.name.trim()));
    }
    let keep = |a: &AccountCfg| keep(a) && bounds.takes(a, qualifies);
    let known = Known { places: &places_for, default_model: &own_model };
    let picked = pick_from_group_with(group, cfg, usages, &sessions, &recent, places, model, avoid, now, keep, &known).ok_or_else(|| format!("no account in {} can start a session there", group.name))?;
    Ok(with_auto_model(picked.pick, cfg, usages))
}

/// The group `name` stands for: one of `[[routing.groups]]`, a boundary started on by its name, or
/// for `auto` (or nothing) the one Auto goes by in `project`, else its own rule. None for an
/// account's name, or a group that's gone.
fn group_named<'a>(cfg: &'a Config, name: &str, project: Option<&str>) -> Option<Cow<'a, RoutingGroupCfg>> {
    let in_cfg = |n: &str| cfg.routing.groups.iter().find(|g| g.name == n).map(Cow::Borrowed);
    match name.trim() {
        "" | "auto" => match config::auto_group(cfg, project) {
            "" => Some(Cow::Owned(autos_own())),
            auto_name => in_cfg(auto_name),
        },
        named => in_cfg(named).or_else(|| crate::boundary::as_group(cfg, named).map(Cow::Owned)),
    }
}

/// Auto's own rule, as a group: every account, those of the first one's harness before the rest.
fn autos_own() -> RoutingGroupCfg {
    RoutingGroupCfg { name: "auto".into(), strategy: config::RoutingStrategy::Usage, members: Vec::new() }
}

/// What the boundaries have a group keep to, so a start fails closed where the group shares a
/// boundary's name or sits inside a commercial one.
struct Bounds<'a> {
    /// The boundary of the group's own name, whose accounts are all it starts on.
    named: Option<&'a BoundaryCfg>,
    /// The one it's in that asks for a commercial plan, which each account's sign-in has to be on.
    commercial: Option<&'a BoundaryCfg>,
}

impl<'a> Bounds<'a> {
    fn of(cfg: &'a Config, group: &RoutingGroupCfg) -> Bounds<'a> {
        let named = crate::boundary::named(cfg, group.name.trim());
        Bounds { named, commercial: named.or_else(|| crate::boundary::of_group(cfg, group)).filter(|b| b.require_commercial) }
    }

    fn takes(&self, a: &AccountCfg, qualifies: impl Fn(&AccountCfg) -> bool) -> bool {
        self.named.is_none_or(|b| crate::boundary::lists(b, &a.name)) && (self.commercial.is_none() || qualifies(a))
    }
}

/// Refuses a start a window had Auto or a group pick the account of (`StartSpec::picked_by`) once
/// the boundary the group is in no longer lets it: an account signed in to another plan since the
/// window was told, say. A start on an account picked by name isn't a group's, and goes.
pub(super) fn ensure_may_take(board: &Board, cfg: &Config, spec: &StartSpec, project: &str, now: i64) -> Result<()> {
    let Some(group) = spec.picked_by.as_deref().and_then(|by| group_named(cfg, by, Some(project))) else { return Ok(()) };
    let Some(a) = cfg.accounts.iter().find(|a| a.name == spec.account) else { return Ok(()) };
    let bounds = Bounds::of(cfg, &group);
    if bounds.takes(a, |a| qualifies_on(Some(board), a, now)) {
        return Ok(());
    }
    match bounds.commercial {
        Some(b) => bail!("{} isn't signed in to a commercial plan now, which the boundary {} needs, so {} can't start on it. Sign it in again in Settings › Accounts, or pick another account.", a.name, b.name.trim(), group.name),
        None => bail!("{} isn't in the boundary {}, so a start on it can't go there.", a.name, group.name),
    }
}

/// Whom Auto and the routing groups would start now, for the windows to show, and to start on:
/// what `options` says of the accounts, with the board's usage, sessions and sign-ins.
pub struct Ranks<'a> {
    cfg: &'a Config,
    board: &'a Board,
    accounts: &'a [StartAccount],
    sessions: Vec<&'a Session>,
    now: i64,
}

impl<'a> Ranks<'a> {
    pub fn new(cfg: &'a Config, board: &'a Board, accounts: &'a [StartAccount], now: i64) -> Ranks<'a> {
        Ranks { cfg, board, accounts, sessions: here(&board.lanes), now }
    }

    fn listed(&self, a: &AccountCfg) -> Option<&'a StartAccount> {
        self.accounts.iter().find(|x| x.name == a.name)
    }

    /// Where `a` can start a session, its usual place first.
    pub fn places(&self, a: &AccountCfg) -> Vec<Place> {
        self.listed(a).map(|x| x.places.iter().map(|p| p.place).collect()).unwrap_or_default()
    }

    /// The accounts `group` would start, in order, each once: whom it picks, then whom it would
    /// without that one, and so on, so a window that can't use the first (it lacks the skill typed,
    /// say) takes the next and needs no rule of its own.
    fn of(&self, group: &RoutingGroupCfg) -> Vec<AutoPick> {
        let mut out: Vec<AutoPick> = Vec::new();
        let recent = recent_sessions(&self.board.lanes, false);
        let preferred = preferred_names(&self.cfg.accounts.iter().filter(|a| !a.disabled && !self.places(a).is_empty()).collect::<Vec<_>>());
        loop {
            let Some(next) = self.next(group, None, &recent, |a| !out.iter().any(|p| p.account == a.name)) else { return out };
            let fallback = group.members.is_empty() && group.strategy != config::RoutingStrategy::Fallback && !preferred.contains(&next.account.as_str());
            out.push(AutoPick { fallback, ..next });
        }
    }

    /// Whom a review on the group or Auto named `name` goes to in `project`, among the accounts
    /// `can` takes, asked for `model`.
    pub fn reviewer(&self, name: &str, project: Option<&str>, model: Option<&str>, can: impl Fn(&AccountCfg) -> bool) -> Option<String> {
        let recent = recent_sessions(&self.board.lanes, true);
        let group = group_named(self.cfg, name, project)?;
        self.next(&group, model, &recent, can).map(|p| p.account)
    }

    fn next(&self, group: &RoutingGroupCfg, model: Option<&str>, recent: &[(String, Harness, Option<String>, i64)], keep: impl Fn(&AccountCfg) -> bool) -> Option<AutoPick> {
        let bounds = Bounds::of(self.cfg, group);
        let keep = |a: &AccountCfg| keep(a) && bounds.takes(a, |a| qualifies_on(Some(self.board), a, self.now));
        let places = |a: &AccountCfg| Some(self.places(a)).filter(|p| !p.is_empty());
        let default_model = |a: &AccountCfg| self.listed(a).and_then(|x| x.default_model.clone());
        let known = Known { places: &places, default_model: &default_model };
        let Picked { pick, reason, resets_at } = pick_from_group_with(group, self.cfg, &self.board.usage, &self.sessions, recent, &[], model, None, self.now, keep, &known)?;
        let (model, spent) = match pick.model {
            Some(m) => (Some(m), None),
            None => self.cfg.accounts.iter().find(|a| a.name == pick.account).map_or((None, None), |a| auto_model_for(a, default_model(a), &self.board.usage)),
        };
        Some(AutoPick { account: pick.account, reason, resets_at, model, effort: pick.effort, spent, fallback: false })
    }
}

/// Puts whom Auto and each routing group would start now on `options` (`Ranks::of`), which has
/// the accounts already.
pub fn note_picks(options: &mut StartOptions, cfg: &Config, board: &Board, now: i64) {
    let ranks = Ranks::new(cfg, board, &options.accounts, now);
    let own = ranks.of(&autos_own());
    let groups: Vec<(&str, Vec<AutoPick>)> = cfg.routing.groups.iter().map(|g| (g.name.as_str(), ranks.of(g))).collect();
    options.auto_picks = own;
    for (name, picks) in groups {
        if let Some(g) = options.groups.iter_mut().find(|g| g.name == name) {
            g.picks = picks;
        }
    }
}

/// The first picks of a device whose Codealong is from before it sent them (2027-01-02), asked of
/// it one at a time as `codealong start --device` asks where a start would go (`api::START_PICK`),
/// so its Auto and its groups can still be started on from here.
/// Retire after v0.72: 0.70.0 is the first release that sends its own.
pub fn ask_picks(options: &mut StartOptions, ask: impl Fn(&codealong_peer::api::params::StartPick) -> Option<StartSpec>) {
    let sent = !options.auto_picks.is_empty() || options.groups.iter().any(|g| !g.picks.is_empty());
    if sent || options.accounts.iter().all(|a| a.places.is_empty()) {
        return;
    }
    let first = |name: &str| {
        let asked = codealong_peer::api::params::StartPick { chat: true, account: name.into(), ..Default::default() };
        ask(&asked).map(|s| AutoPick { account: s.account, model: s.model, effort: s.effort, ..AutoPick::default() }).into_iter().collect::<Vec<_>>()
    };
    options.auto_picks = first("auto");
    for g in &mut options.groups {
        g.picks = first(&g.name);
    }
}

/// Whether `a`'s sign-in qualifies for a boundary group now (boundary.rs): the board's word for it,
/// which the engine keeps fresh, else what's kept, never asked here.
pub(crate) fn qualifies_on(board: Option<&Board>, a: &AccountCfg, now: i64) -> bool {
    match board.and_then(|b| b.sign_ins.iter().find(|s| s.account == a.name)) {
        Some(s) => s.qualifies(),
        None => crate::signin::current(a, now, crate::signin::Ask::Never).qualifies(),
    }
}

/// How long start options wait, in all, for the sign-ins `read_sign_ins` asks for.
const SIGN_INS_WAIT: Duration = Duration::from_secs(3);

/// Asks for the sign-ins of commercial boundaries' accounts that `board` hasn't any word of yet, so
/// `qualifies_on` finds them: in the moments after the server starts, when a boundary's group would
/// have nobody who can start, and a window told so says it until it asks again. For a thread that can
/// wait (`SIGN_INS_WAIT`); what hasn't answered by then doesn't qualify.
pub(super) fn read_sign_ins(cfg: &Config, board: &Board) {
    let until = Instant::now() + SIGN_INS_WAIT;
    for a in unread_members(cfg, board) {
        crate::signin::current_within(a, crate::util::now_ms(), until.saturating_duration_since(Instant::now()));
    }
}

/// The accounts in a commercial boundary, turned on, whose sign-in the board hasn't read.
fn unread_members<'a>(cfg: &'a Config, board: &Board) -> Vec<&'a AccountCfg> {
    let commercial = |a: &AccountCfg| crate::boundary::group_of(cfg, &a.name).is_some_and(|b| b.require_commercial);
    cfg.accounts.iter().filter(|a| !a.disabled && commercial(a) && !board.sign_ins.iter().any(|s| s.account == a.name)).collect()
}

/// `p` on Auto's model (`auto_model`) where its member names none.
pub(super) fn with_auto_model(p: GroupPick, cfg: &Config, usages: &[Usage]) -> GroupPick {
    if p.model.is_some() {
        return p;
    }
    let Some(a) = cfg.accounts.iter().find(|a| a.name == p.account) else { return p };
    GroupPick { model: auto_model_for(a, own_model(a), usages).0, ..p }
}

/// The model Auto starts `a` on, whose own is `default`, and the limit that ruled that one out.
fn auto_model_for(a: &AccountCfg, default: Option<String>, usages: &[Usage]) -> (Option<String>, Option<Meter>) {
    auto_model_and_spent(default.as_deref(), usages.iter().find(|u| u.account == a.name), a.usage_cap)
}

/// Auto's account, by its rule (`auto_pick`, or the group `config::auto_group` names
/// for `project`): among the accounts that can start a session (in one of `places`, when any are
/// given; on `model`, when given, for the accounts whose command line takes it), those of the first
/// account's harness with room first, and among those the one whose week resets soonest.
#[cfg(test)]
pub fn pick_account(cfg: &Config, usages: &[Usage], places: &[Place], model: Option<&str>, now: i64) -> Option<String> {
    pick_account_where(cfg, None, usages, places, model, now, |_| true)
}

/// `pick_account` among the accounts `keep` takes: those of one harness, for an agent Jev
/// suggests (route.rs).
pub fn pick_account_where(cfg: &Config, project: Option<&str>, usages: &[Usage], places: &[Place], model: Option<&str>, now: i64, keep: impl Fn(&AccountCfg) -> bool) -> Option<String> {
    let default_group = config::RoutingGroupCfg { name: "auto".into(), strategy: config::RoutingStrategy::Usage, members: Vec::new(), ..config::RoutingGroupCfg::default() };
    let group = Some(config::auto_group(cfg, project))
        .filter(|s| !s.is_empty())
        .and_then(|n| cfg.routing.groups.iter().find(|g| g.name == n))
        .unwrap_or(&default_group);
    pick_from_group(group, cfg, usages, &[], &[], places, model, None, now, keep).map(|p| p.account)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, RoutingStrategy};
    use crate::model::{Meter, Severity, Usage};
    use crate::start::PlaceOption;

    const NOW: i64 = 1_800_000_000_000;
    const HOUR: i64 = 3_600_000;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: Some(name.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    /// The account as the windows are told of it, starting in a terminal.
    fn listed(a: &AccountCfg, default_model: Option<&str>) -> StartAccount {
        let places = vec![PlaceOption { place: Place::Terminal, label: "Terminal".into(), behind: false, service: false, isolates_in: Vec::new(), modes: None }];
        StartAccount { places, default_model: default_model.map(String::from), ..crate::start::account_options(a, Err(String::new()), "Terminal", || None, Vec::new) }
    }

    fn week(name: &str, harness: Harness, percent: f64, resets_in: Option<i64>) -> Usage {
        let meter = Meter { key: "week".into(), label: "Week".into(), window: "Weekly, all models".into(), percent, resets_at: resets_in.map(|h| NOW + h * HOUR), severity: Severity::Normal, model: None };
        Usage { account: name.into(), harness, plan: None, meters: vec![meter], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    fn member(account: &str, model: &str) -> GroupMemberCfg {
        GroupMemberCfg { account: account.into(), model: model.into(), effort: String::new() }
    }

    fn options_of(cfg: &Config, board: &Board) -> StartOptions {
        let groups = cfg.routing.groups.iter().map(|g| crate::start::RoutingGroup { name: g.name.clone(), ..Default::default() }).collect();
        let mut options = StartOptions { accounts: cfg.accounts.iter().map(|a| listed(a, None)).collect(), groups, ..Default::default() };
        note_picks(&mut options, cfg, board, NOW);
        options
    }

    fn names(picks: &[AutoPick]) -> Vec<&str> {
        picks.iter().map(|p| p.account.as_str()).collect()
    }

    #[test]
    fn windows_are_told_whom_a_start_goes_on_and_who_is_next_without_them() {
        let mut cfg = Config { accounts: vec![account("solo", "claude"), account("second", "claude"), account("codex", "codex"), AccountCfg { disabled: true, ..account("off", "claude") }], ..Config::default() };
        let fallback = RoutingGroupCfg { name: "overflow".into(), strategy: RoutingStrategy::Fallback, members: vec![GroupMemberCfg { effort: "high".into(), ..member("codex", "") }, member("second", "sonnet"), member("second", "opus"), member("off", "")] };
        cfg.routing.groups = vec![fallback];
        let board = Board { usage: vec![week("solo", Harness::Claude, 40.0, Some(90)), week("second", Harness::Claude, 20.0, Some(10)), week("codex", Harness::Codex, 1.0, Some(2))], ..Board::default() };
        let options = options_of(&cfg, &board);
        // Auto keeps to the first account's harness, the soonest reset first, then the others, which
        // say they're what's left.
        assert_eq!(names(&options.auto_picks), ["second", "solo", "codex"]);
        assert_eq!((options.auto_picks[0].reason, options.auto_picks[0].resets_at), (AutoReason::Reset, Some(NOW + 10 * HOUR)));
        assert_eq!(options.auto_picks.iter().map(|p| p.fallback).collect::<Vec<_>>(), [false, false, true]);
        // A group's in its order, each account once, on the member that would be taken, and never one
        // that's turned off.
        let picks = &options.groups[0].picks;
        assert_eq!(names(picks), ["codex", "second"]);
        assert_eq!((picks[0].effort.as_deref(), picks[1].model.as_deref()), (Some("high"), Some("sonnet")));
        assert!(picks.iter().all(|p| !p.fallback), "a group's members are all its own");
        // Nobody to start on is no picks, not an account that can't.
        let none = StartOptions { accounts: vec![crate::start::account_options(&cfg.accounts[0], Err("Not here".into()), "Terminal", || None, Vec::new)], ..Default::default() };
        let mut none = none;
        note_picks(&mut none, &cfg, &board, NOW);
        assert_eq!(none.auto_picks, []);
    }

    #[test]
    fn a_pick_says_the_model_it_falls_back_to_and_the_limit_that_ruled_its_own_out() {
        let cfg = Config { accounts: vec![account("solo", "claude")], ..Config::default() };
        let mut usage = week("solo", Harness::Claude, 20.0, None);
        usage.meters.push(Meter { key: "model:Fable".into(), label: "Fable".into(), model: Some("Fable".into()), percent: 95.0, ..usage.meters[0].clone() });
        let board = Board { usage: vec![usage], ..Board::default() };
        let accounts = [listed(&cfg.accounts[0], Some("claude-fable-5-1[1m]"))];
        let pick = Ranks::new(&cfg, &board, &accounts, NOW).of(&autos_own()).remove(0);
        assert_eq!((pick.model.as_deref(), pick.spent.as_ref().map(|m| m.label.as_str())), (Some("opus[1m]"), Some("Fable")));
        // A model with room is the account's own, said by naming none.
        let accounts = [listed(&cfg.accounts[0], Some("opus"))];
        let pick = Ranks::new(&cfg, &board, &accounts, NOW).of(&autos_own()).remove(0);
        assert_eq!((pick.model, pick.spent), (None, None));
    }

    /// The windows passed over such a member, and the engine started on a model that wasn't there
    /// (the Monday review of 2026-12-28).
    #[test]
    fn a_member_whose_account_no_longer_lists_its_model_is_passed_over() {
        // Codex keeps its list in the account's folder.
        let home = crate::fixtures::scratch("group-models");
        std::fs::write(home.join("models_cache.json"), r#"{"models":[{"slug":"gpt-6-astra","visibility":"list","priority":1},{"slug":"gpt-6-quiet","visibility":"hide","priority":2}]}"#).unwrap();
        let codex = AccountCfg { home: home.to_string_lossy().into_owned(), ..account("codex", "codex") };
        let group = |model: &str| RoutingGroupCfg { name: "nightly".into(), strategy: RoutingStrategy::Fallback, members: vec![member("codex", model), member("solo", "")] };
        let picked = |codex: &AccountCfg, model: &str| {
            let cfg = Config { accounts: vec![codex.clone(), account("solo", "claude")], ..Config::default() };
            let accounts: Vec<StartAccount> = cfg.accounts.iter().map(|a| listed(a, None)).collect();
            Ranks::new(&cfg, &Board::default(), &accounts, NOW).of(&group(model)).remove(0).account
        };
        assert_eq!(picked(&codex, "gpt-6-astra"), "codex");
        assert_eq!(picked(&codex, "gpt-5-gone"), "solo");
        assert_eq!(picked(&codex, "gpt-6-quiet"), "codex", "one Codex's own picker hides is still there");
        assert_eq!(picked(&account("codex", "codex"), "gpt-6-astra"), "codex", "a list not read yet says nothing against it");
    }

    /// The windows never looked at the sign-in, so a start from the quick panel could go on a personal
    /// plan that `codealong start` passed over.
    #[test]
    fn a_commercial_boundarys_group_starts_only_on_sign_ins_that_qualify() {
        let mut cfg = Config { accounts: vec![account("team", "claude"), account("lapsed", "claude"), account("solo", "claude")], ..Config::default() };
        cfg.boundaries = vec![BoundaryCfg { name: "sealed".into(), accounts: vec!["team".into(), "lapsed".into()], ..BoundaryCfg::default() }];
        assert!(cfg.boundaries[0].require_commercial, "the default");
        cfg.routing.groups = vec![RoutingGroupCfg { name: "sealed-pair".into(), strategy: RoutingStrategy::Usage, members: vec![member("lapsed", ""), member("team", "")] }];
        cfg.projects = vec![crate::config::ProjectCfg { name: "Kestrel".into(), default: Some("sealed-pair".into()), ..Default::default() }];
        let signed = |a: &str, ok: bool| crate::signin::SignIn { account: a.into(), commercial: ok, verified: ok, ..Default::default() };
        let usage = || vec![week("lapsed", Harness::Claude, 1.0, None), week("team", Harness::Claude, 60.0, None)];
        let board = Board { usage: usage(), sign_ins: vec![signed("team", true), signed("lapsed", false)], ..Board::default() };
        assert_eq!(names(&options_of(&cfg, &board).groups[0].picks), ["team"], "however much room the other has");
        let both = Board { usage: usage(), sign_ins: vec![signed("team", true), signed("lapsed", true)], ..Board::default() };
        assert_eq!(names(&options_of(&cfg, &both).groups[0].picks), ["lapsed", "team"]);
        assert_eq!(options_of(&cfg, &Board { sign_ins: vec![signed("team", false), signed("lapsed", false)], ..Board::default() }).groups[0].picks, []);

        // Signed in to another plan since the window was told: the start says so and doesn't go.
        let spec = |account: &str, by: Option<&str>| StartSpec { lane_id: "/kestrel/app".into(), account: account.into(), place: Place::Terminal, prompt: String::new(), model: None, effort: None, worktree: false, todos: Vec::new(), from: None, helper: false, report: false, incognito: false, picked_by: by.map(String::from) };
        let may = |account: &str, by: Option<&str>, project: &str| ensure_may_take(&board, &cfg, &spec(account, by), project, NOW).map_err(|e| e.to_string());
        assert_eq!(may("team", Some("sealed-pair"), "Kestrel"), Ok(()));
        assert!(may("lapsed", Some("sealed-pair"), "Kestrel").unwrap_err().starts_with("lapsed isn't signed in to a commercial plan now, which the boundary sealed needs"));
        assert!(may("lapsed", Some("auto"), "Kestrel").is_err(), "Auto goes by the project's group there");
        assert!(may("solo", Some("sealed"), "Kestrel").is_err(), "a boundary started on by its name");
        // Auto elsewhere goes by no group, an account picked by name is yours to pick, and a group
        // that's gone since has nothing to say.
        assert_eq!(may("lapsed", Some("auto"), "Atlas"), Ok(()));
        assert_eq!(may("lapsed", None, "Kestrel"), Ok(()));
        assert_eq!(may("lapsed", Some("renamed"), "Kestrel"), Ok(()));
    }

    /// Right after a relaunch the board has no sign-ins yet, and a boundary's group had nobody in every
    /// window for up to a minute (seen live, 2027-01-01).
    #[test]
    fn start_options_ask_for_a_boundarys_sign_ins_the_board_hasnt_read() {
        let mut cfg = Config { accounts: vec![account("team", "claude"), account("second", "claude"), AccountCfg { disabled: true, ..account("off", "claude") }, account("solo", "claude"), account("club", "claude")], ..Config::default() };
        cfg.boundaries = vec![
            BoundaryCfg { name: "sealed".into(), accounts: vec!["team".into(), "second".into(), "off".into()], ..BoundaryCfg::default() },
            BoundaryCfg { name: "apart".into(), accounts: vec!["club".into()], require_commercial: false, ..BoundaryCfg::default() },
        ];
        let asked = |read: &[&str]| {
            let sign_ins = read.iter().map(|a| crate::signin::SignIn { account: a.to_string(), ..Default::default() }).collect();
            unread_members(&cfg, &Board { sign_ins, ..Board::default() }).iter().map(|a| a.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(asked(&[]), ["team", "second"]);
        assert_eq!(asked(&["team"]), ["second"], "one that's been read isn't asked again, whatever it said");
        assert_eq!(asked(&["team", "second"]), Vec::<String>::new());
    }

    #[test]
    fn a_device_that_sends_no_picks_is_asked_for_its_first() {
        let account = listed(&account("studio", "claude"), None);
        let group = |name: &str| crate::start::RoutingGroup { name: name.into(), ..Default::default() };
        let older = StartOptions { accounts: vec![account.clone()], groups: vec![group("fast"), group("empty")], ..Default::default() };
        let answer = |asked: &codealong_peer::api::params::StartPick| {
            assert!(asked.chat && asked.folder.is_empty(), "asked for no worktree: {asked:?}");
            let model = (asked.account == "fast").then(|| "sonnet".to_string());
            (asked.account != "empty").then(|| StartSpec { lane_id: "/chats".into(), account: "studio".into(), place: Place::Background, prompt: String::new(), model, effort: None, worktree: false, todos: Vec::new(), from: None, helper: false, report: false, incognito: false, picked_by: None })
        };
        let mut options = older.clone();
        ask_picks(&mut options, answer);
        assert_eq!(names(&options.auto_picks), ["studio"]);
        assert_eq!(options.groups[0].picks.iter().map(|p| (p.account.as_str(), p.model.as_deref())).collect::<Vec<_>>(), [("studio", Some("sonnet"))]);
        assert_eq!(options.groups[1].picks, []);
        // One that sent its own, or that can't start anything, isn't asked.
        let never = |_: &codealong_peer::api::params::StartPick| -> Option<StartSpec> { panic!("asked") };
        ask_picks(&mut options, never);
        let mut idle = StartOptions { accounts: vec![StartAccount { places: Vec::new(), ..account }], ..older };
        ask_picks(&mut idle, never);
    }
}
