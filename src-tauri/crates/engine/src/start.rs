//! Starting a session from Codealong. Codealong only launches: the harness runs the session,
//! makes a worktree when you ask it to, and the session reaches the board through its adapter
//! like any other. See *Surfaces*, New session.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use serde::Serialize;

use crate::attachments::{self, Style};
use crate::config::{self, AccountCfg, Config};
use crate::engine::Handle;
use crate::harness::{Adapter, StartAsk};
use crate::launch;
use crate::model::{Board, Harness, Lane, Origin, Session, Usage};
use crate::todos::PendingStart;
use crate::util::{home, now_ms, tilde};

/// The environment variable a terminal start hands the prompt over in. The command Codealong
/// types stays short and needs no quoting, whatever the prompt holds.
pub const PROMPT_VAR: &str = "CODEALONG_PROMPT";
/// The session's key (`claude:<account>:<id>`), set in a terminal start's environment so the
/// `codealong` command can tell which session runs it (`whoami`).
pub const SESSION_VAR: &str = "CODEALONG_SESSION";
/// The images folder, for `--add-dir`, when the prompt has images. Its path has a space in it.
pub const IMAGES_VAR: &str = "CODEALONG_IMAGES";
/// The attached files' folder, for `--add-dir`, when the prompt has other files.
pub const FILES_VAR: &str = "CODEALONG_FILES";

/// What a start asks for and gets back goes between devices too (a phone starts sessions on your
/// Macs), so those types are in codealong-peer.
pub use codealong_peer::api::{GroupMember, ModelOption, Place, PlaceOption, ResumeIn, RoutingGroup, StartAccount, StartOptions, StartSpec, Started};

mod auto;
use auto::{auto_pick_indexed, in_buffer, pace_pick_indexed, PaceCandidate, FAMILIES, PACE_ACTIVE_MS};
pub use auto::{auto_model, auto_pick, limit_moves, near_limit, preferred_names, refused_accounts, spends, AutoPick, AutoReason, Candidate, BUFFER};
pub(crate) use auto::budget;

/// What a start does. `--snapshot --start-plan` prints it.
#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Plan {
    /// A new terminal window at `cwd`, with `env` set in its shell, typing `input`; `behind` your
    /// windows for a Background start of a harness with no background service of its own.
    Terminal { cwd: PathBuf, input: String, env: Vec<(String, String)>, behind: bool },
    /// `command` run by the login shell at `cwd`: a Claude Code background session. Its
    /// arguments are quoted in the command itself: the service the session runs under may start
    /// from this shell and keep its environment, so nothing is handed over in that.
    Background { cwd: PathBuf, command: String },
    /// A link the Claude app opens.
    ClaudeApp { url: String },
    /// A link the Codex app opens; with a prompt, a thread Codealong makes there, on `model` and
    /// `effort` where they're asked for (`Adapter::app_takes_model`).
    CodexApp { url: String, model: Option<String>, effort: Option<String> },
    /// A session Codealong runs over the account's ACP adapter, on `prompt`.
    Hosted { account: String, cwd: PathBuf, prompt: String, model: Option<String>, effort: Option<String> },
}

fn harness_of(a: &AccountCfg) -> Harness {
    Harness::from_config(&a.harness)
}

fn adapter_of(a: &AccountCfg) -> &'static dyn Adapter {
    crate::harness::adapter(harness_of(a))
}

/// Where an account can start a session now, the usual place first, or why it can't: the places
/// its harness offers it (`Adapter::places`) less those that run its command line while that
/// isn't on this Mac (`Adapter::missing_cli`): the terminal and the background, and Codealong's
/// own sessions where the account's adapter is that command line (OpenCode's `opencode acp`, not
/// an adapter package or config.toml's `acp`). The Claude app and the Codex app each run one
/// account, the one in the default folder (`~/.claude`, `~/.codex`), with no command line of yours.
pub fn places_of(a: &AccountCfg, home: &Path) -> std::result::Result<Vec<Place>, String> {
    let adapter = adapter_of(a);
    let mut offered = adapter.places(a, home)?;
    // In Codealong runs on the account's ACP adapter: until there is one (the app installs the
    // packages at launch, `codealong install` does too), a start there would only say to
    // install it, and a phone, which starts there first, goes elsewhere instead.
    offered.retain(|&p| p != Place::Codealong || crate::acp::adapter_command(a).is_ok());
    match adapter.missing_cli(a, home) {
        Some(cli) => without_cli(a, offered, cli),
        None => match adapter.cli_unavailable(a, home) {
            Some(why) => without_cli_why(a, offered, adapter.spec().program.unwrap_or(""), Some(why)),
            None => Ok(offered),
        },
    }
}

/// `offered` less the places that run `cli`, the account's command line that isn't here
/// (`places_of`), or why none is left.
fn without_cli(a: &AccountCfg, offered: Vec<Place>, cli: &str) -> std::result::Result<Vec<Place>, String> {
    without_cli_why(a, offered, cli, None)
}

fn without_cli_why(a: &AccountCfg, offered: Vec<Place>, cli: &str, why: Option<String>) -> std::result::Result<Vec<Place>, String> {
    let runs_cli = |p: &Place| match p {
        Place::Terminal | Place::Background => true,
        Place::Codealong => !cli.is_empty() && crate::acp::adapter_command(a).is_ok_and(|(command, _)| crate::detect::program_of(&command) == Some(cli)),
        Place::ClaudeApp | Place::CodexApp => false,
    };
    let left: Vec<Place> = offered.into_iter().filter(|p| !runs_cli(p)).collect();
    if left.is_empty() {
        return Err(why.unwrap_or_else(|| format!("{cli}, {}'s command line, isn't on this machine, so {} can't start sessions from Codealong until it's installed (Settings › Accounts).", harness_of(a).word(), a.name)));
    }
    Ok(left)
}

/// A notice for each enabled account whose command line is installed but can't start sessions
/// Codealong reads right now (`Adapter::cli_unavailable`), one per harness. Calls
/// `cli_unavailable` directly without `missing_cli` so board publishing never triggers a blocking
/// login-shell probe (`detect::shell_finds`); `cli_unavailable` returns `None` when the CLI isn't
/// installed.
pub fn cli_unavailable_notices(accounts: &[AccountCfg], home: &Path) -> Vec<crate::model::Notice> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for a in accounts.iter().filter(|a| !a.disabled) {
        let adapter = adapter_of(a);
        let Some(why) = adapter.cli_unavailable(a, home) else { continue };
        let harness = adapter.harness();
        if !seen.insert(harness) {
            continue;
        }
        out.push(crate::model::Notice {
            key: format!("cli:{}", harness.config()),
            title: format!("{} CLI can't start sessions", harness.word()),
            text: why,
            ..Default::default()
        });
    }
    out
}

/// Why an account's `start` can't be where its sessions start, in words. It goes by the places
/// its harness offers it, not by what's installed now (`places_of`): config.toml isn't wrong
/// while a command line is missing, and Settings saves the rest.
pub fn check_start(a: &AccountCfg, place: &str, home: &Path) -> std::result::Result<(), String> {
    let offered = adapter_of(a).places(a, home).unwrap_or_default();
    let words = |ps: &[Place]| ps.iter().map(|p| format!("\"{}\"", p.word())).collect::<Vec<_>>().join(", ");
    match Place::from_word(place) {
        _ if offered.is_empty() => Err(format!("{} can't start sessions from Codealong, so it takes no start.", a.name)),
        Some(p) if offered.contains(&p) => Ok(()),
        _ => Err(format!("{} can start sessions in {}; \"{}\" isn't one of them.", a.name, words(&offered), place.trim())),
    }
}

/// The places an account offers, with the one its `start` names first.
pub fn ordered_places(a: &AccountCfg, home: &Path) -> std::result::Result<Vec<Place>, String> {
    let mut places = places_of(a, home)?;
    if let Some(i) = a.start.as_deref().and_then(Place::from_word).and_then(|p| places.iter().position(|&q| q == p)) {
        let p = places.remove(i);
        places.insert(0, p);
    }
    Ok(places)
}

/// The places a session starts in out of sight: under its harness's background service, or in
/// Codealong.
pub const OUT_OF_SIGHT: [Place; 2] = [Place::Background, Place::Codealong];

/// Where one of `a`'s sessions starts out of sight: under its harness's background service, else
/// in Codealong, else in a terminal behind your windows (Background, for a harness with no
/// service of its own). Helpers (`codealong start --helper`) start there unless told where;
/// automatic reviews go where `[reviews] start` says (autoreview.rs `review_places`).
pub fn out_of_sight(a: &AccountCfg, home: &Path) -> Option<Place> {
    out_of_sight_of(a, &ordered_places(a, home).unwrap_or_default())
}

/// Where one of `a`'s sessions that isn't running goes on out of sight, of the places it can go
/// on in (`resume_places`), in `out_of_sight`'s order: for a resume Codealong makes by itself on a
/// message from a session it started (send/wake.rs `wakes`).
pub fn resume_out_of_sight(a: &AccountCfg, home: &Path) -> Option<Place> {
    out_of_sight_of(a, &resume_places(a, home))
}

fn out_of_sight_of(a: &AccountCfg, offered: &[Place]) -> Option<Place> {
    let service = crate::harness::of(a).is_some_and(|h| h.background().is_some());
    let order = if service { OUT_OF_SIGHT } else { [Place::Codealong, Place::Background] };
    order.into_iter().find(|p| offered.contains(p))
}

/// Where one of an account's sessions that isn't running can go on (`resume`): the places it
/// starts sessions in that its harness can take a session up again in (`Adapter::resumes_in`),
/// in the same order.
pub fn resume_places(a: &AccountCfg, home: &Path) -> Vec<Place> {
    let adapter = adapter_of(a);
    ordered_places(a, home).unwrap_or_default().into_iter().filter(|&p| adapter.resumes_in(p)).collect()
}

/// Where a stopped session goes on when no place was named (`send.rs` `Route::Resume`): in
/// Codealong when the account offers it, else a terminal, else its first resume place.
pub(crate) fn default_resume_place(a: &AccountCfg, home: &Path) -> Place {
    let offered = resume_places(a, home);
    [Place::Codealong, Place::Terminal].into_iter().find(|p| offered.contains(p)).or_else(|| offered.first().copied()).unwrap_or(Place::Terminal)
}

/// Where a start from the quick panel opened becomes `start` for `names`: the account it ran on,
/// or for Auto the accounts Auto picks among. So the panel opens there next time, and
/// `codealong start` without `--in` starts there too. An account that can't start there, or
/// already does, is left as it is, and config.toml isn't written when none changes.
pub fn keep_place(names: &[String], place: Place) -> Result<()> {
    let changed = place_changes(&config::current()?.accounts, names, place, &home());
    if changed.is_empty() {
        return Ok(());
    }
    config::save_start(&changed, place.word())
}

/// The accounts among `names` whose `start` would become `place` (`keep_place`).
pub fn place_changes(accounts: &[AccountCfg], names: &[String], place: Place, home: &Path) -> Vec<String> {
    accounts
        .iter()
        .filter(|a| names.contains(&a.name) && a.start.as_deref().and_then(Place::from_word) != Some(place) && check_start(a, place.word(), home).is_ok())
        .map(|a| a.name.clone())
        .collect()
}

/// Where each account can start a session, as the sheet offers it. `default_model` reads an
/// account's default model. The places keep their order whatever the account's `start` says
/// (`chosen` says that), so the quick panel's places hold still as a start there changes it.
pub fn options(accounts_in: &[AccountCfg], terminal: &str, codex_projects: Vec<String>, home: &Path, default_model: impl Fn(&AccountCfg) -> Option<String>) -> StartOptions {
    let accounts = accounts_in.iter().map(|a| account_options(a, places_of(a, home), terminal, || default_model(a), || adapter_of(a).models(a))).collect();
    // Devices that read the lists from here, before each account had its own, start Claude Code.
    let (claude_models, claude_efforts) = crate::harness::legacy_claude_lists(accounts_in);
    StartOptions { accounts, codex_projects, claude_models, claude_efforts, groups: Vec::new(), auto_group: String::new(), project_defaults: Default::default() }
}

/// An account as the sheet offers it, given the places it can start in and what reads its
/// models: `options` asks this Mac for both (`places_of`, its harness's list), and the made-up
/// Mac the browser checks run against says its own (fixture.rs). The rest is what its harness
/// does everywhere.
pub fn account_options(a: &AccountCfg, places: std::result::Result<Vec<Place>, String>, terminal: &str, default_model: impl FnOnce() -> Option<String>, models: impl FnOnce() -> Vec<ModelOption>) -> StartAccount {
    let harness = harness_of(a);
    let (places, unavailable) = match places {
        Ok(ps) => (ps, None),
        Err(why) => (Vec::new(), Some(why)),
    };
    let adapter = adapter_of(a);
    let resumes = places.iter().copied().filter(|&p| adapter.resumes_in(p)).collect();
    let places = places
        .into_iter()
        .map(|place| {
            let label = match place {
                Place::Terminal => terminal.to_string(),
                Place::Background => "Background".into(),
                Place::ClaudeApp => "Claude app".into(),
                Place::CodexApp => "Codex app".into(),
                Place::Codealong => "Codealong".into(),
            };
            let background = place == Place::Background;
            PlaceOption { place, label, behind: background && adapter.background().is_none(), service: background && adapter.background().is_some(), isolates_in: Vec::new() }
        })
        .collect();
    let chosen = a.start.as_deref().and_then(Place::from_word);
    // What its command line takes; an account with nowhere to start is asked nothing.
    let tuned = adapter.takes_model() && unavailable.is_none();
    StartAccount {
        name: a.name.clone(),
        harness,
        places,
        chosen,
        unavailable,
        default_model: if tuned { default_model() } else { None }, default_effort: None, default_effort_from: None,
        preferred: false,
        usage_cap: a.usage_cap,
        buffer: None,
        models: if tuned { models() } else { Vec::new() },
        efforts: if tuned { listed(adapter.efforts()) } else { Vec::new() },
        worktree: adapter.makes_worktrees(),
        codealong_worktree: true,
        resumes,
        switches_model: tuned && adapter.model_command().is_some(),
        switches_effort: tuned && !adapter.efforts().is_empty() && adapter.effort_command().is_some(),
        switches_mid_turn: tuned && adapter.switches_mid_turn(),
        switches_in_app: tuned && matches!(adapter.app_way(), Some(crate::send::Route::Own(own)) if own.switches()),
    }
}

fn listed(list: &[(&str, &str)]) -> Vec<ModelOption> {
    list.iter().map(|(id, label)| ModelOption::new(*id, *label)).collect()
}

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
fn with_auto_model(p: GroupPick, cfg: &Config, usages: &[Usage]) -> GroupPick {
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

/// What model names may be typed into the shell is config's to say: it checks them too.
pub use crate::config::valid_model;

/// The effort levels the harnesses' command lines take between them, lowest first.
pub fn effort_levels() -> Vec<&'static str> {
    let mut out = Vec::new();
    for adapter in crate::harness::all() {
        for (id, _) in adapter.efforts() {
            if !out.contains(id) {
                out.push(*id);
            }
        }
    }
    out
}

/// The sheet's options for the accounts in `cfg` that aren't turned off.
pub fn options_for(cfg: &Config) -> StartOptions {
    let on: Vec<AccountCfg> = cfg.accounts.iter().filter(|a| !a.disabled).cloned().collect();
    let projects = on.iter().flat_map(|a| crate::harness::of(a).map(|h| h.app_projects(a)).unwrap_or_default()).collect();
    let mut out = options(&on, &launch::terminal_name(&cfg.apps.terminal), projects, &home(), |a| crate::harness::of(a).and_then(|h| h.default_model(a)));
    out.auto_group = cfg.routing.auto.trim().to_string();
    // By the name as written, as lanes have it.
    out.project_defaults = cfg.projects.iter().filter_map(|p| Some((p.name.clone(), p.default.as_deref().map(str::trim).filter(|d| !d.is_empty())?.to_string()))).collect();
    // Where tmux holds what's out of sight, Background opens no tab behind your windows either.
    let in_tmux = launch::out_of_sight_in_tmux(&cfg.apps.terminal, cfg.apps.tmux);
    for (a, acct) in out.accounts.iter_mut().zip(&on) {
        a.buffer = cfg.routing.buffer;
        if !a.efforts.is_empty() { (a.default_effort, a.default_effort_from) = cfg.resolved_default_effort(acct, crate::harness::of(acct).and_then(|h| h.default_effort(acct))); }
        for p in a.places.iter_mut().filter(|_| in_tmux) { p.behind = false; }
    }
    out.groups = cfg
        .routing
        .groups
        .iter()
        .map(|g| RoutingGroup {
            name: g.name.clone(),
            strategy: g.strategy.word().to_string(),
            members: g
                .members
                .iter()
                .map(|m| GroupMember { account: m.account.clone(), model: m.model.trim().to_string(), effort: m.effort.trim().to_string() })
                .collect(),
        })
        .collect();
    out
}

/// The sheet's options for the accounts config.toml has now: what a window's new-session sheet
/// and another device's get.
pub fn options_here(board: &Board) -> Result<StartOptions> {
    let cfg = config::current()?;
    let mut out = options_for(&cfg);
    note_board(&mut out, &cfg.accounts, board);
    Ok(out)
}

/// Each place's `isolates_in`: the main checkouts on `board` that a session started there moves
/// out of into a worktree of its own before it changes anything (`Adapter::isolates`), where the
/// quick panel starts it whatever work is under way there (src/quick.ts `startLaneIn`). And each
/// model's name with the version the account's sessions there show it to be (`name_versions`).
pub fn note_board(options: &mut StartOptions, accounts: &[AccountCfg], board: &Board) {
    let mains: Vec<&str> = board.lanes.iter().filter(|l| l.origin == Origin::Main).map(|l| l.path.as_str()).collect();
    for a in &mut options.accounts {
        let Some(cfg) = accounts.iter().find(|c| c.name == a.name) else { continue };
        let adapter = adapter_of(cfg);
        let ran: Vec<&str> = board.lanes.iter().filter(|l| l.device.is_none()).flat_map(|l| &l.sessions).filter(|s| s.account == a.name).filter_map(|s| s.model.as_deref()).collect();
        adapter.name_versions(cfg, &mut a.models, &ran);
        for p in &mut a.places {
            p.isolates_in = mains.iter().filter(|m| adapter.isolates(cfg, p.place, Path::new(m))).map(|m| m.to_string()).collect();
        }
    }
}

/// The account, model, effort and place a start goes on (`pick`).
#[derive(Debug, Clone, PartialEq)]
pub struct Pick {
    pub account: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub place: Place,
}

/// What `codealong start` starts on, run here or by another device's (`picked`): `account` is an
/// account, a routing group or `auto`, which picks as the quick panel does (`resolve_group`, by
/// `board`'s usage and sessions when there's one, from the group `project` has for Auto), with
/// `model` and `effort` over the group's. Without `place`, the account's own first place (the one
/// its `start` names), or for a helper one out of sight (`unnamed_place`).
#[allow(clippy::too_many_arguments)]
pub fn pick(cfg: &Config, board: Option<&Board>, account: &str, project: Option<&str>, place: Option<Place>, model: Option<&str>, effort: Option<&str>, helper: bool, now: i64, home: &Path) -> Result<Pick> {
    pick_except(cfg, board, account, project, place, model, effort, helper, now, home, None)
}

/// `pick`, leaving out the account `except` where a routing group or Auto picks and another of its
/// members can start the session: a bot's next session goes on another account than its last
/// (schedules/runner.rs `pick_for`), on the same side of the boundary groups first (`rotated`). With
/// no other to start it, it picks as `pick` does.
#[allow(clippy::too_many_arguments)]
pub fn pick_except(cfg: &Config, board: Option<&Board>, account: &str, project: Option<&str>, place: Option<Place>, model: Option<&str>, effort: Option<&str>, helper: bool, now: i64, home: &Path, except: Option<&str>) -> Result<Pick> {
    let (account, model, effort) = if account == "auto" || cfg.routing.groups.iter().any(|g| g.name == account) || crate::boundary::named(cfg, account).is_some() {
        // A helper without a place goes where it starts out of sight.
        let places = match (place, helper) {
            (Some(p), _) => vec![p],
            (None, true) => OUT_OF_SIGHT.to_vec(),
            (None, false) => Vec::new(),
        };
        // With no server's board to say where commercial boundary members stand, ask here for `resolve_group`.
        if board.is_none() {
            let target = if account == "auto" { config::auto_group(cfg, project) } else { account };
            for name in crate::boundary::target_members(cfg, target).unwrap_or_default().into_iter().filter(|n| crate::boundary::group_of(cfg, n).is_some_and(|b| b.require_commercial)) {
                if let Some(a) = cfg.accounts.iter().find(|a| a.name == name) { crate::signin::current(a, now, crate::signin::Ask::IfStale); }
            }
        }
        let resolve = |keep: &dyn Fn(&AccountCfg) -> bool| resolve_group(cfg, board, account, project, &places, model, None, false, now, keep);
        let picked = match rotated(cfg, board, now, except, &resolve) {
            Some(Ok(p)) => p,
            Some(Err(why)) if why.starts_with("no member of the boundary") => bail!("N{}.", &why[1..]),
            _ => bail!("No account can start a session there. `codealong accounts` lists them."),
        };
        (picked.account, model.map(str::to_string).or(picked.model), effort.map(str::to_string).or(picked.effort))
    } else {
        (account.to_string(), model.map(str::to_string), effort.map(str::to_string))
    };
    // Looked up with a place given too: another device's dry run goes no further than this.
    let acct = cfg.accounts.iter().find(|x| x.name == account).ok_or_else(|| anyhow!("There's no account named {account}."))?;
    let place = match place {
        Some(p) => p,
        None => unnamed_place(acct, &ordered_places(acct, home).map_err(|why| anyhow!(why))?, helper)?,
    };
    Ok(Pick { account, model, effort: effort.or_else(|| cfg.default_effort_for(acct).map(str::to_string)), place })
}

/// What a routing group or Auto picks of the members `keep` takes (`resolve_group`).
type Resolve<'a> = dyn Fn(&dyn Fn(&AccountCfg) -> bool) -> Option<std::result::Result<GroupPick, String>> + 'a;

/// What a routing group or Auto picks (`resolve`) for a start that leaves out the account `except`
/// (a bot's last, `pick_except`): another member with room on the same side of the boundary groups
/// as that one (boundary.rs `same_side`), else that one if it has room, else whichever the group
/// picks, which can be across a boundary, where a bot's start asks you first (bots/cross.rs).
/// Without `except`, whichever the group picks.
fn rotated(cfg: &Config, board: Option<&Board>, now: i64, except: Option<&str>, resolve: &Resolve) -> Option<std::result::Result<GroupPick, String>> {
    let any = |_: &AccountCfg| true;
    let Some(x) = except else { return resolve(&any) };
    let same = |a: &AccountCfg| crate::boundary::same_side(cfg, x, &a.name, qualifies_on(board, a, now));
    let other = |a: &AccountCfg| a.name != x && same(a);
    let roomy = |keep: &dyn Fn(&AccountCfg) -> bool| resolve(keep).and_then(Result::ok).filter(|p| p.roomy);
    roomy(&other).or_else(|| roomy(&same)).map(Ok).or_else(|| resolve(&any))
}

/// Where a start that names no place goes, of the places `a` starts sessions in (`offered`): its
/// first, or out of sight (`hidden`), as a helper and a schedule's run without a place ask. One
/// with nowhere out of sight (no command line here, nor an adapter in Codealong) fails rather than
/// start where it would be seen, its app, whose prompt waits there for someone to send it.
fn unnamed_place(a: &AccountCfg, offered: &[Place], hidden: bool) -> Result<Place> {
    if hidden {
        return out_of_sight_of(a, offered).ok_or_else(|| anyhow!("{} can't start a session out of sight here, only where it waits for you to send its prompt: pick where it starts.", a.name));
    }
    offered.first().copied().ok_or_else(|| anyhow!("{} can't start a session from here.", a.name))
}

/// The start `codealong start` run here would make of what another device's command was given
/// (`codealong start --device`), for that device to send back as a start: in the worktree its
/// folder is in (`~/` this Mac's home), else in its repo's main checkout here, or a chat of its
/// own, on what `pick` gives. The linked helper start supplies its parent after placement.
pub fn picked(board: &Board, cfg: &Config, asked: &codealong_peer::api::params::StartPick, now: i64, home: &Path) -> Result<StartSpec> {
    let lane_id = if asked.chat {
        config::chats_dir().to_string_lossy().into_owned()
    } else if !asked.folder.is_empty() {
        let dir = crate::util::expand_in(&asked.folder, home);
        // A folder inside a worktree is that worktree's only when it's there: a path mistyped
        // would otherwise start in the checkout around it.
        if lane_at(board, &dir).is_some_and(|l| Path::new(&l.id) != dir) && !dir.exists() {
            bail!("{} isn't there.", asked.folder);
        }
        if unlisted_checkout(board, &dir) {
            bail!("{} is in a checkout Codealong doesn't list yet: a worktree just made shows a few seconds on. Try again then.", asked.folder);
        }
        lane_at(board, &dir).map(|l| l.id.clone()).ok_or_else(|| anyhow!("{} isn't in a worktree Codealong knows.", asked.folder))?
    } else {
        main_checkout(board, &asked.repo)?
    };
    let p = pick(cfg, Some(board), &asked.account, project_at(board, &lane_id), asked.place, asked.model.as_deref(), asked.effort.as_deref(), asked.helper, now, home)?;
    if asked.helper && crate::exhausted::check(board, cfg, &p.account, p.model.as_deref(), now).is_some() {
        bail!("{} is at a usage limit.", p.account);
    }
    Ok(StartSpec { lane_id, account: p.account, place: p.place, prompt: String::new(), model: p.model, effort: p.effort, worktree: false, todos: Vec::new(), from: None, helper: asked.helper, report: false, incognito: false })
}

/// The main checkout of `repo` (`owner/name`, as either name GitHub has for it) among the board's
/// worktrees, or why there's no one to take.
fn main_checkout(board: &Board, repo: &str) -> Result<String> {
    if repo.is_empty() {
        bail!("Name a folder to start in.");
    }
    let of_repo: Vec<&Lane> = board.lanes.iter().filter(|l| [&l.repo_slug, &l.repo_slug_now].into_iter().flatten().any(|s| s.eq_ignore_ascii_case(repo))).collect();
    let main: Vec<&Lane> = of_repo.iter().copied().filter(|l| l.origin == Origin::Main).collect();
    let paths = |lanes: &[&Lane]| lanes.iter().map(|l| tilde(Path::new(&l.path))).collect::<Vec<_>>().join(", ");
    match main.as_slice() {
        [one] => Ok(one.id.clone()),
        [] if of_repo.is_empty() => bail!("{repo} has no checkout Codealong knows."),
        [] => bail!("{repo} has no main checkout Codealong knows. Name one of its worktrees: {}.", paths(&of_repo)),
        more => bail!("{repo} has {} main checkouts. Name one: {}.", more.len(), paths(more)),
    }
}

/// The worktree a folder is in: the one it is, else the deepest whose folder holds it.
pub fn lane_at<'a>(board: &'a Board, dir: &Path) -> Option<&'a Lane> {
    board.lanes.iter().find(|l| Path::new(&l.id) == dir).or_else(|| lane_for_path(board, dir))
}

/// The project of the worktree a start goes in (`lane_at`), for the group Auto starts from there
/// (`config::auto_group`).
pub fn project_at<'a>(board: &'a Board, lane_id: &str) -> Option<&'a str> {
    lane_at(board, Path::new(lane_id)).map(|l| l.project.as_str())
}

/// Whether `dir` is in a checkout of its own (a `.git` there or in a folder above it) that the
/// board doesn't list yet: a worktree just made, which Codealong lists a few seconds on. Made
/// inside another (`git worktree add` under a main checkout, Claude Code's `.claude/worktrees`),
/// `lane_at` would find the one around it, so a start there would go to that checkout, whose files
/// another agent may change.
pub fn unlisted_checkout(board: &Board, dir: &Path) -> bool {
    let real = |p: &Path| dunce::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let Some(around) = lane_at(board, dir).map(|l| real(Path::new(&l.path))) else { return false };
    real(dir).ancestors().take_while(|a| *a != around).any(|a| a.join(".git").exists())
}

/// The worktree the folder is in: the lane whose path contains it, the deepest one.
pub fn lane_for_path<'a>(board: &'a Board, dir: &Path) -> Option<&'a Lane> {
    let dir = dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    board.lanes.iter().filter(|l| dir.starts_with(&l.path) || dunce::canonicalize(&l.path).is_ok_and(|p| dir.starts_with(p))).max_by_key(|l| l.path.len())
}

/// The launch for one start, as its harness takes it (`Adapter::start_in_terminal`,
/// `background_command`, `app_link`): a command line gets the prompt, with its attachments
/// written out the way that harness reads files, and the model, effort and new worktree it
/// offers; an app gets a link that opens its new-session page with the folder and prompt filled
/// in, and you send it there. `session_id` is for a harness that takes an id Codealong picks,
/// so the board knows the session the moment it appears.
#[allow(clippy::too_many_arguments)]
pub fn plan(account: &AccountCfg, place: Place, folder: &Path, prompt: &str, session_id: &str, model: Option<&str>, effort: Option<&str>, worktree: bool) -> Plan {
    plan_in(account, place, folder, prompt, session_id, model, effort, worktree, (&attachments::images_dir(), &attachments::files_dir()), &[])
}

/// What a start asks of an account's harness: only what the harness offers gets through, and
/// an effort level as the model takes it (`Adapter::effort_for`): the one asked for, else
/// `runs_on`, the model a resume goes on with where that isn't the account's own.
#[allow(clippy::too_many_arguments)]
fn asked<'a>(adapter: &dyn Adapter, account: &AccountCfg, prompt: &'a str, session_id: &'a str, model: Option<&'a str>, runs_on: Option<&str>, effort: Option<&'a str>, worktree: bool, (images_dir, files_dir): (&'a Path, &'a Path)) -> StartAsk<'a> {
    let model = model.filter(|m| valid_model(m) && adapter.takes_model());
    StartAsk {
        prompt,
        session_id,
        model,
        effort: effort.filter(|e| adapter.efforts().iter().any(|(id, _)| id == e)).map(|e| adapter.effort_for(account, model.or(runs_on), e)),
        worktree: worktree && adapter.makes_worktrees(),
        images_dir,
        files_dir,
        tools: None,
        name: None,
        env: &[],
    }
}

#[allow(clippy::too_many_arguments)]
fn plan_in(account: &AccountCfg, place: Place, folder: &Path, prompt: &str, session_id: &str, model: Option<&str>, effort: Option<&str>, worktree: bool, dirs: (&Path, &Path), env: &[(String, String)]) -> Plan {
    let adapter = adapter_of(account);
    let ask = StartAsk { env, ..asked(adapter, account, prompt, session_id, model, None, effort, worktree, dirs) };
    let cwd = folder.to_path_buf();
    match place {
        Place::Background if let Some(service) = adapter.background() => Plan::Background { cwd, command: service.background_command(account, &ask) },
        Place::Terminal | Place::Background => {
            let typed = adapter.start_in_terminal(account, &ask);
            Plan::Terminal { cwd, input: typed.input, env: crate::session_env::under(env.to_vec(), &typed.env), behind: place == Place::Background }
        }
        Place::ClaudeApp => Plan::ClaudeApp { url: adapter.app_link(folder, &ask).unwrap_or_default() },
        Place::CodexApp => {
            let tuned = tunes(adapter, place, false);
            Plan::CodexApp { url: adapter.app_link(folder, &ask).unwrap_or_default(), model: ask.model.filter(|_| tuned).map(String::from), effort: ask.effort.filter(|_| tuned).map(String::from) }
        }
        // The agents take the prompt as text, so attachments go as paths they can read.
        Place::Codealong => Plan::Hosted { account: account.name.clone(), cwd, prompt: hosted_prompt(&ask), model: ask.model.map(String::from), effort: ask.effort.map(String::from) },
    }
}

fn hosted_prompt(ask: &StartAsk) -> String {
    attachments::expand_in(ask.prompt, ask.images_dir, ask.files_dir, Style::Path).trim().to_string()
}

/// `url` with one more query parameter, when it has a value.
pub fn with_param(url: String, key: &str, value: &str) -> String {
    if value.is_empty() {
        url
    } else {
        format!("{url}&{key}={}", urlencoding::encode(value))
    }
}

/// Claude Code reads an argument that starts with `-` as an option, and one that is only a
/// command's name (`update`, `doctor`) as that command. A space in front of the one and after
/// the other keeps each a prompt.
pub fn as_argument(prompt: &str) -> String {
    let mut p = prompt.to_string();
    if p.starts_with('-') {
        p.insert(0, ' ');
    }
    if !p.trim().contains(char::is_whitespace) {
        p.push(' ');
    }
    p
}

/// A random version 4 UUID, the form `--session-id` takes.
pub fn new_session_id() -> String {
    let mut b = [0u8; 16];
    crate::os::system::random_bytes(&mut b);
    uuid_v4(b)
}

fn uuid_v4(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// Whether a start at `place` on `adapter` uses Codealong's own worktree creation (`worktree.rs`)
/// rather than the harness's command-line flag.
fn codealong_makes_worktree(adapter: &dyn Adapter, place: Place) -> bool {
    matches!(place, Place::Terminal | Place::Background | Place::Codealong) && (!adapter.makes_worktrees() || place == Place::Codealong)
}

/// Whether a start could go into a new worktree: on the command line or hosted in Codealong, in a
/// repo's worktree.
pub fn offers_worktree(board: &Board, cfg: &Config, spec: &StartSpec) -> bool {
    let chats = board.lanes.iter().any(|l| l.id == spec.lane_id && l.starts_chats);
    !chats && matches!(spec.place, Place::Terminal | Place::Background | Place::Codealong) && cfg.accounts.iter().any(|a| a.name == spec.account)
}

/// A new folder among Codealong's chats (`chats`, `config::chats_dir`) for a session that
/// belongs to no project: named for the day and a few random letters, as the Claude app names
/// its scratch workspaces, so they list in the order they were made. `make_chat_folder` makes it.
fn chat_folder_in(chats: &Path) -> PathBuf {
    let (y, m, d) = crate::util::civil_from_days(crate::util::today_local());
    chats.join(format!("{y:04}-{m:02}-{d:02}-{}", &new_session_id()[..6]))
}

fn make_chat_folder(folder: &Path) -> Result<()> {
    std::fs::create_dir_all(folder).map_err(|e| anyhow!("Couldn't make a folder for it in {}: {e}", tilde(folder.parent().unwrap_or(folder))))
}

/// Opens a new terminal in `cwd` for a start, a resume, a fork or a move, where `[apps]` says
/// (`launch::session_run`: a tab of the terminal, or tmux shown in it), beside the terminals of
/// the worktrees near it and named `label`; out of sight for a Background start (`behind`). Its
/// shell has `settings`, the environment the settings give the session (session_env.rs), with
/// what the start sets itself (`env`) over it.
#[allow(clippy::too_many_arguments)]
fn in_terminal(board: &Board, cfg: &Config, cwd: &Path, label: Option<&str>, behind: bool, input: &str, env: &[(String, String)], settings: &[(String, String)]) -> Result<launch::Ran> {
    let near = crate::board::terminal_neighbours(&board.lanes, cwd);
    let env = crate::session_env::under(settings.to_vec(), env);
    launch::session_run(&cfg.apps.terminal, cfg.apps.tmux, launch::Placement { new_terminal: cfg.apps.new_terminal, near: &near, behind, label }, cwd, input, &env)
}

/// What a start in a terminal says: `said`, with where it runs added when that isn't a tab of
/// the terminal now (`launch::Ran::note`); only the note where `said` is None.
fn with_note(said: Option<String>, ran: &launch::Ran, cfg: &Config) -> Option<String> {
    match (said, ran.note(&launch::terminal_name(&cfg.apps.terminal))) {
        (Some(said), Some(note)) => Some(format!("{said} {note}")),
        (said, note) => said.or(note),
    }
}

/// Whether starting at `place` opens a terminal tab: Terminal always does, and Background does
/// only for a harness with no background service of its own (`!service`).
fn opens_terminal(place: Place, service: bool) -> bool {
    place == Place::Terminal || (place == Place::Background && !service)
}

/// Where a start or a resume at `place` goes: there, unless it would open a terminal (Terminal,
/// or Background for a harness with no background service of its own, `service`) while the screen
/// is locked and nothing can (`hosted`, from `launch::host_for`). Then it goes out of sight where
/// the account can (`offered`): under the harness's background service, else in Codealong, saying
/// why; with neither, the start fails saying why. `terminal` is the app config.toml names.
fn locked_place(place: Place, offered: &[Place], service: bool, hosted: std::result::Result<launch::Host, launch::Unhosted>, terminal: &str) -> Result<(Place, Option<String>)> {
    let opens_terminal = opens_terminal(place, service);
    match hosted {
        Err(why) if opens_terminal => {
            let instead = match why {
                launch::Unhosted::Locked { .. } => OUT_OF_SIGHT.into_iter().find(|p| offered.contains(p) && (*p != Place::Background || service)),
                launch::Unhosted::NoTmux => None,
            };
            let Some(instead) = instead else { bail!(why.words(terminal)) };
            let there = if instead == Place::Background { "in the background" } else { "in Codealong" };
            Ok((instead, Some(format!("The screen is locked, and {terminal} can't open a terminal until you unlock it, so it goes on {there} instead."))))
        }
        _ => Ok((place, None)),
    }
}

/// Where one of `account`'s starts at `place` goes now (`locked_place`), of the places it
/// starts sessions in (`offered`), and why where that isn't `place`.
fn place_now(account: &AccountCfg, place: Place, offered: &[Place], cfg: &Config) -> Result<(Place, Option<String>)> {
    locked_place(place, offered, adapter_of(account).background().is_some(), launch::host_for(&cfg.apps.terminal, cfg.apps.tmux), &launch::terminal_name(&cfg.apps.terminal))
}

/// What a start would run (`plan`) at the place it would go now (`place_now`): with `host`, where
/// a terminal start runs (`tmux`, or the terminal's name), and `instead`, why it went elsewhere.
/// `--snapshot --start-plan` and `codealong start --dry-run` print it. `env` is what the settings
/// give a session in `folder` (session_env.rs `at`).
#[allow(clippy::too_many_arguments)]
pub fn plan_now(cfg: &Config, account: &AccountCfg, place: Place, folder: &Path, prompt: &str, model: Option<&str>, effort: Option<&str>, worktree: bool, env: &[(String, String)]) -> Result<serde_json::Value> {
    let (place, instead) = place_now(account, place, &ordered_places(account, &home()).unwrap_or_default(), cfg)?;
    let codealong_tree = worktree && codealong_makes_worktree(adapter_of(account), place);
    let dirs = (attachments::images_dir(), attachments::files_dir());
    let planned = plan_in(account, place, folder, prompt, &new_session_id(), model, effort.or_else(|| cfg.default_effort_for(account)), worktree && !codealong_tree, (&dirs.0, &dirs.1), env);
    let mut out = serde_json::to_value(&planned)?;
    if codealong_tree {
        out["createWorktree"] = serde_json::to_value(crate::worktree::plan(cfg, folder)?)?;
    }
    if let Plan::Terminal { behind, .. } = planned {
        out["host"] = match launch::host_for(&cfg.apps.terminal, cfg.apps.tmux) {
            _ if behind && launch::out_of_sight_in_tmux(&cfg.apps.terminal, cfg.apps.tmux) => "tmux, with no tab".into(),
            Ok(launch::Host::Tmux) => "tmux".into(),
            _ => launch::terminal_name(&cfg.apps.terminal).into(),
        };
    }
    if let Some(why) = instead {
        out["instead"] = why.into();
    }
    Ok(out)
}

/// A start as it went (`launch`): what it said, whether it opened a terminal tab
/// (`opens_terminal`), the place it went to (after a locked screen's fallback, `place_now`), and
/// whether its session goes by the name it was asked to from its first line
/// (`Adapter::names_at_start` there, or in Codealong where its agent took it as a title).
pub(crate) struct Launched {
    pub started: Started,
    pub in_terminal: bool,
    pub place: Place,
    pub named: bool,
}

/// Starts a session: checks the choice against the board and the config, then hands it to the
/// terminal or the app, the way the account's harness starts one, with `name` where its harness
/// takes one at the place it goes. Callers (`origins::started`, `handoff::execute`, a schedule's
/// run) learn how it went (`Launched`).
pub(crate) fn launch(board: &Board, cfg: &Config, spec: &StartSpec, author: Option<crate::acp::QueueAuthor>, tools: Option<&crate::bots::tools::BotTools>, name: Option<&str>) -> Result<Launched> {
    let lane = board.lanes.iter().find(|l| l.id == spec.lane_id).ok_or_else(|| anyhow!("That worktree just changed. Try again."))?;
    let account = cfg.accounts.iter().find(|a| a.name == spec.account).ok_or_else(|| anyhow!("There's no account named {}.", spec.account))?;
    account.ensure_on()?;
    check_start_exhausted(board, cfg, spec, author, now_ms())?;
    let offered = ordered_places(account, &home());
    if !offered.as_ref().is_ok_and(|ps| ps.contains(&spec.place)) {
        bail!(offered.err().unwrap_or_else(|| format!("{} can't start a session there.", account.name)));
    }
    let (place, instead) = place_now(account, spec.place, offered.as_deref().unwrap_or_default(), cfg)?;
    // Codealong's own agent is offered it whatever its harness, and takes it where it takes a
    // title (acp `start_as`).
    let name = name.filter(|_| place == Place::Codealong || adapter_of(account).names_at_start(place));
    let (started, named) = start_at(board, cfg, spec, lane, account, place, author, tools, name)?;
    let in_terminal = opens_terminal(place, adapter_of(account).background().is_some());
    Ok(Launched { started: Started { message: with_instead(started.message, instead), ..started }, in_terminal, place, named })
}

/// Refuses an agent's start (`spec.from.is_some()` and not user-authored) when the resolved
/// account is currently at an active usage-limit refusal for the model it would run on
/// (exhausted.rs). Human starts (from Codealong's windows, including quick-panel starts under a
/// bot, or a person's own terminal) are never gated.
fn check_start_exhausted(board: &Board, cfg: &Config, spec: &StartSpec, author: Option<crate::acp::QueueAuthor>, now: i64) -> Result<()> {
    if spec.from.is_none() || author == Some(crate::acp::QueueAuthor::User) {
        return Ok(());
    }
    if let Some(out) = crate::exhausted::check(board, cfg, &spec.account, spec.model.as_deref(), now) {
        bail!("{}", crate::exhausted::start_error(board, cfg, spec, &out, now));
    }
    Ok(())
}

/// `message` with why the start went where it did put first, where there's a why.
fn with_instead(message: Option<String>, instead: Option<String>) -> Option<String> {
    match (instead, message) {
        (Some(why), Some(m)) => Some(format!("{why} {m}")),
        (why, m) => why.or(m),
    }
}

/// `launch` at `place`, the place it goes now.
/// `tools`: a bot's session's own (`harness::BotTools`), for a harness that takes a server for a
/// session; `name`, what it goes by from its first line, where its harness takes one at `place`
/// (`Adapter::names_at_start`) or Codealong's agent one as a title. Returns whether it took it.
#[allow(clippy::too_many_arguments)]
fn start_at(board: &Board, cfg: &Config, spec: &StartSpec, lane: &Lane, account: &AccountCfg, place: Place, author: Option<crate::acp::QueueAuthor>, tools: Option<&crate::bots::tools::BotTools>, name: Option<&str>) -> Result<(Started, bool)> {
    // A session in no project gets a folder of its own among Codealong's chats (a bot's, the bot's),
    // made once the start is known to be good.
    let chat = lane.starts_chats.then(|| tools.map_or_else(|| chat_folder_in(Path::new(&lane.path)), |t| crate::bots::chat_folder_in(Path::new(&lane.path), &t.bot)));
    let folder = chat.as_deref().unwrap_or(Path::new(&lane.path));
    if chat.is_none() && !folder.is_dir() {
        bail!("{} isn't there any more.", tilde(folder));
    }
    let adapter = adapter_of(account);
    asks_where_told(adapter, account, place, tools)?;
    let word = adapter.harness().word();
    let (model, effort) = tuning(adapter, place, false, spec.model.as_deref(), spec.effort.as_deref().or_else(|| cfg.default_effort_for(account)))?;
    let on_command_line = matches!(place, Place::Terminal | Place::Background);
    let codealong_tree = spec.worktree && chat.is_none() && codealong_makes_worktree(adapter, place);
    let created = if codealong_tree {
        let made = crate::worktree::create(cfg, folder)?;
        crate::worktree::remember(&made);
        Some(made)
    } else {
        None
    };
    let folder = created.as_ref().map(|c| c.path.as_path()).unwrap_or(folder);
    let callsign = created.as_ref().map(|c| c.name.as_str()).unwrap_or(lane.callsign.as_str());
    // A new worktree the harness makes itself goes on its command line (`Adapter::makes_worktrees`).
    let worktree = spec.worktree && on_command_line && chat.is_none() && created.is_none();
    if chat.is_some() {
        make_chat_folder(folder)?;
    }
    if on_command_line {
        adapter.before_start(account, folder);
    }
    let id = new_session_id();
    let dirs = (attachments::images_dir(), attachments::files_dir());
    // By the worktree the start was asked for: a new one a hook makes may be anywhere.
    let settings_env = crate::session_env::of(cfg, Some(&lane.project));
    let ask = StartAsk { tools, name, env: &settings_env, ..asked(adapter, account, &spec.prompt, &id, model, None, effort, worktree, (&dirs.0, &dirs.1)) };
    // A command line takes the name it's given; Codealong's agent says whether it took it.
    let mut named = name.is_some();
    let launched = match place {
        Place::Background if let Some(service) = adapter.background() => service.start_in_background(account, folder, &service.background_command(account, &ask)),
        // A harness with no background service of its own starts out of sight, so you stay where
        // you are: in tmux with no tab where it can, else in its terminal behind your windows
        // (`launch::out_of_sight_in_tmux`).
        Place::Terminal | Place::Background => {
            let behind = place == Place::Background;
            let typed = adapter.start_in_terminal(account, &ask);
            // It has no title yet, so its tab goes by what it was asked.
            let label = crate::board::tab_label(&board.lanes, folder, &spec.prompt);
            let ran = in_terminal(board, cfg, folder, label.as_deref(), behind, &typed.input, &typed.env, &settings_env);
            ran.map(|ran| {
                // A harness that names its own sessions shows one on the board once it's written.
                let said = typed.key.is_none().then(|| {
                    if behind && matches!(ran, launch::Ran::InApp | launch::Ran::InTmux(launch::Shown::Now)) {
                        format!("{word} is starting in {callsign}, in {} behind your windows.", launch::terminal_name(&cfg.apps.terminal))
                    } else {
                        format!("{word} is starting in {callsign}.")
                    }
                });
                Started { key: typed.key, message: with_note(said, &ran, cfg) }
            })
        }
        Place::ClaudeApp | Place::CodexApp => {
            adapter.app_link(folder, &ask).ok_or_else(|| anyhow!("{} can't start a session there.", account.name)).and_then(|link| adapter.start_in_app(account, callsign, folder, &ask, &link))
        }
        Place::Codealong => crate::acp::start_as(account, folder, &hosted_prompt(&ask), ask.model, ask.effort, author, tools, name).map(|(key, took)| {
            named = took;
            Started { key: Some(key), message: None }
        }),
    };
    if let Err(e) = &launched {
        if !e.chain().any(|c| c.is::<crate::acp::KeepWorktree>()) {
            if let Some(made) = &created { crate::worktree::rollback(made); }
        }
    }
    launched.map(|started| (started, named))
}

/// A bot set to ask before it changes anything starts and goes on only where its session can be told
/// to (`Starting::asks_first`), never quietly in whatever mode its account starts one.
pub(crate) fn asks_where_told(adapter: &dyn Adapter, account: &AccountCfg, place: Place, tools: Option<&crate::bots::tools::BotTools>) -> Result<()> {
    if tools.is_some_and(|t| t.asks_first) {
        adapter.asks_first(account, place).map_err(|why| anyhow!("{why}, and this bot asks before it changes anything. Pick another account or place for it, or its account’s permissions, in its settings."))?;
    }
    Ok(())
}

/// Whether a start, or a resume, at `place` takes a model and an effort level: where the
/// harness's command line takes them, in a terminal or the background, or through its adapter
/// under Codealong, which takes the same names. An app picks its own, except for a start whose
/// session the adapter makes there itself (`Adapter::app_takes_model`).
fn tunes(adapter: &dyn Adapter, place: Place, resuming: bool) -> bool {
    adapter.takes_model()
        && match place {
            Place::Terminal | Place::Background | Place::Codealong => true,
            Place::ClaudeApp | Place::CodexApp => !resuming && adapter.app_takes_model(),
        }
}

/// A local session target takes the same model names and effort levels as a command-line
/// start, including a configured default brought to the nearest level its model supports.
pub fn app_tuning<'a>(cfg: &'a Config, account: &'a AccountCfg, model: Option<&'a str>, effort: Option<&'a str>) -> Result<(Option<&'a str>, Option<&'a str>)> {
    let adapter = adapter_of(account);
    let (model, effort) = tuning(adapter, Place::Terminal, false, model, effort.or_else(|| cfg.default_effort_for(account)))?;
    Ok((model, effort.map(|level| adapter.effort_for(account, model, level))))
}

/// The model and effort asked for, where `place` takes them (`tunes`); elsewhere they're left
/// out. One the harness doesn't take is an error.
fn tuning<'a>(adapter: &dyn Adapter, place: Place, resuming: bool, model: Option<&'a str>, effort: Option<&'a str>) -> Result<(Option<&'a str>, Option<&'a str>)> {
    let word = adapter.harness().word();
    let tuned = tunes(adapter, place, resuming);
    let model = model.map(str::trim).filter(|m| !m.is_empty() && tuned);
    let effort = effort.map(str::trim).filter(|e| !e.is_empty() && tuned && !adapter.efforts().is_empty());
    if let Some(m) = model.filter(|m| !valid_model(m)) {
        bail!("{m:?} isn't a model name Codealong can pass to {word}.");
    }
    if let Some(e) = effort.filter(|e| !adapter.efforts().iter().any(|(id, _)| id == e)) {
        bail!("{e:?} isn't an effort level; {word} takes {}.", adapter.efforts().iter().map(|(id, _)| *id).collect::<Vec<_>>().join(", "));
    }
    Ok((model, effort))
}

/// What a session whose last turn was cut off is told, as it's worded now and was before:
/// codealong-core's marks.rs, beside the other lines Codealong says as it resumes a session.
pub use codealong_core::marks::{CARRY_ON, CARRY_ON_BEFORE};

/// How a session that wasn't running went on: the key it goes on under (a copy's, where its
/// harness copied it; none where the harness hasn't said yet), and what to say of it, as a send
/// says how it went.
#[derive(Debug, Clone)]
pub struct Resumed {
    pub key: Option<String>,
    pub sent: crate::send::Sent,
}

/// Goes on with a session that isn't running where `how` says, of the places its account starts
/// sessions in (`resume_places`): a new terminal; Background, under the harness's background
/// service where it has one, else in a terminal behind your windows; its app; or Codealong,
/// which runs it from then on. On the model and effort where the place takes them, as a start
/// is, and on `prompt` when there's one, else waiting for one; one whose last turn was cut off
/// is told to carry on instead (`CARRY_ON`). What a box's send to a session
/// that isn't running comes to (send.rs `Route::Resume`), and Resume in, in its menu. Only as
/// `sender` may: never for an agent (`send::ensure_may_resume`).
pub fn resume(board: &Board, cfg: &Config, key: &str, how: &ResumeIn, prompt: &str, sender: &crate::send::Sender) -> Result<Resumed> {
    // Before the folder is readied for the harness (`to_fork`), let alone anything started.
    crate::send::ensure_not_moved(&crate::origins::current(), board, key)?;
    if let Some((_, s)) = board.session(key) {
        if let Some(app) = &s.host_app {
            bail!("“{}” runs in {}; open it there instead of resuming it elsewhere.", s.title, app.name);
        }
        crate::send::ensure_not_flagged(cfg, s, sender)?;
    }
    if let Some((_, s)) = board.session(key).filter(|(_, s)| !s.live) {
        crate::send::ensure_may_resume(sender, &s.title)?;
    }
    if how.place == Place::Codealong && prompt.trim().is_empty() {
        if let Some(resumed) = crate::send::carry_on_hosted(board, cfg, key)? {
            return Ok(resumed);
        }
    }
    let (s, account, _, cwd, folder) = to_fork(board, cfg, key)?;
    let title = format!("“{}”", s.title);
    if s.live {
        bail!("{title} is running already; send it a message instead.");
    }
    let adapter = crate::harness::adapter(s.harness);
    let offered = resume_places(account, &home());
    if !offered.contains(&how.place) {
        bail!("{title} can't go on {} from here.", place_words(how.place, cfg));
    }
    let (place, instead) = locked_place(how.place, &offered, adapter.background().is_some(), launch::host_for(&cfg.apps.terminal, cfg.apps.tmux), &launch::terminal_name(&cfg.apps.terminal))?;
    let claim = crate::send::note_waking(key);
    let resumed = resume_at(board, cfg, key, &ResumeIn { place, ..how.clone() }, prompt, Some(sender), (s, account, &cwd))?;
    if let Some(c) = claim {
        c.keep();
    }
    let sent = crate::send::Sent { message: with_instead(with_instead(Some(resumed.sent.message), instead), folder).unwrap_or_default(), ..resumed.sent };
    Ok(Resumed { sent, ..resumed })
}

/// `resume` at `how.place`, the place it goes on in now, of the session as `to_fork` found it.
fn resume_at(board: &Board, cfg: &Config, key: &str, how: &ResumeIn, prompt: &str, sender: Option<&crate::send::Sender>, (s, account, cwd): (&crate::model::Session, &AccountCfg, &Path)) -> Result<Resumed> {
    let title = format!("“{}”", s.title);
    let adapter = crate::harness::adapter(s.harness);
    let cwd = cwd.to_path_buf();
    asks_where_told(adapter, account, how.place, crate::bots::tools::BotTools::of(s).as_ref())?;
    let (model, effort) = tuning(adapter, how.place, true, how.model.as_deref(), how.effort.as_deref())?;
    let (prompt, carries_on) = resume_prompt(prompt, s);
    let dirs = (attachments::images_dir(), attachments::files_dir());
    // Without a model asked for, its agent under Codealong goes on with the session's own
    // (codex-acp's `thread/resume` answers the thread's, 2026-10-16), where a terminal UI goes on
    // with the account's (Codex's did, 0.162.1).
    let runs_on = if how.place == Place::Codealong { s.model.as_deref() } else { None };
    // A bot's session now goes on with its own tools; an ACP agent finds them as it loads it.
    let tools = crate::bots::tools::BotTools::of(s);
    // By the session's worktree, or for one the board no longer lists, the folder it goes on in.
    let settings_env = match board.session(key) {
        Some((lane, _)) => crate::session_env::of(cfg, Some(&lane.project)),
        None => crate::session_env::at(board, cfg, &cwd),
    };
    let ask = StartAsk { tools: tools.as_ref(), env: &settings_env, ..asked(adapter, account, prompt, &s.id, model, runs_on, effort, false, (&dirs.0, &dirs.1)) };
    let ctx = crate::harness::Ctx { account, env: &settings_env };
    let prompted = !prompt.trim().is_empty();
    let on = model.map(|m| format!(" on {}", model_label(adapter, account, m))).unwrap_or_default();
    let (goes_on, message) = match how.place {
        Place::Background if let Some(service) = adapter.background() => {
            let job = service.resume_in_background(&ctx, s, &cwd, &ask)?;
            let copied = job.as_deref().is_some_and(|k| k != key);
            if let Some(copy) = job.as_deref().filter(|_| copied) {
                if let Some(c) = crate::send::note_waking(copy) {
                    c.keep();
                }
                crate::origins::record(copy, key, crate::model::OriginHow::Fork);
            }
            let copy_note = if copied { " Claude Code copies a session a background job had before into a new job, so the copy takes its place." } else { "" };
            let carry = if carries_on { ", carrying on the turn that was cut off" } else { "" };
            (job, format!("{title} goes on in the background{on}{carry}. Attach a terminal any time.{copy_note}"))
        }
        Place::Terminal | Place::Background => {
            let behind = how.place == Place::Background;
            let (input, env) = adapter.resume(account, s, &ask)?;
            let label = crate::board::tab_label(&board.lanes, &cwd, &s.title);
            let ran = in_terminal(board, cfg, &cwd, label.as_deref(), behind, &input, &env, &settings_env)?;
            let terminal = launch::terminal_name(&cfg.apps.terminal);
            let in_terminal = match &ran {
                launch::Ran::InApp | launch::Ran::InTmux(launch::Shown::Now) if behind => format!(" in {terminal} behind your windows"),
                launch::Ran::InApp | launch::Ran::InTmux(launch::Shown::Now) => format!(" in {terminal}"),
                launch::Ran::InTmux(_) => String::new(),
            };
            let with = match (carries_on, prompted) {
                (true, _) => ", told to carry on the turn that was cut off",
                (false, true) => " with this prompt",
                (false, false) => "",
            };
            (Some(key.to_string()), with_note(Some(format!("Resumed {title}{in_terminal}{on}{with}.")), &ran, cfg).unwrap_or_default())
        }
        Place::ClaudeApp | Place::CodexApp => {
            let Some(crate::send::Route::Own(app)) = adapter.app_way() else { bail!("{title} can't go on in {} from here.", adapter.app()) };
            let sent = crate::send::deliver_yours(app.as_ref(), s, account, prompt)?;
            return Ok(Resumed { key: Some(key.to_string()), sent });
        }
        Place::Codealong => {
            let hosted = crate::acp::adopt_as(account, &s.id, &cwd, &hosted_prompt(&ask), ask.model, ask.effort, crate::acp::QueueAuthor::for_resume(carries_on, sender))?;
            let then = if prompted { "it's on it" } else { "its panel here takes the next prompt" };
            (Some(hosted), format!("Codealong runs {title} now{on}: {then}."))
        }
    };
    Ok(Resumed { key: goes_on, sent: crate::send::sent(message) })
}

/// Where a running (or hosted) session currently runs, as a `Place`: None for stopped sessions
/// or sessions in their harness's desktop app (which Codealong can't close to move).
pub fn current_place(s: &crate::model::Session) -> Option<Place> {
    if s.host_app.is_some() {
        return None;
    }
    if s.hosted {
        return Some(Place::Codealong);
    }
    if !s.live {
        return None;
    }
    if s.attach_command.is_some() {
        return Some(Place::Background);
    }
    match s.surface {
        crate::model::Surface::Cli => Some(Place::Terminal),
        crate::model::Surface::App => None,
    }
}

/// Carries the session's current model and effort across a place switch when the target place
/// and adapter accept them; falls back to None rather than failing on an unlisted model name.
fn preserved_tuning(adapter: &dyn Adapter, account: &AccountCfg, place: Place, s: &crate::model::Session) -> (Option<String>, Option<String>) {
    let model = s
        .model
        .as_deref()
        .filter(|m| adapter.offers_model(account, m))
        .and_then(|m| tuning(adapter, place, true, Some(m), None).ok().and_then(|(m, _)| m))
        .map(str::to_string);
    let effort = s
        .effort
        .as_deref()
        .and_then(|e| tuning(adapter, place, true, model.as_deref(), Some(e)).ok().and_then(|(_, e)| e))
        .map(str::to_string);
    (model, effort)
}

/// Moves a session to another place (`to`) on the same account and session ID, in either
/// direction: releasing a Codealong-hosted session (calling `session/close` and forgetting it
/// from `hosted.json`) to resume in a terminal, background job or app; or closing its terminal
/// or background job and adopting it in Codealong (or opening it in another place). Refuses
/// mid-turn or while waiting on your answer, unless the move `stopped` that turn or withdrew that
/// request first (`handoff::stop_to_move`, whose board may not show it yet), and leaves an
/// unclosable or shared terminal alone. `prompt` is what it goes on with there, if anything.
pub(crate) fn switch_place(board: &Board, cfg: &Config, key: &str, to: Place, sender: &crate::send::Sender, prompt: &str, stopped: Option<&crate::handoff::Stopped>) -> Result<Resumed> {
    crate::send::ensure_not_moved(&crate::origins::current(), board, key)?;
    if let Some((_, s)) = board.session(key) {
        if let Some(app) = &s.host_app {
            bail!("“{}” runs in {}; move or continue it there.", s.title, app.name);
        }
        crate::send::ensure_not_flagged(cfg, s, sender)?;
    }
    if let Some((_, s)) = board.session(key).filter(|(_, s)| !s.live && !s.hosted) {
        crate::send::ensure_may_resume(sender, &s.title)?;
    }
    // A worktree it had that's gone is made again, as for a resume; where it goes on says the rest.
    let (s, account, _, cwd, _) = to_fork(board, cfg, key)?;
    let title = format!("“{}”", s.title);
    let adapter = crate::harness::adapter(s.harness);
    let (place, instead) = place_for(cfg, s, account, to)?;
    if s.live || s.hosted {
        use crate::handoff::Stopped;
        if !matches!(stopped, Some(Stopped::Turn | Stopped::Withdrew(_))) && crate::harness::turn_running(s) {
            bail!("{title} is in the middle of a turn. Stop it or let it finish, then move it.");
        }
        // Only what the move withdrew: a terminal's prompt stays open there, and closing it would
        // leave what it asked unanswered without a word.
        if !matches!(stopped, Some(Stopped::Withdrew(_))) && crate::send::waits_on_you(s) {
            bail!("{title} is waiting on your answer. Answer it first, then move it.");
        }
        closable(board, s, true)?;
    }
    let (model, effort) = preserved_tuning(adapter, account, place, s);
    let claim = crate::send::note_waking(key);
    let closed_from = if s.hosted {
        crate::acp::release(key, s.harness)?;
        true
    } else if s.live {
        crate::idle::close_one(board, cfg, key).map_err(|e| anyhow!("Couldn't close {title} where it runs, so it stays where it is: {e:#}"))?;
        if let Some(pid) = s.pid {
            let since = std::time::Instant::now();
            while crate::procs::pid_alive(pid) && since.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if crate::procs::pid_alive(pid) {
                bail!("{title} hasn't closed yet. Move it once it has.");
            }
        }
        true
    } else {
        false
    };
    let how = ResumeIn { place, model, effort };
    let resumed = resume_at(board, cfg, key, &how, prompt, None, (s, account, &cwd)).map_err(|e| {
        if closed_from {
            anyhow!("{title} closed where it ran, but couldn't open {}: {e:#}", place_words(place, cfg))
        } else {
            e
        }
    })?;
    if let Some(c) = claim {
        c.keep();
    }
    let mut message = with_instead(Some(resumed.sent.message), instead).unwrap_or_default();
    if closed_from {
        if s.background.is_some() {
            message.push_str(" It had a command running in the background: ask it to start it again if it's still needed.");
        }
        if !s.agents.is_empty() {
            message.push_str(" It had agents running in the background: ask it to start them again if they're still needed.");
        }
    }
    Ok(Resumed { sent: crate::send::Sent { message, ..resumed.sent }, ..resumed })
}

/// Where a move to `to` goes on, by what the session's account offers here, and what it says when
/// that's another than asked; refused when it can't go on there or runs there already.
fn place_for(cfg: &Config, s: &crate::model::Session, account: &AccountCfg, to: Place) -> Result<(Place, Option<String>)> {
    let title = format!("“{}”", s.title);
    let offered = resume_places(account, &home());
    if !offered.contains(&to) {
        bail!("{title} can't go on {} from here.", place_words(to, cfg));
    }
    let adapter = crate::harness::adapter(s.harness);
    let (place, instead) = locked_place(to, &offered, adapter.background().is_some(), launch::host_for(&cfg.apps.terminal, cfg.apps.tmux), &launch::terminal_name(&cfg.apps.terminal))?;
    if current_place(s) == Some(place) {
        bail!("{title} is already running {}.", place_words(place, cfg));
    }
    Ok((place, instead))
}

/// Whether Codealong can close a running session where it runs, to go on elsewhere: release it
/// from Codealong (`now`, as it is; else once its turn ends, `acp::can_release_later`), or close
/// its terminal, one it alone shows, or its background job.
fn closable(board: &Board, s: &crate::model::Session, now: bool) -> Result<()> {
    let title = format!("“{}”", s.title);
    if s.hosted {
        return if now { crate::acp::can_release(&s.key, s.harness) } else { crate::acp::can_release_later(&s.key, s.harness) };
    }
    match s.runs() {
        crate::model::Runs::Job | crate::model::Runs::Hosted | crate::model::Runs::Nowhere => Ok(()),
        crate::model::Runs::Tab(pid) => {
            if let Some(other) = board.lanes.iter().flat_map(|l| &l.sessions).find(|o| o.key != s.key && o.live && o.pid == Some(pid)) {
                bail!("Its terminal shows “{}” too, so Codealong won't close it.", other.title);
            }
            if !launch::terminal_kind(pid).is_some_and(|k| k.closes_tabs()) {
                bail!("{title} isn't in a terminal Codealong can close; close it there first.");
            }
            Ok(())
        }
        crate::model::Runs::App => bail!("{title} runs in {}; close it there first.", crate::harness::adapter(s.harness).app()),
        crate::model::Runs::NoTab => bail!("{title} has no terminal Codealong can close; close it there first."),
    }
}

/// What `switch_place` would refuse whatever the session's turn does, for a move asked while it's
/// busy (placemove.rs), before the move waits for it or stops it: a place it can't go on in, one
/// it runs in already, or where it runs, a lock or a terminal Codealong can't close it out of.
pub fn check_move_later(board: &Board, cfg: &Config, key: &str, to: Place) -> Result<()> {
    crate::send::ensure_not_moved(&crate::origins::current(), board, key)?;
    let (s, account) = crate::harness::find(board, cfg, key)?;
    if let Some(app) = &s.host_app {
        bail!("“{}” runs in {}; move or continue it there.", s.title, app.name);
    }
    place_for(cfg, s, &account, to)?;
    if s.live || s.hosted {
        closable(board, s, false)?;
    }
    Ok(())
}

/// What a resume goes on with: the prompt given, else `CARRY_ON` for a session whose last turn
/// was cut off; and whether it's that.
fn resume_prompt<'a>(prompt: &'a str, s: &crate::model::Session) -> (&'a str, bool) {
    if prompt.trim().is_empty() && s.cut_off.is_some() {
        (CARRY_ON, true)
    } else {
        (prompt, false)
    }
}

/// Where a place is, as "can't go on …" says it.
pub(crate) fn place_words(place: Place, cfg: &Config) -> String {
    match place {
        Place::Terminal => format!("in {}", launch::terminal_name(&cfg.apps.terminal)),
        Place::Background => "in the background".into(),
        Place::ClaudeApp => "in the Claude app".into(),
        Place::CodexApp => "in the Codex app".into(),
        Place::Codealong => "in Codealong".into(),
    }
}

/// A model the way the account's list names it (`Opus Plan Mode` for `opusplan`), else as asked for.
pub(crate) fn model_label(adapter: &dyn Adapter, account: &AccountCfg, model: &str) -> String {
    let listed = adapter.models(account).into_iter().find(|m| m.id == model);
    listed.and_then(|m| m.label.split(':').next().map(str::to_string)).unwrap_or_else(|| model.to_string())
}

/// What a start from todos leaves to link them by (`TodoStore::started`): the worktree it's
/// linked to, and the session, when Codealong chose its ID, or the start to wait for.
#[derive(Debug, Clone, PartialEq)]
pub struct Linked {
    pub ids: Vec<String>,
    /// None for a session in a new worktree.
    pub lane: Option<String>,
    pub session: Option<String>,
    pub pending: Option<PendingStart>,
}

/// How a start's todos are linked, or none for a start from no todo. `harness` is the
/// account's, as config.toml names it.
fn linked(spec: &StartSpec, started: &Started, harness: &str, now: i64) -> Option<Linked> {
    if spec.todos.is_empty() {
        return None;
    }
    // One start for all of them: todos started together wait for the same session.
    let pending = started.key.is_none().then(|| PendingStart { lane: spec.lane_id.clone(), harness: harness.to_string(), account: spec.account.clone(), at: now });
    // A session in a new worktree won't be in the one it started from, and Codealong's chats are
    // one lane for every chat, whose later ones would each be told of it: only it is linked.
    let new_tree = spec.worktree && matches!(spec.place, Place::Terminal | Place::Background | Place::Codealong);
    let lane = (!new_tree && Path::new(&spec.lane_id) != config::chats_dir()).then(|| spec.lane_id.clone());
    Some(Linked { ids: spec.todos.clone(), lane, session: started.key.clone(), pending })
}

/// Starts a session and links it to its todos, each to the session, or to the next one of that
/// account in the repo when an app picks the session's ID. `record` writes the link down: the
/// engine does for the app (`start_here`), and the `codealong` command writes todos.json itself
/// when the app is closed.
pub fn start_and_link(board: &Board, cfg: &Config, spec: &StartSpec, record: impl FnOnce(Linked) -> Result<()>) -> Result<Started> {
    start_and_link_as(board, cfg, spec, None, None, None, record).map(|l| l.started)
}
fn start_and_link_as(board: &Board, cfg: &Config, spec: &StartSpec, author: Option<crate::acp::QueueAuthor>, tools: Option<&crate::bots::tools::BotTools>, name: Option<&str>, record: impl FnOnce(Linked) -> Result<()>) -> Result<Launched> {
    let spec = &*crate::incognito::told(board, spec)?;
    let launched = launch(board, cfg, spec, author, tools, name)?;
    crate::origins::started(spec, launched.started.key.as_deref(), launched.in_terminal);
    // `launch` found the account, or it would have failed.
    let harness = cfg.accounts.iter().find(|a| a.name == spec.account).map(|a| a.harness.as_str());
    if let Some(link) = harness.and_then(|h| linked(spec, &launched.started, h, now_ms())) {
        record(link)?;
    }
    Ok(launched)
}

/// Starts a session on this device and links it to its todos through the engine: a window's
/// start, another device's, and `codealong start` with the app up (server.rs).
pub fn start_here(engine: &Handle, spec: &StartSpec) -> Result<Started> {
    start_here_as(engine, spec, crate::acp::QueueAuthor::for_start(spec), None)
}
/// `tools`: a bot's session's own (`harness::BotTools`), for a bot's start (schedules/runner.rs).
pub(crate) fn start_here_as(engine: &Handle, spec: &StartSpec, author: Option<crate::acp::QueueAuthor>, tools: Option<&crate::bots::tools::BotTools>) -> Result<Started> {
    start_here_named(engine, spec, author, tools, None).map(|l| l.started)
}
/// `start_here_as` for a schedule's or a bot's session, which goes by `name` (schedules/runner.rs
/// `run_name`): from its first line where its harness takes a name as it starts (`Launched::named`).
pub(crate) fn start_here_named(engine: &Handle, spec: &StartSpec, author: Option<crate::acp::QueueAuthor>, tools: Option<&crate::bots::tools::BotTools>, name: Option<&str>) -> Result<Launched> {
    let cfg = config::current()?;
    start_and_link_as(&engine.board(), &cfg, spec, author, tools, name, |link| {
        engine.todo_started(link.ids, link.lane, link.session, link.pending);
        Ok(())
    })
}

/// Keeps whether a start went into a new worktree, where one was on offer, for Jev's next
/// suggestion in that repo (starts.rs).
pub fn note(engine: &Handle, spec: &StartSpec) {
    // Only a note for later: settings that don't read leave nothing to note.
    let Ok(cfg) = config::current() else { return };
    let offered = |b: &Board| offers_worktree(b, &cfg, spec).then(|| b.lanes.iter().find(|l| l.id == spec.lane_id).map(|l| format!("{}/{}", l.project, l.repo))).flatten();
    let Some(repo) = engine.read(offered) else {
        return;
    };
    if let Err(e) = crate::starts::record(&repo, spec.worktree) {
        eprintln!("codealong: couldn't note the start in starts.json: {e:#}");
    }
}

/// A session to fork, move or resume, with its account, the worktree it's in, the folder it goes on
/// in and what to say of that folder when it isn't the session's own as it was
/// (`worktree::goes_on_in`): its worktree made again where it's gone, or the lane's folder.
fn to_fork<'a>(board: &'a Board, cfg: &'a Config, key: &str) -> Result<(&'a crate::model::Session, &'a AccountCfg, &'a crate::model::Lane, PathBuf, Option<String>)> {
    let (_, s) = board.session(key).ok_or_else(|| anyhow!("That session isn't on the board any more."))?;
    let account = cfg.accounts.iter().find(|a| a.name == s.account).ok_or_else(|| anyhow!("{} can't be forked or resumed this way.", crate::send::quoted(&s.title)))?;
    account.ensure_on()?;
    // The id is typed into a shell, and the harnesses' ids are letters, digits, - and _.
    if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("Codealong won't type {}'s id into a shell: {:?}.", s.title, s.id);
    }
    // Its own worktree, not one it only visits.
    let own = |l: &&crate::model::Lane| l.sessions.iter().any(|x| x.key == key && x.visitor.is_none());
    let holds = |l: &&crate::model::Lane| l.sessions.iter().any(|x| x.key == key);
    let lane = board.lanes.iter().find(own).or_else(|| board.lanes.iter().find(holds)).ok_or_else(|| anyhow!("That session isn't on the board any more."))?;
    let crate::worktree::GoesOn { cwd, said } = crate::worktree::goes_on_in(cfg, s, Path::new(&lane.path));
    // An app's session can run where its harness's command line would stop to ask about the folder.
    crate::harness::adapter(s.harness).before_start(account, &cwd);
    Ok((s, account, lane, cwd, said))
}

/// Forks a session into a new terminal in its folder (`Adapter::fork`): the copy goes on from
/// what the session had written, and the session itself carries on as it was.
pub fn fork(board: &Board, cfg: &Config, key: &str) -> Result<Started> {
    let (s, account, lane, cwd, folder) = to_fork(board, cfg, key)?;
    let name = crate::board::fork_title(s, board);
    let fork = crate::harness::adapter(s.harness).fork(&crate::harness::Ctx::of(account), s, name.as_deref())?;
    let label = crate::board::tab_label(&board.lanes, &cwd, &s.title);
    let ran = in_terminal(board, cfg, &cwd, label.as_deref(), false, &fork.input, &fork.env, &crate::session_env::of(cfg, Some(&lane.project)))?;
    // One whose harness names the copy shows on the board once it's written.
    let said = fork.key.is_none().then(|| format!("{} is opening a fork of {} in {}.", s.harness.word(), s.title, lane.callsign));
    let message = with_instead(with_note(said, &ran, cfg), folder);
    // Claude Code's transcript doesn't say what a fork into a terminal copied.
    if let Some(copy) = &fork.key {
        crate::origins::record(copy, key, crate::model::OriginHow::Fork);
    }
    Ok(Started { key: fork.key, message })
}

/// Forks a session into a copy that goes on where no window comes forward
/// (`Adapter::fork_background`): on `prompt` when there's one, else waiting for one. You stay
/// where you are; the copy shows on the board beside the session.
pub fn fork_background(board: &Board, cfg: &Config, key: &str, prompt: &str) -> Result<Started> {
    let (s, account, lane, cwd, folder) = to_fork(board, cfg, key)?;
    let name = crate::board::fork_title(s, board);
    let settings_env = crate::session_env::of(cfg, Some(&lane.project));
    let copy = crate::harness::adapter(s.harness).fork_background(&crate::harness::Ctx { account, env: &settings_env }, s, &cwd, prompt, name.as_deref())?;
    let message = if prompt.trim().is_empty() {
        format!("Forked in the background: the copy of “{}” waits for its first message.", s.title)
    } else {
        format!("Forked in the background: the copy of “{}” is on it.", s.title)
    };
    if let Some(copy) = &copy {
        crate::origins::record(copy, key, crate::model::OriginHow::Fork);
    }
    Ok(Started { key: copy, message: with_instead(Some(message), folder) })
}

/// Forks into a conversation the window can follow by key. A prompt is sent only for a
/// first message, a command-line edit or a rewind. Other drafts belong to the copy's box.
pub fn fork_from(board: &Board, cfg: &Config, key: &str, point: crate::api::ForkPoint, prompt: &str) -> Result<Started> {
    let (s, account, _, cwd, folder) = to_fork(board, cfg, key)?;
    let name = crate::board::fork_title(s, board);
    let copy = crate::harness::adapter(s.harness).fork_from(&crate::harness::Ctx::of(account), s, &cwd, point, prompt, name.as_deref())?;
    if let Some(copy) = &copy {
        crate::origins::record(copy, key, crate::model::OriginHow::Fork);
    }
    let said = (!prompt.trim().is_empty()).then(|| format!("A copy of “{}” is starting with what you wrote.", s.title));
    Ok(Started { key: copy, message: with_instead(said, folder) })
}

/// Native same-harness move or keep-open handoff (`Adapter::move_to`, `move_to_background`, or
/// `move_to_codealong`) preserving the full transcript on disk, with optional `model`, `effort`,
/// `prompt`, target `place`, `keep` (leaves the source session open and unarchived), and
/// `takes_over` (the copy takes its place, though started beside it: handoff.rs `Ask::takes_over`).
#[allow(clippy::too_many_arguments)]
pub fn move_to_with(board: &Board, cfg: &Config, key: &str, to: &str, place: Place, prompt: &str, model: Option<&str>, effort: Option<&str>, keep: bool, takes_over: bool, author: Option<crate::acp::QueueAuthor>) -> Result<(Started, Option<u64>)> {
    // A worktree it had that's gone is made again for the copy to go on in, as for a resume.
    let (s, account, lane, cwd, _) = to_fork(board, cfg, key)?;
    if let Some(app) = &s.host_app {
        bail!("“{}” runs in {}; move or continue it there.", s.title, app.name);
    }
    let target = move_target(cfg, s, account, to)?;
    // A copy kept beside it isn't the bot's: its harness hands it none of the bot's tools
    // (bots/tools.rs `BotTools::of`), which a copy that takes its place goes on with, a deferred
    // move's among them, though it starts beside it (handoff.rs `Ask::takes_over`).
    let kept = (!takes_over).then(|| crate::model::Session { bot: None, ..s.clone() });
    let s = kept.as_ref().unwrap_or(s);
    if !keep && crate::harness::turn_running(s) {
        bail!("“{}” is in the middle of a turn. Stop it or let it finish, then move it.", s.title);
    }
    let adapter = crate::harness::adapter(s.harness);
    let tools = crate::bots::tools::BotTools::of(s);
    asks_where_told(adapter, target, place, tools.as_ref())?;
    // A copy picked up in Codealong isn't the bot's until the move is noted, so nothing would put
    // it in the mode that asks before its first turn.
    if place == Place::Codealong && tools.is_some_and(|t| t.asks_first) {
        bail!("This bot asks before it changes anything, which its session can’t be told as it’s moved into Codealong. Move it to the background or a terminal, or start it afresh.");
    }
    let settings_env = crate::session_env::of(cfg, Some(&lane.project));
    let ctx = crate::harness::Ctx { account, env: &settings_env };
    // The move is noted as a fork from another account, which is how the windows tell a move
    // (lineage.ts), so the shared model needs no word for it that older devices wouldn't read.
    // Until the copy's first message the note is all there is of it, and it keeps the copy on the
    // board to go on with however its terminal ends (`claude::Reader::closed_copies`), so the
    // session is closed only once it's written.
    let was_pinned = board.pinned.iter().any(|k| k == key);
    let note = |copy: &str, confirmed_launch: bool| crate::origins::write_handoff(copy, key, !keep, Some(s.last_activity), confirmed_launch, was_pinned);
    // Keep automatic wakes (PR nudges, agent messages) from resuming the old session before the
    // caller archives it, or the copy while `closed_copies` shows it stopped before its process
    // registers.
    let source_claim = (!keep).then(|| crate::send::note_waking(key)).flatten();
    // Where a copy in a terminal runs, when that isn't a tab of it now.
    let (mut runs, mut leg_id) = (None, None);
    let copy = match place {
        Place::Codealong => {
            adapter.before_start(target, &cwd);
            let copy = adapter.moves_accounts().ok_or_else(|| anyhow!("{} can't move a session to another account in Codealong.", adapter.harness().word()))?.move_to_codealong(&ctx, s, target, &cwd, prompt, model, effort, author)?;
            let copy_claim = crate::send::note_waking(&copy);
            leg_id = note(&copy, true).map_err(|e| anyhow!("Its copy started in Codealong under {to} ({copy}), but the move couldn't be noted, so “{}” stays where it is: {e:#}", s.title))?;
            if let Some(c) = copy_claim { c.keep(); }
            Some(copy)
        }
        Place::Background => {
            adapter.before_start(target, &cwd);
            let copy = adapter.moves_accounts().ok_or_else(|| anyhow!("{} can't move a session to another account in the background.", adapter.harness().word()))?.move_to_background(&ctx, s, target, &cwd, prompt, model, effort)?;
            if let Some(c) = copy.as_deref().and_then(crate::send::note_waking) { c.keep(); }
            // The service picks a job's ID, so it's noted once the job has one.
            if let Some(copy) = &copy {
                leg_id = note(copy, true).map_err(|e| anyhow!("Its copy started as a job under {to} ({copy}), but the move couldn't be noted, so “{}” stays where it is: {e:#}", s.title))?;
            }
            copy
        }
        Place::Terminal => {
            let copy = adapter.moves_accounts().ok_or_else(|| anyhow!("{} can't move a session to another account.", adapter.harness().word()))?.move_to(&ctx, s, target, prompt, model, effort)?;
            // Claim before writing origins so `claude::Reader::closed_copies` can't expose the copy
            // stopped to an automatic wake before its terminal boots.
            let copy_claim = copy.key.as_deref().and_then(crate::send::note_waking);
            let launch = if let Some(c) = &copy.key {
                crate::origins::write_launching_handoff(c, key, !keep, Some(s.last_activity)).map_err(|e| anyhow!("Couldn't note the move, so “{}” stays where it is: {e:#}", s.title))?
            } else { None };
            let _launch_guard = crate::origins::hold_launch(launch);
            adapter.before_start(target, &cwd);
            let label = crate::board::tab_label(&board.lanes, &cwd, &s.title);
            match in_terminal(board, cfg, &cwd, label.as_deref(), false, &copy.input, &copy.env, &settings_env) {
                Ok(ran) => { runs = with_note(None, &ran, cfg); if !keep { if let Some(c) = &copy.key { leg_id = Some(crate::origins::confirm_handoff_or_bail(key, c, launch, Some(s.last_activity), was_pinned, &to, &s.title)?); } } }
                Err(e) => {
                    // No copy started, so there's none to keep.
                    if let Some(Err(forgot)) = copy.key.as_deref().map(crate::origins::forget) {
                        eprintln!("The move's terminal didn't open, and its note couldn't be taken back, so its copy shows stopped: {forgot:#}");
                    }
                    return Err(e);
                }
            }
            if let Some(c) = copy_claim {
                c.keep();
            }
            copy.key
        }
        _ => bail!("{} can't move a session natively into {}.", adapter.harness().word(), place_words(place, cfg)),
    };
    if let Some(c) = source_claim {
        c.keep();
    }
    let mut left = if keep || !s.live || s.hosted {
        String::new()
    } else {
        match crate::idle::close_one(board, cfg, key) {
            Ok(_) if s.attach_command.is_some() => " The old job is stopped.".to_string(),
            Ok(_) => " Its old terminal is closed.".to_string(),
            Err(e) => format!(" The old one is still running: {e:#}"),
        }
    };
    if !keep {
        // A command its last turn left running belonged to the old process, and the copy has none.
        if s.background.is_some() {
            left.push_str(" It had a command running in the background: ask the copy to start it again if it's still needed.");
        }
        // So did the agents it left running, which ran in its process.
        if !s.agents.is_empty() {
            left.push_str(" It had agents running in the background: ask the copy to start them again if they're still needed.");
        }
    }
    let where_str = match place {
        Place::Codealong => "in Codealong".to_string(),
        Place::Background => "as a background job".to_string(),
        _ => format!("in a new terminal in {}", lane.callsign),
    };
    let verb = if keep { "Handed off" } else { "Moved" };
    let goes = if prompt.trim().is_empty() { format!("it goes on {where_str}") } else { format!("it carries on {where_str}") };
    let runs = runs.map(|r| format!(" {r}")).unwrap_or_default();
    let message = format!("{verb} “{}” to {to}: {goes}.{runs}{left}", s.title);
    Ok((Started { key: copy, message: Some(message) }, leg_id))
}

/// Moves a session to another folder, `lane_id`'s, or a new chat when that's Codealong's chats:
/// it goes on there as itself (`Adapter::move_folder`), in a new terminal, or as a background
/// job when it is one, told where it is now. Its own process is closed first, since one
/// conversation runs in one place, and a chat's folder stays readable to it. Not mid-turn: the
/// caller stops a turn first (actions.rs), and `also` goes at the end of what it's told. Where
/// the harness copies a background job rather than move it, the copy's key comes back, and the
/// caller hands the session's place over to it.
pub fn move_to_folder(board: &Board, cfg: &Config, key: &str, lane_id: &str, also: Option<&str>) -> Result<Started> {
    let (s, account) = crate::harness::find(board, cfg, key)?;
    if let Some(app) = &s.host_app {
        bail!("“{}” runs in {}; move or continue it there.", s.title, app.name);
    }
    account.ensure_on()?;
    // The id is typed into a shell, and the harnesses' ids are letters, digits, - and _.
    if s.id.is_empty() || !s.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("Codealong won't type {}'s id into a shell: {:?}.", s.title, s.id);
    }
    let to = board.lanes.iter().find(|l| l.id == lane_id).ok_or_else(|| anyhow!("That worktree just changed. Try again."))?;
    if to.device.is_some() {
        bail!("{} is on another device, and a session moves only between folders on its own machine.", to.callsign);
    }
    let home_lane = board.lanes.iter().find(|l| l.sessions.iter().any(|x| x.key == key && x.visitor.is_none()));
    if home_lane.is_some_and(|l| l.id == to.id) {
        bail!("“{}” is in {} already.", s.title, to.callsign);
    }
    if crate::harness::turn_running(s) {
        bail!("“{}” is in the middle of a turn. Stop it or let it finish, then move it.", s.title);
    }
    let from = if s.cwd.is_empty() { home_lane.map(|l| PathBuf::from(&l.path)).unwrap_or_default() } else { PathBuf::from(&s.cwd) };
    let folder = if to.starts_chats { chat_folder_in(Path::new(&to.path)) } else { PathBuf::from(&to.path) };
    if !to.starts_chats && !folder.is_dir() {
        bail!("{} isn't there any more.", tilde(&folder));
    }
    // What a chat made in its folder may be what it's moved for.
    let keep = (from.starts_with(config::chats_dir()) && from.is_dir()).then_some(from.as_path());
    let mut prompt = moved_prompt(to, &folder, &from, keep.is_some());
    if let Some(also) = also {
        prompt = format!("{prompt} {also}");
    }
    let adapter = crate::harness::adapter(s.harness);
    let settings_env = crate::session_env::of(cfg, Some(&to.project));
    let ctx = crate::harness::Ctx { account: &account, env: &settings_env };
    // Asked before anything is closed, as it says whether the harness can move a session at all.
    let typed = adapter.moves_folders().ok_or_else(|| anyhow!("Codealong can't move a {} session to another folder.", adapter.harness().word()))?.move_folder(&ctx, s, keep, &prompt)?;
    if to.starts_chats {
        make_chat_folder(&folder)?;
    }
    adapter.before_start(&account, &folder);
    let in_background = s.live && s.attach_command.is_some();
    // Claim before closing the old process so an automatic wake doesn't resume it in the gap
    // before the new terminal or job registers.
    let claim = crate::send::note_waking(key);
    if s.live {
        crate::idle::close_one(board, cfg, key).map_err(|e| anyhow!("Couldn't close “{}” where it runs, so it stays where it is: {e:#}", s.title))?;
        if let Some(pid) = s.pid {
            let since = std::time::Instant::now();
            while crate::procs::pid_alive(pid) && since.elapsed() < std::time::Duration::from_secs(10) {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            if crate::procs::pid_alive(pid) {
                bail!("“{}” hasn't closed yet. Move it once it has.", s.title);
            }
        }
    }
    let there = if to.starts_chats { "a chat of its own".to_string() } else { to.callsign.clone() };
    let (goes_on, how, runs) = if in_background {
        (adapter.moves_folders().ok_or_else(|| anyhow!("Codealong can't move a {} session to another folder in the background.", adapter.harness().word()))?.move_folder_background(&ctx, s, &folder, keep, &prompt)?, "in the background", None)
    } else {
        let label = crate::board::tab_label(&board.lanes, &folder, &s.title);
        let ran = in_terminal(board, cfg, &folder, label.as_deref(), false, &typed.input, &typed.env, &settings_env)
            .map_err(|e| anyhow!("“{}” is closed, but a terminal didn't open in {there}, so it hasn't moved; resume it from its menu: {e:#}", s.title))?;
        (typed.key, "in a new terminal", with_note(None, &ran, cfg))
    };
    let copied = goes_on.as_deref().is_some_and(|k| k != key);
    if let Some(copy) = goes_on.as_deref().filter(|_| copied) {
        if let Some(c) = crate::send::note_waking(copy) {
            c.keep();
        }
        crate::origins::record(copy, key, crate::model::OriginHow::Fork);
    }
    if let Some(c) = claim {
        c.keep();
    }
    let copy_note = if copied { " Claude Code copies a background job's conversation into a new job rather than move it, so the copy takes its place." } else { "" };
    let runs = runs.map(|r| format!(" {r}")).unwrap_or_default();
    let message = format!("Moved “{}” to {there}: it goes on there {how}.{runs}{copy_note}", s.title);
    Ok(Started { key: goes_on, message: Some(message) })
}

/// What a session moved to another folder is told as it goes on there: where it is now, what
/// that is, and where it was.
pub fn moved_prompt(to: &Lane, folder: &Path, from: &Path, readable: bool) -> String {
    let what = if to.starts_chats {
        "a folder of its own, outside every project".to_string()
    } else if to.origin == Origin::Main {
        format!("the main checkout of {}", to.repo)
    } else if let Some(branch) = &to.branch {
        format!("a worktree of {} on the branch {branch}", to.repo)
    } else {
        format!("{} in {}", to.callsign, to.project)
    };
    let before = if readable { format!("What you made before is still in {}, where you can read it.", from.display()) } else { format!("You were in {} before.", from.display()) };
    let rules = if to.starts_chats { "" } else { " If the folder keeps instructions for agents, such as a CLAUDE.md or AGENTS.md, read them before you change anything." };
    format!("This conversation has moved to {}, {what}. Work there from now on. {before}{rules}", folder.display())
}

/// What a session stopped at its usage limit is told as it goes on under another account.
pub const GO_ON: &str = "Your last turn was stopped by a usage limit, and this conversation has moved to another account that has room. Carry on where you left off.";

/// The account a session can move to by that name: another account of the session's harness.
fn move_target<'a>(cfg: &'a Config, s: &crate::model::Session, account: &AccountCfg, to: &str) -> Result<&'a AccountCfg> {
    let target = cfg.accounts.iter().find(|a| a.name == to).ok_or_else(|| anyhow!("There's no account named {to} in config.toml."))?;
    if target.name == account.name {
        bail!("“{}” is on {to} already.", s.title);
    }
    if crate::harness::of(target).map(|a| a.harness()) != Some(s.harness) {
        bail!("{to} isn't a {} account; a session moves only between accounts of its own harness.", s.harness.word());
    }
    target.ensure_on()?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Meter, Severity};

    #[test]
    fn a_checkout_made_inside_another_isnt_taken_for_it_until_its_listed() {
        let main = std::env::temp_dir().join(format!("codealong-unlisted-{}-{}", std::process::id(), crate::util::now_ms()));
        let made = main.join(".claude/worktrees/atlas");
        std::fs::create_dir_all(&made).unwrap();
        std::fs::write(made.join(".git"), "gitdir: elsewhere").unwrap();
        std::fs::create_dir_all(main.join("src")).unwrap();
        let lane = |path: &Path| crate::fixtures::lane(&path.to_string_lossy(), Vec::new());
        let board = Board { lanes: vec![lane(&main)], ..Board::default() };
        assert!(unlisted_checkout(&board, &made), "inside the main checkout, not listed yet");
        std::fs::create_dir_all(made.join("src")).unwrap();
        assert!(unlisted_checkout(&board, &made.join("src")), "and a folder of it");
        assert!(!unlisted_checkout(&board, &main.join("src")), "a folder of the main checkout is in it");
        assert!(!unlisted_checkout(&board, &main));
        let listed = Board { lanes: vec![lane(&main), lane(&made)], ..Board::default() };
        assert!(!unlisted_checkout(&listed, &made));
        assert_eq!(lane_at(&listed, &made).map(|l| l.path.as_str()), Some(made.to_string_lossy().as_ref()));
        let _ = std::fs::remove_dir_all(&main);
    }

    #[test]
    fn a_provider_flag_blocks_automated_resume_before_preparing_the_folder() {
        let s = crate::model::Session { flagged: true, ..crate::fixtures::session("claude:claude:flagged") };
        let key = s.key.clone();
        let board = Board { lanes: vec![crate::fixtures::lane("/missing-northwind-folder", vec![s])], ..Board::default() };
        let how = ResumeIn { place: Place::Background, model: None, effort: None };
        let err = resume(&board, &Config::default(), &key, &how, "PR checks failed", &crate::send::Sender::Codealong).unwrap_err();
        assert!(err.to_string().contains("flagged"), "{err}");
    }

    /// While the screen is locked a start that would open a terminal goes out of sight where the
    /// account can: under its harness's background service, else in Codealong, saying why; with
    /// neither, it fails saying why. A start that opens no terminal, or one a terminal can take,
    /// goes where it was asked.
    #[test]
    fn a_terminal_start_while_the_screen_is_locked_goes_out_of_sight() {
        use launch::{Host, Unhosted};
        let all = [Place::Terminal, Place::Background, Place::Codealong];
        for locked in [Err(Unhosted::Locked { tmux_installed: false }), Err(Unhosted::Locked { tmux_installed: true })] {
            // Claude Code goes under its background service.
            // Background opens a terminal only when the harness has no background service of its own.
        assert!(!opens_terminal(Place::Background, true));
        assert!(opens_terminal(Place::Background, false));
        assert!(opens_terminal(Place::Terminal, true));
        assert!(!opens_terminal(Place::Codealong, false));
        assert!(!opens_terminal(Place::ClaudeApp, true));
        let (place, why) = locked_place(Place::Terminal, &all, true, locked, "Ghostty").unwrap();
            assert_eq!(place, Place::Background);
            assert_eq!(why.as_deref(), Some("The screen is locked, and Ghostty can't open a terminal until you unlock it, so it goes on in the background instead."));
            assert_eq!(locked_place(Place::Background, &all, true, locked, "Ghostty").unwrap(), (Place::Background, None));
            // A harness with no service of its own: its Background is a terminal behind your
            // windows, so it goes on in Codealong.
            for asked in [Place::Terminal, Place::Background] {
                let (place, why) = locked_place(asked, &all, false, locked, "Ghostty").unwrap();
                assert_eq!(place, Place::Codealong);
                assert!(why.unwrap().ends_with("so it goes on in Codealong instead."));
            }
            // With nowhere else, the start says why it can't.
            let refused = locked_place(Place::Terminal, &[Place::Terminal, Place::Background], false, locked, "Ghostty").unwrap_err().to_string();
            assert!(refused.starts_with("The screen is locked, and Ghostty can't open a terminal until you unlock it."), "{refused}");
            // Places that open no terminal stay as they are.
            assert_eq!(locked_place(Place::Codealong, &all, false, locked, "Ghostty").unwrap(), (Place::Codealong, None));
            assert_eq!(locked_place(Place::ClaudeApp, &all, true, locked, "Ghostty").unwrap(), (Place::ClaudeApp, None));
        }
        // tmux missing where the setting says always is a setting to fix, not a place to go round.
        let refused = locked_place(Place::Terminal, &all, true, Err(Unhosted::NoTmux), "Ghostty").unwrap_err().to_string();
        assert!(refused.contains("tmux isn't installed"), "{refused}");
        // A terminal can take it, in its app or in tmux: it goes where it was asked.
        for hosted in [Ok(Host::App), Ok(Host::Tmux)] {
            assert_eq!(locked_place(Place::Terminal, &all, false, hosted, "Ghostty").unwrap(), (Place::Terminal, None));
        }
    }

    #[test]
    fn tells_a_moved_session_where_it_is_now() {
        let mut to = Lane::new("/r/app", "Acme", "app");
        to.origin = Origin::Main;
        to.callsign = "app".into();
        let (folder, from) = (Path::new("/r/app"), Path::new("/c/chats/2026-10-05-a1b2c3"));
        assert_eq!(
            moved_prompt(&to, folder, from, true),
            "This conversation has moved to /r/app, the main checkout of app. Work there from now on. What you made before is still in /c/chats/2026-10-05-a1b2c3, where you can read it. If the folder keeps instructions for agents, such as a CLAUDE.md or AGENTS.md, read them before you change anything."
        );
        to.origin = Origin::Script;
        to.branch = Some("login".into());
        assert!(moved_prompt(&to, folder, Path::new("/r/app-2"), false).starts_with("This conversation has moved to /r/app, a worktree of app on the branch login. Work there from now on. You were in /r/app-2 before. If"));
        // Into a chat of its own: nothing to read first.
        let mut chats = Lane::new("/c/chats", "Elsewhere", "Chats");
        chats.starts_chats = true;
        assert_eq!(moved_prompt(&chats, Path::new("/c/chats/2026-10-06-ffffff"), Path::new("/r/app"), false), "This conversation has moved to /c/chats/2026-10-06-ffffff, a folder of its own, outside every project. Work there from now on. You were in /r/app before.");
    }

    #[test]
    fn a_chat_gets_a_folder_of_its_own_named_for_the_day() {
        let root = crate::fixtures::scratch("chats");
        let (a, b) = (chat_folder_in(&root), chat_folder_in(&root));
        make_chat_folder(&a).unwrap();
        make_chat_folder(&b).unwrap();
        assert!(a.is_dir() && b.is_dir() && a != b);
        let name = crate::util::file_name(&a);
        let (y, m, d) = crate::util::civil_from_days(crate::util::today_local());
        assert!(name.starts_with(&format!("{y:04}-{m:02}-{d:02}-")), "{name}");
        assert_eq!(name.len(), "2026-10-05-a1b2c3".len());
    }

    fn account(name: &str, harness: &str, home: &str, command: Option<&str>) -> AccountCfg {
        AccountCfg { name: name.into(), harness: harness.into(), home: home.into(), command: command.map(String::from), start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }
    }

    /// A start that asks for out of sight (a helper, a schedule's run with no place) goes there,
    /// or fails where its account has nowhere out of sight: never into its app, where its prompt
    /// would wait for someone to send it.
    #[test]
    fn a_start_out_of_sight_fails_where_its_account_has_nowhere_out_of_sight() {
        let claude = account("claude", "claude", "~/.claude", None);
        let codex = account("codex", "codex", "~/.codex", None);
        assert_eq!(unnamed_place(&claude, &[Place::Codealong, Place::Terminal, Place::Background, Place::ClaudeApp], true).unwrap(), Place::Background);
        assert_eq!(unnamed_place(&codex, &[Place::Codealong, Place::CodexApp, Place::Terminal], true).unwrap(), Place::Codealong);
        // Its command line not here and no adapter in Codealong: only its app is left.
        let err = unnamed_place(&claude, &[Place::ClaudeApp], true).unwrap_err().to_string();
        assert!(err.contains("claude can't start a session out of sight"), "{err}");
        assert!(unnamed_place(&codex, &[Place::CodexApp], true).is_err());
        // A start that doesn't ask for it goes to its first place, its app included.
        assert_eq!(unnamed_place(&claude, &[Place::ClaudeApp], false).unwrap(), Place::ClaudeApp);
        assert!(unnamed_place(&claude, &[], false).is_err());
    }

    fn meter(key: &str, percent: f64, resets_at: Option<i64>) -> Meter {
        let severity = if percent >= 90.0 { Severity::Critical } else { Severity::Normal };
        Meter { key: key.into(), label: key.into(), window: key.into(), percent, resets_at, severity, model: None }
    }

    const NOW: i64 = 1_790_200_000_000;

    #[test]
    fn a_start_from_todos_links_them_to_its_session_or_waits_for_it() {
        let spec = |place: Place, worktree: bool, todos: &[&str]| StartSpec { lane_id: "/r/app".into(), account: "codex".into(), place, prompt: String::new(), model: None, effort: None, worktree, todos: todos.iter().map(|t| t.to_string()).collect(), from: None, helper: false, report: false, incognito: false };
        let known = Started { key: Some("claude:claude:abc".into()), message: None };
        let unknown = Started { key: None, message: None };
        // No todo, nothing to link.
        assert_eq!(linked(&spec(Place::Terminal, false, &[]), &known, "claude", NOW), None);
        // Codealong chose the session's ID: every todo is linked to it and to its worktree at once.
        let link = linked(&spec(Place::Terminal, false, &["t-1", "t-2"]), &known, "claude", NOW).unwrap();
        assert_eq!(link, Linked { ids: vec!["t-1".into(), "t-2".into()], lane: Some("/r/app".into()), session: known.key.clone(), pending: None });
        // An app picks the ID: the todos wait for the account's next session there, by the
        // account's own harness.
        let link = linked(&spec(Place::CodexApp, false, &["t-1"]), &unknown, "codex", NOW).unwrap();
        assert_eq!(link.pending, Some(PendingStart { lane: "/r/app".into(), harness: "codex".into(), account: "codex".into(), at: NOW }));
        assert_eq!((link.lane.as_deref(), link.session), (Some("/r/app"), None));
        // A session in a new worktree isn't in the one it started from, on a command line; the
        // apps have their own worktree choice, which the spec's doesn't reach.
        for place in [Place::Terminal, Place::Background] {
            assert_eq!(linked(&spec(place, true, &["t-1"]), &known, "claude", NOW).unwrap().lane, None);
        }
        assert_eq!(linked(&spec(Place::ClaudeApp, true, &["t-1"]), &unknown, "claude", NOW).unwrap().lane.as_deref(), Some("/r/app"));
        // Codealong's chats are one lane for every chat: a todo started in one is the session's.
        let chat = StartSpec { lane_id: config::chats_dir().to_string_lossy().into_owned(), ..spec(Place::Terminal, false, &["t-1"]) };
        assert_eq!(linked(&chat, &known, "claude", NOW).unwrap().lane, None);
    }
    const HOUR: i64 = 3_600_000;
    const MIN: i64 = 60_000;

    /// An account's 5-hour and weekly use, and in how many hours its week resets.
    fn usage(account: &str, session: f64, week: f64, week_resets_in: Option<i64>) -> Usage {
        Usage {
            account: account.into(),
            harness: Harness::Claude,
            plan: None,
            meters: vec![meter("session", session, Some(NOW + 2 * HOUR)), meter("week", week, week_resets_in.map(|h| NOW + h * HOUR))],
            as_of: Some(NOW),
            error: None,
            needs_sign_in: false,
            loading: false,
            no_limits: false,
            preferred: false,
            rate_limited: false,
            extra_usable: None,
            signed_in_as: None,
        }
    }

    fn limited(key: &str, at: i64, resets_at: Option<i64>) -> Session {
        let limit = crate::model::SessionLimit { at, resets_at, model: Some("claude-opus-5-5".into()), ..Default::default() };
        Session { status: crate::model::Status::Error, last_activity: at, limit: Some(limit), ..on(key, crate::model::Status::Error, at) }
    }

    /// A session of the account its key names (`claude:claude2:b` is claude2's).
    fn on(key: &str, status: crate::model::Status, last_activity: i64) -> Session {
        let account = key.split(':').nth(1).unwrap_or("claude").to_string();
        Session { status, last_activity, account, ..crate::fixtures::session(key) }
    }

    fn claude_accounts() -> Vec<AccountCfg> {
        ["claude", "claude2", "claude3"].iter().map(|n| account(n, "claude", &format!("~/.{n}"), Some(n))).chain([account("codex", "codex", "~/.codex", None)]).collect()
    }

    fn moves_of(sessions: &mut [Session], usages: &[Usage]) -> Vec<Option<String>> {
        limit_moves(sessions, &claude_accounts(), None, usages, |_| true, |_, _, _| true, NOW);
        sessions.iter().map(|s| s.limit.as_ref().and_then(|l| l.move_to.clone())).collect()
    }

    #[test]
    fn a_limited_session_moves_to_another_account_of_its_harness_with_room() {
        let mut s = [limited("claude:claude:a", NOW - MIN, Some(NOW + HOUR))];
        // claude3's week resets soonest, as Auto would start it; same-harness accounts come before codex.
        let usages = [usage("claude", 100.0, 60.0, Some(30)), usage("claude2", 20.0, 40.0, Some(100)), usage("claude3", 10.0, 50.0, Some(20))];
        assert_eq!(moves_of(&mut s, &usages), [Some("claude3".to_string())]);
        // One near a limit by its meters has no room: claude3's session is at 95%.
        let usages = [usage("claude2", 20.0, 40.0, Some(100)), usage("claude3", 95.0, 50.0, Some(20))];
        assert_eq!(moves_of(&mut s, &usages), [Some("claude2".to_string())]);
        // When no same-harness account has room, falls back to another provider with room (codex).
        let usages = [usage("claude2", 92.0, 40.0, Some(100)), usage("claude3", 95.0, 50.0, Some(20))];
        assert_eq!(moves_of(&mut s, &usages), [Some("codex".to_string())]);
        // When every account is near a limit (or signed out), nothing's offered.
        let codex_full = Usage { account: "codex".into(), harness: Harness::Codex, ..usage("codex", 95.0, 50.0, Some(20)) };
        let all_full = [usage("claude2", 92.0, 40.0, Some(100)), usage("claude3", 95.0, 50.0, Some(20)), codex_full];
        assert_eq!(moves_of(&mut s, &all_full), [None]);
        // A limit that has lifted goes on where it is.
        let mut lifted = [limited("claude:claude:a", NOW - 3 * HOUR, Some(NOW - HOUR))];
        assert_eq!(moves_of(&mut lifted, &[usage("claude2", 20.0, 40.0, None)]), [None]);
        // Non-Claude harnesses (Codex, Antigravity) also suggest an account with room for cross-provider handoff.
        let mut codex = [Session { harness: Harness::Codex, account: "codex".into(), ..limited("codex:codex:t", NOW - MIN, None) }];
        assert_eq!(moves_of(&mut codex, &[usage("claude2", 20.0, 40.0, Some(100)), usage("claude3", 95.0, 50.0, Some(20))]), [Some("claude2".to_string())]);
    }

    #[test]
    fn an_account_its_own_sessions_say_is_out_isnt_offered() {
        // A spend limit shows on no meter: claude2's meters have room, but a session of its own
        // was refused after claude's was, and nothing of claude2's has got through since.
        let usages = [usage("claude2", 20.0, 40.0, Some(100)), usage("claude3", 30.0, 50.0, Some(120))];
        let mut s = [limited("claude:claude:a", NOW - 10 * MIN, None), limited("claude:claude2:b", NOW - 5 * MIN, None)];
        assert_eq!(moves_of(&mut s, &usages), [Some("claude3".to_string()), Some("claude3".to_string())]);
        // A turn of claude2's that ended since without one says it has room again; one still
        // working says nothing yet.
        let mut s = [limited("claude:claude:a", NOW - 10 * MIN, None), limited("claude:claude2:b", NOW - 5 * MIN, None), on("claude:claude2:c", crate::model::Status::Working, NOW - MIN)];
        assert_eq!(moves_of(&mut s, &usages)[0].as_deref(), Some("claude3"));
        let mut s = [limited("claude:claude:a", NOW - 10 * MIN, None), limited("claude:claude2:b", NOW - 5 * MIN, None), on("claude:claude2:c", crate::model::Status::Unread, NOW - MIN)];
        assert_eq!(moves_of(&mut s, &usages)[0].as_deref(), Some("claude2"));
        // Word of a refusal lasts until its limit lifts, or a month when it didn't say.
        let lifted = [limited("claude:claude2:b", NOW - 2 * HOUR, Some(NOW - HOUR)), limited("claude:claude2:c", NOW - 32 * 24 * HOUR, None)];
        assert!(refused_accounts(&lifted, NOW).is_empty());
    }

    fn cand(name: &str, preferred: bool) -> Candidate<'_> {
        Candidate { name, preferred, model: None, usage_cap: None, buffer: None }
    }

    fn pick(cs: &[Candidate], us: &[Usage]) -> (String, AutoReason) {
        let p = auto_pick(cs, us, NOW).unwrap();
        (p.account, p.reason)
    }

    #[test]
    fn auto_spends_the_week_that_resets_soonest() {
        let cs = [cand("claude", true), cand("claude2", true)];
        // claude2 has less room, but its week resets first: its room is the first to be lost.
        assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 70.0, Some(90))]), ("claude2".into(), AutoReason::Reset));
        // A week that hasn't started has nothing to lose.
        assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 0.0, 0.0, None)]).0, "claude");
        // Without a reset under way, the most room.
        assert_eq!(pick(&cs, &[usage("claude", 38.0, 20.0, None), usage("claude2", 12.0, 45.0, None)]), ("claude".into(), AutoReason::Room));
        // Near a limit is no room, while another has some.
        assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 95.0, 70.0, Some(6))]).0, "claude");
        // All near: the least full.
        assert_eq!(pick(&cs, &[usage("claude", 92.0, 20.0, Some(100)), usage("claude2", 95.0, 70.0, Some(6))]), ("claude".into(), AutoReason::Room));
        // An account's own usage_cap passes it over before 90%, or allows above 90% when raised.
        let capped = [cand("claude", true), Candidate { usage_cap: Some(70), ..cand("claude2", true) }];
        assert_eq!(pick(&capped, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 70.0, Some(6))]).0, "claude");
        let raised = [cand("claude", true), Candidate { usage_cap: Some(98), ..cand("claude2", true) }];
        assert_eq!(pick(&raised, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 91.0, Some(6))]).0, "claude2");
    }

    #[test]
    fn auto_ignores_non_weekly_per_model_window_resets() {
        // Antigravity (`model:Gemini:5h`), Codex (`model:GPT-5.3-Codex-Spark` on a 5h window) and
        // Cursor (`model:Cursor` / `model:Other` monthly billing) emit non-weekly `model:*`
        // meters. None may beat another account's weekly reset, while all still count toward caps
        // and fullness.
        let cs = [cand("claude", true), cand("antigravity", true)];
        let ag = |week_h: i64, five_h_pct: f64, five_h: i64| Usage {
            harness: Harness::Antigravity,
            meters: vec![
                Meter { model: Some("Gemini".into()), window: "Weekly, Gemini models".into(), ..meter("model:Gemini", 28.0, Some(NOW + week_h * HOUR)) },
                Meter { model: Some("Gemini".into()), window: "5h, Gemini models".into(), ..meter("model:Gemini:5h", five_h_pct, Some(NOW + five_h * HOUR)) },
            ],
            ..usage("antigravity", 0.0, 0.0, None)
        };
        let claude = usage("claude", 10.0, 58.0, Some(8));
        // Claude's week resets in 8h vs Antigravity's week in 25h; Antigravity's 4h 5h window doesn't win.
        assert_eq!(
            auto_pick(&cs, &[claude.clone(), ag(25, 2.0, 4)], NOW),
            Some(AutoPick { account: "claude".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 8 * HOUR) })
        );
        // When Antigravity's weekly meter really resets sooner (6h), it wins with the weekly reset, not the 4h 5h reset.
        assert_eq!(
            auto_pick(&cs, &[claude.clone(), ag(6, 2.0, 4)], NOW),
            Some(AutoPick { account: "antigravity".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 6 * HOUR) })
        );
        // The 5h meter still counts toward fullness / near-limit.
        assert_eq!(
            auto_pick(&cs, &[claude.clone(), ag(6, 95.0, 4)], NOW),
            Some(AutoPick { account: "claude".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 8 * HOUR) })
        );

        // Codex: a 5h Spark window resetting in 1h must not beat another account's 24h weekly reset,
        // while a near-limit 5h Spark window still disqualifies the account.
        let codex_cs = [cand("codex", true), cand("codex2", true)];
        let codex_spark = |acct: &str, week_h: i64, spark_win: &str, spark_pct: f64, spark_h: i64| Usage {
            harness: Harness::Codex,
            meters: vec![
                Meter { window: "Weekly".into(), ..meter("week", 20.0, Some(NOW + week_h * HOUR)) },
                Meter { model: Some("GPT-5.3-Codex-Spark".into()), window: spark_win.into(), ..meter("model:GPT-5.3-Codex-Spark", spark_pct, Some(NOW + spark_h * HOUR)) },
            ],
            ..usage(acct, 0.0, 0.0, None)
        };
        let codex_soon = usage("codex2", 10.0, 30.0, Some(24));
        assert_eq!(
            auto_pick(&codex_cs, &[codex_spark("codex", 72, "5h window, GPT-5.3-Codex-Spark only", 15.0, 1), codex_soon.clone()], NOW),
            Some(AutoPick { account: "codex2".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 24 * HOUR) })
        );
        // A weekly Spark window resetting sooner still counts as a weekly reset, unless near its cap.
        assert_eq!(
            auto_pick(&codex_cs, &[codex_spark("codex", 72, "Weekly, GPT-5.3-Codex-Spark only", 15.0, 12), codex_soon.clone()], NOW),
            Some(AutoPick { account: "codex".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 12 * HOUR) })
        );
        assert_eq!(
            auto_pick(&codex_cs, &[codex_spark("codex", 12, "5h window, GPT-5.3-Codex-Spark only", 95.0, 1), codex_soon], NOW),
            Some(AutoPick { account: "codex2".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 24 * HOUR) })
        );

        // Cursor: monthly billing limits don't beat a weekly reset, while still counting toward room and caps.
        let cursor_cs = [cand("claude", true), cand("cursor", true)];
        let cursor_usage = |pct: f64, resets_h: i64| Usage {
            harness: Harness::Cursor,
            meters: vec![
                Meter { model: Some("Cursor".into()), window: "Monthly, Cursor models (Auto, Composer and Cursor Grok)".into(), ..meter("model:Cursor", 0.0, Some(NOW + resets_h * HOUR)) },
                Meter { model: Some("Other".into()), window: "Monthly, other models".into(), ..meter("model:Other", pct, Some(NOW + resets_h * HOUR)) },
            ],
            ..usage("cursor", 0.0, 0.0, None)
        };
        assert_eq!(
            auto_pick(&cursor_cs, &[claude, cursor_usage(20.0, 4)], NOW),
            Some(AutoPick { account: "claude".into(), reason: AutoReason::Reset, resets_at: Some(NOW + 8 * HOUR) })
        );
        // Without a weekly reset under way, Cursor's monthly percent still decides room and caps.
        assert_eq!(
            auto_pick(&cursor_cs, &[usage("claude", 10.0, 50.0, None), cursor_usage(20.0, 4)], NOW),
            Some(AutoPick { account: "cursor".into(), reason: AutoReason::Room, resets_at: None })
        );
        assert_eq!(
            auto_pick(&cursor_cs, &[usage("claude", 10.0, 50.0, None), cursor_usage(95.0, 4)], NOW),
            Some(AutoPick { account: "claude".into(), reason: AutoReason::Room, resets_at: None })
        );
    }

    #[test]
    fn auto_leaves_the_last_room_before_a_reset_to_the_sessions_running_there() {
        let cs = [cand("claude", true), cand("claude2", true)];
        // claude2's week resets first, but at 85% of a limit, its 5-hour one too, what's left is
        // for the sessions already on it: claude's week is the next to reset, else the most room.
        for (session, week) in [(30.0, 85.0), (87.0, 40.0)] {
            assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", session, week, Some(6))]), ("claude".into(), AutoReason::Reset));
            assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, None), usage("claude2", session, week, Some(6))]), ("claude".into(), AutoReason::Room));
        }
        assert_eq!(pick(&cs, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 84.0, Some(6))]), ("claude2".into(), AutoReason::Reset));
        // The next reset to come still goes first.
        let three = [cand("claude", true), cand("claude2", true), cand("claude3", true)];
        let us = [usage("claude", 10.0, 20.0, None), usage("claude2", 30.0, 86.0, Some(6)), usage("claude3", 10.0, 50.0, Some(40))];
        assert_eq!(pick(&three, &us), ("claude3".into(), AutoReason::Reset));
        // Still room, so it's taken when no other account has more.
        assert_eq!(pick(&cs, &[usage("claude", 10.0, 89.0, Some(100)), usage("claude2", 30.0, 86.0, Some(6))]), ("claude2".into(), AutoReason::Room));
        // `[routing] buffer` leaves more, or none.
        let wide = [cand("claude", true), Candidate { buffer: Some(20), ..cand("claude2", true) }];
        assert_eq!(pick(&wide, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 72.0, Some(6))]), ("claude".into(), AutoReason::Reset));
        let none = [cand("claude", true), Candidate { buffer: Some(0), ..cand("claude2", true) }];
        assert_eq!(pick(&none, &[usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 30.0, 89.0, Some(6))]), ("claude2".into(), AutoReason::Reset));
    }

    #[test]
    fn auto_keeps_to_preferred_accounts_while_they_have_room() {
        let cs = [cand("claude", true), cand("codex", false)];
        let codex_soon = usage("codex", 0.0, 10.0, Some(3));
        assert_eq!(pick(&cs, &[usage("claude", 50.0, 80.0, Some(100)), codex_soon.clone()]).0, "claude");
        // A preferred account without numbers yet still goes first.
        assert_eq!(pick(&cs, &[codex_soon.clone()]), ("claude".into(), AutoReason::First));
        // Out of room: the others.
        assert_eq!(pick(&cs, &[usage("claude", 50.0, 95.0, Some(100)), codex_soon.clone()]), ("codex".into(), AutoReason::Reset));
        // Signed out counts as out.
        let signed_out = Usage { needs_sign_in: true, ..usage("claude", 0.0, 0.0, None) };
        assert_eq!(pick(&cs, &[signed_out, codex_soon]).0, "codex");
        assert_eq!(pick(&[cand("codex", false), cand("claude", true)], &[]).0, "claude");
    }

    #[test]
    fn auto_counts_only_the_models_limits() {
        assert!(spends(Some("opus"), None, &[]));
        assert!(!spends(Some("opus[1m]"), Some("Fable"), &[]));
        assert!(spends(Some("claude-opus-5-5"), Some("Opus"), &[]));
        assert!(spends(Some("fable"), Some("Fable"), &[]));
        assert!(spends(Some("best"), Some("Fable"), &[]));
        assert!(spends(None, Some("Fable"), &[]));
        // Antigravity's limits are for groups of models: a model spends its own group's only.
        let groups = [Meter { model: Some("Gemini".into()), ..meter("model:Gemini", 95.0, None) }, Meter { model: Some("Claude & GPT".into()), ..meter("model:Claude & GPT", 10.0, None) }];
        let spent = |model: Option<&str>| groups.iter().filter(|m| spends(model, m.model.as_deref(), &groups)).map(|m| m.label.as_str()).collect::<Vec<_>>();
        assert_eq!(spent(Some("gemini-3.8-flash-low")), ["model:Gemini"]);
        assert_eq!(spent(Some("claude-sonnet-4-6")), ["model:Claude & GPT"]);
        assert_eq!(spent(Some("gpt-oss-120b")), ["model:Claude & GPT"]);
        assert_eq!(spent(None), ["model:Gemini", "model:Claude & GPT"]);
        // Codex's limit for one model leaves another model of its own alone no more than before.
        let codex = [meter("week", 20.0, None), Meter { model: Some("GPT-5.3-Codex-Spark".into()), ..meter("model:GPT-5.3-Codex-Spark", 50.0, None) }];
        assert!(spends(Some("gpt-5.5-codex"), Some("GPT-5.3-Codex-Spark"), &codex));
        assert!(spends(Some("gpt-5.3-codex-spark"), Some("GPT-5.3-Codex-Spark"), &codex));
        let ag = Usage { meters: groups.to_vec(), ..usage("antigravity", 0.0, 0.0, None) };
        assert!(near_limit(&ag, Some("gemini-3.8-flash-low"), None) && !near_limit(&ag, Some("claude-opus-4-6"), None));
        assert!(near_limit(&ag, Some("claude-opus-4-6"), Some(10)));
        let mut u = usage("claude", 10.0, 20.0, Some(20));
        u.meters.push(Meter { model: Some("Fable".into()), ..meter("model:Fable", 100.0, Some(NOW + 20 * HOUR)) });
        let us = [u, usage("claude2", 20.0, 50.0, None)];
        let on = |m| [Candidate { model: Some(m), ..cand("claude", true) }, Candidate { model: Some(m), ..cand("claude2", true) }];
        assert_eq!(pick(&on("opus"), &us).0, "claude");
        assert_eq!(pick(&on("fable"), &us).0, "claude2");
    }

    #[test]
    fn routing_groups_alternate_harnesses_round_robin_and_respect_usage_caps() {
        use config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let home = Path::new("/Users/me");
        let cfg = Config {
            accounts: vec![
                AccountCfg { usage_cap: Some(80), ..account("claude", "claude", "/Users/me/.claude", Some("claude")) },
                account("claude2", "claude", "/Users/me/.claude2", Some("claude2")),
                account("codex", "codex", "/Users/me/.codex", Some("codex")),
            ],
            ..Config::default()
        };
        let members = vec![
            GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() },
            GroupMemberCfg { account: "claude2".into(), model: "sonnet".into(), effort: String::new() },
            GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() },
        ];
        let alt = RoutingGroupCfg { name: "reviewers".into(), strategy: RoutingStrategy::AlternateHarness, members: members.clone(), ..RoutingGroupCfg::default() };
        let usages = [usage("claude", 20.0, 30.0, Some(40)), usage("claude2", 10.0, 20.0, Some(80)), usage("codex", 15.0, 25.0, Some(20))];
        // First pick takes the first harness (Claude) and the account in it whose week resets soonest (claude).
        assert_eq!(
            pick_from_group_in(&alt, &cfg, &usages, &[], &[], &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "claude".into(), model: Some("opus".into()), effort: None, roomy: true })
        );
        // After a Claude review, it switches to Codex.
        let recent = vec![("claude".to_string(), Harness::Claude, Some("opus".to_string()), NOW - 10)];
        assert_eq!(
            pick_from_group_in(&alt, &cfg, &usages, &[], &recent, &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "codex".into(), model: None, effort: None, roomy: true })
        );
        // After Codex ran more recently than Claude, it switches back to Claude, passing over claude when it hits its 80% usage_cap.
        let recent2 = vec![("claude".to_string(), Harness::Claude, Some("opus".to_string()), NOW - 20), ("codex".to_string(), Harness::Codex, None, NOW - 5)];
        let capped = [usage("claude", 20.0, 82.0, Some(40)), usage("claude2", 10.0, 20.0, Some(80)), usage("codex", 15.0, 25.0, Some(20))];
        assert_eq!(
            pick_from_group_in(&alt, &cfg, &capped, &[], &recent2, &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "claude2".into(), model: Some("sonnet".into()), effort: None, roomy: true })
        );
        // Avoiding Claude (for a PR Claude wrote) picks Codex even when Claude was used less recently.
        assert_eq!(
            pick_from_group_in(&alt, &cfg, &usages, &[], &recent2, &[], None, Some(Harness::Claude), NOW, home, |_| true),
            Some(GroupPick { account: "codex".into(), model: None, effort: None, roomy: true })
        );
        // Round-robin rotates across every roomy member in order.
        let rr = RoutingGroupCfg { name: "rr".into(), strategy: RoutingStrategy::RoundRobin, members, ..RoutingGroupCfg::default() };
        let recent_rr = vec![("claude".to_string(), Harness::Claude, Some("opus".to_string()), NOW - 30), ("claude2".to_string(), Harness::Claude, Some("sonnet".to_string()), NOW - 10)];
        assert_eq!(
            pick_from_group_in(&rr, &cfg, &usages, &[], &recent_rr, &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "codex".into(), model: None, effort: None, roomy: true })
        );
        // Multiple members on the same account keep their own model when the second has more room,
        // and round-robin rotates across models on the same account.
        let same_acct = RoutingGroupCfg {
            name: "models".into(),
            strategy: RoutingStrategy::Usage,
            members: vec![
                GroupMemberCfg { account: "claude2".into(), model: "opus".into(), effort: String::new() },
                GroupMemberCfg { account: "claude2".into(), model: "sonnet".into(), effort: String::new() },
            ],
            ..RoutingGroupCfg::default()
        };
        let mut per_model = usage("claude2", 10.0, 20.0, None);
        per_model.meters.push(Meter { model: Some("Opus".into()), ..meter("model:Opus", 80.0, None) });
        assert_eq!(
            pick_from_group_in(&same_acct, &cfg, &[per_model], &[], &[], &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "claude2".into(), model: Some("sonnet".into()), effort: None, roomy: true })
        );
        let rr_models = RoutingGroupCfg { strategy: RoutingStrategy::RoundRobin, ..same_acct };
        let after_opus = vec![("claude2".to_string(), Harness::Claude, Some("claude-opus-4-6".to_string()), NOW - 5)];
        assert_eq!(
            pick_from_group_in(&rr_models, &cfg, &usages, &[], &after_opus, &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "claude2".into(), model: Some("sonnet".into()), effort: None, roomy: true })
        );
        let after_sonnet = vec![
            ("claude2".to_string(), Harness::Claude, Some("claude-opus-4-6".to_string()), NOW - 10),
            ("claude2".to_string(), Harness::Claude, Some("claude-sonnet-4-6".to_string()), NOW - 2),
        ];
        assert_eq!(
            pick_from_group_in(&rr_models, &cfg, &usages, &[], &after_sonnet, &[], None, None, NOW, home, |_| true),
            Some(GroupPick { account: "claude2".into(), model: Some("opus".into()), effort: None, roomy: true })
        );
    }

    // start.test.ts's "Auto's model" tests the same cases.
    #[test]
    fn autos_model_is_the_default_until_its_own_limit_is_nearly_used() {
        let fable = |percent: f64, opus: Option<f64>| {
            let mut u = usage("claude", 10.0, 20.0, Some(100));
            u.meters.push(Meter { model: Some("Fable".into()), ..meter("model:Fable", percent, None) });
            if let Some(o) = opus {
                u.meters.push(Meter { model: Some("Opus".into()), ..meter("model:Opus", o, None) });
            }
            u
        };
        assert_eq!(auto_model(Some("claude-fable-5-1"), Some(&fable(40.0, None)), None), None);
        assert_eq!(auto_model(Some("opus[1m]"), Some(&fable(99.0, None)), None), None);
        assert_eq!(auto_model(None, Some(&fable(99.0, None)), None), None);
        // The best other model, keeping the default's context size; Opus nearly used too: Sonnet.
        assert_eq!(auto_model(Some("claude-fable-5-1"), Some(&fable(95.0, None)), None).as_deref(), Some("opus"));
        assert_eq!(auto_model(Some("claude-fable-5-1[1m]"), Some(&fable(92.0, None)), None).as_deref(), Some("opus[1m]"));
        assert_eq!(auto_model(Some("fable"), Some(&fable(95.0, Some(96.0))), None).as_deref(), Some("sonnet"));
        // The account's own cap says when.
        assert_eq!(auto_model(Some("fable"), Some(&fable(75.0, None)), Some(70)).as_deref(), Some("opus"));
    }

    #[test]
    fn a_group_member_starts_on_its_model_and_effort_else_autos_and_the_accounts() {
        use config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let home = Path::new("/Users/me");
        let cfg = Config { accounts: vec![account("claude", "claude", "/Users/me/.claude", Some("claude")), account("codex", "codex", "/Users/me/.codex", Some("codex"))], ..Config::default() };
        let group = RoutingGroupCfg {
            name: "overflow".into(),
            strategy: RoutingStrategy::Fallback,
            members: vec![GroupMemberCfg { account: "claude".into(), model: String::new(), effort: "high".into() }, GroupMemberCfg { account: "codex".into(), model: "gpt-5.5".into(), effort: " ".into() }],
            ..RoutingGroupCfg::default()
        };
        let picked = |us: &[Usage]| pick_from_group_in(&group, &cfg, us, &[], &[], &[], None, None, NOW, home, |_| true);
        assert_eq!(picked(&[]), Some(GroupPick { account: "claude".into(), model: None, effort: Some("high".into()), roomy: true }));
        assert_eq!(picked(&[usage("claude", 10.0, 88.0, Some(100))]), Some(GroupPick { account: "codex".into(), model: Some("gpt-5.5".into()), effort: None, roomy: true }));
        // A member on Auto's model moves off a default whose own limit is nearly used.
        let mut u = usage("claude", 10.0, 20.0, Some(100));
        u.meters.push(Meter { model: Some("Fable".into()), ..meter("model:Fable", 95.0, None) });
        let home_dir = crate::fixtures::scratch("auto-model-home");
        let mut fable = cfg.clone();
        fable.accounts[0].home = home_dir.to_string_lossy().into_owned();
        std::fs::write(fable.accounts[0].home_path().join("settings.json"), r#"{"model": "claude-fable-5-1"}"#).unwrap();
        let pick = GroupPick { account: "claude".into(), model: None, effort: None, roomy: true };
        assert_eq!(with_auto_model(pick.clone(), &fable, &[u.clone()]).model.as_deref(), Some("opus"));
        assert_eq!(with_auto_model(GroupPick { model: Some("sonnet".into()), ..pick.clone() }, &fable, &[u]).model.as_deref(), Some("sonnet"));
        assert_eq!(with_auto_model(pick, &fable, &[]).model, None);
    }

    #[test]
    fn a_fallback_group_takes_its_members_in_order_while_they_have_room() {
        use config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let home = Path::new("/Users/me");
        let mut cfg = Config {
            accounts: vec![
                account("claude", "claude", "/Users/me/.claude", Some("claude")),
                account("claude2", "claude", "/Users/me/.claude2", Some("claude2")),
                account("codex", "codex", "/Users/me/.codex", Some("codex")),
            ],
            ..Config::default()
        };
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let group = RoutingGroupCfg { name: "overflow".into(), strategy: RoutingStrategy::Fallback, members: vec![member("codex"), member("claude2"), member("claude")], ..RoutingGroupCfg::default() };
        let picked = |cfg: &Config, us: &[Usage], avoid: Option<Harness>| pick_from_group_in(&group, cfg, us, &[], &[], &[], None, avoid, NOW, home, |_| true).map(|p| p.account);
        // The first member, whoever has more room or resets sooner, and whatever ran last.
        let roomy = [usage("codex", 50.0, 70.0, Some(100)), usage("claude2", 5.0, 10.0, Some(6)), usage("claude", 1.0, 2.0, Some(3))];
        assert_eq!(picked(&cfg, &roomy, None).as_deref(), Some("codex"));
        // Within 5% of its 90% cap, the next; no numbers yet counts as room.
        let full = [usage("codex", 20.0, 86.0, Some(100)), usage("claude", 1.0, 2.0, Some(3))];
        assert_eq!(picked(&cfg, &full, None).as_deref(), Some("claude2"));
        // A wider buffer moves on sooner, none later.
        let early = [usage("codex", 20.0, 76.0, Some(100)), usage("claude2", 5.0, 10.0, Some(6))];
        assert_eq!(picked(&cfg, &early, None).as_deref(), Some("codex"));
        cfg.routing.buffer = Some(15);
        assert_eq!(picked(&cfg, &early, None).as_deref(), Some("claude2"));
        cfg.routing.buffer = Some(0);
        assert_eq!(picked(&cfg, &full, None).as_deref(), Some("codex"));
        cfg.routing.buffer = None;
        // Every member within its buffer: the one with the most room, not the first.
        let all_close = [usage("codex", 20.0, 88.0, Some(100)), usage("claude2", 10.0, 87.0, None), usage("claude", 10.0, 86.0, None)];
        assert_eq!(picked(&cfg, &all_close, None).as_deref(), Some("claude"));
        // Keeping off a harness skips its members and keeps the order of the rest.
        assert_eq!(picked(&cfg, &roomy, Some(Harness::Codex)).as_deref(), Some("claude2"));
        // With no members listed, every account in config order, the first's harness no better
        // than another once all are close.
        let every = RoutingGroupCfg { members: Vec::new(), ..group.clone() };
        let picked_every = |us: &[Usage]| pick_from_group_in(&every, &cfg, us, &[], &[], &[], None, None, NOW, home, |_| true).map(|p| p.account);
        assert_eq!(picked_every(&roomy).as_deref(), Some("claude"));
        assert_eq!(picked_every(&[usage("claude", 10.0, 89.0, None), usage("claude2", 10.0, 88.0, None), usage("codex", 10.0, 86.0, None)]).as_deref(), Some("codex"));
    }

    // start.test.ts's "pace routing group" tests the same cases.
    #[test]
    fn a_pace_group_balances_burn_rate_short_headroom_and_active_load() {
        use config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let home = Path::new("/Users/me");
        let cfg = Config {
            accounts: vec![
                account("claude", "claude", "/Users/me/.claude", Some("claude")),
                account("claude2", "claude", "/Users/me/.claude2", Some("claude2")),
                account("codex", "codex", "/Users/me/.codex", Some("codex")),
            ],
            ..Config::default()
        };
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let group = RoutingGroupCfg { name: "personal".into(), strategy: RoutingStrategy::Pace, members: vec![member("claude"), member("claude2"), member("codex")], ..RoutingGroupCfg::default() };
        let picked = |g: &RoutingGroupCfg, us: &[Usage], sessions: &[Session], recent: &[(String, Harness, Option<String>, i64)], avoid: Option<Harness>| {
            pick_from_group_in(g, &cfg, us, sessions, recent, &[], None, avoid, NOW, home, |_| true).map(|p| p.account)
        };

        // Accounts resetting near the same time rotate as usage ticks up rather than draining the earlier one to 85%.
        let aligned = [usage("codex", 0.0, 3.0, Some(144)), usage("claude", 0.0, 0.0, Some(146))];
        assert_eq!(picked(&group, &aligned, &[], &[], None).as_deref(), Some("claude"));
        let after_claude = [usage("codex", 0.0, 3.0, Some(144)), usage("claude", 0.0, 5.0, Some(146))];
        assert_eq!(picked(&group, &after_claude, &[], &[], None).as_deref(), Some("codex"));

        // An account expiring soon still leads when its required burn rate is higher.
        let expiring = [usage("claude2", 20.0, 39.0, Some(4)), usage("codex", 0.0, 3.0, Some(144)), usage("claude", 0.0, 0.0, Some(146))];
        assert_eq!(picked(&group, &expiring, &[], &[], None).as_deref(), Some("claude2"));

        // A hot 5h window cools an account down in favor of a sibling with comparable weekly pace.
        let hot_5h = [usage("codex", 0.0, 3.0, Some(144)), usage("claude", 60.0, 0.0, Some(146))];
        assert_eq!(picked(&group, &hot_5h, &[], &[], None).as_deref(), Some("codex"));

        // Active (working) or recently started (<15m) sessions spread burst launches proportionally to burn rate.
        let spread = [usage("claude2", 0.0, 6.0, Some(72)), usage("claude", 0.0, 0.0, Some(144)), usage("codex", 0.0, 0.0, Some(144))];
        assert_eq!(picked(&group, &spread, &[], &[], None).as_deref(), Some("claude2"));
        let working_c2 = Session { account: "claude2".into(), live: true, status: crate::model::Status::Working, started_at: Some(NOW - 30 * 60_000), ..crate::fixtures::session("claude:claude2:s1") };
        assert_eq!(picked(&group, &spread, &[working_c2.clone()], &[], None).as_deref(), Some("claude"));
        let recent_c1 = Session { account: "claude".into(), live: true, status: crate::model::Status::Idle, started_at: Some(NOW - 5 * 60_000), ..crate::fixtures::session("claude:claude:s1") };
        assert_eq!(picked(&group, &spread, &[working_c2.clone(), recent_c1.clone()], &[], None).as_deref(), Some("codex"));
        // Once every account has one active session, claude2 (2x burn rate) takes the next start.
        let recent_cx = Session { account: "codex".into(), live: true, status: crate::model::Status::Idle, started_at: Some(NOW - 2 * 60_000), ..crate::fixtures::session("codex:codex:s1") };
        assert_eq!(picked(&group, &spread, &[working_c2, recent_c1, recent_cx], &[], None).as_deref(), Some("claude2"));
        // Idle sessions older than 15m no longer count as in-flight load.
        let old_idle = Session { account: "claude2".into(), live: true, status: crate::model::Status::Idle, started_at: Some(NOW - 20 * 60_000), ..crate::fixtures::session("claude:claude2:old") };
        assert_eq!(picked(&group, &spread, &[old_idle], &[], None).as_deref(), Some("claude2"));

        // Exact score ties break by least-recently-started, alternating instead of sticking to config order.
        let tied = [usage("claude", 0.0, 0.0, Some(144)), usage("codex", 0.0, 0.0, Some(144))];
        let recent_tie = vec![("claude".to_string(), Harness::Claude, None, NOW - 60 * 60_000)];
        assert_eq!(picked(&group, &tied, &[], &recent_tie, None).as_deref(), Some("codex"));

        // An unstarted weekly rolling pool (resets_at = None, 0%) assumes 7d and enters rotation once others are busy or used.
        let unstarted = Usage {
            account: "codex".into(),
            harness: Harness::Codex,
            meters: vec![Meter { key: "week".into(), label: "Week".into(), window: "Weekly".into(), percent: 0.0, resets_at: None, severity: Severity::Normal, model: None }],
            ..usage("codex", 0.0, 0.0, None)
        };
        assert_eq!(picked(&group, &[usage("claude", 0.0, 20.0, Some(150)), unstarted], &[], &[], None).as_deref(), Some("codex"));

        // Monthly limits (Cursor) yield to weekly early in the month, then lead in their final days.
        let cursor_cs = [
            PaceCandidate { name: "claude", model: None, usage_cap: None, buffer: None, active: 0, last_started: 0 },
            PaceCandidate { name: "cursor", model: None, usage_cap: None, buffer: None, active: 0, last_started: 0 },
        ];
        let monthly = |pct: f64, hours: i64| Usage {
            account: "cursor".into(),
            harness: Harness::Cursor,
            meters: vec![Meter { key: "model:Cursor".into(), label: "Cursor".into(), window: "Monthly, Cursor models".into(), percent: pct, resets_at: Some(NOW + hours * HOUR), severity: Severity::Normal, model: Some("Cursor".into()) }],
            ..usage("cursor", 0.0, 0.0, None)
        };
        assert_eq!(pace_pick_indexed(&cursor_cs, &[usage("claude", 0.0, 0.0, Some(144)), monthly(0.0, 16 * 24)], NOW).map(|(_, p)| p.account).as_deref(), Some("claude"));
        assert_eq!(pace_pick_indexed(&cursor_cs, &[usage("claude", 0.0, 0.0, Some(144)), monthly(0.0, 48)], NOW).map(|(_, p)| p.account).as_deref(), Some("cursor"));

        // Members inside their buffer yield to clear members, then unmeasured members; once all are in buffer, least-full wins.
        assert_eq!(picked(&group, &[usage("claude2", 0.0, 86.0, Some(4)), usage("claude", 0.0, 50.0, Some(144))], &[], &[], None).as_deref(), Some("claude"));
        assert_eq!(picked(&group, &[usage("claude2", 0.0, 88.0, Some(4)), usage("claude", 0.0, 86.0, Some(144))], &[], &[], None).as_deref(), Some("codex"));
        assert_eq!(picked(&group, &[usage("claude2", 0.0, 88.0, Some(4)), usage("claude", 0.0, 86.0, Some(144)), usage("codex", 0.0, 89.0, Some(144))], &[], &[], None).as_deref(), Some("claude"));

        // Empty members paces across all enabled accounts equally (not locked to the first harness).
        let every = RoutingGroupCfg { members: Vec::new(), ..group.clone() };
        assert_eq!(picked(&every, &[usage("claude", 0.0, 30.0, Some(144)), usage("claude2", 0.0, 30.0, Some(144)), usage("codex", 0.0, 0.0, Some(144))], &[], &[], None).as_deref(), Some("codex"));

        // Multi-model members on the same account isolate active load to their own model.
        let multi = RoutingGroupCfg {
            members: vec![
                GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() },
                GroupMemberCfg { account: "claude".into(), model: "sonnet".into(), effort: String::new() },
            ],
            ..group.clone()
        };
        let working_opus = Session { account: "claude".into(), model: Some("claude-opus-5-5".into()), live: true, status: crate::model::Status::Working, started_at: Some(NOW - 2 * 60_000), ..crate::fixtures::session("claude:claude:op") };
        assert_eq!(
            pick_from_group_in(&multi, &cfg, &[usage("claude", 0.0, 10.0, Some(144))], &[working_opus], &[], &[], None, None, NOW, home, |_| true).and_then(|p| p.model),
            Some("sonnet".into())
        );

        // Independently resetting weekly and per-model meters stay paired: an 80%-used weekly
        // limit (150h) with a 5%-used model limit (1h) is limited by its weekly rate, not 10%/hr.
        let mut split_resets = usage("claude", 0.0, 80.0, Some(150));
        split_resets.meters.push(Meter { key: "model:Fable".into(), label: "Fable".into(), window: "Weekly, Fable only".into(), percent: 5.0, resets_at: Some(NOW + HOUR), severity: Severity::Normal, model: Some("Fable".into()) });
        let with_fable = RoutingGroupCfg {
            members: vec![
                GroupMemberCfg { account: "claude".into(), model: "fable".into(), effort: String::new() },
                member("codex"),
            ],
            ..group.clone()
        };
        assert_eq!(picked(&with_fable, &[split_resets, usage("codex", 0.0, 15.0, Some(24))], &[], &[], None).as_deref(), Some("codex"));
        // An unstarted 0% per-model pool alongside an expiring per-model pool (e.g. unsplit
        // Antigravity Gemini 39%/4h + Claude & GPT 0%/None) doesn't mask the expiring pool.
        let ag_like = Usage {
            account: "codex".into(),
            harness: Harness::Codex,
            meters: vec![
                Meter { key: "model:Gemini".into(), label: "Gemini".into(), window: "Weekly, Gemini models".into(), percent: 39.0, resets_at: Some(NOW + 4 * HOUR), severity: Severity::Normal, model: Some("Gemini".into()) },
                Meter { key: "model:Claude & GPT".into(), label: "Claude & GPT".into(), window: "Weekly, Claude & GPT models".into(), percent: 0.0, resets_at: None, severity: Severity::Normal, model: Some("Claude & GPT".into()) },
            ],
            ..usage("codex", 0.0, 0.0, None)
        };
        assert_eq!(picked(&group, &[usage("claude", 0.0, 0.0, Some(144)), ag_like], &[], &[], None).as_deref(), Some("codex"));

        // Overlapping model names on the same account (`gpt-5.4` vs `gpt-5.4-mini`) don't
        // double-charge one active/recent session to both members.
        let overlapping = RoutingGroupCfg {
            members: vec![
                GroupMemberCfg { account: "claude".into(), model: "gpt-5.4".into(), effort: String::new() },
                GroupMemberCfg { account: "claude".into(), model: "gpt-5.4-mini".into(), effort: String::new() },
            ],
            ..group.clone()
        };
        let s_base = Session { account: "claude".into(), model: Some("gpt-5.4".into()), live: true, status: crate::model::Status::Working, started_at: Some(NOW - 2 * 60_000), ..crate::fixtures::session("claude:claude:g1") };
        let r_base = vec![("claude".to_string(), Harness::Claude, Some("gpt-5.4".to_string()), NOW - 2 * 60_000)];
        assert_eq!(
            pick_from_group_in(&overlapping, &cfg, &[usage("claude", 0.0, 10.0, Some(144))], &[s_base.clone()], &r_base, &[], None, None, NOW, home, |_| true).and_then(|p| p.model),
            Some("gpt-5.4-mini".into())
        );
        let s_mini = Session { account: "claude".into(), model: Some("gpt-5.4-mini".into()), live: true, status: crate::model::Status::Working, started_at: Some(NOW - 60_000), ..crate::fixtures::session("claude:claude:g2") };
        let r_both = vec![
            ("claude".to_string(), Harness::Claude, Some("gpt-5.4".to_string()), NOW - 2 * 60_000),
            ("claude".to_string(), Harness::Claude, Some("gpt-5.4-mini".to_string()), NOW - 60_000),
        ];
        assert_eq!(
            pick_from_group_in(&overlapping, &cfg, &[usage("claude", 0.0, 10.0, Some(144))], &[s_base, s_mini], &r_both, &[], None, None, NOW, home, |_| true).and_then(|p| p.model),
            Some("gpt-5.4".into())
        );

        // `avoid` keeps off the author's harness.
        assert_eq!(picked(&group, &expiring, &[], &[], Some(Harness::Claude)).as_deref(), Some("codex"));
    }

    /// A member that names no model is held to the limits of the model its account starts on
    /// (`Adapter::default_model`), not to every pool its account has: Antigravity's Gemini week,
    /// barely used and ending tomorrow, was scored by its Claude & GPT week, which a start on a
    /// Gemini default never spends, so its room went unused while other members took the starts
    /// (2026-12-18). With no default known, every pool still counts. start.test.ts's "a member
    /// with no model counts its default model's limits" tests the same cases.
    #[test]
    fn a_member_with_no_model_counts_its_default_models_limits() {
        let pools = |gemini: f64, claude_gpt: f64| Usage {
            account: "agy".into(),
            harness: Harness::Antigravity,
            meters: vec![
                Meter { model: Some("Gemini".into()), ..meter("model:Gemini", gemini, Some(NOW + 26 * HOUR)) },
                Meter { model: Some("Claude & GPT".into()), ..meter("model:Claude & GPT", claude_gpt, Some(NOW + 75 * HOUR)) },
            ],
            ..usage("agy", 0.0, 0.0, None)
        };
        let usages = [pools(18.0, 40.0), usage("claude", 0.0, 30.0, Some(72))];
        let cs = |default: Option<&'static str>| {
            [
                PaceCandidate { name: "agy", model: default, usage_cap: None, buffer: None, active: 0, last_started: 0 },
                PaceCandidate { name: "claude", model: None, usage_cap: None, buffer: None, active: 0, last_started: 0 },
            ]
        };
        let paced = |default| pace_pick_indexed(&cs(default), &usages, NOW).map(|(_, p)| p);
        // Gemini's (90 - 18) / 26h leads Claude's (90 - 30) / 72h, and the pick names Gemini's reset.
        assert_eq!(paced(Some("gemini-4-neon-xhigh")), Some(AutoPick { account: "agy".into(), reason: AutoReason::Pace, resets_at: Some(NOW + 26 * HOUR) }));
        // Unknown, the tightest pool rules: Claude & GPT's (90 - 40) / 75h trails Claude's.
        assert_eq!(paced(None).map(|p| p.account).as_deref(), Some("claude"));

        // The usage strategy, and whether a member has room or is within its buffer, go by the
        // same limits: a full Claude & GPT week leaves a Gemini default room.
        let full_other = pools(18.0, 92.0);
        assert!(!near_limit(&full_other, Some("gemini-4-neon-xhigh"), None) && !in_buffer(&full_other, Some("gemini-4-neon-xhigh"), None, None));
        assert!(near_limit(&full_other, None, None));
        let usage_cs = |default: Option<&'static str>| [Candidate { name: "agy", preferred: true, model: default, usage_cap: None, buffer: None }, Candidate { name: "claude", preferred: true, model: None, usage_cap: None, buffer: None }];
        let by_usage = |default| auto_pick(&usage_cs(default), &[full_other.clone(), usage("claude", 0.0, 30.0, Some(72))], NOW).map(|p| p.account);
        assert_eq!(by_usage(Some("gemini-4-neon-xhigh")).as_deref(), Some("agy"));
        assert_eq!(by_usage(None).as_deref(), Some("claude"));
    }

    #[test]
    fn prefers_the_first_accounts_agent() {
        let a = |name: &str, harness: &str| account(name, harness, &format!("~/.{name}"), None);
        let (claude, claude2, codex) = (a("claude", "claude"), a("claude2", "claude"), a("codex", "codex"));
        assert_eq!(preferred_names(&[&codex, &claude, &claude2]), vec!["codex"]);
        assert_eq!(preferred_names(&[&claude, &codex, &claude2]), vec!["claude", "claude2"]);
    }

    /// A session whose worktree was removed once its work was done goes on (a resume, a fork, a
    /// move) in it made again from its branch, and says so, where it used to go on in its lane's
    /// folder without a word; one whose worktree can't be made again goes on there and says why.
    #[test]
    fn a_session_whose_worktree_is_gone_goes_on_in_it_made_again() {
        let home = crate::fixtures::scratch("to-fork-gone-home");
        let main = crate::fixtures::scratch("to-fork-gone-main");
        let git = |args: &[&str]| {
            let dir = main.to_string_lossy().into_owned();
            crate::procs::run("git", &[&["-C", dir.as_str()], args].concat(), None, std::time::Duration::from_secs(30)).expect("git")
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.name=Test", "-c", "user.email=test@example.com", "commit", "-q", "--allow-empty", "-m", "init"]);
        let root = main.join(".claude/worktrees/brave-otter");
        let root_s = root.to_string_lossy().into_owned();
        git(&["worktree", "add", "-q", "-b", "worktree-brave-otter", &root_s]);
        git(&["worktree", "remove", &root_s]);
        let gone = |key: &str, cwd: &Path, branch: &str| crate::model::Session { live: false, cwd: cwd.to_string_lossy().into_owned(), branch: Some(branch.into()), ..crate::fixtures::session(key) };
        let sibling = main.with_file_name("to-fork-gone-sibling");
        let board = Board { lanes: vec![crate::fixtures::lane(&main.to_string_lossy(), vec![gone("again", &root, "worktree-brave-otter"), gone("elsewhere", &sibling, "fix")])], ..Board::default() };
        let cfg = Config { accounts: vec![account("claude", "claude", &home.to_string_lossy(), Some("northwind-claude"))], ..Config::default() };

        let (_, _, _, cwd, said) = to_fork(&board, &cfg, "again").unwrap();
        assert_eq!(cwd, root);
        assert!(root.is_dir());
        assert!(said.as_deref().is_some_and(|s| s.starts_with("Its worktree, brave-otter, was gone, so Codealong made it again from worktree-brave-otter")), "{said:?}");
        let (_, _, _, cwd, said) = to_fork(&board, &cfg, "elsewhere").unwrap();
        assert_eq!(cwd, *main);
        assert_eq!(said.as_deref(), Some(format!("Its folder, {}, is gone, so it goes on in {}.", tilde(&sibling), tilde(&main)).as_str()));
    }

    #[test]
    fn resumes_only_a_session_that_isnt_running_where_its_account_can() {
        let home = crate::fixtures::scratch("resume-home");
        let running = crate::fixtures::session("live");
        let stopped = crate::model::Session { live: false, ..crate::fixtures::session("stopped") };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![running, stopped])], ..Board::default() };
        // A command line of its own, which isn't looked for (`Adapter::missing_cli`): `resume`
        // goes by the places of this machine's home, and a machine without `claude` (CI's Linux
        // runner) offers neither the terminal nor the background for a plain `claude`.
        let cfg = Config { accounts: vec![account("claude", "claude", &home.to_string_lossy(), Some("northwind-claude"))], ..Config::default() };
        let to = |place| ResumeIn { place, model: None, effort: None };
        let you = crate::send::Sender::You;
        let refused = |key: &str, how: ResumeIn| resume(&board, &cfg, key, &how, "", &you).unwrap_err().to_string();
        assert_eq!(refused("live", to(Place::Terminal)), "“Title live” is running already; send it a message instead.");
        // An agent's words don't start it again, nor does an agent with none: that's its user's to do.
        for prompt in ["Go on", ""] {
            let e = resume(&board, &cfg, "stopped", &to(Place::Terminal), prompt, &crate::send::Sender::Agent(Some("claude:claude:me".into()))).unwrap_err().to_string();
            assert_eq!(e, "“Title stopped” isn't running, and a message from another session doesn't start it again, so nothing was sent. Its user can resume it, or `codealong start` starts a new session.");
        }
        // The Claude app runs the account in ~/.claude only.
        assert_eq!(refused("stopped", to(Place::ClaudeApp)), "“Title stopped” can't go on in the Claude app from here.");
        // What's asked of the command line is checked as a start's is.
        assert!(refused("stopped", ResumeIn { model: Some("opus; rm -rf ~".into()), ..to(Place::Terminal) }).contains("isn't a model name"));
        assert!(refused("stopped", ResumeIn { effort: Some("ludicrous".into()), ..to(Place::Background) }).contains("isn't an effort level"));
    }

    #[test]
    fn switch_place_checks_place_turn_waiting_and_closability() {
        let home = crate::fixtures::scratch("switch-place-home");
        let work = crate::fixtures::scratch("switch-place-work");
        let work_s = work.to_string_lossy().to_string();
        let make = |id: &str| crate::model::Session { cwd: work_s.clone(), ..crate::fixtures::session(id) };
        let hosted_idle = crate::model::Session { hosted: true, live: true, status: crate::model::Status::Idle, ..make("hosted-idle") };
        let hosted_working = crate::model::Session { hosted: true, live: true, status: crate::model::Status::Working, ..make("hosted-working") };
        let hosted_approval = crate::model::Session { hosted: true, live: true, status: crate::model::Status::Needs, excerpt: Some("Bash: rm -rf".into()), ..make("hosted-approval") };
        let hosted_asks = crate::model::Session { hosted: true, live: true, status: crate::model::Status::Needs, asks: true, ..make("hosted-asks") };
        let asks_no_pid = crate::model::Session { live: true, pid: None, status: crate::model::Status::Needs, asks: true, ..make("asks-no-pid") };
        let term_no_pid = crate::model::Session { live: true, pid: None, status: crate::model::Status::Idle, ..make("term-no-pid") };
        let app_live = crate::model::Session { live: true, surface: crate::model::Surface::App, status: crate::model::Status::Idle, ..make("app-live") };
        let shared_a = crate::model::Session { live: true, pid: Some(999_991), status: crate::model::Status::Idle, ..make("shared-a") };
        let shared_b = crate::model::Session { live: true, pid: Some(999_991), status: crate::model::Status::Idle, ..make("shared-b") };
        let job_live = crate::model::Session { live: true, attach_command: Some("claude --attach bg".into()), status: crate::model::Status::Idle, ..make("job-live") };
        let approval_no_pid = crate::model::Session { live: true, pid: None, status: crate::model::Status::Needs, ..make("approval-no-pid") };
        let working_no_pid = crate::model::Session { live: true, pid: None, status: crate::model::Status::Working, ..make("working-no-pid") };
        let board = Board {
            lanes: vec![crate::fixtures::lane(&work_s, vec![hosted_idle.clone(), hosted_working, hosted_approval, hosted_asks, asks_no_pid, term_no_pid, app_live, shared_a.clone(), shared_b, job_live.clone(), approval_no_pid, working_no_pid])],
            ..Board::default()
        };
        let cfg = Config { accounts: vec![account("claude", "claude", &home.to_string_lossy(), Some("northwind-claude"))], ..Config::default() };
        let you = crate::send::Sender::You;
        let refused = |key: &str, place: Place| switch_place(&board, &cfg, key, place, &you, "", None).unwrap_err().to_string();

        // current_place distinguishes Codealong, Terminal, Background, and App/stopped.
        assert_eq!(current_place(&hosted_idle), Some(Place::Codealong));
        assert_eq!(current_place(&shared_a), Some(Place::Terminal));
        assert_eq!(current_place(&job_live), Some(Place::Background));
        assert_eq!(current_place(&crate::model::Session { live: false, ..make("s") }), None);

        // Already running in the requested place.
        assert!(refused("hosted-idle", Place::Codealong).contains("already running in Codealong"));
        assert!(refused("shared-a", Place::Terminal).contains("already running"));
        assert!(refused("job-live", Place::Background).contains("already running in the background"));

        // Target place not offered by this account.
        assert!(refused("hosted-idle", Place::ClaudeApp).contains("can't go on in the Claude app"));

        // Mid-turn and waiting on approval are refused; Asks you (between turns) gets past those
        // guards and reaches the closability check on a terminal with no pid.
        assert!(refused("hosted-working", Place::Terminal).contains("middle of a turn"));
        assert!(refused("hosted-approval", Place::Terminal).contains("waiting on your answer"));
        let asks_err = refused("asks-no-pid", Place::Codealong);
        assert!(asks_err.contains("no terminal Codealong can close"), "Asks you is between turns, not blocked as waiting: {asks_err}");

        // Shared terminal, unclosable terminal, and desktop app are refused before touching anything.
        assert!(refused("shared-a", Place::Codealong).contains("shows “Title shared-b” too"));
        assert!(refused("term-no-pid", Place::Codealong).contains("no terminal Codealong can close"));
        assert!(refused("app-live", Place::Codealong).contains("close it there first"));

        // Move now (`stopped`): a turn it stopped, or a request it withdrew, isn't waited for, and
        // the move goes on to what else it checks; a terminal's prompt, which nothing withdrew
        // (`Stopped::Nothing`), still is, rather than its terminal being closed with it open.
        use crate::handoff::Stopped;
        let after = |key: &str, how: Stopped| switch_place(&board, &cfg, key, Place::Codealong, &you, "", Some(&how)).unwrap_err().to_string();
        assert!(after("approval-no-pid", Stopped::Nothing).contains("waiting on your answer"));
        assert!(after("approval-no-pid", Stopped::Withdrew("to allow “Bash”".into())).contains("no terminal Codealong can close"));
        assert!(after("working-no-pid", Stopped::Turn).contains("no terminal Codealong can close"));
        assert!(refused("working-no-pid", Place::Codealong).contains("middle of a turn"));
        // What it can't get past whatever its turn does is said before it's stopped or waited for.
        assert!(check_move_later(&board, &cfg, "working-no-pid", Place::Codealong).unwrap_err().to_string().contains("no terminal Codealong can close"));
        assert!(check_move_later(&board, &cfg, "hosted-working", Place::Codealong).unwrap_err().to_string().contains("already running in Codealong"));
    }

    #[test]
    fn preserved_tuning_keeps_valid_model_and_effort_and_drops_invalid_ones() {
        let a = account("claude", "claude", "/Users/me/.claude", Some("claude"));
        let adapter = crate::harness::adapter(crate::model::Harness::Claude);
        let good = crate::model::Session { model: Some("opus[1m]".into()), effort: Some("xhigh".into()), ..crate::fixtures::session("s1") };
        assert_eq!(preserved_tuning(adapter, &a, Place::Terminal, &good), (Some("opus[1m]".into()), Some("xhigh".into())));
        assert_eq!(preserved_tuning(adapter, &a, Place::ClaudeApp, &good), (None, None), "apps take no model or effort on resume");

        let bad = crate::model::Session { model: Some("bad; rm -rf".into()), effort: Some("bogus".into()), ..crate::fixtures::session("s2") };
        assert_eq!(preserved_tuning(adapter, &a, Place::Terminal, &bad), (None, None));
    }

    /// Nothing starts on an account turned off: Auto passes it by, the start options leave it
    /// out, a session stopped at a limit doesn't move to it, and its own sessions don't go on.
    /// A boundary group, named or as Auto's, starts only on a member whose sign-in qualifies by
    /// the board (boundary.rs), and says so when none does.
    #[test]
    fn a_boundary_group_starts_only_on_members_that_qualify() {
        use config::{BoundaryCfg, GroupMemberCfg, RoutingGroupCfg};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("claude", "claude", "/Users/me/.claude", Some("claude")), account("claude2", "claude", "/Users/me/.claude2", Some("claude2"))], ..Config::default() };
        cfg.boundaries = vec![BoundaryCfg { name: "authorized".into(), accounts: vec!["claude".into(), "claude2".into()], ..BoundaryCfg::default() }];
        cfg.routing.groups = vec![RoutingGroupCfg { name: "authorized".into(), members: vec![member("claude"), member("claude2")], ..RoutingGroupCfg::default() }];
        let signed = |account: &str, ok: bool| crate::signin::SignIn { account: account.into(), commercial: ok, verified: ok, ..Default::default() };
        let board = Board { sign_ins: vec![signed("claude", false), signed("claude2", true)], ..Board::default() };
        let picked = |cfg: &Config, name: &str, board: &Board| resolve_group(cfg, Some(board), name, None, &[], None, None, false, NOW, |_| true).map(|r| r.map(|p| p.account));
        for _ in 0..3 {
            assert_eq!(picked(&cfg, "authorized", &board), Some(Ok("claude2".to_string())));
        }
        cfg.routing.auto = "authorized".into();
        assert_eq!(picked(&cfg, "auto", &board), Some(Ok("claude2".to_string())), "as Auto's group too");
        let none = Board { sign_ins: vec![signed("claude", false), signed("claude2", false)], ..Board::default() };
        assert!(picked(&cfg, "authorized", &none).is_some_and(|r| r.is_err_and(|e| e.starts_with("no member of the boundary authorized"))));
    }

    /// Auto in a project whose `default` names a group starts from that group, and anywhere else
    /// from `[routing] auto`'s; an account or a group named still starts where it says. The
    /// windows get each project's group, to say whom Auto would start there.
    #[test]
    fn auto_in_a_project_starts_from_its_group() {
        use config::{GroupMemberCfg, ProjectCfg, RoutingGroupCfg};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("claude", "claude", "/Users/me/.claude", Some("claude")), account("claude2", "claude", "/Users/me/.claude2", Some("claude2"))], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "personal".into(), members: vec![member("claude")], ..RoutingGroupCfg::default() }, RoutingGroupCfg { name: "work".into(), members: vec![member("claude2")], ..RoutingGroupCfg::default() }];
        cfg.routing.auto = "personal".into();
        cfg.projects = vec![ProjectCfg { name: "Northwind".into(), repos: vec!["github.com/northwind/*".into()], folders: Vec::new(), chrome_profile: None, default: Some("work".into()), decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None }];
        let board = Board::default();
        // No place asked for: a group's members are offered places by this machine's home, and
        // on one without `claude` (Linux CI) the terminal isn't one of them.
        let on = |account: &str, project: Option<&str>| super::pick(&cfg, Some(&board), account, project, None, None, None, false, NOW, Path::new("/Users/me")).map(|p| p.account).unwrap();
        assert_eq!(on("auto", Some("Northwind")), "claude2");
        assert_eq!(on("auto", Some("Atlas")), "claude", "a project without a group of its own");
        assert_eq!(on("auto", None), "claude");
        assert_eq!(on("personal", Some("Northwind")), "claude");
        assert_eq!(on("claude", Some("Northwind")), "claude");
        assert_eq!(pick_account_where(&cfg, Some("Northwind"), &[], &[], None, NOW, |_| true).as_deref(), Some("claude2"));
        assert_eq!(options_for(&cfg).project_defaults, std::collections::BTreeMap::from([("Northwind".to_string(), "work".to_string())]));
    }

    /// A bot's next session goes on another of its group's accounts than its last (`pick_except`),
    /// where another can start it; with none, on the one it had; an account named, on that one.
    #[test]
    fn a_bots_next_session_goes_on_another_of_its_groups_accounts() {
        use config::{GroupMemberCfg, RoutingGroupCfg};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let mut cfg = Config { accounts: vec![account("claude", "claude", "/Users/me/.claude", Some("claude")), account("claude2", "claude", "/Users/me/.claude2", Some("claude2"))], ..Config::default() };
        cfg.routing.groups = vec![RoutingGroupCfg { name: "work".into(), members: vec![member("claude"), member("claude2")], ..RoutingGroupCfg::default() }, RoutingGroupCfg { name: "solo".into(), members: vec![member("claude")], ..RoutingGroupCfg::default() }];
        cfg.routing.auto = "work".into();
        let board = Board::default();
        let on = |account: &str, except: Option<&str>| super::pick_except(&cfg, Some(&board), account, None, None, None, None, false, NOW, Path::new("/Users/me"), except).map(|p| p.account).unwrap();
        let first = on("work", None);
        let other = if first == "claude" { "claude2" } else { "claude" };
        assert_eq!(on("work", Some(&first)), other, "the group's other account");
        assert_eq!(on("auto", Some(&first)), other, "Auto's group too");
        assert_eq!(on("solo", Some("claude")), "claude", "no other to start it");
        assert_eq!(on("claude", Some("claude")), "claude", "an account named");
        // The other at its limit: the last one, with room, takes it again.
        let capped = Board { usage: vec![usage("claude", 10.0, 20.0, Some(100)), usage("claude2", 10.0, 99.0, Some(100))], ..Board::default() };
        let pick = super::pick_except(&cfg, Some(&capped), "work", None, None, None, None, false, NOW, Path::new("/Users/me"), Some("claude")).unwrap();
        assert_eq!(pick.account, "claude", "the other at its limit");
    }

    /// A bot's next session never starts on an account that's signed out while its group has
    /// another, Auto's as a named one's, whether the account signed out is its last session's or
    /// the one it would go to, and though every other is near its limit. One on a single account
    /// has nowhere else to start (bots/switch.rs `start_on`).
    #[test]
    fn a_bots_next_session_passes_over_a_signed_out_account() {
        use config::{GroupMemberCfg, RoutingGroupCfg, RoutingStrategy};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let names = ["claude", "claude2", "claude3"];
        let mut cfg = Config { accounts: names.iter().map(|n| account(n, "claude", &format!("/Users/me/.{n}"), Some("claude"))).collect(), ..Config::default() };
        let out = |a: &str| Usage { needs_sign_in: true, meters: Vec::new(), ..usage(a, 0.0, 0.0, None) };
        let on = |cfg: &Config, usage: &[Usage], account: &str, last: &str| {
            let board = Board { usage: usage.to_vec(), ..Board::default() };
            super::pick_except(cfg, Some(&board), account, None, None, None, None, false, NOW, Path::new("/Users/me"), Some(last)).map(|p| p.account).unwrap()
        };
        for strategy in [RoutingStrategy::Usage, RoutingStrategy::Pace, RoutingStrategy::AlternateHarness, RoutingStrategy::RoundRobin, RoutingStrategy::Fallback] {
            cfg.routing.groups = vec![RoutingGroupCfg { name: "work".into(), strategy, members: vec![member("claude"), member("claude2")] }];
            for auto in ["", "work"] {
                cfg.routing.auto = auto.into();
                for name in ["work", "auto"] {
                    let all = [out("claude"), usage("claude2", 10.0, 20.0, Some(100)), out("claude3")];
                    assert_eq!(on(&cfg, &all, name, "claude"), "claude2", "{strategy:?}: its last session's is signed out");
                    assert_eq!(on(&cfg, &all, name, "claude2"), "claude2", "{strategy:?}: the others are");
                    let near = [out("claude"), usage("claude2", 10.0, 99.0, Some(100)), out("claude3")];
                    assert_eq!(on(&cfg, &near, name, "claude"), "claude2", "{strategy:?}: though it's near its limit");
                }
            }
        }
        assert_eq!(on(&cfg, &[out("claude")], "claude", "claude"), "claude");
    }

    /// A bot's next session keeps to its last one's side of a boundary group while an account there
    /// has room (`rotated`): another member inside, else the last one again, and out of it only when
    /// no account inside has room, where its start asks you first (bots/cross.rs). One that ran
    /// outside every boundary stays outside too.
    #[test]
    fn a_bots_next_session_keeps_to_its_side_of_a_boundary() {
        use config::{BoundaryCfg, GroupMemberCfg, RoutingGroupCfg};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let names = ["kestrel", "atlas", "kestrel-team", "atlas-team"];
        let mut cfg = Config { accounts: names.iter().map(|n| account(n, "claude", &format!("/Users/me/.{n}"), Some("claude"))).collect(), ..Config::default() };
        cfg.boundaries = vec![BoundaryCfg { name: "northwind".into(), accounts: vec!["kestrel-team".into(), "atlas-team".into()], ..BoundaryCfg::default() }];
        cfg.routing.groups = vec![
            RoutingGroupCfg { name: "northwind".into(), members: vec![member("kestrel-team"), member("atlas-team")], ..RoutingGroupCfg::default() },
            RoutingGroupCfg { name: "mixed".into(), members: names.iter().map(|n| member(n)).collect(), ..RoutingGroupCfg::default() },
        ];
        let signed = |account: &str, ok: bool| crate::signin::SignIn { account: account.into(), commercial: ok, verified: ok, ..Default::default() };
        let qualify = vec![signed("kestrel-team", true), signed("atlas-team", true), signed("kestrel", false), signed("atlas", false)];
        let roomy = |a: &str| usage(a, 10.0, 20.0, Some(100));
        let full = |a: &str| usage(a, 10.0, 99.0, Some(100));
        let on = |board: &Board, last: &str| super::pick_except(&cfg, Some(board), "mixed", None, None, None, None, false, NOW, Path::new("/Users/me"), Some(last)).map(|p| p.account).unwrap();
        let board = |usage: Vec<Usage>| Board { usage, sign_ins: qualify.clone(), ..Board::default() };
        // Every account has room, the outside ones most: still the other one inside.
        let all = board(vec![usage("kestrel", 1.0, 1.0, Some(100)), usage("atlas", 1.0, 1.0, Some(100)), roomy("kestrel-team"), roomy("atlas-team")]);
        assert_eq!(on(&all, "kestrel-team"), "atlas-team");
        assert_eq!(on(&all, "kestrel"), "atlas", "outside, it stays outside");
        // The other inside at its limit: the last one again, rather than out.
        let other_full = board(vec![roomy("kestrel"), roomy("atlas"), roomy("kestrel-team"), full("atlas-team")]);
        assert_eq!(on(&other_full, "kestrel-team"), "kestrel-team");
        // The other inside doesn't qualify: it's outside until it does.
        let unqualified = Board { sign_ins: vec![signed("kestrel-team", true), signed("atlas-team", false)], ..all.clone() };
        assert_eq!(on(&unqualified, "kestrel-team"), "kestrel-team");
        // No room inside at all: out, which the bot's start asks you about.
        let inside_full = board(vec![roomy("kestrel"), roomy("atlas"), full("kestrel-team"), full("atlas-team")]);
        assert!(["kestrel", "atlas"].contains(&on(&inside_full, "kestrel-team").as_str()));
    }

    /// A routing group inside a boundary lands only on its own members whose sign-in qualifies,
    /// never on the boundary's other accounts; and a bot's next session on it keeps to it, even
    /// when another account in the boundary has more room.
    #[test]
    fn a_start_on_a_boundary_inside_another_lands_only_on_its_own_members() {
        use config::{BoundaryCfg, GroupMemberCfg, RoutingGroupCfg};
        let member = |a: &str| GroupMemberCfg { account: a.into(), model: String::new(), effort: String::new() };
        let names = ["atlas-team", "kestrel-team", "orbit-team"];
        let boundary = BoundaryCfg { name: "northwind".into(), accounts: names.iter().map(|n| (*n).into()).collect(), ..BoundaryCfg::default() };
        let outer = RoutingGroupCfg { name: "northwind".into(), members: names.iter().map(|n| member(n)).collect(), ..RoutingGroupCfg::default() };
        let inner = RoutingGroupCfg { name: "northwind-claude".into(), members: vec![member("atlas-team"), member("kestrel-team")], ..RoutingGroupCfg::default() };
        let signed = |account: &str, ok: bool| crate::signin::SignIn { account: account.into(), commercial: ok, verified: ok, ..Default::default() };
        let board = |qualify: [bool; 3], usage: Vec<Usage>| Board { usage, sign_ins: names.iter().zip(qualify).map(|(n, ok)| signed(n, ok)).collect(), ..Board::default() };
        // orbit-team, in the outer group only, has the most room throughout.
        let usages = |kestrel: f64| vec![usage("atlas-team", 10.0, 60.0, Some(100)), usage("kestrel-team", 10.0, kestrel, Some(100)), usage("orbit-team", 1.0, 1.0, Some(100))];
        for groups in [vec![outer.clone(), inner.clone()], vec![inner.clone(), outer.clone()]] {
            let cfg = Config { accounts: names.iter().map(|n| account(n, "claude", &format!("/Users/me/.{n}"), Some("claude"))).collect(), boundaries: vec![boundary.clone()], routing: config::RoutingCfg { groups, ..Default::default() }, ..Config::default() };
            let picked = |board: &Board| resolve_group(&cfg, Some(board), "northwind-claude", None, &[], None, None, false, NOW, |_| true).map(|r| r.map(|p| p.account));
            for _ in 0..3 {
                assert!(picked(&board([true; 3], usages(20.0))).is_some_and(|r| r.is_ok_and(|a| a != "orbit-team")));
            }
            assert_eq!(picked(&board([false, true, true], usages(99.0))), Some(Ok("kestrel-team".to_string())), "the one member that qualifies, though at its cap");
            assert!(picked(&board([false, false, true], usages(20.0))).is_some_and(|r| r.is_err_and(|e| e.starts_with("no member of the boundary northwind"))));
            let next = |board: &Board, last: &str| super::pick_except(&cfg, Some(board), "northwind-claude", None, None, None, None, false, NOW, Path::new("/Users/me"), Some(last)).map(|p| p.account).unwrap();
            assert_eq!(next(&board([true; 3], usages(20.0)), "atlas-team"), "kestrel-team", "a bot's next session");
            assert_eq!(next(&board([true; 3], usages(99.0)), "atlas-team"), "atlas-team", "the other at its cap: the last one again");
        }

        // Hand-edited config where routing group `authorized` adds an outside account with more room:
        // `resolve_group` fails closed and never lands outside the same-named boundary.
        let drifted = config::load_text(
            r#"
[[accounts]]
name = "personal"
harness = "claude"
home = "/Users/me/.personal"
command = "claude"

[[accounts]]
name = "work"
harness = "claude"
home = "/Users/me/.work"
command = "claude"

[[boundaries]]
name = "authorized"
accounts = ["work"]

[[routing.groups]]
name = "authorized"
members = [{ account = "personal" }, { account = "work" }]
"#,
        )
        .unwrap();
        let b_ok = Board {
            usage: vec![usage("personal", 1.0, 1.0, Some(100)), usage("work", 10.0, 80.0, Some(100))],
            sign_ins: vec![signed("work", true), signed("personal", true)],
            ..Board::default()
        };
        assert_eq!(resolve_group(&drifted, Some(&b_ok), "authorized", None, &[], None, None, false, NOW, |_| true).unwrap().unwrap().account, "work");
        let b_unverified = Board {
            usage: vec![usage("personal", 1.0, 1.0, Some(100)), usage("work", 10.0, 20.0, Some(100))],
            sign_ins: vec![signed("work", false), signed("personal", true)],
            ..Board::default()
        };
        assert!(resolve_group(&drifted, Some(&b_unverified), "authorized", None, &[], None, None, false, NOW, |_| true).unwrap().is_err());

        // Hand-edited overlap: account listed in a non-commercial boundary first and a commercial
        // boundary second must still verify commercially when starting on the commercial boundary.
        let overlapped = config::load_text(
            r#"
[[accounts]]
name = "work"
harness = "claude"
home = "/Users/me/.work"
command = "claude"

[[boundaries]]
name = "loose"
require_commercial = false
accounts = ["work"]

[[boundaries]]
name = "strict"
require_commercial = true
accounts = ["work"]
"#,
        )
        .unwrap();
        let unverified = Board { sign_ins: vec![signed("work", false)], ..Board::default() };
        assert!(resolve_group(&overlapped, Some(&unverified), "strict", None, &[], None, None, false, NOW, |_| true).unwrap().is_err());
        let verified = Board { sign_ins: vec![signed("work", true)], ..Board::default() };
        assert_eq!(resolve_group(&overlapped, Some(&verified), "strict", None, &[], None, None, false, NOW, |_| true).unwrap().unwrap().account, "work");
    }

    #[test]
    fn starts_nothing_on_an_account_turned_off() {
        let dir = |name: &str| crate::fixtures::scratch(name).to_string_lossy().into_owned();
        let off = AccountCfg { disabled: true, ..account("claude", "claude", &dir("off-claude"), None) };
        let cfg = Config { accounts: vec![off, account("claude2", "claude", &dir("off-claude2"), None)], ..Config::default() };
        assert_eq!(pick_account(&cfg, &[], &[], None, NOW).as_deref(), Some("claude2"));
        assert_eq!(options_for(&cfg).accounts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["claude2"]);

        let mut accounts = claude_accounts();
        accounts[2].disabled = true;
        let mut s = [limited("claude:claude:a", NOW - MIN, Some(NOW + HOUR))];
        let usages = [usage("claude", 100.0, 60.0, Some(30)), usage("claude2", 20.0, 40.0, Some(100)), usage("claude3", 10.0, 50.0, Some(20))];
        limit_moves(&mut s, &accounts, None, &usages, |_| true, |_, _, _| true, NOW);
        assert_eq!(s[0].limit.as_ref().and_then(|l| l.move_to.as_deref()), Some("claude2"));
        // A session in a boundary group moves only where its conversation may go (boundary.rs).
        limit_moves(&mut s, &accounts, None, &usages, |_| true, |_, to, _| to != "claude2" && to != "codex", NOW);
        assert_eq!(s[0].limit.as_ref().and_then(|l| l.move_to.as_deref()), None);

        let stopped = crate::model::Session { live: false, ..crate::fixtures::session("stopped") };
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![stopped])], ..Board::default() };
        let how = ResumeIn { place: Place::Terminal, model: None, effort: None };
        let e = resume(&board, &cfg, "stopped", &how, "", &crate::send::Sender::You).unwrap_err().to_string();
        assert_eq!(e, "claude is turned off in Settings › Accounts.");
    }

    /// A bot's session goes on only where its bot may (bots/switch.rs `in_group`): `may_take` is
    /// told whose session it is.
    #[test]
    fn a_bots_session_stopped_at_a_limit_is_offered_only_what_its_bot_may_take() {
        let limited = |id: &str, bot: bool| Session {
            limit: Some(crate::model::SessionLimit { meter: Some("session".into()), resets_at: Some(NOW + 3_600_000), at: NOW - 60_000, ..Default::default() }),
            bot: bot.then(|| crate::model::SessionBot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), n: 1, current: true, ..Default::default() }),
            ..Session::new(Harness::Claude, "claude", id)
        };
        let mut s = vec![limited("plain", false), limited("bots", true)];
        limit_moves(&mut s, &claude_accounts(), None, &[], |_| true, |_, to, bot| bot.is_none() || to == "claude3", NOW);
        assert_eq!(s.iter().map(|s| s.limit.as_ref().and_then(|l| l.move_to.clone())).collect::<Vec<_>>(), vec![Some("claude2".to_string()), Some("claude3".to_string())]);
    }

    /// Whether an account can be started on, and whether a session may go on there, are each
    /// asked once for the board, not once a stopped session: each answer reads the account's
    /// files, and the board's stopped sessions include archived ones.
    #[test]
    fn a_limit_that_stopped_many_sessions_asks_of_each_account_once() {
        let (targets, takes) = (std::cell::Cell::new(0), std::cell::Cell::new(0));
        let bot = crate::model::SessionBot { id: "b-1".into(), slug: "ops".into(), name: "Ops".into(), n: 1, current: true, ..Default::default() };
        let mut s: Vec<Session> = (0..6).map(|i| limited(&format!("claude:claude:s{i}"), NOW - MIN, Some(NOW + HOUR))).collect();
        s.push(Session { bot: Some(bot), ..limited("claude:claude:bot", NOW - MIN, Some(NOW + HOUR)) });
        // claude2 and claude3 are full, so each session asks of its own harness's and then of codex.
        let usages = [usage("claude2", 92.0, 40.0, Some(100)), usage("claude3", 95.0, 50.0, Some(20))];
        limit_moves(&mut s, &claude_accounts(), None, &usages, |_| { targets.set(targets.get() + 1); true }, |_, _, _| { takes.set(takes.get() + 1); true }, NOW);
        assert!(s.iter().all(|s| s.limit.as_ref().and_then(|l| l.move_to.as_deref()) == Some("codex")));
        // claude2, claude3 and codex once each; from claude to each once without a bot and once with it.
        assert_eq!((targets.get(), takes.get()), (3, 6));
    }

    #[test]
    fn a_folder_another_device_asks_for_is_in_the_deepest_worktree_that_holds_it() {
        use codealong_peer::api::params::StartPick;
        let home = std::env::temp_dir().join(format!("codealong-picked-{}-{}", std::process::id(), crate::util::now_ms()));
        std::fs::create_dir_all(home.join("northwind/src")).unwrap();
        let worktree = home.join("northwind").to_string_lossy().into_owned();
        let board = Board { lanes: vec![Lane::new(&worktree, "Northwind", "northwind")], ..Board::default() };
        let cfg = Config { accounts: vec![account("claude", "claude", "/Users/sam/.claude", Some("claude"))], ..Config::default() };
        let lane_of = |folder: &str| picked(&board, &cfg, &StartPick { folder: folder.into(), account: "claude".into(), ..StartPick::default() }, NOW, &home).map(|s| s.lane_id).map_err(|e| e.to_string());
        assert_eq!(lane_of("~/northwind/src"), Ok(worktree.clone()));
        assert_eq!(lane_of("~/northwind/typo"), Err("~/northwind/typo isn't there.".into()));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// What `codealong start --device` asks of a device is picked there as `codealong start` run
    /// there would pick it, by its own folders, home and accounts.
    #[test]
    fn a_start_another_devices_command_asks_for_is_picked_as_one_here() {
        use codealong_peer::api::params::StartPick;
        let home = Path::new("/Users/sam");
        let lane = |path: &str, slug: &str, origin: Origin| Lane { repo_slug: Some(slug.into()), origin, ..Lane::new(path, "Northwind", "northwind") };
        let board = Board { lanes: vec![lane("/Users/sam/northwind", "acme/northwind", Origin::Main), lane("/Users/sam/northwind-login", "acme/northwind", Origin::Script), lane("/Users/sam/atlas-fix", "acme/atlas", Origin::Script)], ..Board::default() };
        let claude = AccountCfg { start: Some("background".into()), ..account("claude", "claude", "/Users/sam/.claude", Some("claude")) };
        let mut cfg = Config { accounts: vec![claude, account("codex", "codex", "/Users/sam/.codex", None)], ..Config::default() };
        let asked = |folder: &str, repo: &str| StartPick { folder: folder.into(), repo: repo.into(), account: "claude".into(), ..StartPick::default() };
        let lane_of = |cfg: &Config, p: &StartPick| picked(&board, cfg, p, NOW, home).map(|s| s.lane_id).map_err(|e| e.to_string());
        // A worktree's own folder is that one; a folder in one that isn't there is no folder of it
        // (a_folder_another_device_asks_for_is_in_the_deepest_worktree_that_holds_it has one that is).
        assert_eq!(lane_of(&cfg, &asked("~/northwind-login/src", "")), Err("~/northwind-login/src isn't there.".into()));
        assert_eq!(lane_of(&cfg, &asked("/Users/sam/northwind", "")).as_deref(), Ok("/Users/sam/northwind"));
        assert_eq!(lane_of(&cfg, &asked("~/elsewhere", "")), Err("~/elsewhere isn't in a worktree Codealong knows.".into()));
        // No folder: the repo's main checkout there, or why there's none to take.
        assert_eq!(lane_of(&cfg, &asked("", "acme/northwind")).as_deref(), Ok("/Users/sam/northwind"));
        // GitHub takes either case, and a remote may be written in another there.
        assert_eq!(lane_of(&cfg, &asked("", "Acme/Northwind")).as_deref(), Ok("/Users/sam/northwind"));
        assert_eq!(lane_of(&cfg, &asked("", "acme/kestrel")), Err("acme/kestrel has no checkout Codealong knows.".into()));
        assert_eq!(lane_of(&cfg, &asked("", "acme/atlas")), Err("acme/atlas has no main checkout Codealong knows. Name one of its worktrees: /Users/sam/atlas-fix.".into()));
        // A chat goes in a folder of its own, as one started there does.
        let chat = StartPick { chat: true, ..asked("", "") };
        assert_eq!(lane_of(&cfg, &chat), Ok(config::chats_dir().to_string_lossy().into_owned()));

        // The account's own first place, the one its `start` names, unless another is asked for;
        // the model and effort asked for go as they are.
        let spec = picked(&board, &cfg, &asked("~/northwind", ""), NOW, home).unwrap();
        assert_eq!((spec.account.as_str(), spec.place, spec.prompt.as_str(), spec.from, spec.helper), ("claude", Place::Background, "", None, false));
        let terminal = StartPick { place: Some(Place::Terminal), model: Some("opus".into()), effort: Some("high".into()), ..asked("~/northwind", "") };
        let spec = picked(&board, &cfg, &terminal, NOW, home).unwrap();
        assert_eq!((spec.place, spec.model.as_deref(), spec.effort.as_deref()), (Place::Terminal, Some("opus"), Some("high")));
        // Auto and the routing groups pick among its accounts.
        let auto = StartPick { account: "auto".into(), ..asked("~/northwind", "") };
        assert_eq!(picked(&board, &cfg, &auto, NOW, home).unwrap().account, "claude");
        cfg.routing.groups.push(config::RoutingGroupCfg { name: "second".into(), strategy: config::RoutingStrategy::Fallback, members: vec![config::GroupMemberCfg { account: "codex".into(), model: String::new(), effort: String::new() }], ..config::RoutingGroupCfg::default() });
        let group = picked(&board, &cfg, &StartPick { account: "second".into(), ..asked("~/northwind", "") }, NOW, home).unwrap();
        assert_eq!((group.account.as_str(), group.place), ("codex", Place::Codealong));
        let nobody = StartPick { account: "claude9".into(), ..asked("~/northwind", "") };
        assert_eq!(picked(&board, &cfg, &nobody, NOW, home).unwrap_err().to_string(), "There's no account named claude9.");
        let nobody_there = StartPick { place: Some(Place::Background), ..nobody };
        assert_eq!(picked(&board, &cfg, &nobody_there, NOW, home).unwrap_err().to_string(), "There's no account named claude9.");
        // A helper here starts out of sight, without a place asked for.
        assert_eq!(super::pick(&cfg, None, "claude", None, None, None, None, true, NOW, home).unwrap().place, Place::Background);
    }

    #[test]
    fn a_session_cut_off_is_told_to_carry_on_unless_youve_more_to_say() {
        let stopped = crate::model::Session { live: false, ..crate::fixtures::session("stopped") };
        let cut = crate::model::Session { cut_off: Some(1), ..stopped.clone() };
        assert_eq!(resume_prompt("", &cut), (CARRY_ON, true));
        assert_eq!(resume_prompt("  ", &cut), (CARRY_ON, true));
        assert_eq!(resume_prompt("Try the other fix", &cut), ("Try the other fix", false));
        assert_eq!(resume_prompt("", &stopped), ("", false));
    }

    #[test]
    fn a_model_goes_only_where_the_command_line_or_codealong_takes_it() {
        let claude = crate::harness::adapter(Harness::Claude);
        assert_eq!(tuning(claude, Place::Terminal, false, Some(" opus "), Some("high")).unwrap(), (Some("opus"), Some("high")));
        assert_eq!(tuning(claude, Place::Codealong, true, Some("sonnet"), None).unwrap(), (Some("sonnet"), None));
        assert_eq!(tuning(claude, Place::ClaudeApp, false, Some("opus"), Some("high")).unwrap(), (None, None));
        // Codealong makes the thread a start in the Codex app runs, so it takes one there too; a
        // resume goes as the app's box sends it, which takes none.
        let codex = crate::harness::adapter(Harness::Codex);
        assert_eq!(tuning(codex, Place::Terminal, true, Some("gpt-6-sol"), Some("ultra")).unwrap(), (Some("gpt-6-sol"), Some("ultra")));
        assert_eq!(tuning(codex, Place::CodexApp, false, Some("gpt-6-sol"), Some("low")).unwrap(), (Some("gpt-6-sol"), Some("low")));
        assert_eq!(tuning(codex, Place::CodexApp, true, Some("gpt-6-sol"), Some("low")).unwrap(), (None, None));
        assert!(tuning(codex, Place::Terminal, false, None, Some("extreme")).unwrap_err().to_string().contains("Codex takes low, medium, high, xhigh, max, ultra"));
        assert_eq!(tuning(crate::harness::adapter(Harness::Opencode), Place::Terminal, false, Some("gpt-5"), Some("high")).unwrap(), (None, None));
    }

    fn places(o: &StartOptions, name: &str) -> Vec<Place> {
        o.accounts.iter().find(|a| a.name == name).unwrap().places.iter().map(|p| p.place).collect()
    }

    #[test]
    fn a_missing_command_line_takes_away_only_the_places_that_run_it() {
        let home = Path::new("/Users/me");
        let offered = |a: &AccountCfg| adapter_of(a).places(a, home).unwrap();
        // Claude Code's app and Codealong's own sessions (claude-agent-acp) run without `claude`.
        let claude = account("claude", "claude", "/Users/me/.claude", Some("claude"));
        assert_eq!(without_cli(&claude, offered(&claude), "claude").unwrap(), vec![Place::Codealong, Place::ClaudeApp]);
        // OpenCode's own sessions are `opencode acp`, unless config.toml names an adapter of its own.
        let opencode = account("opencode", "opencode", "/Users/me/.local/share/opencode", Some("opencode"));
        let unavailable = without_cli(&opencode, offered(&opencode), "opencode").unwrap_err();
        assert_eq!(unavailable, "opencode, OpenCode's command line, isn't on this machine, so opencode can't start sessions from Codealong until it's installed (Settings › Accounts).");
        let own = AccountCfg { acp: Some("/opt/oc-acp/bin/oc-acp".into()), ..opencode };
        assert_eq!(without_cli(&own, offered(&own), "opencode").unwrap(), vec![Place::Codealong]);
        // Antigravity's own sessions are `agy acp`, unless config.toml names an adapter of its own.
        let ag = account("antigravity", "antigravity", "/Users/me/.gemini/antigravity", None);
        assert!(without_cli(&ag, offered(&ag), "agy").unwrap_err().starts_with("agy, Antigravity's command line"));
        let own_ag = AccountCfg { acp: Some("/opt/ag-acp/bin/ag-acp".into()), ..ag };
        assert_eq!(without_cli(&own_ag, offered(&own_ag), "agy").unwrap(), vec![Place::Codealong]);
        // Cursor's app starts nothing from here.
        let cursor = account("cursor", "cursor", "/Users/me/.cursor", Some("cursor-agent"));
        assert!(without_cli(&cursor, offered(&cursor), "cursor-agent").unwrap_err().starts_with("cursor-agent, Cursor's command line"));
    }

    #[test]
    fn offers_each_app_only_its_own_account() {
        let accounts = vec![
            account("claude", "claude", "/Users/me/.claude", Some("claude")),
            account("claude2", "claude", "/Users/me/.claude2", Some("claude2")),
            account("codex", "codex", "/Users/me/.codex", None),
            account("codex2", "codex", "/Users/me/.codex2", None),
            account("opencode", "opencode", "/Users/me/.local/share/opencode", Some("opencode")),
            account("antigravity", "antigravity", "/Users/me/.gemini/antigravity", None),
        ];
        let o = options(&accounts, "Ghostty", vec!["/r/spur".into()], Path::new("/Users/me"), |a| (a.name == "claude2").then(|| "claude-fable-5-1".to_string()));
        assert_eq!(places(&o, "claude"), vec![Place::Codealong, Place::Terminal, Place::Background, Place::ClaudeApp]);
        assert_eq!(places(&o, "claude2"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(places(&o, "codex"), vec![Place::Codealong, Place::CodexApp, Place::Terminal, Place::Background]);
        assert_eq!(places(&o, "codex2"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(places(&o, "opencode"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert!(places(&o, "antigravity").is_empty());
        // Only Claude Code has a background service of its own; the others' Background is their
        // terminal, behind your windows.
        let behind = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().places.iter().find(|p| p.place == Place::Background).map(|p| p.behind);
        assert_eq!(behind("claude2"), Some(false));
        assert_eq!(behind("codex2"), Some(true));
        assert_eq!(behind("opencode"), Some(true));
        assert!(o.accounts[5].unavailable.as_deref().unwrap_or("").starts_with("agy, Antigravity's command line, isn't on this machine"));
        assert_eq!(o.accounts[4].default_model, None);
        assert_eq!(o.accounts[0].places[0].label, "Codealong");
        assert_eq!(o.accounts[0].places.iter().find(|p| p.place == Place::Terminal).unwrap().label, "Ghostty");
        assert_eq!(o.codex_projects, vec!["/r/spur".to_string()]);
        // A session that isn't running goes on in the places its account starts sessions in
        // where its harness takes one up again: OpenCode's run in its service, never stopped.
        let resumes = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().resumes.clone();
        assert_eq!(resumes("claude"), places(&o, "claude"));
        assert_eq!(resumes("claude2"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(resumes("codex"), places(&o, "codex"));
        assert!(resumes("opencode").is_empty() && resumes("antigravity").is_empty());
        assert_eq!(resume_places(&accounts[1], Path::new("/Users/me")), resumes("claude2"));
        assert_eq!(default_resume_place(&accounts[0], Path::new("/Users/me")), Place::Codealong);
        assert_eq!(default_resume_place(&accounts[2], Path::new("/Users/me")), Place::Codealong);
        // Claude Code's running sessions switch models by a command typed into them; Codex's take none.
        let switches = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().switches_model;
        assert!(switches("claude") && switches("claude2") && !switches("codex") && !switches("opencode"));
        let switches_effort = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().switches_effort;
        assert!(switches_effort("claude") && !switches_effort("codex") && !switches_effort("opencode"));
        // Claude Code runs those commands mid-turn too, for the turn's next step.
        let mid_turn = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().switches_mid_turn;
        assert!(mid_turn("claude") && mid_turn("claude2") && !mid_turn("codex") && !mid_turn("opencode"));
        // The Codex app sets the model and effort a thread's next turn runs on.
        let in_app = |name: &str| o.accounts.iter().find(|a| a.name == name).unwrap().switches_in_app;
        assert!(in_app("codex") && !in_app("claude") && !in_app("opencode"));
        assert_eq!(o.accounts[1].default_model.as_deref(), Some("claude-fable-5-1"));
        assert_eq!(o.accounts[0].default_model, None);
        assert!(o.claude_models.iter().any(|m| m.id == "opus[1m]"));
        assert!(o.accounts.iter().all(|a| a.codealong_worktree));
        assert!(o.accounts.iter().find(|a| a.name == "claude").unwrap().worktree);
        assert!(!o.accounts.iter().find(|a| a.name == "codex").unwrap().worktree);
    }

    #[test]
    fn codealong_makes_worktrees_for_non_native_harnesses_and_hosted_places() {
        let claude = account("claude", "claude", "/Users/me/.claude", None);
        let cursor = account("cursor", "cursor", "/Users/me/.cursor", None);
        let ag = account("antigravity", "antigravity", "/Users/me/.gemini/antigravity", None);
        let codex = account("codex", "codex", "/Users/me/.codex", None);
        let oc = account("opencode", "opencode", "/Users/me/.local/share/opencode", None);

        // Claude Code and Cursor use their own CLI flags on Terminal/Background; Codealong makes
        // the worktree for Antigravity, Codex, OpenCode, and any hosted Place::Codealong start.
        assert!(!codealong_makes_worktree(adapter_of(&claude), Place::Terminal));
        assert!(!codealong_makes_worktree(adapter_of(&claude), Place::Background));
        assert!(codealong_makes_worktree(adapter_of(&claude), Place::Codealong));
        assert!(!codealong_makes_worktree(adapter_of(&cursor), Place::Terminal));
        assert!(codealong_makes_worktree(adapter_of(&ag), Place::Terminal));
        assert!(codealong_makes_worktree(adapter_of(&ag), Place::Background));
        assert!(codealong_makes_worktree(adapter_of(&ag), Place::Codealong));
        assert!(codealong_makes_worktree(adapter_of(&codex), Place::Terminal));
        assert!(codealong_makes_worktree(adapter_of(&oc), Place::Terminal));
        // Desktop apps manage their own worktrees.
        assert!(!codealong_makes_worktree(adapter_of(&claude), Place::ClaudeApp));
        assert!(!codealong_makes_worktree(adapter_of(&codex), Place::CodexApp));

        // offers_worktree allows Terminal, Background, and Codealong for any account in a repo,
        // and never in a chat folder or desktop app.
        let mut cfg = Config::default();
        cfg.accounts = vec![ag.clone(), codex.clone()];
        let mut chats = crate::fixtures::lane("/Users/me/chats", vec![]);
        chats.starts_chats = true;
        let board = Board { lanes: vec![crate::fixtures::lane("/Users/me/app", vec![]), chats], ..Board::default() };
        let spec = |lane_id: &str, acc: &str, place: Place| StartSpec { lane_id: lane_id.into(), account: acc.into(), place, prompt: String::new(), model: None, effort: None, worktree: true, todos: vec![], from: None, helper: false, report: false, incognito: false };
        assert!(offers_worktree(&board, &cfg, &spec("/Users/me/app", "antigravity", Place::Terminal)));
        assert!(offers_worktree(&board, &cfg, &spec("/Users/me/app", "antigravity", Place::Background)));
        assert!(offers_worktree(&board, &cfg, &spec("/Users/me/app", "antigravity", Place::Codealong)));
        assert!(!offers_worktree(&board, &cfg, &spec("/Users/me/app", "codex", Place::CodexApp)));
        assert!(!offers_worktree(&board, &cfg, &spec("/Users/me/chats", "antigravity", Place::Terminal)));
    }

    /// In Codealong needs the account's ACP adapter: without the packages it isn't offered to the
    /// accounts that run on them, so a phone's start goes to Background instead of failing, while
    /// OpenCode's own and an account's `acp` still are.
    #[test]
    fn codealong_is_offered_only_with_an_adapter_to_run() {
        crate::acp::TEST_INSTALLED.with(|i| i.set(false));
        let home = Path::new("/Users/me");
        let custom = AccountCfg { acp: Some("my-adapter --stdio".into()), ..account("claude3", "claude", "/Users/me/.claude3", None) };
        let accounts = [account("claude2", "claude", "/Users/me/.claude2", Some("claude2")), account("codex2", "codex", "/Users/me/.codex2", None), account("opencode", "opencode", "/Users/me/.local/share/opencode", Some("opencode")), custom];
        let got: Vec<_> = accounts.iter().map(|a| places_of(a, home).unwrap()).collect();
        crate::acp::TEST_INSTALLED.with(|i| i.set(true));
        assert_eq!(got[0], vec![Place::Terminal, Place::Background]);
        assert_eq!(got[1], vec![Place::Terminal, Place::Background]);
        assert_eq!(got[2], vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(got[3], vec![Place::Codealong, Place::Terminal, Place::Background]);
        // Without the adapter packages, default_resume_place falls back to Terminal.
        crate::acp::TEST_INSTALLED.with(|i| i.set(false));
        assert_eq!(default_resume_place(&accounts[0], home), Place::Terminal);
        assert_eq!(default_resume_place(&accounts[1], home), Place::Terminal);
        crate::acp::TEST_INSTALLED.with(|i| i.set(true));
        // A `start` there is still a setting config.toml may hold.
        assert!(check_start(&accounts[0], "codealong", home).is_ok());
    }

    #[test]
    fn an_accounts_start_setting_goes_first() {
        let home = Path::new("/Users/me");
        let with = |name: &str, h: &str, dir: &str, start: &str| AccountCfg { start: Some(start.into()), ..account(name, h, dir, None) };
        let accounts = vec![with("claude", "claude", "/Users/me/.claude", "claude-app"), with("claude2", "claude", "/Users/me/.claude2", "background"), account("claude3", "claude", "/Users/me/.claude3", None)];
        // The command and a resume go by the order; the quick panel lists the places as they
        // come and goes by `chosen`, so they hold still as a start there changes `start`.
        assert_eq!(ordered_places(&accounts[0], home).unwrap(), vec![Place::ClaudeApp, Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(ordered_places(&accounts[1], home).unwrap(), vec![Place::Background, Place::Codealong, Place::Terminal]);
        assert_eq!(ordered_places(&accounts[2], home).unwrap(), vec![Place::Codealong, Place::Terminal, Place::Background]);
        let o = options(&accounts, "Ghostty", vec![], home, |_| None);
        assert_eq!(places(&o, "claude"), vec![Place::Codealong, Place::Terminal, Place::Background, Place::ClaudeApp]);
        assert_eq!(o.accounts[0].chosen, Some(Place::ClaudeApp));
        assert_eq!(places(&o, "claude2"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(o.accounts[1].chosen, Some(Place::Background));
        assert_eq!(places(&o, "claude3"), vec![Place::Codealong, Place::Terminal, Place::Background]);
        assert_eq!(o.accounts[2].chosen, None);

        // A start from the quick panel keeps its place for the accounts named that can start
        // there and don't already.
        let names = |ns: &[&str]| ns.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(place_changes(&accounts, &names(&["claude", "claude2", "claude3"]), Place::Background, home), names(&["claude", "claude3"]));
        assert_eq!(place_changes(&accounts, &names(&["claude2"]), Place::ClaudeApp, home), Vec::<String>::new());
        assert_eq!(place_changes(&accounts, &names(&["claude3"]), Place::Terminal, home), names(&["claude3"]));

        assert!(check_start(&accounts[0], "claude-app", home).is_ok());
        let err = check_start(&accounts[1], "claude-app", home).unwrap_err();
        assert!(err.contains("\"codealong\", \"terminal\", \"background\""), "{err}");
        assert!(check_start(&account("codex", "codex", "/Users/me/.codex", None), "terminal", home).is_ok());
        assert!(check_start(&account("codex2", "codex", "/Users/me/.codex2", None), "background", home).is_ok());
        assert!(check_start(&account("codex2", "codex", "/Users/me/.codex2", None), "codex-app", home).is_err());
        // Its command line isn't in this home: config.toml isn't wrong for that, so Settings saves.
        let ag = account("ag", "antigravity", "/Users/me/.gemini/antigravity", None);
        assert!(places_of(&ag, home).is_err());
        assert!(check_start(&ag, "terminal", home).is_ok());
        assert!(check_start(&ag, "codealong", home).is_ok());
        let cursor = account("cursor", "cursor", "/Users/me/.cursor", None);
        assert!(check_start(&cursor, "codealong", home).unwrap_err().contains("\"terminal\", \"background\""));
        assert!(check_start(&accounts[1], "somewhere", home).is_err());
    }

    #[test]
    fn background_is_the_terminal_behind_your_windows_without_a_service_of_its_own() {
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let cx = account("codex2", "codex", "~/.codex2", Some("codex2"));
        let Plan::Terminal { cwd, input, env, behind } = plan(&cx, Place::Background, Path::new("/r/x"), "Fix it", id, None, None, false) else { panic!() };
        assert!(behind);
        assert_eq!(plan(&cx, Place::Terminal, Path::new("/r/x"), "Fix it", id, None, None, false), Plan::Terminal { cwd, input, env, behind: false });
        let claude = account("claude2", "claude", "~/.claude2", Some("claude2"));
        assert!(matches!(plan(&claude, Place::Background, Path::new("/r/x"), "Fix it", id, None, None, false), Plan::Background { .. }));
    }

    /// A start takes the environment its settings give it (session_env.rs): in the shell a
    /// terminal start types into, before what the harness sets itself, and on Claude Code's
    /// background command line as `--settings`, where its job would never see the shell's.
    #[test]
    fn a_start_takes_its_settings_env_in_its_shell_or_on_its_background_command_line() {
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let dirs = (Path::new("/i"), Path::new("/f"));
        let env = vec![("GOMAXPROCS".to_string(), "2".to_string())];
        let cx = account("codex2", "codex", "~/.codex2", Some("codex2"));
        let Plan::Terminal { env: shell, .. } = plan_in(&cx, Place::Terminal, Path::new("/r/x"), "Fix it", id, None, None, false, dirs, &env) else { panic!() };
        let Plan::Terminal { env: alone, .. } = plan_in(&cx, Place::Terminal, Path::new("/r/x"), "Fix it", id, None, None, false, dirs, &[]) else { panic!() };
        assert_eq!(shell, [env.clone(), alone].concat(), "the settings' first, what the harness sets itself after (and over) them");
        let claude = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let Plan::Background { command, .. } = plan_in(&claude, Place::Background, Path::new("/r/x"), "Fix it", id, None, None, false, dirs, &env) else { panic!() };
        assert_eq!(command, "claude2 --settings='{\"env\":{\"GOMAXPROCS\":\"2\"}}' --bg -- 'Fix it'");
        let Plan::Terminal { input, env: shell, .. } = plan_in(&claude, Place::Terminal, Path::new("/r/x"), "Fix it", id, None, None, false, dirs, &env) else { panic!() };
        assert!(!input.contains("--settings") && shell.contains(&("GOMAXPROCS".to_string(), "2".to_string())), "a terminal's Claude Code has it from its shell: {input}");
    }

    #[test]
    fn reads_the_todos_a_start_is_for_old_and_new() {
        let read = |json: &str| serde_json::from_str::<StartSpec>(json).unwrap().todos;
        let base = r#""laneId":"/r/x","account":"claude","place":"terminal""#;
        assert_eq!(read(&format!(r#"{{{base},"todos":["t-1","t-2"]}}"#)), vec!["t-1", "t-2"]);
        // As windows and the command sent it before a start could be for several.
        assert_eq!(read(&format!(r#"{{{base},"todo":"t-1"}}"#)), vec!["t-1"]);
        assert!(read(&format!(r#"{{{base},"todo":null}}"#)).is_empty());
        assert!(read(&format!("{{{base}}}")).is_empty());
    }

    #[test]
    fn asks_claude_code_for_a_model_in_quotes() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let Plan::Terminal { input, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "Fix it", id, Some("fable[1m]"), None, false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id} --model 'fable[1m]' \"$CODEALONG_PROMPT\"\n"));
        // Nothing that could leave the quotes is ever typed.
        let Plan::Terminal { input, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "", id, Some("opus'; rm -rf ~ '"), None, false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id}\n"));
        assert!(valid_model("claude-opus-5-5") && valid_model("sonnet[1m]") && valid_model("opusplan"));
        assert!(!valid_model("") && !valid_model("opus fable") && !valid_model("$(x)") && !valid_model("a'b"));
        // The apps take no model.
        let claude = account("claude", "claude", "~/.claude", Some("claude"));
        assert_eq!(plan(&claude, Place::ClaudeApp, Path::new("/r/x"), "", id, Some("opus"), None, false), Plan::ClaudeApp { url: "claude://code/new?folder=%2Fr%2Fx".into() });
    }

    #[test]
    fn asks_claude_code_for_an_effort_level_it_knows() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let Plan::Terminal { input, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "Fix it", id, Some("opus"), Some("xhigh"), false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id} --model 'opus' --effort xhigh \"$CODEALONG_PROMPT\"\n"));
        let Plan::Background { command, .. } = plan(&a, Place::Background, Path::new("/r/x"), "", id, None, Some("low"), false) else { panic!() };
        assert_eq!(command, "claude2 --bg --effort low");
        let Plan::Hosted { effort, .. } = plan(&a, Place::Codealong, Path::new("/r/x"), "Fix it", id, None, Some("max"), false) else { panic!() };
        assert_eq!(effort.as_deref(), Some("max"));
        // Only the levels Claude Code takes are typed.
        let Plan::Terminal { input, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "", id, None, Some("high; rm -rf ~"), false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id}\n"));
        assert!(effort_levels().contains(&"medium") && !effort_levels().contains(&"ultracode") && !effort_levels().contains(&""));
        // OpenCode chooses its own.
        let o = account("opencode", "opencode", "~/.local/share/opencode", Some("opencode"));
        let Plan::Terminal { input, .. } = plan(&o, Place::Terminal, Path::new("/r/x"), "", id, None, Some("high"), false) else { panic!() };
        assert_eq!(input, "opencode\n");
        // Codex takes its effort as config.toml's setting, its own levels among them, each as the
        // model takes it: Luna has no ultra, so max.
        let home = std::env::temp_dir().join(format!("ca-start-codex-{}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::write(home.join("models_cache.json"), r#"{"models":[{"slug":"gpt-6-luna","visibility":"list","supported_reasoning_levels":[{"effort":"high"},{"effort":"max"}]},{"slug":"gpt-6-sol","visibility":"list","supported_reasoning_levels":[{"effort":"high"},{"effort":"max"},{"effort":"ultra"}]}]}"#).unwrap();
        std::fs::write(home.join("config.toml"), "model = \"gpt-6-sol\"\n").unwrap();
        let cx = account("codex", "codex", &home.to_string_lossy(), Some("codex"));
        let Plan::Terminal { input, .. } = plan(&cx, Place::Terminal, Path::new("/r/x"), "", id, None, Some("high"), false) else { panic!() };
        assert_eq!(input, "codex -c check_for_update_on_startup=false -c 'model_reasoning_effort=\"high\"'\n");
        let Plan::Terminal { input, .. } = plan(&cx, Place::Terminal, Path::new("/r/x"), "", id, Some("gpt-6-luna"), Some("ultra"), false) else { panic!() };
        assert_eq!(input, "codex -c check_for_update_on_startup=false -m 'gpt-6-luna' -c 'model_reasoning_effort=\"max\"'\n");
        let Plan::Hosted { effort, .. } = plan(&cx, Place::Codealong, Path::new("/r/x"), "Fix it", id, Some("gpt-6-luna"), Some("ultra"), false) else { panic!() };
        assert_eq!(effort.as_deref(), Some("max"));
        // A model the list doesn't have is asked for what was picked.
        let Plan::Terminal { input, .. } = plan(&cx, Place::Terminal, Path::new("/r/x"), "", id, Some("gpt-7"), Some("ultra"), false) else { panic!() };
        assert_eq!(input, "codex -c check_for_update_on_startup=false -m 'gpt-7' -c 'model_reasoning_effort=\"ultra\"'\n");
        // Without a model, the level is as the model it goes on with takes it: the account's own
        // (Sol) for a start or a terminal, a Luna session's own under Codealong.
        let dirs = (Path::new("/i"), Path::new("/f"));
        let codex = crate::harness::adapter(Harness::Codex);
        assert_eq!(asked(codex, &cx, "", id, None, None, Some("ultra"), false, dirs).effort, Some("ultra"));
        assert_eq!(asked(codex, &cx, "", id, None, Some("gpt-6-luna"), Some("ultra"), false, dirs).effort, Some("max"));
        assert_eq!(asked(codex, &cx, "", id, Some("gpt-6-sol"), Some("gpt-6-luna"), Some("ultra"), false, dirs).effort, Some("ultra"), "a model asked for comes first");
        let _ = std::fs::remove_dir_all(&home);
        let Plan::Terminal { input, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "", id, None, Some("ultra"), false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id}\n"), "a level only Codex takes isn't typed for Claude Code");
        // In the app, the thread Codealong makes for a prompt is made on them.
        assert_eq!(
            plan(&cx, Place::CodexApp, Path::new("/r/x"), "Fix it", id, Some("gpt-6-sol"), Some("low"), false),
            Plan::CodexApp { url: "codex://threads/new?path=%2Fr%2Fx&prompt=Fix%20it".into(), model: Some("gpt-6-sol".into()), effort: Some("low".into()) }
        );
        let o = options(&[a], "Ghostty", Vec::new(), Path::new("/Users/me"), |_| None);
        assert_eq!(o.claude_efforts.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["low", "medium", "high", "xhigh", "max"]);
    }

    #[test]
    fn start_uses_account_override_then_harness_default_effort() {
        let home = std::env::temp_dir().join(format!("ca-default-effort-start-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let c1_dir = home.join(".claude");
        let c2_dir = home.join(".claude2");
        std::fs::create_dir_all(&c1_dir).unwrap();
        std::fs::create_dir_all(&c2_dir).unwrap();
        std::fs::write(c1_dir.join("settings.json"), r#"{"effortLevel":"medium"}"#).unwrap();
        let a1 = account("claude", "claude", &c1_dir.to_string_lossy(), Some("claude"));
        let mut a2 = account("claude2", "claude", &c2_dir.to_string_lossy(), Some("claude2"));
        a2.effort = Some("max".into());
        let mut cfg = Config {
            accounts: vec![a1.clone(), a2.clone()],
            harnesses: std::collections::BTreeMap::from([("claude".to_string(), crate::config::HarnessCfg { effort: Some("high".into()) })]),
            ..Config::default()
        };

        // options_for reports resolved default_effort and its source.
        let opts = options_for(&cfg);
        assert_eq!((opts.accounts[0].default_effort.as_deref(), opts.accounts[0].default_effort_from.as_deref()), (Some("high"), Some("harness")));
        assert_eq!((opts.accounts[1].default_effort.as_deref(), opts.accounts[1].default_effort_from.as_deref()), (Some("max"), Some("account")));

        // pick and plan_now apply harness default for a1, account override for a2, and explicit over both.
        let p1 = super::pick(&cfg, None, "claude", None, Some(Place::Terminal), None, None, false, 0, &home).unwrap();
        assert_eq!(p1.effort.as_deref(), Some("high"));
        let p2 = super::pick(&cfg, None, "claude2", None, Some(Place::Terminal), None, None, false, 0, &home).unwrap();
        assert_eq!(p2.effort.as_deref(), Some("max"));
        let p_explicit = super::pick(&cfg, None, "claude2", None, Some(Place::Terminal), None, Some("low"), false, 0, &home).unwrap();
        assert_eq!(p_explicit.effort.as_deref(), Some("low"));
        let planned = plan_now(&cfg, &a1, Place::Codealong, Path::new("/r/x"), "Hi", None, None, false, &[]).unwrap();
        assert_eq!(planned["effort"].as_str(), Some("high"));

        // Clearing the harness default falls back to settings.json's effortLevel in options_for.
        cfg.harnesses.clear();
        let opts = options_for(&cfg);
        assert_eq!((opts.accounts[0].default_effort.as_deref(), opts.accounts[0].default_effort_from.as_deref()), (Some("medium"), Some("native")));
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn hands_the_terminal_the_prompt_in_the_environment() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let prompt = "Fix the \"flaky\" test\nthen run `npm test` and $(say done)";
        let Plan::Terminal { cwd, input, env, behind } = plan(&a, Place::Terminal, Path::new("/r/spark-app4"), &format!("  {prompt}\n"), id, None, None, false) else { panic!() };
        assert_eq!(cwd, PathBuf::from("/r/spark-app4"));
        assert!(!behind);
        assert_eq!(input, format!("claude2 --session-id {id} \"$CODEALONG_PROMPT\"\n"));
        let session = (SESSION_VAR.to_string(), format!("claude:claude2:{id}"));
        assert_eq!(env, vec![session.clone(), (PROMPT_VAR.to_string(), prompt.to_string())]);
        let Plan::Terminal { input, env, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "  ", id, None, None, false) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id}\n"));
        assert_eq!(env, vec![session]);
        let custom = account("claude3", "claude", "~/.claude3", Some("CLAUDE_CONFIG_DIR=~/.claude3 claude"));
        let Plan::Terminal { input, .. } = plan(&custom, Place::Terminal, Path::new("/r/x"), "", id, None, None, false) else { panic!() };
        assert_eq!(input, format!("CLAUDE_CONFIG_DIR=~/.claude3 claude --session-id {id}\n"));
    }

    #[test]
    fn starts_in_the_background_with_everything_quoted_in_the_command() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let (images, files) = (Path::new("/Users/me/Library/Application Support/Codealong/images"), Path::new("/f"));
        let prompt = "Don't break $HOME or `this`\n![image](images/0123456789abcdef.png)";
        let Plan::Background { cwd, command } = plan_in(&a, Place::Background, Path::new("/r/x"), prompt, id, Some("fable[1m]"), None, true, (images, files), &[]) else { panic!() };
        assert_eq!(cwd, PathBuf::from("/r/x"));
        // The prompt after `--`, which neither --worktree (it takes an optional name) nor
        // --add-dir (it takes several folders) reads as theirs once --bg takes itself out, and no
        // --session-id, which --bg ignores.
        assert_eq!(
            command,
            format!("claude2 --worktree --add-dir '{}' --bg --model 'fable[1m]' -- 'Don'\\''t break $HOME or `this`\n@\"{}/0123456789abcdef.png\"'", images.display(), images.display())
        );
        // As the jobs that went wrong had it: nothing between --bg and the prompt.
        let Plan::Background { command, .. } = plan_in(&a, Place::Background, Path::new("/r/x"), "Fix it\n![image](images/0123456789abcdef.png)", id, None, None, true, (images, files), &[]) else { panic!() };
        assert_eq!(command, format!("claude2 --worktree --add-dir '{}' --bg -- 'Fix it\n@\"{}/0123456789abcdef.png\"'", images.display(), images.display()));
        let Plan::Background { command, .. } = plan(&a, Place::Background, Path::new("/r/x"), "  ", id, None, None, false) else { panic!() };
        assert_eq!(command, "claude2 --bg");
        // A one-word prompt keeps its padding, so it isn't read as a command.
        let Plan::Background { command, .. } = plan(&a, Place::Background, Path::new("/r/x"), "update", id, None, None, false) else { panic!() };
        assert_eq!(command, "claude2 --bg -- 'update '");
    }

    #[test]
    fn starts_opencode_on_its_own_terms() {
        let a = account("opencode", "opencode", "~/.local/share/opencode", Some("opencode"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let Plan::Terminal { input, env, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "Fix it", id, Some("opus"), None, true) else { panic!() };
        assert_eq!(input, "opencode --prompt \"$CODEALONG_PROMPT\"\n");
        assert_eq!(env, vec![(PROMPT_VAR.to_string(), "Fix it".to_string())]);
        let Plan::Terminal { input, env, .. } = plan(&a, Place::Terminal, Path::new("/r/x"), "", id, None, None, false) else { panic!() };
        assert_eq!(input, "opencode\n");
        assert!(env.is_empty());
    }

    #[test]
    fn hands_images_over_as_paths_claude_code_may_read() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let dir = Path::new("/Users/me/Library/Application Support/Codealong/images");
        let prompt = "Match this:\n![image](images/0123456789abcdef.png)";
        let Plan::Terminal { input, env, .. } = plan_in(&a, Place::Terminal, Path::new("/r/x"), prompt, id, Some("opus"), None, false, (dir, Path::new("/f")), &[]) else { panic!() };
        assert_eq!(input, format!("claude2 --add-dir \"$CODEALONG_IMAGES\" --session-id {id} --model 'opus' \"$CODEALONG_PROMPT\"\n"));
        assert_eq!(
            env,
            vec![
                (IMAGES_VAR.to_string(), dir.to_string_lossy().to_string()),
                (SESSION_VAR.to_string(), format!("claude:claude2:{id}")),
                (PROMPT_VAR.to_string(), format!("Match this:\n@\"{}/0123456789abcdef.png\"", dir.display())),
            ]
        );
        // Without images, nothing changes.
        let Plan::Terminal { input, .. } = plan_in(&a, Place::Terminal, Path::new("/r/x"), "Fix it", id, None, None, false, (dir, Path::new("/f")), &[]) else { panic!() };
        assert_eq!(input, format!("claude2 --session-id {id} \"$CODEALONG_PROMPT\"\n"));
        // The Codex CLI gets the image with -i and taken out of the prompt, `--` before the prompt.
        let cx2 = account("codex2", "codex", "~/.codex2", Some("CODEX_HOME=~/.codex2 codex"));
        let Plan::Terminal { input, env, .. } = plan_in(&cx2, Place::Terminal, Path::new("/r/x"), prompt, id, Some("gpt-6-sol"), None, true, (dir, Path::new("/f")), &[]) else { panic!() };
        assert_eq!(input, format!("CODEX_HOME=~/.codex2 codex -c check_for_update_on_startup=false -m 'gpt-6-sol' -i '{}/0123456789abcdef.png' -- \"$CODEALONG_PROMPT\"\n", dir.display()));
        assert_eq!(env, vec![(PROMPT_VAR.to_string(), "Match this:".to_string())]);
        let Plan::Terminal { input, env, .. } = plan_in(&cx2, Place::Terminal, Path::new("/r/x"), "", id, None, None, false, (dir, Path::new("/f")), &[]) else { panic!() };
        assert_eq!((input.as_str(), env.len()), ("CODEX_HOME=~/.codex2 codex -c check_for_update_on_startup=false\n", 0));
        // Codex opens the path; the Claude app gets the same mention the terminal does.
        let codex = account("codex", "codex", "~/.codex", None);
        let Plan::CodexApp { url, .. } = plan_in(&codex, Place::CodexApp, Path::new("/r/x"), prompt, id, None, None, false, (dir, Path::new("/f")), &[]) else { panic!() };
        assert!(url.ends_with(&urlencoding::encode(&format!("Match this:\n![image]({}/0123456789abcdef.png)", dir.display())).to_string()));
        let claude = account("claude", "claude", "~/.claude", Some("claude"));
        let Plan::ClaudeApp { url } = plan_in(&claude, Place::ClaudeApp, Path::new("/r/x"), prompt, id, None, None, false, (dir, Path::new("/f")), &[]) else { panic!() };
        assert!(url.contains(&urlencoding::encode("@\"/Users/me/Library").to_string()));
        // In a new worktree, the images folder comes after --worktree, which takes an optional name.
        let Plan::Terminal { input, .. } = plan_in(&a, Place::Terminal, Path::new("/r/x"), prompt, id, None, None, true, (dir, Path::new("/f")), &[]) else { panic!() };
        assert_eq!(input, format!("claude2 --worktree --add-dir \"$CODEALONG_IMAGES\" --session-id {id} \"$CODEALONG_PROMPT\"\n"));
    }

    #[test]
    fn hands_other_files_over_from_their_own_folder() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let (images, files) = (Path::new("/i"), Path::new("/Users/me/Library/Application Support/Codealong/files"));
        let prompt = "Why does this fail?\n[crash.log](files/0123456789abcdef/crash.log)";
        let Plan::Terminal { input, env, .. } = plan_in(&a, Place::Terminal, Path::new("/r/x"), prompt, id, None, None, false, (images, files), &[]) else { panic!() };
        assert_eq!(input, format!("claude2 --add-dir \"$CODEALONG_FILES\" --session-id {id} \"$CODEALONG_PROMPT\"\n"));
        assert_eq!(env[0], (FILES_VAR.to_string(), files.to_string_lossy().to_string()));
        assert_eq!(env[2].1, format!("Why does this fail?\n@\"{}/0123456789abcdef/crash.log\"", files.display()));
        // With an image too, both folders, each its own --add-dir.
        let both = format!("{prompt}\n![image](images/fedcba9876543210.png)");
        let Plan::Terminal { input, .. } = plan_in(&a, Place::Terminal, Path::new("/r/x"), &both, id, None, None, false, (images, files), &[]) else { panic!() };
        assert_eq!(input, format!("claude2 --add-dir \"$CODEALONG_IMAGES\" --add-dir \"$CODEALONG_FILES\" --session-id {id} \"$CODEALONG_PROMPT\"\n"));
        // OpenCode gets the path, and no folders it has no option for.
        let o = account("opencode", "opencode", "~/.local/share/opencode", Some("opencode"));
        let Plan::Terminal { input, env, .. } = plan_in(&o, Place::Terminal, Path::new("/r/x"), prompt, id, None, None, false, (images, files), &[]) else { panic!() };
        assert_eq!(input, "opencode --prompt \"$CODEALONG_PROMPT\"\n");
        assert_eq!(env[0].1, format!("Why does this fail?\n[crash.log]({}/0123456789abcdef/crash.log)", files.display()));
    }

    #[test]
    fn asks_claude_code_for_a_new_worktree_before_anything_it_could_take_as_its_name() {
        let a = account("claude2", "claude", "~/.claude2", Some("claude2"));
        let id = "0b7c2a4e-1d2f-4e3a-9b8c-7d6e5f4a3b2c";
        let Plan::Terminal { cwd, input, .. } = plan(&a, Place::Terminal, Path::new("/r/spark"), "Fix it", id, Some("opus"), None, true) else { panic!() };
        assert_eq!(cwd, PathBuf::from("/r/spark"));
        assert_eq!(input, format!("claude2 --worktree --session-id {id} --model 'opus' \"$CODEALONG_PROMPT\"\n"));
        // The apps choose their own worktrees.
        let claude = account("claude", "claude", "~/.claude", Some("claude"));
        assert_eq!(plan(&claude, Place::ClaudeApp, Path::new("/r/x"), "", id, None, None, true), Plan::ClaudeApp { url: "claude://code/new?folder=%2Fr%2Fx".into() });
    }

    #[test]
    fn keeps_a_prompt_from_reading_as_an_option_or_a_command() {
        assert_eq!(as_argument("Fix the build"), "Fix the build");
        assert_eq!(as_argument("update"), "update ");
        assert_eq!(as_argument("-v"), " -v ");
        assert_eq!(as_argument("--help with the README"), " --help with the README");
    }

    #[test]
    fn builds_the_app_links() {
        let claude = account("claude", "claude", "~/.claude", Some("claude"));
        let codex = account("codex", "codex", "~/.codex", None);
        let folder = Path::new("/Users/me/My Repo");
        assert_eq!(
            plan(&claude, Place::ClaudeApp, folder, "Fix it & ship\nnow", "id", None, None, false),
            Plan::ClaudeApp { url: "claude://code/new?folder=%2FUsers%2Fme%2FMy%20Repo&q=Fix%20it%20%26%20ship%0Anow".into() }
        );
        assert_eq!(plan(&claude, Place::ClaudeApp, folder, "", "id", None, None, false), Plan::ClaudeApp { url: "claude://code/new?folder=%2FUsers%2Fme%2FMy%20Repo".into() });
        assert_eq!(
            plan(&codex, Place::CodexApp, folder, "Review #12", "id", None, None, false),
            Plan::CodexApp { url: "codex://threads/new?path=%2FUsers%2Fme%2FMy%20Repo&prompt=Review%20%2312".into(), model: None, effort: None }
        );
    }

    #[test]
    fn makes_version_4_session_ids() {
        assert_eq!(uuid_v4([0xff; 16]), "ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(uuid_v4([0; 16]), "00000000-0000-4000-8000-000000000000");
        let a = new_session_id();
        assert_eq!(a.len(), 36);
        assert_eq!(&a[14..15], "4");
        assert_ne!(a, new_session_id());
    }

    #[test]
    fn a_session_moves_only_to_another_account_of_its_harness() {
        let cfg = Config { accounts: vec![account("claude", "claude", "~/.claude", None), account("claude2", "claude", "~/.claude2", None), account("codex", "codex", "~/.codex", None)], ..Config::default() };
        let s = crate::model::Session { title: "Photo tools".into(), ..crate::fixtures::session("claude:claude:abc") };
        let from = &cfg.accounts[0];
        assert_eq!(move_target(&cfg, &s, from, "claude2").unwrap().name, "claude2");
        let err = |to: &str| move_target(&cfg, &s, from, to).unwrap_err().to_string();
        assert_eq!(err("claude"), "“Photo tools” is on claude already.");
        assert_eq!(err("codex"), "codex isn't a Claude Code account; a session moves only between accounts of its own harness.");
        assert_eq!(err("claude3"), "There's no account named claude3 in config.toml.");
    }

    #[test]
    fn agent_starts_are_gated_when_account_is_exhausted_and_human_starts_are_not() {
        let cfg = Config { accounts: vec![account("claude-work", "claude", "/tmp/.cw", None)], ..Config::default() };
        let now = 1_800_000_000_000;
        let lim = crate::model::SessionLimit { meter: Some("session".into()), at: now - 60_000, resets_at: Some(now + 3_600_000), ..Default::default() };
        let s = Session { account: "claude-work".into(), status: crate::model::Status::Error, last_activity: now - 60_000, limit: Some(lim), ..crate::fixtures::session("claude:claude-work:s1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![s])], ..Board::default() };
        let agent_spec = StartSpec { lane_id: "/work".into(), account: "claude-work".into(), place: Place::Background, prompt: "hi".into(), model: None, effort: None, worktree: false, todos: vec![], from: Some("claude:claude2:boss".into()), helper: true, report: true, incognito: false };
        let err = check_start_exhausted(&board, &cfg, &agent_spec, Some(crate::acp::QueueAuthor::Agent), now).unwrap_err().to_string();
        assert!(err.contains("claude-work is at its 5-hour limit (resets in 1h)"), "{err}");
        let under_bot = StartSpec { from: Some("bot:b-1".into()), ..agent_spec.clone() };
        assert!(check_start_exhausted(&board, &cfg, &under_bot, Some(crate::acp::QueueAuthor::User), now).is_ok());
        let human_spec = StartSpec { from: None, helper: false, report: false, ..agent_spec };
        assert!(check_start_exhausted(&board, &cfg, &human_spec, Some(crate::acp::QueueAuthor::User), now).is_ok());
    }

    #[test]
    fn resolve_group_for_target_picks_target_accounts_without_requiring_a_local_cli() {
        let mut cfg = Config {
            accounts: vec![
                account("personal", "claude", "/nonexistent/.personal", Some("/nonexistent/claude-bin")),
                account("work", "codex", "/nonexistent/.work", Some("/nonexistent/codex-bin")),
            ],
            ..Config::default()
        };
        let picked = resolve_group_for_target(&cfg, None, "auto", None, None, 1_800_000_000_000, |a| a.name == "work")
            .unwrap()
            .unwrap();
        assert_eq!(picked.account, "work");
        cfg.accounts[1].disabled = true;
        assert!(resolve_group_for_target(&cfg, None, "auto", None, None, 1_800_000_000_000, |a| a.name == "work").unwrap().is_err());
    }

    #[test]
    fn resume_queue_author_marks_carry_on_as_codealong_and_preserves_sender() {
        use crate::acp::QueueAuthor;
        use crate::send::Sender;
        assert_eq!(QueueAuthor::for_resume(true, Some(&Sender::You)), Some(QueueAuthor::Codealong));
        assert_eq!(QueueAuthor::for_resume(true, None), Some(QueueAuthor::Codealong));
        assert_eq!(QueueAuthor::for_resume(false, Some(&Sender::You)), Some(QueueAuthor::User));
        assert_eq!(QueueAuthor::for_resume(false, Some(&Sender::Codealong)), Some(QueueAuthor::Codealong));
        assert_eq!(QueueAuthor::for_resume(false, Some(&Sender::Elsewhere)), None);
        assert_eq!(QueueAuthor::for_resume(false, None), None);
    }

    /// A bot that asks first isn't moved where it would act unasked: to an account whose command
    /// skips permission prompts, or into Codealong before it's known to be the bot's.
    #[test]
    fn a_bot_that_asks_first_moves_only_where_it_still_asks() {
        let mut skips = account("claude2", "claude", "/nonexistent/c2", None);
        skips.command = Some("claude --dangerously-skip-permissions".into());
        let cfg = Config { accounts: vec![account("claude", "claude", "/nonexistent/c1", None), skips, account("claude3", "claude", "/nonexistent/c3", None)], ..Config::default() };
        let bot = crate::model::SessionBot { id: "b-1".into(), n: 1, current: true, asks_first: true, ..Default::default() };
        let s = Session { status: crate::model::Status::Idle, live: false, cwd: "/work".into(), bot: Some(bot), ..Session::new(Harness::Claude, "claude", "s1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![s.clone()])], ..Board::default() };
        let moved = |to: &str, place| move_to_with(&board, &cfg, &s.key, to, place, "", None, None, false, true, None).unwrap_err().to_string();
        assert!(moved("claude2", Place::Background).contains("skips permission prompts"));
        assert!(moved("claude3", Place::Codealong).contains("moved into Codealong"));
    }

    #[test]
    fn host_app_session_refuses_resume_and_place_switch() {
        let cfg = Config {
            accounts: vec![
                account("antigravity", "antigravity", "/nonexistent/agy", None),
                account("antigravity2", "antigravity", "/nonexistent/agy2", None),
            ],
            ..Config::default()
        };
        let mut s = Session {
            title: "Layout audit".into(),
            status: crate::model::Status::Idle,
            live: false,
            cwd: "/work".into(),
            ..Session::new(Harness::Antigravity, "antigravity", "s1")
        };
        crate::board::apply_host_app(&mut s, crate::model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, false);
        assert_eq!(current_place(&s), None);
        let board = Board {
            lanes: vec![crate::fixtures::lane("/work", vec![s.clone()]), crate::fixtures::lane("/other", vec![])],
            ..Board::default()
        };
        let how = ResumeIn { place: Place::Terminal, model: None, effort: None };
        let err = resume(&board, &cfg, &s.key, &how, "hi", &crate::send::Sender::You).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
        let err = switch_place(&board, &cfg, &s.key, Place::Codealong, &crate::send::Sender::You, "", None).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
        let err = check_move_later(&board, &cfg, &s.key, Place::Codealong).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
        let err = move_to_with(&board, &cfg, &s.key, "antigravity2", Place::Terminal, "", None, None, false, false, None).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
        let err = move_to_folder(&board, &cfg, &s.key, "/other", None).unwrap_err().to_string();
        assert!(err.contains("Atlas Desktop"), "{err}");
    }
}
