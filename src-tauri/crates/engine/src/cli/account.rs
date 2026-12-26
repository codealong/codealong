//! `codealong accounts`, `codealong mcp` and `codealong account check`: the configured accounts
//! with their sign-ins and usage, the services their agents reach, and which account the session
//! running the command is on.
//!
//! A guard hook runs `account check` before every command and gives it 3 seconds in all
//! (`CHECK_WAIT`, caller.rs `CHECK_BUDGET`), so it asks the server one question, which caller.rs
//! `account_check_on` answers, and `main` makes no `Client` for it; only with no server, or one
//! from before the question, does it look for itself as `whoami` does (`account_check_here`). Its
//! exit code is the answer (`AccountCmd::Check`), and a repository's guard hook reads what it
//! prints as JSON (`AccountCheck`) by the names its fields have: they don't change.

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::json;

use crate::caller::{account_check_for, account_of_session_with, AccountCheck, PROVIDER_WAIT};
use crate::config::{AccountCfg, Config};
use crate::model::Board;
use crate::server::{self, Request};
use crate::start;
use crate::usage;
use crate::util::now_ms;

use super::*;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AccountRow {
    name: String,
    harness: String,
    command: Option<String>,
    signed_in: bool,
    email: Option<String>,
    /// What it's signed in to, for a harness that brings other providers' sign-ins (OpenCode).
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in_note: Option<String>,
    /// Turned off in config.toml: Codealong starts nothing on it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    disabled: bool,
    /// Its command line, when it isn't on this Mac: it starts nothing that needs it.
    #[serde(skip_serializing_if = "Option::is_none")]
    missing_cli: Option<String>,
    home: String,
    /// The plan limits, when read: label, percent used, when it resets.
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Vec<MeterRow>>,
    /// How much of the tightest limit is left, when read.
    #[serde(skip_serializing_if = "Option::is_none")]
    room: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage_error: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeterRow {
    label: String,
    window: String,
    percent: f64,
    resets_at: Option<i64>,
}

/// Each account as `usage::describe` has it: the server's (`Request::Accounts`), which keeps what
/// your shell said of their command lines, else this command's own, which starts a login shell
/// for each command line the PATH misses (`detect::shell_finds`): half a second each time.
fn described(c: &Client, cfg: &Config) -> Result<Vec<crate::model::AccountInfo>> {
    if c.app.is_some() {
        match server::ask(&Request::Accounts) {
            Some(Ok(v)) => return serde_json::from_value(v).context("reading the server's accounts"),
            // A server older than the request, or one gone since it answered: this command looks itself.
            Some(Err(e)) if !e.starts_with(server::UNKNOWN_REQUEST) => bail!("{e}"),
            _ => {}
        }
    }
    Ok(usage::describe_all(&cfg.accounts))
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct GroupRow {
    name: String,
    strategy: String,
    members: Vec<GroupMemberRow>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    boundary: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    boundary_name: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    auto: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    projects: Vec<String>,
    /// What `codealong start --account <group>` would pick now, when board or usage data is read.
    #[serde(skip_serializing_if = "Option::is_none")]
    pick: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pick_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exhausted: Option<ExhaustedRow>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct BoundaryRow {
    name: String,
    accounts: Vec<String>,
    require_commercial: bool,
    decisions: String,
    emblems: String,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct GroupMemberRow {
    account: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exhausted: Option<ExhaustedRow>,
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct ExhaustedRow {
    limit: String,
    resets_at: i64,
}

pub(super) fn accounts(c: &mut Client, with_usage: bool, groups: bool, json: bool) -> Result<()> {
    let cfg = c.cfg()?.clone();
    if groups {
        let now = now_ms();
        let fallback_board;
        let board = if c.app.is_some() {
            Some(c.board()?)
        } else if with_usage {
            fallback_board = Board { usage: usage::read_all(&cfg.accounts), ..Board::default() };
            Some(&fallback_board)
        } else {
            None
        };
        let rows = group_rows(&cfg, board, now);
        if json {
            return print_json(&rows);
        }
        print!("{}", group_table(&rows, now));
        return Ok(());
    }
    let mut rows: Vec<AccountRow> = described(c, &cfg)?
        .into_iter()
        .map(|info| AccountRow { name: info.name, harness: info.harness, command: info.command, signed_in: info.signed_in, email: info.email, sign_in_note: info.sign_in_note, disabled: info.disabled, missing_cli: info.missing_cli, home: info.home, usage: None, room: None, usage_error: None })
        .collect();
    if with_usage {
        let usages = match c.app.is_some() {
            true => c.board()?.usage.clone(),
            false => usage::read_all(&cfg.accounts),
        };
        for u in usages {
            let Some(row) = rows.iter_mut().find(|r| r.name == u.account) else { continue };
            if u.error.is_some() && u.meters.is_empty() {
                row.usage_error = u.error.clone();
                continue;
            }
            row.room = u.meters.iter().map(|m| 100.0 - m.percent).fold(None, |acc: Option<f64>, x| Some(acc.map_or(x, |a| a.min(x))));
            row.usage = Some(u.meters.iter().map(|m| MeterRow { label: m.label.clone(), window: m.window.clone(), percent: m.percent, resets_at: m.resets_at }).collect());
        }
    }
    if json {
        return print_json(&rows);
    }
    let now = now_ms();
    let table: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let usage = match (&r.usage, &r.usage_error) {
                (Some(ms), _) => ms.iter().map(|m| format!("{} {:.0}%{}", m.label, m.percent, m.resets_at.map(|t| format!(" (resets in {})", ago(t - now))).unwrap_or_default())).collect::<Vec<_>>().join(", "),
                (None, Some(e)) => e.clone(),
                _ => String::new(),
            };
            let sign_in = match (r.disabled, r.signed_in) {
                (true, _) => "turned off",
                (false, true) => "signed in",
                (false, false) => "not signed in",
            };
            let sign_in = r.missing_cli.as_ref().map_or_else(|| sign_in.to_string(), |cli| format!("{sign_in}, no {cli}"));
            vec![r.name.clone(), r.harness.clone(), sign_in, r.sign_in_note.clone().or_else(|| r.email.clone()).unwrap_or_default(), usage]
        })
        .collect();
    print!("{}", table_text(&["ACCOUNT", "HARNESS", "SIGN-IN", "EMAIL", "USAGE"], table));
    Ok(())
}

/// An account on one of your other Macs, as `accounts --devices` lists it.
#[derive(Serialize, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
struct DeviceAccountRow {
    device: String,
    /// The Mac isn't connected now: this is as it last said.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    away: bool,
    account: String,
    harness: crate::model::Harness,
    #[serde(skip_serializing_if = "Option::is_none")]
    plan: Option<String>,
    /// Whether it's signed in there, as its usage says (`Usage::signed_in`): null where that
    /// can't say (still reading, a harness with no limits to read).
    signed_in: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    organization: Option<String>,
}

/// Each linked Mac's accounts, as their usage came from it (`DeviceView::usage`), in the order the
/// Macs were linked.
fn device_account_rows(view: &server::DevicesSummary) -> Vec<DeviceAccountRow> {
    view.devices
        .iter()
        .flat_map(|d| {
            d.device.usage.iter().map(|u| DeviceAccountRow {
                device: d.device.name.clone(),
                away: !d.device.online,
                account: u.account.clone(),
                harness: u.harness,
                plan: u.plan.clone(),
                signed_in: u.signed_in(),
                email: u.signed_in_as.as_ref().and_then(|w| w.email.clone()),
                organization: u.signed_in_as.as_ref().and_then(|w| w.organization_name.clone().or_else(|| w.organization.clone())),
            })
        })
        .collect()
}

/// `codealong accounts --devices`.
pub(super) fn accounts_on_devices(json: bool) -> Result<()> {
    let view = super::devices::ask_devices_summary()?;
    if !view.enabled {
        bail!("Devices are off on this Mac (Settings › Devices).");
    }
    let rows = device_account_rows(&view);
    if json {
        return print_json(&rows);
    }
    if rows.is_empty() {
        println!("{}", if view.devices.is_empty() { "No other Mac is linked." } else { "Your other Macs haven't said what accounts they have." });
        return Ok(());
    }
    let table = rows
        .iter()
        .map(|r| {
            let device = if r.away { format!("{} (away)", r.device) } else { r.device.clone() };
            let sign_in = match r.signed_in {
                Some(true) => "signed in",
                Some(false) => "not signed in",
                None => "",
            };
            vec![device, r.account.clone(), r.harness.word().to_string(), r.plan.clone().unwrap_or_default(), sign_in.to_string(), r.email.clone().unwrap_or_default()]
        })
        .collect();
    print!("{}", table_text(&["DEVICE", "ACCOUNT", "HARNESS", "PLAN", "SIGN-IN", "EMAIL"], table));
    Ok(())
}

/// Configured routing groups (`codealong accounts --groups`), with each group's strategy,
/// members, boundary flag, projects that default to it, and current pick/exhaustion when `board`
/// is available.
fn group_rows(cfg: &Config, board: Option<&Board>, now: i64) -> Vec<GroupRow> {
    let auto_name = cfg.routing.auto.trim();
    let ex_of = |account: &str, model: Option<&str>| {
        board
            .and_then(|b| crate::exhausted::check(b, cfg, account, model, now))
            .map(|o| ExhaustedRow { limit: crate::exhausted::limit_noun(o.meter.as_deref()), resets_at: o.resets_at })
    };
    cfg.routing
        .groups
        .iter()
        .map(|g| {
            let name = g.name.trim().to_string();
            let members: Vec<GroupMemberRow> = if g.members.is_empty() {
                cfg.accounts
                    .iter()
                    .filter(|a| !a.disabled)
                    .map(|a| GroupMemberRow { account: a.name.clone(), model: None, effort: None, exhausted: ex_of(&a.name, None) })
                    .collect()
            } else {
                g.members
                    .iter()
                    .map(|m| {
                        let account = m.account.trim().to_string();
                        let model = Some(m.model.trim()).filter(|s| !s.is_empty()).map(String::from);
                        let effort = Some(m.effort.trim()).filter(|s| !s.is_empty()).map(String::from);
                        let exhausted = ex_of(&account, model.as_deref());
                        GroupMemberRow { account, model, effort, exhausted }
                    })
                    .collect()
            };
            let projects: Vec<String> = cfg.projects.iter().filter(|p| p.default.as_deref().map(str::trim) == Some(name.as_str())).map(|p| p.name.clone()).collect();
            let picked = board.and_then(|b| start::resolve_group(cfg, Some(b), &name, None, &[], None, None, false, now, |_| true)).and_then(Result::ok);
            let (pick, pick_model, exhausted) = match picked {
                Some(p) => {
                    let ex = ex_of(&p.account, p.model.as_deref());
                    (Some(p.account), p.model, ex)
                }
                None => (None, None, None),
            };
            let in_boundary = crate::boundary::of_group(cfg, g).map(|b| b.name.trim().to_string());
            GroupRow {
                name: name.clone(),
                strategy: g.strategy.word().to_string(),
                members,
                boundary: in_boundary.is_some(),
                boundary_name: in_boundary,
                auto: !auto_name.is_empty() && auto_name == name,
                projects,
                pick,
                pick_model,
                exhausted,
            }
        })
        .collect()
}

fn group_table(rows: &[GroupRow], now: i64) -> String {
    if rows.is_empty() {
        return "No routing groups configured in config.toml (`[[routing.groups]]`).\n".into();
    }
    let table: Vec<Vec<String>> = rows
        .iter()
        .map(|r| {
            let strategy = match &r.boundary_name {
                Some(b) if b == &r.name => format!("{}, boundary", r.strategy),
                Some(b) => format!("{}, boundary: {b}", r.strategy),
                None => r.strategy.clone(),
            };
            let members = r
                .members
                .iter()
                .map(|m| match (&m.model, &m.effort) {
                    (Some(model), Some(effort)) => format!("{} ({model}, {effort})", m.account),
                    (Some(model), None) => format!("{} ({model})", m.account),
                    (None, Some(effort)) => format!("{} ({effort})", m.account),
                    (None, None) => m.account.clone(),
                })
                .collect::<Vec<_>>()
                .join(", ");
            let mut defaults = Vec::new();
            if r.auto {
                defaults.push("auto".to_string());
            }
            defaults.extend(r.projects.iter().cloned());
            let now_col = match (&r.pick, &r.pick_model, &r.exhausted) {
                (Some(p), m, Some(ex)) => {
                    let who = m.as_ref().map_or_else(|| p.clone(), |m| format!("{p} ({m})"));
                    format!("{who} ({}, resets in {})", ex.limit, crate::exhausted::in_words(ex.resets_at - now))
                }
                (Some(p), Some(m), None) => format!("{p} ({m})"),
                (Some(p), None, None) => p.clone(),
                (None, _, _) => String::new(),
            };
            vec![r.name.clone(), strategy, members, defaults.join(", "), now_col]
        })
        .collect();
    table_text(&["GROUP", "STRATEGY", "MEMBERS", "DEFAULT FOR", "NOW"], table)
}

pub(super) fn accounts_boundaries(c: &mut Client, json: bool) -> Result<()> {
    let cfg = c.cfg()?.clone();
    let rows: Vec<BoundaryRow> = cfg
        .boundaries
        .iter()
        .map(|b| BoundaryRow {
            name: b.name.trim().to_string(),
            accounts: b.accounts.iter().map(|a| a.trim().to_string()).collect(),
            require_commercial: b.require_commercial,
            decisions: b.decisions.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("jev").to_string(),
            emblems: b.emblems.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("auto").to_string(),
        })
        .collect();
    if json {
        return print_json(&rows);
    }
    if rows.is_empty() {
        println!("No boundaries configured in config.toml (`[[boundaries]]`).");
        return Ok(());
    }
    let table: Vec<Vec<String>> = rows
        .iter()
        .map(|r| vec![r.name.clone(), r.accounts.join(", "), if r.require_commercial { "commercial".into() } else { "any".into() }, r.decisions.clone(), r.emblems.clone()])
        .collect();
    print!("{}", table_text(&["BOUNDARY", "ACCOUNTS", "PLAN", "DECISIONS", "EMBLEMS"], table));
    Ok(())
}

// ---- mcp ----

/// What `codealong mcp` prints: kept small, since it's mostly read by an agent looking for a
/// service its own account doesn't reach.
#[derive(Serialize, Debug, PartialEq)]
struct McpOut {
    services: Vec<ServiceRow>,
    /// The accounts whose servers couldn't all be read, and why: a service missing from the list
    /// may be on one of them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    notes: Vec<McpNote>,
}

#[derive(Serialize, Debug, PartialEq)]
struct ServiceRow {
    name: String,
    /// The accounts a session can start on that reach it, the one Auto would start first.
    accounts: Vec<String>,
    /// The model Auto would start the first of them on, when it isn't that account's default
    /// (its default's limit nearly used, say): a start with `--account` takes it only as
    /// `--model`.
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
    /// Only when a service was named or `--tools` given: they're most of what there is to say.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    tools: Vec<String>,
}

#[derive(Serialize, Debug, PartialEq)]
struct McpNote {
    account: String,
    note: String,
}

/// The app's reading of each account's servers (mcp.rs, `McpPoll`), with the accounts it hasn't
/// read yet (it reads them at launch, and a light board has none) read here.
pub(super) fn mcp(c: &mut Client, service: Option<&str>, tools: bool, json: bool) -> Result<()> {
    let cfg = c.cfg()?.clone();
    let board = c.board()?;
    let mut readings = board.mcp.clone();
    let unread: Vec<AccountCfg> = cfg.accounts.iter().filter(|a| !readings.iter().any(|m| m.account == a.name)).cloned().collect();
    readings.extend(crate::mcp::read_all(&unread));
    let now = now_ms();
    let out = mcp_out(crate::route::reach(board, &readings, &cfg, now), mcp_notes(&cfg.accounts, &readings, now), service, tools)?;
    if json {
        return print_json(&out);
    }
    let with_tools = tools || service.is_some();
    let accounts = |s: &ServiceRow| {
        let mut names = s.accounts.clone();
        if let (Some(first), Some(model)) = (names.first_mut(), &s.model) {
            *first = format!("{first} ({model})");
        }
        names.join(", ")
    };
    let rows: Vec<Vec<String>> = out.services.iter().map(|s| vec![s.name.clone(), accounts(s), s.tools.join(", ")]).collect();
    let head: &[&str] = if with_tools { &["SERVICE", "ACCOUNTS", "TOOLS"] } else { &["SERVICE", "ACCOUNTS"] };
    print!("{}", table_text(head, rows));
    for n in &out.notes {
        println!("{}: {}", n.account, n.note);
    }
    Ok(())
}

/// The services to print (`services`, as `route::reach` has them): the ones with `query` in their
/// names (`mcp::key`, so "google calendar" finds Google Calendar), with their tools, else all of
/// them, with their tools only when asked. One named that no account reaches is an error saying
/// which they do.
fn mcp_out(services: Vec<crate::route::Service>, notes: Vec<McpNote>, query: Option<&str>, tools: bool) -> Result<McpOut> {
    let want = query.map(crate::mcp::key);
    if want.as_deref() == Some("") {
        bail!("Give a service's name, or part of it: `codealong mcp slack`.");
    }
    let named = |s: &crate::route::Service| want.as_ref().is_none_or(|w| crate::mcp::key(&s.name).contains(w.as_str()));
    if let (Some(q), false) = (query, services.iter().any(named)) {
        let mut why = match services.is_empty() {
            true => format!("No account reaches a service whose name has \"{q}\" in it: they reach none through MCP servers or connectors."),
            false => format!("No account reaches a service whose name has \"{q}\" in it. They reach {}.", services.iter().map(|s| s.name.as_str()).collect::<Vec<_>>().join(", ")),
        };
        for n in &notes {
            why.push_str(&format!(" {}'s couldn't all be read: {}", n.account, n.note));
        }
        bail!(why);
    }
    let services = services
        .into_iter()
        .filter(|s| named(s))
        .map(|s| ServiceRow { name: s.name, accounts: s.accounts, model: s.model, tools: if tools || query.is_some() { s.tools } else { Vec::new() } })
        .collect();
    Ok(McpOut { services, notes })
}

/// What couldn't be read of each account that's on, in config order: one not read at all, part
/// of one (the connectors, when its sign-in expired), or one whose last read failed, which keeps
/// the reading before it (`stale`).
fn mcp_notes(accounts: &[AccountCfg], readings: &[crate::mcp::Mcp], now: i64) -> Vec<McpNote> {
    accounts
        .iter()
        .filter(|a| !a.disabled)
        .filter_map(|a| {
            let note = match readings.iter().find(|m| m.account == a.name) {
                None => "Not read yet.".to_string(),
                Some(m) => match (&m.note, &m.stale, m.as_of) {
                    (Some(note), _, _) => note.clone(),
                    (None, Some(why), Some(at)) => {
                        let when = match ago(now - at).as_str() {
                            "now" => "just now".to_string(),
                            a => format!("{a} ago"),
                        };
                        format!("As read {when}; reading it since failed: {why}")
                    }
                    (None, Some(why), None) => why.clone(),
                    (None, None, _) => return None,
                },
            };
            Some(McpNote { account: a.name.clone(), note })
        })
        .collect()
}

// ---- account check ----

/// How long `account check` waits on the server: a guard hook gives it 3 seconds in all.
pub(super) const CHECK_WAIT: std::time::Duration = std::time::Duration::from_millis(2500);

/// The server's question for the command running now.
pub(super) fn check_request(group: Option<&str>, boundary: Option<&str>) -> Request {
    Request::AccountCheck {
        pid: std::process::id(),
        args: std::env::args().skip(1).collect(),
        session_var: std::env::var(start::SESSION_VAR).ok(),
        group: group.map(String::from),
        boundary: boundary.map(String::from),
    }
}

/// Parses the server's `AccountCheck` JSON, falling back to `local_check` when `--boundary` was
/// asked against an older server that ignored the `boundary` field and omitted `inBoundary`.
/// Retire the fallback once servers predating `[[boundaries]]` (v0.60) are gone.
fn resolve_server_check(
    v: serde_json::Value,
    boundary: Option<&str>,
    local_check: impl FnOnce() -> std::result::Result<AccountCheck, String>,
) -> std::result::Result<AccountCheck, String> {
    let c = serde_json::from_value::<AccountCheck>(v).map_err(|e| format!("The server's answer didn't read: {e}"))?;
    if boundary.is_some() && c.found && c.in_boundary.is_none() {
        local_check()
    } else {
        Ok(c)
    }
}

/// Exit code for `codealong account check`: fails closed (1) if a requested `--group` or
/// `--boundary` is missing or false on a found session.
fn check_exit_code(check: &AccountCheck, group: Option<&str>, boundary: Option<&str>) -> i32 {
    if !check.found {
        return 3;
    }
    if (group.is_some() && check.in_group != Some(true)) || (boundary.is_some() && check.in_boundary != Some(true)) {
        return 1;
    }
    0
}

/// `account check`: the server's answer, or with none, this command's own from the files, the
/// provider asked here with nothing kept. The exit code says it (`AccountCmd::Check`).
pub(super) fn account_check(group: Option<&str>, boundary: Option<&str>, json: bool) -> i32 {
    let asked = match crate::os::sock::UnixStream::connect(server::path()) {
        Ok(stream) => match server::ask_on(stream, &check_request(group, boundary), CHECK_WAIT) {
            Some(Ok(v)) => resolve_server_check(v, boundary, || account_check_here(group, boundary)),
            // A server older than the request: this command looks for itself.
            Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) => account_check_here(group, boundary),
            Some(Err(e)) => Err(e),
            None => Err("Codealong's server didn't answer in time.".into()),
        },
        // No server: this command looks for itself.
        Err(_) => account_check_here(group, boundary),
    };
    let check = match asked {
        Ok(c) => c,
        Err(e) => {
            if json {
                eprintln!("{}", json!({ "error": e }));
            } else {
                eprintln!("error: {e}");
            }
            return 2;
        }
    };
    if json {
        if print_json(&check).is_err() {
            return 2;
        }
    } else {
        print!("{}", check_text(&check, group, boundary));
    }
    check_exit_code(&check, group, boundary)
}

fn account_check_here(group: Option<&str>, boundary: Option<&str>) -> std::result::Result<AccountCheck, String> {
    let mut c = Client::new(false, false, false);
    let me = find_me(&mut c).map_err(|e| format!("{e:#}"))?;
    let cfg = c.cfg().map_err(|e| format!("{e:#}"))?.clone();
    let active: Vec<crate::model::Session> = c.active_archived_sessions().map_err(|e| format!("{e:#}"))?.iter().map(|e| e.session.clone()).collect();
    let board = c.raw_board().map_err(|e| format!("{e:#}"))?;
    let found = me.0.as_deref().and_then(|k| account_of_session_with(board, active.iter(), k));
    account_check_for(&cfg, me, found, group, boundary, |a| crate::signin::current_within(a, now_ms(), PROVIDER_WAIT))
}

/// `account check` in words.
fn check_text(c: &AccountCheck, group: Option<&str>, boundary: Option<&str>) -> String {
    let (true, Some(account)) = (c.found, &c.account) else {
        return "No session runs this command: it's a person's own terminal, as far as Codealong can tell.\n".into();
    };
    let by = match c.how.as_deref() {
        Some("process") => "its process",
        Some("record") => "its own record of this command",
        _ => "CODEALONG_SESSION, which an agent can set itself",
    };
    let harness = c.harness.as_deref().unwrap_or("?");
    let mut out = match &c.session {
        Some(session) => format!("Session {session} ({harness} on {account}), found by {by}.\n"),
        // Under the adapter an account's sessions share, with more than one of them in a turn.
        None => format!("A session on {account} ({harness}), found by {by}, the adapter Codealong runs that account's sessions in; which of them isn't known.\n"),
    };
    match &c.sign_in {
        Some(s) => {
            let who = [s.email.as_deref(), s.organization_name.as_deref().or(s.organization.as_deref())].into_iter().flatten().collect::<Vec<_>>().join(" in ");
            let plan = s.plan.as_deref().unwrap_or("an unknown plan");
            let terms = if s.commercial { "commercial terms" } else { "not commercial terms" };
            let checked = if s.verified { "as its provider says" } else { "as its files say; its provider hasn't confirmed it" };
            out.push_str(&format!("Signed in{} on {plan}: {terms}, {checked}.\n", if who.is_empty() { String::new() } else { format!(" as {who}") }));
            if let Some(note) = &s.note {
                out.push_str(&format!("{note}\n"));
            }
        }
        None => out.push_str(&format!("{account} isn't in config.toml's [[accounts]], so its sign-in isn't known.\n")),
    }
    if let Some(b) = &c.boundary {
        out.push_str(&format!("In boundary: {b}.\n"));
    }
    if !c.groups.is_empty() {
        out.push_str(&format!("In routing groups: {}.\n", c.groups.join(", ")));
    }
    if let (Some(g), Some(inside)) = (group, c.in_group) {
        out.push_str(&format!("{} group {g}.\n", if inside { "In" } else { "Not in" }));
    }
    if let (Some(b), Some(inside)) = (boundary, c.in_boundary) {
        out.push_str(&format!("{} boundary {b}.\n", if inside { "In" } else { "Not in" }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::boundary_cfg;
    use crate::caller::tests::signed;

    fn reached(name: &str, accounts: &[&str], tools: &[&str]) -> crate::route::Service {
        crate::route::Service { name: name.into(), tools: tools.iter().map(|t| t.to_string()).collect(), accounts: accounts.iter().map(|a| a.to_string()).collect(), model: None }
    }

    #[test]
    fn accounts_on_devices_lists_each_macs_accounts_as_their_usage_came() {
        use crate::model::{Harness, SignedInAs, Usage};
        let used = |account: &str, needs_sign_in: bool, who: Option<SignedInAs>| Usage { plan: Some("Max 20x".into()), needs_sign_in, signed_in_as: who, ..crate::usage::none(&AccountCfg { name: account.into(), harness: "claude".into(), home: String::new(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None }, "") };
        let ada = SignedInAs { email: Some("ada@example.com".into()), organization: Some("org-1".into()), organization_name: None };
        let mac = |name: &str, online: bool, usage: Vec<Usage>| server::DeviceSummary { device: crate::peers::DeviceView { name: name.into(), online, usage, ..Default::default() }, ..Default::default() };
        let view = server::DevicesSummary { enabled: true, devices: vec![mac("Mac mini", true, vec![used("claude-home", false, Some(ada)), used("work", true, None), used("cursor", false, None)]), mac("Studio", false, vec![])], ..Default::default() };
        let rows = device_account_rows(&view);
        assert_eq!(rows.len(), 3);
        assert_eq!(serde_json::to_value(&rows[0]).unwrap(), json!({ "device": "Mac mini", "account": "claude-home", "harness": "claude", "plan": "Max 20x", "signedIn": true, "email": "ada@example.com", "organization": "org-1" }));
        assert_eq!((rows[1].account.as_str(), rows[1].signed_in, rows[1].email.as_deref(), rows[1].harness), ("work", Some(false), None, Harness::Claude));
        assert_eq!(rows[2].signed_in, None, "no limits to read and no one named: it can't say");
    }

    #[test]
    fn mcp_lists_services_without_their_tools_unless_one_is_named() {
        let services = || vec![reached("Gmail", &["claude", "codex"], &["search_threads"]), reached("Google Calendar", &["claude"], &["list_events"]), reached("Slack", &["atlas"], &["slack_read_channel"])];
        let names = |out: &McpOut| out.services.iter().map(|s| (s.name.clone(), s.accounts.join(" "), s.tools.len())).collect::<Vec<_>>();
        let all = mcp_out(services(), Vec::new(), None, false).unwrap();
        assert_eq!(names(&all), [("Gmail".into(), "claude codex".into(), 0), ("Google Calendar".into(), "claude".into(), 0), ("Slack".into(), "atlas".into(), 0)]);
        assert_eq!(serde_json::to_value(&all).unwrap()["services"][0], json!({ "name": "Gmail", "accounts": ["claude", "codex"] }));
        assert_eq!(mcp_out(services(), Vec::new(), None, true).unwrap().services[2].tools, ["slack_read_channel"]);
        // The model Auto would start the first account on goes with it, for `--model`.
        let fallback = crate::route::Service { model: Some("opus".into()), ..reached("Slack", &["atlas", "claude"], &[]) };
        assert_eq!(serde_json::to_value(mcp_out(vec![fallback], Vec::new(), None, false).unwrap()).unwrap()["services"][0], json!({ "name": "Slack", "accounts": ["atlas", "claude"], "model": "opus" }));
        // Part of a name, written any way, finds it, with its tools.
        let calendar = mcp_out(services(), Vec::new(), Some("google-calendar"), false).unwrap();
        assert_eq!(names(&calendar), [("Google Calendar".into(), "claude".into(), 1)]);
        assert_eq!(names(&mcp_out(services(), Vec::new(), Some("google"), false).unwrap()).len(), 1);
        assert_eq!(names(&mcp_out(services(), Vec::new(), Some("MAIL"), false).unwrap())[0].0, "Gmail");
        assert!(mcp_out(services(), Vec::new(), Some(" - "), false).is_err());
    }

    #[test]
    fn mcp_says_what_the_accounts_reach_when_none_has_the_service_named() {
        let services = vec![reached("Gmail", &["claude"], &[]), reached("Slack", &["atlas"], &[])];
        let notes = vec![McpNote { account: "kestrel".into(), note: "Not read yet.".into() }];
        let err = mcp_out(services, notes, Some("figma"), false).unwrap_err().to_string();
        assert_eq!(err, "No account reaches a service whose name has \"figma\" in it. They reach Gmail, Slack. kestrel's couldn't all be read: Not read yet.");
        let err = mcp_out(Vec::new(), Vec::new(), Some("figma"), false).unwrap_err().to_string();
        assert!(err.ends_with("they reach none through MCP servers or connectors."), "{err}");
    }

    #[test]
    fn mcp_notes_what_it_couldnt_read() {
        let account = |name: &str, disabled: bool| AccountCfg { name: name.into(), harness: "claude".into(), home: format!("~/.{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled, chrome_profile: None, effort: None };
        let reading = |name: &str, note: Option<&str>, stale: Option<&str>| crate::mcp::Mcp { account: name.into(), servers: Vec::new(), note: note.map(String::from), as_of: Some(1_000), stale: stale.map(String::from), playwright_non_chrome: false };
        let accounts = [account("claude", false), account("atlas", false), account("kestrel", false), account("northwind", false), account("off", true)];
        let readings = [reading("claude", None, None), reading("atlas", Some("The connectors couldn't be read: sign in again."), None), reading("kestrel", None, Some("mcp.json doesn't parse."))];
        let notes = mcp_notes(&accounts, &readings, 1_000 + 2 * 3_600_000);
        assert_eq!(notes.iter().map(|n| (n.account.as_str(), n.note.as_str())).collect::<Vec<_>>(), [
            ("atlas", "The connectors couldn't be read: sign in again."),
            ("kestrel", "As read 2h ago; reading it since failed: mcp.json doesn't parse."),
            ("northwind", "Not read yet."),
        ]);
        assert_eq!(mcp_notes(&accounts[2..3], &readings, 1_000)[0].note, "As read just now; reading it since failed: mcp.json doesn't parse.");
    }

    /// The names a repository's guard hook reads, as the contract it's built against has them.
    #[test]
    fn account_check_writes_the_contracts_names() {
        let cfg = boundary_cfg();
        let c = account_check_for(&cfg, (Some("claude:claude-work:k1".into()), Some("process")), Some(("claude-work".into(), "claude".into())), Some("authorized"), Some("authorized"), signed(true)).unwrap();
        let v = serde_json::to_value(&c).unwrap();
        for key in ["found", "how", "session", "account", "harness", "signIn", "groups", "boundary", "inGroup", "inBoundary"] {
            assert!(v.get(key).is_some(), "{key}");
        }
        for key in ["email", "organization", "organizationName", "plan", "commercial", "verified", "asOf"] {
            assert!(v["signIn"].get(key).is_some(), "signIn.{key}");
        }
        assert_eq!(check_text(&c, Some("authorized"), None).lines().last(), Some("In group authorized."));
        assert_eq!(check_text(&c, None, Some("authorized")).lines().last(), Some("In boundary authorized."));
        // Found under the adapter an account's sessions share, with no one session to name.
        let shared = AccountCheck { session: None, ..c };
        let text = check_text(&shared, Some("authorized"), None);
        assert!(text.starts_with("A session on claude-work (claude), found by its process"), "{text}");
        assert_eq!(text.lines().last(), Some("In group authorized."));
    }

    #[test]
    fn accounts_groups_lists_strategy_members_defaults_and_exhaustion() {
        let mut cfg = boundary_cfg();
        cfg.routing.auto = "personal".into();
        cfg.routing.groups.push(crate::config::RoutingGroupCfg {
            name: "personal".into(),
            strategy: crate::config::RoutingStrategy::Usage,
            members: vec![crate::config::GroupMemberCfg { account: "claude".into(), model: "opus".into(), effort: String::new() }],
        });
        cfg.projects.push(crate::config::ProjectCfg { name: "Acme".into(), repos: vec![], folders: vec![], default: Some("authorized".into()), chrome_profile: None, decisions: None, routing_prompt: None, default_bot: None, icon: None, env: Default::default(), archive: None });
        let now = 1_800_000_000_000;
        let lim = crate::model::SessionLimit { meter: Some("session".into()), at: now - 60_000, resets_at: Some(now + 90 * 60_000), ..Default::default() };
        let s = crate::model::Session { account: "claude-work".into(), status: crate::model::Status::Error, last_activity: now - 60_000, limit: Some(lim), ..crate::fixtures::session("claude:claude-work:s1") };
        let board = Board { lanes: vec![crate::fixtures::lane("/work", vec![s])], ..Board::default() };

        let rows = group_rows(&cfg, Some(&board), now);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "authorized");
        assert!(rows[0].boundary && !rows[0].auto);
        assert_eq!(rows[0].projects, ["Acme"]);
        assert_eq!(rows[0].members[0].exhausted, Some(ExhaustedRow { limit: "5-hour limit".into(), resets_at: now + 90 * 60_000 }));
        assert_eq!(rows[1].name, "personal");
        assert!(!rows[1].boundary && rows[1].auto);
        assert_eq!(rows[1].members[0].model.as_deref(), Some("opus"));

        let table = group_table(&rows, now);
        assert!(table.contains("GROUP") && table.contains("authorized") && table.contains("usage, boundary") && table.contains("Acme"), "{table}");
        assert!(table.contains("personal") && table.contains("claude (opus)") && table.contains("auto"), "{table}");
        assert_eq!(group_table(&[], now), "No routing groups configured in config.toml (`[[routing.groups]]`).\n");
    }

    #[test]
    fn old_server_reply_without_in_boundary_falls_back_and_fails_closed() {
        let old_reply = serde_json::json!({
            "found": true,
            "how": "process",
            "session": "claude:personal:s1",
            "account": "personal",
            "harness": "claude",
            "groups": []
        });
        let mut fell_back = false;
        let checked = resolve_server_check(old_reply.clone(), Some("authorized"), || {
            fell_back = true;
            Ok(AccountCheck { found: true, account: Some("personal".into()), in_boundary: Some(false), ..AccountCheck::default() })
        })
        .unwrap();
        assert!(fell_back, "must re-check locally when older server omits inBoundary");
        assert_eq!(checked.in_boundary, Some(false));
        assert_eq!(check_exit_code(&checked, None, Some("authorized")), 1);
        // Even if in_boundary were still None, exit code fails closed (1), never 0.
        let missing: AccountCheck = serde_json::from_value(old_reply).unwrap();
        assert_eq!(check_exit_code(&missing, None, Some("authorized")), 1);
        assert_eq!(check_exit_code(&missing, None, None), 0);
    }
}
