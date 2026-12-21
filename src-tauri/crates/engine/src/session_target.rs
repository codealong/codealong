//! A configured local app (`[apps.session_target]` in config.toml): handing off a new session
//! from the quick panel or `codealong start --in <target>`, discovering which native harness
//! sessions that app owns (`action: "sessions"`), and bringing the app forward to one of them
//! (`action: "open"`).
//!
//! Every request is a single line of UTF-8 JSON on the app's Unix socket, answered with a single
//! line of JSON (`{"ok":true,…}` or `{"ok":false,"error":"…"}`). Only accounts listed under
//! `[apps.session_target] accounts` can be handed off or claimed by that app.

use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{config, model, os::sock::UnixStream, start, store, util};

/// Any extra fields the receiving app returned alongside `ok: true` (its own receipt, never a
/// Codealong session key).
pub type Receipt = Map<String, Value>;

/// How often Codealong polls `[apps.session_target]`'s socket for hosted sessions while the app
/// answers `action: "sessions"`.
const POLL_OK: Duration = Duration::from_secs(5);
/// Backoff when the socket is closed (app not open) or doesn't answer `action: "sessions"` yet.
/// A socket appearing or changing its modification time resets this immediately.
const POLL_RETRY: Duration = Duration::from_secs(30);
/// Upper bound on a single `action: "sessions"` reply line (512 KiB).
const MAX_SESSIONS_BYTES: u64 = 512 * 1024;
/// Upper bound on a launch or `action: "open"` reply line (8 KiB).
const MAX_SMALL_REPLY_BYTES: u64 = 8192;

#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AppStart {
    target: String,
    lane_id: String,
    account: String,
    model: Option<String>,
    effort: Option<String>,
    prompt: String,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Launch<'a> {
    pub version: u8,
    pub cwd: &'a str,
    pub account: &'a str,
    pub harness: &'a str,
    pub model: Option<&'a str>,
    pub effort: Option<&'a str>,
    pub prompt: &'a str,
}

/// What the target app remembers for one native harness session it owns.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HostedEntry {
    /// Opaque app-side conversation identifier passed back to `action: "open"`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Whether `action: "open"` can open this conversation in the app.
    #[serde(default)]
    pub openable: bool,
    /// Whether the app currently has an active harness session open for it. Never persisted to
    /// disk: a loaded cache treats sessions as not live until a live poll says otherwise.
    #[serde(skip)]
    pub live: bool,
}

/// A native session reported in a `[apps.session_target]` handoff receipt, sent to the server
/// (`calls::note_hosted_session`) so the server owns the hosted-session registry and cache file.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "ts-bindings", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct HostedReceipt {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default)]
    pub openable: bool,
}

/// What the engine overlays onto a session owned by `[apps.session_target]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedInfo {
    pub app: model::SessionHostApp,
    pub live: bool,
}

/// Result of one background poll of `[apps.session_target]`'s `action: "sessions"`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PollResult {
    pub socket: String,
    pub outcome: PollOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollOutcome {
    /// Socket answered `ok: true` with the authoritative list of hosted sessions.
    Sessions(BTreeMap<String, HostedEntry>),
    /// Socket couldn't be reached (the app isn't open). Previously cached entries stay valid.
    Unavailable,
    /// Socket answered `ok: false` or an unreadable reply (e.g. app doesn't implement `sessions`).
    Unsupported,
}

#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct HostedStore {
    #[serde(default)]
    socket: String,
    #[serde(default)]
    sessions: BTreeMap<String, HostedEntry>,
}

#[derive(Default)]
struct Registry {
    loaded: bool,
    unreadable: bool,
    by_socket: HashMap<String, BTreeMap<String, HostedEntry>>,
}

static HOSTED: OnceLock<RwLock<Registry>> = OnceLock::new();

fn registry() -> &'static RwLock<Registry> {
    HOSTED.get_or_init(|| RwLock::new(Registry::default()))
}

fn cache_path() -> PathBuf {
    config::support_dir().join("session-target-hosted.json")
}

/// Stable CLI slug for a configured target's name: lowercase ASCII letters and digits joined by `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}

/// Whether `--in <given>` names `target`, by its configured name (any case) or its slug.
pub fn matches(target: &config::SessionTargetCfg, given: &str) -> bool {
    let g = given.trim();
    let name = target.name.trim();
    if g.is_empty() || name.is_empty() {
        return false;
    }
    if g.eq_ignore_ascii_case(name) {
        return true;
    }
    let s = slug(name);
    !s.is_empty() && g.eq_ignore_ascii_case(&s)
}

/// Validates the target config, account, prompt, model and effort at send time and builds the v1
/// handoff request for `cwd`. Used by both the quick panel and `codealong start --in <target>`.
pub fn prepare_folder<'a>(
    cfg: &'a config::Config,
    target_name: &str,
    account_name: &str,
    cwd: &'a str,
    model: Option<&'a str>,
    effort: Option<&'a str>,
    prompt: &'a str,
) -> Result<(&'a config::SessionTargetCfg, Launch<'a>), String> {
    let target = cfg
        .apps
        .session_target
        .as_ref()
        .filter(|t| t.name == target_name && t.accounts.iter().any(|a| a == account_name))
        .ok_or("That app or account is no longer available.")?;
    target.check(&cfg.accounts)?;
    let account = cfg.accounts.iter().find(|a| a.name == account_name).ok_or("Choose an account again.")?;
    account.ensure_on().map_err(util::words)?;
    if prompt.trim().is_empty() {
        return Err("Write a first prompt.".into());
    }
    let (model, effort) = start::app_tuning(cfg, account, model, effort).map_err(util::words)?;
    Ok((
        target,
        Launch {
            version: 1,
            cwd,
            account: &account.name,
            harness: &account.harness,
            model,
            effort,
            prompt,
        },
    ))
}

fn prepare<'a>(cfg: &'a config::Config, request: &'a AppStart, cwd: &'a str) -> Result<(&'a config::SessionTargetCfg, Launch<'a>), String> {
    prepare_folder(cfg, &request.target, &request.account, cwd, request.model.as_deref(), request.effort.as_deref(), &request.prompt)
}

pub fn send(board: &model::Board, request: AppStart) -> Result<(), String> {
    send_with_receipt(board, request).map(|_| ())
}

/// Sends a validated v1 handoff request from the quick panel and returns any hosted session the
/// app reported in its receipt so the caller can forward it to the server (`note_hosted_session`).
pub fn send_with_receipt(board: &model::Board, request: AppStart) -> Result<Option<HostedReceipt>, String> {
    let cfg = config::current().map_err(util::words)?;
    let lane = board
        .lanes
        .iter()
        .find(|l| l.id == request.lane_id && l.device.is_none() && !l.starts_chats)
        .ok_or("Choose an existing worktree on this machine.")?;
    let (target, launch) = prepare(&cfg, &request, &lane.path)?;
    let receipt = deliver(target, &launch, |_| ())?;
    Ok(receipt_hosted(&launch, &receipt))
}

/// Connects to `target.socket`, writes the validated v1 `launch` request, calls `on_waiting` with
/// the target's name while waiting for confirmation, and returns the receiving app's receipt.
pub fn deliver(target: &config::SessionTargetCfg, launch: &Launch<'_>, on_waiting: impl FnOnce(&str)) -> Result<Receipt, String> {
    let socket_path = expanded_socket(target);
    let socket = UnixStream::connect(&socket_path)
        .map_err(|_| format!("Open {} on this machine and try again.", target.name))?;
    socket.set_write_timeout(Some(Duration::from_secs(5))).map_err(util::words)?;
    socket.set_read_timeout(Some(Duration::from_secs(180))).map_err(util::words)?;
    handoff_with(socket, launch, || on_waiting(&target.name)).map_err(|why| format!("{}: {why}", target.name))
}

fn expanded_socket(target: &config::SessionTargetCfg) -> PathBuf {
    util::expand(&target.socket)
}

fn clean_token(raw: &str) -> Option<&str> {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(|c| c.is_control()) {
        return None;
    }
    Some(s)
}

fn clean_session_id(raw: &str) -> Option<&str> {
    clean_token(raw).filter(|s| !s.contains('|'))
}

/// Extracts a hosted-session receipt from a v1 launch reply when the receiving app returned a
/// native `sessionId` right away.
pub fn receipt_hosted(launch: &Launch<'_>, receipt: &Receipt) -> Option<HostedReceipt> {
    let sid = receipt.get("sessionId").and_then(Value::as_str).and_then(clean_session_id)?;
    let harness = model::Harness::from_config(launch.harness);
    if harness.config() != launch.harness {
        return None;
    }
    let id = receipt.get("id").and_then(Value::as_str).and_then(clean_token).map(str::to_string);
    let openable = receipt.get("openable").and_then(Value::as_bool).unwrap_or(id.is_some()) && id.is_some();
    Some(HostedReceipt { key: model::Session::key_for(harness, launch.account, sid), id, openable })
}

/// Records a handoff receipt in the server's hosted-session registry after checking that its
/// account and harness match `target.accounts`. Returns true when the registry changed.
pub fn record_receipt(target: &config::SessionTargetCfg, accounts: &[config::AccountCfg], receipt: &HostedReceipt) -> bool {
    let mut parts = receipt.key.splitn(3, ':');
    let (Some(harness), Some(account), Some(sid)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    if clean_session_id(sid).is_none() {
        return false;
    }
    let allowed = accounts
        .iter()
        .any(|a| a.name == account && a.harness == harness && target.accounts.iter().any(|name| name == &a.name));
    if !allowed {
        return false;
    }
    let id = receipt.id.as_deref().and_then(clean_token).map(str::to_string);
    let openable = receipt.openable && id.is_some();
    let entry = HostedEntry { id, openable, live: true };
    let socket = expanded_socket(target).to_string_lossy().into_owned();
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    ensure_loaded_locked(&mut reg);
    let map = reg.by_socket.entry(socket.clone()).or_default();
    if map.get(&receipt.key) == Some(&entry) {
        return false;
    }
    map.insert(receipt.key.clone(), entry);
    save_socket_locked(&reg, &socket);
    true
}

fn handoff_with(mut socket: impl Read + Write, launch: &Launch<'_>, on_waiting: impl FnOnce()) -> Result<Receipt, String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        #[serde(default)]
        error: Option<String>,
        #[serde(flatten)]
        receipt: Receipt,
    }
    let mut line = serde_json::to_vec(launch).map_err(util::words)?;
    line.push(b'\n');
    socket.write_all(&line).map_err(util::words)?;
    socket.flush().map_err(util::words)?;
    on_waiting();
    let mut reply = String::new();
    let unknown = "No confirmation. Check the other app before trying again.";
    BufReader::new(socket.take(MAX_SMALL_REPLY_BYTES)).read_line(&mut reply).map_err(|_| unknown)?;
    if !reply.ends_with('\n') {
        return Err(unknown.into());
    }
    match serde_json::from_str(&reply) {
        Ok(Reply { ok: true, error: None, receipt }) => Ok(receipt),
        Ok(Reply { ok: false, error: Some(why), .. }) if !why.trim().is_empty() => Err(why),
        _ => Err(unknown.into()),
    }
}

#[derive(Serialize)]
struct SessionsRequest {
    version: u8,
    action: &'static str,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSession {
    harness: String,
    account: String,
    session_id: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    openable: Option<bool>,
    #[serde(default)]
    live: bool,
}

#[derive(Deserialize)]
struct SessionsReply {
    ok: bool,
    #[serde(default)]
    sessions: Option<Vec<WireSession>>,
}

#[derive(Serialize)]
struct OpenRequest<'a> {
    version: u8,
    action: &'static str,
    id: &'a str,
}

/// Queries `target.socket` with `{"version":1,"action":"sessions"}` and filters the result to
/// accounts listed under `[apps.session_target] accounts`. Safe to call on a background thread.
pub fn query_sessions(target: &config::SessionTargetCfg, accounts: &[config::AccountCfg]) -> PollResult {
    query_sessions_timeout(target, accounts, Duration::from_secs(3))
}

fn query_sessions_timeout(target: &config::SessionTargetCfg, accounts: &[config::AccountCfg], read_timeout: Duration) -> PollResult {
    let path = expanded_socket(target);
    let socket_key = path.to_string_lossy().into_owned();
    let Ok(socket) = UnixStream::connect(&path) else {
        return PollResult { socket: socket_key, outcome: PollOutcome::Unavailable };
    };
    let _ = socket.set_write_timeout(Some(Duration::from_secs(2)));
    let _ = socket.set_read_timeout(Some(read_timeout));
    let outcome = query_sessions_with(socket, target, accounts);
    PollResult { socket: socket_key, outcome }
}

fn query_sessions_with(mut socket: impl Read + Write, target: &config::SessionTargetCfg, accounts: &[config::AccountCfg]) -> PollOutcome {
    let req = SessionsRequest { version: 1, action: "sessions" };
    let Ok(mut line) = serde_json::to_vec(&req) else {
        return PollOutcome::Unsupported;
    };
    line.push(b'\n');
    if socket.write_all(&line).is_err() || socket.flush().is_err() {
        return PollOutcome::Unavailable;
    }
    let mut reply = String::new();
    if BufReader::new(socket.take(MAX_SESSIONS_BYTES)).read_line(&mut reply).is_err() || !reply.ends_with('\n') {
        return PollOutcome::Unsupported;
    }
    let Ok(SessionsReply { ok: true, sessions: Some(list) }) = serde_json::from_str(&reply) else {
        return PollOutcome::Unsupported;
    };
    PollOutcome::Sessions(filter_sessions(list, target, accounts))
}

/// Accepts only sessions whose `account` is configured for `target`, whose `harness` matches that
/// account's configured harness, and whose ids are well-formed.
fn filter_sessions(list: Vec<WireSession>, target: &config::SessionTargetCfg, accounts: &[config::AccountCfg]) -> BTreeMap<String, HostedEntry> {
    let allowed: HashMap<&str, model::Harness> = accounts
        .iter()
        .filter(|a| target.accounts.iter().any(|name| name == &a.name))
        .filter_map(|a| {
            let h = model::Harness::from_config(&a.harness);
            (h.config() == a.harness).then_some((a.name.as_str(), h))
        })
        .collect();
    let mut out: BTreeMap<String, HostedEntry> = BTreeMap::new();
    for item in list {
        let Some(&harness) = allowed.get(item.account.as_str()) else { continue };
        if item.harness.trim() != harness.config() {
            continue;
        }
        let Some(sid) = clean_session_id(&item.session_id) else { continue };
        let id = item.id.as_deref().and_then(clean_token).map(str::to_string);
        let openable = item.openable.unwrap_or(id.is_some()) && id.is_some();
        let key = model::Session::key_for(harness, &item.account, sid);
        out.entry(key)
            .and_modify(|prev| {
                prev.live |= item.live;
                if openable && !prev.openable {
                    prev.id = id.clone();
                    prev.openable = true;
                } else if prev.id.is_none() {
                    prev.id = id.clone();
                }
            })
            .or_insert(HostedEntry { id, openable, live: item.live });
    }
    out
}

/// Validates `[apps.session_target]` and `s.host_app`, then asks the target app over its socket to
/// bring its window forward to `s`'s conversation.
pub fn open_hosted(cfg: &config::Config, s: &model::Session) -> Result<(), String> {
    let Some(target) = cfg.apps.session_target.as_ref() else {
        return Err("No session target app is configured in config.toml.".into());
    };
    let Some(app) = s.host_app.as_ref() else {
        return Err(format!("That session isn't hosted by {} any more.", target.name));
    };
    if !app.openable {
        return Err(format!("Open “{}” in {}.", s.title, app.name));
    }
    open_session(target, &s.key)
}

/// Asks `target` over its socket to bring its window forward to the conversation for session `key`.
pub fn open_session(target: &config::SessionTargetCfg, key: &str) -> Result<(), String> {
    let path = expanded_socket(target);
    let socket_key = path.to_string_lossy().into_owned();
    let id = {
        let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
        ensure_loaded_locked(&mut reg);
        reg.by_socket
            .get(&socket_key)
            .and_then(|map| map.get(key))
            .filter(|e| e.openable)
            .and_then(|e| e.id.clone())
    };
    let Some(id) = id else {
        return Err(format!("Open that session in {}.", target.name));
    };
    open_id(target, &id)
}

/// Connects to `target.socket` and sends `{"version":1,"action":"open","id":…}`.
pub fn open_id(target: &config::SessionTargetCfg, id: &str) -> Result<(), String> {
    let socket = UnixStream::connect(expanded_socket(target))
        .map_err(|_| format!("Open {} on this machine and try again.", target.name))?;
    socket.set_write_timeout(Some(Duration::from_secs(5))).map_err(util::words)?;
    socket.set_read_timeout(Some(Duration::from_secs(10))).map_err(util::words)?;
    open_with(socket, id).map_err(|why| format!("{}: {why}", target.name))
}

fn open_with(mut socket: impl Read + Write, id: &str) -> Result<(), String> {
    #[derive(Deserialize)]
    struct Reply {
        ok: bool,
        #[serde(default)]
        error: Option<String>,
    }
    let req = OpenRequest { version: 1, action: "open", id };
    let mut line = serde_json::to_vec(&req).map_err(util::words)?;
    line.push(b'\n');
    socket.write_all(&line).map_err(util::words)?;
    socket.flush().map_err(util::words)?;
    let mut reply = String::new();
    let unknown = "Couldn't open that session.";
    BufReader::new(socket.take(MAX_SMALL_REPLY_BYTES)).read_line(&mut reply).map_err(|_| unknown)?;
    if !reply.ends_with('\n') {
        return Err(unknown.into());
    }
    match serde_json::from_str(&reply) {
        Ok(Reply { ok: true, error: None }) => Ok(()),
        Ok(Reply { ok: false, error: Some(why) }) if !why.trim().is_empty() => Err(why),
        _ => Err(unknown.into()),
    }
}

fn load_from(path: &Path) -> Result<Option<HostedStore>, String> {
    store::read(path, "hosted session target cache").map_err(util::words)
}

fn save_to(path: &Path, data: &HostedStore) -> Result<(), String> {
    let bytes = serde_json::to_vec_pretty(data).map_err(util::words)?;
    store::write_private(path, bytes).map_err(util::words)
}

fn ensure_loaded_locked(reg: &mut Registry) {
    if reg.loaded || crate::os::in_tests() {
        reg.loaded = true;
        return;
    }
    reg.loaded = true;
    match load_from(&cache_path()) {
        Ok(Some(data)) if !data.socket.is_empty() => {
            reg.by_socket.insert(data.socket, data.sessions);
        }
        Ok(_) => {}
        Err(why) => {
            reg.unreadable = true;
            eprintln!("Couldn't read session-target-hosted.json: {why}");
        }
    }
}

fn save_socket_locked(reg: &Registry, socket: &str) {
    if crate::os::in_tests() || reg.unreadable {
        return;
    }
    let data = HostedStore {
        socket: socket.to_string(),
        sessions: reg.by_socket.get(socket).cloned().unwrap_or_default(),
    };
    if let Err(why) = save_to(&cache_path(), &data) {
        eprintln!("Couldn't save session-target-hosted.json: {why}");
    }
}

/// Loads the persisted cache into memory once (e.g. on engine startup before the first poll).
pub fn load_cached() {
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    ensure_loaded_locked(&mut reg);
}

/// Queries the target app once synchronously with a short timeout (for `--snapshot` and
/// no-server CLI passes), falling back to the persisted cache if the app is closed.
pub fn refresh_once(cfg: &config::Config) {
    if crate::os::in_tests() {
        return;
    }
    load_cached();
    let Some(target) = cfg.apps.session_target.as_ref() else { return };
    if target.check(&cfg.accounts).is_err() {
        return;
    }
    let result = query_sessions_timeout(target, &cfg.accounts, Duration::from_secs(1));
    let _ = apply_poll_result(&result);
}

/// Drops `live` on every cached hosted session for `socket` while preserving ownership and `id`
/// (called when the target app's socket disappears or refuses connections). Returns true if any
/// session stopped being live.
pub fn clear_live(socket: &str) -> bool {
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    ensure_loaded_locked(&mut reg);
    let Some(map) = reg.by_socket.get_mut(socket) else {
        return false;
    };
    let mut changed = false;
    for entry in map.values_mut() {
        if entry.live {
            entry.live = false;
            changed = true;
        }
    }
    changed
}

/// Applies a poll result to the server's in-memory registry and on-disk cache. Returns true if
/// the hosted session map (including any session's `live` flag) changed.
pub fn apply_poll_result(result: &PollResult) -> bool {
    let PollOutcome::Sessions(entries) = &result.outcome else {
        return clear_live(&result.socket);
    };
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    ensure_loaded_locked(&mut reg);
    if reg.by_socket.get(&result.socket) == Some(entries) {
        return false;
    }
    reg.by_socket.insert(result.socket.clone(), entries.clone());
    save_socket_locked(&reg, &result.socket);
    true
}

/// The currently known sessions owned by `cfg.apps.session_target`, filtered to accounts still
/// configured for that target and matching its socket path.
pub fn hosted_for(cfg: &config::Config) -> HashMap<String, HostedInfo> {
    let Some(target) = cfg.apps.session_target.as_ref() else {
        return HashMap::new();
    };
    if target.name.trim().is_empty() || target.socket.trim().is_empty() {
        return HashMap::new();
    }
    let socket = expanded_socket(target).to_string_lossy().into_owned();
    let mut reg = registry().write().unwrap_or_else(|e| e.into_inner());
    ensure_loaded_locked(&mut reg);
    let Some(entries) = reg.by_socket.get(&socket) else {
        return HashMap::new();
    };
    hosted_from_entries(entries, target, &cfg.accounts)
}

fn hosted_from_entries(entries: &BTreeMap<String, HostedEntry>, target: &config::SessionTargetCfg, accounts: &[config::AccountCfg]) -> HashMap<String, HostedInfo> {
    let allowed: HashMap<&str, &str> = accounts
        .iter()
        .filter(|a| target.accounts.iter().any(|name| name == &a.name))
        .map(|a| (a.name.as_str(), a.harness.as_str()))
        .collect();
    let mut out = HashMap::new();
    for (key, entry) in entries {
        let mut parts = key.splitn(3, ':');
        let (Some(harness), Some(account), Some(id)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if id.is_empty() || allowed.get(account) != Some(&harness) {
            continue;
        }
        out.insert(
            key.clone(),
            HostedInfo {
                app: model::SessionHostApp { name: target.name.clone(), openable: entry.openable && entry.id.is_some() },
                live: entry.live,
            },
        );
    }
    out
}

/// Existence and mtime of the target socket, so a newly opened or restarted target app triggers an
/// immediate poll without waiting out backoff.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SocketStamp(Option<SystemTime>);

fn socket_stamp(path: &Path) -> SocketStamp {
    SocketStamp(std::fs::metadata(path).ok().and_then(|m| m.modified().ok()))
}

/// What the engine's tick should do for `[apps.session_target]` (`TargetPoll::due`).
#[derive(Debug, Clone, PartialEq)]
pub enum PollAction {
    None,
    /// Socket file doesn't exist: clear any cached `live` flags without spawning a worker.
    SocketMissing(String),
    /// Socket exists and a poll is due: query `action: "sessions"` on a background thread.
    Query(config::SessionTargetCfg, Vec<config::AccountCfg>),
}

/// Polls `[apps.session_target]`'s socket on a schedule (`Engine::read_target_sessions`),
/// backing off while the app is closed or doesn't implement `action: "sessions"` yet.
#[derive(Default)]
pub struct TargetPoll {
    inflight: bool,
    last_at: Option<Instant>,
    last_socket: Option<String>,
    last_stamp: Option<SocketStamp>,
    last_ok: bool,
}

impl TargetPoll {
    /// Returns what the engine should do on this tick for `[apps.session_target]`.
    pub fn due(&mut self, cfg: &config::Config, now: Instant) -> PollAction {
        let Some(target) = cfg.apps.session_target.as_ref() else {
            return self.due_with(cfg, now, SocketStamp(None));
        };
        let stamp = socket_stamp(&expanded_socket(target));
        self.due_with(cfg, now, stamp)
    }

    fn due_with(&mut self, cfg: &config::Config, now: Instant, stamp: SocketStamp) -> PollAction {
        let Some(target) = cfg.apps.session_target.as_ref() else {
            self.last_socket = None;
            self.last_stamp = None;
            self.last_at = None;
            self.last_ok = false;
            return PollAction::None;
        };
        if self.inflight || target.check(&cfg.accounts).is_err() {
            return PollAction::None;
        }
        let socket = expanded_socket(target).to_string_lossy().into_owned();
        let socket_changed = self.last_socket.as_deref() != Some(socket.as_str());
        let appeared = !socket_changed && stamp.0.is_some() && self.last_stamp != Some(stamp);
        let vanished = !socket_changed && stamp.0.is_none() && self.last_stamp.is_some_and(|s| s.0.is_some());
        let interval = if self.last_ok { POLL_OK } else { POLL_RETRY };
        let elapsed = self.last_at.is_none_or(|t| now.saturating_duration_since(t) >= interval);
        if !socket_changed && !appeared && !vanished && !elapsed {
            return PollAction::None;
        }
        // When the socket file doesn't exist, skip spawning a worker and clear cached `live` flags.
        if stamp.0.is_none() {
            self.last_socket = Some(socket.clone());
            self.last_stamp = Some(stamp);
            self.last_at = Some(now);
            self.last_ok = false;
            return PollAction::SocketMissing(socket);
        }
        self.inflight = true;
        self.last_socket = Some(socket);
        self.last_stamp = Some(stamp);
        PollAction::Query(target.clone(), cfg.accounts.clone())
    }

    /// Completes an in-flight poll. Returns true when the hosted session set or any `live` state changed.
    pub fn on_read(&mut self, result: Option<PollResult>, now: Instant) -> bool {
        self.on_read_with(result, now, apply_poll_result)
    }

    fn on_read_with(&mut self, result: Option<PollResult>, now: Instant, apply: impl FnOnce(&PollResult) -> bool) -> bool {
        self.inflight = false;
        self.last_at = Some(now);
        let Some(result) = result else {
            self.last_ok = false;
            return false;
        };
        self.last_ok = matches!(result.outcome, PollOutcome::Sessions(_));
        apply(&result)
    }

    /// Forces an immediate poll on the next tick (e.g. after `[apps.session_target]` changed).
    pub fn reset(&mut self) {
        self.last_at = None;
        self.last_stamp = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_and_matching_accept_name_or_hyphenated_slug_in_any_case() {
        assert_eq!(slug("Atlas Desktop"), "atlas-desktop");
        assert_eq!(slug("  Kestrel  "), "kestrel");
        assert_eq!(slug("Northwind / App 2"), "northwind-app-2");
        assert_eq!(slug("   "), "");

        let cfg = config::SessionTargetCfg {
            name: "Atlas Desktop".into(),
            socket: "~/.atlas/start.sock".into(),
            accounts: vec!["work".into()],
        };
        for good in ["Atlas Desktop", "atlas desktop", "atlas-desktop", "ATLAS-DESKTOP", " atlas-desktop "] {
            assert!(matches(&cfg, good), "{good:?}");
        }
        for bad in ["", "  ", "atlas", "kestrel", "desktop"] {
            assert!(!matches(&cfg, bad), "{bad:?}");
        }
        let empty = config::SessionTargetCfg { name: "  ".into(), ..cfg };
        assert!(!matches(&empty, ""));
        assert!(!matches(&empty, "  "));
    }

    #[test]
    fn a_direct_edit_is_checked_at_handoff_and_model_settings_follow_the_account() {
        let mut cfg = config::load_text(r#"
            [apps.session_target]
            name = "Atlas"
            socket = "relative.sock"
            accounts = ["work"]
            [harnesses.claude]
            effort = "medium"
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
            effort = "high"
        "#).unwrap();
        let mut request = AppStart {
            target: "Atlas".into(), lane_id: "atlas".into(), account: "work".into(),
            model: None, effort: None, prompt: "Check the filters".into(),
        };
        assert!(prepare(&cfg, &request, "atlas").err().unwrap().contains("absolute"));
        cfg.apps.session_target.as_mut().unwrap().socket = "~/.atlas/start.sock".into();
        cfg.accounts[0].disabled = true;
        assert!(prepare(&cfg, &request, "atlas").err().unwrap().contains("turned off"));
        cfg.accounts[0].disabled = false;
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("high"));
        cfg.accounts[0].effort = None;
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("medium"));
        request.effort = Some("low".into());
        assert_eq!(prepare(&cfg, &request, "atlas").unwrap().1.effort, Some("low"));
    }

    struct Connection {
        reply: &'static [u8],
        sent: Vec<u8>,
    }

    impl Read for Connection {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.reply.read(buf)
        }
    }

    impl Write for Connection {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.sent.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> { Ok(()) }
    }

    #[test]
    fn one_line_with_the_exact_prompt_receipt_and_no_retry_on_failure() {
        let launch = Launch {
            version: 1, cwd: "/Users/me/projects/northwind-app", account: "work", harness: "codex",
            model: Some("example"), effort: Some("high"), prompt: "Look at \"search\".\nKeep $HOME literal.",
        };
        for (reply, success) in [
            ("{\"ok\":true}\n", true),
            ("{\"ok\":true,\"receiptId\":\"r-42\"}\n", true),
            ("{\"ok\":false,\"error\":\"Cancelled\"}\n", false),
            ("{\"ok\":false,\"error\":\"   \"}\n", false),
            ("{\"ok\":true}", false),
            ("", false),
        ] {
            let mut socket = Connection { reply: reply.as_bytes(), sent: Vec::new() };
            let mut waited = false;
            let result = handoff_with(&mut socket, &launch, || waited = true);
            assert!(waited);
            assert_eq!(result.is_ok(), success, "{reply:?}");
            let line = String::from_utf8(socket.sent).unwrap();
            assert_eq!(line.lines().count(), 1);
            assert!(line.ends_with('\n'));
            let sent: Value = serde_json::from_str(&line).unwrap();
            assert_eq!(sent["version"], 1);
            assert_eq!(sent["prompt"], launch.prompt);
            assert_eq!(sent["cwd"], launch.cwd);
            assert_eq!(sent["account"], "work");
            assert_eq!(sent["harness"], "codex");
            assert_eq!(sent["effort"], "high");
        }
        let mut with_receipt = Connection { reply: b"{\"ok\":true,\"receiptId\":\"r-42\",\"window\":3}\n", sent: Vec::new() };
        let receipt = handoff_with(&mut with_receipt, &launch, || ()).unwrap();
        assert_eq!(receipt.get("receiptId"), Some(&Value::String("r-42".into())));
        assert_eq!(receipt.get("window"), Some(&Value::from(3)));
        assert!(!receipt.contains_key("ok"));

        let mut refused = Connection { reply: b"{\"ok\":false,\"error\":\"User declined in Atlas\"}\n", sent: Vec::new() };
        assert_eq!(handoff_with(&mut refused, &launch, || ()).unwrap_err(), "User declined in Atlas");
    }

    #[test]
    fn sessions_query_filters_by_configured_accounts_and_harness_and_parses_openable() {
        let cfg = config::load_text(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "~/.atlas/start.sock"
            accounts = ["antigravity", "work"]
            [[accounts]]
            name = "antigravity"
            harness = "antigravity"
            home = "~/.gemini/antigravity"
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
            [[accounts]]
            name = "personal"
            harness = "claude"
            home = "~/.personal"
        "#).unwrap();
        let target = cfg.apps.session_target.as_ref().unwrap();
        let reply = concat!(
            r#"{"ok":true,"sessions":["#,
            r#"{"harness":"antigravity","account":"antigravity","sessionId":"agy-1","id":"thr-1","openable":true,"live":false},"#,
            r#"{"harness":"claude","account":"work","sessionId":"cl-2","id":"thr-2","live":true},"#,
            r#"{"harness":"claude","account":"work","sessionId":"cl-3","id":"thr-3","openable":false},"#,
            r#"{"harness":"claude","account":"work","sessionId":"cl-4","openable":true},"#,
            r#"{"harness":"claude","account":"personal","sessionId":"cl-unlisted","id":"thr-x"},"#,
            r#"{"harness":"codex","account":"work","sessionId":"wrong-harness","id":"thr-y"},"#,
            r#"{"harness":"claude","account":"work","sessionId":"bad|id","id":"thr-z"}"#,
            "]}\n",
        );
        let mut conn = Connection { reply: reply.as_bytes(), sent: Vec::new() };
        let PollOutcome::Sessions(found) = query_sessions_with(&mut conn, target, &cfg.accounts) else {
            panic!("expected sessions outcome");
        };
        let sent: Value = serde_json::from_str(&String::from_utf8(conn.sent).unwrap()).unwrap();
        assert_eq!(sent, serde_json::json!({"version": 1, "action": "sessions"}));
        assert_eq!(found.len(), 4);
        assert_eq!(found["antigravity:antigravity:agy-1"], HostedEntry { id: Some("thr-1".into()), openable: true, live: false });
        assert_eq!(found["claude:work:cl-2"], HostedEntry { id: Some("thr-2".into()), openable: true, live: true });
        assert_eq!(found["claude:work:cl-3"], HostedEntry { id: Some("thr-3".into()), openable: false, live: false });
        // `openable: true` without an `id` cannot be opened over the socket.
        assert_eq!(found["claude:work:cl-4"], HostedEntry { id: None, openable: false, live: false });
        assert!(!found.contains_key("claude:personal:cl-unlisted"));
        assert!(!found.contains_key("codex:work:wrong-harness"));

        // An app that hasn't implemented `action: "sessions"` yet returns Unsupported cleanly.
        let mut unsupported = Connection { reply: b"{\"ok\":false,\"error\":\"Expected a folder\"}\n", sent: Vec::new() };
        assert_eq!(query_sessions_with(&mut unsupported, target, &cfg.accounts), PollOutcome::Unsupported);

        // Missing newline / truncated reply is Unsupported.
        let mut truncated = Connection { reply: b"{\"ok\":true,\"sessions\":[]}", sent: Vec::new() };
        assert_eq!(query_sessions_with(&mut truncated, target, &cfg.accounts), PollOutcome::Unsupported);
    }

    #[test]
    fn open_request_writes_action_open_and_surfaces_refusal() {
        let mut ok_conn = Connection { reply: b"{\"ok\":true}\n", sent: Vec::new() };
        assert_eq!(open_with(&mut ok_conn, "thr-99"), Ok(()));
        let sent: Value = serde_json::from_str(&String::from_utf8(ok_conn.sent).unwrap()).unwrap();
        assert_eq!(sent, serde_json::json!({"version": 1, "action": "open", "id": "thr-99"}));

        let mut err_conn = Connection { reply: b"{\"ok\":false,\"error\":\"Thread not found\"}\n", sent: Vec::new() };
        assert_eq!(open_with(&mut err_conn, "thr-99").unwrap_err(), "Thread not found");

        let mut bad_conn = Connection { reply: b"{\"ok\":true}", sent: Vec::new() };
        assert_eq!(open_with(&mut bad_conn, "thr-99").unwrap_err(), "Couldn't open that session.");
    }

    #[test]
    fn target_poll_paces_ok_retry_and_socket_appearance_on_a_made_up_clock() {
        let cfg = config::load_text(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "~/.atlas/start.sock"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#).unwrap();
        let t0 = Instant::now();
        let s1 = SocketStamp(Some(SystemTime::UNIX_EPOCH + Duration::from_secs(10)));
        let s2 = SocketStamp(Some(SystemTime::UNIX_EPOCH + Duration::from_secs(20)));
        let absent = SocketStamp(None);

        let mut poll = TargetPoll::default();
        let mut kept: BTreeMap<String, HostedEntry> = BTreeMap::new();
        let mut apply = |r: &PollResult| match &r.outcome {
            PollOutcome::Sessions(entries) if kept != *entries => {
                kept = entries.clone();
                true
            }
            _ => false,
        };
        // First tick polls; while in flight, nothing else starts.
        assert!(matches!(poll.due_with(&cfg, t0, s1), PollAction::Query(_, _)));
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(60), s1), PollAction::None);

        // Unsupported backs off to POLL_RETRY.
        let socket = expanded_socket(cfg.apps.session_target.as_ref().unwrap()).to_string_lossy().into_owned();
        assert!(!poll.on_read_with(Some(PollResult { socket: socket.clone(), outcome: PollOutcome::Unsupported }), t0, &mut apply));
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(10), s1), PollAction::None);
        // Socket mtime changing (app restarted) polls right away without waiting out backoff.
        assert!(matches!(poll.due_with(&cfg, t0 + Duration::from_secs(11), s2), PollAction::Query(_, _)));

        // Successful poll uses the shorter POLL_OK interval.
        let mut entries = BTreeMap::new();
        entries.insert("claude:work:abc".into(), HostedEntry { id: Some("thr-1".into()), openable: true, live: false });
        assert!(poll.on_read_with(Some(PollResult { socket: socket.clone(), outcome: PollOutcome::Sessions(entries.clone()) }), t0 + Duration::from_secs(12), &mut apply));
        // Same entries again reports no change.
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(14), s2), PollAction::None);
        assert!(matches!(poll.due_with(&cfg, t0 + Duration::from_secs(17), s2), PollAction::Query(_, _)));
        assert!(!poll.on_read_with(Some(PollResult { socket: socket.clone(), outcome: PollOutcome::Sessions(entries) }), t0 + Duration::from_secs(17), &mut apply));

        // When the socket disappears (app quit), SocketMissing fires immediately to clear live flags,
        // then no worker is spawned while absent; once it returns, it polls immediately.
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(18), absent), PollAction::SocketMissing(socket.clone()));
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(25), absent), PollAction::None);
        assert_eq!(poll.due_with(&cfg, t0 + Duration::from_secs(90), absent), PollAction::SocketMissing(socket));
        assert!(matches!(poll.due_with(&cfg, t0 + Duration::from_secs(91), s2), PollAction::Query(_, _)));
    }

    #[test]
    fn cache_file_round_trips_drops_live_and_refuses_corrupt_json() {
        let dir = crate::fixtures::scratch("session-target-cache");
        let path = dir.join("session-target-hosted.json");
        assert_eq!(load_from(&path).unwrap(), None);

        let mut sessions = BTreeMap::new();
        sessions.insert("antigravity:antigravity:s1".into(), HostedEntry { id: Some("thr-1".into()), openable: true, live: true });
        let data = HostedStore { socket: "/Users/me/.atlas/start.sock".into(), sessions };
        save_to(&path, &data).unwrap();
        // `live` is never persisted to disk and never trusted on load.
        let loaded = load_from(&path).unwrap().unwrap();
        assert_eq!(loaded.sessions["antigravity:antigravity:s1"], HostedEntry { id: Some("thr-1".into()), openable: true, live: false });

        // Even a pre-existing cache file on disk with `"live": true` loads with `live: false`.
        std::fs::write(&path, r#"{"socket":"/Users/me/.atlas/start.sock","sessions":{"antigravity:antigravity:s1":{"id":"thr-1","openable":true,"live":true}}}"#).unwrap();
        let loaded = load_from(&path).unwrap().unwrap();
        assert!(!loaded.sessions["antigravity:antigravity:s1"].live);

        std::fs::write(&path, "{not json").unwrap();
        assert!(load_from(&path).is_err());
    }

    #[test]
    fn closed_socket_and_missing_socket_drop_live_while_keeping_ownership() {
        let dir = crate::fixtures::scratch("session-target-live-drop");
        let sock = dir.join("start.sock");
        let sock_str = sock.to_string_lossy().into_owned();
        let cfg = config::load_text(&format!(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#, sock.display())).unwrap();

        let mut live_map = BTreeMap::new();
        live_map.insert("claude:work:s-live".into(), HostedEntry { id: Some("thr-1".into()), openable: true, live: true });
        assert!(apply_poll_result(&PollResult { socket: sock_str.clone(), outcome: PollOutcome::Sessions(live_map.clone()) }));
        assert_eq!(
            hosted_for(&cfg).get("claude:work:s-live"),
            Some(&HostedInfo { app: model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, live: true })
        );

        // App quits and socket refuses connections: ownership and openable stay, live drops, board marks dirty.
        assert!(apply_poll_result(&PollResult { socket: sock_str.clone(), outcome: PollOutcome::Unavailable }));
        assert_eq!(
            hosted_for(&cfg).get("claude:work:s-live"),
            Some(&HostedInfo { app: model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, live: false })
        );
        // Repeating Unavailable when already not live does not churn the board.
        assert!(!apply_poll_result(&PollResult { socket: sock_str.clone(), outcome: PollOutcome::Unavailable }));

        // Socket unlinked while session was live: clear_live drops live and reports change once.
        assert!(apply_poll_result(&PollResult { socket: sock_str.clone(), outcome: PollOutcome::Sessions(live_map) }));
        assert!(clear_live(&sock_str));
        assert_eq!(
            hosted_for(&cfg).get("claude:work:s-live"),
            Some(&HostedInfo { app: model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, live: false })
        );
        assert!(!clear_live(&sock_str));
    }

    #[test]
    fn launch_receipt_with_session_id_is_recorded_immediately() {
        let dir = crate::fixtures::scratch("session-target-receipt");
        let sock = dir.join("start.sock");
        let cfg = config::load_text(&format!(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#, sock.display())).unwrap();
        let target = cfg.apps.session_target.as_ref().unwrap();
        let launch = Launch {
            version: 1, cwd: "/Users/me/projects/northwind-app", account: "work", harness: "claude",
            model: None, effort: None, prompt: "Check logs",
        };
        let mut receipt = Receipt::new();
        receipt.insert("sessionId".into(), Value::String("cl-99".into()));
        receipt.insert("id".into(), Value::String("thr-99".into()));
        let parsed = receipt_hosted(&launch, &receipt).expect("parses sessionId receipt");
        assert!(record_receipt(target, &cfg.accounts, &parsed));
        assert!(!record_receipt(target, &cfg.accounts, &parsed));
        let hosted = hosted_for(&cfg);
        assert_eq!(
            hosted.get("claude:work:cl-99"),
            Some(&HostedInfo { app: model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, live: true })
        );
        // Unlisted account receipts are rejected.
        let unlisted = HostedReceipt { key: "claude:other:cl-1".into(), id: Some("thr-1".into()), openable: true };
        assert!(!record_receipt(target, &cfg.accounts, &unlisted));
    }

    #[test]
    #[cfg(unix)]
    fn prepare_and_deliver_round_trip_over_a_unix_socket_and_report_refusal_verbatim() {
        let dir = crate::fixtures::scratch("session-target-sock");
        let sock = dir.join("start.sock");
        let cfg = config::load_text(&format!(r#"
            [apps.session_target]
            name = "Atlas Desktop"
            socket = "{}"
            accounts = ["work"]
            [[accounts]]
            name = "work"
            harness = "claude"
            home = "~/.work"
        "#, sock.display())).unwrap();

        // Closed socket reports the friendly open-the-app message without calling on_waiting.
        let mut waited = false;
        let (target, launch) = prepare_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", None, None, "Check tests").unwrap();
        let err = deliver(target, &launch, |_| waited = true).unwrap_err();
        assert!(!waited);
        assert_eq!(err, "Open Atlas Desktop on this machine and try again.");

        let listener = crate::os::sock::UnixListener::bind(&sock).unwrap();
        let server = std::thread::spawn(move || {
            let replies = [
                "{\"ok\":true,\"receipt\":\"atlas-1\"}\n",
                "{\"ok\":false,\"error\":\"Declined: wrong branch\"}\n",
                "{\"ok\":true,\"sessions\":[{\"harness\":\"claude\",\"account\":\"work\",\"sessionId\":\"sess-7\",\"id\":\"thr-7\",\"openable\":true,\"live\":false}]}\n",
                "{\"ok\":true}\n",
            ];
            let mut seen = Vec::new();
            for reply in replies {
                let (mut stream, _) = listener.accept().unwrap();
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap()).read_line(&mut line).unwrap();
                seen.push(serde_json::from_str::<Value>(&line).unwrap());
                stream.write_all(reply.as_bytes()).unwrap();
            }
            seen
        });

        let mut waited_for = None;
        let (target, launch) = prepare_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", Some("sonnet"), Some("high"), "Check tests").unwrap();
        let receipt = deliver(target, &launch, |name| waited_for = Some(name.to_string())).unwrap();
        assert_eq!(waited_for.as_deref(), Some("Atlas Desktop"));
        assert_eq!(receipt.get("receipt"), Some(&Value::String("atlas-1".into())));

        let (target, launch) = prepare_folder(&cfg, "Atlas Desktop", "work", "/Users/me/projects/northwind-app", None, None, "Check tests").unwrap();
        let err = deliver(target, &launch, |_| ()).unwrap_err();
        assert_eq!(err, "Atlas Desktop: Declined: wrong branch");

        // Query sessions and open over the same Unix socket.
        let poll = query_sessions(target, &cfg.accounts);
        assert!(apply_poll_result(&poll));
        let hosted = hosted_for(&cfg);
        assert_eq!(
            hosted.get("claude:work:sess-7"),
            Some(&HostedInfo { app: model::SessionHostApp { name: "Atlas Desktop".into(), openable: true }, live: false })
        );
        assert_eq!(open_session(target, "claude:work:sess-7"), Ok(()));

        let seen = server.join().unwrap();
        assert_eq!(seen.len(), 4);
        assert_eq!(seen[0]["version"], 1);
        assert_eq!(seen[0]["cwd"], "/Users/me/projects/northwind-app");
        assert_eq!(seen[0]["account"], "work");
        assert_eq!(seen[0]["harness"], "claude");
        assert_eq!(seen[0]["model"], "sonnet");
        assert_eq!(seen[0]["effort"], "high");
        assert_eq!(seen[0]["prompt"], "Check tests");
        assert_eq!(seen[2], serde_json::json!({"version": 1, "action": "sessions"}));
        assert_eq!(seen[3], serde_json::json!({"version": 1, "action": "open", "id": "thr-7"}));
    }
}
