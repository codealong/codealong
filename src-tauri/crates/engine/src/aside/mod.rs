//! Aside Browser (`Aside.app` / `Aside Daemon` / `aside` CLI): an AI-native Chromium browser
//! whose accounts live under `~/.aside/u/<id>/` (listed in `~/.aside/accounts.json`), each with
//! a WAL-mode SQLite database (`state.db`) and JSONL transcripts (`sessions/<date>_<id>/messages.jsonl`).
//! See `.claude/rules/aside.md`.

pub mod child;
pub mod db;
pub mod ledger;
pub mod send;
pub mod session;
pub mod transcript;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use anyhow::{anyhow, Result};

use crate::config::AccountCfg;
use crate::harness::{Applied, Ctx, DatabaseMarks, FolderUse, Look, Opens, Wake};
use crate::model::{Harness, Session, Target};
use crate::os::{self, open::App, Os};
use crate::transcript::Page;
use crate::util::{file_name, home, mtime_ms};

pub const APP_BUNDLE_ID: &str = crate::chrome::ASIDE_BUNDLE_ID;
pub const CLI: &str = "aside";
/// How long a completed ephemeral CLI session stays visible in memory after Aside purges it
/// from `state.db` (matches `board::TASK_ENDED_SHOWN_MS`).
pub const EPHEMERAL_KEEP_MS: i64 = 10 * 60 * 1000;

/// Cached turns for recently purged ephemeral Aside sessions so opening one in the panel during
/// the 10-minute retention window still shows its prompt and final answer.
fn retained_turns_store() -> &'static Mutex<HashMap<String, (Vec<db::TurnRow>, i64)>> {
    static STORE: OnceLock<Mutex<HashMap<String, (Vec<db::TurnRow>, i64)>>> = OnceLock::new();
    STORE.get_or_init(Mutex::default)
}

pub(crate) fn retained_turns(key: &str) -> Vec<db::TurnRow> {
    retained_turns_store().lock().unwrap_or_else(|e| e.into_inner()).get(key).map(|(t, _)| t.clone()).unwrap_or_default()
}

/// Whether `key` is currently a recently purged ephemeral CLI session held in memory only.
pub(crate) fn is_retained(key: &str) -> bool {
    retained_turns_store().lock().unwrap_or_else(|e| e.into_inner()).contains_key(key)
}

fn keep_retained_turns(key: String, turns: Vec<db::TurnRow>, vanished_at: i64) {
    let mut store = retained_turns_store().lock().unwrap_or_else(|e| e.into_inner());
    store.insert(key, (turns, vanished_at));
}

fn prune_retained_turns(now: i64) {
    let mut store = retained_turns_store().lock().unwrap_or_else(|e| e.into_inner());
    store.retain(|_, (_, at)| now - *at < EPHEMERAL_KEEP_MS);
}

pub struct Aside;

/// Whether `Aside Daemon` is running in the process table.
pub fn daemon_running(ps: &[crate::procs::PsLine]) -> bool {
    ps.iter().any(|p| p.command.contains("Aside Daemon") || p.command.contains("Aside.app/Contents/MacOS/Aside"))
}

/// AppleScript that brings the Aside window with `windowId` forward (and selects the tab
/// matching `url` when given). Returns `"ok"` when the window was found, else `""`.
const FOCUS_WINDOW: &str = r#"on run argv
	if application id "at.studio.AsideBrowser" is not running then return ""
	set wantWin to item 1 of argv
	set wantUrl to ""
	if (count of argv) >= 2 then set wantUrl to item 2 of argv
	tell application id "at.studio.AsideBrowser"
		repeat with w in every window
			if ((id of w) as text) is wantWin then
				try
					if minimized of w then set minimized of w to false
				end try
				if wantUrl is not "" then
					set ts to every tab of w
					repeat with i from 1 to count of ts
						if (URL of item i of ts) is wantUrl then
							set active tab index of w to i
							exit repeat
						end if
					end repeat
				end if
				set index of w to 1
				activate
				return "ok"
			end if
		end repeat
	end tell
	return ""
end run"#;

/// Brings an Aside session's browser window (and active tab, when still open) forward. Falls
/// back to opening Aside in the account's bound Chromium profile, or simply activating Aside.
pub fn open_session(home: &Path, id: &str) -> Result<()> {
    let target = db::read_open_target(home, id);
    let window_id = target.as_ref().and_then(|(b, _)| b.as_ref()?.window_id);
    let url = target.as_ref().and_then(|(_, u)| u.as_deref());
    let profile_id = target.as_ref().and_then(|(b, _)| b.as_ref()?.profile_id.as_deref());

    match os::current() {
        Os::MacOs => {
            if let Some(wid) = window_id {
                let wid_s = wid.to_string();
                let args: Vec<&str> = match url {
                    Some(u) if !u.is_empty() => vec![wid_s.as_str(), u],
                    _ => vec![wid_s.as_str()],
                };
                if crate::launch::osascript_in("Aside", FOCUS_WINDOW, &args).is_ok_and(|out| out.trim() == "ok") {
                    return Ok(());
                }
            }
            if let Some(dir) = db::profile_dir(home, profile_id) {
                let flag = format!("--profile-directory={dir}");
                if os::open::launch(App::Id(APP_BUNDLE_ID), true, &[flag.as_str()], Duration::from_secs(10)).is_ok() {
                    return Ok(());
                }
            }
            os::open::in_app(App::Id(APP_BUNDLE_ID), None, Duration::from_secs(10)).map_err(|e| anyhow!("Couldn't open Aside: {e}"))
        }
        Os::Windows => {
            let exe = crate::chrome::windows_command(crate::chrome::Browser::Aside);
            if let Some(dir) = db::profile_dir(home, profile_id) {
                let flag = format!("--profile-directory={dir}");
                os::open::start_detached(&exe, &[flag.as_str()], Duration::from_secs(10)).map_err(|e| anyhow!("Couldn't open Aside: {e}"))
            } else {
                os::open::start_detached(&exe, &[], Duration::from_secs(10)).map_err(|e| anyhow!("Couldn't open Aside: {e}"))
            }
        }
        Os::Linux => Err(os::only_on_macos("Opening Aside Browser")),
    }
}

/// Whether Aside Browser (`Aside.app`, `aside` CLI, or `~/.aside/accounts.json`) is on this machine.
pub fn is_installed() -> bool {
    is_installed_in(&home(), &crate::detect::on_user_path)
}

fn is_installed_in(user_home: &Path, on_path: &dyn Fn(&str) -> bool) -> bool {
    crate::detect::app("Aside.app").is_some()
        || on_path(CLI)
        || crate::detect::is_executable(&user_home.join(".local/bin").join(CLI))
        || user_home.join(".aside/accounts.json").is_file()
        || user_home.join(".aside/u/0/state.db").is_file()
}

fn account_slug(id: u64, name: &str, used: &HashSet<String>) -> String {
    let base = if id == 0 {
        "aside".to_string()
    } else {
        let suffix: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        let suffix = suffix.trim_matches('-');
        if suffix.is_empty() || suffix == "aside" { format!("aside{}", id + 1) } else { format!("aside-{suffix}") }
    };
    if !used.contains(&base) {
        return base;
    }
    let alt = format!("aside-u{id}");
    if !used.contains(&alt) {
        return alt;
    }
    let mut n = 2;
    while used.contains(&format!("{base}-{n}")) {
        n += 1;
    }
    format!("{base}-{n}")
}

/// Active Aside profiles from `~/.aside/accounts.json` (plus `u/0` when `state.db` exists without
/// `accounts.json`), for Settings › General's profile switches.
pub fn profiles() -> Vec<crate::config::AsideProfile> {
    profiles_in(&home())
}

pub fn profiles_in(user_home: &Path) -> Vec<crate::config::AsideProfile> {
    let root = user_home.join(".aside");
    let listed = db::read_accounts(&root);
    let mut out = Vec::new();
    for a in listed {
        let dir = root.join("u").join(a.id.to_string());
        if !dir.is_dir() {
            continue;
        }
        if a.is_signed_in() || db::has_sessions(&dir) {
            let label = if a.name.is_empty() { format!("Profile {}", a.id) } else { a.name };
            out.push(crate::config::AsideProfile { id: a.id, name: label, email: a.email });
        }
    }
    if out.is_empty() && root.join("u/0/state.db").is_file() {
        out.push(crate::config::AsideProfile { id: 0, name: "Default".into(), email: None });
    }
    out
}

/// Synthesizes internal `AccountCfg` entries for enabled Aside profiles under `user_home`
/// (`[aside]` in config.toml), skipping excluded IDs and folders already listed in `existing`.
pub fn configured_accounts_in(user_home: &Path, cfg: &crate::config::AsideCfg, existing: &[AccountCfg]) -> Vec<AccountCfg> {
    if !cfg.enabled {
        return Vec::new();
    }
    let root = user_home.join(".aside");
    let existing_dirs: HashSet<String> = existing.iter().map(|a| crate::detect::folder_key(&a.home)).collect();
    let mut used_names: HashSet<String> = existing.iter().map(|a| a.name.clone()).collect();
    let mut out = Vec::new();
    for p in profiles_in(user_home) {
        if cfg.exclude.contains(&p.id) {
            continue;
        }
        let dir = root.join("u").join(p.id.to_string());
        let home_str = dir.to_string_lossy().into_owned();
        if existing_dirs.contains(&crate::detect::folder_key(&home_str)) {
            continue;
        }
        let name = account_slug(p.id, &p.name, &used_names);
        used_names.insert(name.clone());
        out.push(AccountCfg {
            name,
            harness: "aside".into(),
            home: home_str,
            command: cfg.command.clone(),
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        });
    }
    out
}

/// Discovers additional Aside accounts (`u/1`, `u/2`, ...) listed in `~/.aside/accounts.json`.
pub fn extra_account_dirs(user_home: &Path) -> Vec<(PathBuf, Option<String>)> {
    let root = user_home.join(".aside");
    profiles_in(user_home)
        .into_iter()
        .filter(|p| p.id > 0)
        .map(|p| (root.join("u").join(p.id.to_string()), Some(account_slug(p.id, &p.name, &HashSet::new()))))
        .collect()
}

fn cli_installed(user_home: &Path) -> bool {
    crate::detect::on_user_path(CLI) || crate::detect::is_executable(&user_home.join(".local/bin").join(CLI))
}

impl crate::harness::Adapter for Aside {
    fn settings_path(&self, account: &AccountCfg) -> Option<PathBuf> {
        Some(account.home_path())
    }

    fn peer_capability(&self) -> Option<&'static str> {
        Some(codealong_peer::proto::ASIDE)
    }

    fn spec(&self) -> &'static crate::detect::Spec {
        const SPEC: crate::detect::Spec = crate::detect::Spec {
            harness: "aside",
            program: Some(CLI),
            default_command: Some(CLI),
            var: None,
            default_dir: "~/.aside/u/0",
            siblings: None,
        };
        &SPEC
    }

    fn extra_dirs(&self, user_home: &Path) -> Vec<(PathBuf, Option<String>)> {
        extra_account_dirs(user_home)
    }

    fn app(&self) -> &'static str {
        "Aside"
    }

    fn takes_between_steps(&self) -> bool { true }

    fn is_account(&self) -> bool {
        false
    }

    fn managed_accounts(&self, cfg: &crate::config::Config, user_home: &Path) -> Vec<AccountCfg> {
        configured_accounts_in(user_home, &cfg.aside, &cfg.accounts)
    }

    fn installed(&self, user_home: &Path, on_path: &dyn Fn(&str) -> bool) -> bool {
        is_installed_in(user_home, on_path)
    }

    fn signed_in(&self, dir: &Path) -> (bool, Option<String>) {
        let Some(id) = db::account_id(dir) else { return (false, None) };
        let Some(root) = db::aside_root(dir) else { return (false, None) };
        let Some(acct) = db::read_accounts(&root).into_iter().find(|a| a.id == id) else { return (false, None) };
        (acct.is_signed_in(), acct.email)
    }

    fn local_sign_in(&self, account: &AccountCfg) -> Option<crate::signin::Local> {
        let (ok, email) = self.signed_in(&account.home_path());
        ok.then_some(email).and_then(crate::signin::local_email)
    }

    fn sign_in_command(&self, _account: &AccountCfg) -> String {
        if cli_installed(&home()) { format!("{CLI} login") } else { "open -a Aside".to_string() }
    }

    fn folder_use(&self, dir: &Path) -> FolderUse {
        let db_path = dir.join("state.db");
        let wal_path = dir.join("state.db-wal");
        let sessions_dir = dir.join("sessions");
        let mut times: Vec<i64> = [&db_path, &wal_path].iter().filter_map(|p| mtime_ms(p)).collect();
        if let Ok(entries) = std::fs::read_dir(&sessions_dir) {
            for e in entries.flatten() {
                if let Some(t) = mtime_ms(&e.path().join("messages.jsonl")).or_else(|| mtime_ms(&e.path())) {
                    times.push(t);
                }
            }
        }
        let has_data = db::has_sessions(dir);
        let (signed_in, _) = self.signed_in(dir);
        FolderUse { has_data, last_used: times.into_iter().max(), signed_in }
    }

    fn no_limits(&self, _account: &AccountCfg) -> Option<&'static str> {
        Some("Aside uses the model providers and subscriptions you connect in Aside, so it has no plan limits of its own.")
    }

    fn chats(&self) -> Option<(PathBuf, &'static str)> {
        Some((home().join(".aside/u"), "Aside chats"))
    }

    fn databases(&self) -> &'static [&'static str] {
        &["state.db"]
    }

    fn records(&self, account: &AccountCfg, session: &Session) -> Vec<PathBuf> {
        let dir = account.home_path();
        let mut out = Vec::new();
        if let Some(p) = transcript::find(&dir, &session.id) {
            out.push(p);
        }
        let db_path = dir.join("state.db");
        if db_path.is_file() {
            out.push(db_path);
        }
        out
    }

    fn conversation(&self, ctx: &Ctx, session: &Session, before: Option<u64>, limit: usize) -> Result<Page> {
        transcript::page(&ctx.account.home_path(), &session.key, &session.id, before, limit)
    }

    fn conversation_after(&self, ctx: &Ctx, session: &Session, after: u64) -> Result<Page> {
        transcript::newer(&ctx.account.home_path(), &session.key, &session.id, after)
    }

    fn tool_output(&self, ctx: &Ctx, session: &Session, cursor: u64, n: u32) -> Result<Option<codealong_peer::api::ToolOutput>> {
        transcript::tool_output(&ctx.account.home_path(), &session.id, cursor, n)
    }

    fn conversation_at(&self, ctx: &Ctx, session: &Session, cursor: u64) -> Result<Vec<crate::transcript::Item>> {
        transcript::items_at(&ctx.account.home_path(), &session.key, &session.id, cursor)
    }

    fn targets(&self, s: &Session, o: &Opens) -> Vec<Target> {
        vec![o.way(s, "aside", "app", "Open in Aside".into(), format!("{} · the browser window for this session", o.who), true, false)]
    }

    fn open(&self, s: &Session, action: &str) -> Result<()> {
        match action {
            "aside" => {
                let cfg = crate::config::current()?;
                let account = crate::harness::all_accounts(&cfg).into_iter().find(|a| a.name == s.account).ok_or_else(|| anyhow!("No Aside profile named {}.", s.account))?;
                open_session(&account.home_path(), &s.id)
            }
            other => anyhow::bail!("Unknown action {other:?}"),
        }
    }

    fn app_bundle(&self, action: &str) -> Option<&'static str> {
        (action == "aside").then_some(APP_BUNDLE_ID)
    }

    fn routes(&self, _account: &AccountCfg, _session: &Session) -> Vec<crate::send::Route> {
        vec![send::AsideOwn.into()]
    }

    fn steers(&self, _ctx: &Ctx, session: &Session) -> bool {
        !is_retained(&session.key)
    }

    fn interrupts(&self, _ctx: &Ctx, session: &Session) -> bool {
        !is_retained(&session.key)
    }

    fn interrupt(&self, ctx: &Ctx, session: &Session) -> Result<String> {
        send::interrupt(ctx.account, session)
    }

    fn archive(&self, account: &AccountCfg, id: &str, archived: bool) -> Result<Option<String>> {
        send::archive(account, id, archived)
    }

    fn has_own_archive(&self) -> bool {
        true
    }

    fn records_tokens(&self) -> bool {
        true
    }

    fn token_files(&self, account: &AccountCfg) -> Vec<crate::ledger::TokenFile> {
        ledger::token_files(account)
    }

    fn token_use(&self, line: &[u8], state: &mut crate::ledger::TokenState) -> Option<crate::ledger::TokenUse> {
        ledger::token_use(line, state)
    }

    fn search_files(&self, account: &AccountCfg, since: i64) -> Vec<(PathBuf, String, i64)> {
        let Ok(entries) = std::fs::read_dir(account.home_path().join("sessions")) else { return Vec::new() };
        let mut out = Vec::new();
        for e in entries.flatten() {
            let path = e.path().join("messages.jsonl");
            let Some(id) = transcript::id_from_path(&path) else { continue };
            if let Some(at) = mtime_ms(&path).filter(|at| *at >= since) {
                out.push((path, Session::key_for(Harness::Aside, &account.name, &id), at));
            }
        }
        out
    }

    fn prose(&self, raw: &[u8]) -> Option<(i64, bool, String)> {
        transcript::prose(raw)
    }

    fn session_cwds(&self, dir: &Path, since: i64) -> Vec<String> {
        db::read_sessions(dir, since, &HashSet::new()).into_iter().map(|r| r.cwd).filter(|c| !c.is_empty()).collect()
    }

    fn reader(&self, _wake: Wake) -> Box<dyn crate::harness::Reader> {
        Box::new(Reader::new())
    }
}

impl crate::harness::Base for Aside {
    fn harness(&self) -> Harness {
        Harness::Aside
    }
}

impl crate::harness::Conversation for Aside {}
impl crate::harness::Approvals for Aside {}
impl crate::harness::Sending for Aside {}
impl crate::harness::Resuming for Aside {}
impl crate::harness::Switching for Aside {}
impl crate::harness::Stopping for Aside {}
impl crate::harness::Processes for Aside {}
impl crate::harness::Permissions for Aside {}
impl crate::harness::Forks for Aside {}
impl crate::harness::Sides for Aside {}
impl crate::harness::Renaming for Aside {}
impl crate::harness::Archiving for Aside {}
impl crate::harness::Schedules for Aside {}
impl crate::harness::Starting for Aside {}
impl crate::harness::Models for Aside {}
impl crate::harness::Accounts for Aside {}
impl crate::harness::Limits for Aside {}
impl crate::harness::Training for Aside {}
impl crate::harness::Skills for Aside {}
impl crate::harness::Installing for Aside {}
impl crate::harness::Search for Aside {}
impl crate::harness::Ledger for Aside {}

impl crate::harness::Links for Aside {
    /// Aside sessions other agents start by running `aside` (child.rs).
    fn child_needles(&self) -> &'static [&'static str] {
        &child::NEEDLES
    }

    fn children_in(&self, line: &str) -> Vec<String> {
        child::extract_ids(line)
    }

    fn link_children(&self, sessions: &mut [Session], accounts: &[AccountCfg], ps: &[crate::procs::PsLine], links: &HashMap<String, Vec<String>>, seen: &crate::state::SeenState, cache: &Mutex<HashMap<String, String>>) {
        child::link(sessions, accounts, ps, links, seen, cache);
    }
}

impl crate::harness::Chrome for Aside {}

/// A completed ephemeral CLI session kept in memory briefly after Aside purges it from `state.db`.
#[derive(Debug, Clone)]
struct Retained {
    row: db::SessionRow,
    vanished_at: i64,
}

/// Aside's sessions for the board (`harness::Reader`): `state.db` rows per account, enriched with
/// the latest tool call from `messages.jsonl` when a session is running, plus a 10-minute
/// in-memory summary of recently purged ephemeral CLI sessions.
pub struct Reader {
    sessions: HashMap<String, Vec<db::SessionRow>>,
    retained: HashMap<String, Vec<Retained>>,
    live_turns: HashMap<String, Vec<db::TurnRow>>,
    daemon_alive: bool,
    marks: DatabaseMarks,
}

impl Reader {
    fn new() -> Reader {
        Reader { sessions: HashMap::new(), retained: HashMap::new(), live_turns: HashMap::new(), daemon_alive: false, marks: DatabaseMarks::default() }
    }

    fn read_account(&mut self, a: &AccountCfg, look: &Look) -> Vec<db::SessionRow> {
        let (rows, turns) = read_account_rows(a, look.since, &look.seen.pinned_ids("aside", &a.name));
        for (key, t) in turns {
            self.live_turns.insert(key, t);
        }
        rows
    }

    fn fallback_turns(row: &db::SessionRow) -> Vec<db::TurnRow> {
        let Some(prompt) = row.first_prompt.clone().or_else(|| row.last_prompt.clone()) else { return Vec::new() };
        vec![db::TurnRow {
            id: 1,
            user_message: prompt,
            final_assistant_message: row.last_text_tail.clone().or_else(|| row.last_text.clone()),
            started_at: row.last_prompt_at.unwrap_or(row.created_at),
            finished_at: row.last_finished_at.or(Some(row.updated_at)),
            aborted_at: row.last_aborted_at,
            abort_reason: row.last_abort_reason.clone(),
        }]
    }

    fn retain_purged(&mut self, account: &str, prev: Vec<db::SessionRow>, fresh: &[db::SessionRow], since: i64, now: i64) {
        let live_ids: HashSet<&str> = fresh.iter().map(|r| r.id.as_str()).collect();
        if !live_ids.is_empty() {
            let mut store = retained_turns_store().lock().unwrap_or_else(|e| e.into_inner());
            for id in &live_ids {
                store.remove(&Session::key_for(Harness::Aside, account, id));
            }
        }
        let kept = self.retained.entry(account.to_string()).or_default();
        kept.retain(|r| !live_ids.contains(r.row.id.as_str()) && now - r.vanished_at < EPHEMERAL_KEEP_MS);
        for mut row in prev {
            let key = Session::key_for(Harness::Aside, account, &row.id);
            if live_ids.contains(row.id.as_str()) {
                continue;
            }
            let cached_turns = self.live_turns.remove(&key);
            let has_turns = row.has_turns() || cached_turns.as_ref().is_some_and(|t| !t.is_empty());
            if !row.ephemeral || !has_turns || row.archived_at.is_some() || row.updated_at < since || kept.iter().any(|k| k.row.id == row.id) {
                continue;
            }
            row.status = "idle".to_string();
            row.suspension = None;
            row.last_tool = None;
            row.last_finished_at = row.last_finished_at.or(Some(now));
            row.updated_at = row.updated_at.max(now);
            let turns = cached_turns.unwrap_or_else(|| Self::fallback_turns(&row));
            keep_retained_turns(key, turns, now);
            kept.push(Retained { row, vanished_at: now });
        }
        prune_retained_turns(now);
    }

    fn prune_retained(&mut self, now: i64) -> bool {
        let mut changed = false;
        for list in self.retained.values_mut() {
            let before = list.len();
            list.retain(|r| now - r.vanished_at < EPHEMERAL_KEEP_MS);
            changed |= list.len() != before;
        }
        if changed {
            prune_retained_turns(now);
        }
        changed
    }

    fn reread(&mut self, a: &AccountCfg, look: &Look) -> bool {
        let rows = self.read_account(a, look);
        let prev = self.sessions.remove(&a.name).unwrap_or_default();
        let before: HashSet<&str> = prev.iter().map(|r| r.id.as_str()).collect();
        let added = rows.iter().any(|r| !before.contains(r.id.as_str()));
        self.retain_purged(&a.name, prev, &rows, look.since, look.now);
        self.sessions.insert(a.name.clone(), rows);
        added
    }
}

/// Reads one Aside account's sessions and ephemeral live turns without mutating `Reader`.
fn read_account_rows(a: &AccountCfg, since: i64, pinned: &HashSet<String>) -> (Vec<db::SessionRow>, Vec<(String, Vec<db::TurnRow>)>) {
    let home = a.home_path();
    let mut rows = db::read_sessions(&home, since, pinned);
    let mut live_turns = Vec::new();
    for r in &mut rows {
        if r.status == "running" {
            r.last_tool = transcript::find(&home, &r.id).and_then(|p| transcript::last_tool(&p));
        }
        if r.ephemeral {
            let key = Session::key_for(Harness::Aside, &a.name, &r.id);
            let turns = db::read_turns(&home, &r.id);
            if !turns.is_empty() {
                live_turns.push((key, turns));
            }
        }
    }
    (rows, live_turns)
}

impl crate::harness::Reader for Reader {
    fn harness(&self) -> Harness {
        Harness::Aside
    }

    fn scan(&mut self, accounts: &[AccountCfg], look: &Look) {
        crate::harness::ScanPool::run(crate::harness::scan_threads(), |pool| {
            let _ = self.scan_in(accounts, look, pool);
        });
    }

    fn scan_in(&mut self, accounts: &[AccountCfg], look: &Look, pool: &crate::harness::ScanPool<'_, '_>) -> Vec<String> {
        self.sessions.clear();
        self.retained.clear();
        self.live_turns.clear();
        let mut failed = Vec::new();
        if !accounts.is_empty() {
            let jobs: Vec<_> = accounts.iter().map(|a| (a.clone(), look.since, look.seen.pinned_ids("aside", &a.name))).collect();
            let results = pool.map(jobs, |(a, since, pinned)| {
                let (rows, turns) = read_account_rows(&a, since, &pinned);
                (a.name, rows, turns)
            });
            for (slot, result) in results.into_iter().enumerate() {
                match result {
                    Some((name, rows, turns)) => {
                        for (key, t) in turns {
                            self.live_turns.insert(key, t);
                        }
                        self.sessions.insert(name, rows);
                    }
                    None => failed.push(format!("aside account {}", accounts[slot].name)),
                }
            }
        }
        self.daemon_alive = !accounts.is_empty() && daemon_running(look.ps.all());
        failed
    }

    fn needs_processes(&self) -> bool {
        true
    }

    fn watch(&self, account: &AccountCfg) -> Vec<(PathBuf, bool)> {
        let dir = account.home_path();
        vec![(dir.clone(), false), (dir.join("sessions"), true)]
    }

    fn owns(&self, account: &AccountCfg, path: &Path) -> bool {
        path.starts_with(account.home_path())
    }

    fn apply(&mut self, account: &AccountCfg, paths: &[PathBuf], look: &Look) -> Applied {
        let home = account.home_path();
        let touched = paths.iter().any(|p| {
            (p.parent() == Some(home.as_path()) && file_name(p).contains("state.db"))
                || (p.starts_with(home.join("sessions")) && file_name(p) == "messages.jsonl")
        });
        if !touched {
            return Applied::default();
        }
        Applied { dirty: true, added: self.reread(account, look), ..Applied::default() }
    }

    fn tick(&mut self, _accounts: &[AccountCfg], look: &Look) -> Applied {
        Applied { dirty: self.prune_retained(look.now), ..Applied::default() }
    }

    fn processes(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        if accounts.is_empty() {
            return Applied::default();
        }
        let alive = daemon_running(look.ps.all());
        let dirty = alive != self.daemon_alive;
        self.daemon_alive = alive;
        Applied { dirty, ..Applied::default() }
    }

    fn glance(&mut self, accounts: &[AccountCfg], look: &Look) -> Applied {
        let mut out = Applied { dirty: self.prune_retained(look.now), ..Applied::default() };
        for a in accounts {
            if self.marks.changed(&a.name, &a.home_path().join("state.db")) {
                out.added |= self.reread(a, look);
                out.dirty = true;
            }
        }
        out
    }

    fn archives_changed(&mut self, accounts: &[AccountCfg], look: &Look) {
        for a in accounts {
            self.reread(a, look);
        }
    }

    fn sessions(&self, account: &AccountCfg, look: &Look) -> Vec<Session> {
        let live = self.sessions.get(&account.name).map(Vec::as_slice).unwrap_or(&[]);
        let live_ids: HashSet<&str> = live.iter().map(|r| r.id.as_str()).collect();
        let kept = self
            .retained
            .get(&account.name)
            .into_iter()
            .flatten()
            .filter(|r| !live_ids.contains(r.row.id.as_str()) && look.now - r.vanished_at < EPHEMERAL_KEEP_MS)
            .map(|r| &r.row);
        let archived = look.seen.archived_only_here_lookup(Harness::Aside.config(), &account.name);
        live.iter()
            .chain(kept)
            .filter_map(|r| {
                let key = Session::key_for(Harness::Aside, &account.name, &r.id);
                let mut s = session::aside_session(account, r, self.daemon_alive, look.seen.seen_at(&key), look.now)?;
                s.archived |= archived.archived_only_here(&key, s.last_activity);
                Some(s)
            })
            .collect()
    }

    fn cwds(&self) -> Vec<String> {
        self.sessions
            .values()
            .flatten()
            .chain(self.retained.values().flatten().map(|r| &r.row))
            .map(|r| r.cwd.clone())
            .filter(|c| !c.is_empty())
            .collect()
    }

    fn logs(&self) -> Vec<(PathBuf, String)> {
        let mut out = Vec::new();
        let Ok(cfg) = crate::config::current() else { return out };
        for a in crate::harness::accounts_of(&cfg, Harness::Aside) {
            let dir = a.home_path();
            if let Some(rows) = self.sessions.get(&a.name) {
                for r in rows {
                    if let Some(p) = transcript::find(&dir, &r.id) {
                        out.push((p, Session::key_for(Harness::Aside, &a.name, &r.id)));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::stage::{play, Sent, Setup};

    #[test]
    fn open_session_raises_bound_window_and_falls_back_to_profile() {
        let dir = crate::fixtures::scratch("aside-open");
        let root = dir.join(".aside");
        let acct = root.join("u").join("0");
        std::fs::create_dir_all(&acct).unwrap();
        std::fs::write(
            root.join("accounts.json"),
            r#"{"accounts":[{"id":0,"name":"gordon","authStatus":"active","hasSession":true,"profileBindings":[{"profileId":"p0","profilePath":"/Users/me/Library/Application Support/Aside/Default"}]}]}"#,
        )
        .unwrap();
        let conn = rusqlite::Connection::open(acct.join("state.db")).unwrap();
        conn.execute_batch(
            "CREATE TABLE sessions (id TEXT PRIMARY KEY, browser_binding TEXT, active_tab_target_id TEXT);
             CREATE TABLE session_tabs (id TEXT PRIMARY KEY, session_id TEXT, target_id TEXT, url TEXT);
             INSERT INTO sessions VALUES ('s1', '{\"profileId\":\"p0\",\"windowId\":1806223978,\"anchorTargetId\":\"T1\"}', 'T1');
             INSERT INTO session_tabs VALUES ('row1', 's1', 'T1', 'https://example.com');",
        )
        .unwrap();
        drop(conn);

        // When AppleScript finds the window, nothing else is launched.
        let hit = play(Setup::default(), |s: &Sent| if s.what.starts_with("script#") { Ok("ok\n".into()) } else { Ok(String::new()) }, {
            let acct = acct.clone();
            move || open_session(&acct, "s1")
        });
        hit.got.unwrap();
        assert_eq!(hit.log.len(), 1);
        assert!(hit.log[0].starts_with("script#"));
        assert!(hit.log[0].contains("1806223978"));
        assert!(hit.log[0].contains("https://example.com"));

        // When the window is gone, falls back to launching Aside in the bound Chromium profile.
        let miss = play(Setup::default(), |_: &Sent| Ok(String::new()), {
            let acct = acct.clone();
            move || open_session(&acct, "s1")
        });
        miss.got.unwrap();
        assert_eq!(miss.log.len(), 2);
        assert!(miss.log[1].contains(APP_BUNDLE_ID));
        assert!(miss.log[1].contains("--profile-directory=Default"));
    }

    #[test]
    fn extra_dirs_discovers_active_secondary_accounts() {
        let dir = crate::fixtures::scratch("aside-accounts");
        let root = dir.join(".aside");
        std::fs::create_dir_all(root.join("u/0")).unwrap();
        std::fs::create_dir_all(root.join("u/1")).unwrap();
        std::fs::create_dir_all(root.join("u/2")).unwrap();
        std::fs::write(
            root.join("accounts.json"),
            r#"{"accounts":[
                {"id":0,"name":"gordon","email":"g@work.example","authStatus":"active","hasSession":true},
                {"id":1,"name":"Personal","email":"g@home.example","authStatus":"active","hasSession":true},
                {"id":2,"name":"Local Account","authStatus":"active","hasSession":false}
            ]}"#,
        )
        .unwrap();
        let extra = extra_account_dirs(&dir);
        assert_eq!(extra, vec![(root.join("u/1"), Some("aside-personal".into()))]);
    }

    #[test]
    fn retains_purged_ephemeral_sessions_in_memory_for_ten_minutes() {
        let dir = crate::fixtures::scratch("aside-ephemeral");
        let conn = rusqlite::Connection::open(dir.join("state.db")).unwrap();
        conn.execute_batch(db::SCHEMA).unwrap();
        conn.execute_batch(
            "INSERT INTO sessions VALUES (
                'eph1234567890ab1', NULL, NULL, NULL, 'Check Stripe', '{\"type\":\"user\",\"source\":\"cli\"}', 'running',
                '{}', 'guard', '{}', '[]', '/Users/me/.aside/u/0', NULL, '{}', NULL, NULL,
                0, 1, 1796086600, NULL, 1796086590, 1796086605
             );
             INSERT INTO session_turns (session_id, user_message, final_assistant_message, started_at, finished_at)
             VALUES ('eph1234567890ab1', 'Check Stripe charges', 'No failed charges.', 1796086590, 1796086605);
             INSERT INTO sessions VALUES (
                'emptyrepl0000001', NULL, NULL, NULL, 'Quick REPL', '{\"type\":\"user\",\"source\":\"cli\"}', 'idle',
                '{}', 'guard', '{\"usedTokens\":0,\"totalTokens\":200000}', '[]', '/Users/me/.aside/u/0', NULL, '{}', NULL, NULL,
                0, 1, NULL, NULL, 1796086590, 1796086592
             );",
        )
        .unwrap();

        let acct = AccountCfg {
            name: "aside".into(),
            harness: "aside".into(),
            home: dir.to_string_lossy().into_owned(),
            command: Some("aside".into()),
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        };
        let seen = crate::state::SeenState::default();
        let now = 1_796_086_610_000_i64;
        let look = |t: i64| Look { seen: &seen, since: now - 3_600_000, now: t, ps: crate::procs::Listing::default() };

        let mut reader = Reader::new();
        crate::harness::Reader::scan(&mut reader, std::slice::from_ref(&acct), &look(now));
        let listed = crate::harness::Reader::sessions(&reader, &acct, &look(now));
        assert_eq!(listed.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["eph1234567890ab1"]);

        // Aside purges both ephemeral rows from state.db: the prompted session is retained while
        // the zero-turn row (even with `usedTokens: 0, totalTokens: 200000`) is dropped.
        conn.execute("DELETE FROM sessions WHERE id IN ('eph1234567890ab1', 'emptyrepl0000001')", []).unwrap();
        drop(conn);

        let purged_at = now + 5_000;
        reader.reread(&acct, &look(purged_at));
        let kept = crate::harness::Reader::sessions(&reader, &acct, &look(purged_at + EPHEMERAL_KEEP_MS - 1_000));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, "eph1234567890ab1");
        assert!(!kept[0].live, "purged ephemeral session is no longer running");
        // Transcript still readable from retained turns cache.
        let page = transcript::page(&dir, &kept[0].key, &kept[0].id, None, 20).unwrap();
        assert_eq!(page.items.len(), 2);
        assert_eq!(page.items[0].text, "Check Stripe charges");
        assert_eq!(page.items[1].text, "No failed charges.");

        // After 10 minutes, tick prunes it.
        let expired = purged_at + EPHEMERAL_KEEP_MS;
        assert!(crate::harness::Reader::tick(&mut reader, std::slice::from_ref(&acct), &look(expired)).dirty);
        assert!(crate::harness::Reader::sessions(&reader, &acct, &look(expired)).is_empty());
    }

    #[test]
    fn configured_accounts_reads_active_profiles_respects_exclude_and_dedupes() {
        let dir = crate::fixtures::scratch("aside-configured");
        let root = dir.join(".aside");
        std::fs::create_dir_all(root.join("u/0")).unwrap();
        std::fs::create_dir_all(root.join("u/1")).unwrap();
        std::fs::create_dir_all(root.join("u/2")).unwrap();
        // Real accounts.json omits `hasSession` on active cloud accounts; Local Account has no email.
        std::fs::write(
            root.join("accounts.json"),
            r#"{"accounts":[
                {"id":0,"name":"gordon","email":"g@work.example","authStatus":"active","mode":"cloud"},
                {"id":1,"name":"Personal","email":"g@home.example","authStatus":"active","mode":"cloud"},
                {"id":2,"name":"Local Account","authStatus":"active","mode":"local"}
            ]}"#,
        )
        .unwrap();

        let cfg = crate::config::AsideCfg::default();
        let accts = configured_accounts_in(&dir, &cfg, &[]);
        assert_eq!(accts.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["aside", "aside-personal"]);

        // Excluding profile 1 leaves only u/0.
        let excl = crate::config::AsideCfg { exclude: vec![1], ..cfg.clone() };
        let only_work = configured_accounts_in(&dir, &excl, &[]);
        assert_eq!(only_work.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["aside"]);

        // Disabled yields nothing.
        let off = crate::config::AsideCfg { enabled: false, ..cfg.clone() };
        assert!(configured_accounts_in(&dir, &off, &[]).is_empty());

        // Legacy [[accounts]] entry for u/0 is deduplicated rather than double-read.
        let legacy = vec![AccountCfg {
            name: "my-aside".into(),
            harness: "aside".into(),
            home: root.join("u/0").to_string_lossy().into_owned(),
            command: None,
            start: None,
            acp: None,
            monthly: None,
            per_token: false,
            usage_cap: None,
            disabled: false,
            chrome_profile: None,
            effort: None,
        }];
        let deduped = configured_accounts_in(&dir, &cfg, &legacy);
        assert_eq!(deduped.iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), vec!["aside-personal"]);
    }
}
