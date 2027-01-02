//! `codealong start`: a session started on a prompt or on todos, as the app's New session starts
//! one (start.rs picks the account, the place and the model), on this Mac or on another of your
//! devices (`--device`), which picks for itself.
//!
//! The file isn't `start.rs` because `start` in cli.rs names the engine's module.

use std::path::Path;

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

use crate::actions::{self, params};
use crate::api;
use crate::model::{Board, Disk, Load, LoadLevel, Origin};
use crate::server::{self, Request};
use crate::start::{self, Place, StartSpec};
use crate::todos::{self, Todo, TodoOp};
use crate::util::{self, now_ms, tilde};

use super::*;

#[derive(Args, Debug)]
pub(super) struct StartArgs {
    /// The todo to start: its title and description become the prompt, and the session is linked to it. Give it more than once to start several todos in one session, on one prompt that has each of them.
    #[arg(long, conflicts_with_all = ["prompt", "prompt_file"])]
    pub(super) todo: Vec<String>,
    /// The prompt, when not starting a todo. Or --prompt-file.
    #[arg(long, allow_hyphen_values = true)]
    pub(super) prompt: Option<String>,
    /// Read the prompt from a file, or from stdin with `-`: for a long one, or one whose words a guard on your commands would refuse (an isolated Claude Code worktree turns down a command that names git).
    #[arg(long, value_name = "FILE", conflicts_with = "prompt")]
    pub(super) prompt_file: Option<String>,
    /// Start it on a todo whose primary session is running, and make the new session the primary one. Without it, a session running this command that isn't that one is turned down; one started from a terminal works alongside it.
    #[arg(long, conflicts_with_all = ["prompt", "prompt_file"])]
    pub(super) take: bool,
    /// The account or routing group to run it on. `auto` picks as the quick panel does: from `[routing] auto` when set, else an account of the first account's harness with room under its `usage_cap`, and among those the one whose weekly limit resets soonest.
    #[arg(long, default_value = "auto")]
    pub(super) account: String,
    /// The worktree to run in: a path, or `.` (the default). With --device, a folder on that device, where a path under your home here is the same path under its home, and `.` is this repo's main checkout there. Where Codealong picks the machine for a fresh worktree, the path of a GitHub repo's main checkout here is that repo's main checkout there, wherever that is. With --in naming `[apps.session_target]`, any existing local worktree or folder.
    #[arg(long, default_value = ".")]
    pub(super) worktree: String,
    /// With --helper, auto picks a machine for a chat or a fresh worktree, of this repo or of the one whose main checkout --worktree names. Existing worktrees stay here. A bot uses its helper setting when omitted.
    /// Start it on another of your machines, by name or short id (`codealong devices` lists them), which needs remote control on there. That machine picks the worktree, account, model and place as `codealong start` run there would, from its own folders, accounts and settings; the session it starts is listed here as one of that device's. What this prints names it (`device`, left out for this machine), and says why (`why`) where Codealong picked it.
    #[arg(long, conflicts_with_all = ["todo", "take"])]
    pub(super) device: Option<String>,
    /// Start in a fresh git worktree (via the harness's `--worktree` flag when it has one, else Codealong creates it in `.codealong/worktrees/`).
    #[arg(long)]
    pub(super) new_worktree: bool,
    /// Start it in no project: in a new folder of its own among Codealong's chats, for a question that belongs to none of your repos. The board lists it under Chats.
    #[arg(long, conflicts_with_all = ["worktree", "new_worktree"])]
    pub(super) chat: bool,
    /// Where it runs: terminal, background, claude-app, codex-app, codealong, or the app configured under `[apps.session_target]` (by its name or lowercase hyphenated slug, such as `atlas-desktop` for "Atlas Desktop"). Without it, where the account's `start` setting says (Make default in the quick panel sets it), else in Codealong, or in a terminal for Cursor and where the account's adapter isn't installed (the Codex app for `~/.codex`). Starting in `[apps.session_target]` is user-only (refused from inside an agent session), takes an existing local worktree or folder with `--prompt` or `--prompt-file` on one of the target's accounts (`--account`, `--model`, `--effort`), waits while the app asks for confirmation, and returns no Codealong session key.
    #[arg(long = "in", value_name = "PLACE")]
    pub(super) place: Option<String>,
    /// A model for a terminal, background, Codealong or `[apps.session_target]` start: fable, opus, sonnet, haiku, or a full name.
    #[arg(long)]
    pub(super) model: Option<String>,
    /// How hard the agent thinks (Claude Code, Codex); without it, the account's `effort` setting, else `[harnesses.<harness>] effort`, else the harness's own default, which is your user's choice: leave it out unless they named a level. xhigh is what Claude Code's picker calls Extra.
    #[arg(long, value_parser = clap::builder::PossibleValuesParser::new(start::effort_levels()))]
    pub(super) effort: Option<String>,
    /// Start it as a helper of the session running this command: work for that session's agent, not for your user (a review, a check, a second opinion on another account or model, a part of a piece of work it coordinates, in a worktree of its own). Its finished turns don't wait on your user: the app lists it under this session, out of their lists and queues, and shows it to them only when it needs them (a call to allow, a question, an error). Without --in it runs out of sight: Claude Code's background service, else in Codealong, else in Codealong's tmux with no window (a terminal behind their windows without tmux). `session wait <key>` waits for its turn to end and prints its reply; `session done <key>` once you have what you need from it.
    #[arg(long, conflicts_with_all = ["todo", "take"])]
    pub(super) helper: bool,
    /// With --helper: this session is sent a message when the helper's turn ends, or when it waits on your user, saying so and how to read its reply (`session wait <key>`), so you can end your turn meanwhile, and once if its session hasn't shown up ten minutes after it started (its start likely failed). It's sent while this session runs and isn't itself waiting on your user; if this session has stopped meanwhile (Claude Code retires an idle background job after an hour), Codealong resumes it out of sight for an ended turn, a start that never showed up, or a usage limit on another account (`[sessions] resume_for_sessions_it_started` or `resume_for_any_session`). Without it, wait for the helper with `session wait`.
    #[arg(long, requires = "helper")]
    pub(super) report: bool,
    /// Keep it apart from your other sessions: their agents aren't shown it and it isn't shown them, by the `codealong` command, and it's asked not to look for what they did (nor they for it). What it starts, its helpers included, is in it with it. You see it as any other session. Best effort: nothing stops an agent reading the harnesses' own records. What an incognito session starts is incognito without this.
    #[arg(long, conflicts_with_all = ["helper", "device"])]
    pub(super) incognito: bool,
    /// Print what the start would do (the command and environment, or the link) without starting anything. With --device, where that device would start it and on what; where Codealong picks the machine, which one and why.
    #[arg(long)]
    pub(super) dry_run: bool,
}


// ---- start ----

pub(super) fn place_of(p: PlaceArg) -> Place {
    match p {
        PlaceArg::Terminal => Place::Terminal,
        PlaceArg::Background => Place::Background,
        PlaceArg::ClaudeApp => Place::ClaudeApp,
        PlaceArg::CodexApp => Place::CodexApp,
        PlaceArg::Codealong => Place::Codealong,
    }
}

#[derive(Debug)]
enum Destination {
    BuiltIn(Option<Place>),
    Target(crate::config::SessionTargetCfg),
}

fn resolve_destination(c: &mut Client, raw: Option<&str>) -> Result<Destination> {
    let Some(raw) = raw else { return Ok(Destination::BuiltIn(None)) };
    let trimmed = raw.trim();
    if let Some(p) = Place::from_word(&trimmed.to_ascii_lowercase()) {
        return Ok(Destination::BuiltIn(Some(p)));
    }
    let cfg = c.cfg()?;
    if let Some(target) = cfg.apps.session_target.as_ref().filter(|t| crate::session_target::matches(t, trimmed)) {
        return Ok(Destination::Target(target.clone()));
    }
    match cfg.apps.session_target.as_ref().filter(|t| !t.name.trim().is_empty()) {
        Some(target) => {
            let slug = crate::session_target::slug(&target.name);
            let hint = if slug.is_empty() || slug.eq_ignore_ascii_case(target.name.trim()) {
                format!("{:?}", target.name.trim())
            } else {
                format!("{slug} ({:?})", target.name.trim())
            };
            bail!("Unknown place {raw:?}: use terminal, background, claude-app, codex-app, codealong, or {hint}.");
        }
        None => bail!("Unknown place {raw:?}: use terminal, background, claude-app, codex-app or codealong (or configure [apps.session_target])."),
    }
}

pub(super) fn start_cmd(c: &mut Client, a: &StartArgs, json: bool) -> Result<()> {
    let place = match resolve_destination(c, a.place.as_deref())? {
        Destination::BuiltIn(p) => p,
        Destination::Target(target) => return start_in_target(c, a, &target, json),
    };
    let given = read_text(a.prompt.clone(), a.prompt_file.clone())?;
    let mut why = None;
    if a.helper {
        let placed = helper_pick(c, a, place)?;
        if let Some(there) = placed.there {
            return launch_there(c, a, given, there, placed.why, json);
        }
        why = placed.why;
    } else if let Some(device) = &a.device {
        let there = remote_pick(c, a, device, None, place)?;
        return launch_there(c, a, given, there, None, json);
    }
    // Codealong's chats are a lane like any other, by their folder, which start.rs gives a chat
    // of its own.
    let lane_id = if a.chat { crate::config::chats_dir().to_string_lossy().into_owned() } else { resolve_worktree(c, &a.worktree)? };
    // Run by an agent, the new session was started by that agent's.
    let from = find_me(c)?.0;
    orchestrator_guard(c, api::START)?;
    if a.helper && from.is_none() {
        bail!("--helper starts a helper of the session running this command, and this command isn't running in one. Start it without --helper: it's then a session of your own.");
    }
    // The todos whose primary session runs, which --take takes them from.
    let mut taken: Vec<(String, todos::Primary)> = Vec::new();
    let (prompt, todo_ids) = match (a.todo.as_slice(), given) {
        ([], Some(p)) => (p, Vec::new()),
        ([], None) => bail!("Give --todo, --prompt or --prompt-file."),
        (given, _) => {
            let store = c.todos()?;
            let mut ids: Vec<String> = Vec::new();
            for id in given {
                let id = resolve_todo(&store, id)?;
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            let ts: Vec<&Todo> = ids.iter().filter_map(|id| store.todos.iter().find(|t| &t.id == id)).collect();
            // A session that's a todo's primary one starts others to work alongside it; any other
            // agent's start would be a second one doing the same work.
            let mut turned_down = Vec::new();
            for t in &ts {
                let Some(p) = primary_elsewhere(c, t, from.as_deref())? else { continue };
                let who = session_words(c, &p.session);
                match (a.take, &from) {
                    (true, _) => taken.push((t.id.clone(), p)),
                    (false, Some(_)) => turned_down.push(format!("{}'s primary session is {who}, which is running. Send it what you have with `codealong session send {} \"…\"` rather than start another session on it; --take starts one that takes it over, for when your user asks.", t.id, p.session)),
                    (false, None) => eprintln!("note: {}'s primary session is {who}, which is running; the new session works alongside it. --take makes the new one the primary session.", t.id),
                }
            }
            if !turned_down.is_empty() {
                bail!("{}", turned_down.join("\n"));
            }
            for id in &ids {
                warn_blocked(&store, id, &ids);
            }
            let lanes = todos::LaneIndex::of(&c.board()?.lanes);
            let now = now_ms();
            // Taken over, its primary session is the one that had it before.
            let holding = |t: &Todo| !taken.iter().any(|(id, _)| id == &t.id) && t.primary.as_ref().is_some_and(|p| todos::holds(p, &lanes, now));
            (todos::prompt_for(&ts, holding), ids)
        }
    };
    let cfg = c.cfg()?.clone();
    // A helper of a boundary group's session starts inside the group unless --account says
    // where (boundary.rs): what its session hands it is the group's.
    let within = match (&from, a.helper) {
        (Some(k), true) => {
            let account = c.raw_board()?.session(k).map(|(_, s)| s.account.clone()).or_else(|| crate::boundary::account_of_key(k).map(String::from));
            account.and_then(|a| crate::boundary::group_of(&cfg, &a).cloned())
        }
        _ => None,
    };
    // Auto starts from the group the worktree's project names as its default.
    let project = start::project_at(c.raw_board()?, &lane_id).map(str::to_string);
    // Auto and the routing groups pick by the board's usage, which only the app's board has.
    let board = match c.app.is_some() {
        true => Some(c.board()?),
        false => None,
    };
    let account = match &within {
        Some(g) if a.account == "auto" => g.name.trim().to_string(),
        Some(g) if !crate::boundary::stays_inside(&cfg, g, &a.account) => {
            eprintln!("note: {} may run outside the boundary {} this session is in, so what you send it leaves the boundary.", a.account, g.name.trim());
            a.account.clone()
        }
        None if a.account != "auto" => {
            if let Some(proj) = project.as_deref() {
                let auto_name = crate::config::auto_group(&cfg, Some(proj));
                let default_boundary = cfg.routing.groups.iter().find(|g| g.name == auto_name).and_then(|g| crate::boundary::of_group(&cfg, g)).or_else(|| crate::boundary::named(&cfg, auto_name));
                if let Some(b) = default_boundary {
                    if !crate::boundary::stays_inside(&cfg, b, &a.account) {
                        eprintln!("note: {} may run outside {}, the boundary {} defaults to.", a.account, b.name.trim(), proj);
                    }
                }
            }
            a.account.clone()
        }
        _ => a.account.clone(),
    };
    let picked = start::pick(&cfg, board, &account, project.as_deref(), place, a.model.as_deref(), a.effort.as_deref(), a.helper, now_ms(), &crate::util::home())?;
    let spec = StartSpec { lane_id, account: picked.account, place: picked.place, prompt, model: picked.model, effort: picked.effort, worktree: a.new_worktree, todos: todo_ids, from, helper: a.helper, report: a.report, incognito: a.incognito , picked_by: None};
    if a.dry_run {
        let spec = crate::incognito::told(c.raw_board()?, &spec)?.into_owned();
        let account = cfg.accounts.iter().find(|x| x.name == spec.account).ok_or_else(|| anyhow!("There's no account named {}.", spec.account))?;
        let plan = start::plan_now(&cfg, account, spec.place, Path::new(&spec.lane_id), &spec.prompt, spec.model.as_deref(), spec.effort.as_deref(), spec.worktree, &crate::session_env::at(c.raw_board()?, &cfg, Path::new(&spec.lane_id)))?;
        println!("{}", with_why(serde_json::json!({ "spec": spec, "plan": plan }), &serde_json::to_string_pretty(&plan)?, why, json)?);
        return Ok(());
    }
    // Without a primary session, the todo's next one becomes it: the one this starts.
    for (id, _) in &taken {
        c.apply(TodoOp::Primary { id: id.clone(), session: None })?;
    }
    let started = match c.start(&spec) {
        Ok(s) => s,
        Err(e) => {
            for (id, p) in taken {
                if let Err(e) = c.apply(TodoOp::Primary { id: id.clone(), session: Some(p.session) }) {
                    eprintln!("note: {id} was left without a primary session: {e:#}");
                }
            }
            return Err(e);
        }
    };
    println!("{}", started_said(&started, None, why, json)?);
    Ok(())
}

/// What a start or its dry run prints: `out` as JSON, or `text`, with why it's on the machine it's
/// on where Codealong picked it.
fn with_why(mut out: Value, text: &str, why: Option<String>, json: bool) -> Result<String> {
    if json {
        if let Some(why) = why {
            out["why"] = why.into();
        }
        return Ok(serde_json::to_string_pretty(&out)?);
    }
    Ok(why.into_iter().chain([text.to_string()]).collect::<Vec<_>>().join("\n"))
}

/// What `start` prints once it has started a session, on `device` when it's another machine. An
/// agent reads the JSON, and would have only the key's short id to tell it which machine that is.
fn started_said(started: &start::Started, device: Option<&str>, why: Option<String>, json: bool) -> Result<String> {
    let mut out = serde_json::to_value(started)?;
    if let Some(name) = device {
        out["device"] = name.into();
    }
    let on = device.map(|name| format!(" on {name}")).unwrap_or_default();
    with_why(out, &started_line(started, &on), why, json)
}

/// What `start` prints for a session it started (`on` names the device, when it's another): its
/// key, and what to do next when there's something, as when Codex may not have taken a start's
/// prompt and it's for you to look.
fn started_line(started: &start::Started, on: &str) -> String {
    match (&started.key, &started.message) {
        (Some(k), Some(m)) => format!("Started {k}{on}. {m}"),
        (Some(k), None) => format!("Started {k}{on}."),
        (None, Some(m)) => m.clone(),
        (None, None) => format!("Started{on}."),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetStarted {
    /// Always `None`: the configured target app owns the session and returns its own receipt,
    /// not a Codealong session key.
    key: Option<String>,
    target: String,
    account: String,
    harness: String,
    cwd: String,
    #[serde(skip_serializing_if = "serde_json::Map::is_empty")]
    receipt: crate::session_target::Receipt,
    message: String,
}

fn reject_target_options(a: &StartArgs, name: &str) -> Result<()> {
    if a.helper || a.report {
        bail!("{name} owns the session it starts and doesn't return a Codealong session key, so it can't run a linked helper (--helper).");
    }
    if a.device.is_some() {
        bail!("{name} is a local app on this machine: --device isn't supported.");
    }
    if !a.todo.is_empty() || a.take {
        bail!("{name} owns the session it starts and doesn't return a Codealong session key, so it can't be linked to a todo (--todo).");
    }
    if a.new_worktree {
        bail!("{name} only starts in an existing local worktree or folder: --new-worktree isn't supported.");
    }
    if a.chat {
        bail!("{name} only starts in an existing local worktree or folder: --chat isn't supported.");
    }
    if a.incognito {
        bail!("{name} owns the session it starts, which Codealong doesn't list, so it can't be kept apart from the others (--incognito).");
    }
    Ok(())
}

/// Whether this invocation runs inside a live agent session (by `find_me`, or by the server's
/// `AccountCheck`, which also catches sessions sharing a multi-session ACP adapter).
fn is_agent_caller(c: &mut Client) -> Result<bool> {
    if c.me.is_none() {
        let _ = c.loaded_board()?;
    }
    if find_me(c)?.0.is_some() {
        return Ok(true);
    }
    if c.app.is_some() {
        if let Some(Ok(v)) = c.ask_server_within(&check_request(None, None), CHECK_WAIT) {
            if serde_json::from_value::<crate::caller::AccountCheck>(v).is_ok_and(|a| a.found) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

fn absolute_path(w: &str) -> Result<std::path::PathBuf> {
    if w == "." {
        return Ok(std::env::current_dir()?);
    }
    let p = util::expand(w);
    if p.is_absolute() {
        Ok(p)
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}

#[derive(Debug)]
struct TargetFolder {
    cwd: String,
    project: Option<String>,
    /// True when the folder sits in a git checkout the board doesn't list (e.g. a sibling checkout
    /// or fresh worktree), so Codealong can't know which project's default/boundary group applies.
    unlisted_git: bool,
}

fn resolve_target_folder(c: &mut Client, w: &str, target_name: &str) -> Result<TargetFolder> {
    let path = absolute_path(w)?;
    let board = c.loaded_board()?;
    if let Some((id, lane_path)) = resolve_worktree_path(board, &path)? {
        let Some(l) = board.lanes.iter().find(|l| l.id == id) else {
            bail!("Choose an existing local worktree or folder for {target_name}.");
        };
        if Path::new(&l.id) != path && !path.is_dir() {
            bail!("{} isn't a folder.", tilde(&path));
        }
        if l.device.is_some() || l.starts_chats {
            bail!("Choose an existing local worktree or folder for {target_name}.");
        }
        let dir = Path::new(&lane_path);
        if !dir.is_dir() {
            bail!("{} isn't there any more.", tilde(dir));
        }
        if l.origin == crate::model::Origin::Folder {
            let canonical = dunce::canonicalize(&path).unwrap_or(path);
            let lane_canonical = dunce::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
            if canonical != lane_canonical {
                let project = (l.project != crate::model::ELSEWHERE).then(|| l.project.clone());
                let unlisted_git = project.is_none() && canonical.ancestors().any(|a| a.join(".git").exists());
                return Ok(TargetFolder { cwd: canonical.to_string_lossy().into_owned(), project, unlisted_git });
            }
        }
        return Ok(TargetFolder { cwd: lane_path, project: Some(l.project.clone()), unlisted_git: false });
    }
    if !path.exists() {
        bail!("{} isn't there.", tilde(&path));
    }
    if !path.is_dir() {
        bail!("{} isn't a folder.", tilde(&path));
    }
    let canonical = dunce::canonicalize(&path).unwrap_or(path);
    let unlisted_git = canonical.ancestors().any(|a| a.join(".git").exists());
    Ok(TargetFolder { cwd: canonical.to_string_lossy().into_owned(), project: None, unlisted_git })
}

fn format_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} or {b}"),
        [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
    }
}

fn pick_target_account(
    c: &mut Client,
    cfg: &crate::config::Config,
    target: &crate::config::SessionTargetCfg,
    account: &str,
    project: Option<&str>,
    model: Option<&str>,
    effort: Option<&str>,
) -> Result<(String, Option<String>, Option<String>)> {
    let allowed = format_list(&target.accounts);
    let is_group = account == "auto" || cfg.routing.groups.iter().any(|g| g.name == account) || crate::boundary::named(cfg, account).is_some();
    if is_group {
        let board = match c.app.is_some() {
            true => Some(c.board()?),
            false => None,
        };
        let now = now_ms();
        if board.is_none() {
            let group = if account == "auto" { crate::config::auto_group(cfg, project) } else { account };
            let members: Vec<&str> = cfg
                .routing
                .groups
                .iter()
                .find(|g| g.name.trim() == group)
                .map(|g| g.members.iter().map(|m| m.account.trim()).collect())
                .or_else(|| crate::boundary::named(cfg, group).map(|b| b.accounts.iter().map(|a| a.trim()).collect()))
                .unwrap_or_default();
            for name in members {
                if crate::boundary::group_of(cfg, name).is_some_and(|b| b.require_commercial) {
                    if let Some(a) = cfg.accounts.iter().find(|a| a.name == name) {
                        crate::signin::current(a, now, crate::signin::Ask::IfStale);
                    }
                }
            }
        }
        let picked = match start::resolve_group_for_target(cfg, board, account, project, model, now, |a| target.accounts.contains(&a.name)) {
            Some(Ok(p)) => p,
            Some(Err(why)) if why.starts_with("no member of the boundary") => bail!("N{}.", &why[1..]),
            _ if account == "auto" => bail!("No account for {} can start this session ({} allows {allowed}). Give --account.", target.name, target.name),
            _ => bail!("No account in {account} can start a session in {} ({} allows {allowed}).", target.name, target.name),
        };
        return Ok((picked.account, model.map(str::to_string).or(picked.model), effort.map(str::to_string).or(picked.effort)));
    }
    if !cfg.accounts.iter().any(|a| a.name == account) {
        bail!("There's no account named {account}.");
    }
    if !target.accounts.iter().any(|a| a == account) {
        bail!("{} only runs on {allowed}; {account} isn't one of them.", target.name);
    }
    if let Some(proj) = project {
        let auto_name = crate::config::auto_group(cfg, Some(proj));
        let default_boundary = cfg.routing.groups.iter().find(|g| g.name == auto_name).and_then(|g| crate::boundary::of_group(cfg, g)).or_else(|| crate::boundary::named(cfg, auto_name));
        if let Some(b) = default_boundary {
            if !crate::boundary::stays_inside(cfg, b, account) {
                eprintln!("note: {account} may run outside {}, the boundary {proj} defaults to.", b.name.trim());
            }
        }
    }
    Ok((account.to_string(), model.map(str::to_string), effort.map(str::to_string)))
}

fn target_started(target: &str, account: &str, harness: &str, cwd: &str, receipt: crate::session_target::Receipt) -> TargetStarted {
    let where_at = tilde(Path::new(cwd));
    let receipt_words = if receipt.is_empty() {
        format!("{target} confirmed the handoff without a Codealong session key")
    } else {
        let summary = receipt
            .iter()
            .map(|(k, v)| {
                let val = match v {
                    Value::String(s) => s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>(),
                    other => other.to_string(),
                };
                format!("{k}={val}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("{target} returned its own receipt ({summary}), not a Codealong session key")
    };
    let message = format!(
        "Handed off to {target} ({account} in {where_at}). {receipt_words}; Codealong will pick the session up once its harness writes its history."
    );
    TargetStarted {
        key: None,
        target: target.to_string(),
        account: account.to_string(),
        harness: harness.to_string(),
        cwd: cwd.to_string(),
        receipt,
        message,
    }
}

fn start_in_target(c: &mut Client, a: &StartArgs, target: &crate::config::SessionTargetCfg, json: bool) -> Result<()> {
    reject_target_options(a, &target.name)?;
    if is_agent_caller(c)? {
        bail!(
            "Only your user can start a session in {} (from their own terminal or Codealong's quick panel): the handoff carries no caller identity and doesn't return a Codealong session key.",
            target.name
        );
    }
    let cfg = c.cfg()?.clone();
    target.check(&cfg.accounts).map_err(|e| anyhow!("{e}"))?;
    let folder = resolve_target_folder(c, &a.worktree, &target.name)?;
    if folder.unlisted_git && a.account == "auto" {
        bail!(
            "{} is in a git checkout the board doesn't list yet, so Codealong can't tell which project's default account group applies. Wait for `codealong worktrees` to list it, or pass --account explicitly.",
            tilde(Path::new(&folder.cwd))
        );
    }
    let (cwd, project) = (folder.cwd, folder.project);
    let (account, model, effort) = pick_target_account(c, &cfg, target, &a.account, project.as_deref(), a.model.as_deref(), a.effort.as_deref())?;
    let prompt = read_text(a.prompt.clone(), a.prompt_file.clone())?.ok_or_else(|| anyhow!("Give --prompt or --prompt-file."))?;
    let (checked, launch) = crate::session_target::prepare_folder(&cfg, &target.name, &account, &cwd, model.as_deref(), effort.as_deref(), &prompt).map_err(|e| anyhow!("{e}"))?;
    if a.dry_run {
        let out = serde_json::json!({
            "target": checked.name,
            "socket": checked.socket,
            "request": launch,
        });
        if json {
            return print_json(&out);
        }
        println!("{}", serde_json::to_string_pretty(&out)?);
        return Ok(());
    }
    let harness = launch.harness.to_string();
    let receipt = crate::session_target::deliver(checked, &launch, |name| {
        eprintln!("Waiting for {name} to confirm...");
    })
    .map_err(|e| anyhow!("{e}"))?;
    if let Some(hosted) = crate::session_target::receipt_hosted(&launch, &receipt) {
        let _ = c.call_server_typed::<()>("note_hosted_session", serde_json::json!({ "receipt": hosted }));
    }
    let out = target_started(&checked.name, &account, &harness, &cwd, receipt);
    if json {
        return print_json(&out);
    }
    println!("{}", out.message);
    Ok(())
}

/// Another device a start goes to: its name, its short id, and what it picked for the start.
type There = (String, String, StartSpec);

/// `start --device`: the device picks where the session starts and on what, as `codealong start`
/// run there would (`api::START_PICK`), and then starts it as it does a window's start from here
/// (actions.rs `start_there`). Only through the app, which holds the link, so neither request can
/// end up started on this Mac. `repo` is the one `--worktree` names by its path here
/// (`repo_named`), for the device to find a checkout of its own of.
fn remote_pick(c: &mut Client, a: &StartArgs, device: &str, repo: Option<&str>, place: Option<Place>) -> Result<There> {
    if c.app.is_none() {
        bail!("Starting a session on another device needs Codealong's server, which couldn't be started here (`codealong server start` says why).");
    }
    stays_here(c)?;
    let view = ask_devices_summary()?;
    if !view.enabled {
        bail!("Devices is off on this device: turn it on in Settings › Devices, or [devices] enabled = true in config.toml.");
    }
    let (key, name) = which_device(&view, device, &[Listed::Linked])?;
    let short: String = key.chars().take(10).collect();
    if a.helper {
        let d = view.devices.iter().map(|r| &r.device).find(|d| d.key == key).ok_or_else(|| anyhow!("No link to {name}."))?;
        if !d.online || !d.linked_back || d.loading { bail!("{name} isn't ready to start a helper.") }
        if !d.delegation { bail!("Update Codealong on {name} to run helpers there.") }
        if !d.remote_control { bail!("Turn on remote control on {name} to run helpers there.") }
    }
    let (folder, repo) = match a.worktree.as_str() {
        _ if a.chat => (String::new(), String::new()),
        _ if repo.is_some() => (String::new(), repo.unwrap_or_default().to_string()),
        // The device finds its own checkout of this repo.
        "." => {
            let here = std::env::current_dir()?;
            let repo = start::lane_at(c.board()?, &here).and_then(|l| l.repo_slug_now.clone().or_else(|| l.repo_slug.clone()));
            (String::new(), repo.ok_or_else(|| anyhow!("This folder isn't in a GitHub repo the board knows, so there's no checkout of it to find on {name}. Give --worktree: a folder there."))?)
        }
        // Under your home here, it's the same folder under that device's home.
        w => (tilde(Path::new(&util::resolve(&std::env::current_dir()?.to_string_lossy(), w))), String::new()),
    };
    let asked = params::StartPick { helper: a.helper, folder, repo, chat: a.chat, account: a.account.clone(), place, model: a.model.clone(), effort: a.effort.clone() };
    let from = find_me(c)?.0;
    let ask = |method: &str, at: &str, params: Value| ask_app(&Request::Run { name: method.into(), key: crate::peerfeed::remote_key(&short, at), params, from: from.clone() }).map_err(|e| device_said(e, &name));
    let mut spec: StartSpec = serde_json::from_value(ask(api::START_PICK, "", serde_json::to_value(&asked)?)?).context("reading where the device would start it")?;
    if a.helper && !spec.helper {
        bail!("Update Codealong on {name} to run helpers there.");
    }
    spec.worktree = a.new_worktree;
    spec.report = a.report;
    Ok((name, short, spec))
}

fn launch_there(c: &mut Client, a: &StartArgs, prompt: Option<String>, (name, short, mut spec): There, why: Option<String>, json: bool) -> Result<()> {
    spec.prompt = prompt.ok_or_else(|| anyhow!("Give --prompt or --prompt-file."))?;
    if a.dry_run {
        println!("{}", with_why(serde_json::json!({ "device": name, "spec": spec }), &format!("On {name}: {}", serde_json::to_string_pretty(&spec)?), why, json)?);
        return Ok(());
    }
    let lane = spec.lane_id.clone();
    let method = if a.helper { api::HELPER_START } else { api::START };
    let request = Request::Run { name: method.into(), key: crate::peerfeed::remote_key(&short, &lane), params: serde_json::to_value(params::Start { spec })?, from: find_me(c)?.0 };
    let started: start::Started = serde_json::from_value(ask_app(&request).map_err(|e| device_said(e, &name))?).context("reading the device's reply")?;
    println!("{}", started_said(&started, Some(&name), why, json)?);
    Ok(())
}

/// Where a helper starts: `there` when it's another machine, and why, in a sentence, where
/// Codealong picked the machine.
#[derive(Default)]
struct Placed {
    there: Option<There>,
    why: Option<String>,
}

impl Placed {
    fn here(why: &str) -> Placed {
        Placed { there: None, why: Some(format!("Picked this machine: {why}.")) }
    }
}

/// Existing checkouts may have uncommitted changes. Automatic placement only considers other
/// machines for independent work. Never retry a launch on another device after a lost reply.
fn helper_pick(c: &mut Client, a: &StartArgs, place: Option<Place>) -> Result<Placed> {
    let Some(me) = find_me(c)?.0 else { bail!("--helper needs a session to work for.") };
    orchestrator_guard(c, api::START)?;
    let board = c.raw_board()?;
    let setting = crate::bots::keeping(board, &me).map(|b| b.helper_device.clone());
    let account = board.session(&me).map(|(_, s)| s.account.clone());
    // A machine named on this command is asked for the folder as it was given.
    let named = match a.device.as_deref() {
        None | Some("auto") if a.new_worktree && a.worktree != "." => repo_named(c.loaded_board()?, &util::expand(&a.worktree)),
        _ => None,
    };
    let repo = named.as_deref();
    let portable = portable_helper(a, repo);
    let selected = a.device.as_deref().or_else(|| if portable { setting.as_deref() } else { None }).unwrap_or_default();
    if selected.is_empty() || selected == "here" {
        return Ok(Placed::default());
    }
    if selected == "auto" && !portable {
        return Ok(Placed::here(match a.new_worktree {
            true => "a worktree made from a folder stays with it, unless that’s the main checkout of a GitHub repo",
            false => "work in an existing checkout stays on its machine",
        }));
    }
    if selected == "auto" && stays_here(c).is_err() {
        return Ok(Placed::here("this session is incognito, so its helpers stay on its machine with it"));
    }
    let cfg = c.cfg()?.clone();
    if account.as_deref().is_some_and(|a| crate::boundary::group_of(&cfg, a).is_some()) || setting.as_deref() == Some("") {
        if selected == "auto" { return Ok(Placed::here("this session’s helpers stay on it, by its boundary or bot settings")) }
        bail!("This session’s helpers stay on this machine. Check its boundary or bot settings.");
    }
    if selected != "auto" {
        let picked = remote_pick(c, a, selected, repo, place)?;
        if setting.as_deref().is_some_and(|key| key != "auto" && !key.starts_with(&picked.1)) {
            bail!("That machine isn't enabled for this bot’s helpers. Check Bot settings on its home machine.");
        }
        return Ok(Placed { there: Some(picked), why: None });
    }
    if let Some(fixed) = setting.as_deref().filter(|s| *s != "auto") {
        return Ok(Placed { there: Some(remote_pick(c, a, fixed, repo, place)?), why: None });
    }
    if c.app.is_none() { return Ok(Placed::here("the others are reached through Codealong’s server, which isn’t running")) }
    let view = ask_devices_summary()?;
    let order = candidates(&view, a.new_worktree);
    let mut reasons = Vec::new();
    for (i, m) in order.iter().enumerate() {
        let there = if m.is_here() {
            let board = c.board()?;
            let folder = if a.worktree == "." { std::env::current_dir()? } else { util::expand(&a.worktree) };
            let asked = params::StartPick { chat: a.chat, folder: folder.to_string_lossy().into_owned(), account: a.account.clone(), place, model: a.model.clone(), effort: a.effort.clone(), helper: true, ..Default::default() };
            start::picked(board, &cfg, &asked, now_ms(), &util::home()).map(|_| None).map_err(|e| e.to_string())
        } else {
            remote_pick(c, a, m.short, repo, place).map(Some).map_err(|e| e.to_string())
        };
        match there {
            Ok(there) => return Ok(Placed { there, why: Some(why_picked(&order, i, a.new_worktree, &reasons)) }),
            Err(e) => reasons.push(e),
        }
    }
    bail!("No machine could start this helper. {}", reasons.join(" "))
}

/// Turns down a start on another machine by an incognito session: nothing there would keep what it
/// starts apart from the sessions on that one (incognito.rs).
fn stays_here(c: &mut Client) -> Result<()> {
    let Some(me) = find_me(c)?.0 else { return Ok(()) };
    if crate::incognito::is_in_one(Some(c.raw_board()?), &me) {
        bail!("This session is incognito, so what it starts stays on this machine with it.");
    }
    Ok(())
}

/// Whether a helper's work can be done on any machine: a chat, or a fresh worktree of this repo or
/// of the one `--worktree` names (`repo_named`).
fn portable_helper(a: &StartArgs, named: Option<&str>) -> bool {
    a.chat || (a.new_worktree && (a.worktree == "." || named.is_some()))
}

/// The GitHub repo `path` is the main checkout of: a fresh worktree asked for by it is one of that
/// repo, as `.` is one of this, which a machine with a checkout of its own can make as well. None
/// for a linked worktree, picked for the branch it's on, and for a repo with no name GitHub gives
/// it, which no other machine could find by.
fn repo_named(board: &Board, path: &Path) -> Option<String> {
    // What's wrong with the path is said where it's started here (`resolve_worktree`).
    let (id, _) = resolve_worktree_path(board, path).ok()??;
    let lane = board.lanes.iter().find(|l| l.id == id && l.origin == Origin::Main)?;
    lane.repo_slug_now.clone().or_else(|| lane.repo_slug.clone())
}

/// A machine automatic placement may pick, with its load as it last said it.
#[derive(Clone, Copy)]
struct Machine<'a> {
    /// Its short id, empty for this one.
    short: &'a str,
    name: &'a str,
    load: Option<&'a Load>,
}

impl Machine<'_> {
    fn is_here(&self) -> bool {
        self.short.is_empty()
    }

    fn at(&self) -> String {
        if self.is_here() { "here".into() } else { format!("on {}", self.name) }
    }

    fn disk(&self) -> Option<&Disk> {
        self.load.and_then(|l| l.disk.as_ref())
    }

    fn idle(&self) -> Option<u32> {
        self.load.and_then(|l| l.cpu_idle)
    }
}

/// Free disk past which more is no better: a worktree and its builds have all the room they need.
const ROOM_ENOUGH: u64 = 100_000_000_000;

/// What sets one machine ahead of another for a helper.
#[derive(Clone, Copy)]
enum By {
    /// Whether its disk has too little room for a worktree and its builds (`load::room_level`).
    NoRoom,
    /// How short of room its disk is for them.
    Room,
    /// Whether its disk is almost full, when what any session writes may fail.
    Full,
    /// How little its CPUs and memory have left (`load::spare_level`): calm, busy or strained.
    Level,
    /// The share of their time its CPUs sit idle.
    Idle,
    Free,
}

impl By {
    /// What placement goes by, the first that sets two machines apart settling it. A new worktree's
    /// checkout and builds can take tens of GB, and a disk that fills stops them and everything else
    /// writing there, where a machine short of CPUs only takes longer: so one that's almost full
    /// comes last, however idle. One only getting full has room for them yet, and there load comes
    /// first (2026-12-28: with disk first, every worktree stayed on a machine whose CPUs were 0 to
    /// 20% idle rather than go to one 70 to 95% idle with 30 GB free). A chat writes next to nothing
    /// and goes by load first; its disk counts before the numbers only when it's almost full.
    /// Levels come before numbers, since they're where a difference starts to be felt.
    fn order(worktree: bool) -> &'static [By] {
        match worktree {
            true => &[By::NoRoom, By::Level, By::Room, By::Free, By::Idle],
            false => &[By::Level, By::Full, By::Idle, By::Free],
        }
    }

    /// Whether `a` is clearly better than `b` by this. The numbers move all the time, so it takes a
    /// quarter's difference, and for idle time ten points of a percent too. What a machine doesn't
    /// say (an older build its disk or its idle time, one just started its idle time) counts as the
    /// middle level, and as no number, which sets nothing apart.
    fn ahead(self, a: &Machine, b: &Machine) -> bool {
        let room = |m: &Machine| m.disk().map_or(LoadLevel::Busy, crate::load::room_level);
        let full = |m: &Machine| m.disk().is_some_and(|d| d.level == LoadLevel::Strained);
        let level = |m: &Machine| m.load.map_or(LoadLevel::Busy, crate::load::spare_level);
        let free = |m: &Machine| m.disk().map(|d| d.free.min(ROOM_ENOUGH));
        match self {
            By::NoRoom => room(a) < room(b) && room(b) == LoadLevel::Strained,
            By::Room => room(a) < room(b),
            By::Full => !full(a) && full(b),
            By::Level => level(a) < level(b),
            By::Idle => a.idle().zip(b.idle()).is_some_and(|(a, b)| a >= b + 10 && a * 4 >= b * 5),
            By::Free => free(a).zip(free(b)).is_some_and(|(a, b)| a > b && a >= b + b / 4),
        }
    }

    /// What sets `a` ahead of `b` by this, in a few words.
    fn words(self, a: &Machine, b: &Machine) -> String {
        use crate::load::{cpu_spare_level, gb_words, spare_level};
        let idle = || match (a.idle(), b.idle()) {
            (Some(x), Some(y)) => format!("CPUs {x}% idle, against {y}% {}", b.at()),
            (Some(x), None) => format!("CPUs {x}% idle, and {} doesn’t say", b.name),
            (None, Some(y)) => format!("{}’s CPUs are only {y}% idle", b.name),
            (None, None) => "CPUs with more to spare".into(),
        };
        match self {
            By::NoRoom | By::Room | By::Full | By::Free => match (a.disk(), b.disk()) {
                (Some(x), Some(y)) if x.free > y.free => format!("{} of disk free, against {} {}", gb_words(x.free), gb_words(y.free), b.at()),
                (_, Some(y)) => format!("{}’s disk is short of room, with {} free", b.name, gb_words(y.free)),
                (Some(x), None) => format!("{} of disk free, and {} doesn’t say", gb_words(x.free), b.name),
                (None, None) => "more disk free".into(),
            },
            // Whichever puts the other at its level: its memory only where its CPUs alone don't.
            By::Level => match b.load {
                Some(y) if cpu_spare_level(y) < spare_level(y) && spare_level(y) == LoadLevel::Strained => format!("{}’s memory is critical", b.name),
                Some(y) if cpu_spare_level(y) < spare_level(y) => format!("{}’s memory is getting short", b.name),
                _ => idle(),
            },
            By::Idle => idle(),
        }
    }
}

/// The machines ready to take a helper, the one to try first at the front: by `By::order`, and this
/// one where nothing sets them apart.
fn candidates(view: &server::DevicesSummary, worktree: bool) -> Vec<Machine<'_>> {
    let mut left = vec![Machine { short: "", name: "this machine", load: view.me.load.as_ref() }];
    for d in view.devices.iter().map(|r| &r.device) {
        if view.enabled && d.online && d.linked_back && d.remote_control && d.delegation && !d.loading {
            left.push(Machine { short: &d.short, name: &d.name, load: d.load.as_ref() });
        }
    }
    // This one first, its id being empty.
    left.sort_by_key(|m| m.short);
    // The best of what's left, one at a time, rather than a sort: a difference too small to matter
    // may add up to one that does over three machines, which no order between two can say.
    let mut order = Vec::new();
    while !left.is_empty() {
        let mut best: Vec<usize> = (0..left.len()).collect();
        for by in By::order(worktree) {
            best = best.iter().copied().filter(|&i| !best.iter().any(|&o| by.ahead(&left[o], &left[i]))).collect();
        }
        order.push(left.remove(best[0]));
    }
    order
}

/// Why the machine at `i` of `order` was picked, for a dry run: what sets this one ahead of the
/// next, or another ahead of this one; or that those before it couldn't start the helper, and what
/// they said (`refused`).
fn why_picked(order: &[Machine], i: usize, worktree: bool, refused: &[String]) -> String {
    let (m, behind) = (&order[i], &order[i + 1..]);
    if i > 0 {
        let before: Vec<&str> = order[..i].iter().map(|m| m.name).collect();
        return format!("Picked {}: {} came first and couldn’t start it. {}", m.name, before.join(" and "), refused.join(" "));
    }
    // What settles it between two, when that's in favor of the first.
    let ahead = |a: &Machine, b: &Machine| By::order(worktree).iter().copied().find(|by| by.ahead(a, b) || by.ahead(b, a)).filter(|by| by.ahead(a, b)).map(|by| by.words(a, b));
    let why = match (behind.first(), behind.iter().find(|o| o.is_here())) {
        (None, _) => "no other machine is ready to take it".into(),
        (Some(_), Some(here)) => ahead(m, here).unwrap_or_else(|| {
            // Little between it and this one, which a third machine is clearly ahead of.
            let third = behind.iter().find_map(|o| ahead(o, here).map(|why| format!("as good as {}, which is ahead of this machine: {why}", o.name)));
            third.unwrap_or_else(|| "little sets it apart from this machine".into())
        }),
        (Some(next), None) => ahead(m, next).unwrap_or_else(|| format!("little sets it apart from {}, so it stays here", next.name)),
    };
    format!("Picked {}: {why}.", m.name)
}

/// What the app said of a request it put to the device `name`: a device or an app from before the
/// request said to be (`actions::UNKNOWN`), and the device's own words said to be its.
fn device_said(e: anyhow::Error, name: &str) -> anyhow::Error {
    let e = e.to_string();
    // The app here answers so when it doesn't know the request (actions.rs `asked`), the device
    // with "Codealong on this device …".
    if e.starts_with(server::UNKNOWN_REQUEST) || e.starts_with(&format!("Codealong {}", actions::UNKNOWN)) {
        return anyhow!("The Codealong that's running is older than this command and can't start a session on another device. Update it, or quit it and open it again.");
    }
    if e.contains(actions::UNKNOWN) {
        return anyhow!("Codealong on {name} is from before it could be asked to start a session by the command: update it there.");
    }
    // What the link says of the device names it already (peers.rs: not connected, remote control off).
    match e.contains(name) {
        true => anyhow!("{e}"),
        false => anyhow!("{name}: {e}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Lane;

    /// What an incognito session starts stays on this machine, a helper or not: nothing on another
    /// would keep it apart there.
    #[test]
    fn an_incognito_session_starts_nothing_on_another_machine() {
        let (root, other) = ("claude:atlas:root", "claude:atlas:other");
        let sessions = vec![crate::model::Session { incognito: Some(root.into()), ..crate::fixtures::session(root) }, crate::fixtures::session(other)];
        let engine = crate::engine::Handle::over(Board { lanes: vec![crate::fixtures::lane("/work/northwind", sessions)], ..Board::default() });
        for extra in [&[][..], &["--helper"][..]] {
            let args = ["codealong", "start", "--device", "studio", "--chat", "--prompt", "Review"].into_iter().chain(extra.iter().copied());
            let Cmd::Start(a) = Cli::try_parse_from(args).unwrap().cmd else { panic!() };
            let mut c = Client::over_server(engine.clone(), None, Some(root));
            assert!(start_cmd(&mut c, &a, false).unwrap_err().to_string().contains("stays on this machine"), "{extra:?}");
        }
        assert!(stays_here(&mut Client::over_server(engine.clone(), None, Some(other))).is_ok());
        assert!(stays_here(&mut Client::over_server(engine, None, None)).is_ok());
    }

    #[test]
    fn placement_keeps_local_checkouts_and_todos_here() {
        let portable_in = |repo: Option<&str>, args: &[&str]| {
            let args = ["codealong", "start", "--helper"].into_iter().chain(args.iter().copied());
            let Cmd::Start(a) = Cli::try_parse_from(args).unwrap().cmd else { panic!() };
            portable_helper(&a, repo)
        };
        let portable = |args: &[&str]| portable_in(None, args);
        assert!(portable(&["--chat", "--prompt", "Review"]));
        assert!(portable(&["--new-worktree", "--prompt", "Review"]));
        // Parsing rules out a todo before placement even when the bot prefers a remote worker.
        let conflict = Cli::try_parse_from(["codealong", "start", "--helper", "--new-worktree", "--todo", "t-a"]).unwrap_err();
        assert_eq!(conflict.kind(), clap::error::ErrorKind::ArgumentConflict);
        assert!(!portable(&["--new-worktree", "--worktree", "/other", "--prompt", "Review"]));
        assert!(!portable(&["--prompt", "Review"]));
        // A repo named by its main checkout's path is any machine's to make a worktree of, and only that.
        assert!(portable_in(Some("acme/northwind"), &["--new-worktree", "--worktree", "/northwind", "--prompt", "Review"]));
        assert!(!portable_in(Some("acme/northwind"), &["--worktree", "/northwind", "--prompt", "Review"]));
    }

    #[test]
    fn a_repo_is_named_by_its_main_checkouts_path_and_no_other() {
        let home = crate::fixtures::scratch("repo-named");
        let at = |name: &str| home.join(name);
        for dir in ["northwind/src", "northwind-login", "atlas", "notes"] {
            std::fs::create_dir_all(at(dir)).unwrap();
        }
        let lane = |name: &str, slug: Option<&str>, origin| Lane { repo_slug: slug.map(String::from), origin, ..Lane::new(&at(name).to_string_lossy(), "P", "r") };
        let lanes = vec![lane("northwind", Some("acme/northwind"), Origin::Main), lane("northwind-login", Some("acme/northwind"), Origin::Script), Lane { repo_slug_now: Some("acme/atlas-app".into()), ..lane("atlas", Some("acme/atlas"), Origin::Main) }, lane("notes", None, Origin::Main)];
        let board = Board { lanes, ..Board::default() };
        let named = |name: &str| repo_named(&board, &at(name));
        assert_eq!(named("northwind").as_deref(), Some("acme/northwind"));
        // A folder in it is it, as a start there takes it, but only one that's there.
        assert_eq!(named("northwind/src").as_deref(), Some("acme/northwind"));
        assert_eq!(named("northwind/sorce"), None);
        // The name GitHub has for it now, which the others know it by too.
        assert_eq!(named("atlas").as_deref(), Some("acme/atlas-app"));
        // A linked worktree is asked for its branch, and a repo not on GitHub has no name elsewhere.
        assert_eq!(named("northwind-login"), None);
        assert_eq!(named("notes"), None);
        assert_eq!(named("elsewhere"), None);
    }

    const GB: u64 = 1_000_000_000;

    /// A machine whose CPUs are `cpu_idle` percent idle, with memory enough. Its load average says
    /// it's strained, which placement doesn't go by.
    fn load(cpu_idle: impl Into<Option<u32>>, disk: Option<Disk>) -> Option<Load> {
        let strained = LoadLevel::Strained;
        Some(Load { level: strained, cpus: 10, per_cpu: Some(32.0), memory_free: None, memory_short: false, cpu_level: Some(strained), memory_level: Some(LoadLevel::Calm), cpu_idle: cpu_idle.into(), disk })
    }

    fn short_of_memory(load: Option<Load>, level: LoadLevel) -> Option<Load> {
        load.map(|l| Load { memory_level: Some(level), ..l })
    }

    /// A disk of `size` GB with `free` of them free, at the level load.rs puts it at.
    fn disk(free: u64, size: u64) -> Option<Disk> {
        let s = crate::os::system::System { cpus: 10, free_percent: Some(60), disk_free: Some(free * GB), disk_size: Some(size * GB), ..Default::default() };
        crate::load::load_of(&s, None, Default::default()).unwrap().0.disk
    }

    fn worker(name: &str, load: Option<Load>) -> server::DeviceSummary {
        let device = crate::peers::DeviceView { short: name.to_lowercase(), name: name.into(), load, online: true, remote_control: true, linked_back: true, delegation: true, ..Default::default() };
        server::DeviceSummary { device, ..Default::default() }
    }

    fn machines(here: Option<Load>, devices: Vec<server::DeviceSummary>) -> server::DevicesSummary {
        let mut view = server::DevicesSummary { enabled: true, devices, ..Default::default() };
        view.me.load = here;
        view
    }

    fn order(view: &server::DevicesSummary, worktree: bool) -> Vec<&str> {
        candidates(view, worktree).iter().map(|m| m.short).collect()
    }

    fn why(view: &server::DevicesSummary, worktree: bool) -> String {
        why_picked(&candidates(view, worktree), 0, worktree, &[])
    }

    #[test]
    fn placement_prefers_here_on_a_tie_and_only_considers_connected_ready_workers() {
        let at = |idle: u32| load(idle, None);
        let mut view = machines(at(20), vec![worker("Busy", at(20)), worker("Free", at(60)), worker("Strained", at(5))]);
        for worktree in [false, true] {
            assert_eq!(order(&view, worktree), ["free", "", "busy", "strained"]);
        }
        view.devices[0].device.online = false;
        view.devices[1].device.remote_control = false;
        view.devices[2].device.delegation = false;
        assert_eq!(order(&view, false), [""]);
        view.devices = vec![worker("Ready", at(60))];
        view.enabled = false;
        assert_eq!(order(&view, false), [""]);
        assert_eq!(why(&view, false), "Picked this machine: no other machine is ready to take it.");
    }

    /// Two machines at work, one with a small disk that's filling up: the tie on load kept a helper
    /// on it, whichever machine asked.
    #[test]
    fn placement_leaves_a_machine_short_of_disk_where_load_is_a_tie() {
        let small = load(5, disk(22, 228));
        let roomy = load(5, disk(93, 995));
        let from_small = machines(small.clone(), vec![worker("Atlas", roomy.clone())]);
        let from_roomy = machines(roomy, vec![worker("Kestrel", small)]);
        for worktree in [false, true] {
            assert_eq!(order(&from_small, worktree), ["atlas", ""]);
            assert_eq!(order(&from_roomy, worktree), ["", "kestrel"]);
        }
        assert_eq!(why(&from_small, true), "Picked Atlas: 93 GB of disk free, against 22 GB here.");
        assert_eq!(why(&from_roomy, true), "Picked this machine: 93 GB of disk free, against 22 GB on Kestrel.");
    }

    /// Seen between two machines: one swamped with room on its disk, which every new worktree stayed
    /// on, the other idle with its disk only getting full.
    #[test]
    fn placement_goes_by_load_before_a_disk_that_is_only_getting_full() {
        let pair = |here: (u32, u64), there: (u32, u64)| machines(load(here.0, disk(here.1, 995)), vec![worker("Atlas", load(there.0, disk(there.1, 245)))]);
        assert_eq!(order(&pair((5, 74), (90, 31)), true), ["atlas", ""]);
        assert_eq!(why(&pair((5, 74), (90, 31)), true), "Picked Atlas: CPUs 90% idle, against 5% here.");
        assert_eq!(order(&pair((20, 74), (70, 28)), true), ["atlas", ""]);
        // Almost full, it's passed over however idle.
        assert_eq!(why(&pair((5, 74), (90, 20)), true), "Picked this machine: 74 GB of disk free, against 20 GB on Atlas.");
        // As calm as each other, the one with room to spare.
        assert_eq!(why(&pair((40, 73), (95, 29)), true), "Picked this machine: 73 GB of disk free, against 29 GB on Atlas.");
    }

    #[test]
    fn placement_passes_over_an_almost_full_disk_for_a_worktree_and_goes_by_load_first_for_a_chat() {
        // Idle and almost full, against no CPU to spare with room.
        let full = machines(load(90, disk(8, 1000)), vec![worker("Atlas", load(5, disk(400, 1000)))]);
        assert_eq!(order(&full, true), ["atlas", ""]);
        assert_eq!(order(&full, false), ["", "atlas"]);
        assert_eq!(why(&full, false), "Picked this machine: CPUs 90% idle, against 5% on Atlas.");
        // Almost full comes last for a worktree, after one getting full and one that doesn't say.
        let view = machines(load(90, disk(8, 1000)), vec![worker("Atlas", load(5, disk(30, 1000))), worker("Kestrel", load(5, None))]);
        assert_eq!(order(&view, true), ["atlas", "kestrel", ""]);
        // Both calm: a chat passes over the one that's almost full, though it's the idler.
        let calm = machines(load(90, disk(8, 1000)), vec![worker("Atlas", load(40, disk(400, 1000)))]);
        assert_eq!(order(&calm, false), ["atlas", ""]);
        // 45 GB is more room than 30, though it's the bigger disk that's called getting full.
        let sizes = machines(load(90, disk(30, 250)), vec![worker("Atlas", load(90, disk(45, 1000)))]);
        assert_eq!(order(&sizes, true), ["atlas", ""]);
    }

    /// Seen between two machines: one with a load of 20 to 32 for each CPU and a third of their
    /// time idle or more, the other with a load of 1.1 and half as much idle. Chats went to the
    /// second.
    #[test]
    fn placement_goes_by_the_cpus_idle_time_and_memory_not_the_load_average() {
        let quiet = |idle: u32| load(idle, None).map(|l| Load { level: LoadLevel::Busy, per_cpu: Some(1.1), cpu_level: Some(LoadLevel::Busy), ..l });
        let view = machines(load(35, None), vec![worker("Atlas", quiet(15))]);
        assert_eq!(order(&view, false), ["", "atlas"]);
        assert_eq!(why(&view, false), "Picked this machine: CPUs 35% idle, against 15% on Atlas.");
        // Short of memory it's no calmer than the other, and the idle time still settles it.
        let short = machines(short_of_memory(load(35, None), LoadLevel::Busy), vec![worker("Atlas", quiet(15))]);
        assert_eq!(why(&short, false), "Picked this machine: CPUs 35% idle, against 15% on Atlas.");
        let shorter = machines(short_of_memory(load(80, None), LoadLevel::Busy), vec![worker("Atlas", quiet(35))]);
        assert_eq!(why(&shorter, false), "Picked Atlas: this machine’s memory is getting short.");
        let critical = machines(short_of_memory(load(80, None), LoadLevel::Strained), vec![worker("Atlas", quiet(15))]);
        assert_eq!(why(&critical, false), "Picked Atlas: this machine’s memory is critical.");
    }

    #[test]
    fn placement_lets_the_numbers_settle_a_tie_only_by_a_difference_that_matters() {
        let pair = |here: (u32, u64), there: (u32, u64)| machines(load(here.0, disk(here.1, 2000)), vec![worker("Atlas", load(there.0, disk(there.1, 2000)))]);
        // The idle time, by ten points and a quarter more.
        assert_eq!(order(&pair((40, 300), (70, 300)), false), ["atlas", ""]);
        assert_eq!(why(&pair((40, 300), (70, 300)), false), "Picked Atlas: CPUs 70% idle, against 40% here.");
        assert_eq!(order(&pair((40, 300), (50, 300)), false), ["atlas", ""]);
        for (here, there) in [(15, 20), (40, 45), (60, 70), (80, 95)] {
            assert_eq!(order(&pair((here, 300), (there, 300)), false), ["", "atlas"], "{here} against {there}");
        }
        assert_eq!(why(&pair((40, 300), (45, 300)), false), "Picked this machine: little sets it apart from Atlas, so it stays here.");
        // Free disk, by a quarter more, and not past what a worktree needs.
        for worktree in [false, true] {
            assert_eq!(order(&pair((40, 60), (40, 90)), worktree), ["atlas", ""]);
            assert_eq!(order(&pair((40, 80), (40, 90)), worktree), ["", "atlas"]);
            assert_eq!(order(&pair((40, 150), (40, 1500)), worktree), ["", "atlas"]);
        }
        // Where they point apart: disk for a worktree while room is short, load for a chat.
        assert_eq!(order(&pair((40, 90), (70, 60)), true), ["", "atlas"]);
        assert_eq!(order(&pair((40, 90), (70, 60)), false), ["atlas", ""]);
        assert_eq!(order(&pair((40, 150), (70, 110)), true), ["atlas", ""]);
        // Two others alike: why it's one of them and not this one.
        let two = machines(load(5, None), vec![worker("Atlas", load(60, None)), worker("Kestrel", load(60, None))]);
        assert_eq!(why(&two, false), "Picked Atlas: CPUs 60% idle, against 5% here.");
        // A little busier than Atlas and clearly busier than Kestrel: a tie with the middle one
        // doesn't keep it here.
        let steps = machines(load(60, None), vec![worker("Atlas", load(70, None)), worker("Kestrel", load(80, None))]);
        assert_eq!(order(&steps, false), ["atlas", "kestrel", ""]);
        assert_eq!(why(&steps, false), "Picked Atlas: as good as Kestrel, which is ahead of this machine: CPUs 80% idle, against 60% here.");
    }

    /// A machine from before the disk was read, or one that says no load at all.
    #[test]
    fn placement_takes_a_disk_it_is_not_told_of_as_neither_full_nor_empty() {
        let with = |here: Option<Disk>, there: Option<Disk>| machines(load(80, here), vec![worker("Atlas", load(80, there))]);
        assert_eq!(order(&with(None, disk(400, 1000)), true), ["atlas", ""]);
        assert_eq!(why(&with(None, disk(400, 1000)), true), "Picked Atlas: 400 GB of disk free, and this machine doesn’t say.");
        assert_eq!(order(&with(disk(8, 1000), None), true), ["atlas", ""]);
        assert_eq!(why(&with(disk(8, 1000), None), true), "Picked Atlas: this machine’s disk is short of room, with 8.0 GB free.");
        // Against one getting full, or another that doesn't say, nothing to go by.
        assert_eq!(order(&with(disk(40, 1000), None), true), ["", "atlas"]);
        assert_eq!(order(&with(None, disk(40, 1000)), true), ["", "atlas"]);
        assert_eq!(order(&with(None, None), true), ["", "atlas"]);
    }

    /// A machine from before idle time was read, one whose server just started, or one that says no
    /// load at all: neither calm nor strained, whatever its load average.
    #[test]
    fn placement_takes_idle_time_it_is_not_told_of_as_neither_calm_nor_strained() {
        for unsaid in [None, load(None, None)] {
            let with = |idle: u32| machines(unsaid.clone(), vec![worker("Atlas", load(idle, None))]);
            assert_eq!(why(&with(60), false), "Picked Atlas: CPUs 60% idle, and this machine doesn’t say.");
            assert_eq!(why(&with(20), false), "Picked this machine: little sets it apart from Atlas, so it stays here.");
            assert_eq!(why(&with(5), false), "Picked this machine: Atlas’s CPUs are only 5% idle.");
        }
    }

    #[test]
    fn a_machine_picked_after_others_refused_says_what_they_said() {
        let view = machines(load(20, None), vec![worker("Atlas", load(60, None))]);
        let said = ["Atlas: There's no account named work.".to_string()];
        assert_eq!(why_picked(&candidates(&view, true), 1, true, &said), "Picked this machine: Atlas came first and couldn’t start it. Atlas: There's no account named work.");
    }

    /// A remote start may be a helper, while todos stay here. Errors say
    /// with it, and what it says back is said to be its.
    #[test]
    fn a_start_on_another_device_takes_a_prompt_and_says_whose_words_are_whose() {
        let Cmd::Start(s) = Cli::try_parse_from(["codealong", "start", "--device", "mini", "--prompt", "Fix it", "--worktree", "~/projects/northwind", "--in", "background"]).unwrap().cmd else { panic!() };
        assert_eq!((s.device.as_deref(), s.worktree.as_str(), s.place.as_deref()), (Some("mini"), "~/projects/northwind", Some("background")));
        assert!(Cli::try_parse_from(["codealong", "start", "--device", "mini", "--chat", "--prompt", "What's new?"]).is_ok());
        assert!(Cli::try_parse_from(["codealong", "start", "--device", "mini", "--helper", "--report", "--prompt", "Review it"]).is_ok());
        for other in [&["--todo", "t-a"][..], &["--todo", "t-a", "--take"]] {
            let line: Vec<&str> = ["codealong", "start", "--device", "mini"].into_iter().chain(other.iter().copied()).collect();
            assert!(Cli::try_parse_from(line).is_err(), "{other:?}");
        }
        let said = |e: &str| device_said(anyhow!("{e}"), "Mini").to_string();
        assert_eq!(said("There's no account named claude9."), "Mini: There's no account named claude9.");
        assert_eq!(said("Remote control is off on Mini; turn it on there in Settings › Devices."), "Remote control is off on Mini; turn it on there in Settings › Devices.");
        assert_eq!(said("Codealong on this device doesn't know how to start-pick yet; update it here."), "Codealong on Mini is from before it could be asked to start a session by the command: update it there.");
        assert!(said("Codealong doesn't know how to start-pick.").starts_with("The Codealong that's running is older than this command"));
        assert!(said(&format!("{}: unknown variant `run`", server::UNKNOWN_REQUEST)).starts_with("The Codealong that's running is older than this command"));
    }

    /// A start says the session it started and, when there's something to do next, that too: a
    /// Codex start whose turn may not have gone named only its session.
    #[test]
    fn a_start_says_its_session_and_what_to_do_next() {
        let started = |key: Option<&str>, message: Option<&str>| start::Started { key: key.map(String::from), message: message.map(String::from) };
        let look = "Codealong asked Codex to start a turn with this and didn't hear how it went: look there before sending it again.";
        assert_eq!(started_line(&started(Some("codex:codex:t1"), Some(look)), ""), format!("Started codex:codex:t1. {look}"));
        assert_eq!(started_line(&started(Some("codex:codex:t1"), None), " on Mini"), "Started codex:codex:t1 on Mini.");
        assert_eq!(started_line(&started(None, Some("A new Codex thread is open in northwind.")), ""), "A new Codex thread is open in northwind.");
        assert_eq!(started_line(&started(None, None), " on Mini"), "Started on Mini.");
    }

    /// An agent reads a start's answer as JSON, which named only the session: a bot whose helper went
    /// to another machine had told it it was on this one.
    #[test]
    fn a_start_names_the_machine_it_went_to_and_why() {
        let started = start::Started { key: Some("@0a1b2c3d4e:claude:claude:s1".into()), message: None };
        let json = |device: Option<&str>, why: Option<&str>| -> Value { serde_json::from_str(&started_said(&started, device, why.map(String::from), true).unwrap()).unwrap() };
        let picked = "Picked Atlas: CPUs 90% idle, against 5% here.";
        assert_eq!(json(Some("Atlas"), Some(picked)), serde_json::json!({ "key": "@0a1b2c3d4e:claude:claude:s1", "message": null, "device": "Atlas", "why": picked }));
        // Named by the command or a bot's setting, it needs no why; one that stayed here says no device.
        assert_eq!(json(Some("Atlas"), None), serde_json::json!({ "key": "@0a1b2c3d4e:claude:claude:s1", "message": null, "device": "Atlas" }));
        let stayed = "Picked this machine: no other machine is ready to take it.";
        assert_eq!(json(None, Some(stayed)), serde_json::json!({ "key": "@0a1b2c3d4e:claude:claude:s1", "message": null, "why": stayed }));
        assert_eq!(json(None, None), serde_json::json!({ "key": "@0a1b2c3d4e:claude:claude:s1", "message": null }));
        assert_eq!(started_said(&started, Some("Atlas"), Some(picked.into()), false).unwrap(), format!("{picked}\nStarted @0a1b2c3d4e:claude:claude:s1 on Atlas."));
        assert_eq!(started_said(&started, None, None, false).unwrap(), "Started @0a1b2c3d4e:claude:claude:s1.");
    }

    fn target_cfg(socket: &Path) -> crate::config::Config {
        crate::config::load_text(&format!(
            r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work", "kestrel"]

            [harnesses.claude]
            effort = "medium"

            [[accounts]]
            name = "personal"
            harness = "claude"
            home = "~/.personal"

            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
            effort = "high"

            [[accounts]]
            name = "kestrel"
            harness = "codex"
            home = "~/.kestrel"

            [[routing.groups]]
            name = "team"
            strategy = "fallback"
            boundary = true
            [[routing.groups.members]]
            account = "work"
            model = "sonnet"
            effort = "low"

            [[routing.groups]]
            name = "personal-only"
            strategy = "fallback"
            [[routing.groups.members]]
            account = "personal"

            [[projects]]
            name = "Northwind"
            default = "team"
            "#,
            socket.display()
        ))
        .unwrap()
    }

    fn parse_start(args: &[&str]) -> StartArgs {
        let Cmd::Start(a) = Cli::try_parse_from(["codealong", "start"].into_iter().chain(args.iter().copied())).unwrap().cmd else {
            panic!("expected start command");
        };
        a
    }

    #[test]
    fn destination_resolves_builtin_places_and_configured_session_target() {
        let dir = crate::fixtures::scratch("start-dest");
        let cfg = target_cfg(&dir.join("atlas.sock"));
        let engine = crate::engine::Handle::for_tests_extracted(crate::model::Board::default());
        let mut c = Client::over_server(engine.clone(), Some(cfg.clone()), None);

        assert!(matches!(resolve_destination(&mut c, None).unwrap(), Destination::BuiltIn(None)));
        assert!(matches!(resolve_destination(&mut c, Some("terminal")).unwrap(), Destination::BuiltIn(Some(Place::Terminal))));
        assert!(matches!(resolve_destination(&mut c, Some("CODEALONG")).unwrap(), Destination::BuiltIn(Some(Place::Codealong))));
        assert!(matches!(resolve_destination(&mut c, Some("Atlas Desktop")).unwrap(), Destination::Target(ref t) if t.name == "Atlas Desktop"));
        assert!(matches!(resolve_destination(&mut c, Some("atlas-desktop")).unwrap(), Destination::Target(ref t) if t.name == "Atlas Desktop"));
        assert!(matches!(resolve_destination(&mut c, Some("ATLAS-DESKTOP")).unwrap(), Destination::Target(ref t) if t.name == "Atlas Desktop"));

        let err = resolve_destination(&mut c, Some("elsewhere")).unwrap_err().to_string();
        assert!(err.contains("atlas-desktop (\"Atlas Desktop\")"), "{err}");

        // Without a configured target, the error points to [apps.session_target].
        let mut plain = Client::over_server(engine.clone(), Some(crate::config::Config::default()), None);
        let err = resolve_destination(&mut plain, Some("atlas-desktop")).unwrap_err().to_string();
        assert!(err.contains("[apps.session_target]"), "{err}");

        // A built-in place name always stays a built-in place even if a target is named after it.
        let mut colliding = cfg;
        colliding.apps.session_target.as_mut().unwrap().name = "Terminal".into();
        let mut c = Client::over_server(engine, Some(colliding), None);
        assert!(matches!(resolve_destination(&mut c, Some("terminal")).unwrap(), Destination::BuiltIn(Some(Place::Terminal))));
    }

    #[test]
    fn target_start_refuses_unsupported_options_and_agent_callers() {
        let dir = crate::fixtures::scratch("start-target-refuse");
        let work = dir.join("northwind-app");
        std::fs::create_dir_all(&work).unwrap();
        let cfg = target_cfg(&dir.join("atlas.sock"));
        let engine = crate::engine::Handle::for_tests_extracted(crate::model::Board::default());

        let work_s = work.to_string_lossy().into_owned();
        for (args, needle) in [
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--helper", "--prompt", "Review"], "--helper"),
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--helper", "--report", "--prompt", "Review"], "--helper"),
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--device", "mini", "--prompt", "Review"], "--device"),
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--todo", "t-1"], "--todo"),
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--todo", "t-1", "--take"], "--todo"),
            (vec!["--in", "atlas-desktop", "--worktree", &work_s, "--new-worktree", "--prompt", "Review"], "--new-worktree"),
            (vec!["--in", "atlas-desktop", "--chat", "--prompt", "Review"], "--chat"),
        ] {
            let mut c = Client::over_server(engine.clone(), Some(cfg.clone()), None);
            let a = parse_start(&args);
            let err = start_cmd(&mut c, &a, false).unwrap_err().to_string();
            assert!(err.contains(needle), "{args:?} -> {err}");
        }

        // An agent session (via find_me) is refused before touching the socket.
        let mut agent = Client::over_server(engine.clone(), Some(cfg.clone()), Some("claude:work:s1"));
        let a = parse_start(&["--in", "atlas-desktop", "--worktree", &work_s, "--account", "work", "--prompt", "Check tests"]);
        let err = start_cmd(&mut agent, &a, false).unwrap_err().to_string();
        assert!(err.contains("Only your user"), "{err}");

        // A session caught only by the server's AccountCheck (e.g. shared ACP adapter) is refused too.
        let (snap_b, _) = engine.snapshot();
        let b_val = serde_json::to_value(&*snap_b).unwrap();
        let mut adapter_caller = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg)),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: Some((None, None)),
            active_archived: None,
            elsewhere: None,
            veiled: None,
            apart: Vec::new(),
            mock_ask: Some(Box::new(move |req| match req {
                server::Request::Board => Some(Ok(b_val.clone())),
                server::Request::AccountCheck { .. } => Some(Ok(serde_json::json!({ "found": true, "how": "process", "account": "kestrel", "harness": "codex", "groups": [] }))),
                _ => None,
            })),
        };
        let err = start_cmd(&mut adapter_caller, &a, false).unwrap_err().to_string();
        assert!(err.contains("Only your user"), "{err}");
    }

    #[test]
    fn target_start_validates_folder_accounts_groups_and_tuning() {
        let dir = crate::fixtures::scratch("start-target-validate");
        let worktree = dir.join("northwind-app");
        let subdir = worktree.join("src");
        let scratch = dir.join("scratch-folder");
        let file = worktree.join("notes.txt");
        let chats = dir.join("chats");
        std::fs::create_dir_all(&subdir).unwrap();
        std::fs::create_dir_all(&scratch).unwrap();
        std::fs::create_dir_all(&chats).unwrap();
        std::fs::write(&file, "hi").unwrap();

        let mut wt_lane = crate::fixtures::lane(worktree.to_str().unwrap(), vec![]);
        wt_lane.project = "Northwind".into();
        let mut chats_lane = crate::fixtures::lane(chats.to_str().unwrap(), vec![]);
        chats_lane.starts_chats = true;
        let signed = |account: &str, ok: bool| crate::signin::SignIn { account: account.into(), commercial: ok, verified: ok, ..Default::default() };
        let board = crate::model::Board {
            lanes: vec![wt_lane, chats_lane],
            sign_ins: vec![signed("work", true)],
            ..Default::default()
        };
        let engine = crate::engine::Handle::for_tests_extracted(board);
        let cfg = target_cfg(&dir.join("atlas.sock"));

        // Subdirectory inside a known worktree resolves to the worktree root and keeps its project.
        let mut c = Client::over_server(engine.clone(), Some(cfg.clone()), None);
        let resolved = resolve_target_folder(&mut c, subdir.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert_eq!(resolved.cwd, worktree.to_string_lossy());
        assert_eq!(resolved.project.as_deref(), Some("Northwind"));
        assert!(!resolved.unlisted_git);

        // Arbitrary existing non-git folder outside any board worktree succeeds and canonicalizes.
        let resolved = resolve_target_folder(&mut c, scratch.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert_eq!(resolved.cwd, dunce::canonicalize(&scratch).unwrap().to_string_lossy());
        assert_eq!(resolved.project, None);
        assert!(!resolved.unlisted_git);

        // A child folder under a plain Origin::Folder lane (like /tmp in Elsewhere or a project's
        // configured folder) keeps its own cwd instead of collapsing up to the parent lane, while
        // still carrying a configured project's name for boundary/default routing.
        let elsewhere_root = dir.join("scratch-root");
        let elsewhere_child = elsewhere_root.join("ca-check");
        let docs_root = dir.join("northwind-docs");
        let docs_child = docs_root.join("specs");
        std::fs::create_dir_all(&elsewhere_child).unwrap();
        std::fs::create_dir_all(&docs_child).unwrap();
        let mut elsewhere_lane = crate::fixtures::lane(elsewhere_root.to_str().unwrap(), vec![]);
        elsewhere_lane.origin = crate::model::Origin::Folder;
        elsewhere_lane.project = crate::model::ELSEWHERE.into();
        let mut docs_lane = crate::fixtures::lane(docs_root.to_str().unwrap(), vec![]);
        docs_lane.origin = crate::model::Origin::Folder;
        docs_lane.project = "Northwind".into();
        let folder_board = crate::model::Board {
            lanes: vec![elsewhere_lane, docs_lane],
            sign_ins: vec![signed("work", true)],
            ..Default::default()
        };
        let mut c_folders = Client::over_server(crate::engine::Handle::for_tests_extracted(folder_board), Some(cfg.clone()), None);
        let child = resolve_target_folder(&mut c_folders, elsewhere_child.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert_eq!(child.cwd, dunce::canonicalize(&elsewhere_child).unwrap().to_string_lossy());
        assert_eq!(child.project, None);
        let exact = resolve_target_folder(&mut c_folders, elsewhere_root.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert_eq!(exact.cwd, elsewhere_root.to_string_lossy());
        let proj_child = resolve_target_folder(&mut c_folders, docs_child.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert_eq!(proj_child.cwd, dunce::canonicalize(&docs_child).unwrap().to_string_lossy());
        assert_eq!(proj_child.project.as_deref(), Some("Northwind"));
        assert!(!proj_child.unlisted_git);
        assert_eq!(
            pick_target_account(&mut c_folders, &cfg, cfg.apps.session_target.as_ref().unwrap(), "auto", proj_child.project.as_deref(), None, None).unwrap().0,
            "work"
        );
        // A configured project folder with `.git` at its root (e.g. a local-only git repo) still
        // routes children via `--account auto` instead of falsely treating them as unlisted checkouts.
        std::fs::create_dir_all(docs_root.join(".git")).unwrap();
        let proj_child_git = resolve_target_folder(&mut c_folders, docs_child.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert!(!proj_child_git.unlisted_git && proj_child_git.project.as_deref() == Some("Northwind"));
        let docs_auto = parse_start(&["--in", "atlas-desktop", "--worktree", docs_child.to_str().unwrap(), "--prompt", "Check specs", "--dry-run"]);
        start_cmd(&mut c_folders, &docs_auto, false).unwrap();

        // Nested checkout inside a known worktree is refused rather than silently dropping its project/boundary.
        let nested = worktree.join(".claude").join("worktrees").join("fix");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::write(nested.join(".git"), "gitdir: /tmp/example").unwrap();
        let nested_auto = parse_start(&["--in", "atlas-desktop", "--worktree", nested.to_str().unwrap(), "--prompt", "Check tests", "--dry-run"]);
        let err = start_cmd(&mut c, &nested_auto, false).unwrap_err().to_string();
        assert!(err.contains("checkout the board doesn't list yet"), "{err}");

        // Sibling git checkout with no lane refuses `--account auto` so a project's boundary isn't bypassed,
        // while an explicit `--account` still works.
        let sibling = dir.join("northwind-sibling");
        std::fs::create_dir_all(sibling.join(".git")).unwrap();
        let sibling_resolved = resolve_target_folder(&mut c, sibling.to_str().unwrap(), "Atlas Desktop").unwrap();
        assert!(sibling_resolved.unlisted_git && sibling_resolved.project.is_none());
        let sibling_auto = parse_start(&["--in", "atlas-desktop", "--worktree", sibling.to_str().unwrap(), "--prompt", "Check tests", "--dry-run"]);
        let err = start_cmd(&mut c, &sibling_auto, false).unwrap_err().to_string();
        assert!(err.contains("git checkout the board doesn't list yet") && err.contains("--account"), "{err}");
        let sibling_explicit = parse_start(&["--in", "atlas-desktop", "--worktree", sibling.to_str().unwrap(), "--account", "work", "--prompt", "Check tests", "--dry-run"]);
        start_cmd(&mut c, &sibling_explicit, false).unwrap();

        // A board that is still loading refuses rather than silently dropping the project/boundary.
        let mut loading_client = Client {
            app: None,
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg.clone())),
            board: Some(crate::model::Board { loading: true, ..Default::default() }),
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: Some((None, None)),
            active_archived: None,
            elsewhere: None,
            veiled: None,
            apart: Vec::new(),
            mock_ask: None,
        };
        let loading_auto = parse_start(&["--in", "atlas-desktop", "--worktree", scratch.to_str().unwrap(), "--prompt", "Check tests", "--dry-run"]);
        let err = start_cmd(&mut loading_client, &loading_auto, false).unwrap_err().to_string();
        assert!(err.contains("still reading its worktrees"), "{err}");

        // Non-existent path, file path (inside or outside a worktree), and starts_chats lane fail.
        assert!(resolve_target_folder(&mut c, dir.join("missing").to_str().unwrap(), "Atlas Desktop").unwrap_err().to_string().contains("isn't there"));
        assert!(resolve_target_folder(&mut c, file.to_str().unwrap(), "Atlas Desktop").unwrap_err().to_string().contains("isn't a folder"));
        assert!(resolve_target_folder(&mut c, chats.to_str().unwrap(), "Atlas Desktop").unwrap_err().to_string().contains("existing local worktree or folder"));

        // Account validation: allowed, disallowed, unknown, auto (project boundary group), and non-overlapping group.
        let target = cfg.apps.session_target.as_ref().unwrap();
        assert_eq!(pick_target_account(&mut c, &cfg, target, "work", Some("Northwind"), None, None).unwrap(), ("work".into(), None, None));
        assert_eq!(
            pick_target_account(&mut c, &cfg, target, "auto", Some("Northwind"), None, None).unwrap(),
            ("work".into(), Some("sonnet".into()), Some("low".into()))
        );
        // Outside Northwind, auto picks from target.accounts (skipping personal, which isn't listed).
        let (picked_acct, _, _) = pick_target_account(&mut c, &cfg, target, "auto", None, None, None).unwrap();
        assert!(target.accounts.contains(&picked_acct), "{picked_acct}");

        let err = pick_target_account(&mut c, &cfg, target, "personal", None, None, None).unwrap_err().to_string();
        assert!(err.contains("work or kestrel") && err.contains("personal"), "{err}");
        let err = pick_target_account(&mut c, &cfg, target, "ghost", None, None, None).unwrap_err().to_string();
        assert!(err.contains("no account named ghost"), "{err}");
        let err = pick_target_account(&mut c, &cfg, target, "personal-only", None, None, None).unwrap_err().to_string();
        assert!(err.contains("personal-only") && err.contains("Atlas Desktop"), "{err}");

        // Boundary group whose member doesn't qualify fails cleanly.
        let unverified = crate::engine::Handle::for_tests_extracted(crate::model::Board {
            sign_ins: vec![signed("work", false)],
            ..Default::default()
        });
        let mut c_unv = Client::over_server(unverified, Some(cfg.clone()), None);
        let err = pick_target_account(&mut c_unv, &cfg, target, "team", None, None, None).unwrap_err().to_string();
        assert!(err.contains("boundary team"), "{err}");

        // Dry run validates everything and succeeds without a listening socket; prompt-file works too.
        let prompt_path = dir.join("prompt.txt");
        std::fs::write(&prompt_path, "Inspect the filters").unwrap();
        let a = parse_start(&["--in", "atlas-desktop", "--worktree", scratch.to_str().unwrap(), "--account", "work", "--prompt-file", prompt_path.to_str().unwrap(), "--dry-run"]);
        start_cmd(&mut c, &a, true).unwrap();

        // Missing prompt or whitespace-only prompt fails cleanly.
        let no_prompt = parse_start(&["--in", "atlas-desktop", "--worktree", scratch.to_str().unwrap(), "--account", "work"]);
        assert!(start_cmd(&mut c, &no_prompt, false).unwrap_err().to_string().contains("--prompt"));
        let blank_prompt = parse_start(&["--in", "atlas-desktop", "--worktree", scratch.to_str().unwrap(), "--account", "work", "--prompt", "   "]);
        assert!(start_cmd(&mut c, &blank_prompt, false).unwrap_err().to_string().contains("Write a first prompt"));

        // Direct hand-edit with relative socket fails at send time even on --dry-run.
        let mut bad_cfg = cfg;
        bad_cfg.apps.session_target.as_mut().unwrap().socket = "relative.sock".into();
        let mut c_bad = Client::over_server(engine, Some(bad_cfg), None);
        assert!(start_cmd(&mut c_bad, &a, false).unwrap_err().to_string().contains("absolute"));
    }

    #[test]
    #[cfg(unix)]
    fn target_start_delivers_over_socket_honors_receipt_and_reports_refusal_verbatim() {
        use std::io::{BufRead, BufReader, Write};

        let dir = crate::fixtures::scratch("start-target-e2e");
        let scratch = dir.join("scratch-folder");
        std::fs::create_dir_all(&scratch).unwrap();
        let sock = dir.join("atlas.sock");
        let cfg = target_cfg(&sock);
        let engine = crate::engine::Handle::for_tests_extracted(crate::model::Board::default());

        let listener = crate::os::sock::UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let replies = [
                "{\"ok\":true}\n",
                "{\"ok\":true,\"receiptId\":\"r-77\"}\n",
                "{\"ok\":false,\"error\":\"Declined: untrusted folder\"}\n",
            ];
            let mut requests = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                requests.push(serde_json::from_str::<Value>(&line).unwrap());
                stream.write_all(reply.as_bytes()).unwrap();
            }
            requests
        });

        let mut c = Client::over_server(engine, Some(cfg), None);
        let a = parse_start(&[
            "--in", "atlas-desktop",
            "--worktree", scratch.to_str().unwrap(),
            "--account", "work",
            "--model", "sonnet",
            "--effort", "low",
            "--prompt", "Check the scratch folder",
        ]);
        start_cmd(&mut c, &a, false).unwrap();
        start_cmd(&mut c, &a, true).unwrap();
        let refused = start_cmd(&mut c, &a, false).unwrap_err().to_string();
        assert_eq!(refused, "Atlas Desktop: Declined: untrusted folder");

        let requests = server.join().unwrap();
        assert_eq!(requests.len(), 3);
        let expected_cwd = dunce::canonicalize(&scratch).unwrap().to_string_lossy().into_owned();
        assert_eq!(requests[0]["version"], 1);
        assert_eq!(requests[0]["cwd"], expected_cwd);
        assert_eq!(requests[0]["account"], "work");
        assert_eq!(requests[0]["harness"], "claude");
        assert_eq!(requests[0]["model"], "sonnet");
        assert_eq!(requests[0]["effort"], "low");
        assert_eq!(requests[0]["prompt"], "Check the scratch folder");

        // Output never fakes a session key and preserves any receipt fields returned by the app.
        let plain = target_started("Atlas Desktop", "work", "claude", &expected_cwd, Default::default());
        assert_eq!(plain.key, None);
        assert!(plain.receipt.is_empty());
        assert!(plain.message.contains("without a Codealong session key"));

        let mut receipt = crate::session_target::Receipt::new();
        receipt.insert("receiptId".into(), Value::String("r-77".into()));
        let with_receipt = target_started("Atlas Desktop", "work", "claude", &expected_cwd, receipt);
        assert_eq!(with_receipt.key, None);
        assert_eq!(with_receipt.receipt.get("receiptId"), Some(&Value::String("r-77".into())));
        assert!(with_receipt.message.contains("receiptId=r-77") && with_receipt.message.contains("not a Codealong session key"));
    }
}
