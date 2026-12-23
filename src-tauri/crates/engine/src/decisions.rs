//! Decision models: models that answer narrow typed questions about a state with a probability
//! for every option (which session a prompt is for, whether a reply asks you something), quickly
//! and for a fraction of a cent. TypeSafe's Jev was the first, and its request is the one
//! Codealong writes (jev.rs: `body`, the answers' readers, `Images`); each provider has an adapter
//! here that sends it in the provider's own shape and reads the answer back into Jev's
//! (`Adapter`, `adapter`), as each harness has one (harness.rs).
//!
//! Which model a request goes to says where its text goes, not which answers better: a project's
//! text goes to its `decisions`, else to `[decisions] default` (`for_project`); a session's to its
//! boundary group's model first (boundary.rs), and to none when its group and its project name
//! different ones (`for_session`). A request that carries text of several (the quick panel's, a
//! todo's) is asked of its subject's model, and anything whose text may not go there goes in by
//! its title and where it works, as `none` sends it (`Decider::carries`).
//!
//! A fallback is tried only when a model fails for now (rate limited, overloaded, unreachable),
//! and only for text that goes by `[decisions] default`: what a project or boundary group chose
//! goes to that model or to none (`allowed`).
//!
//! Each provider's API key lives in the login keychain (os/secrets.rs) under a service of its
//! own, never in config.toml or on a command line: a request carries it in a header from inside the
//! process (`post`), and saving it hands it over on stdin. It's read from the keychain once and kept in memory for
//! a while, since the engine asks often. The provider's usual environment variable works when
//! the keychain has none, for the command line. A Codex or ChatGPT sign-in isn't an API key: it's
//! never read.

mod gemini;
mod openai;
mod typesafe;

use std::sync::mpsc::{channel, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Map, Value};

use crate::config::Config;
use crate::jev::Feature;
use crate::model::{Lane, Session};

/// The providers config.toml's `provider` takes, as their adapters name them.
pub const PROVIDERS: [&str; 3] = ["typesafe", "openai", "gemini"];

/// How long a key read from the keychain is used before it's read again, so a key replaced
/// from another place (the `security` command) is picked up.
const KEY_FOR: Duration = Duration::from_secs(10 * 60);

/// What a provider takes and answers, and what it costs.
pub trait Adapter: Sync {
    /// Its name in config.toml (`PROVIDERS`).
    fn id(&self) -> &'static str;
    /// Its name in words, for errors and Settings.
    fn word(&self) -> &'static str;
    /// The login keychain's service for its key.
    fn keychain_service(&self) -> &'static str;
    /// The environment variable read for a key when the keychain has none.
    fn key_env(&self) -> &'static str;
    fn endpoint(&self) -> &'static str;
    /// The headers that carry the key, and any other a request needs, each as `Name: value`:
    /// one with `images` may need its own.
    fn headers(&self, key: &str, images: bool) -> Vec<String>;
    /// The provider's request for `body`, in Jev's shape with its images as assets (jev.rs
    /// `Images`), on `model`.
    fn request(&self, model: &str, body: &Value) -> Value;
    /// A 200's reply in Jev's shape: `model`, `answers` by question id as Jev gives them, `usage`
    /// with `input_tokens` and `output_tokens` (and `cached_tokens` and `cache_write_tokens`
    /// where the provider caches). An answer the provider refused is left out, as one Jev didn't
    /// give.
    fn answer(&self, model: &str, reply: Value) -> Result<Value>;
    /// Dollars a request that used these tokens costs.
    fn cost(&self, used: &Tokens) -> f64;
}

/// A request's tokens, as the ledger keeps them (`ledger::JevUse`). Cached and cache-write
/// tokens are counted in `input` too.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tokens {
    pub input: u64,
    pub cached: u64,
    pub cache_write: u64,
    pub output: u64,
}

static ADAPTERS: [&dyn Adapter; 3] = [&typesafe::TypeSafe, &openai::OpenAi, &gemini::Gemini];

/// The adapter for a provider as config.toml names it; None for one Codealong doesn't know,
/// which `check_config` keeps out of a saved file.
pub fn adapter(provider: &str) -> Option<&'static dyn Adapter> {
    ADAPTERS.iter().copied().find(|a| a.id() == provider.trim())
}

/* ---- What config.toml may say ---- */

use crate::config_types::DecisionModelCfg;

/// Why the decision models, and what names them, can't be saved, in words. `jev` is TypeSafe's
/// whatever else changes, since a boundary group that names no model is Jev's (boundary.rs), and
/// `none` is no model.
pub fn check_config(cfg: &Config) -> std::result::Result<(), String> {
    let d = &cfg.decisions;
    let mut names = std::collections::HashSet::new();
    for m in &d.models {
        let name = m.name.trim();
        if name.is_empty() {
            return Err("Every [[decisions.models]] entry needs a name.".into());
        }
        if name == "none" {
            return Err("A decision model can't be named \"none\": that's what a project or boundary group says for no model.".into());
        }
        if !names.insert(name) {
            return Err(format!("Two decision models are named {name}."));
        }
        if !PROVIDERS.contains(&m.provider.trim()) {
            return Err(format!("Decision model {name}'s provider is {:?}; it takes {}.", m.provider, PROVIDERS.map(|p| format!("{p:?}")).join(", ")));
        }
        if name == "jev" && m.provider.trim() != "typesafe" {
            return Err("The decision model named jev is TypeSafe's (provider = \"typesafe\"): a boundary group that names no model goes to it, so it can't be another provider's.".into());
        }
        if m.model.trim().is_empty() {
            return Err(format!("Decision model {name} names no model; TypeSafe's is \"jev-preview\", OpenAI's \"gpt-6-luna\", Google's \"gemini-decision-1\"."));
        }
    }
    let known = |n: &str| model_named(cfg, n).is_some();
    for m in &d.models {
        let name = m.name.trim();
        let Some(f) = m.fallback.as_deref().map(str::trim) else { continue };
        if f == name || f == "none" || !known(f) {
            return Err(format!("Decision model {name}'s fallback is {f:?}; it takes the name of another of the [[decisions.models]]."));
        }
        // Each model's fallbacks, followed, end without coming back to one of them.
        let mut seen = vec![name.to_string()];
        let mut at = Some(f.to_string());
        while let Some(next) = at {
            if seen.contains(&next) {
                return Err(format!("Decision model {name}'s fallbacks come back to {next}; a fallback can't lead round to a model before it."));
            }
            at = model_named(cfg, &next).and_then(|x| x.fallback).map(|x| x.trim().to_string());
            seen.push(next);
        }
    }
    let names_a_model = |what: &str, said: &str| -> std::result::Result<(), String> {
        let said = said.trim();
        if said == "none" || known(said) {
            return Ok(());
        }
        Err(format!("{what} is {said:?}; it takes \"none\" or the name of one of the [[decisions.models]] (jev is always there)."))
    };
    names_a_model("[decisions] default", &d.default)?;
    for p in &cfg.projects {
        if let Some(said) = &p.decisions {
            names_a_model(&format!("Project {}'s decisions", p.name.trim()), said)?;
        }
    }
    for b in &cfg.boundaries {
        if let Some(said) = &b.decisions {
            names_a_model(&format!("Boundary {}'s decisions", b.name.trim()), said)?;
        }
    }
    Ok(())
}

/* ---- Which model ---- */

/// The decision model a request goes to, then the ones it may go on to while the one before fails
/// for now, in order. Never empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Decider {
    pub models: Vec<DecisionModelCfg>,
}

impl Decider {
    /// The provider's model it asks first, which a request's body names.
    pub fn model(&self) -> &str {
        &self.models[0].model
    }

    /// Whether text that may go to `readers` (`for_project`, `for_session`) may go into a request
    /// asked of this one: every model this one may try may read it. A model is where its text
    /// goes, its provider and model, whatever config.toml names it (`same`).
    pub fn carries(&self, readers: Option<&Decider>) -> bool {
        readers.is_some_and(|r| self.models.iter().all(|m| r.models.iter().any(|x| same(x, m))))
    }

    /// Whether this asks just the one model `m` is, as a trial by hand does (`trying`).
    pub fn is(&self, m: &DecisionModelCfg) -> bool {
        self.models.len() == 1 && same(&self.models[0], m)
    }
}

/// Whether two entries send text to the same place: one provider's one model.
pub fn same(a: &DecisionModelCfg, b: &DecisionModelCfg) -> bool {
    a.provider.trim() == b.provider.trim() && a.model.trim() == b.model.trim()
}

/// Every decision model config.toml names: its `[[decisions.models]]`, and Jev as `jev` on
/// `jev-preview` when none of them is named so. What `check_config` turns down is
/// passed over here too, for a file written by hand and read as it is: an entry named `none`,
/// which is no model, and a `jev` that isn't TypeSafe's, which a boundary group that names no
/// model would be sent to.
pub fn models(cfg: &Config) -> Vec<DecisionModelCfg> {
    let mut out: Vec<DecisionModelCfg> = cfg.decisions.models.iter().filter(|m| m.name.trim() != "none" && (m.name.trim() != "jev" || m.provider.trim() == "typesafe")).cloned().collect();
    if !out.iter().any(|m| m.name.trim() == "jev") {
        out.insert(0, DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: crate::config::default_jev_model(), fallback: None });
    }
    out
}

/// The decision model config.toml names `name`.
pub fn model_named(cfg: &Config, name: &str) -> Option<DecisionModelCfg> {
    models(cfg).into_iter().find(|m| m.name.trim() == name.trim())
}

/// What text the model `name` was chosen for may go to: that model alone when a project or a
/// boundary group chose it (`chosen`), and when it's `[decisions] default`, its fallbacks after
/// it. None for `none`, or a name config.toml has no model for.
fn allowed(cfg: &Config, name: &str, chosen: bool) -> Option<Decider> {
    if name.trim() == "none" {
        return None;
    }
    let first = model_named(cfg, name)?;
    let mut models = vec![first];
    while !chosen {
        let Some(next) = models.last().and_then(|m| m.fallback.as_deref()).and_then(|f| model_named(cfg, f)) else { break };
        // `check_config` turns a loop down; one written by hand stops where it turns.
        if models.iter().any(|m| m.name == next.name) {
            break;
        }
        models.push(next);
    }
    Some(Decider { models })
}

/// The `decisions` of the project named `project`, as config.toml has it: by its name as written,
/// else in any case, as a todo's project is matched (`codealong todo list --project`).
fn project_says<'a>(cfg: &'a Config, project: Option<&str>) -> Option<&'a str> {
    let p = project.map(str::trim)?;
    let found = cfg.projects.iter().find(|x| x.name.trim() == p).or_else(|| cfg.projects.iter().find(|x| x.name.trim().eq_ignore_ascii_case(p)))?;
    found.decisions.as_deref().map(str::trim).filter(|d| !d.is_empty())
}

/// The decision model that may read what's said in `project` (none: in no project of yours):
/// the project's `decisions`, else `[decisions] default` with its fallbacks. None when that's
/// `none`.
pub fn for_project(cfg: &Config, project: Option<&str>) -> Option<Decider> {
    match project_says(cfg, project) {
        Some(d) => allowed(cfg, d, true),
        None => allowed(cfg, cfg.decisions.default.trim(), false),
    }
}

/// The decision model that may read what a session on `account` in `project` says: its boundary
/// group's (Jev's when it names none) before anything else, else its project's
/// (`for_project`). None when that's `none`, and when the group and the project each name a
/// model and they differ: its text goes only where both let it.
pub fn for_session(cfg: &Config, account: &str, project: Option<&str>) -> Option<Decider> {
    match crate::boundary::decisions(cfg, account) {
        Some(group) => {
            if project_says(cfg, project).is_some_and(|p| p != group) {
                return None;
            }
            allowed(cfg, group, true)
        }
        None => for_project(cfg, project),
    }
}

/// The model every one of `projects` gives a session on `account` (`for_session`), when they
/// agree: text that may be any of theirs goes only where each of them lets it. None when they
/// differ, or give none.
pub fn for_session_in(cfg: &Config, account: &str, projects: &[Option<&str>]) -> Option<Decider> {
    let mut each = projects.iter().map(|p| for_session(cfg, account, *p));
    let first = each.next()?;
    each.all(|d| d == first).then_some(first).flatten()
}

/// Every project, and none (in no project of yours), as `for_session_in` takes them.
fn every_project(cfg: &Config) -> Vec<Option<&str>> {
    std::iter::once(None).chain(cfg.projects.iter().map(|p| Some(p.name.as_str()))).collect()
}

/// `for_session` for a session whose project isn't known (no longer on the board): what every
/// project would give it, when they all agree. None when they don't, as its text might be a
/// project's that keeps it from the model the others give.
pub fn for_session_anywhere(cfg: &Config, account: &str) -> Option<Decider> {
    for_session_in(cfg, account, &every_project(cfg))
}

/// The projects a session's text may be about: its worktree's, every worktree's it has worked in
/// as the board shows it (a lane lists it as a visitor), and its `cwd`'s, as what it said in one
/// came with it to the next; an orchestrator's, the project it keeps watch over, and for All
/// projects' every one, as it reads them all, with the projects of yours it works in besides, as a
/// bot that keeps watch from a worktree of its own keeps what it said there. A session goes by what
/// it kept watch over for a bot before too (`Session::watched`), its watch moved or gone. A
/// session started on an orchestrator's prompt that the board no longer marks as one (an earlier
/// thread of one) goes as All projects'.
pub fn projects_of<'a>(cfg: &'a Config, lanes: &'a [Lane], lane: &'a Lane, s: &'a Session) -> Vec<Option<&'a str>> {
    let mut out = projects_now(cfg, lanes, lane, s);
    for w in &s.watched {
        match w {
            None => return every_project(cfg),
            Some(p) if !out.contains(&Some(p.as_str())) => out.push(Some(p.as_str())),
            Some(_) => {}
        }
    }
    out
}

/// `projects_of`, by what the session is now: its watch's, or the worktrees it works in.
fn projects_now<'a>(cfg: &'a Config, lanes: &'a [Lane], lane: &'a Lane, s: &'a Session) -> Vec<Option<&'a str>> {
    if let Some(o) = &s.orchestrator {
        let mut out = match o.project.as_deref() {
            Some(p) => vec![Some(p)],
            None => every_project(cfg),
        };
        // Among Codealong's chats, in no project of yours, it has no words of one to keep.
        for p in worked_in(lanes, lane, s).into_iter().filter(|p| p.is_some_and(|p| cfg.projects.iter().any(|c| c.name == p))) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        return out;
    }
    let prompted = s.first_prompt.as_deref().map(str::trim_start).unwrap_or_default();
    if crate::board::started_as_orchestrator(s) || prompted.starts_with(crate::schedules::orchestrate::PROMPT_OPENS) {
        return every_project(cfg);
    }
    worked_in(lanes, lane, s)
}

/// The projects of the worktrees a session works in (`projects_of`): its own, those it visits,
/// and its `cwd`'s.
fn worked_in<'a>(lanes: &'a [Lane], lane: &'a Lane, s: &'a Session) -> Vec<Option<&'a str>> {
    let mut out = vec![Some(lane.project.as_str())];
    let mut add = |p: &'a str| {
        if !out.contains(&Some(p)) {
            out.push(Some(p));
        }
    };
    for l in lanes.iter().filter(|l| l.sessions.iter().any(|x| x.key == s.key)) {
        add(l.project.as_str());
    }
    let cwd = std::path::Path::new(&s.cwd);
    if let Some(l) = lanes.iter().filter(|l| !s.cwd.is_empty() && !l.path.is_empty() && cwd.starts_with(&l.path)).max_by_key(|l| l.path.len()) {
        add(l.project.as_str());
    }
    out
}

/// `for_session` for a session on the board, in `lane`: what every project it may be about
/// gives it (`projects_of`).
pub fn of_session(cfg: &Config, lanes: &[Lane], lane: &Lane, s: &Session) -> Option<Decider> {
    for_session_in(cfg, &s.account, &projects_of(cfg, lanes, lane, s))
}

/// Every row a session has on the board, its own and the ones where it visits, each with its
/// lane: what each makes of it is what may read it, so all of them together must agree.
pub fn rows<'a>(lanes: &'a [Lane], key: &'a str) -> impl Iterator<Item = (&'a Lane, &'a Session)> + 'a {
    lanes.iter().flat_map(move |l| l.sessions.iter().filter(move |s| s.key == key).map(move |s| (l, s)))
}

/// A session's own row on the board: the lane it's listed under as its own, never one it only
/// visits (`board::home` falls back to one), which says nothing of where its words belong.
pub fn own_row<'a>(lanes: &'a [Lane], key: &str) -> Option<(&'a Lane, &'a Session)> {
    lanes.iter().find_map(|l| l.sessions.iter().find(|s| s.key == key && s.visitor.is_none()).map(|s| (l, s)))
}

/// The projects a session's text may be about, by its key, owned, for a reader off the
/// engine's thread (the ledger's, stance.rs): None when the board doesn't list it as its own.
pub fn session_projects(cfg: &Config, lanes: &[Lane], key: &str) -> Option<Vec<Option<String>>> {
    let (lane, s) = own_row(lanes, key)?;
    Some(projects_of(cfg, lanes, lane, s).into_iter().map(|p| p.map(String::from)).collect())
}

/// The model that may read a todo: its project's, and every project's its worktrees are in,
/// when they agree, as a project renamed since the todo was written still has its worktrees.
pub fn for_todo(cfg: &Config, lanes: &[Lane], t: &crate::todos::Todo) -> Option<Decider> {
    let mut projects = vec![Some(t.project.as_str()).filter(|p| !p.trim().is_empty())];
    projects.extend(lanes.iter().filter(|l| t.worktrees.contains(&l.id)).map(|l| Some(l.project.as_str())));
    let mut each = projects.iter().map(|p| for_project(cfg, *p));
    let first = each.next()?;
    each.all(|d| d == first).then_some(first).flatten()
}

/// The model a start on `account_or_group` (an account, a routing group, or Auto: empty or
/// `auto`) in `projects` may have its words read by: what every account it may land on and every
/// one of the projects agree on. Auto, whose group depends on where the start resolves it, and a
/// group that lists no member may land on any account that's on.
pub fn for_start(cfg: &Config, account_or_group: &str, projects: &[Option<&str>]) -> Option<Decider> {
    let on = account_or_group.trim();
    let every = || cfg.accounts.iter().filter(|a| !a.disabled).map(|a| a.name.as_str()).collect::<Vec<_>>();
    let accounts: Vec<&str> = if on.is_empty() || on == "auto" {
        every()
    } else if let Some(g) = cfg.routing.groups.iter().find(|g| g.name.trim() == on) {
        if g.members.is_empty() { every() } else { g.members.iter().map(|m| m.account.trim()).collect() }
    } else if let Some(b) = crate::boundary::named(cfg, on) {
        b.accounts.iter().map(|a| a.trim()).collect()
    } else {
        vec![on]
    };
    let mut each = accounts.iter().map(|a| for_session_in(cfg, a, projects));
    let first = each.next()?;
    each.all(|d| d == first).then_some(first).flatten()
}

/// The model a bot's own words (its standing prompt, what it's for) may be read by: what its
/// account (or group, or Auto) and the project of its folder agree on (`for_start`), not its
/// session's. Its settings change apart from the session it keeps going, which goes on in the
/// folder and on the account it started in until another takes over.
pub fn for_bot(cfg: &Config, lanes: &[Lane], bot: &crate::bots::Bot) -> Option<Decider> {
    let folder = bot.folder.trim();
    let project = lanes.iter().find(|l| !folder.is_empty() && l.path == folder).map(|l| l.project.as_str());
    for_start(cfg, &bot.account, &[project])
}

/// The settings as they stand, to tell a request asked before a change from one asked after:
/// which model may read what follows from much of config.toml (the decision models, projects and
/// what they hold, routing groups, accounts), so any change counts, and the worker sends nothing
/// asked under settings since changed (`Job::fingerprint`).
pub fn fingerprint(cfg: &Config) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(cfg).unwrap_or_default().hash(&mut h);
    h.finish()
}

/// Whether the settings are still the ones `fingerprint` was taken of.
pub fn still(fingerprint_then: u64) -> bool {
    crate::config::current().map(|c| fingerprint(&c)).ok() == Some(fingerprint_then)
}

/// The decision model `spec` names, alone, for trying one by hand (`--snapshot --decider`): one
/// of config.toml's by its name, or any provider's model as `<provider>:<model>`
/// (`openai:gpt-6-luna`), which needn't be in config.toml.
pub fn named(cfg: &Config, spec: &str) -> Result<Decider> {
    let spec = spec.trim();
    if let Some(m) = model_named(cfg, spec) {
        return Ok(Decider { models: vec![m] });
    }
    match spec.split_once(':') {
        Some((provider, model)) if adapter(provider).is_some() && !model.trim().is_empty() => {
            Ok(Decider { models: vec![DecisionModelCfg { name: spec.to_string(), provider: provider.trim().to_string(), model: model.trim().to_string(), fallback: None }] })
        }
        _ => bail!("{spec:?} is neither one of the [[decisions.models]] nor <provider>:<model>, with the provider one of {}.", PROVIDERS.join(", ")),
    }
}

/// `cfg` with `decider`'s model as `[decisions] default`, without fallbacks, for trying it on
/// real sessions by hand (`--snapshot --decider`): what goes by the default goes to it. What a
/// project or boundary group chose, a model or none, still binds, so their words reach it only
/// where they chose it.
pub fn trying(cfg: &Config, decider: &Decider) -> Config {
    let mut out = cfg.clone();
    let m = decider.models[0].clone();
    out.decisions.models.retain(|x| x.name.trim() != m.name);
    out.decisions.models.push(DecisionModelCfg { fallback: None, ..m.clone() });
    out.decisions.default = m.name.clone();
    out
}

/* ---- Asking ---- */

/// Why a request got no answer for now: rate limited, overloaded, unreachable. A fallback is
/// tried after it, and the worker waits a moment.
#[derive(Debug)]
struct Busy(String);

impl std::fmt::Display for Busy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Busy {}

/// Whether an error is one a provider gave for now (`Busy`).
pub fn is_busy(e: &anyhow::Error) -> bool {
    e.downcast_ref::<Busy>().is_some()
}

/// Asks `decider` for a feature: its first model, then each it may go on to while the one before
/// fails for now. The answer is in Jev's shape (`Adapter::answer`), whoever gave it, with the
/// `provider` and decision model's `decider` beside its `model`; its tokens go in the ledger by
/// the feature that asked (`ledger::note_jev`). A request a provider refused says no usage and
/// isn't kept.
pub fn ask(feature: Feature, decider: &Decider, body: &Value) -> Result<Value> {
    ask_while(feature, decider, body, || true)
}

/// `ask`, going on to a fallback only while `ok` says the settings it was asked under stand.
pub fn ask_while(feature: Feature, decider: &Decider, body: &Value, ok: impl Fn() -> bool) -> Result<Value> {
    first_answer(decider, &ok, |m| ask_one(feature, m, body, &ok))
}

/// The first answer `ask` gets of the decider's models in order, going on only past one that
/// failed for now, and only while `ok`; the last such failure when every one did.
fn first_answer(decider: &Decider, ok: &dyn Fn() -> bool, ask: impl Fn(&DecisionModelCfg) -> Result<Value>) -> Result<Value> {
    let mut busy = None;
    for (i, m) in decider.models.iter().enumerate() {
        if i > 0 && !ok() {
            break;
        }
        match ask(m) {
            Err(e) if is_busy(&e) => busy = Some(e),
            done => return done,
        }
    }
    Err(busy.unwrap_or_else(|| anyhow!("There's no decision model to ask.")))
}

/// Features a person waits on as they type: each request goes as two copies at once and the first
/// answer is taken. One request's time varies at every provider, and the slow ones are the waits
/// you notice: Gemini Decision 2, asked the same 6,400-token quick panel request one at a time,
/// answered in 520 to 1,480 ms (p50 760, p90 1,090); the first of two copies sent together in
/// 380 to 1,020 (p50 710, p90 900), 2026-12-17. The second copy is paid for too, so its tokens go
/// in the ledger as it answers. Not with images, which take longer to send.
const SENT_TWICE: [Feature; 1] = [Feature::QuickPanel];

fn ask_one(feature: Feature, m: &DecisionModelCfg, body: &Value, ok: &dyn Fn() -> bool) -> Result<Value> {
    let a = adapter(&m.provider).ok_or_else(|| anyhow!("Decision model {} names a provider Codealong doesn't know, {:?}.", m.name, m.provider))?;
    let key = api_key(a).ok_or_else(|| anyhow!("There's no {} API key yet. Add it in Settings › Decisions.", a.word()))?;
    let images = crate::jev::has_images(body);
    let request = a.request(&m.model, body);
    let (mut status, mut reply) = if SENT_TWICE.contains(&feature) && !images {
        let (key, model) = (key.clone(), m.model.clone());
        first_of_two(move || post(a, &key, &request, false), move |late| {
            // A reply that doesn't read is left out of the ledger, as the taken one's would be.
            if let Ok(response) = reply_of(a, &model, "200", &late) {
                crate::ledger::note_jev(used(feature, a, &model, &response, crate::util::now_ms()));
            }
        })?
    } else {
        post(a, &key, &request, images)?
    };
    // Images fail a whole request a provider won't take them in (400, or 413 for size): asked
    // again without them, the question is answered from the words.
    if images && matches!(status.as_str(), "400" | "413") && ok() {
        let plain = crate::jev::without_images(body);
        (status, reply) = post(a, &key, &a.request(&m.model, &plain), false)?;
    }
    let mut response = reply_of(a, &m.model, &status, &reply)?;
    with_sole_answers(body, &mut response);
    response["provider"] = json!(a.id());
    response["decider"] = json!(m.name);
    crate::ledger::note_jev(used(feature, a, &m.model, &response, crate::util::now_ms()));
    Ok(response)
}

/// What an answer says its request used, for the ledger. The model is the one that answered, or
/// the one asked for when the reply doesn't say.
fn used(feature: Feature, a: &dyn Adapter, model: &str, response: &Value, at: i64) -> crate::ledger::JevUse {
    let usage = &response["usage"];
    let n = |k: &str| usage[k].as_u64().unwrap_or(0);
    crate::ledger::JevUse {
        at,
        feature: feature.name().to_string(),
        provider: a.id().to_string(),
        model: response["model"].as_str().filter(|m| !m.is_empty()).unwrap_or(model).to_string(),
        tokens: Tokens { input: n("input_tokens"), cached: n("cached_tokens"), cache_write: n("cache_write_tokens"), output: n("output_tokens") },
    }
}

/// What a request with `tokens` costs at a provider's prices; nothing for a provider Codealong
/// doesn't know.
pub fn cost(provider: &str, tokens: &Tokens) -> f64 {
    adapter(provider).map_or(0.0, |a| a.cost(tokens))
}

/// One small call, for Settings' Test button: proves the provider's key and the model, and says
/// how fast.
pub fn check(provider: &str, model: &str) -> Result<String> {
    let a = adapter(provider).ok_or_else(|| anyhow!("Codealong doesn't know the provider {provider:?}."))?;
    let m = DecisionModelCfg { name: format!("{}:{}", a.id(), model.trim()), provider: a.id().into(), model: model.trim().into(), fallback: None };
    let started = Instant::now();
    let body = crate::jev::body(model, json!("Fix the flaky login test"), json!({ "task": { "type": "noul", "instructions": "Does this ask for a change to code?" } }));
    let v = ask(Feature::Test, &Decider { models: vec![m] }, &body)?;
    Ok(format!("{} answered in {} ms.", v["model"].as_str().unwrap_or(model), started.elapsed().as_millis()))
}

/* ---- In the background ---- */

/// A request for the worker, and what its answer is for: the id comes back with it. `fill`
/// finishes the body on the worker's thread just before it's sent, for state that takes a slow
/// read (a harness's pending call, over HTTP for OpenCode): the engine's thread never waits on it.
pub struct Job {
    pub id: String,
    pub feature: Feature,
    pub decider: Decider,
    /// The settings' `fingerprint` it was asked under: a change to which model may read what,
    /// made while it waited its turn, keeps it from being sent.
    pub fingerprint: u64,
    pub body: Value,
    pub fill: Option<Box<dyn FnOnce(&mut Value) + Send>>,
}

/// A thread that asks one request at a time and hands each answer to `done`. The engine sends
/// it jobs and hears back through its own channel, so a slow answer never holds up a board.
pub fn worker(done: impl Fn(String, std::result::Result<Value, String>) + Send + 'static) -> Sender<Job> {
    let (tx, rx) = channel::<Job>();
    std::thread::Builder::new()
        .name("decisions".into())
        .spawn(move || {
            for mut job in rx {
                let changed = || Err("The settings changed since this was asked, so it wasn't sent: it's asked again as they stand.".to_string());
                if !still(job.fingerprint) {
                    done(job.id, changed());
                    continue;
                }
                if let Some(fill) = job.fill.take() {
                    fill(&mut job.body);
                    // The fill can take a while (OpenCode's pending call, over HTTP).
                    if !still(job.fingerprint) {
                        done(job.id, changed());
                        continue;
                    }
                }
                let then = job.fingerprint;
                let answer = ask_while(job.feature, &job.decider, &job.body, || still(then));
                // Rate limited or overloaded everywhere it may go: wait a moment before the next.
                if answer.as_ref().err().is_some_and(is_busy) {
                    std::thread::sleep(Duration::from_secs(5));
                }
                done(job.id, answer.map_err(|e| format!("{e:#}")));
            }
        })
        .expect("spawning the decisions thread");
    tx
}

/* ---- The request ---- */

/// Requests go from a runtime of their own over connections kept open between them, so one
/// asked soon after another skips connecting: Gemini's first byte came 30 to 40 ms after a
/// request on a connection already open, and 100 to 160 ms after one on a new connection, most of
/// that TLS (2026-12-17). HTTP/1.1, so the two copies of a quick panel request (`first_of_two`)
/// go on connections of their own, as they did when they were measured. The key and the body
/// never leave the process.
struct Http {
    runtime: tokio::runtime::Runtime,
    client: reqwest::Client,
}

/// How long a connection is kept with nothing sent on it.
const KEEP_OPEN: Duration = Duration::from_secs(5 * 60);

/// The runtime and client every request goes through, made with the first.
fn http() -> Result<&'static Http> {
    static HTTP: std::sync::OnceLock<std::result::Result<Http, String>> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| {
        // reqwest's rustls comes without a crypto provider here, and iroh names its own wherever
        // it connects: iroh's (ring, with post-quantum key exchange) is the process's, unless
        // something installed another first.
        let _ = std::sync::Arc::unwrap_or_clone(iroh::tls::default_provider()).install_default();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("decisions-http")
            // What it carries is mostly what a person waits on: the quick panel's answer.
            .on_thread_start(crate::os::system::user_initiated_thread)
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        let client = reqwest::Client::builder()
            .http1_only()
            // As curl without `-L`: a redirect is the provider's answer, never followed, so the
            // key and the text go only to its endpoint.
            .redirect(reqwest::redirect::Policy::none())
            .pool_idle_timeout(KEEP_OPEN)
            .user_agent(format!("codealong/{}", crate::APP_VERSION))
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Http { runtime, client })
    })
    .as_ref()
    .map_err(|e| anyhow!("Couldn't set up requests to decision models: {e}"))
}

/// Sends a request: the HTTP status and the reply. Images take longer to send, so they get
/// longer.
fn post(a: &dyn Adapter, key: &str, request: &Value, images: bool) -> Result<(String, String)> {
    if key.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        bail!("The {} API key has characters a key can't have. Paste it again in Settings › Decisions.", a.word());
    }
    let timeout = Duration::from_secs(if images { 40 } else { 15 });
    send(a.endpoint(), headers_of(a, key, images), request.to_string(), timeout).map_err(|e| Busy(format!("Couldn't reach {}: {}", a.word(), e.chars().take(160).collect::<String>())).into())
}

/// The adapter's headers for a request, by name and value.
fn headers_of(a: &dyn Adapter, key: &str, images: bool) -> Vec<(String, String)> {
    a.headers(key, images).into_iter().filter_map(|h| h.split_once(": ").map(|(name, value)| (name.to_string(), value.to_string()))).collect()
}

/// POSTs a JSON body to `url` over a connection kept open (`http`): the status and the reply,
/// or why there's none.
fn send(url: &str, headers: Vec<(String, String)>, body: String, timeout: Duration) -> std::result::Result<(String, String), String> {
    let http = http().map_err(|e| e.to_string())?;
    let mut request = http.client.post(url).timeout(timeout).header("Content-Type", "application/json").header("Accept", "application/json").body(body);
    for (name, value) in headers {
        request = request.header(name, value);
    }
    let (tx, rx) = channel();
    // Waited for on a channel, not with `block_on`, so it can be asked from any thread, one of
    // another runtime's too.
    http.runtime.spawn(async move {
        let reply = async {
            let r = request.send().await?;
            let status = r.status().as_u16().to_string();
            Ok::<_, reqwest::Error>((status, r.text().await?))
        };
        let _ = tx.send(reply.await.map_err(|e| format!("{:#}", anyhow::Error::from(e))));
    });
    rx.recv().map_err(|_| "the request ended without a reply".to_string())?
}

/// Sends a request as two copies at once (`send`, each on a thread of its own) and gives back
/// the first that answered 200, or when neither did, the first answer or failure. A copy that
/// answers 200 after the other was taken goes to `late`. A copy whose thread panicked or couldn't
/// start says so as a failure, so the other can still answer.
fn first_of_two<S, L>(send: S, late: L) -> Result<(String, String)>
where
    S: Fn() -> Result<(String, String)> + Send + Sync + 'static,
    L: Fn(String) + Send + Sync + 'static,
{
    let (send, late) = (std::sync::Arc::new(send), std::sync::Arc::new(late));
    let taken = std::sync::Arc::new(Mutex::new(false));
    let (tx, rx) = channel();
    for _ in 0..2 {
        let (send, late, taken, tx) = (send.clone(), late.clone(), taken.clone(), tx.clone());
        crate::throttle::background("decisions-copy", move || send(), move |sent| {
            let sent = sent.unwrap_or_else(|| Err(anyhow!("A copy of the request ended without an answer.")));
            let answered = matches!(&sent, Ok((status, _)) if status == "200");
            let mut taken = taken.lock().unwrap_or_else(|e| e.into_inner());
            if answered && *taken {
                drop(taken);
                if let Ok((_, reply)) = sent {
                    late(reply);
                }
                return;
            }
            *taken |= answered;
            // Gone once an answer was taken: a failure after it has nothing to say.
            let _ = tx.send(sent);
        });
    }
    drop(tx);
    let first = rx.recv().map_err(|_| anyhow!("Neither copy of the request came back."))?;
    if matches!(&first, Ok((status, _)) if status == "200") {
        return first;
    }
    match rx.recv() {
        Ok(second) if matches!(&second, Ok((status, _)) if status == "200") => second,
        _ => first,
    }
}

/// What a reply says: the answer in Jev's shape, or why there's none. Every provider's error
/// body names its message as `detail` (TypeSafe's, `{error_type, message}` on a 400) or `error`
/// (`{message, …}`).
fn reply_of(a: &dyn Adapter, model: &str, status: &str, reply: &str) -> Result<Value> {
    let who = a.word();
    let detail = || -> String {
        serde_json::from_str::<Value>(reply)
            .ok()
            .and_then(|v| v.get("detail").or_else(|| v.get("error")).or_else(|| v.get("message")).cloned())
            .map(|d| match d.get("message").unwrap_or(&d) {
                Value::String(s) => s.clone(),
                d => d.to_string(),
            })
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect()
    };
    match status {
        "200" => {
            let v: Value = serde_json::from_str(reply).map_err(|_| anyhow!("{who} sent an answer Codealong can't read."))?;
            a.answer(model, v)
        }
        "401" | "403" => {
            forget_key(a);
            if let Ok(mut r) = REJECTED.lock() {
                r.insert(a.id());
            }
            bail!("{who} didn't accept the API key. Check it in Settings › Decisions.")
        }
        "400" | "404" | "422" => bail!("{who} couldn't take the request: {}", detail()),
        "413" => bail!("{who} couldn't take a request that big."),
        "429" => Err(Busy(format!("{who} is rate limiting; try again in a moment. {}", detail()).trim_end().to_string()).into()),
        s if s.starts_with('5') => Err(Busy(format!("{who} is overloaded (HTTP {s}); try again in a moment.")).into()),
        other => bail!("{who} answered HTTP {other}. {}", detail()),
    }
}

/// A choice with one option has its answer whatever the model: OpenAI and Gemini take a choice
/// of two options at least, so their adapters leave one out (`asks`), and its answer is that
/// option, sure, as Jev gives it (the quick panel's `duplicate` with no session running, a todo's
/// link with none open).
fn with_sole_answers(body: &Value, response: &mut Value) {
    for (id, q) in body["questions"].as_object().into_iter().flatten() {
        let Some(only) = q["criteria"].as_object().filter(|c| q["type"] == "choice" && c.len() == 1).and_then(|c| c.keys().next()) else { continue };
        if response["answers"].get(id).is_none() {
            response["answers"][id] = json!({ "type": "choice", "choice": only, "probabilities": { only.clone(): 1.0 } });
        }
    }
}

/// Whether a question of Jev's is one a provider that takes a choice of two options at least
/// can be asked (`with_sole_answers`).
fn asks(q: &Value) -> bool {
    q["type"] != "choice" || q["criteria"].as_object().is_some_and(|c| c.len() >= 2)
}

/// A question's instructions, or an option's description, as text: a string as it is, a card (an
/// object, as prasks.rs puts a comment in its instructions) as its JSON, nothing as nothing.
fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/* ---- Images, for the providers that take them as parts ---- */

/// A piece of what goes to a model with its images in place: text, or an image (its format,
/// `png` or `jpg`, and its bytes in base64).
#[derive(Debug, Clone, PartialEq)]
enum Piece {
    Text(String),
    Image { format: String, data: String },
}

/// `text` cut where it names one of `assets` (jev.rs `Images`), each name an image in its
/// place. Text with none of them is one piece.
fn pieces(text: &str, assets: &Map<String, Value>) -> Vec<Piece> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((at, key)) = assets.keys().filter_map(|k| rest.find(k.as_str()).map(|i| (i, k))).min_by_key(|(i, _)| *i) {
        if at > 0 {
            out.push(Piece::Text(rest[..at].to_string()));
        }
        let a = &assets[key];
        out.push(Piece::Image { format: a["format"].as_str().unwrap_or("png").to_string(), data: a["data_base64"].as_str().unwrap_or_default().to_string() });
        rest = &rest[at + key.len()..];
    }
    if !rest.is_empty() || out.is_empty() {
        out.push(Piece::Text(rest.to_string()));
    }
    out
}

/// An image's media type by the format Jev's asset names.
fn mime(format: &str) -> &'static str {
    if format == "jpg" {
        "image/jpeg"
    } else {
        "image/png"
    }
}

/* ---- The keys ---- */

static KEYS: Mutex<Vec<(&'static str, Instant, String)>> = Mutex::new(Vec::new());
/// Providers that turned down the key they were asked with, until another is saved: what reads
/// in the background passes over their prompts (`usable_key`) rather than asking again and again.
static REJECTED: Mutex<std::collections::BTreeSet<&'static str>> = Mutex::new(std::collections::BTreeSet::new());

/// Whether there's a key for a provider that it hasn't turned down.
pub fn usable_key(provider: &str) -> bool {
    has_key(provider) && !REJECTED.lock().is_ok_and(|r| r.contains(provider.trim()))
}

fn forget_key(a: &dyn Adapter) {
    if let Ok(mut k) = KEYS.lock() {
        k.retain(|(p, _, _)| *p != a.id());
    }
}

/// A provider's API key: the keychain's, else its environment variable.
fn api_key(a: &dyn Adapter) -> Option<String> {
    if let Some(key) = KEYS.lock().ok().and_then(|k| k.iter().find(|(p, at, _)| *p == a.id() && at.elapsed() < KEY_FOR).map(|k| k.2.clone())) {
        return Some(key);
    }
    let key = crate::os::secrets::read(a.keychain_service()).or_else(|| std::env::var(a.key_env()).ok().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))?;
    if let Ok(mut k) = KEYS.lock() {
        k.retain(|(p, _, _)| *p != a.id());
        k.push((a.id(), Instant::now(), key.clone()));
    }
    Some(key)
}

fn adapter_or_err(provider: &str) -> Result<&'static dyn Adapter> {
    adapter(provider).ok_or_else(|| anyhow!("Codealong doesn't know the provider {provider:?}."))
}

/// Whether there's a key for a provider, without reading it.
pub fn has_key(provider: &str) -> bool {
    adapter(provider).is_some_and(|a| crate::os::secrets::has(a.keychain_service()) || std::env::var(a.key_env()).is_ok_and(|k| !k.trim().is_empty()))
}

/// Whether any model `cfg` may ask has a key: what turns the background features' asking on.
pub fn any_key(cfg: &Config) -> bool {
    models(cfg).iter().any(|m| has_key(&m.provider))
}

/// Saves a provider's key in the keychain, replacing one that's there. The command goes to
/// `security` on stdin, so the key never shows in the process list.
pub fn save_key(provider: &str, key: &str) -> Result<()> {
    let a = adapter_or_err(provider)?;
    let key = key.trim();
    if key.is_empty() || key.chars().any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\') {
        bail!("That doesn't look like an API key.");
    }
    let saved = crate::os::secrets::save(a.keychain_service(), key);
    forget_key(a);
    if let Ok(mut r) = REJECTED.lock() {
        r.remove(a.id());
    }
    if saved.is_err() || !has_key(provider) {
        bail!("The keychain didn't take the key.");
    }
    Ok(())
}

pub fn delete_key(provider: &str) -> Result<()> {
    let a = adapter_or_err(provider)?;
    crate::os::secrets::delete(a.keychain_service());
    forget_key(a);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{GroupMemberCfg, ProjectCfg, RoutingGroupCfg};

    fn model(name: &str, provider: &str, fallback: Option<&str>) -> DecisionModelCfg {
        DecisionModelCfg { name: name.into(), provider: provider.into(), model: format!("{name}-1"), fallback: fallback.map(String::from) }
    }

    /// Jev the default, falling back to Sol; Luna chosen by atlas; kestrel's text kept from all;
    /// a boundary group of claude-work that names nothing (so Jev).
    fn cfg() -> Config {
        let mut cfg = Config::default();
        cfg.decisions.models = vec![model("jev", "typesafe", Some("sol")), model("luna", "openai", Some("jev")), model("sol", "gemini", None)];
        let project = |name: &str, decisions: Option<&str>| ProjectCfg { name: name.into(), repos: vec![], folders: vec![], chrome_profile: None, default: None, decisions: decisions.map(String::from), routing_prompt: None, icon: None, env: Default::default(), archive: None };
        cfg.projects = vec![project("atlas", Some("luna")), project("kestrel", Some("none")), project("northwind", None), project("harbor", Some("jev"))];
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "work".into(), accounts: vec!["claude-work".into()], ..Default::default() }];
        cfg.routing.groups = vec![RoutingGroupCfg { name: "work".into(), members: vec![GroupMemberCfg { account: "claude-work".into(), ..Default::default() }], ..Default::default() }];
        cfg
    }

    fn names(d: Option<Decider>) -> Option<Vec<String>> {
        d.map(|d| d.models.into_iter().map(|m| m.name).collect())
    }

    #[test]
    fn a_project_goes_to_its_model_and_the_rest_to_the_default_with_its_fallbacks() {
        let cfg = cfg();
        assert_eq!(names(for_project(&cfg, Some("atlas"))), Some(vec!["luna".into()]), "chosen: no fallback");
        assert_eq!(names(for_project(&cfg, Some("kestrel"))), None);
        assert_eq!(names(for_project(&cfg, Some("northwind"))), Some(vec!["jev".into(), "sol".into()]));
        assert_eq!(names(for_project(&cfg, Some("harbor"))), Some(vec!["jev".into()]), "Jev chosen is Jev alone");
        assert_eq!(names(for_project(&cfg, None)), Some(vec!["jev".into(), "sol".into()]));
        let mut off = cfg.clone();
        off.decisions.default = "none".into();
        assert_eq!(names(for_project(&off, Some("northwind"))), None);
        assert_eq!(names(for_project(&off, Some("atlas"))), Some(vec!["luna".into()]));
    }

    #[test]
    fn jev_is_there_without_an_entry_on_its_default_model() {
        let cfg = Config::default();
        assert_eq!(model_named(&cfg, "jev"), Some(DecisionModelCfg { name: "jev".into(), provider: "typesafe".into(), model: "jev-preview".into(), fallback: None }));
        assert_eq!(names(for_project(&cfg, Some("anything"))), Some(vec!["jev".into()]));
    }

    #[test]
    fn a_boundary_groups_sessions_go_to_its_model_and_only_where_their_project_agrees() {
        let mut cfg = cfg();
        cfg.decisions.default = "luna".into();
        // A group that names nothing is Jev's, whatever the default, and never falls back.
        assert_eq!(names(for_session(&cfg, "claude-work", Some("northwind"))), Some(vec!["jev".into()]));
        assert_eq!(names(for_session(&cfg, "claude-work", Some("harbor"))), Some(vec!["jev".into()]));
        assert_eq!(names(for_session(&cfg, "claude-work", Some("atlas"))), None, "atlas chose Luna, the group Jev");
        assert_eq!(names(for_session(&cfg, "claude-work", Some("kestrel"))), None);
        cfg.boundaries[0].decisions = Some("sol".into());
        assert_eq!(names(for_session(&cfg, "claude-work", Some("northwind"))), Some(vec!["sol".into()]));
        cfg.boundaries[0].decisions = Some("none".into());
        assert_eq!(names(for_session(&cfg, "claude-work", Some("northwind"))), None);
        // Outside the group, the project's.
        assert_eq!(names(for_session(&cfg, "claude", Some("atlas"))), Some(vec!["luna".into()]));
        assert_eq!(names(for_session(&cfg, "claude", Some("northwind"))), Some(vec!["luna".into(), "jev".into(), "sol".into()]));
    }

    #[test]
    fn a_request_carries_only_text_every_model_it_may_try_may_read() {
        let cfg = cfg();
        let default = for_project(&cfg, Some("northwind")).unwrap();
        let luna = for_project(&cfg, Some("atlas")).unwrap();
        let jev = for_project(&cfg, Some("harbor")).unwrap();
        assert!(luna.carries(Some(&luna)) && default.carries(Some(&default)));
        assert!(!luna.carries(Some(&default)), "the default's text may go to Jev or Sol, not Luna");
        assert!(!default.carries(Some(&luna)));
        assert!(!default.carries(Some(&jev)), "harbor's text may go to Jev alone, and this may fall back to Sol");
        assert!(jev.carries(Some(&default)), "the default's text may go to Jev");
        assert!(!jev.carries(None), "none's text goes nowhere");
    }

    /// What a copy of a request answers: its status and reply.
    fn said(status: &str, reply: &str) -> Result<(String, String)> {
        Ok((status.into(), reply.into()))
    }

    #[test]
    fn of_two_copies_the_first_answer_is_taken_and_the_later_one_is_noted() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        // Whichever copy goes first waits until the other's answer has been taken.
        let (go, gate) = channel::<()>();
        let gate = Mutex::new(gate);
        let copies = AtomicUsize::new(0);
        let (noted, late) = channel::<String>();
        let noted = Mutex::new(noted);
        let got = first_of_two(
            move || {
                if copies.fetch_add(1, Ordering::SeqCst) == 0 {
                    let _ = gate.lock().unwrap().recv();
                    return said("200", "slow");
                }
                said("200", "fast")
            },
            move |reply| noted.lock().unwrap().send(reply).unwrap(),
        )
        .unwrap();
        assert_eq!(got, ("200".to_string(), "fast".to_string()));
        go.send(()).unwrap();
        // A guard against hanging, not a measure: it's paid for, so it goes in the ledger.
        assert_eq!(late.recv_timeout(Duration::from_secs(60)).unwrap(), "slow");
    }

    #[test]
    fn of_two_copies_an_answer_is_taken_over_a_failure_whichever_comes_first() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        for answered_first in [true, false] {
            let copies = AtomicUsize::new(0);
            let got = first_of_two(
                move || {
                    let first = copies.fetch_add(1, Ordering::SeqCst) == 0;
                    if first == answered_first { said("200", "answer") } else { said("529", "overloaded") }
                },
                |_| {},
            )
            .unwrap();
            assert_eq!(got.0, "200", "the answer first: {answered_first}");
        }
        // A copy that panics says so, and the other still answers.
        let copies = AtomicUsize::new(0);
        let got = first_of_two(move || if copies.fetch_add(1, Ordering::SeqCst) == 0 { panic!("a copy that panics") } else { said("200", "answer") }, |_| {});
        assert_eq!(got.unwrap().1, "answer");
        // Neither answered: a failure, for a fallback to be tried after.
        assert_eq!(first_of_two(|| said("429", "slow down"), |_| {}).unwrap().0, "429");
        assert!(first_of_two(|| Err(anyhow!("unreachable")), |_| {}).is_err());
    }

    #[test]
    fn a_fallback_is_asked_only_after_a_failure_for_now() {
        let cfg = cfg();
        let default = for_project(&cfg, None).unwrap();
        let asked = std::cell::RefCell::new(Vec::new());
        let answer = |busy: &'static [&'static str]| {
            asked.borrow_mut().clear();
            first_answer(&default, &|| true, |m| {
                asked.borrow_mut().push(m.name.clone());
                if busy.contains(&m.name.as_str()) {
                    return Err(Busy(format!("{} is rate limiting", m.name)).into());
                }
                Ok(json!({ "decider": m.name }))
            })
        };
        assert_eq!(answer(&[]).unwrap()["decider"], "jev");
        assert_eq!(answer(&["jev"]).unwrap()["decider"], "sol");
        assert_eq!(*asked.borrow(), ["jev", "sol"]);
        let e = answer(&["jev", "sol"]).unwrap_err();
        assert!(is_busy(&e) && e.to_string().contains("sol"), "{e}");
        // A request the model turned down isn't sent elsewhere.
        let refused = first_answer(&default, &|| true, |m| if m.name == "jev" { anyhow::bail!("TypeSafe couldn't take the request") } else { Ok(json!({})) });
        assert!(refused.is_err());
        // A project's choice never falls back.
        let luna = for_project(&cfg, Some("atlas")).unwrap();
        assert!(is_busy(&first_answer(&luna, &|| true, |m| Err(Busy(m.name.clone()).into())).unwrap_err()));
        // Nor once the settings it was asked under changed.
        assert!(is_busy(&first_answer(&default, &|| false, |m| if m.name == "jev" { Err(Busy("jev".into()).into()) } else { Ok(json!({})) }).unwrap_err()));
    }

    #[test]
    fn a_session_off_the_board_goes_where_every_project_would_send_it() {
        let mut cfg = cfg();
        assert_eq!(names(for_session_anywhere(&cfg, "claude")), None, "atlas and northwind differ");
        assert_eq!(names(for_session_anywhere(&cfg, "claude-work")), None, "atlas and the group differ");
        cfg.projects.retain(|p| p.decisions.is_none());
        assert_eq!(names(for_session_anywhere(&cfg, "claude")), Some(vec!["jev".into(), "sol".into()]));
        assert_eq!(names(for_session_anywhere(&cfg, "claude-work")), Some(vec!["jev".into()]));
    }

    #[test]
    fn a_model_tried_by_hand_stands_in_for_the_default_and_no_ones_choice() {
        let cfg = cfg();
        let tried = trying(&cfg, &named(&cfg, "openai:gpt-6-luna").unwrap());
        assert_eq!(names(for_project(&tried, Some("northwind"))), Some(vec!["openai:gpt-6-luna".into()]), "no fallback");
        assert_eq!(names(for_project(&tried, None)), Some(vec!["openai:gpt-6-luna".into()]));
        assert_eq!(names(for_project(&tried, Some("kestrel"))), None, "a project that chose none still has none");
        assert_eq!(names(for_project(&tried, Some("atlas"))), Some(vec!["luna".into()]), "nor another model");
        assert_eq!(names(for_session(&tried, "claude-work", Some("northwind"))), Some(vec!["jev".into()]), "a boundary group's own binds");
    }

    fn session_in(key: &str, account: &str, cwd: &str) -> Session {
        Session { account: account.into(), cwd: cwd.into(), ..crate::fixtures::session(key) }
    }

    fn lane_of(id: &str, project: &str, sessions: Vec<Session>) -> Lane {
        Lane { path: id.into(), project: project.into(), ..crate::fixtures::lane(id, sessions) }
    }

    #[test]
    fn a_sessions_words_go_only_where_every_project_they_may_be_about_lets_them() {
        let cfg = cfg();
        let lanes = vec![
            lane_of("/w/atlas", "atlas", vec![session_in("c:moved", "claude", "/w/kestrel/sub")]),
            lane_of("/w/kestrel", "kestrel", vec![]),
            lane_of("/w/northwind", "northwind", vec![session_in("c:home", "claude", "/w/northwind")]),
            lane_of("/w/harbor", "harbor", vec![]),
        ];
        let at = |key: &str| own_row(&lanes, key).unwrap();
        // Started in kestrel (none) and working in atlas now: what it said in kestrel came along.
        let (l, s) = at("c:moved");
        assert_eq!(projects_of(&cfg, &lanes, l, s), [Some("atlas"), Some("kestrel")]);
        assert_eq!(names(of_session(&cfg, &lanes, l, s)), None);
        let (l, s) = at("c:home");
        assert_eq!(names(of_session(&cfg, &lanes, l, s)), Some(vec!["jev".into(), "sol".into()]));
        // An orchestrator among Codealong's chats: its project's, or for All projects every
        // project's, which differ here.
        let chats = lane_of("/chats", "Elsewhere", vec![]);
        let mut orchestrator = session_in("c:orch", "claude", "/chats/orch");
        orchestrator.orchestrator = Some(crate::model::Orchestrator { schedule: "o".into(), project: Some("atlas".into()), ..Default::default() });
        assert_eq!(names(of_session(&cfg, &lanes, &chats, &orchestrator)), Some(vec!["luna".into()]));
        orchestrator.orchestrator = Some(crate::model::Orchestrator { schedule: "o".into(), project: None, ..Default::default() });
        assert_eq!(names(of_session(&cfg, &lanes, &chats, &orchestrator)), None);
        // A bot that keeps watch over atlas from a kestrel worktree (none) keeps kestrel's word
        // for what it said there; from northwind's, both projects' models must agree.
        let mut watching = session_in("c:watch", "claude", "/w/kestrel");
        watching.orchestrator = Some(crate::model::Orchestrator { schedule: "o".into(), project: Some("atlas".into()), ..Default::default() });
        assert_eq!(projects_of(&cfg, &lanes, &lanes[1], &watching), [Some("atlas"), Some("kestrel")]);
        assert_eq!(names(of_session(&cfg, &lanes, &lanes[1], &watching)), None);
        // A bot's session among the chats that kept watch over kestrel (none), its watch since
        // moved to atlas or gone: what it said of kestrel stays under kestrel's word.
        let watched = |w: Vec<Option<&str>>| w.into_iter().map(|w| w.map(str::to_string)).collect::<Vec<_>>();
        let mut moved = session_in("c:moved-watch", "claude", "/chats/w");
        moved.orchestrator = Some(crate::model::Orchestrator { schedule: "o".into(), project: Some("atlas".into()), ..Default::default() });
        moved.watched = watched(vec![Some("kestrel"), Some("atlas")]);
        assert_eq!(projects_of(&cfg, &lanes, &chats, &moved), [Some("atlas"), Some("kestrel")]);
        assert_eq!(names(of_session(&cfg, &lanes, &chats, &moved)), None);
        // Its watch gone, or its bot deleted too: it isn't a plain chat.
        let gone = Session { watched: watched(vec![Some("kestrel")]), ..session_in("c:gone-watch", "claude", "/chats/g") };
        assert_eq!(names(of_session(&cfg, &lanes, &chats, &gone)), None, "its watch gone, it isn't a plain chat");
        let all = Session { watched: watched(vec![None]), ..session_in("c:all-watch", "claude", "/chats/a") };
        assert_eq!(projects_of(&cfg, &lanes, &chats, &all), every_project(&cfg), "All projects' watch: every project's");
        // An earlier thread of one, which no schedule marks, goes as All projects'.
        let earlier = Session { first_prompt: Some("/codealong:orchestrate".into()), ..session_in("c:old", "claude", "/chats/old") };
        assert_eq!(names(of_session(&cfg, &lanes, &lanes[2], &earlier)), None);
        // A visitor's row says nothing of where a session's words belong.
        let visiting = vec![lane_of("/w/harbor", "harbor", vec![Session { visitor: Some("/w/atlas".into()), ..session_in("c:v", "claude", "/w/atlas") }])];
        assert!(own_row(&visiting, "c:v").is_none() && session_projects(&cfg, &visiting, "c:v").is_none());
    }

    #[test]
    fn a_todo_goes_where_its_project_and_its_worktrees_agree() {
        let cfg = cfg();
        let lanes = vec![lane_of("/w/kestrel", "kestrel", vec![]), lane_of("/w/northwind", "northwind", vec![])];
        let todo = |project: &str, worktrees: &[&str]| -> crate::todos::Todo { serde_json::from_value(json!({ "id": "t1", "title": "Export", "project": project, "worktrees": worktrees })).unwrap() };
        assert_eq!(names(for_todo(&cfg, &lanes, &todo("northwind", &["/w/northwind"]))), Some(vec!["jev".into(), "sol".into()]));
        // Written under a project since renamed: its worktree is still the opted-out project's.
        assert_eq!(names(for_todo(&cfg, &lanes, &todo("Old name", &["/w/kestrel"]))), None);
        assert_eq!(names(for_todo(&cfg, &lanes, &todo("", &[]))), Some(vec!["jev".into(), "sol".into()]), "in no project: the default");
    }

    #[test]
    fn a_start_goes_where_every_account_it_may_land_on_agrees() {
        let mut cfg = cfg();
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        cfg.accounts = vec![account("claude"), account("claude-work")];
        cfg.routing.groups.push(RoutingGroupCfg { name: "both".into(), members: vec![GroupMemberCfg { account: "claude".into(), ..Default::default() }, GroupMemberCfg { account: "claude-work".into(), ..Default::default() }], ..Default::default() });
        assert_eq!(names(for_start(&cfg, "claude", &[Some("northwind")])), Some(vec!["jev".into(), "sol".into()]));
        assert_eq!(names(for_start(&cfg, "claude-work", &[Some("northwind")])), Some(vec!["jev".into()]));
        assert_eq!(names(for_start(&cfg, "both", &[Some("northwind")])), None, "it may land in the boundary or out of it");
        assert_eq!(names(for_start(&cfg, "work", &[Some("harbor")])), Some(vec!["jev".into()]), "a boundary group's own name");
        assert_eq!(names(for_start(&cfg, "", &[Some("northwind")])), None, "Auto may land on either");
        assert_eq!(names(for_start(&cfg, "", &[Some("harbor")])), Some(vec!["jev".into()]), "where both give the same");
        assert_eq!(names(for_start(&cfg, "auto", &[Some("northwind")])), None, "`auto` is Auto");
        assert_eq!(names(for_start(&cfg, "claude", &[Some("harbor"), Some("atlas")])), None, "two projects that differ");
    }

    #[test]
    fn a_hand_written_none_or_jev_of_another_provider_is_passed_over() {
        let mut cfg = cfg();
        cfg.decisions.models.push(model("none", "openai", None));
        cfg.decisions.models.retain(|m| m.name != "jev");
        cfg.decisions.models.push(model("jev", "openai", None));
        assert!(model_named(&cfg, "none").is_none());
        assert_eq!(model_named(&cfg, "jev").map(|m| m.provider), Some("typesafe".to_string()));
        assert_eq!(names(for_project(&cfg, Some("kestrel"))), None);
        // A project's name in another case is the project.
        assert_eq!(names(for_project(&cfg, Some("Atlas"))), Some(vec!["luna".into()]));
    }

    #[test]
    fn a_choice_of_one_has_its_answer_and_a_change_of_settings_shows() {
        let body = crate::jev::body("m", json!({}), json!({ "duplicate": { "type": "choice", "criteria": { "none": "No." } }, "action": { "type": "choice", "criteria": { "a": "", "b": "" } } }));
        let mut response = json!({ "answers": { "action": { "type": "choice", "probabilities": { "a": 0.6, "b": 0.4 } } } });
        with_sole_answers(&body, &mut response);
        assert_eq!(crate::jev::choice(&response, "duplicate"), vec![("none".to_string(), 1.0)]);
        assert_eq!(crate::jev::choice(&response, "action")[0].0, "a");
        assert!(!asks(&body["questions"]["duplicate"]) && asks(&body["questions"]["action"]));
        let cfg = cfg();
        let mut changed = cfg.clone();
        assert_eq!(fingerprint(&cfg), fingerprint(&changed));
        changed.projects[2].decisions = Some("none".into());
        assert_ne!(fingerprint(&cfg), fingerprint(&changed));
    }

    #[test]
    fn a_model_is_named_by_hand_from_config_or_as_provider_and_model() {
        let cfg = cfg();
        assert_eq!(names(named(&cfg, "luna").ok()), Some(vec!["luna".into()]));
        let d = named(&cfg, "openai:gpt-6-luna").unwrap();
        assert_eq!((d.models[0].provider.as_str(), d.model()), ("openai", "gpt-6-luna"));
        assert!(named(&cfg, "anthropic:claude").is_err() && named(&cfg, "nothing").is_err());
    }

    #[test]
    fn text_is_cut_where_it_names_an_image() {
        let assets: Map<String, Value> = serde_json::from_value(json!({
            "image-aa": { "type": "image", "format": "png", "data_base64": "AAAA" },
            "image-bb": { "type": "image", "format": "jpg", "data_base64": "BBBB" },
        }))
        .unwrap();
        let img = |f: &str, d: &str| Piece::Image { format: f.into(), data: d.into() };
        let text = |t: &str| Piece::Text(t.into());
        assert_eq!(pieces("{\"m\":\"see image-bb and image-aa\"}", &assets), [text("{\"m\":\"see "), img("jpg", "BBBB"), text(" and "), img("png", "AAAA"), text("\"}")]);
        assert_eq!(pieces("image-aa", &assets), [img("png", "AAAA")]);
        assert_eq!(pieces("nothing", &assets), [text("nothing")]);
        assert_eq!(pieces("", &Map::new()), [text("")]);
    }

    #[test]
    fn a_reply_says_why_there_is_no_answer_and_whether_another_model_may_try() {
        let a = adapter("typesafe").unwrap();
        let refused = r#"{"detail":{"error_type":"api_usage_error","message":"Invalid image dimensions."}}"#;
        let e = reply_of(a, "m", "400", refused).unwrap_err();
        assert_eq!((e.to_string().as_str(), is_busy(&e)), ("TypeSafe couldn't take the request: Invalid image dimensions.", false));
        assert_eq!(reply_of(a, "m", "422", r#"{"detail":"bad"}"#).unwrap_err().to_string(), "TypeSafe couldn't take the request: bad");
        for status in ["429", "529", "503", "500"] {
            assert!(is_busy(&reply_of(a, "m", status, "").unwrap_err()), "{status}");
        }
        let openai = adapter("openai").unwrap();
        let e = reply_of(openai, "m", "400", r#"{"error":{"message":"Unknown question type.","type":"invalid_request_error"}}"#).unwrap_err();
        assert_eq!(e.to_string(), "OpenAI couldn't take the request: Unknown question type.");
        assert!(!is_busy(&reply_of(openai, "m", "401", "").unwrap_err()));
    }

    #[test]
    fn a_key_turned_down_is_passed_over_until_another_is_saved() {
        assert!(reply_of(adapter("gemini").unwrap(), "m", "401", "").is_err());
        assert!(REJECTED.lock().unwrap().contains("gemini"));
        assert!(!usable_key("gemini"));
        REJECTED.lock().unwrap().remove("gemini");
    }

    #[test]
    fn each_provider_has_its_key_in_its_own_header() {
        let header = |p: &str, images: bool| headers_of(adapter(p).unwrap(), "k_1", images);
        let pair = |n: &str, v: &str| (n.to_string(), v.to_string());
        assert_eq!(header("typesafe", false), vec![pair("Authorization", "Bearer k_1")]);
        assert_eq!(header("typesafe", true), vec![pair("Authorization", "Bearer k_1"), pair("TypeSafe-Danger-Zone-Images", "true")]);
        assert_eq!(header("gemini", true), vec![pair("x-goog-api-key", "k_1")]);
    }

    /// A stand-in for a provider on this machine: its URL, and a channel that says each
    /// connection it takes. It answers each request on a connection with `answer`'s response,
    /// given the request's Gemini key header and its body.
    fn stand_in(answer: impl Fn(&str, &str) -> String + Send + Sync + 'static) -> (String, std::sync::mpsc::Receiver<()>) {
        use std::io::{BufRead, BufReader, Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/decisions", listener.local_addr().unwrap());
        let (took, connections) = channel::<()>();
        let answer = std::sync::Arc::new(answer);
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = took.send(());
                let answer = answer.clone();
                std::thread::spawn(move || {
                    let mut reader = BufReader::new(stream.try_clone().unwrap());
                    let mut stream = stream;
                    loop {
                        let (mut length, mut key) = (0, String::new());
                        loop {
                            let mut line = String::new();
                            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                                return;
                            }
                            if line == "\r\n" {
                                break;
                            }
                            let (name, value) = line.split_once(':').unwrap_or_default();
                            match name.to_ascii_lowercase().as_str() {
                                "content-length" => length = value.trim().parse().unwrap(),
                                "x-goog-api-key" => key = value.trim().to_string(),
                                _ => {}
                            }
                        }
                        let mut body = vec![0; length];
                        reader.read_exact(&mut body).unwrap();
                        let _ = stream.write_all(answer(&key, &String::from_utf8(body).unwrap()).as_bytes());
                    }
                });
            }
        });
        (url, connections)
    }

    #[test]
    fn requests_go_over_a_connection_kept_open_between_them() {
        let (url, connections) = stand_in(|key, body| {
            let reply = json!({ "key": key, "body": body }).to_string();
            format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{reply}", reply.len())
        });
        let headers = headers_of(adapter("gemini").unwrap(), "g_1", false);
        for n in 0..3 {
            let body = json!({ "n": n }).to_string();
            let (status, reply) = send(&url, headers.clone(), body.clone(), Duration::from_secs(60)).unwrap();
            assert_eq!(status, "200");
            assert_eq!(serde_json::from_str::<Value>(&reply).unwrap(), json!({ "key": "g_1", "body": body }));
        }
        assert!(connections.try_recv().is_ok(), "a connection");
        assert!(connections.try_recv().is_err(), "and only the one: the second and third requests went on it");
    }

    #[test]
    fn a_redirect_is_the_answer_and_the_key_goes_nowhere_else() {
        let (elsewhere, reached) = stand_in(|_, _| "HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}".into());
        let (url, _) = stand_in(move |_, _| format!("HTTP/1.1 307 Temporary Redirect\r\nLocation: {elsewhere}\r\nContent-Length: 0\r\n\r\n"));
        let (status, _) = send(&url, headers_of(adapter("gemini").unwrap(), "g_1", false), "{}".into(), Duration::from_secs(60)).unwrap();
        assert_eq!(status, "307");
        assert!(reached.try_recv().is_err(), "the redirect wasn't followed");
    }

    #[test]
    fn an_answer_says_what_its_request_used() {
        let reply = json!({ "model": "jev-1.14.0", "answers": {}, "usage": { "input_tokens": 281, "output_tokens": 20 } });
        let u = used(Feature::QuickPanel, adapter("typesafe").unwrap(), "jev-preview", &reply, 1_000);
        assert_eq!((u.at, u.feature.as_str(), u.provider.as_str(), u.model.as_str(), u.tokens.input, u.tokens.output), (1_000, "quick_panel", "typesafe", "jev-1.14.0", 281, 20));
        let u = used(Feature::Test, adapter("gemini").unwrap(), "gemini-decision-1", &json!({ "answers": {} }), 1_000);
        assert_eq!((u.feature.as_str(), u.provider.as_str(), u.model.as_str(), u.tokens.input), ("test", "gemini", "gemini-decision-1", 0));
    }
}
