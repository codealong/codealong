//! Which of a routing group's accounts starts a session, on which model and effort: the group's
//! strategy over its members that can (`pick_from_group`), by their usage (auto.rs), the sessions
//! running on them and the boundary the group is in; and what Auto comes to, by the group a project
//! has for it, or none (`resolve_group`).

use std::path::Path;

use super::auto::{auto_model, auto_pick_indexed, in_buffer, near_limit, pace_pick_indexed, preferred_names, refused_accounts, Candidate, PaceCandidate, FAMILIES, PACE_ACTIVE_MS};
use super::{harness_of, ordered_places, Place};
use crate::config::{self, AccountCfg, Config};
use crate::model::{Board, Harness, Lane, Session, Usage};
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

/// The sessions on this Mac's `lanes`, flattened.
pub fn all_sessions(lanes: &[Lane]) -> Vec<Session> {
    lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| l.sessions.iter().cloned()).collect()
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
/// `gpt-5.4-mini`) don't double-charge one session. `src/start.ts` `sessionMatchesMember` has the
/// same rule.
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
    pick_from_group_with(group, cfg, usages, sessions, recent, places, model, avoid, now, keep, |a| ordered_places(a, home).ok().filter(|p| !p.is_empty()))
}

#[allow(clippy::too_many_arguments)]
fn pick_from_group_with(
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
    places_for: impl Fn(&AccountCfg) -> Option<Vec<Place>>,
) -> Option<GroupPick> {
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
        .filter_map(|a| places_for(a).map(|p| (a, p)))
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
        .filter(|(a, offered, _, _, _)| {
            (places.is_empty() || places.iter().any(|p| offered.contains(p)))
                && asked_model.is_none_or(|m| crate::harness::of(a).is_some_and(|h| h.offers_model(a, m)))
        })
        .map(|(a, _, member_model, effort, pref)| {
            let explicit_model = asked_model.or(member_model).map(str::to_string);
            let check_model = explicit_model.clone().or_else(|| crate::harness::of(a).and_then(|h| h.default_model(a)));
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
    let picked = |m: &Member| GroupPick { account: m.account.name.clone(), model: m.explicit_model.clone(), effort: m.effort.clone(), roomy: m.roomy };
    let by_usage = |slice: &[&Member]| -> Option<GroupPick> {
        let cs: Vec<Candidate> = slice
            .iter()
            .map(|m| Candidate { name: &m.account.name, preferred: m.preferred, model: m.check_model.as_deref(), usage_cap: m.account.usage_cap, buffer: cfg.routing.buffer })
            .collect();
        let (idx, _) = auto_pick_indexed(&cs, usages, now)?;
        slice.get(idx).map(|m| picked(m))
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
            let (idx, _) = pace_pick_indexed(&cs, usages, now)?;
            pool.get(idx).map(|m| picked(m))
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
        config::RoutingStrategy::RoundRobin => pool.iter().min_by_key(|m| last_member(m)).map(|m| picked(m)),
        // The members in their order, each until it's within its buffer; once every one is, the
        // buffers are the sessions' running there, so the most room.
        config::RoutingStrategy::Fallback => match pool.iter().find(|m| m.clear) {
            Some(m) => Some(picked(m)),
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
    let trimmed = name.trim();
    let synthesized;
    let group = match trimmed {
        "" | "auto" => match config::auto_group(cfg, project) {
            "" => { synthesized = config::RoutingGroupCfg { name: "auto".into(), strategy: config::RoutingStrategy::Usage, members: Vec::new() }; &synthesized }
            auto_name => cfg.routing.groups.iter().find(|g| g.name == auto_name)?,
        },
        _ => if let Some(g) = cfg.routing.groups.iter().find(|g| g.name == trimmed) {
            g
        } else {
            synthesized = crate::boundary::as_group(cfg, trimmed)?;
            &synthesized
        },
    };
    let usages = board.map(|b| b.usage.as_slice()).unwrap_or(&[]);
    let sessions = board.map(|b| all_sessions(&b.lanes)).unwrap_or_default();
    let recent = board.map(|b| recent_sessions(&b.lanes, reviews_only)).unwrap_or_default();
    // Fail closed when a routing group shares a boundary's name or sits inside a commercial boundary.
    let same_b = crate::boundary::named(cfg, group.name.trim());
    let qualifies = |a: &AccountCfg| qualifies_on(board, a, now);
    let in_comm_boundary = same_b.or_else(|| crate::boundary::of_group(cfg, group)).filter(|b| b.require_commercial);
    if let Some(b) = in_comm_boundary.filter(|_| !cfg.accounts.iter().any(|a| (group.members.is_empty() || group.members.iter().any(|m| m.account.trim() == a.name)) && same_b.is_none_or(|sb| crate::boundary::lists(sb, &a.name)) && qualifies(a))) {
        return Some(Err(format!("no member of the boundary {} is on a sign-in that qualifies now (`codealong config check` says why)", b.name.trim())));
    }
    let keep = |a: &AccountCfg| keep(a) && same_b.is_none_or(|b| crate::boundary::lists(b, &a.name)) && (in_comm_boundary.is_none() || qualifies(a));
    let picked = pick_from_group_with(group, cfg, usages, &sessions, &recent, places, model, avoid, now, keep, places_for).ok_or_else(|| format!("no account in {} can start a session there", group.name));
    Some(picked.map(|p| with_auto_model(p, cfg, usages)))
}

/// Whether `a`'s sign-in qualifies for a boundary group now (boundary.rs): the board's word for it,
/// which the engine keeps fresh, else what's kept, never asked here.
pub(crate) fn qualifies_on(board: Option<&Board>, a: &AccountCfg, now: i64) -> bool {
    match board.and_then(|b| b.sign_ins.iter().find(|s| s.account == a.name)) {
        Some(s) => s.qualifies(),
        None => crate::signin::current(a, now, crate::signin::Ask::Never).qualifies(),
    }
}

/// `p` on Auto's model (`auto_model`) where its member names none.
pub(super) fn with_auto_model(p: GroupPick, cfg: &Config, usages: &[Usage]) -> GroupPick {
    if p.model.is_some() {
        return p;
    }
    let Some(a) = cfg.accounts.iter().find(|a| a.name == p.account) else { return p };
    let default = crate::harness::of(a).and_then(|h| h.default_model(a));
    let model = auto_model(default.as_deref(), usages.iter().find(|u| u.account == a.name), a.usage_cap);
    GroupPick { model, ..p }
}

/// Auto's account, by the quick panel's rule (`auto_pick`, or the group `config::auto_group` names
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
