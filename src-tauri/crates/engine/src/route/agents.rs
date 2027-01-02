//! What a start the quick panel suggests goes on: the agent the decision model picked by your
//! routing rules, or one that reaches the service the work needs, come down to an account and a
//! model as the accounts stand now (`starts_on`). The model names a harness and a model, by an
//! account that had room in the panel's project; which account it is in the project the start is in
//! is the group's there to say, as a start on Auto has it (start/groups.rs).

use std::collections::{BTreeMap, BTreeSet};

use crate::config::{AccountCfg, Config};
use crate::model::{Board, Harness};
use crate::start::{resolve_group, resolve_own, GroupPick};
use codealong_peer::api::{Route, StartOn};

/// What the starts `route` suggests go on, by the project each is in, and under no name for a chat
/// in none: only where the model picked an agent, or the work needs a service, and an account can
/// take it. Any other start is the panel's own choice.
pub(super) fn starts_on(route: &Route, cfg: &Config, board: &Board, now: i64) -> BTreeMap<String, StartOn> {
    let suggested = |l: &&crate::model::Lane| !l.starts_chats && (route.lanes.iter().any(|p| p.id == l.id) || route.repos.iter().any(|p| p.id == format!("{}/{}", l.project, l.repo)));
    let projects: BTreeSet<&str> = board.lanes.iter().filter(suggested).map(|l| l.project.as_str()).collect();
    projects.into_iter().map(Some).chain([None]).filter_map(|p| Some((p.unwrap_or_default().to_string(), start_on(route, cfg, board, p, now)?))).collect()
}

fn start_on(route: &Route, cfg: &Config, board: &Board, project: Option<&str>, now: i64) -> Option<StartOn> {
    // A project with rules of its own has its own answer, which can be none.
    let picks = project.and_then(|p| route.project_agents.get(p)).unwrap_or(&route.agents);
    let needs = route.needs.as_ref().filter(|n| !n.accounts.is_empty());
    let reaches = |a: &AccountCfg| needs.is_none_or(|n| n.accounts.contains(&a.name));
    let on = |p: GroupPick, by: Option<&str>| StartOn { account: p.account, model: p.model, picked_by: by.map(str::to_string) };
    let group = |name: &str, model: Option<&str>, keep: &dyn Fn(&AccountCfg) -> bool| resolve_group(cfg, Some(board), name, project, &[], model, None, false, now, keep).and_then(Result::ok).map(|p| on(p, Some(name)));
    // Auto's in the project, from the accounts `keep` takes. Only where the group it goes by there has
    // none of them does it look past the group: one that has some and can't start them now (their
    // sign-ins no longer qualify for its boundary, say) leaves the start to the panel's own choice.
    let autos = crate::config::auto_group(cfg, project);
    let auto = |model: Option<&str>, keep: &dyn Fn(&AccountCfg) -> bool| group("auto", model, keep).or_else(|| (!group_has(cfg, autos, keep)).then(|| resolve_own(cfg, Some(board), model, now, keep)).flatten().map(|p| on(p, None)));
    // The service is what the work can't do without, so one that reaches it, whatever it's on.
    let any_that_reaches = || needs.and_then(|_| auto(None, &reaches));
    let Some(pick) = picks.first() else { return any_that_reaches() };
    if cfg.routing.groups.iter().any(|g| g.name == pick.account) {
        // The same of a group your rule names: work it was to keep on its accounts stays off others.
        let past = || (!group_has(cfg, &pick.account, &reaches)).then(any_that_reaches).flatten();
        return group(&pick.account, None, &reaches).or_else(past);
    }
    let named = cfg.accounts.iter().find(|a| a.name == pick.account);
    let harness = Harness::from_config(named.map_or(&pick.account, |a| &a.harness));
    let of_it = |a: &AccountCfg| Harness::from_config(&a.harness) == harness && reaches(a);
    auto(pick.model.as_deref(), &of_it).or_else(any_that_reaches)
}

/// Whether the routing group `name` has an account `keep` takes, turned on; false for no group's name.
fn group_has(cfg: &Config, name: &str, keep: &dyn Fn(&AccountCfg) -> bool) -> bool {
    let Some(g) = cfg.routing.groups.iter().find(|g| g.name == name) else { return false };
    cfg.accounts.iter().any(|a| !a.disabled && (g.members.is_empty() || g.members.iter().any(|m| m.account == a.name)) && keep(a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, ProjectCfg, RoutingGroupCfg};
    use crate::model::{Meter, Severity, Usage};
    use codealong_peer::api::{Action, AgentPick, NeedPick, Pick};

    const NOW: i64 = 1_800_000_000_000;

    fn account(name: &str, harness: &str) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: format!("/nonexistent/{name}"), command: Some(name.into()), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    fn used(name: &str, harness: Harness, percent: f64) -> Usage {
        let week = Meter { key: "week".into(), label: "Week".into(), window: "Weekly, all models".into(), percent, resets_at: None, severity: Severity::Normal, model: None };
        Usage { account: name.into(), harness, plan: None, meters: vec![week], as_of: Some(NOW), error: None, needs_sign_in: false, loading: false, no_limits: false, preferred: false, rate_limited: false, extra_usable: None, signed_in_as: None }
    }

    fn group(name: &str, members: &[&str]) -> RoutingGroupCfg {
        RoutingGroupCfg { name: name.into(), members: members.iter().map(|a| GroupMemberCfg { account: a.to_string(), model: String::new(), effort: String::new() }).collect(), ..RoutingGroupCfg::default() }
    }

    /// An answer that picks nothing.
    fn nothing() -> Route {
        Route {
            action: Action::Start, actions: vec![(Action::Start, 1.0)], sessions: Vec::new(), no_session: 0.0, lanes: Vec::new(), no_repo: 0.0, repos: Vec::new(), own_worktree: 0.0, own_worktree_asked: 0.0, habit: Default::default(), duplicate: None, teammate: None,
            agents: Vec::new(), project_agents: BTreeMap::new(), needs: None, starts: BTreeMap::new(), bots: Vec::new(), standalone: 1.0, model: "test".into(), ms: 0, input_tokens: 0,
        }
    }

    fn picked(account: &str, model: Option<&str>) -> Vec<AgentPick> {
        vec![AgentPick { account: account.into(), model: model.map(String::from), p: 0.9 }]
    }

    fn on(account: &str, model: Option<&str>) -> Option<StartOn> {
        by("auto", account, model)
    }

    fn by(who: &str, account: &str, model: Option<&str>) -> Option<StartOn> {
        Some(StartOn { account: account.into(), model: model.map(String::from), picked_by: Some(who.into()) })
    }

    /// From outside the project's group, which then didn't pick it.
    fn past(account: &str, model: Option<&str>) -> Option<StartOn> {
        Some(StartOn { account: account.into(), model: model.map(String::from), picked_by: None })
    }

    /// Kestrel's own group is the work account's; the rest go by Auto's rule.
    fn setup() -> (Config, Board) {
        let mut cfg = Config { accounts: vec![account("solo", "claude"), account("work", "claude"), account("codex", "codex")], ..Config::default() };
        cfg.routing.groups = vec![group("for-work", &["work"]), group("fast", &["codex"])];
        cfg.projects = vec![ProjectCfg { name: "Kestrel".into(), default: Some("for-work".into()), ..ProjectCfg::default() }];
        let lane = |id: &str, project: &str| crate::model::Lane { project: project.into(), repo: "app".into(), ..crate::fixtures::lane(id, Vec::new()) };
        let board = Board { lanes: vec![lane("/kestrel/app", "Kestrel"), lane("/atlas/app", "Atlas")], usage: vec![used("solo", Harness::Claude, 5.0), used("work", Harness::Claude, 70.0), used("codex", Harness::Codex, 20.0)], ..Board::default() };
        (cfg, board)
    }

    #[test]
    fn a_suggested_agent_stays_in_the_group_of_the_project_its_start_is_in() {
        let (cfg, board) = setup();
        let pick = |id: &str| Pick { id: id.into(), p: 0.5 };
        let route = Route { agents: picked("solo", Some("opus")), repos: vec![pick("Kestrel/app"), pick("Atlas/app")], ..nothing() };
        let starts = starts_on(&route, &cfg, &board, NOW);
        // The account with the most room elsewhere, and the work account where the group is its.
        assert_eq!(starts.get("Atlas").cloned(), on("solo", Some("opus")));
        assert_eq!(starts.get("Kestrel").cloned(), on("work", Some("opus")));
        assert_eq!(starts.get("").cloned(), on("solo", Some("opus")), "a chat is in no project");
        // An agent the project's group has none of is still the one your rule asked for.
        let codex = Route { agents: picked("codex", None), ..nothing() };
        assert_eq!(start_on(&codex, &cfg, &board, Some("Kestrel"), NOW), past("codex", None));
    }

    #[test]
    fn a_projects_own_rules_answer_for_it_and_can_answer_none() {
        let (cfg, board) = setup();
        let route = Route { agents: picked("solo", None), project_agents: [("Atlas".to_string(), picked("fast", None)), ("Kestrel".to_string(), Vec::new())].into(), ..nothing() };
        assert_eq!(start_on(&route, &cfg, &board, Some("Atlas"), NOW), by("fast", "codex", None));
        assert_eq!(start_on(&route, &cfg, &board, Some("Kestrel"), NOW), None);
        assert_eq!(start_on(&route, &cfg, &board, None, NOW), on("solo", None));
        assert_eq!(start_on(&nothing(), &cfg, &board, None, NOW), None, "nothing picked");
    }

    #[test]
    fn work_that_needs_a_service_starts_on_an_account_that_reaches_it() {
        let (cfg, board) = setup();
        let needs = |accounts: &[&str]| Some(NeedPick { name: "Mail".into(), accounts: accounts.iter().map(|a| a.to_string()).collect(), model: None, p: 0.9 });
        let at = |project: &str, r: Route| start_on(&r, &cfg, &board, Some(project), NOW);
        // With no agent picked, the one Auto would start of them.
        assert_eq!(at("Atlas", Route { needs: needs(&["work", "solo"]), ..nothing() }), on("solo", None));
        // An agent or a group with none that reaches it gives way to one that does.
        assert_eq!(at("Atlas", Route { agents: picked("solo", Some("opus")), needs: needs(&["codex"]), ..nothing() }), on("codex", None));
        assert_eq!(at("Atlas", Route { agents: picked("fast", None), needs: needs(&["work"]), ..nothing() }), on("work", None));
        // In a project with a group of its own, that group's, though the answer leads with another:
        // in All projects it's worked out for no project (the review of #1442).
        assert_eq!(at("Kestrel", Route { needs: needs(&["solo", "work"]), ..nothing() }), on("work", None));
        assert_eq!(at("Kestrel", Route { agents: picked("solo", Some("opus")), needs: needs(&["solo", "work"]), ..nothing() }), on("work", Some("opus")));
        // And past it only for a service none of the group's reach.
        assert_eq!(at("Kestrel", Route { needs: needs(&["solo"]), ..nothing() }), past("solo", None));
    }

    /// A group that has the agent, on sign-ins its boundary won't take now, was passed over for an
    /// account outside the boundary (the review of #1442).
    #[test]
    fn a_suggested_start_never_leaves_a_boundary_whose_sign_ins_lapsed() {
        let (mut cfg, mut board) = setup();
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "sealed".into(), accounts: vec!["work".into()], ..Default::default() }];
        let signed = |ok: bool| vec![crate::signin::SignIn { account: "work".into(), commercial: ok, verified: ok, ..Default::default() }];
        let claude = Route { agents: picked("solo", Some("opus")), ..nothing() };
        let mail = Route { needs: Some(NeedPick { name: "Mail".into(), accounts: vec!["solo".into(), "work".into()], model: None, p: 0.9 }), ..nothing() };
        board.sign_ins = signed(true);
        assert_eq!([&claude, &mail].map(|r| start_on(r, &cfg, &board, Some("Kestrel"), NOW).unwrap().account), ["work", "work"]);
        board.sign_ins = signed(false);
        assert_eq!([&claude, &mail].map(|r| start_on(r, &cfg, &board, Some("Kestrel"), NOW)), [None, None]);
        // Nor does one your rule put on the boundary's group, in a project Auto doesn't keep to it in,
        // or a chat (the review of #1450).
        let ruled = Route { agents: picked("for-work", None), needs: mail.needs.clone(), ..nothing() };
        assert_eq!([Some("Atlas"), None].map(|p| start_on(&ruled, &cfg, &board, p, NOW)), [None, None]);
        board.sign_ins = signed(true);
        assert_eq!(start_on(&ruled, &cfg, &board, Some("Atlas"), NOW), by("for-work", "work", None));
    }
}
