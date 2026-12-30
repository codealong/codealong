//! Where a command's answers come from (`Client`): Codealong's server over its socket, or the
//! files when none answers, which give a light board (no git, PRs or visitors). Every handler is
//! handed one.
//!
//! - `board` is the board with what the session running the command may not read of a boundary
//!   group's sessions cut to their metadata (`veil`). The cut is made in the one copy that's
//!   kept, so `raw_board` is that copy as it stands: everything only until `board` has first
//!   been asked for, and cut after. It's for finding which session runs the command (`find_me`),
//!   which the cut waits on, and no way round the cut later. `loaded_board` is the one to look a
//!   name up on: it waits for a server's first scan after a start.
//! - What a command does to a session or a worktree is one of the app's own requests, asked with
//!   `act` (actions.rs): the server does it, or this command over the board when none runs. A
//!   todo change goes through `apply`, a start through `start`.
//! - A command that can't do without the server (`app` is None) says so, rather than answer from
//!   a board that can't keep what it asks for.

use std::collections::{HashMap, HashSet};

use anyhow::{anyhow, bail, Context, Result};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::actions;
use crate::api;
use crate::caller::{account_check_of_with, AccountCheck};
use crate::config::{self, Config};
use crate::engine;
use crate::model::{Board, Lane, Session};
use crate::search;
use crate::server::{self, Request};
use crate::start::{self, Place, StartSpec};
use crate::todos::{self, TodoOp, TodoStore};
use crate::util::now_ms;

use super::*;

/// How long a lookup waits for the app's first scan after a start (`Client::loaded_board`), which
/// took 3 to 7 s at a load of 100 to 300 on 2026-10-22's relaunches, how often it asks, and how
/// long it waits for an answer.
const LOADING_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
const LOADING_EVERY: std::time::Duration = std::time::Duration::from_millis(500);
const LOADING_ASK: std::time::Duration = std::time::Duration::from_secs(5);

/// Waits, at most `within`, for an app still reading after a start to finish, asking with `ask`,
/// which waits no longer than it's given: the app's status once it has, or None when it stops
/// answering or the time is up first.
fn loaded_within(within: std::time::Duration, mut ask: impl FnMut(std::time::Duration) -> Option<server::Status>) -> Option<server::Status> {
    let until = std::time::Instant::now() + within;
    loop {
        std::thread::sleep(LOADING_EVERY.min(until.saturating_duration_since(std::time::Instant::now())));
        // Zero would have the ask wait for as long as it takes (`server::ask_within`).
        let left = until.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return None;
        }
        match ask(left.min(LOADING_ASK))? {
            status if status.loading => {}
            status => return Some(status),
        }
    }
}

fn decode_reply<T: DeserializeOwned>(reply: Option<Result<Value, String>>) -> Result<T> {
    match reply {
        Some(Ok(v)) => serde_json::from_value(v).context("reading the app's reply"),
        Some(Err(e)) => bail!("{e}"),
        None => bail!("The app stopped answering."),
    }
}

/// Sends `req` to Codealong's server and decodes its JSON reply into `T`.
pub(super) fn ask_typed<T: DeserializeOwned>(req: &Request) -> Result<T> {
    decode_reply(server::ask(req))
}

/// Invokes a server call (`calls.rs`) and decodes its JSON reply into `T`.
pub(super) fn call_typed<T: DeserializeOwned>(name: &str, args: Value) -> Result<T> {
    ask_typed(&Request::call(name, args))
}

/// A session a command's board leaves out (`Client::apart`), with the worktree it was listed in:
/// none for an archived one, which the board didn't have.
pub(super) struct Apart {
    pub(super) session: Session,
    pub(super) lane: Option<String>,
}

impl Apart {
    /// Whether an agent runs in `lane` as this session, as `whoami` counts the others there.
    pub(super) fn runs_in(&self, lane: &str) -> bool {
        self.lane.as_deref() == Some(lane) && self.session.live && self.session.visitor.is_none() && !self.session.headless
    }
}

/// Where answers come from: Codealong's server over its socket, or the files.
pub(super) struct Client {
    pub(super) app: Option<server::Status>,
    pub(super) verbose: bool,
    pub(super) cfg: Option<std::sync::Arc<Config>>,
    pub(super) board: Option<Board>,
    /// Live zero-turn occupancy counts per lane read alongside a fallback `light_snapshot`.
    pub(super) unlisted_running: std::collections::BTreeMap<String, usize>,
    /// The board is the app's, not a light one read from the files.
    pub(super) from_app: bool,
    /// The server was still reading when this command found it, or this command started it: the
    /// first board read waits for its first scan, until when its board has none of the sessions
    /// and worktrees a light one from the files would.
    pub(super) started: bool,
    pub(super) said: bool,
    /// The session running this command and how it was found, once `find_me` has looked.
    pub(super) me: Option<(Option<String>, Option<&'static str>)>,
    /// Live or PID-owning archived sessions fetched from the server (`active_pid: true`) for
    /// caller identification (`find_me`) before boundary veiling runs.
    pub(super) active_archived: Option<Vec<crate::archived::ArchivedEntry>>,
    /// Your other Macs' worktrees with their sessions, once `elsewhere` has asked the server.
    pub(super) elsewhere: Option<Vec<Lane>>,
    /// The sessions on the board whose text the session running this command may not have
    /// (boundary.rs), once `board` has cut them to their metadata: None until it has.
    pub(super) veiled: Option<HashSet<String>>,
    /// The sessions `board` left out, as the session running this command is kept apart from
    /// them (incognito.rs), each with the worktree it's in and whether it's running.
    pub(super) apart: Vec<Apart>,
    /// Test-only server request hook so CLI tests can drive a real extracted `Handle` through
    /// `server::handle_request_for_tests` without opening a socket.
    #[cfg(test)]
    pub(super) mock_ask: Option<Box<dyn Fn(&Request) -> Option<Result<Value, String>>>>,
}

impl Client {
    /// With `start`, a server is started when none answers (serve.rs `ensure`), which is said
    /// on stderr with `say`; one that can't be started leaves the files to answer.
    pub(super) fn new(verbose: bool, start: bool, say: bool) -> Client {
        let mut app: Option<server::Status> = match server::ask(&Request::Status) {
            Some(Ok(v)) => serde_json::from_value(v).ok(),
            _ => None,
        };
        let mut started = app.as_ref().is_some_and(|s| s.loading);
        if app.is_none() && start {
            match crate::serve::ensure(false, None) {
                Ok(s) => {
                    if say || verbose {
                        eprintln!("Started Codealong's server (pid {}).", s.pid);
                    }
                    app = Some(s);
                    started = true;
                }
                // Said whatever the flags: what answers is then a lighter board than the server's.
                Err(e) if e == crate::serve::BUSY => eprintln!("Codealong's server is running but too busy to answer, so Codealong's files answer this instead."),
                Err(e) if verbose => eprintln!("{e}"),
                Err(_) => {}
            }
        }
        Client {
            app,
            verbose,
            cfg: None,
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started,
            said: false,
            me: None,
            active_archived: None,
            elsewhere: None,
            veiled: None,
            apart: Vec::new(),
            #[cfg(test)]
            mock_ask: None,
        }
    }

    #[cfg(test)]
    pub(super) fn over_server(engine: engine::Handle, cfg: Option<Config>, me: Option<&str>) -> Client {
        let mut c = Self::over_server_with(engine, cfg, false);
        c.me = Some((me.map(String::from), me.map(|_| "process")));
        c
    }

    #[cfg(test)]
    pub(super) fn over_server_with(engine: engine::Handle, cfg: Option<Config>, answer_account_check: bool) -> Client {
        let ctx = crate::calls::Ctx {
            engine,
            peers: crate::peers::Peers::for_tests(),
            reviews: std::sync::Arc::new(std::sync::Mutex::new(crate::autoreview::Reviewer::default())),
            caller: crate::calls::Caller::User,
        };
        let cfg_arc = std::sync::Arc::new(cfg.unwrap_or_default());
        let check_cfg = cfg_arc.clone();
        let mock = move |req: &Request| -> Option<Result<Value, String>> {
            if let Request::AccountCheck { pid, args, session_var, group, boundary } = req {
                if !answer_account_check {
                    return None;
                }
                return Some(
                    crate::caller::account_check_on_with(&ctx.engine, &check_cfg, *pid, args, session_var.as_deref(), group.as_deref(), boundary.as_deref())
                        .and_then(|c| serde_json::to_value(c).map_err(|e| e.to_string())),
                );
            }
            // Whether a boundary group keeps a session from the caller, under the test's settings
            // too, not this machine's.
            if let Request::Run { name, key, params, from } = req {
                if name == actions::READ_ASK {
                    let ask = params.get("ask").and_then(Value::as_bool).unwrap_or(false);
                    return Some(actions::read_ask_with(&ctx.engine, &check_cfg, &actions::From::Command(from.clone()), key, ask));
                }
            }
            let wire = serde_json::to_string(req).ok()?;
            let decoded: Request = serde_json::from_str(&wire).ok()?;
            let reply = server::handle_request_for_tests(&ctx, decoded);
            if reply.ok {
                Some(Ok(reply.result.unwrap_or(Value::Null)))
            } else {
                Some(Err(reply.error.unwrap_or_else(|| "request failed".into())))
            }
        };
        Client {
            app: Some(server::Status { version: crate::APP_VERSION.into(), pid: std::process::id(), generated_at: 0, loading: false, ..Default::default() }),
            verbose: false,
            cfg: Some(cfg_arc),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            active_archived: None,
            elsewhere: None,
            veiled: None,
            apart: Vec::new(),
            mock_ask: Some(Box::new(mock)),
        }
    }

    pub(super) fn ask_server(&self, req: &Request) -> Option<Result<Value, String>> {
        #[cfg(test)]
        if let Some(mock) = &self.mock_ask {
            return mock(req);
        }
        server::ask(req)
    }

    pub(super) fn ask_server_within(&self, req: &Request, wait: std::time::Duration) -> Option<Result<Value, String>> {
        #[cfg(test)]
        if let Some(mock) = &self.mock_ask {
            return mock(req);
        }
        server::ask_within(req, wait)
    }

    pub(super) fn call_server_typed<T: DeserializeOwned>(&self, name: &str, args: Value) -> Result<T> {
        decode_reply(self.ask_server(&Request::call(name, args)))
    }

    /// `call_server_typed`, waiting at most `wait` for the answer: a drawing takes minutes.
    pub(super) fn call_server_typed_within<T: DeserializeOwned>(&self, name: &str, args: Value, wait: std::time::Duration) -> Result<T> {
        decode_reply(self.ask_server_within(&Request::call(name, args), wait))
    }

    pub(super) fn note(&mut self) {
        if self.verbose && !self.said {
            self.said = true;
            match &self.app {
                Some(s) => eprintln!("via Codealong's server (pid {}, version {})", s.pid, s.version),
                None => eprintln!("via the files (Codealong's server isn't running)"),
            }
        }
    }

    /// config.toml's settings, or why they can't be had: a file that doesn't parse stops
    /// whatever needs them, rather than have it run on the defaults, which have no accounts.
    pub(super) fn cfg(&mut self) -> Result<&Config> {
        if self.cfg.is_none() {
            self.cfg = Some(config::current()?);
        }
        Ok(self.cfg.as_deref().unwrap())
    }

    /// The board: the app's, or a light one from the files (no git, PRs or visitors), with what
    /// the session running this command may not read of a boundary group's sessions left out
    /// (`veil`).
    pub(super) fn board(&mut self) -> Result<&Board> {
        self.raw_board()?;
        if self.veiled.is_none() {
            self.veil()?;
        }
        Ok(self.board.as_ref().unwrap())
    }

    /// The board as the server or the files have it, everything in it: for finding which
    /// session runs this command, before what it may read is known.
    pub(super) fn raw_board(&mut self) -> Result<&Board> {
        self.note();
        if std::mem::take(&mut self.started) {
            self.wait_loaded(LOADING_WAIT);
        }
        if self.board.is_none() {
            // An app that answered before and doesn't now is restarting: the board is a light one
            // until it's back.
            let (board, from_app, unlisted_running) = match self.app.is_some() {
                true => match self.ask_server(&Request::Board) {
                    Some(Ok(v)) => {
                        let mut board: Board = serde_json::from_value(v).context("reading the app's board")?;
                        // Not sent, but made of what is: how a PR's settings go for its repo.
                        board.repo_settings = crate::teamfile::RepoSettings::sent(&board.repos, &board.team_files);
                        (board, true, Default::default())
                    }
                    Some(Err(e)) => bail!("{e}"),
                    None => {
                        let (board, unlisted) = engine::light_snapshot_with_occupancy();
                        (board, false, unlisted)
                    }
                },
                false => {
                    let (board, unlisted) = engine::light_snapshot_with_occupancy();
                    (board, false, unlisted)
                }
            };
            self.board = Some(board);
            self.unlisted_running = unlisted_running;
            self.from_app = from_app;
            self.veiled = None;
            self.active_archived = None;
        }
        Ok(self.board.as_ref().unwrap())
    }

    /// Live or PID-owning archived sessions fetched from the server (`active_pid: true`) for
    /// caller identification (`find_me`, `account_check_here`) before boundary veiling runs.
    /// Follows `next_cursor` across every local page so an older server ignoring `activePid`
    /// cannot drop a live archived orchestrator or caller past page 1, and verifies `archived_rev`
    /// stayed unchanged across paging (retrying boundedly if it drifted). Not `rev`: that moves
    /// with every publish, several a second on a busy Mac, so no read of a few pages ever saw it
    /// hold and the command failed. `archived_rev` moves whenever a session goes into or out of
    /// the archive or an archived one changes, and the server swaps the board and the archive
    /// together (publish.rs), so the board read first and the pages read at its `archived_rev`
    /// are one moment's.
    pub(super) fn active_archived_sessions(&mut self) -> Result<&[crate::archived::ArchivedEntry]> {
        self.raw_board()?;
        if self.active_archived.is_none() {
            let mut entries = Vec::new();
            if self.from_app {
                let mut consistent = false;
                for _attempt in 0..3 {
                    let (loading, before_archived_rev, has_archived) = self
                        .board
                        .as_ref()
                        .map(|b| (b.loading, b.archived_rev, !b.archived_counts.is_empty()))
                        .unwrap_or((false, 0, false));
                    if loading {
                        bail!("Codealong is still loading its board; try again in a moment.");
                    }
                    if !has_archived {
                        entries.clear();
                        consistent = true;
                        break;
                    }
                    let mut attempt_entries = Vec::new();
                    let mut cursor: Option<String> = None;
                    let mut seen_cursors: HashSet<String> = HashSet::new();
                    let mut server_answered = true;
                    loop {
                        let query = crate::archived::ArchivedQuery {
                            active_pid: Some(true),
                            devices: Some(vec!["local".into()]),
                            cursor: cursor.clone(),
                            limit: Some(crate::archived::MAX_LIMIT),
                            ..Default::default()
                        };
                        let Some(page) = self.ask_archived_page(&query)? else {
                            server_answered = false;
                            break;
                        };
                        attempt_entries.extend(page.items.into_iter().filter(|e| e.session.live || e.session.pid.is_some()));
                        match page.next_cursor {
                            Some(next) if seen_cursors.insert(next.clone()) => cursor = Some(next),
                            Some(_) => bail!("Codealong returned a repeating archive pagination cursor."),
                            None => break,
                        }
                    }
                    if !server_answered {
                        entries.clear();
                        consistent = true;
                        break;
                    }
                    match self.ask_server(&Request::Board) {
                        Some(Ok(v)) => {
                            let mut after: Board = serde_json::from_value(v).context("reading the app's board")?;
                            if after.loading {
                                bail!("Codealong restarted and is still loading its board; try again in a moment.");
                            }
                            after.repo_settings = crate::teamfile::RepoSettings::sent(&after.repos, &after.team_files);
                            if after.archived_rev == before_archived_rev {
                                entries = attempt_entries;
                                consistent = true;
                                break;
                            }
                            self.board = Some(after);
                            self.veiled = None;
                        }
                        Some(Err(e)) => bail!("{e}"),
                        None => bail!("Codealong's server stopped answering while reading archived sessions."),
                    }
                }
                if !consistent {
                    bail!("Codealong's board kept changing while reading archived sessions; try again.");
                }
            }
            self.active_archived = Some(entries);
        }
        Ok(self.active_archived.as_deref().unwrap_or(&[]))
    }

    /// Whether `key` exists in the server's archive index, used by `find_me` to avoid treating a
    /// stale `CODEALONG_SESSION` pointing at an archived session as an unshown new session.
    /// Propagates server/decode errors so transient failures cannot turn a stale env var into an
    /// accepted `environment` identity.
    pub(super) fn raw_has_archived_key(&self, key: &str) -> Result<bool> {
        if !self.from_app || self.board.as_ref().is_none_or(|b| b.archived_counts.is_empty() || b.session(key).is_some()) {
            return Ok(false);
        }
        let query = crate::archived::ArchivedQuery { keys: Some(vec![key.to_string()]), ..Default::default() };
        Ok(self.ask_archived_page(&query)?.is_some_and(|p| p.total > 0))
    }

    /// Cuts the sessions of a boundary group the session running this command isn't in to their
    /// metadata (boundary.rs `veil`), on this Mac's board and your other Macs', and notes which.
    /// Nothing changes for a person's own terminal, or with no boundary group in config.toml.
    fn veil(&mut self) -> Result<()> {
        // Settings that don't read stop the board too: which sessions to keep in can't be known.
        // Noted only once it's done, so a read after one that failed tries again, never gets
        // the board whole.
        let cfg = self.cfg()?.clone();
        self.keep_apart()?;
        if !crate::boundary::any(&cfg) {
            self.veiled = Some(HashSet::new());
            return Ok(());
        }
        let reader = self.reader()?;
        let mut keys = HashSet::new();
        for lanes in [self.board.as_mut().map(|b| &mut b.lanes), self.elsewhere.as_mut()].into_iter().flatten() {
            keys.extend(crate::boundary::veil_lanes(&cfg, reader.as_ref(), lanes));
        }
        // And what was sent to a bot of such a group, waiting for its session.
        if let Some(b) = self.board.as_mut() {
            crate::bots::veil(&cfg, reader.as_ref(), &mut b.bots);
            // And what one drafted for you to post, which `pr show --json` gives with its PR.
            crate::boundary::veil_drafts(&cfg, reader.as_ref(), &mut b.prs);
        }
        self.veiled = Some(keys);
        Ok(())
    }

    /// The group of the session running this command where that or any session here is incognito
    /// (incognito.rs): None where nothing is to be kept apart, a person's own terminal included.
    fn asker(&mut self) -> Result<Option<Option<String>>> {
        let marked = |lanes: &[Lane]| lanes.iter().flat_map(|l| &l.sessions).any(|s| s.incognito.is_some());
        let here = self.raw_board().map(|b| marked(&b.lanes))?;
        if !here && !self.elsewhere.as_deref().is_some_and(marked) && crate::origins::current().incognito.is_empty() {
            return Ok(None);
        }
        let Some(me) = find_me(self)?.0 else { return Ok(None) };
        let archived = self.active_archived.iter().flatten().find(|e| e.session.key == me).map(|e| e.session.incognito.clone());
        Ok(Some(archived.unwrap_or_else(|| crate::incognito::group_of(self.board.as_ref().expect("read above"), &Default::default(), &me))))
    }

    /// Leaves out of the board, and your other Macs', the sessions the one running this command is
    /// kept apart from, and what names them there: a worktree's headline is its sessions' words.
    fn keep_apart(&mut self) -> Result<()> {
        let Some(asker) = self.asker()? else { return Ok(()) };
        let mut out = Vec::new();
        for l in [self.board.as_mut().map(|b| &mut b.lanes), self.elsewhere.as_mut()].into_iter().flatten().flatten() {
            let (gone, kept): (Vec<Session>, Vec<Session>) = std::mem::take(&mut l.sessions).into_iter().partition(|s| crate::incognito::apart(asker.as_deref(), s));
            l.sessions = kept;
            if !gone.is_empty() {
                l.headline.clear();
                l.detail = None;
            }
            out.extend(gone.into_iter().map(|session| Apart { session, lane: Some(l.id.clone()) }));
        }
        let gone: HashSet<&str> = out.iter().map(|a| a.session.key.as_str()).collect();
        for t in self.board.iter_mut().flat_map(|b| &mut b.todos) {
            t.sessions.retain(|k| !gone.contains(k.as_str()));
        }
        // The board read again has them again.
        self.apart.retain(|a| !gone.contains(a.session.key.as_str()));
        self.apart.extend(out);
        Ok(())
    }

    /// `board` with the sessions it leaves out back in it: for what has to count every session
    /// whoever asks, as whether one runs in a worktree being removed. What it says of one isn't
    /// for the agent: an action on it is turned down (actions.rs `incognito_may`).
    pub(super) fn whole_board(&mut self) -> Result<Board> {
        let mut board = self.board()?.clone();
        for a in &self.apart {
            if let Some(l) = board.lanes.iter_mut().find(|l| a.lane.as_deref() == Some(l.id.as_str())) {
                l.sessions.push(a.session.clone());
            }
        }
        Ok(board)
    }

    /// Whether the session `key`, which the server named, is one this command's session is kept
    /// apart from: on the board, or by what origins.json has of one that isn't.
    pub(super) fn is_apart(&mut self, key: &str) -> Result<bool> {
        self.board()?;
        if self.apart.iter().any(|a| a.session.key == key) {
            return Ok(true);
        }
        let Some(asker) = self.asker()? else { return Ok(false) };
        Ok(self.board()?.session(key).is_none() && crate::incognito::noted_group(&crate::origins::current(), key) != asker)
    }

    /// Why `named` (a key or an id, or the start of one) isn't on this command's board, where
    /// that's for being kept apart from the session running it.
    pub(super) fn kept_apart(&mut self, named: &str) -> Option<&'static str> {
        let id = |key: &str| key.rsplit(':').next().unwrap_or_default().to_string();
        let of = |key: &str| key.starts_with(named) || id(key).starts_with(named);
        if named.is_empty() || !self.apart.iter().any(|a| of(&a.session.key)) {
            return None;
        }
        Some(crate::incognito::why(self.asker().ok().flatten().flatten().as_deref()))
    }

    /// Who's reading, for a boundary group: the account of the session running this command and
    /// whether its sign-in qualifies, as the server keeps it (`account_check_on`), else as this
    /// command finds it. None for a person's own terminal.
    pub(super) fn reader(&mut self) -> Result<Option<crate::boundary::Reader>> {
        Ok(self.reader_and_session()?.map(|(r, _)| r))
    }

    /// Like `reader`, also returning the verified session key from the exact identity check that
    /// qualified the reader (`None` when the check came only from `CODEALONG_SESSION` or did not
    /// qualify).
    pub(super) fn reader_and_session(&mut self) -> Result<Option<(crate::boundary::Reader, Option<String>)>> {
        let check = match self.app.is_some() {
            true => match self.ask_server_within(&check_request(None, None), CHECK_WAIT) {
                Some(Ok(v)) => serde_json::from_value::<AccountCheck>(v).ok(),
                _ => None,
            },
            false => None,
        };
        let check = match check {
            Some(c) => c,
            None => {
                let me = find_me(self)?;
                let cfg = self.cfg()?.clone();
                let active: Vec<Session> = self.active_archived_sessions()?.iter().map(|e| e.session.clone()).collect();
                account_check_of_with(self.raw_board()?, active.iter(), &cfg, me, None, crate::signin::Ask::IfStale, now_ms()).map_err(|e| anyhow!(e))?
            }
        };
        // Found by the variable alone, which an agent can set itself, it reads as a session
        // outside any boundary (empty account): never one inside, even for `require_commercial = false`.
        let trusted = check.how.as_deref() != Some("environment");
        let qualifies = trusted && check.sign_in.is_some_and(|s| s.qualifies());
        let verified_session = trusted.then_some(check.session).flatten();
        Ok(check.account.filter(|_| check.found).map(|account| {
            let account = if trusted { account } else { String::new() };
            (crate::boundary::Reader { account, qualifies }, verified_session)
        }))
    }

    /// Whether the session running this command may not have what the session `key` says: one
    /// its boundary group keeps from it, unless you let it read that one (letout.rs).
    pub(super) fn veils(&mut self, key: &str) -> Result<bool> {
        self.board()?;
        if crate::peerfeed::split_remote(key).is_some() {
            self.elsewhere();
        }
        if !self.veiled.as_ref().is_some_and(|v| v.contains(key)) && self.from_app && self.board.as_ref().is_some_and(|b| b.session(key).is_none()) {
            let _ = self.archived_by_key(key)?;
        }
        if !self.veiled.as_ref().is_some_and(|v| v.contains(key)) {
            return Ok(false);
        }
        Ok(!self.reading(key, false)?.lets)
    }

    /// `veils`, and when it does, asks your user through the server to let this session read
    /// `key` (letout.rs), saying so in the error: for a command that reads one session because
    /// its agent asked to, not for one that lists many.
    pub(super) fn may_read_or_ask(&mut self, key: &str) -> Result<()> {
        if !self.veils(key)? {
            return Ok(());
        }
        bail!("{}", self.reading(key, true)?.said.unwrap_or_else(|| crate::boundary::REFUSED.to_string()))
    }

    /// What the server says of this session reading `key` past its boundary group: only it knows
    /// what you let a session read, and only it asks you. Without one, or one from before it
    /// knew, nothing is let; nor for a session found by the variable alone, which an agent can set
    /// to another's key, so the server, which takes the session it's told, would let what you let
    /// that one read, or what a member may.
    fn reading(&mut self, key: &str, ask: bool) -> Result<crate::letout::Reading> {
        let refused = crate::letout::Reading { lets: false, said: Some(crate::boundary::REFUSED.to_string()) };
        if self.app.is_none() || crate::peerfeed::split_remote(key).is_some() {
            return Ok(refused);
        }
        let Ok((Some(me), how)) = find_me(self) else { return Ok(refused) };
        if how == Some("environment") {
            return Ok(refused);
        }
        let run = Request::Run { name: actions::READ_ASK.into(), key: key.into(), params: serde_json::to_value(actions::params::ReadAsk { ask })?, from: Some(me) };
        Ok(match self.ask_server(&run) {
            Some(Ok(v)) => serde_json::from_value(v).unwrap_or(refused),
            Some(Err(e)) if !e.starts_with(server::UNKNOWN_REQUEST) && !e.contains(actions::READ_ASK) => crate::letout::Reading { lets: false, said: Some(e) },
            _ => refused,
        })
    }

    /// Queries the server's `archived_sessions` endpoint, returning `Ok(None)` when talking to an
    /// older server that still includes archived rows inline on `Board.lanes`.
    /// Retire after v0.40 once older pre-archive-index servers are gone.
    fn ask_archived_page(&self, query: &crate::archived::ArchivedQuery) -> Result<Option<crate::archived::ArchivedPage>> {
        let args = serde_json::to_value(serde_json::json!({ "query": query }))?;
        match self.ask_server(&Request::call("archived_sessions", args)) {
            Some(Ok(v)) => Ok(Some(serde_json::from_value(v).context("reading the app's archived sessions")?)),
            Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) => Ok(None),
            Some(Err(e)) => bail!("{e}"),
            None => bail!("The app stopped answering."),
        }
    }

    /// Leaves out the archived entries fetched from the server that are kept apart from this
    /// command's session (`keep_apart`), applies boundary-group veiling to the rest and records any
    /// veiled keys in `self.veiled`.
    fn veil_archived(&mut self, entries: &mut Vec<crate::archived::ArchivedEntry>) -> Result<()> {
        if entries.is_empty() {
            return Ok(());
        }
        self.board()?;
        if let Some(asker) = self.asker()? {
            let (gone, kept): (Vec<_>, Vec<_>) = std::mem::take(entries).into_iter().partition(|e| crate::incognito::apart(asker.as_deref(), &e.session));
            *entries = kept;
            self.apart.extend(gone.into_iter().map(|e| Apart { session: e.session, lane: None }));
        }
        let cfg = self.cfg()?.clone();
        if !crate::boundary::any(&cfg) {
            return Ok(());
        }
        let reader = self.reader()?;
        // If `reader()` triggered an `active_archived_sessions` retry that replaced `self.board`
        // with a newer raw board (`self.veiled = None`), veil the replacement live board too
        // before marking `self.veiled` populated so subsequent `board()` calls stay redacted.
        if self.veiled.is_none() {
            let mut keys = HashSet::new();
            for lanes in [self.board.as_mut().map(|b| &mut b.lanes), self.elsewhere.as_mut()].into_iter().flatten() {
                keys.extend(crate::boundary::veil_lanes(&cfg, reader.as_ref(), lanes));
            }
            self.veiled = Some(keys);
        }
        let hidden = crate::boundary::veil_sessions(&cfg, reader.as_ref(), entries.iter_mut().map(|e| &mut e.session));
        self.veiled.get_or_insert_with(HashSet::new).extend(hidden);
        Ok(())
    }

    /// Looks up one archived session by exact key via `archived_sessions`, veiling it as live
    /// board rows are veiled.
    pub(super) fn archived_by_key(&mut self, key: &str) -> Result<Option<(Session, Lane)>> {
        let query = crate::archived::ArchivedQuery { keys: Some(vec![key.to_string()]), ..Default::default() };
        let Some(mut page) = self.ask_archived_page(&query)? else {
            return Ok(None);
        };
        self.veil_archived(&mut page.items)?;
        Ok(page.items.into_iter().next().map(|e| (e.session, e.lane)))
    }

    /// Matches local archived sessions by exact key/id or prefix/short_id via `match_key` (scoped
    /// strictly to this machine), falling back to paging local archived entries only when talking
    /// to an older server that ignores `match_key`.
    /// Retire the `next_cursor` fallback after v0.40.
    pub(super) fn archived_matching_local(&mut self, needle: &str) -> Result<Vec<(Session, Lane)>> {
        if !self.from_app || crate::peerfeed::split_remote(needle).is_some() {
            return Ok(Vec::new());
        }
        let has_archived = self.board()?.archived_counts.values().copied().sum::<usize>() > 0;
        if !has_archived {
            return Ok(Vec::new());
        }
        let query = crate::archived::ArchivedQuery {
            match_key: Some(needle.to_string()),
            devices: Some(vec!["local".into()]),
            limit: Some(crate::archived::MAX_LIMIT),
            ..Default::default()
        };
        let Some(mut page) = self.ask_archived_page(&query)? else {
            return Ok(Vec::new());
        };
        if page.next_cursor.is_some() {
            return self.all_archived_entries(crate::archived::ArchivedQuery {
                devices: Some(vec!["local".into()]),
                ..Default::default()
            });
        }
        self.veil_archived(&mut page.items)?;
        Ok(page.items.into_iter().map(|e| (e.session, e.lane)).collect())
    }

    /// Pages through every archived session matching `base` from the server, applying boundary
    /// veiling before returning `(Session, Lane)` pairs.
    pub(super) fn all_archived_entries(&mut self, mut base: crate::archived::ArchivedQuery) -> Result<Vec<(Session, Lane)>> {
        base.limit = Some(crate::archived::MAX_LIMIT);
        base.cursor = None;
        let mut all = Vec::new();
        let mut seen_cursors = HashSet::new();
        loop {
            let Some(page) = self.ask_archived_page(&base)? else {
                break;
            };
            all.extend(page.items);
            match page.next_cursor {
                Some(cursor) if seen_cursors.insert(cursor.clone()) => base.cursor = Some(cursor),
                _ => break,
            }
        }
        self.veil_archived(&mut all)?;
        Ok(all.into_iter().map(|e| (e.session, e.lane)).collect())
    }

    /// The board, for looking up a session or worktree by what the command was given: until the
    /// app's first scan after a start ends (`loading`), its board has none, and anything named
    /// would be taken for something Codealong doesn't know. That's waited for, at most
    /// LOADING_WAIT; a board still loading after that is returned as it is, for the lookup to say
    /// so (`no_session`).
    pub(super) fn loaded_board(&mut self) -> Result<&Board> {
        if self.board()?.loading && self.from_app {
            self.wait_loaded(LOADING_WAIT);
        }
        self.board()
    }

    /// Waits, at most `within`, for the app's first scan after a start to end (`loaded_within`),
    /// asking its status rather than its board, which is a megabyte or more; the board is read
    /// again after. An app that stops answering meanwhile is restarting again, and the files
    /// answer until it's back (`board`).
    fn wait_loaded(&mut self, within: std::time::Duration) {
        let status = |wait| match server::ask_within(&Request::Status, wait) {
            Some(Ok(v)) => serde_json::from_value::<server::Status>(v).ok(),
            _ => None,
        };
        if let Some(status) = loaded_within(within, status) {
            self.app = Some(status);
        }
        self.board = None;
    }

    /// The board's worktrees, for whether a todo's PR is in review, when the app answers: a
    /// light board reads no PRs, and isn't worth reading for none.
    pub(super) fn pr_lanes(&mut self) -> Vec<Lane> {
        match self.app.is_some() {
            true => self.board().map(|b| b.lanes.clone()).unwrap_or_default(),
            false => Vec::new(),
        }
    }

    /// Your other Macs' worktrees with their sessions, as the windows show them beside the board
    /// (server.rs `Elsewhere`): every key with `@<short>:` in front. None without the server, or
    /// from a server from before it said them.
    pub(super) fn elsewhere(&mut self) -> &[Lane] {
        #[derive(serde::Deserialize)]
        struct DevicesLanes {
            #[serde(default)]
            lanes: Vec<Lane>,
        }
        if self.elsewhere.is_none() {
            let lanes = match self.app.is_some() {
                true => self.call_server_typed::<DevicesLanes>("devices", serde_json::json!({}))
                    .map(|v| v.lanes)
                    .unwrap_or_default(),
                false => Vec::new(),
            };
            self.elsewhere = Some(lanes);
            // Veiled with this Mac's board, once its reader is known; none at all when it can't be.
            if self.veiled.is_some() {
                self.veiled = None;
                if self.board().is_err() {
                    self.elsewhere = Some(Vec::new());
                }
            }
        }
        self.elsewhere.as_deref().unwrap_or_default()
    }

    /// The session `key` names, and the worktree it's listed under, on this Mac's board (or in its
    /// on-demand archive index) or, for a key of another Mac's, on that Mac's.
    pub(super) fn session_anywhere(&mut self, key: &str) -> Result<Option<(Session, Lane)>> {
        if crate::peerfeed::split_remote(key).is_none() {
            if let Some((s, l)) = all_sessions(self.board()?).into_iter().find(|(s, _)| s.key == key) {
                return Ok(Some((s.clone(), l.clone())));
            }
            if self.from_app {
                return self.archived_by_key(key);
            }
            return Ok(None);
        }
        if let Some((s, l)) = all_in(self.elsewhere()).into_iter().find(|(s, _)| s.key == key) {
            return Ok(Some((s.clone(), l.clone())));
        }
        if self.from_app {
            return self.archived_by_key(key);
        }
        Ok(None)
    }

    /// Both read again, for a look that goes on (`session wait`).
    pub(super) fn forget(&mut self) {
        self.board = None;
        self.elsewhere = None;
    }

    /// Session key → a line of what was said, for sessions whose prompts and replies have
    /// every word: the app's index (via `api::SEARCH` with caller identity so boundary-protected
    /// hits are excluded before `CLI_LIMIT`), or one built from the files now with the same
    /// pre-limit boundary filter.
    pub(super) fn search_text(&mut self, words: &[String]) -> HashMap<String, String> {
        let cfg = match self.cfg() {
            Ok(c) => c.clone(),
            Err(_) => {
                // Fail closed when config.toml cannot be read: boundaries may be configured.
                return HashMap::new();
            }
        };
        let has_boundaries = crate::boundary::any(&cfg);
        let (reader, verified_session) = if has_boundaries {
            match self.reader_and_session() {
                Ok(Some((r, s))) => (Some(r), s),
                Ok(None) => (None, None),
                Err(_) => return HashMap::new(),
            }
        } else {
            (None, None)
        };
        let restricted = has_boundaries && reader.is_some();
        // Retire after v0.40: older servers before `prelimit_search` truncate before boundary filtering.
        let server_supports_prelimit = self.app.as_ref().is_some_and(|s| s.prelimit_search);
        let from_app = if self.app.is_some() && (!restricted || server_supports_prelimit) {
            let caller = match (&reader, &verified_session) {
                (None, _) => None,
                (Some(r), Some(key)) if !r.account.is_empty() && crate::boundary::account_qualifies(&cfg, &r.account, r.qualifies) => Some(key.clone()),
                (Some(_), _) => Some(String::new()),
            };
            let run = Request::Run {
                name: api::SEARCH.to_string(),
                key: String::new(),
                params: serde_json::json!({ "words": words, "limit": search::CLI_LIMIT }),
                from: caller,
            };
            match self.ask_server(&run) {
                Some(Ok(v)) => serde_json::from_value::<search::Found>(v).ok(),
                // Only fall back to the legacy unfiltered `search_text` call when no boundary
                // groups apply or the caller is an unrestricted human terminal.
                Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) && !restricted => {
                    self.call_server_typed::<search::Found>("search_text", serde_json::json!({ "words": words, "limit": search::CLI_LIMIT })).ok()
                }
                // Fail closed when boundaries restrict this reader and the server refused/errored.
                Some(Err(_)) if restricted => return HashMap::new(),
                _ => None,
            }
        } else {
            None
        };
        let found = from_app.unwrap_or_else(|| {
            let scope = search::Scope { accounts: cfg.accounts.clone(), days: cfg.search.days };
            if restricted {
                let mut live_accounts: HashMap<String, String> = HashMap::new();
                if let Ok(board) = self.raw_board() {
                    for s in board.lanes.iter().flat_map(|l| l.sessions.iter()) {
                        if s.visitor.is_none() {
                            live_accounts.insert(s.key.clone(), s.account.clone());
                        }
                    }
                    for s in board.lanes.iter().flat_map(|l| l.sessions.iter()) {
                        live_accounts.entry(s.key.clone()).or_insert_with(|| s.account.clone());
                    }
                }
                search::find_now_where(scope, words, search::CLI_LIMIT, |key| {
                    let account = live_accounts.get(key).map(String::as_str).or_else(|| crate::boundary::account_of_key(key));
                    account.is_some_and(|acct| crate::boundary::may_read(&cfg, reader.as_ref(), acct))
                })
            } else {
                search::find_now(scope, words, search::CLI_LIMIT)
            }
        });
        found.hits.into_iter().map(|h| (h.key, h.snippet)).collect()
    }

    pub(super) fn todos(&mut self) -> Result<TodoStore> {
        self.note();
        if self.app.is_some() {
            let b = self.board()?;
            // Until its first scan ends, the app's board has no todos yet; the file has them.
            if !b.loading {
                return Ok(TodoStore { todos: b.todos.clone(), labels: b.labels.clone(), ..Default::default() });
            }
        }
        Ok(todos::load()?.0)
    }

    /// Applies a change: through the engine, or to the file under the lock. Returns whether
    /// anything changed. The cached board is dropped, so the next read shows the change.
    pub(super) fn apply(&mut self, op: TodoOp) -> Result<bool> {
        self.note();
        let needs_lanes = matches!(op, TodoOp::Link { .. } | TodoOp::Primary { .. });
        let out = match self.app.is_some() {
            true => match server::ask(&Request::TodoApply { op }) {
                Some(Ok(_)) => Ok(true),
                Some(Err(e)) => Err(anyhow!("{e}")),
                None => bail!("The app stopped answering."),
            },
            false => {
                // Only a link looks a worktree or a session up, and the board takes a moment to
                // read.
                let lanes = match needs_lanes {
                    true => todos::LaneIndex::of(&self.board()?.lanes),
                    false => todos::LaneIndex::default(),
                };
                let now = now_ms();
                todos::change(|store| Ok((store.apply(op, &lanes, now)?, ()))).map(|(_, changed, _)| changed)
            }
        };
        self.board = None;
        out
    }

    pub(super) fn start(&mut self, spec: &StartSpec) -> Result<start::Started> {
        self.note();
        if self.app.is_some() {
            return ask_typed(&Request::Start { spec: spec.clone() });
        }
        if spec.place == Place::Codealong {
            // The session would run in this command's process and end with it.
            bail!("Starting a session in Codealong needs its server, which couldn't be started here (`codealong server start` says why).");
        }
        let cfg = self.cfg()?.clone();
        let board = self.board()?;
        // No engine to hand the todos' start to: it's written to todos.json from here, under
        // its lock.
        let started = start::start_and_link(board, &cfg, spec, |link| {
            let lanes = todos::LaneIndex::of(&board.lanes);
            let now = now_ms();
            todos::change(|store| {
                let mut changed = false;
                for id in &link.ids {
                    changed |= store.started(id, link.lane.as_deref(), link.session.as_deref(), link.pending.clone(), &lanes, now);
                }
                Ok((changed, ()))
            })?;
            Ok(())
        })?;
        if !spec.todos.is_empty() {
            self.board = None;
        }
        Ok(started)
    }

    /// One of the app's requests about the session `key` (actions.rs), asked as the command
    /// (`actions::From::Command`, with `from` the session running it when that's been looked
    /// for): through the app, which does what its windows do, or from here over the board when
    /// it's closed or older than the command.
    pub(super) fn act(&mut self, name: &str, key: &str, params: impl Serialize, from: Option<String>) -> Result<Value> {
        // A repo's own teardown can take minutes: removing a worktree, and Mark as done on a
        // background job, which removes the worktree it made.
        let wait = if matches!(name, api::WORKTREE_REMOVE | api::SESSION_DONE | api::HELPER_DONE) { REMOVAL_WAIT } else { server::WAIT };
        self.act_within(name, key, params, from, wait)
    }

    /// `act`, waiting at most `wait` for the app's answer.
    pub(super) fn act_within(&mut self, name: &str, key: &str, params: impl Serialize, from: Option<String>, wait: std::time::Duration) -> Result<Value> {
        self.note();
        // What a session said isn't handed to one outside its boundary group (boundary.rs): the
        // command turns it down here, and says who asks, so the server and another Mac do too.
        let mut from = from;
        if crate::actions::READS_TEXT.contains(&name) {
            if self.veils(key)? {
                bail!("{}", crate::boundary::REFUSED);
            }
            if from.is_none() {
                from = find_me(self)?.0;
            }
        }
        let params = serde_json::to_value(params)?;
        if self.app.is_some() {
            let run = Request::Run { name: name.to_string(), key: key.to_string(), params: params.clone(), from: from.clone() };
            let asked = std::time::Instant::now();
            let mut answer = self.ask_server_within(&run, wait);
            // An app that restarted after the board was read answers before its first scan has
            // ended, having done nothing: once it has, it's asked again, in what's left of `wait`.
            if matches!(&answer, Some(Err(e)) if e == actions::STILL_READING) {
                self.wait_loaded(wait.saturating_sub(asked.elapsed()).min(LOADING_WAIT));
                // Zero would wait for as long as it takes (`server::ask_within`).
                let left = wait.saturating_sub(asked.elapsed());
                if !left.is_zero() {
                    answer = self.ask_server_within(&run, left);
                }
            }
            match answer {
                Some(Ok(v)) => return Ok(v),
                // An app from before `run` says it doesn't know the request.
                Some(Err(e)) if !e.starts_with(server::UNKNOWN_REQUEST) => bail!("{e}"),
                Some(Err(_)) => {}
                None => bail!("The app stopped answering."),
            }
        }
        let board = self.whole_board()?;
        let engine = engine::Handle::over_with_occupancy(board, self.unlisted_running.clone());
        actions::local(&engine, &actions::From::Command(from), name, key, params).map_err(|e| anyhow!(e))
    }

    /// Brings the app's main window forward on a session, worktree, PR or todo (`Reveal` in
    /// api.ts). The app shows it, then this opens the app by its bundle ID: macOS may not let an
    /// app come forward by itself when nobody clicked in it, and an open from here is the doing of
    /// the app this command runs in (the terminal, or the agent's app). An open by ID goes to the
    /// copy that's running, where one by path could start a newer build of it.
    pub(super) fn show(&mut self, reveal: Value) -> Result<()> {
        self.note();
        let id = match server::ask(&Request::Show { reveal }) {
            Some(Ok(v)) => v.as_str().map(str::to_string),
            Some(Err(e)) if e.starts_with(server::UNKNOWN_REQUEST) => bail!("The Codealong that's running is older than this command and can't show a session. Update it, or quit it and open it again."),
            Some(Err(e)) => bail!("{e}"),
            None => bail!("Codealong isn't running, so there's no window to show it in."),
        };
        if let Some(id) = id {
            let _ = crate::os::open::in_app(crate::os::open::App::Id(&id), None, std::time::Duration::from_secs(10));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::tests::boundary_cfg;
    use crate::caller::{account_check_on_with, chain_of};
    use crate::fixtures::lane;

    /// The wait for the app to finish reading after a start keeps to its time, however slowly the
    /// app answers, and ends as soon as it has read or stops answering.
    #[test]
    fn a_wait_for_the_app_to_finish_reading_keeps_to_its_time() {
        use std::time::{Duration, Instant};
        let status = |loading| server::Status { version: "0.4.0".into(), pid: 1, generated_at: 0, loading, ..Default::default() };
        let mut looks = 0;
        let read = loaded_within(Duration::from_secs(10), |_| {
            looks += 1;
            Some(status(looks < 2))
        });
        assert!(read.is_some_and(|s| !s.loading) && looks == 2);
        let mut looks = 0;
        let gone = loaded_within(Duration::from_secs(10), |_| {
            looks += 1;
            None
        });
        assert!(gone.is_none() && looks == 1);
        // Slow to answer and never done: each ask gets no more than what's left.
        let (within, began) = (Duration::from_millis(1200), Instant::now());
        let read = loaded_within(within, |wait| {
            assert!(began.elapsed() + wait <= within + Duration::from_millis(50), "{wait:?}");
            std::thread::sleep(wait);
            Some(status(true))
        });
        assert!(read.is_none() && began.elapsed() < within + Duration::from_millis(400), "{:?}", began.elapsed());
        assert!(loaded_within(Duration::ZERO, |_| panic!("asked with no time")).is_none());
    }

    /// A session outside a boundary group reads the group's sessions' metadata, not their words;
    /// a person's own terminal reads everything.
    #[test]
    fn a_boundarys_sessions_are_veiled_from_a_session_outside_it() {
        let member = Session { account: "claude-work".into(), excerpt: Some("SELECT * FROM customers".into()), ..crate::fixtures::session("claude:claude-work:k1") };
        let outside = Session { excerpt: Some("Fixing the parser".into()), ..crate::fixtures::session("claude:claude:k2") };
        let board = Board { lanes: vec![lane("/work/atlas", vec![member, outside])], ..Board::default() };
        let client = |me: Option<&str>| Client { app: None, verbose: false, cfg: Some(std::sync::Arc::new(boundary_cfg())), board: Some(board.clone()), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((me.map(String::from), me.map(|_| "process"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
        let mut c = client(Some("claude:claude:k2"));
        let b = c.board().unwrap();
        let excerpts: Vec<Option<&str>> = b.lanes[0].sessions.iter().map(|s| s.excerpt.as_deref()).collect();
        assert_eq!(excerpts, [None, Some("Fixing the parser")]);
        assert!(c.veils("claude:claude-work:k1").unwrap() && !c.veils("claude:claude:k2").unwrap());
        let mut person = client(None);
        assert_eq!(person.board().unwrap().lanes[0].sessions[0].excerpt.as_deref(), Some("SELECT * FROM customers"));
    }

    /// An agent's board leaves out the sessions its own is kept apart from by being incognito, or
    /// by their being so, and what names them; a person's own terminal has them all. Asked about
    /// one by its key, it's told why rather than that there's none.
    #[test]
    fn incognito_sessions_and_the_rest_are_left_off_each_others_boards() {
        const ROOT: &str = "claude:atlas:1111aaaa";
        const HELPER: &str = "codex:kestrel:2222bbbb";
        const OTHER: &str = "claude:atlas:3333cccc";
        let of = |key: &str, group: Option<&str>| Session { id: key.rsplit(':').next().unwrap().into(), incognito: group.map(String::from), ..crate::fixtures::session(key) };
        let shared = Lane { headline: "Title of one of them".into(), ..lane("/work/northwind", vec![of(ROOT, Some(ROOT)), of(OTHER, None)]) };
        let todo = super::super::tests::todo("t-1", crate::todos::TodoStatus::Todo, &[ROOT, OTHER], &[]);
        let board = Board { lanes: vec![shared, lane("/work/helper", vec![of(HELPER, Some(ROOT))])], todos: vec![todo], ..Board::default() };
        let client = |me: Option<&str>| Client { app: None, verbose: false, cfg: Some(std::sync::Arc::new(Config::default())), board: Some(board.clone()), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((me.map(String::from), me.map(|_| "process"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
        let keys = |c: &mut Client| -> Vec<String> { c.board().unwrap().lanes.iter().flat_map(|l| &l.sessions).map(|s| s.key.clone()).collect() };

        let mut other = client(Some(OTHER));
        assert_eq!(keys(&mut other), [OTHER]);
        assert_eq!(other.board().unwrap().lanes[0].headline, "", "a headline is its sessions' words");
        assert_eq!(other.board().unwrap().todos[0].sessions, [OTHER]);
        for named in [ROOT, "1111aaaa", "1111"] {
            assert_eq!(super::resolve_session(&mut other, named).unwrap_err().to_string(), crate::incognito::APART);
        }
        assert!(super::resolve_session(&mut other, "9999").unwrap_err().to_string().starts_with("There's no session 9999"));

        let mut root = client(Some(ROOT));
        assert_eq!(keys(&mut root), [ROOT, HELPER]);
        assert_eq!(super::resolve_session(&mut root, "2222").unwrap(), HELPER);
        assert_eq!(super::resolve_session(&mut root, OTHER).unwrap_err().to_string(), crate::incognito::OUTSIDE);
        assert_eq!(keys(&mut client(Some(HELPER))), [ROOT, HELPER]);
        assert_eq!(keys(&mut client(None)), [ROOT, OTHER, HELPER], "you");

        // What counts who runs in a worktree before it's removed, say, still has every one.
        let whole: HashSet<String> = other.whole_board().unwrap().lanes.iter().flat_map(|l| &l.sessions).map(|s| s.key.clone()).collect();
        assert_eq!(whole, HashSet::from([ROOT, OTHER, HELPER].map(String::from)));
        let why = other.act(api::SESSION_ARCHIVE, ROOT, serde_json::json!({}), Some(OTHER.into())).unwrap_err().to_string();
        assert_eq!(why, crate::incognito::APART, "but none is its to act on");
    }

    /// The server works out what `sessions close-idle` would close over every session: the command
    /// leaves out those its own is kept apart from, each way, before it names or closes any.
    #[test]
    fn closing_idle_sessions_leaves_out_the_ones_kept_apart() {
        const ROOT: &str = "claude:atlas:1111aaaa";
        const OTHER: &str = "claude:atlas:3333cccc";
        let of = |key: &str, group: Option<&str>| Session { incognito: group.map(String::from), ..crate::fixtures::session(key) };
        let board = Board { lanes: vec![lane("/work/northwind", vec![of(ROOT, Some(ROOT)), of(OTHER, None)])], ..Board::default() };
        let idle = |key: &str, with: &[&str]| crate::idle::Idle {
            key: key.into(), title: format!("Title {key}"), account: "atlas".into(), harness: crate::model::Harness::Claude, ends: crate::idle::Ends::Terminal, pid: None, cwd: "/work/northwind".into(),
            worktree: "/work/northwind".into(), callsign: "northwind".into(), last_activity: 0, why: String::new(), with: with.iter().map(|k| k.to_string()).collect(),
        };
        let kept = |key: &str| crate::idle::Kept { key: key.into(), title: format!("Title {key}"), account: "atlas".into(), why: "active recently".into() };
        let plan = || crate::idle::Plan { after_ms: 1, archive: false, close: vec![idle(ROOT, &[]), idle(OTHER, &[])], kept: vec![kept(ROOT), kept(OTHER)] };
        let left = |me: Option<&str>, plan: crate::idle::Plan| -> (Vec<String>, Vec<String>) {
            let mut c = Client { app: None, verbose: false, cfg: Some(std::sync::Arc::new(Config::default())), board: Some(board.clone()), unlisted_running: Default::default(), from_app: false, started: false, said: false, me: Some((me.map(String::from), me.map(|_| "process"))), active_archived: None, elsewhere: None, veiled: None, apart: Vec::new(), mock_ask: None };
            let plan = super::super::session::without_apart(&mut c, plan).unwrap();
            (plan.close.into_iter().map(|i| i.key).collect(), plan.kept.into_iter().map(|k| k.key).collect())
        };
        let only = |key: &str| (vec![key.to_string()], vec![key.to_string()]);
        assert_eq!(left(Some(OTHER), plan()), only(OTHER));
        assert_eq!(left(Some(ROOT), plan()), only(ROOT));
        assert_eq!(left(None, plan()).0.len(), 2, "you");
        // A terminal that shows one of each closes for both, so it stays open.
        let shared = crate::idle::Plan { close: vec![idle(OTHER, &[ROOT])], kept: vec![], ..plan() };
        assert_eq!(left(Some(OTHER), shared), (vec![], vec![]));
    }

    /// A session a boundary group keeps from the one running the command is read once you let it
    /// (letout.rs), as the server says, and the command that reads one session asks the server
    /// to ask you; with no server, or one from before it knew, nothing is let.
    #[test]
    fn a_veiled_session_is_read_once_you_let_it_and_asked_for_otherwise() {
        let member = Session { account: "claude-work".into(), ..crate::fixtures::session("claude:claude-work:k1") };
        let board = Board { lanes: vec![lane("/work/atlas", vec![member, crate::fixtures::session("claude:claude:k2")])], ..Board::default() };
        // `lets`: what the server says, None for one from before the request.
        let client = |app: bool, lets: Option<bool>| Client {
            app: app.then(|| server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(boundary_cfg())),
            board: Some(board.clone()),
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: Some((Some("claude:claude:k2".into()), Some("process"))),
            active_archived: Some(Vec::new()),
            elsewhere: None,
            veiled: None,
            apart: Vec::new(),
            mock_ask: Some(Box::new(move |req| match req {
                Request::Run { name, key, params, from } if name == actions::READ_ASK => {
                    assert_eq!((key.as_str(), from.as_deref()), ("claude:claude-work:k1", Some("claude:claude:k2")));
                    let said = if params["ask"] == true { "Codealong has asked them" } else { "kept" };
                    Some(match lets {
                        Some(lets) => Ok(serde_json::json!({ "lets": lets, "said": said })),
                        None => Err(format!("Codealong doesn't know how to {name}.")),
                    })
                }
                _ => None,
            })),
        };
        let mut let_read = client(true, Some(true));
        assert!(!let_read.veils("claude:claude-work:k1").unwrap());
        assert!(let_read.may_read_or_ask("claude:claude-work:k1").is_ok());
        assert!(!let_read.veils("claude:claude:k2").unwrap() && let_read.may_read_or_ask("claude:claude:k2").is_ok(), "its own side isn't asked about");

        let mut kept = client(true, Some(false));
        assert!(kept.veils("claude:claude-work:k1").unwrap());
        assert!(kept.may_read_or_ask("claude:claude-work:k1").unwrap_err().to_string().contains("Codealong has asked them"));

        for (app, lets) in [(true, None), (false, Some(true))] {
            let mut c = client(app, lets);
            assert!(c.veils("claude:claude-work:k1").unwrap(), "app {app}, lets {lets:?}");
            assert_eq!(c.may_read_or_ask("claude:claude-work:k1").unwrap_err().to_string(), crate::boundary::REFUSED);
        }

        // Found by the variable alone, which an agent can point at any session, it's neither let
        // nor asked for: the server isn't even asked.
        let mut named = Client { me: Some((Some("claude:claude:k2".into()), Some("environment"))), mock_ask: Some(Box::new(|req| match req {
            Request::Run { name, .. } if name == actions::READ_ASK => panic!("asked the server for a session named by the variable"),
            _ => None,
        })), ..client(true, Some(true)) };
        assert!(named.veils("claude:claude-work:k1").unwrap());
        assert_eq!(named.may_read_or_ask("claude:claude-work:k1").unwrap_err().to_string(), crate::boundary::REFUSED);
    }

    /// An archived agent that is still running and has no `CODEALONG_SESSION` env hint must still
    /// be identified by both server-side `account_check_on` and client-side `find_me`, retaining
    /// boundary veiling on live and archived CLI reads instead of appearing as a person's terminal.
    #[test]
    fn running_archived_agent_retains_caller_identity_and_boundary_veiling() {
        let my_pid = std::process::id();
        let chain = chain_of(my_pid);
        let my_name = chain[0].1.as_str();
        let parent_pid = chain.iter().skip(1).find(|(_, n)| n != my_name).expect("ancestor process").0;

        let member_live = Session {
            account: "claude-work".into(),
            excerpt: Some("SELECT * FROM customers".into()),
            ..crate::fixtures::session("claude:claude-work:secret-live")
        };
        let member_arch = Session {
            account: "claude-work".into(),
            excerpt: Some("Archived secret".into()),
            archived: true,
            live: false,
            ..crate::fixtures::session("claude:claude-work:secret-arch")
        };
        let archived_caller = Session {
            account: "claude".into(),
            title: "Archived runner".into(),
            archived: true,
            live: true,
            pid: Some(parent_pid),
            ..crate::fixtures::session("claude:claude:arch-caller")
        };
        let dead_archived = Session {
            account: "claude".into(),
            archived: true,
            live: false,
            ..crate::fixtures::session("claude:claude:dead-arch")
        };
        let board = Board {
            lanes: vec![lane("/work/atlas", vec![member_live, member_arch, archived_caller, dead_archived])],
            ..Board::default()
        };
        let engine = engine::Handle::for_tests_extracted(board);
        assert!(engine.board().session("claude:claude:arch-caller").is_none(), "caller is extracted off live Board.lanes");
        let cfg = boundary_cfg();

        // 1. Server-side `account_check_on_with` identifies the archived running caller with no env hint.
        let check = account_check_on_with(&engine, &cfg, my_pid, &[], None, Some("authorized"), None).unwrap();
        assert!(check.found, "archived live agent must not look like a person's terminal");
        assert_eq!(check.how.as_deref(), Some("process"));
        assert_eq!(check.session.as_deref(), Some("claude:claude:arch-caller"));
        assert_eq!(check.account.as_deref(), Some("claude"));
        assert_eq!(check.in_group, Some(false));

        // 2. Client-side `find_me_for` identifies the archived running caller with no env hint
        //    and rejects a stale CODEALONG_SESSION pointing at a dead archived session.
        let mut c_find = Client::over_server_with(engine.clone(), Some(cfg.clone()), false);
        assert_eq!(
            find_me_for(&mut c_find, my_pid, &[], None, 1_000).unwrap(),
            (Some("claude:claude:arch-caller".into()), Some("process"))
        );
        // Without a live ancestor PID, a stale env var naming a dead archived session is not accepted.
        let mut c_stale = Client::over_server_with(engine.clone(), Some(cfg.clone()), false);
        assert_eq!(
            find_me_for(&mut c_stale, u32::MAX, &[], Some("claude:claude:dead-arch"), 1_000).unwrap(),
            (None, None)
        );

        // 3. End-to-end CLI reads retain boundary veiling for BOTH server-answered AccountCheck
        //    and the client-side `find_me` fallback path.
        for answer_account_check in [true, false] {
            let mut c = Client::over_server_with(engine.clone(), Some(cfg.clone()), answer_account_check);
            let b = c.board().unwrap();
            assert_eq!(
                b.session("claude:claude-work:secret-live").unwrap().1.excerpt.as_deref(),
                None,
                "live protected session veiled (server AccountCheck={answer_account_check})"
            );
            assert!(c.veils("claude:claude-work:secret-live").unwrap());
            assert!(c.veils("claude:claude-work:secret-arch").unwrap());
            let (arch_s, _) = c.archived_by_key("claude:claude-work:secret-arch").unwrap().expect("archived entry found");
            assert_eq!(arch_s.excerpt.as_deref(), None, "archived protected session veiled");
        }
    }

    #[test]
    fn cli_search_text_over_server_preserves_1000_hit_limit() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-cli-search-limit-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["cli::client::tests::cli_search_text_over_server_preserves_1000_hit_limit", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let now = now_ms();
        let total = search::CLI_LIMIT + 50;
        search::seed_for_tests((0..total).map(|i| (format!("claude:test:s{i:04}"), now - (i as i64) * 1_000, format!("beryl transcript entry {i}"))));

        let mut c = Client::over_server_with(engine::Handle::over(Board::default()), None, false);
        let hits = c.search_text(&["beryl".into()]);
        assert_eq!(hits.len(), search::CLI_LIMIT);
        assert!(hits.contains_key("claude:test:s0250"), "CLI search over server must retain matches ranked past 200");
        assert!(hits.contains_key("claude:test:s0999"), "CLI search over server must retain matches up to 1,000");

        std::fs::write(crate::util::home().join("ran"), "").unwrap();
    }

    /// When no server answers (`app: None`, `board: None`), `Client::raw_board` runs
    /// `light_snapshot_with_occupancy`, stores the resulting `unlisted_running` counts, and
    /// `Client::act` passes them into `Handle::over_with_occupancy` so `WORKTREE_REMOVE` refuses
    /// to delete a clean, unlocked worktree with a live zero-turn terminal.
    #[test]
    fn no_server_client_worktree_remove_preserves_unlisted_running() {
        let Some(own) = std::env::var_os("CODEALONG_TEST_HOME") else {
            let home = std::env::temp_dir().join(format!("codealong-cli-unlisted-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&home);
            std::fs::create_dir_all(&home).unwrap();
            let home = dunce::canonicalize(&home).unwrap();
            let run = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["cli::client::tests::no_server_client_worktree_remove_preserves_unlisted_running", "--exact", "--nocapture"])
                .env("HOME", &home)
                .env("USERPROFILE", &home)
                .env("CODEALONG_TEST_HOME", &home)
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("XDG_DATA_HOME")
                .env_remove("XDG_STATE_HOME")
                .env_remove("XDG_CACHE_HOME")
                .output()
                .unwrap();
            let ran = home.join("ran").exists();
            let _ = std::fs::remove_dir_all(&home);
            assert!(run.status.success() && ran, "{}{}", String::from_utf8_lossy(&run.stdout), String::from_utf8_lossy(&run.stderr));
            return;
        };
        assert_eq!(crate::util::home(), std::path::PathBuf::from(own), "never the real home folder");

        let root = crate::util::home();
        let projects = root.join("projects");
        let main = projects.join("clover");
        std::fs::create_dir_all(&main).unwrap();
        let git = |args: &[&str]| crate::procs::run("git", &[&["-C", main.to_str().unwrap()], args].concat(), None, std::time::Duration::from_secs(20)).unwrap();
        git(&["init", "-b", "main"]);
        git(&["config", "user.email", "clover@example.test"]);
        git(&["config", "user.name", "Clover Test"]);
        std::fs::write(main.join("README.md"), "hello\n").unwrap();
        git(&["add", "README.md"]);
        git(&["commit", "-m", "initial"]);

        let wt = projects.join("clover-scratch");
        git(&["worktree", "add", "-b", "worktree-clover-scratch", wt.to_str().unwrap()]);
        let wt = dunce::canonicalize(&wt).unwrap();
        let wt_str = wt.to_string_lossy().into_owned();

        let claude_home = root.join("claude-home");
        std::fs::create_dir_all(claude_home.join("sessions")).unwrap();
        let pid = std::process::id();
        let now = now_ms();
        let entry = serde_json::json!({
            "pid": pid,
            "sessionId": "clover-cli-empty",
            "cwd": wt_str,
            "name": "clover-scratch",
            "status": "idle",
            "kind": "interactive",
            "startedAt": now - 5_000,
            "statusUpdatedAt": now - 1_000
        });
        std::fs::write(claude_home.join(format!("sessions/{pid}.json")), entry.to_string()).unwrap();

        let cfg = Config {
            scan: vec![projects.to_string_lossy().into_owned()],
            accounts: vec![crate::config::AccountCfg {
                name: "claude".into(),
                harness: "claude".into(),
                home: claude_home.to_string_lossy().into_owned(),
                command: None,
                start: None,
                acp: None,
                monthly: None,
                per_token: false,
                usage_cap: None,
                disabled: false,
                chrome_profile: None,
                effort: None,
            }],
            ..Config::default()
        };
        crate::config::write(&cfg).unwrap();

        let mut c = Client {
            app: None,
            verbose: false,
            cfg: None,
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
            mock_ask: None,
        };

        let board = c.board().unwrap();
        let wt_lane = board.lanes.iter().find(|l| l.id == wt_str).expect("light_snapshot discovers linked worktree");
        assert!(wt_lane.sessions.is_empty(), "unprompted terminal stays off the board");
        assert_eq!(c.unlisted_running.get(&wt_str), Some(&1), "raw_board stores live unlisted occupancy from light_snapshot_with_occupancy");

        let v = c.act(api::WORKTREE_REMOVE, &wt_str, api::params::Remove { dry_run: false, ..Default::default() }, None).unwrap();
        let removal: api::Removal = serde_json::from_value(v).unwrap();
        assert!(!removal.removed, "must refuse removing occupied worktree: {removal:?}");
        assert!(removal.message.contains("running"), "expected running reason, got {:?}", removal.message);
        assert!(wt.exists(), "worktree must remain on disk");

        std::fs::write(root.join("ran"), "").unwrap();
    }

    #[test]
    fn decode_reply_handles_ok_invalid_json_err_and_none() {
        assert_eq!(decode_reply::<u32>(Some(Ok(serde_json::json!(42)))).unwrap(), 42);
        assert!(decode_reply::<u32>(Some(Ok(serde_json::json!("bad")))).is_err());
        assert!(decode_reply::<u32>(Some(Err("boom".into()))).unwrap_err().to_string().contains("boom"));
        assert!(decode_reply::<u32>(None).unwrap_err().to_string().contains("stopped answering"));
    }

    #[test]
    fn raw_has_archived_key_propagates_rpc_errors_instead_of_accepting_stale_env_var() {
        let mut b = Board {
            lanes: vec![crate::fixtures::lane("/w", vec![Session { archived: true, ..crate::fixtures::session("claude:claude:dead-arch") }])],
            ..Board::default()
        };
        let _ = crate::archived::ArchivedIndex::extract(&mut b);
        let board_json = serde_json::to_value(&b).unwrap();
        let mut c = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::Board => Some(Ok(board_json.clone())),
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    if q.active_pid == Some(true) {
                        Some(Ok(serde_json::to_value(crate::archived::ArchivedPage::default()).unwrap()))
                    } else {
                        Some(Err("archive index unavailable".into()))
                    }
                }
                _ => None,
            })),
        };
        let err = find_me_for(&mut c, u32::MAX, &[], Some("claude:claude:dead-arch"), 1_000).unwrap_err();
        assert!(err.to_string().contains("archive index unavailable"), "{err}");
    }

    #[test]
    fn active_archived_sessions_retries_when_orchestrator_unarchives_mid_paging() {
        let my_pid = std::process::id();
        let chain = chain_of(my_pid);
        let my_name = chain[0].1.as_str();
        let parent_pid = chain.iter().skip(1).find(|(_, n)| n != my_name).expect("ancestor process").0;
        let mut other = crate::fixtures::session("claude:claude:arch-1");
        other.archived = true;
        other.live = true;
        other.pid = Some(100);
        other.last_activity = 5_000;
        let mut orch = crate::fixtures::session("claude:claude:orch-arch");
        orch.archived = true;
        orch.live = true;
        orch.pid = Some(parent_pid);
        orch.last_activity = 4_000;

        let mut b1 = Board {
            rev: 1,
            archived_rev: 1,
            lanes: vec![crate::fixtures::lane("/w", vec![other.clone(), orch.clone()])],
            ..Board::default()
        };
        let a1 = crate::archived::ArchivedIndex::extract(&mut b1);

        let mut orch_live = orch.clone();
        orch_live.archived = false;
        let mut b2 = Board {
            rev: 2,
            archived_rev: 2,
            lanes: vec![crate::fixtures::lane("/w", vec![other, orch_live])],
            ..Board::default()
        };
        let a2 = crate::archived::ArchivedIndex::extract(&mut b2);

        let shifted = std::cell::Cell::new(false);
        let mut c = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::Board => {
                    let b = if shifted.get() { &b2 } else { &b1 };
                    Some(Ok(serde_json::to_value(b).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    let page = if !shifted.get() {
                        shifted.set(true);
                        a1.query(&crate::archived::ArchivedQuery { limit: Some(1), ..q })
                    } else {
                        a2.query(&crate::archived::ArchivedQuery { limit: Some(1), ..q })
                    };
                    Some(Ok(serde_json::to_value(page).unwrap()))
                }
                _ => None,
            })),
        };
        let (found, _) = find_me_for(&mut c, my_pid, &[], None, 1_000).unwrap();
        assert_eq!(found.as_deref(), Some("claude:claude:orch-arch"));
    }

    /// On a busy Mac the board is published several times a second, so its `rev` moves between
    /// any two reads of it; while the archive holds (`archived_rev`), what was read of it stands.
    /// Comparing `rev` too refused every command that asked who ran it, under load.
    #[test]
    fn active_archived_sessions_takes_pages_read_while_only_the_live_board_moved() {
        let my_pid = std::process::id();
        let chain = chain_of(my_pid);
        let my_name = chain[0].1.as_str();
        let parent_pid = chain.iter().skip(1).find(|(_, n)| n != my_name).expect("ancestor process").0;
        let mut orch = crate::fixtures::session("claude:claude:orch-arch");
        orch.archived = true;
        orch.live = true;
        orch.pid = Some(parent_pid);
        let busy = crate::fixtures::session("claude:claude:busy");
        let mut b = Board { rev: 1, archived_rev: 7, lanes: vec![crate::fixtures::lane("/w", vec![busy, orch])], ..Board::default() };
        let index = crate::archived::ArchivedIndex::extract(&mut b);

        let reads = std::cell::Cell::new(0u64);
        let mut c = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                // A live session's every step publishes the board again: a new `rev` each read.
                Request::Board => {
                    reads.set(reads.get() + 1);
                    Some(Ok(serde_json::to_value(Board { rev: reads.get(), ..b.clone() }).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    Some(Ok(serde_json::to_value(index.query(&q)).unwrap()))
                }
                _ => None,
            })),
        };
        let (found, _) = find_me_for(&mut c, my_pid, &[], None, 1_000).unwrap();
        assert_eq!(found.as_deref(), Some("claude:claude:orch-arch"));
    }

    #[test]
    fn active_archived_sessions_rejects_loading_board_and_veil_archived_re_veils_replacement_live_board() {
        let my_pid = std::process::id();
        let chain = chain_of(my_pid);
        let my_name = chain[0].1.as_str();
        let parent_pid = chain.iter().skip(1).find(|(_, n)| n != my_name).expect("ancestor process").0;

        // 1. Ready board followed by a `loading: true` replacement (server restart mid-paging) must
        //    fail closed instead of accepting empty archive counts as complete.
        let mut s_arch = crate::fixtures::session("claude:claude:arch-a");
        s_arch.archived = true;
        s_arch.live = true;
        s_arch.pid = Some(parent_pid);
        let mut b_ready = Board { rev: 1, archived_rev: 1, lanes: vec![crate::fixtures::lane("/w", vec![s_arch])], ..Board::default() };
        let a_ready = crate::archived::ArchivedIndex::extract(&mut b_ready);
        let b_loading = Board { rev: 0, archived_rev: 0, loading: true, ..Board::default() };
        let saw_first = std::cell::Cell::new(false);
        let mut c_load = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(Config::default())),
            board: None,
            unlisted_running: Default::default(),
            from_app: false,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::Board => {
                    let b = if saw_first.replace(true) { &b_loading } else { &b_ready };
                    Some(Ok(serde_json::to_value(b).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    Some(Ok(serde_json::to_value(a_ready.query(&q)).unwrap()))
                }
                _ => None,
            })),
        };
        let err = c_load.active_archived_sessions().unwrap_err();
        assert!(err.to_string().contains("loading"), "{err}");

        // 2. When `veil_archived`'s `reader()` triggers an `active_archived_sessions` retry that
        //    replaces `self.board` with a newer raw board, both archived AND replacement live
        //    protected excerpts are veiled before `self.veiled` is set.
        let mut cfg = Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        let live_secret = Session { account: "work".into(), excerpt: Some("LIVE SECRET".into()), ..crate::fixtures::session("claude:work:live-s") };
        let arch_secret = Session { account: "work".into(), archived: true, excerpt: Some("ARCH SECRET".into()), ..crate::fixtures::session("claude:work:arch-s") };
        let caller = Session { account: "personal".into(), archived: true, live: true, pid: Some(parent_pid), ..crate::fixtures::session("claude:personal:caller") };
        let mut b1 = Board { rev: 1, archived_rev: 1, lanes: vec![crate::fixtures::lane("/w", vec![live_secret.clone(), arch_secret.clone(), caller.clone()])], ..Board::default() };
        let a1 = crate::archived::ArchivedIndex::extract(&mut b1);
        let mut b2 = Board { rev: 2, archived_rev: 2, lanes: vec![crate::fixtures::lane("/w", vec![live_secret, arch_secret.clone(), caller])], ..Board::default() };
        let a2 = crate::archived::ArchivedIndex::extract(&mut b2);
        let board_calls = std::cell::Cell::new(0usize);
        let mut c = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg)),
            board: Some(b1.clone()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            me: None,
            veiled: Some(HashSet::new()),
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::Board => {
                    let n = board_calls.get();
                    board_calls.set(n + 1);
                    Some(Ok(serde_json::to_value(if n == 0 { &b2 } else { &b2 }).unwrap()))
                }
                Request::Call { name, args, .. } if name == "archived_sessions" => {
                    let q: crate::archived::ArchivedQuery = serde_json::from_value(args["query"].clone()).unwrap();
                    let page = if board_calls.get() == 0 { a1.query(&q) } else { a2.query(&q) };
                    Some(Ok(serde_json::to_value(page).unwrap()))
                }
                _ => None,
            })),
        };
        let mut entries = vec![crate::archived::ArchivedEntry { lane: crate::fixtures::lane("/w", vec![]), session: arch_secret }];
        c.veil_archived(&mut entries).unwrap();
        assert_eq!(entries[0].session.excerpt, None, "archived secret must be veiled");
        let after_board = c.board().unwrap();
        let (_, live_after) = after_board.session("claude:work:live-s").unwrap();
        assert_eq!(live_after.excerpt, None, "replacement live board secret must also be veiled");
    }

    #[test]
    fn search_text_routes_through_boundary_aware_run_request_for_restricted_agent() {
        let mut cfg = Config::default();
        cfg.boundaries.push(crate::config::BoundaryCfg {
            name: "Work".into(),
            accounts: vec!["work".into()],
            ..Default::default()
        });
        let seen_run = std::rc::Rc::new(std::cell::RefCell::new(None::<(String, Option<String>)>));
        let seen_run_cb = seen_run.clone();
        let mut c = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), prelimit_search: true, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg.clone())),
            board: Some(Board::default()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            // Pre-populate a stale/different cached `me` to prove search_text never overrides
            // the verified identity check with `find_me`.
            me: Some((Some("claude:work:cached-spoof".into()), Some("process"))),
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::AccountCheck { .. } => Some(Ok(serde_json::json!({
                    "found": true,
                    "how": "environment",
                    "session": "claude:work:env-spoof",
                    "account": "work",
                    "groups": []
                }))),
                Request::Run { name, from, .. } if name == api::SEARCH => {
                    *seen_run_cb.borrow_mut() = Some((name.clone(), from.clone()));
                    Some(Ok(serde_json::to_value(search::Found {
                        hits: vec![search::Hit { key: "claude:personal:ok-1".into(), snippet: "matched".into(), at: 1_000, you: true, score: 1 }],
                        building: false,
                        off: false,
                    })
                    .unwrap()))
                }
                Request::Call { name, .. } if name == "search_text" => panic!("must not bypass boundary-aware api::SEARCH"),
                _ => None,
            })),
        };
        let hits = c.search_text(&["matched".into()]);
        assert_eq!(hits.get("claude:personal:ok-1").map(String::as_str), Some("matched"));
        // Env-identified reader is untrusted (`qualifies == false`), so caller is forced to an
        // outsider (`Some("")`) rather than using either the env session or cached `self.me`.
        assert_eq!(*seen_run.borrow(), Some((api::SEARCH.to_string(), Some(String::new()))));

        // Verified qualifying reader carries its exact verified `AccountCheck.session` (never cached `self.me`).
        let seen_verified = std::rc::Rc::new(std::cell::RefCell::new(None::<Option<String>>));
        let seen_verified_cb = seen_verified.clone();
        let mut c_verified = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), prelimit_search: true, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg.clone())),
            board: Some(Board::default()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            me: Some((Some("claude:personal:different-cached".into()), Some("process"))),
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::AccountCheck { .. } => Some(Ok(serde_json::json!({
                    "found": true,
                    "how": "process",
                    "session": "claude:work:verified-1",
                    "account": "work",
                    "groups": ["Work"],
                    "signIn": { "account": "work", "commercial": true, "verified": true }
                }))),
                Request::Run { name, from, .. } if name == api::SEARCH => {
                    *seen_verified_cb.borrow_mut() = Some(from.clone());
                    Some(Ok(serde_json::to_value(search::Found { hits: Vec::new(), building: false, off: false }).unwrap()))
                }
                _ => None,
            })),
        };
        let _ = c_verified.search_text(&["matched".into()]);
        assert_eq!(*seen_verified.borrow(), Some(Some("claude:work:verified-1".into())));

        // Older server (`prelimit_search == false`) accepts `Run(SEARCH)` without pre-limit
        // filtering: restricted CLI search must skip the server RPC and fall back to local
        // pre-limit `find_now_where`.
        let mut c_old = Client {
            app: Some(server::Status { pid: 1, version: "0.39.0".into(), prelimit_search: false, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(cfg)),
            board: Some(Board::default()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(|req| match req {
                Request::AccountCheck { .. } => Some(Ok(serde_json::json!({
                    "found": true,
                    "how": "process",
                    "session": "claude:personal:caller-1",
                    "account": "personal",
                    "groups": []
                }))),
                Request::Run { name, .. } if name == api::SEARCH => panic!("older server without prelimit_search must not be asked Run(SEARCH)"),
                Request::Call { name, .. } if name == "search_text" => panic!("older server must not be asked unfiltered search_text"),
                _ => None,
            })),
        };
        let _ = c_old.search_text(&["matched".into()]);

        // Non-commercial boundary (`require_commercial = false`):
        // 1. An env-only caller (`CODEALONG_SESSION`) still reads as an outsider (empty account)
        //    and cannot read or search inside the non-commercial boundary.
        // 2. A process-verified member on a non-commercial plan keeps its account and verified
        //    session key so it reads and searches its own boundary.
        let non_comm_cfg = Config {
            accounts: vec![
                crate::config::AccountCfg { name: "personal".into(), harness: "claude".into(), home: "/tmp/p".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
                crate::config::AccountCfg { name: "other".into(), harness: "claude".into(), home: "/tmp/o".into(), command: None, start: None, acp: None, monthly: None, per_token: false, usage_cap: None, disabled: false, chrome_profile: None, effort: None },
            ],
            boundaries: vec![crate::config::BoundaryCfg { name: "private".into(), accounts: vec!["personal".into()], require_commercial: false, ..Default::default() }],
            ..Config::default()
        };
        let seen_env = std::rc::Rc::new(std::cell::RefCell::new(None::<Option<String>>));
        let seen_env_cb = seen_env.clone();
        let mut c_env_nc = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), prelimit_search: true, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(non_comm_cfg.clone())),
            board: Some(Board::default()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::AccountCheck { .. } => Some(Ok(serde_json::json!({
                    "found": true,
                    "how": "environment",
                    "session": "claude:personal:env-spoof",
                    "account": "personal",
                    "groups": []
                }))),
                Request::Run { name, from, .. } if name == api::SEARCH => {
                    *seen_env_cb.borrow_mut() = Some(from.clone());
                    Some(Ok(serde_json::to_value(search::Found { hits: Vec::new(), building: false, off: false }).unwrap()))
                }
                _ => None,
            })),
        };
        let r_env = c_env_nc.reader().unwrap().unwrap();
        assert_eq!(r_env.account, "", "env-only caller must be an outsider");
        assert!(!crate::boundary::may_read(&non_comm_cfg, Some(&r_env), "personal"));
        let _ = c_env_nc.search_text(&["secret".into()]);
        assert_eq!(*seen_env.borrow(), Some(Some(String::new())));

        let seen_nc = std::rc::Rc::new(std::cell::RefCell::new(None::<Option<String>>));
        let seen_nc_cb = seen_nc.clone();
        let mut c_proc_nc = Client {
            app: Some(server::Status { pid: 1, version: "test".into(), prelimit_search: true, ..Default::default() }),
            verbose: false,
            cfg: Some(std::sync::Arc::new(non_comm_cfg.clone())),
            board: Some(Board::default()),
            unlisted_running: Default::default(),
            from_app: true,
            started: false,
            said: false,
            me: None,
            veiled: None,
            apart: Vec::new(),
            elsewhere: None,
            active_archived: None,
            mock_ask: Some(Box::new(move |req| match req {
                Request::AccountCheck { .. } => Some(Ok(serde_json::json!({
                    "found": true,
                    "how": "process",
                    "session": "claude:personal:verified-1",
                    "account": "personal",
                    "groups": [],
                    "signIn": { "account": "personal", "commercial": false, "verified": true }
                }))),
                Request::Run { name, from, .. } if name == api::SEARCH => {
                    *seen_nc_cb.borrow_mut() = Some(from.clone());
                    Some(Ok(serde_json::to_value(search::Found { hits: Vec::new(), building: false, off: false }).unwrap()))
                }
                _ => None,
            })),
        };
        let r_proc = c_proc_nc.reader().unwrap().unwrap();
        assert_eq!(r_proc.account, "personal");
        assert!(crate::boundary::may_read(&non_comm_cfg, Some(&r_proc), "personal"));
        let _ = c_proc_nc.search_text(&["secret".into()]);
        assert_eq!(*seen_nc.borrow(), Some(Some("claude:personal:verified-1".into())));
    }
}
