//! Who a caller is. The session that runs a `codealong` command asking the server
//! (`session_running_with`): the live session among the processes above it, or the one Codealong
//! runs whose ID they were given (`by_process_with`); else the one session whose unanswered tool
//! call is the command (`running_in_with`); else `CODEALONG_SESSION`, for a session the board
//! doesn't show yet. A browser call's session where no process is the session's
//! (`making_call_with`); the session at the socket's other end, for what the windows' calls may do
//! (`caller_session_for_pid`); and the session that may page you (`paging_caller`). Then `account
//! check`'s answer: that session's account, its sign-in and its routing groups
//! (`account_check_on`), which a guard hook goes by before every command; where no session is
//! found, the account whose ACP adapter the command runs under (`adapter_caller`).
//!
//! The server decides these; the command asks it and prints the answer (cli/whoami.rs,
//! cli/account.rs), and with no server goes by the same rules over the files itself. What each
//! harness records of the commands it runs is its own to say (`Adapter::open_calls`,
//! `Adapter::runs_its_commands`, `harness::started_under`), not this file's.

use serde::Serialize;

use crate::config::Config;
use crate::model::{sessions_once, Board, Harness, Session, Status};
use crate::procs;
use crate::util::now_ms;

/// `find_me`'s rules for the command `pid`, run with `args`, given its `CODEALONG_SESSION`
/// (`var`), across both live `board` sessions and `extra` running archived sessions (with
/// `has_archived` lazily and fallibly checking whether a `CODEALONG_SESSION` key already exists
/// in the archive): shared by both the CLI (`find_me_for`) and server (`account check`).
pub(crate) fn session_running_with<'a, E>(
    board: &'a Board,
    extra: impl IntoIterator<Item = &'a Session>,
    mut has_archived: impl FnMut(&str) -> std::result::Result<bool, E>,
    cfg: &Config,
    pid: u32,
    args: &[String],
    var: Option<&str>,
    now: i64,
) -> std::result::Result<(Option<String>, Option<&'static str>), E> {
    let extra: Vec<&'a Session> = extra.into_iter().collect();
    if let Some(key) = by_process_with(board, extra.iter().copied(), &chain_of(pid)) {
        return Ok((Some(key), Some("process")));
    }
    if let Some(key) = running_in_with(board, extra.iter().copied(), cfg, args, now) {
        return Ok((Some(key), Some("record")));
    }
    let Some(key) = var.filter(|k| !k.trim().is_empty()) else {
        return Ok((None, None));
    };
    if sessions_once(&board.lanes).iter().any(|(s, _)| s.key == key) || extra.iter().any(|s| s.key == key) {
        return Ok((None, None));
    }
    if has_archived(key)? {
        return Ok((None, None));
    }
    Ok((Some(key.to_string()), Some("environment")))
}

/// The processes from `pid` up, each with its name.
pub(crate) fn chain_of(pid: u32) -> Vec<(u32, String)> {
    procs::ancestors(pid).into_iter().filter_map(|p| procs::parent_and_name(p).map(|(_, name)| (p, name))).collect()
}

/// The live session above a chain of processes, or the hosted one it runs under, across both
/// live `board` lanes and `extra` extracted archived sessions so a running archived agent still
/// resolves by PID or hosted session env.
fn by_process_with<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a Session>, chain: &[(u32, String)]) -> Option<String> {
    let live: Vec<&Session> = sessions_once(&board.lanes).into_iter().map(|(s, _)| s).chain(extra).filter(|s| s.live).collect();
    session_above(chain, &live).or_else(|| hosted_above(chain, &live, |p| procs::environment(p).map(|env| crate::harness::started_under(&env)).unwrap_or_default()))
}

/// For paging, the socket peer must descend from the session's process or its actual live
/// adapter. The latter is shared: require the harness's ID and an unanswered page command
/// in that same session's record too. Never fall back to CODEALONG_SESSION.
pub(crate) fn paging_caller<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a Session>, pid: u32, cfg: &Config, check: bool) -> Option<String> {
    let chain = chain_with_refresh(pid, chain_of, procs::refresh_snapshot);
    let scope: Vec<u32> = chain.iter().map(|(p, _)| *p).take_while(|p| *p != std::process::id()).collect();
    let live: Vec<&Session> = sessions_once(&board.lanes).into_iter().map(|(s, _)| s).chain(extra).filter(|s| s.live).collect();
    let args = ["session".to_string(), "page".to_string(), "me".to_string()];
    paging_in(&scope, &live, crate::acp::adapter_pid, |p| {
        procs::environment(p).map(|env| crate::harness::started_under(&env)).unwrap_or_default()
    }, |s| {
        let Some(account) = cfg.accounts.iter().find(|a| a.name == s.account) else { return false };
        // A harness may still be writing its call when the command first gets here.
        let calls = || crate::harness::adapter(s.harness).open_calls(&crate::harness::Ctx::of(account), s);
        let found = || calls().iter().any(|call| runs_command(call, &args) && call.contains("session page me") && call.contains("--check") == check);
        if found() { return true; }
        std::thread::sleep(std::time::Duration::from_millis(250));
        found()
    })
}

fn paging_in(
    chain: &[u32],
    live: &[&Session],
    adapter: impl Fn(&str) -> Option<u32>,
    under: impl Fn(u32) -> Vec<(Harness, String)>,
    calling: impl Fn(&Session) -> bool,
) -> Option<String> {
    let mut terminals = live.iter().filter(|s| !s.hosted && s.pid.is_some_and(|pid| chain.iter().skip(1).any(|p| *p == pid)));
    if let Some(s) = terminals.next() {
        return terminals.next().is_none().then(|| s.key.clone());
    }
    let hosted: Vec<_> = live.iter().filter(|s| s.hosted).filter_map(|s| {
        let pid = adapter(&s.key)?;
        chain.iter().position(|p| *p == pid).map(|i| (i, *s))
    }).collect();
    let &(at, _) = hosted.first()?;
    let inherited = under(chain[at]);
    let mut ids = chain[..at].iter().flat_map(|p| under(*p)).filter(|id| !inherited.contains(id));
    let id = ids.next()?;
    if ids.any(|other| other != id) {
        return None;
    }
    let mut matches = hosted.iter().filter(|(i, s)| *i == at && (s.harness, &s.id) == (id.0, &id.1));
    let (_, s) = matches.next()?;
    (matches.next().is_none() && calling(s)).then(|| s.key.clone())
}

/// Reads `pid`'s process chain, refreshing any cached OS process snapshot once on a miss so a
/// newly launched CLI isn't rejected due to a stale Windows Toolhelp cache.
fn chain_with_refresh(pid: u32, mut read: impl FnMut(u32) -> Vec<(u32, String)>, mut refresh: impl FnMut()) -> Vec<(u32, String)> {
    let chain = read(pid);
    if !chain.is_empty() {
        return chain;
    }
    refresh();
    read(pid)
}

/// Whether the OS process `pid` connected to `codealong.sock` belongs to an agent session.
/// Returns `Ok(Some(key))` when `pid` is or runs under a live session (by PID ancestry or
/// harness/Codealong session env), `Ok(None)` for a user caller (Codealong's GUI app or a user
/// terminal), and `Err(...)` when the caller process already exited before it could be verified.
pub(crate) fn caller_session_for_pid<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a Session>, pid: u32) -> std::result::Result<Option<String>, String> {
    let chain = chain_with_refresh(pid, chain_of, procs::refresh_snapshot);
    let extra: Vec<&'a Session> = extra.into_iter().collect();
    caller_session_in(board, &extra, &chain, std::process::id(), |p| {
        procs::environment(p)
            .map(|env| {
                let var = env.get(crate::start::SESSION_VAR).filter(|v| !v.trim().is_empty()).cloned();
                (crate::harness::started_under(&env), var)
            })
            .unwrap_or_default()
    })
}

fn caller_session_in<'a>(
    board: &'a Board,
    extra: &[&'a Session],
    chain: &[(u32, String)],
    server_pid: u32,
    env_of: impl Fn(u32) -> (Vec<(Harness, String)>, Option<String>),
) -> std::result::Result<Option<String>, String> {
    if chain.is_empty() {
        return Err("Couldn't verify caller process.".into());
    }
    let live: Vec<&Session> = sessions_once(&board.lanes).into_iter().map(|(s, _)| s).chain(extra.iter().copied()).filter(|s| s.live).collect();
    let app = chain.iter().enumerate().skip(1).find_map(|(i, (p, _))| (*p == server_pid).then_some(i));
    let scope = &chain[..app.unwrap_or(chain.len())];
    if let Some(key) = scope.iter().find_map(|(p, _)| live.iter().find(|s| s.pid == Some(*p))).map(|s| s.key.clone()) {
        return Ok(Some(key));
    }
    let (inherited_under, inherited_var) = app.map(|i| env_of(chain[i].0)).unwrap_or_default();
    for (p, _) in scope {
        let (under, session_var) = env_of(*p);
        if let Some(key) = under
            .into_iter()
            .filter(|u| !inherited_under.contains(u))
            .find_map(|(h, id)| live.iter().find(|s| s.harness == h && s.id == id))
            .map(|s| s.key.clone())
        {
            return Ok(Some(key));
        }
        if *p != server_pid {
            if let Some(var) = session_var.filter(|v| inherited_var.as_deref() != Some(v.as_str())) {
                return Ok(Some(var));
            }
        }
    }
    Ok(None)
}

/// The live session nearest above this command, given its chain of processes (`chain`, this
/// command first, each with its name): a session started from another's shell (`claude -p` run
/// by an agent) is inside it. The chain is read only as far as Codealong's own app, a process of
/// the same program as this command: what the app runs (a helper through its Codex service) isn't
/// run by the session whose shell started the app, which it would otherwise be taken for once the
/// app was opened from an agent's terminal (2026-10-14).
fn session_above(chain: &[(u32, String)], live: &[&Session]) -> Option<String> {
    let (_, me) = chain.first()?;
    chain.iter().skip(1).take_while(|(_, name)| name != me).find_map(|(p, _)| live.iter().find(|s| s.pid == Some(*p))).map(|s| s.key.clone())
}

/// The session Codealong runs itself (`Session::hosted`) that this command runs under, which
/// `session_above` can't find: the board gives such a session no process (acp.rs `overlay`). Its
/// harness gives what it runs the session's ID in their environment (`Adapter::session_var`, read
/// from a process's by `under`), so it's the nearest process of the chain below Codealong's app
/// whose environment names a live hosted session. A command not under the app isn't one's, and
/// the IDs the app itself started with are passed on to everything the app runs, beside the
/// session's own (a Codex thread's commands keep a `CLAUDE_CODE_SESSION_ID` the app had). Before
/// this, such a session was found only by its record of the command, which a Claude Code session
/// Codealong ran had often not written yet when a command run at once read it, so `start
/// --helper` and `session done` refused the session as none (2026-10-16); and a Codex helper
/// that ran `session send` from a script had no call that was the command, so its message to its
/// parent went as nobody's and was held for that session's user (2026-10-27).
fn hosted_above(chain: &[(u32, String)], live: &[&Session], under: impl Fn(u32) -> Vec<(Harness, String)>) -> Option<String> {
    let (_, me) = chain.first()?;
    let app = 1 + chain.iter().skip(1).position(|(_, name)| name == me)?;
    let inherited = under(chain[app].0);
    chain[..app]
        .iter()
        .flat_map(|(p, _)| under(*p))
        .filter(|named| !inherited.contains(named))
        .find_map(|(harness, id)| live.iter().find(|s| s.hosted && s.harness == harness && s.id == id))
        .map(|s| s.key.clone())
}

/// How recently a session that isn't in a turn by the board's last look was active, for it to
/// be running this command anyway: the board can lag a turn that just started.
const RUNNING_MS: i64 = 5 * 60 * 1000;

/// The session whose unanswered tool call runs the command with `args`, when exactly one has such a call:
/// how a session is found when no process above this one is a session the board knows. The
/// Codex app runs every thread's commands under one process, and OpenCode runs its tools in its
/// service; each writes a call to its record before running it. A live session whose commands
/// are its own process's children isn't asked: that process isn't above this one. Otherwise an
/// agent that hands another the command in a prompt would match as well.
fn running_in_with<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a Session>, cfg: &Config, args: &[String], now: i64) -> Option<String> {
    the_one_calling(board, extra, cfg, now, |a, ctx, s| a.open_calls(ctx, s), |call| runs_command(call, args))
}

/// The session that made a tool call, when exactly one that could be running it now
/// (`may_run_this`) has a call `made` says is it in its turn, answered or not: how
/// `codealong browser mcp` finds an app thread's session, as `running_in_with` finds a command's.
pub(crate) fn making_call_with<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a Session>, cfg: &Config, made: impl Fn(&str) -> bool, now: i64) -> Option<String> {
    the_one_calling(board, extra, cfg, now, |a, ctx, s| a.turn_calls(ctx, s), made)
}

/// The one session that could be running a call now whose `calls` have one that's `hit`.
fn the_one_calling<'a>(
    board: &'a Board,
    extra: impl IntoIterator<Item = &'a Session>,
    cfg: &Config,
    now: i64,
    calls: impl Fn(&dyn crate::harness::Adapter, &crate::harness::Ctx, &Session) -> Vec<String>,
    hit: impl Fn(&str) -> bool,
) -> Option<String> {
    let mut seen = std::collections::HashSet::new();
    let hits: Vec<String> = sessions_once(&board.lanes)
        .into_iter()
        .map(|(s, _)| s)
        .chain(extra)
        .filter(|s| seen.insert(s.key.as_str()))
        .filter(|s| may_run_this(s, now))
        .filter(|s| {
            let Some(account) = cfg.accounts.iter().find(|a| a.name == s.account) else { return false };
            calls(crate::harness::adapter(s.harness), &crate::harness::Ctx::of(account), s).iter().any(|call| hit(call))
        })
        .map(|s| s.key.clone())
        .collect();
    match hits.as_slice() {
        [one] => Some(one.clone()),
        _ => None,
    }
}

/// Whether a session could be running this command although no process above it is the
/// session's: it's in a turn, or was active a moment ago, and its commands don't run under a
/// process of its own that the board knows. Dead archived sessions are excluded; a live archived
/// session (e.g. a Codex app thread or OpenCode session still executing a tool call) stays
/// eligible so caller identity and boundary veiling cannot be bypassed by archiving.
fn may_run_this(s: &Session, now: i64) -> bool {
    let turn = matches!(s.status, Status::Working | Status::Needs) || now - s.last_activity < RUNNING_MS;
    (!s.archived || s.live) && turn && !(s.live && s.pid.is_some() && crate::harness::adapter(s.harness).runs_its_commands())
}

/// Whether a recorded tool call runs this command, given its arguments: `codealong` as a
/// command (not a folder such as `projects/codealong`) followed by the subcommand, past any
/// options, and every one-word argument (ids, options, values) somewhere in the call. Free
/// text is left out, since quoting and escapes change how it's written; the words may sit
/// apart, as in a loop over ids.
fn runs_command(call: &str, args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|a| !a.is_empty() && a.is_ascii() && !a.contains(|c: char| c.is_whitespace() || "\"'`\\$".contains(c))).collect();
    let Some(sub) = words.iter().find(|w| !w.starts_with('-')) else { return false };
    let invoked = call.match_indices("codealong").any(|(i, m)| {
        // Past a quote that closed the command's path, escaped or not.
        let rest = call[i + m.len()..].trim_start_matches(['"', '\'', '\\']);
        let next = rest.split_whitespace().find(|w| !w.starts_with('-'));
        rest.starts_with(char::is_whitespace) && next.and_then(|w| w.strip_prefix(*sub)).is_some_and(|after| !after.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    });
    invoked && words.iter().all(|w| call.contains(w))
}

// ---- account check ----

/// What `account check` answers, as `account check --json` prints it.
#[derive(Serialize, serde::Deserialize, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountCheck {
    /// A session runs the command.
    pub(crate) found: bool,
    /// How it was found, as `whoami` says: `process`, `record` or `environment`. `process` also
    /// covers a command under the ACP adapter Codealong runs an account's sessions in.
    pub(crate) how: Option<String>,
    /// The session, where it's known: under an adapter that runs several sessions, it's named
    /// only when it's the one of them in a turn.
    pub(crate) session: Option<String>,
    pub(crate) account: Option<String>,
    pub(crate) harness: Option<String>,
    pub(crate) sign_in: Option<crate::signin::SignIn>,
    /// The routing groups the account is in.
    pub(crate) groups: Vec<String>,
    /// The boundary the account is in and qualifies for, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) boundary: Option<String>,
    /// With `--group` asked about: whether the account is in that routing group or boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) in_group: Option<bool>,
    /// With `--boundary` asked about: whether the account is in that boundary.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) in_boundary: Option<bool>,
}

/// How long `account check` has, from when it's asked, before it answers with what it has: a
/// guard hook gives it 3 seconds in all.
const CHECK_BUDGET: std::time::Duration = std::time::Duration::from_millis(2200);
/// How long a provider is asked when nothing else took the time.
pub(crate) const PROVIDER_WAIT: std::time::Duration = std::time::Duration::from_millis(1800);

/// The server's answer to `account check` for the command `pid`: the session found as `whoami`
/// finds it, by the board as it is, and the account's sign-in as it's kept (signin.rs).
pub(crate) fn account_check_on(engine: &crate::engine::Handle, pid: u32, args: &[String], var: Option<&str>, group: Option<&str>, boundary: Option<&str>) -> std::result::Result<AccountCheck, String> {
    let cfg = crate::config::current().map_err(|e| format!("{e:#}"))?;
    account_check_on_with(engine, &cfg, pid, args, var, group, boundary)
}

/// `account_check_on` against an explicit `cfg`, consulting one atomic `(board, archived)`
/// snapshot so running archived agents retain caller identity and boundary restrictions.
pub(crate) fn account_check_on_with(engine: &crate::engine::Handle, cfg: &Config, pid: u32, args: &[String], var: Option<&str>, group: Option<&str>, boundary: Option<&str>) -> std::result::Result<AccountCheck, String> {
    let asked = std::time::Instant::now();
    // Read one consistent `(board, archived)` snapshot without holding any lock across provider I/O.
    let (board, archived) = engine.snapshot();
    let Ok(me) = session_running_with(
        &board,
        archived.iter().map(|(_, s)| s),
        |k| Ok::<bool, std::convert::Infallible>(archived.contains(k)),
        cfg,
        pid,
        args,
        var,
        now_ms(),
    );
    let found = me.0.as_deref().and_then(|k| account_of_session_with(&board, archived.iter().map(|(_, s)| s), k));
    // Only a session found by its process or its record is surer than the adapter's account.
    let by_adapter = if matches!(me.1, Some("process" | "record")) {
        None
    } else {
        let server = std::process::id();
        let chain: Vec<u32> = chain_with_refresh(pid, chain_of, procs::refresh_snapshot).iter().map(|(p, _)| *p).take_while(|p| *p != server).collect();
        let live: Vec<&Session> = sessions_once(&board.lanes).into_iter().map(|(s, _)| s).chain(archived.iter().map(|(_, s)| s)).filter(|s| s.live).collect();
        adapter_caller(&chain, &crate::acp::live_adapters(), &live, crate::acp::adapter_pid, now_ms())
    };
    // What finding the session took comes off the provider's time.
    let left = CHECK_BUDGET.saturating_sub(asked.elapsed()).min(PROVIDER_WAIT);
    let sign_in = |a: &crate::config::AccountCfg| crate::signin::current_within(a, now_ms(), left);
    match by_adapter {
        Some((account, session)) => account_check_under_adapter(cfg, &account, session, group, boundary, sign_in),
        None => account_check_for(cfg, me, found, group, boundary, sign_in),
    }
}

/// The account whose ACP adapter runs the command, given the command's processes up to
/// Codealong's server (`chain`, the command first), each live adapter's process and account, and
/// the session it's for where that can be told. Codex runs every thread's hooks under the one
/// app-server its adapter shares among the account's sessions, with no thread ID in their
/// environment, so a guard hook's `account check` in a session Codealong runs found no session and
/// refused every command that needed a work sign-in (2026-12-19). An adapter is one account's, so
/// the account is sure; the session is named only when it's the one loaded on that adapter in a
/// turn. A chain under no adapter, or under two, has no answer here.
fn adapter_caller(chain: &[u32], adapters: &[(u32, String)], live: &[&Session], adapter_of: impl Fn(&str) -> Option<u32>, now: i64) -> Option<(String, Option<String>)> {
    let mut above = chain.iter().skip(1).flat_map(|p| adapters.iter().filter(move |(a, _)| a == p));
    let (pid, account) = above.next()?;
    if above.next().is_some() {
        return None;
    }
    let mut running = live.iter().filter(|s| s.hosted && &s.account == account && adapter_of(&s.key) == Some(*pid) && may_run_this(s, now));
    let session = match (running.next(), running.next()) {
        (Some(s), None) => Some(s.key.clone()),
        _ => None,
    };
    Some((account.clone(), session))
}

/// `account check`'s answer from a board and `extra` extracted archived sessions, the provider
/// asked as `ask` says.
pub(crate) fn account_check_of_with<'a>(
    board: &'a Board,
    extra: impl IntoIterator<Item = &'a crate::model::Session>,
    cfg: &Config,
    me: (Option<String>, Option<&'static str>),
    group: Option<&str>,
    ask: crate::signin::Ask,
    now: i64,
) -> std::result::Result<AccountCheck, String> {
    let found = me.0.as_deref().and_then(|k| account_of_session_with(board, extra, k));
    account_check_for(cfg, me, found, group, None, |a| crate::signin::current(a, now, ask))
}

/// The account and harness of the session `key` across live `board` lanes and `extra` sessions.
pub(crate) fn account_of_session_with<'a>(board: &'a Board, extra: impl IntoIterator<Item = &'a crate::model::Session>, key: &str) -> Option<(String, String)> {
    sessions_once(&board.lanes)
        .into_iter()
        .map(|(s, _)| s)
        .chain(extra)
        .find(|s| s.key == key)
        .map(|s| (s.account.clone(), s.harness.config().to_string()))
}

/// `account check`'s answer, given the session found (`me`) and how, its account and harness
/// where the board has it (`found`), and how to read a sign-in. A session found by the variable
/// alone isn't on the board yet: its key names its account.
pub(crate) fn account_check_for(cfg: &Config, me: (Option<String>, Option<&'static str>), found: Option<(String, String)>, group: Option<&str>, boundary: Option<&str>, sign_in_of: impl Fn(&crate::config::AccountCfg) -> crate::signin::SignIn) -> std::result::Result<AccountCheck, String> {
    let asked_group = group_asked(cfg, group)?;
    let asked_boundary = boundary_asked(cfg, boundary)?;
    let (Some(key), how) = me else {
        return Ok(nobody(asked_group.is_some(), asked_boundary.is_some()));
    };
    let (account, harness) = found.unwrap_or_else(|| {
        let mut parts = key.splitn(3, ':');
        let harness = parts.next().unwrap_or_default().to_string();
        (parts.next().unwrap_or_default().to_string(), harness)
    });
    Ok(check_of(cfg, asked_group, asked_boundary, Some(key), how, account, harness, sign_in_of))
}

/// `account check`'s answer for a command under `account`'s ACP adapter (`adapter_caller`), found
/// by its process, naming `session` where it's known. An account config.toml doesn't have is one
/// Codealong can't say the harness or sign-in of, so it's no answer.
fn account_check_under_adapter(cfg: &Config, account: &str, session: Option<String>, group: Option<&str>, boundary: Option<&str>, sign_in_of: impl Fn(&crate::config::AccountCfg) -> crate::signin::SignIn) -> std::result::Result<AccountCheck, String> {
    let asked_group = group_asked(cfg, group)?;
    let asked_boundary = boundary_asked(cfg, boundary)?;
    let Some(configured) = cfg.accounts.iter().find(|a| a.name == account) else {
        return Ok(nobody(asked_group.is_some(), asked_boundary.is_some()));
    };
    Ok(check_of(cfg, asked_group, asked_boundary, session, Some("process"), account.to_string(), configured.harness.clone(), sign_in_of))
}

enum AskedGroup<'c> {
    Group(&'c crate::config::RoutingGroupCfg, Option<&'c crate::config::BoundaryCfg>),
    Boundary(&'c crate::config::BoundaryCfg),
}

/// The routing group or boundary `account check --group` asked about, which config.toml must have.
/// If a boundary shares the routing group's name, carry both so membership in the boundary is still
/// enforced even if a hand-edited config added an outside account to the routing group.
fn group_asked<'c>(cfg: &'c Config, group: Option<&str>) -> std::result::Result<Option<AskedGroup<'c>>, String> {
    let Some(name) = group else { return Ok(None) };
    let want = name.trim();
    let b = crate::boundary::named(cfg, want);
    if let Some(g) = cfg.routing.groups.iter().find(|g| g.name.trim() == want) {
        return Ok(Some(AskedGroup::Group(g, b)));
    }
    if let Some(b) = b {
        return Ok(Some(AskedGroup::Boundary(b)));
    }
    Err(format!("There's no routing group or boundary named {name:?} in config.toml."))
}

/// The boundary `account check --boundary` asked about, which config.toml must have.
fn boundary_asked<'c>(cfg: &'c Config, boundary: Option<&str>) -> std::result::Result<Option<&'c crate::config::BoundaryCfg>, String> {
    match boundary {
        Some(name) => Ok(Some(crate::boundary::named(cfg, name).ok_or_else(|| format!("There's no boundary named {name:?} in config.toml."))?)),
        None => Ok(None),
    }
}

/// `account check`'s answer when no session runs the command.
fn nobody(asked_group: bool, asked_boundary: bool) -> AccountCheck {
    AccountCheck {
        in_group: asked_group.then_some(false),
        in_boundary: asked_boundary.then_some(false),
        ..AccountCheck::default()
    }
}

/// `account check`'s answer for a command run on `account`, found as `how` says.
#[allow(clippy::too_many_arguments)]
fn check_of(
    cfg: &Config,
    asked_group: Option<AskedGroup<'_>>,
    asked_boundary: Option<&crate::config::BoundaryCfg>,
    session: Option<String>,
    how: Option<&'static str>,
    account: String,
    harness: String,
    sign_in_of: impl Fn(&crate::config::AccountCfg) -> crate::signin::SignIn,
) -> AccountCheck {
    let configured = cfg.accounts.iter().find(|a| a.name == account);
    let sign_in = configured.map(sign_in_of);
    let qualifies = sign_in.as_ref().is_some_and(|s| s.qualifies());
    let verified = configured.is_some() && how != Some("environment");
    AccountCheck {
        found: true,
        how: how.map(str::to_string),
        session,
        groups: if configured.is_some() { crate::boundary::groups_of(cfg, &account, qualifies) } else { Vec::new() },
        boundary: if configured.is_some() { crate::boundary::boundary_of(cfg, &account, qualifies) } else { None },
        // Found by the variable alone, which an agent can set, it's in no group or boundary: a hook
        // that goes by the exit code never lets it in.
        in_group: asked_group.map(|g| {
            verified
                && match g {
                    AskedGroup::Group(g, same_b) => {
                        crate::boundary::in_group(cfg, g, &account, qualifies)
                            && same_b.is_none_or(|b| crate::boundary::in_boundary(b, &account, qualifies))
                    }
                    AskedGroup::Boundary(b) => crate::boundary::in_boundary(b, &account, qualifies),
                }
        }),
        in_boundary: asked_boundary.map(|b| verified && crate::boundary::in_boundary(b, &account, qualifies)),
        account: Some(account),
        harness: Some(harness),
        sign_in,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn session(key: &str, live: bool, visitor: Option<&str>) -> Session {
        Session { live, status_since: Some(0), visitor: visitor.map(String::from), ..crate::fixtures::session(key) }
    }

    pub(crate) fn boundary_cfg() -> Config {
        let account = |name: &str| crate::config::AccountCfg { name: name.into(), harness: "claude".into(), home: format!("/nonexistent/{name}"), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None };
        let mut cfg = Config { accounts: vec![account("claude-work"), account("claude")], ..Config::default() };
        let member = crate::config::GroupMemberCfg { account: "claude-work".into(), model: String::new(), effort: String::new() };
        cfg.boundaries = vec![crate::config::BoundaryCfg { name: "authorized".into(), accounts: vec!["claude-work".into()], ..Default::default() }];
        cfg.routing.groups = vec![crate::config::RoutingGroupCfg { name: "authorized".into(), members: vec![member], ..Default::default() }];
        cfg
    }

    pub(crate) fn signed(qualifies: bool) -> impl Fn(&crate::config::AccountCfg) -> crate::signin::SignIn {
        move |a| crate::signin::SignIn { account: a.name.clone(), plan: Some(if qualifies { "team" } else { "max" }.into()), commercial: qualifies, verified: qualifies, as_of: Some(1), ..Default::default() }
    }

    /// A Codex helper's command, run under the app opened from a Claude session's terminal, was
    /// taken for that session's: its byline named it and the reply went there (2026-10-14).
    #[test]
    fn a_command_is_a_sessions_only_up_to_codealongs_own_app() {
        let at = |key: &str, pid: u32| Session { pid: Some(pid), ..session(key, true, None) };
        let (setup, agent) = (at("claude:claude:setup", 100), at("claude:claude:agent", 300));
        let live = [&setup, &agent];
        let chain = |links: &[(u32, &str)]| links.iter().map(|(p, n)| (*p, n.to_string())).collect::<Vec<_>>();
        // Under the app's Codex service, which the app runs, under the shell of the session that opened it.
        let helper = chain(&[(50, "codealong"), (51, "zsh"), (52, "codex"), (53, "node"), (60, "codealong"), (61, "zsh"), (100, "claude")]);
        assert_eq!(session_above(&helper, &live), None);
        // A session's own shell finds it, a `claude -p` started from another's the nearer one.
        assert_eq!(session_above(&chain(&[(50, "codealong"), (51, "zsh"), (300, "claude"), (60, "codealong")]), &live).as_deref(), Some("claude:claude:agent"));
        assert_eq!(session_above(&chain(&[(50, "codealong"), (51, "zsh"), (300, "claude"), (52, "zsh"), (100, "claude")]), &live).as_deref(), Some("claude:claude:agent"));
    }

    #[test]
    fn paging_requires_the_sessions_actual_adapter_and_an_unambiguous_call() {
        let hosted = |id: &str| Session { id: id.into(), hosted: true, pid: None, ..session(&format!("claude:atlas:{id}"), true, None) };
        let (mine, other) = (hosted("oak"), hosted("birch"));
        let caller = |pid, shell: &str, open: &str| {
            paging_in(&[50, 51, 52, 53], &[&mine, &other], |_| Some(pid), |p| match p {
                50 => vec![(Harness::Claude, "oak".into())],
                51 => vec![(Harness::Claude, shell.into())],
                _ => vec![],
            }, |s| s.id == open)
        };
        assert_eq!(caller(53, "oak", "oak"), Some(mine.key.clone()));
        assert_eq!(caller(60, "oak", "oak"), None);
        assert_eq!(caller(53, "birch", "oak"), None);
        assert_eq!(caller(53, "oak", "birch"), None);
    }

    /// A Claude Code session Codealong ran over ACP was found only by its record of the command,
    /// which it hadn't written yet when `start --helper` read it, so the helper was refused as
    /// started from no session (2026-10-16). The board gives it no process; its shells carry its ID.
    #[test]
    fn a_session_codealong_runs_is_found_by_the_id_its_shell_was_given_under_the_app() {
        let with_id = |key: &str| Session { id: key.rsplit(':').next().unwrap().to_string(), ..session(key, true, None) };
        let hosted = |key: &str| Session { hosted: true, pid: None, ..with_id(key) };
        let (mine, other) = (hosted("claude:claude:mine"), hosted("claude:claude:other"));
        let terminal = Session { pid: Some(400), ..with_id("claude:claude:term") };
        let live = [&mine, &other, &terminal];
        let chain = |links: &[(u32, &str)]| links.iter().map(|(p, n)| (*p, n.to_string())).collect::<Vec<_>>();
        // This command, the shell its session's claude started, that claude, the ACP adapter, the app.
        let under_app = chain(&[(50, "codealong"), (51, "zsh"), (52, "claude"), (53, "node"), (60, "codealong")]);
        let named = |env: &'static [(u32, &'static str)]| move |p: u32| env.iter().filter(|(q, _)| *q == p).map(|(_, id)| (Harness::Claude, id.to_string())).collect::<Vec<_>>();
        // Apple's zsh shows no environment; the command's own names the session.
        assert_eq!(hosted_above(&under_app, &live, named(&[(50, "mine")])).as_deref(), Some("claude:claude:mine"));
        // A `claude -p` run from its shell (54) names its own ID to what it runs, which isn't on
        // the board, and was started with the session's.
        let nested = chain(&[(50, "codealong"), (51, "zsh"), (54, "claude"), (55, "zsh"), (52, "claude"), (53, "node"), (60, "codealong")]);
        assert_eq!(hosted_above(&nested, &live, named(&[(50, "-p run"), (54, "mine")])).as_deref(), Some("claude:claude:mine"));
        // The app opened from a session's shell passes that ID to everything it runs, a Codex
        // helper's commands included.
        assert_eq!(hosted_above(&under_app, &live, named(&[(50, "other"), (53, "other"), (60, "other")])), None);
        // Not under the app, it isn't a hosted session's, and only a hosted one is found so.
        assert_eq!(hosted_above(&chain(&[(50, "codealong"), (51, "zsh"), (52, "claude")]), &live, named(&[(50, "mine")])), None);
        assert_eq!(hosted_above(&under_app, &live, named(&[(50, "term")])), None);
        // One that's gone from the board, or no longer live, isn't found.
        assert_eq!(hosted_above(&under_app, &[&other], named(&[(50, "mine")])), None);
    }

    /// A Codex helper Codealong ran sent its review to its parent from a script (`python3 -`
    /// calling `subprocess.run`), so no call in its rollout was the `codealong` command and the
    /// message went as nobody's, held for the parent's user (2026-10-27). Codex gives a thread's
    /// commands its ID, beside what its app-server inherited from the app.
    #[test]
    fn a_codex_thread_codealong_runs_is_found_by_its_id_through_a_wrapper() {
        let hosted = |harness: Harness, key: &str| Session { id: key.rsplit(':').next().unwrap().to_string(), harness, hosted: true, pid: None, ..session(key, true, None) };
        let (helper, boss) = (hosted(Harness::Codex, "codex:codex:helper"), hosted(Harness::Claude, "claude:claude:boss"));
        let live = [&helper, &boss];
        let chain = |links: &[(u32, &str)]| links.iter().map(|(p, n)| (*p, n.to_string())).collect::<Vec<_>>();
        // This command, the script, Codex's shell, its app-server, codex-acp, the app.
        let wrapped = chain(&[(50, "codealong"), (51, "python3"), (52, "bash"), (53, "codex"), (54, "node"), (60, "codealong")]);
        let env = |p: u32| match p {
            50 | 51 => vec![(Harness::Claude, "boss".to_string()), (Harness::Codex, "helper".to_string())],
            53 | 54 | 60 => vec![(Harness::Claude, "boss".to_string())],
            _ => vec![],
        };
        // The app was opened from the boss's shell, whose ID everything it runs keeps.
        assert_eq!(hosted_above(&wrapped, &live, env).as_deref(), Some("codex:codex:helper"));
        // Opened the usual way, the app has none.
        let fresh = |p: u32| if p <= 51 { vec![(Harness::Codex, "helper".to_string())] } else { vec![] };
        assert_eq!(hosted_above(&wrapped, &live, fresh).as_deref(), Some("codex:codex:helper"));
        // A thread's ID names only a Codex session.
        let claude_id = |p: u32| if p <= 51 { vec![(Harness::Claude, "helper".to_string())] } else { vec![] };
        assert_eq!(hosted_above(&wrapped, &live, claude_id), None);
    }

    #[test]
    fn only_sessions_without_a_process_of_their_own_above_this_one_are_asked() {
        let now = 10 * RUNNING_MS;
        let with = |harness: &str, status: &str, live: bool, pid: Option<u32>, active: i64| -> Session {
            let mut s = session("s", live, None);
            s.harness = serde_json::from_value(serde_json::json!(harness)).unwrap();
            s.status = serde_json::from_value(serde_json::json!(status)).unwrap();
            s.pid = pid;
            s.last_activity = active;
            s
        };
        // A Codex app thread in a turn has no process; OpenCode's tools run in its service,
        // whatever terminal shows the session.
        assert!(may_run_this(&with("codex", "working", true, None, 0), now));
        assert!(may_run_this(&with("opencode", "working", true, Some(42), 0), now));
        // Claude Code and a Codex terminal run commands under their own process, which the
        // process check already looked for.
        assert!(!may_run_this(&with("claude", "working", true, Some(42), now), now));
        assert!(!may_run_this(&with("codex", "working", true, Some(42), now), now));
        // Out of its turn and quiet for a while, or stopped & archived, it's running nothing.
        // A live archived Codex app / OpenCode session can still execute tool calls and must stay eligible.
        assert!(!may_run_this(&with("codex", "idle", false, None, now - RUNNING_MS - 1), now));
        assert!(may_run_this(&with("codex", "idle", false, None, now - 1000), now));
        assert!(!may_run_this(&Session { archived: true, ..with("codex", "working", false, None, now) }, now));
        assert!(may_run_this(&Session { archived: true, ..with("codex", "working", true, None, now) }, now));
    }

    #[test]
    fn a_tool_call_runs_this_command_only_when_it_invokes_it() {
        let args = |line: &str| line.split(' ').map(String::from).collect::<Vec<_>>();
        let done = args("todo done t-abc");
        // Claude Code's command, with a `cd` first, or through the plugin's quoted shim.
        assert!(runs_command("cd /Users/me/projects/codealong-x && codealong todo done t-abc", &done));
        assert!(runs_command("\"${CLAUDE_PLUGIN_ROOT}/bin/codealong\" --json todo done t-abc", &done));
        assert!(runs_command("/Users/me/codealong-target/debug/codealong todo done t-abc", &done));
        // A loop puts the id before the command.
        assert!(runs_command("for id in t-abc t-def; do codealong todo done $id; done", &done));
        // Codex's code mode, escaped in a string, after other commands; OpenCode's input as JSON.
        assert!(runs_command(r#"text(await tools.exec_command({cmd:\"sed -n '1,20p' a.rs\ncodealong whoami\",\"max_output_tokens\":8000}));"#, &args("whoami")));
        assert!(runs_command(r#"{"command":"codealong todo start t-abc","description":"Start it"}"#, &args("todo start t-abc")));
        // Free text isn't matched word for word; ids and options are.
        let add = vec!["todo".to_string(), "update".into(), "t-abc".into(), "--title".into(), "It's \"done\"".into()];
        assert!(runs_command("codealong todo update t-abc --title 'It'\\''s \"done\"'", &add));
        // The repo's folder isn't the command; another id or subcommand isn't this call.
        assert!(!runs_command("cd ~/projects/codealong && grep -n whoami src-tauri/src/cli.rs", &args("whoami")));
        assert!(!runs_command("cat ~/Library/Application\\ Support/Codealong/codealong.sock whoami", &args("whoami")));
        assert!(!runs_command("codealong todo done t-other", &done));
        assert!(!runs_command("codealong todo start t-abc", &done));
        assert!(!runs_command("codealong whoamix", &args("whoami")));
        assert!(!runs_command("anything", &[]));
    }

    #[test]
    fn caller_session_in_identifies_agents_across_pid_hosted_and_env_without_trusting_process_names() {
        let mut s_cli = Session::new(Harness::Claude, "claude", "cli-1");
        s_cli.live = true;
        s_cli.pid = Some(200);
        let mut s_hosted = Session::new(Harness::Codex, "codex", "hosted-1");
        s_hosted.live = true;
        s_hosted.hosted = true;
        let mut s_app = Session::new(Harness::Codex, "codex", "app-1");
        s_app.live = true;
        let board = Board { lanes: vec![crate::fixtures::lane("/r", vec![s_cli.clone(), s_hosted.clone(), s_app.clone()])], ..Board::default() };
        let empty_env = |_: u32| (Vec::new(), None);

        // Empty ancestry (disconnected process) is refused rather than treated as user.
        assert!(caller_session_in(&board, &[], &[], 999, empty_env).is_err());

        // Plain user terminal or GUI app under launchd is allowed.
        let user_chain = vec![(500, "codealong".into()), (400, "zsh".into()), (1, "launchd".into())];
        assert_eq!(caller_session_in(&board, &[], &user_chain, 999, empty_env), Ok(None));

        // Agent running a renamed binary ("Codealong") under its session PID is still caught.
        let spoof_chain = vec![(501, "Codealong".into()), (300, "zsh".into()), (200, "claude".into()), (1, "launchd".into())];
        assert_eq!(caller_session_in(&board, &[], &spoof_chain, 999, empty_env), Ok(Some(s_cli.key.clone())));

        // Hosted agent running under server_pid is caught by its non-inherited session env var,
        // ignoring an ancestor session var inherited by the server itself.
        let hosted_chain = vec![(600, "python3".into()), (550, "sh".into()), (999, "codealong".into()), (200, "claude".into())];
        let hosted_env = |p: u32| match p {
            999 => (vec![(Harness::Claude, "cli-1".into())], None),
            600 => (vec![(Harness::Claude, "cli-1".into()), (Harness::Codex, "hosted-1".into())], None),
            _ => (Vec::new(), None),
        };
        assert_eq!(caller_session_in(&board, &[], &hosted_chain, 999, hosted_env), Ok(Some(s_hosted.key.clone())));

        // Codex/desktop app tool subprocess outside server_pid is caught via session env var.
        let app_chain = vec![(700, "python3".into()), (1, "launchd".into())];
        let app_env = |p: u32| if p == 700 { (vec![(Harness::Codex, "app-1".into())], None) } else { (Vec::new(), None) };
        assert_eq!(caller_session_in(&board, &[], &app_chain, 999, app_env), Ok(Some(s_app.key)));

        // Cached hit skips refresh; stale snapshot miss refreshes once and verifies the live caller;
        // a miss even after refresh still fails closed.
        let mut refreshes = 0;
        let hit = chain_with_refresh(500, |_| user_chain.clone(), || refreshes += 1);
        assert_eq!(hit, user_chain);
        assert_eq!(refreshes, 0, "cached hit must not refresh snapshot");

        let refreshed = std::cell::Cell::new(false);
        let recovered = chain_with_refresh(
            500,
            |_| if refreshed.get() { user_chain.clone() } else { Vec::new() },
            || {
                refreshes += 1;
                refreshed.set(true);
            },
        );
        assert_eq!(refreshes, 1);
        assert_eq!(caller_session_in(&board, &[], &recovered, 999, empty_env), Ok(None));

        let mut miss_refreshes = 0;
        let still_missing = chain_with_refresh(500, |_| Vec::new(), || miss_refreshes += 1);
        assert_eq!(miss_refreshes, 1);
        assert!(caller_session_in(&board, &[], &still_missing, 999, empty_env).is_err());
    }

    #[test]
    fn account_check_says_the_sessions_account_its_sign_in_and_whether_its_in_the_group() {
        let cfg = boundary_cfg();
        let me = || (Some("claude:claude-work:k1".to_string()), Some("process"));
        let found = || Some(("claude-work".to_string(), "claude".to_string()));
        let c = account_check_for(&cfg, me(), found(), Some("authorized"), Some("authorized"), signed(true)).unwrap();
        assert!(c.found && c.in_group == Some(true) && c.in_boundary == Some(true) && c.boundary.as_deref() == Some("authorized") && c.groups == ["authorized"] && c.how.as_deref() == Some("process"));
        let c = account_check_for(&cfg, me(), found(), Some("authorized"), Some("authorized"), signed(false)).unwrap();
        assert_eq!((c.in_group, c.in_boundary, c.boundary), (Some(false), Some(false), None), "a member whose sign-in doesn't qualify is outside a boundary");
        assert_eq!(account_check_for(&cfg, me(), found(), None, None, signed(false)).unwrap().in_group, None);
        // By the variable alone the board doesn't have it yet: the key names the account.
        let c = account_check_for(&cfg, (Some("claude:claude:k2".into()), Some("environment")), None, Some("authorized"), None, signed(true)).unwrap();
        assert_eq!((c.account.as_deref(), c.harness.as_deref(), c.in_group), (Some("claude"), Some("claude"), Some(false)));
        let claimed = account_check_for(&cfg, (Some("claude:claude-work:k3".into()), Some("environment")), None, Some("authorized"), Some("authorized"), signed(true)).unwrap();
        assert_eq!((claimed.account.as_deref(), claimed.in_group, claimed.in_boundary), (Some("claude-work"), Some(false), Some(false)), "the variable alone, which an agent can set, is in no group or boundary");
        let none = account_check_for(&cfg, (None, None), None, Some("authorized"), Some("authorized"), signed(true)).unwrap();
        assert!(!none.found && none.session.is_none() && none.in_boundary == Some(false));
        assert!(account_check_for(&cfg, me(), found(), Some("reviewers"), None, signed(true)).is_err(), "a group config.toml doesn't have");
        assert!(account_check_for(&cfg, me(), found(), None, Some("missing"), signed(true)).is_err(), "a boundary config.toml doesn't have");

        // Hand-edited config where routing group `authorized` adds an outside account: fails closed.
        let drifted = crate::config::load_text(
            r#"
[[accounts]]
name = "claude"
harness = "claude"
home = "~/.claude"

[[accounts]]
name = "claude-work"
harness = "claude"
home = "~/.claude-work"

[[boundaries]]
name = "authorized"
accounts = ["claude-work"]

[[routing.groups]]
name = "authorized"
members = [{ account = "claude-work" }, { account = "claude" }]
"#,
        )
        .unwrap();
        let outside = account_check_for(&drifted, (Some("claude:claude:k1".into()), Some("process")), Some(("claude".into(), "claude".into())), Some("authorized"), Some("authorized"), signed(true)).unwrap();
        assert_eq!((outside.in_group, outside.in_boundary), (Some(false), Some(false)), "outside account must not pass --group authorized when boundary authorized exists");
        let inside = account_check_for(&drifted, me(), found(), Some("authorized"), Some("authorized"), signed(true)).unwrap();
        assert_eq!((inside.in_group, inside.in_boundary), (Some(true), Some(true)));
    }

    /// A Codex session Codealong ran had its guard hook refuse every command that needed a work
    /// sign-in: Codex runs a thread's hooks under the app-server its adapter shares among the
    /// account's sessions, with no thread ID, so `account check` found no session (2026-12-19).
    /// The adapter is one account's, which is the answer; the session is named only when it's the
    /// one on that adapter in a turn.
    #[test]
    fn a_command_under_an_accounts_adapter_is_on_that_account() {
        let now = 10 * RUNNING_MS;
        let hosted = |account: &str, id: &str, status: Status| Session { hosted: true, live: true, status, last_activity: 0, ..Session::new(Harness::Codex, account, id) };
        let (busy, quiet, other) = (hosted("codex-work", "busy", Status::Working), hosted("codex-work", "quiet", Status::Idle), hosted("codex", "other", Status::Working));
        // This command, the guard's node, the hook's shell, the shared codex app-server, codex-acp.
        let chain = [50, 51, 52, 53, 54];
        let adapters = [(54, "codex-work".to_string()), (70, "codex".to_string())];
        let on = |key: &str| Some(if key.ends_with(":other") { 70 } else { 54 });
        let caller = |chain: &[u32], live: &[&Session]| adapter_caller(chain, &adapters, live, on, now);
        let account = |session: Option<&Session>| Some(("codex-work".to_string(), session.map(|s| s.key.clone())));
        assert_eq!(caller(&chain, &[&busy, &quiet, &other]), account(Some(&busy)));
        // Two of its sessions in a turn: the account, and no session.
        let also = hosted("codex-work", "also", Status::Needs);
        assert_eq!(caller(&chain, &[&busy, &also, &quiet]), account(None));
        // None on the board yet, or none loaded on that adapter: the adapter still says the account.
        assert_eq!(caller(&chain, &[]), account(None));
        assert_eq!(adapter_caller(&chain, &adapters, &[&busy], |_| None, now), account(None));
        // Under no adapter (a terminal), or with only the command itself an adapter's pid, no answer.
        assert_eq!(caller(&[50, 51, 52], &[&busy]), None);
        assert_eq!(caller(&[54, 51, 52], &[&busy]), None);
        // Under two adapters, or one process that two accounts' adapters claim, no answer.
        assert_eq!(caller(&[50, 54, 70], &[&busy]), None);
        assert_eq!(adapter_caller(&chain, &[(54, "codex-work".into()), (54, "codex".into())], &[&busy], on, now), None);

        // Found so, it's found by its process, which a guard hook takes, and it's in the account's groups.
        let cfg = boundary_cfg();
        let c = account_check_under_adapter(&cfg, "claude-work", None, Some("authorized"), None, signed(true)).unwrap();
        assert!(c.found && c.how.as_deref() == Some("process") && c.session.is_none() && c.in_group == Some(true));
        assert_eq!((c.account.as_deref(), c.harness.as_deref()), (Some("claude-work"), Some("claude")));
        assert_eq!(account_check_under_adapter(&cfg, "claude-work", None, Some("authorized"), None, signed(false)).unwrap().in_group, Some(false));
        // An account config.toml doesn't have can't be said of.
        let gone = account_check_under_adapter(&cfg, "elsewhere", Some("codex:elsewhere:a".into()), Some("authorized"), None, signed(true)).unwrap();
        assert!(!gone.found && gone.in_group == Some(false));
    }

    /// `account check` as the server answers it for a hook in a session Codealong runs: the
    /// command's processes climb to its account's adapter, and nothing in them names the session.
    #[test]
    #[cfg_attr(windows, ignore = "Git Bash starts a background job by fork and exec, whose Windows parent is gone by then, so nothing climbs to its shell")]
    fn account_check_answers_a_hook_under_a_hosted_sessions_adapter() {
        let dir = crate::store::test_dir("caller-adapter-hook");
        let account = "test-caller-adapter";
        let (busy, quiet) = (Session::key_for(Harness::Codex, account, "busy"), Session::key_for(Harness::Codex, account, "quiet"));
        let hook_pid = dir.join("hook-pid");
        let script = format!("sleep 30 & echo {} > '{}'; while IFS= read -r line; do :; done", crate::procs::LAST_PID, hook_pid.display());
        let adapter = crate::acp::tests::hosting(account, &[&busy, &quiet], &script, &dir);
        crate::acp::tests::wait_until("the hook started", 10, || std::fs::read_to_string(&hook_pid).is_ok_and(|s| s.ends_with('\n')));
        let hook: u32 = std::fs::read_to_string(&hook_pid).unwrap().trim().parse().unwrap();
        crate::acp::tests::wait_until("the hook under its adapter", 10, || chain_of(hook).iter().any(|(p, _)| *p == adapter));

        let mut cfg = boundary_cfg();
        cfg.accounts.push(crate::config::AccountCfg { name: account.into(), harness: "codex".into(), home: format!("/nonexistent/{account}"), ..cfg.accounts[0].clone() });
        let check = |busy_status: Status| {
            let at = |key: &str, status: Status| Session { hosted: true, live: true, status, last_activity: 0, ..Session::new(Harness::Codex, account, key.rsplit(':').next().unwrap()) };
            let board = Board { lanes: vec![crate::fixtures::lane("/w", vec![at(&busy, busy_status), at(&quiet, Status::Working)])], ..Board::default() };
            account_check_on_with(&crate::engine::Handle::for_tests_extracted(board), &cfg, hook, &["account".into(), "check".into()], None, None, None).unwrap()
        };
        let one = check(Status::Idle);
        assert!(one.found, "a hook under the account's adapter isn't a person's terminal");
        assert_eq!((one.how.as_deref(), one.account.as_deref(), one.harness.as_deref()), (Some("process"), Some(account), Some("codex")));
        assert_eq!(one.session.as_deref(), Some(quiet.as_str()), "the one session on the adapter in a turn");
        assert!(one.sign_in.is_some());
        let both = check(Status::Working);
        assert!(both.found && both.session.is_none() && both.account.as_deref() == Some(account));
        // Nor is the adapter's own pid a command under it.
        assert!(!account_check_on_with(&crate::engine::Handle::for_tests_extracted(Board::default()), &cfg, adapter, &[], None, None, None).unwrap().found);

        crate::acp::tests::cleanup_session(account, &busy, &dir);
        crate::acp::tests::cleanup_session(account, &quiet, &dir);
    }
}
