//! Sending prompts, steering, interrupting, and archiving Aside sessions through the `aside` CLI
//! (`aside session resume|queue|steer|stop|archive`).
//!
//! Verified against Aside CLI 1.26.1126.1735:
//! - `aside session steer --host local --account u<id> --json <id> -- <prompt>` injects mid-turn.
//! - `aside session queue --host local --account u<id> --json <id> -- <prompt>` queues after the
//!   current step.
//! - `aside session resume --host local --account u<id> --timeout 2s --json <id> -- <prompt>`
//!   starts a turn on an idle session. If the turn runs past `--timeout`, the CLI exits 1 with
//!   stdout JSON `{"outcome":"timed_out",...}` while the session keeps running in Aside Daemon —
//!   so `timed_out` is a successful delivery.

use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::Value;

use crate::config::AccountCfg;
use crate::model::Session;
use crate::procs;
use crate::send::{Delivery, Own, Sent, Way};

use super::db::{self, ArchiveState};
use super::Aside;
use super::is_retained;
use crate::harness::Ctx;

const FAST_TIMEOUT: Duration = Duration::from_secs(15);
const RESUME_WAIT: &str = "2s";
const RESUME_TIMEOUT: Duration = Duration::from_secs(20);

/// The way in for Aside sessions: prompts go directly to Aside Daemon via the `aside` CLI,
/// steering or queueing while a turn runs and resuming when idle.
#[derive(Debug, Clone, PartialEq)]
pub struct AsideOwn;

impl Own for AsideOwn {
    fn way(&self) -> Way {
        Way::Aside
    }

    fn takes_agents(&self) -> bool {
        true
    }

    fn deliver(&self, d: &Delivery) -> Result<Sent> {
        deliver_with(d, &run_cli)
    }
}

fn run_cli(program: &str, args: &[&str], timeout: Duration) -> Result<procs::Output> {
    procs::run_output(program, args, None, timeout)
}

/// Extracts the CLI executable to invoke for an Aside account (`config.toml`'s `command`, else `aside`).
fn cli_program(account: &AccountCfg) -> String {
    let raw = account.command.as_deref().map(str::trim).filter(|c| !c.is_empty()).unwrap_or(super::CLI);
    crate::util::program_and_rest(raw).map(|(p, _)| p.to_string()).unwrap_or_else(|| super::CLI.to_string())
}

/// Formats `--account u<id>` from the account's folder (`~/.aside/u/<id>`).
fn account_flag(account: &AccountCfg) -> Option<String> {
    db::account_id(&account.home_path()).map(|id| format!("u{id}"))
}

/// Parses JSON output from `aside session ... --json`, tolerating any non-JSON preamble lines.
fn parse_json_output(out: &str) -> Option<Value> {
    let trimmed = out.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<Value>(trimmed).ok().or_else(|| {
        trimmed.lines().rev().find_map(|l| serde_json::from_str::<Value>(l.trim()).ok())
    })
}

fn cli_error(out: &procs::Output) -> String {
    if let Some(v) = parse_json_output(&out.out) {
        if let Some(err) = v.get("error").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
            return err.to_string();
        }
    }
    let err = out.err.trim();
    if !err.is_empty() {
        return err.to_string();
    }
    let stdout = out.out.trim();
    if !stdout.is_empty() {
        return stdout.to_string();
    }
    "Aside CLI exited with an error.".to_string()
}

/// Whether `aside session resume --timeout 2s --json` succeeded in delivering the prompt:
/// exit 0 (`completed`), or exit 1 with an outcome indicating the turn started and is running
/// or waiting in Aside Daemon (`timed_out`, `running`, `suspended`, `awaiting_user`, `needs_approval`).
fn resume_delivered(out: &procs::Output) -> bool {
    if out.ok {
        return true;
    }
    parse_json_output(&out.out)
        .and_then(|v| v.get("outcome").and_then(Value::as_str).map(str::to_string))
        .is_some_and(|o| matches!(o.as_str(), "completed" | "timed_out" | "running" | "suspended" | "awaiting_user" | "needs_approval"))
}

fn deliver_with(d: &Delivery, run: &dyn Fn(&str, &[&str], Duration) -> Result<procs::Output>) -> Result<Sent> {
    let title = d.title();
    if super::is_retained(&d.session.key) {
        bail!("Aside already purged this ephemeral CLI session ({title}). Run `aside settings save-sessions enable` to keep CLI sessions resumable.");
    }
    let prompt = crate::attachments::expand(d.text, crate::attachments::Style::Path);
    let program = cli_program(d.account);
    let acct = account_flag(d.account);
    let busy = d.busy();
    let sub = if busy {
        if d.now { "steer" } else { "queue" }
    } else {
        "resume"
    };

    let mut args: Vec<&str> = vec!["session", sub, "--host", "local"];
    if let Some(a) = acct.as_deref() {
        args.push("--account");
        args.push(a);
    }
    if sub == "resume" {
        args.push("--timeout");
        args.push(RESUME_WAIT);
    }
    args.push("--json");
    args.push(&d.session.id);
    args.push("--");
    args.push(&prompt);

    let timeout = if sub == "resume" { RESUME_TIMEOUT } else { FAST_TIMEOUT };
    let out = run(&program, &args, timeout).map_err(|e| anyhow!("Couldn't reach Aside via `{program}`: {e}"))?;
    let ok = if sub == "resume" { resume_delivered(&out) } else { out.ok };
    if !ok {
        bail!("Aside couldn't take the message for {title}: {}", cli_error(&out));
    }

    Ok(crate::send::sent(if busy && d.now {
        format!("Sent now to {title} in Aside: it takes it into the turn it's taking.")
    } else if busy {
        format!("Queued for {title} in Aside; it takes it after its current step.")
    } else {
        format!("Sent to {title} in Aside.")
    }))
}

/// Stops a running Aside turn (`aside session stop`).
pub fn interrupt(account: &AccountCfg, session: &Session) -> Result<String> {
    interrupt_with(account, session, &run_cli)
}

fn interrupt_with(account: &AccountCfg, session: &Session, run: &dyn Fn(&str, &[&str], Duration) -> Result<procs::Output>) -> Result<String> {
    let title = crate::send::quoted(&session.title);
    if super::is_retained(&session.key) {
        bail!("{title} has already ended and been purged by Aside.");
    }
    let program = cli_program(account);
    let acct = account_flag(account);
    let mut args: Vec<&str> = vec!["session", "stop", "--host", "local"];
    if let Some(a) = acct.as_deref() {
        args.push("--account");
        args.push(a);
    }
    args.push("--json");
    args.push(&session.id);

    let out = run(&program, &args, FAST_TIMEOUT).map_err(|e| anyhow!("Couldn't reach Aside via `{program}`: {e}"))?;
    if !out.ok {
        bail!("Aside couldn't stop {title}: {}", cli_error(&out));
    }
    Ok(format!("Stopped {title} in Aside."))
}

/// Archives an Aside session in Aside Daemon (`aside session archive`). Aside has no CLI
/// unarchive command, so unarchiving a session that Aside itself archived fails clearly while
/// unarchiving a Codealong-only archive succeeds locally.
pub fn archive(account: &AccountCfg, id: &str, archived: bool) -> Result<Option<String>> {
    let state = db::archive_state(&account.home_path(), id);
    archive_with(account, id, archived, state, &run_cli)
}

fn archive_with(
    account: &AccountCfg,
    id: &str,
    archived: bool,
    state: ArchiveState,
    run: &dyn Fn(&str, &[&str], Duration) -> Result<procs::Output>,
) -> Result<Option<String>> {
    if !archived {
        return match state {
            ArchiveState::Archived => bail!("Aside has no command to unarchive a session; unarchive it in Aside."),
            ArchiveState::Active | ArchiveState::Missing => Ok(None),
        };
    }
    match state {
        ArchiveState::Archived => return Ok(None),
        ArchiveState::Missing => return Ok(Some("Aside already purged this ephemeral session; archived in Codealong.".into())),
        ArchiveState::Active => {}
    }

    let program = cli_program(account);
    let acct = account_flag(account);
    let mut args: Vec<&str> = vec!["session", "archive", "--host", "local"];
    if let Some(a) = acct.as_deref() {
        args.push("--account");
        args.push(a);
    }
    args.push("--json");
    args.push(id);

    match run(&program, &args, FAST_TIMEOUT) {
        Ok(out) if out.ok => Ok(None),
        Ok(out) => Ok(Some(format!("Aside couldn't archive it ({}); archived in Codealong only.", cli_error(&out)))),
        Err(e) => Ok(Some(format!("Couldn't reach Aside ({e}); archived in Codealong only."))),
    }
}

impl crate::harness::Archiving for Aside {
    fn archive(&self, account: &AccountCfg, id: &str, archived: bool) -> Result<Option<String>> {
        crate::aside::send::archive(account, id, archived)
    }

    fn has_own_archive(&self) -> bool {
        true
    }
}

impl crate::harness::Stopping for Aside {
    fn interrupts(&self, _ctx: &Ctx, session: &Session) -> bool {
        !is_retained(&session.key)
    }

    fn interrupt(&self, ctx: &Ctx, session: &Session) -> Result<String> {
        crate::aside::send::interrupt(ctx.account, session)
    }
}

impl crate::harness::Sending for Aside {
    fn takes_between_steps(&self) -> bool { true }

    fn routes(&self, _account: &AccountCfg, _session: &Session) -> Vec<crate::send::Route> {
        vec![AsideOwn.into()]
    }

    fn steers(&self, _ctx: &Ctx, session: &Session) -> bool {
        !is_retained(&session.key)
    }
}




#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::model::{Harness, Status};

    fn account(home: &str, command: Option<&str>) -> AccountCfg {
        AccountCfg {
            name: "aside".into(),
            harness: "aside".into(),
            home: home.into(),
            command: command.map(String::from),
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        }
    }

    fn aside_session(status: Status) -> Session {
        Session {
            title: "Check Stripe".into(),
            status,
            live: status == Status::Working,
            ..Session::new(Harness::Aside, "aside", "APQy72rC5np0Dye5")
        }
    }

    fn delivery<'a>(s: &'a Session, a: &'a AccountCfg, text: &'a str, now: bool) -> Delivery<'a> {
        Delivery { session: s, account: a, text, agent: None, bypasses: false, now, untyped: None }
    }

    #[test]
    fn delivers_via_resume_queue_and_steer_with_account_flag() {
        let acct = account("/Users/me/.aside/u/1", None);
        let calls: RefCell<Vec<(String, Vec<String>)>> = RefCell::new(Vec::new());
        let record = |prog: &str, args: &[&str], ok: bool, out: &str| {
            calls.borrow_mut().push((prog.to_string(), args.iter().map(|s| s.to_string()).collect()));
            Ok(procs::Output { ok, out: out.into(), err: String::new() })
        };

        // Idle session: `resume --timeout 2s` with exit 1 + `timed_out` counts as delivered.
        let idle = aside_session(Status::Idle);
        let timed_out = r#"{"session":{"id":"APQy72rC5np0Dye5"},"outcome":"timed_out","answer":null,"error":"Stopped waiting after 2s; session APQy72rC5np0Dye5 keeps running."}"#;
        let sent = deliver_with(&delivery(&idle, &acct, "Check receipts", false), &|p, a, _| record(p, a, false, timed_out)).unwrap();
        assert_eq!(sent.message, "Sent to “Check Stripe” in Aside.");

        // Busy session without `now`: `queue`.
        let busy = aside_session(Status::Working);
        let sent = deliver_with(&delivery(&busy, &acct, "Also check refunds", false), &|p, a, _| record(p, a, true, r#"{"outcome":"queued"}"#)).unwrap();
        assert_eq!(sent.message, "Queued for “Check Stripe” in Aside; it takes it after its current step.");

        // Busy session with `now`: `steer`.
        let sent = deliver_with(&delivery(&busy, &acct, "Stop and check invoices", true), &|p, a, _| record(p, a, true, r#"{"outcome":"steered"}"#)).unwrap();
        assert_eq!(sent.message, "Sent now to “Check Stripe” in Aside: it takes it into the turn it's taking.");

        let got = calls.borrow();
        assert_eq!(
            got[0],
            ("aside".into(), vec!["session", "resume", "--host", "local", "--account", "u1", "--timeout", "2s", "--json", "APQy72rC5np0Dye5", "--", "Check receipts"].into_iter().map(String::from).collect())
        );
        assert_eq!(
            got[1],
            ("aside".into(), vec!["session", "queue", "--host", "local", "--account", "u1", "--json", "APQy72rC5np0Dye5", "--", "Also check refunds"].into_iter().map(String::from).collect())
        );
        assert_eq!(
            got[2],
            ("aside".into(), vec!["session", "steer", "--host", "local", "--account", "u1", "--json", "APQy72rC5np0Dye5", "--", "Stop and check invoices"].into_iter().map(String::from).collect())
        );
    }

    #[test]
    fn surfaces_real_resume_errors_and_handles_stop_and_archive() {
        let acct = account("/Users/me/.aside/u/0", Some("/opt/bin/aside"));
        let idle = aside_session(Status::Idle);
        let err = deliver_with(&delivery(&idle, &acct, "Hello", false), &|_, _, _| {
            Ok(procs::Output { ok: false, out: r#"{"outcome":"error","error":"Aside daemon is not running"}"#.into(), err: String::new() })
        })
        .unwrap_err();
        assert!(err.to_string().contains("Aside daemon is not running"), "{err}");

        // Interrupt sends `session stop`.
        let busy = aside_session(Status::Working);
        let stop_args: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let stopped = interrupt_with(&acct, &busy, &|p, a, _| {
            assert_eq!(p, "/opt/bin/aside");
            *stop_args.borrow_mut() = a.iter().map(|s| s.to_string()).collect();
            Ok(procs::Output { ok: true, out: r#"{"outcome":"stopped"}"#.into(), err: String::new() })
        })
        .unwrap();
        assert_eq!(stopped, "Stopped “Check Stripe” in Aside.");
        assert_eq!(*stop_args.borrow(), vec!["session", "stop", "--host", "local", "--account", "u0", "--json", "APQy72rC5np0Dye5"]);

        // Archive delegates to CLI when active, skips when already archived, notes local archive when purged.
        assert_eq!(archive_with(&acct, "APQy72rC5np0Dye5", true, ArchiveState::Archived, &|_, _, _| panic!("should not invoke")).unwrap(), None);
        assert!(archive_with(&acct, "APQy72rC5np0Dye5", true, ArchiveState::Missing, &|_, _, _| panic!("should not invoke")).unwrap().is_some());
        let arch_args: RefCell<Vec<String>> = RefCell::new(Vec::new());
        assert_eq!(
            archive_with(&acct, "APQy72rC5np0Dye5", true, ArchiveState::Active, &|_, a, _| {
                *arch_args.borrow_mut() = a.iter().map(|s| s.to_string()).collect();
                Ok(procs::Output { ok: true, out: r#"{"outcome":"archived"}"#.into(), err: String::new() })
            })
            .unwrap(),
            None
        );
        assert_eq!(*arch_args.borrow(), vec!["session", "archive", "--host", "local", "--account", "u0", "--json", "APQy72rC5np0Dye5"]);

        // Unarchive fails clearly when Aside archived it, succeeds when only archived in Codealong.
        assert!(archive_with(&acct, "APQy72rC5np0Dye5", false, ArchiveState::Archived, &|_, _, _| panic!("should not invoke")).is_err());
        assert_eq!(archive_with(&acct, "APQy72rC5np0Dye5", false, ArchiveState::Active, &|_, _, _| panic!("should not invoke")).unwrap(), None);
    }
}
