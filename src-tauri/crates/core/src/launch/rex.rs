//! Rex (superlogical.com/rex), a terminal and multiplexer in one, through its command, `rex`. A
//! server of Rex's own runs every terminal and keeps it running when the app quits; the app is
//! a client of it. What the server holds: sessions, each a group of windows (which the app shows
//! as tabs), each a layout of blocks, a terminal each. Every block's program runs under the
//! server on a TTY of its own (rex → login → zsh), so a session's block is found by its
//! process's TTY, as iTerm2's and Terminal's tabs are, and is then addressed by its session and
//! block ids. Codealong asks the server through Lua scripts run with `rex do`, one call each.
//!
//! A Codealong window is a Rex session, and a tab a window in one: `project` goes into the
//! session named for its project (made when there's none, so Rex's sessions are Codealong's
//! projects and ⌘K goes between them), `tab` into the session the app shows (`shown_session`),
//! and `window`, or a folder in no project, into a session of its own, named for its folder. In
//! a session, a tab goes after the tabs of the nearest folders, so a worktree's sit together. A
//! new terminal beside a session's agent (⌃`) is a split of its tab (`split`). The server holds
//! a session nobody looks at and starts one while the screen is locked, so tmux has nothing to
//! add (`holds_sessions`). Bringing a tab forward asks the app to show its session
//! (`session.select`), which the app does only with Remote Control on in its settings; typing,
//! keys, starting and closing go to the server and need nothing.
//! See .claude/rules/rex.md.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{app_active, app_installed, close_tty_terminals, focus_on_tty, launcher, pasted, terminal_kind, terminals_beside, tty_of, type_on_tty, wait_until, Closing, HostKind, Key, Placement, Submit, Tab, Terminal, TerminalHost, Typed};
use crate::config::NewTerminal;
use crate::os::open::{self, App};
use crate::procs;
use crate::util::{home, truncate};

const APP: &str = "Rex";
const BUNDLE: &str = "com.superlogical.rex";

/// The app's names: the beta's, and the one a release is expected to have.
const APPS: [&str; 2] = ["Rex Beta.app", "Rex.app"];

/// How long one `rex` call gets. The server answers in milliseconds; asking the app to show a
/// session waits up to `ANSWER_WAIT` for each of its answers.
const TIMEOUT: Duration = Duration::from_secs(30);

/// How long the app gets to connect to its server once Codealong opened it (`show`); a moment
/// on the test stage.
fn app_wait() -> Duration {
    if crate::os::in_tests() { Duration::from_secs(1) } else { Duration::from_secs(10) }
}

/// How long the Rex app gets to answer a request to show a session before the open goes on
/// without its answer. An app that's awake answers in well under a second. Behind other apps'
/// windows macOS naps it (App Nap: every thread at priority 4), and on a busy Mac a napped app
/// answered in 6 to 8 s, or not within the server's default of 10 s (load near 300,
/// 2026-11-03). Waiting for it held Rex behind Codealong all that time, since the windows bring
/// the app forward, which wakes it, once the open is done. It still carries out a request it
/// answers late: its answer reaches the server after the deadline (logged as a `client.reply`
/// with 404).
const ANSWER_WAIT: Duration = Duration::from_secs(1);

/// How long an app that answered late gets to come forward before it isn't asked again (`show`):
/// the windows bring it forward as soon as an open or a start returns, so a longer wait would
/// only be for something else to, a newer show most likely.
const FRONT_WAIT: Duration = Duration::from_secs(2);

/// Shows asked for since this process started, so one asked again late is dropped once a newer
/// one was asked for. The server and the app each have their own, as they have their own
/// `ASKING`: a start the server made, from the command or a phone, that the app didn't bring
/// forward, can still be asked again over a show the app asked for within `FRONT_WAIT`, if its
/// app hadn't known the session and the two asks land together. Left so: it needs both, and
/// another click puts it right.
pub(super) static SHOWS: AtomicU64 = AtomicU64::new(0);

/// Held while the Rex apps are asked to show a block (`ask`).
static ASKING: Mutex<()> = Mutex::new(());

/// The longest label Rex takes for a session or a window.
const LABEL_CHARS: usize = 128;

/// What Rex says when its app won't take an action, the way Codealong says it.
const NO_REMOTE_CONTROL: &str = "Rex goes to this session's tab only with Remote Control on (Rex › Settings › Rex Server).";

pub struct Rex;

impl Terminal for Rex {
    fn kind(&self) -> HostKind {
        HostKind::Rex
    }

    fn name(&self) -> &'static str {
        APP
    }

    fn profile(&self) -> Option<&'static str> {
        Some("rex")
    }

    fn bundle(&self) -> Option<&'static str> {
        Some(BUNDLE)
    }

    fn installed(&self) -> bool {
        APPS.iter().any(|app| app_installed(app))
    }

    /// Rex's server starts each block's program, under `login` for a shell, and carries on when
    /// the app quits.
    fn runs_as(&self, process: &str) -> bool {
        process == "rex"
    }

    /// Its server keeps every terminal running with no window showing it, and makes them with no
    /// display to draw in, so while the screen is locked too.
    fn holds_sessions(&self) -> bool {
        true
    }

    fn reachable(&self) -> bool {
        cli().is_some()
    }

    fn run(&self, place: Placement, dir: &Path, input: &str, env: &[(String, String)]) -> Result<()> {
        open_in(place, dir, input, env)
    }

    fn tabs(&self) -> Result<Vec<Tab>> {
        Ok(blocks()?.iter().map(Block::tab).collect())
    }

    fn focus(&self, at: &str) -> Result<bool> {
        let Some(b) = block_on(at)? else { return Ok(false) };
        show(json!({ "session": b.session, "window": b.window, "block": b.block }))?;
        Ok(true)
    }

    fn focus_session(&self, _profile: &str, _pid: u32, tty: &Path, _title: &str, _cwd: &Path) -> Result<Option<TerminalHost>> {
        focus_on_tty(&Rex, tty)
    }

    fn split(&self, pid: u32, dir: &Path) -> Result<bool> {
        // Only a session running under Rex has a tab to split, and then its server is running: one
        // in another terminal is no question for a server that may not be.
        if terminal_kind(pid).map(|t| t.kind()) != Some(HostKind::Rex) {
            return Ok(false);
        }
        let Some(tty) = tty_of(pid) else { return Ok(false) };
        let Some(b) = block_on(&tty.to_string_lossy())? else { return Ok(false) };
        let made = script(SPLIT, json!({ "session": b.session, "window": b.window, "block": b.block, "cwd": dir.to_string_lossy() }), false)?;
        // It opened either way; the app not following is only where you look.
        let _ = show(made);
        Ok(true)
    }

    fn type_session(&self, pid: u32, _cwd: &Path, text: &str, clear: bool, submit: Submit, _passes: bool) -> Result<Typed> {
        type_on_tty(APP, pid, text, clear.then_some(press), |tty, text| type_text(tty, text, submit))
    }

    fn presses_keys(&self) -> bool {
        true
    }

    fn key_target(&self, pid: u32, _cwd: &Path) -> Result<Option<String>> {
        Ok(tty_of(pid).map(|t| t.to_string_lossy().into_owned()))
    }

    fn press(&self, at: &str, key: Key) -> Result<()> {
        press(at, key)
    }

    fn screen(&self, pid: u32, _cwd: &Path) -> Result<Option<String>> {
        let Some(tty) = tty_of(pid) else { return Ok(None) };
        let Some(b) = block_on(&tty.to_string_lossy())? else { return Ok(None) };
        let text = script(SCREEN, json!({ "session": b.session, "block": b.block, "room": super::SCREEN_TAIL }), false)?;
        Ok(Some(super::screen_tail(text.as_str().unwrap_or_default())))
    }

    fn closes_tabs(&self) -> bool {
        true
    }

    /// It's asked which tab you're in, and leaves that one.
    fn spares_yours(&self) -> bool {
        true
    }

    fn close_tabs(&self, tabs: &[&Closing]) -> Result<Vec<Result<()>>> {
        close_tty_terminals(tabs, APP, self.bundle(), ttys, in_front, close)
    }
}

/// Every session, by its id and label, and every terminal block in them: its ids, its program's
/// pid (`login`, or the command it runs), the folder its foreground process is in, its title, and
/// whether it's the one with focus in its session's active window. A script hears a session only
/// once attached to it.
const LIST: &str = r#"
local terminal = "com.superlogical.terminal"
local sessions, out = {}, {}
local listed = rex.call("session.list") or {}
for _, s in ipairs(listed.sessions or {}) do
  local sid = s.session_id
  table.insert(sessions, { session = sid, label = s.label or "" })
  rex.session.attach{ session_id = sid }
  local view = rex.session.view{ session_id = sid } or {}
  local focused = ""
  for _, w in ipairs(view.windows or {}) do
    if w.window_id == view.active_window_id then focused = w.focused_block_id or "" end
  end
  local blocks = rex.session.list_blocks{ session_id = sid } or {}
  for _, b in ipairs(blocks.blocks or {}) do
    if b.creator_name == terminal then
      local at = { session_id = sid, block_id = b.block_id }
      local p = rex.block.call(terminal, "process", at) or {}
      local t = rex.block.call(terminal, "title", at) or {}
      local title = t.title or ""
      if title == "" then title = b.label or "" end
      table.insert(out, {
        session = sid, window = b.window_id or "", block = b.block_id,
        pid = (p.child and p.child.pid) or 0, cwd = (p.foreground and p.foreground.cwd) or "",
        title = title, focused = b.block_id == focused,
      })
    end
  end
end
return { sessions = sessions, blocks = out }
"#;

/// `{cwd, input, command?, session, session_label?, label?, focus, after}`: a window holding a
/// terminal in `cwd` that types `input` once its program starts, in `session`, or with "" or a
/// session that's gone since it was seen, in a new session named `session_label`. `command` runs
/// in place of the login shell, with no shell around it. In a session it goes just after the last
/// of the windows `after` names, where it has any. Returns its `{session, window, block}`. The
/// window is made whether or not it moves, so a move that fails is let go.
const NEW: &str = r#"
local a = rex.args
local options = { cwd = a.cwd, initial_input = a.input }
if a.command then
  options.command = a.command
  options.shell = "none"
end
local layout = { block = { flavor = "com.superlogical.terminal.shell", options = options } }
if a.session ~= "" and rex.session.attach{ session_id = a.session } == nil then
  a.session = ""
end
if a.session == "" then
  local made, err = rex.call("session.create", { label = a.session_label, initial_windows = { { layout = layout, window_label = a.label } } })
  if not made then error(err, 0) end
  local w = made.initial_windows[1]
  return { session = made.session_id, window = w.window_id, block = w.block_ids[1] }
end
local made, err = rex.session.new_window{ session_id = a.session, layout = layout, window_label = a.label, focus = a.focus }
if not made then error(err, 0) end
local windows = (rex.session.view{ session_id = a.session } or {}).windows or {}
local last
for i, w in ipairs(windows) do
  for _, id in ipairs(a.after or {}) do
    if w.window_id == id then last = i end
  end
end
if last then
  local before
  for i, w in ipairs(windows) do
    if i > last and w.window_id ~= made.window_id then
      before = w.window_id
      break
    end
  end
  rex.session.move_window{ session_id = a.session, window_id = made.window_id, before_window_id = before }
end
return { session = a.session, window = made.window_id, block = made.block_ids[1] }
"#;

/// `{session, window, block, cwd}`: a terminal in `cwd` under the block, in its window, taking
/// the bottom third of the block's space, with focus. Returns its `{session, window, block}`.
const SPLIT: &str = r#"
local a = rex.args
rex.session.attach{ session_id = a.session }
local made, err = rex.session.new_split{
  session_id = a.session, anchor_id = a.block, direction = "vertical", side = "after", ratio = 0.65, focus = true,
  layout = { block = { flavor = "com.superlogical.terminal.shell", options = { cwd = a.cwd } } },
}
if not made then error(err, 0) end
return { session = a.session, window = a.window, block = made.block_ids[1] }
"#;

/// `{session, window, block, wait_ms}`: focuses the block, which makes its window the session's
/// active one, then asks each Rex app on this Mac to show that session, waiting `wait_ms` for
/// each to answer. Returns `{apps, shown, refused, windowless, late, failed}`: how many apps
/// there are and how many showed it, and what one said that refused (Remote Control off), had no
/// window open to show it in, didn't answer in time, or failed otherwise. An app that doesn't
/// know the session yet (a busy one, of a session just made) is asked again once it has
/// refreshed its list.
const SHOW: &str = r#"
local a = rex.args
rex.session.attach{ session_id = a.session }
local _, err = rex.session.focus_block{ session_id = a.session, block_id = a.block }
if err then error(err, 0) end
local apps, shown, refused, windowless, late, failed = 0, 0, "", "", "", ""
local clients = rex.call("client.list") or {}
for _, c in ipairs(clients.clients or {}) do
  if c.info and c.info.kind == "app" and c.principal and c.principal.transport == "unix" then
    apps = apps + 1
    local select = { client_id = c.client_id, action = "session.select", args = { session_id = a.session, window_id = a.window }, timeout_ms = a.wait_ms }
    local _, e = rex.call("client.perform", select)
    if e and string.find(e, "SessionNotFound", 1, true) then
      rex.call("client.perform", { client_id = c.client_id, action = "session.refresh", timeout_ms = a.wait_ms })
      _, e = rex.call("client.perform", select)
    end
    if not e then
      shown = shown + 1
    elseif string.find(e, "code=refused", 1, true) then
      refused = e
    elseif string.find(e, "code=not_supported", 1, true) then
      windowless = e
    elseif string.find(e, "code=timeout", 1, true) then
      late = e
    else
      failed = e
    end
  end
end
return { apps = apps, shown = shown, refused = refused, windowless = windowless, late = late, failed = failed }
"#;

/// `{session, block, text, after}`: types `text` into the block as if typed, then `after` a
/// moment later unless it's "", as iTerm2's TYPE does: a program reads them apart.
const WRITE: &str = r#"
local a = rex.args
local terminal = "com.superlogical.terminal"
rex.session.attach{ session_id = a.session }
local _, err = rex.block.call(terminal, "write", { session_id = a.session, block_id = a.block, data = a.text })
if err then error(err, 0) end
if a.after ~= "" then
  rex.sleep(0.3)
  _, err = rex.block.call(terminal, "write", { session_id = a.session, block_id = a.block, data = a.after })
  if err then error(err, 0) end
end
return "ok"
"#;

/// `{session, block, room}`: the end of the block's text, screen and scrollback, at least `room`
/// bytes of it, as one string. `format` with `max_bytes` set keeps the whole text on the server
/// for a while and answers with its length and an id, and `blob_read` reads it from an offset,
/// so a long scrollback doesn't all come back. An offset partway through a character is moved on
/// to the next. Rex 0.1.0, 2026-11-09.
const SCREEN: &str = r#"
local a = rex.args
local terminal = "com.superlogical.terminal"
rex.session.attach{ session_id = a.session }
local at = { session_id = a.session, block_id = a.block, format = "text", trim = true, max_bytes = 1 }
local whole, err = rex.block.call(terminal, "format", at)
if err then error(tostring(err), 0) end
if not whole.id then return whole.content or "" end
local from = math.max(0, (whole.total or 0) - a.room)
for step = 0, 3 do
  local part = rex.block.call(terminal, "blob_read", { session_id = a.session, block_id = a.block, id = whole.id, offset = from + step, max_bytes = a.room * 2 })
  if part then return part.data or "" end
end
error("Rex didn't give the end of its text.", 0)
"#;

/// `{blocks: [{session, block}]}`: closes them, ending what runs there without asking. Fails
/// with the blocks that wouldn't close.
const CLOSE: &str = r#"
local failed = {}
for _, b in ipairs(rex.args.blocks) do
  rex.session.attach{ session_id = b.session }
  local _, err = rex.call("block.close", { session_id = b.session, block_id = b.block })
  if err then table.insert(failed, err) end
end
if #failed > 0 then error(table.concat(failed, "; "), 0) end
return "ok"
"#;

/// What LIST answers: every session, and every terminal block with its TTY.
#[derive(Default, Deserialize)]
struct Listed {
    #[serde(default, deserialize_with = "lua_list")]
    sessions: Vec<RexSession>,
    #[serde(default, deserialize_with = "lua_list")]
    blocks: Vec<Block>,
}

/// A session as LIST has it.
#[derive(Deserialize)]
struct RexSession {
    session: String,
    label: String,
}

/// A Lua list as `rex` prints it, where an empty one comes back as `{}`.
fn lua_list<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(d: D) -> std::result::Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum List<T> {
        Items(Vec<T>),
        Empty {},
    }
    Ok(match List::deserialize(d)? {
        List::Items(items) => items,
        List::Empty {} => Vec::new(),
    })
}

/// A terminal block as LIST has it, with the TTY its program runs on.
#[derive(Debug, Clone, Deserialize)]
struct Block {
    session: String,
    window: String,
    block: String,
    pid: u32,
    cwd: String,
    title: String,
    focused: bool,
    #[serde(skip)]
    tty: String,
}

impl Block {
    fn tab(&self) -> Tab {
        Tab { id: self.tty.clone(), cwd: self.cwd.clone(), name: self.title.clone() }
    }
}

/// The `rex` that goes with this Mac's server: the server's own, which Rex keeps current, else
/// the one in the app.
fn cli() -> Option<PathBuf> {
    #[cfg(any(test, feature = "in-tests"))]
    if let Some(bin) = super::stage::rex_bin() {
        return bin;
    }
    let server = home().join("Library/Application Support/com.superlogical.rex/RexServer/Versions/Current/Rex Server.app/Contents/MacOS/rex");
    let bundled = APPS.iter().flat_map(|app| [PathBuf::from("/Applications"), home().join("Applications")].map(|dir| dir.join(app).join("Contents/Helpers/Rex Server.rex/Contents/MacOS/rex")));
    std::iter::once(server).chain(bundled).find(|p| p.is_file())
}

/// Runs a Lua script against the server with `args` and returns what it returned. `start` lets
/// `rex` start the server when it isn't running, which only a new terminal needs: with none
/// running there's nothing to find, type into or close.
fn script(code: &str, args: Value, start: bool) -> Result<Value> {
    let bin = cli().ok_or_else(|| anyhow!("Codealong couldn't find Rex's command (rex). Reinstall Rex, or pick another terminal in Settings."))?;
    let bin = bin.to_string_lossy();
    let autostart = format!("--autostart={start}");
    let out = procs::run(&bin, &[&autostart, "do", "-e", code, "--args", &args.to_string(), "--json"], None, TIMEOUT).map_err(|e| said(&bin, &e.to_string()))?;
    serde_json::from_str(&out).map_err(|e| anyhow!("Rex answered in a way Codealong doesn't read ({e})."))
}

/// What `rex` said, without the path `procs::run` puts first and the `Error:` it puts first.
fn said(bin: &str, error: &str) -> anyhow::Error {
    let words = error.strip_prefix(bin).unwrap_or(error).trim();
    let words = words.strip_prefix("Error:").unwrap_or(words).trim();
    if words.starts_with("rex server is not running") {
        return anyhow!("Rex's server isn't running.");
    }
    let first = words.lines().next().unwrap_or(words);
    anyhow!("Rex didn't do it: {first}")
}

/// Every session, and every terminal block with its TTY. Blocks whose program ended (kept open
/// to show how it ended) have none, and aren't listed.
fn listing() -> Result<Listed> {
    let listed = script(LIST, json!({}), false)?;
    let mut listed: Listed = if listed.is_object() { serde_json::from_value(listed)? } else { Listed::default() };
    listed.blocks.retain_mut(|b| match tty_of(b.pid).filter(|_| b.pid > 0) {
        Some(tty) => {
            b.tty = tty.to_string_lossy().into_owned();
            true
        }
        None => false,
    });
    Ok(listed)
}

fn blocks() -> Result<Vec<Block>> {
    Ok(listing()?.blocks)
}

fn block_on(tty: &str) -> Result<Option<Block>> {
    Ok(blocks()?.into_iter().find(|b| b.tty == tty))
}

/// Where a new terminal goes (see the module header): the session, or "" for a new one named
/// `named`, and the windows there it goes after.
#[derive(Debug, PartialEq)]
struct Destination {
    session: String,
    named: String,
    after: Vec<String>,
}

fn destination(place: Placement, dir: &Path) -> Destination {
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| dir.to_string_lossy().into_owned());
    let near = &place.near.folders;
    let listed = match place.new_terminal {
        NewTerminal::Window => Listed::default(),
        NewTerminal::Tab if near.is_empty() => Listed::default(),
        // The server not saying is a session of its own.
        _ => listing().unwrap_or_default(),
    };
    // The tabs of the nearest folders that have any, of every session or one.
    let beside = |session: Option<&str>| -> Vec<&Block> {
        let tabs: Vec<Tab> = listed.blocks.iter().filter(|b| session.is_none_or(|s| b.session == s)).map(Block::tab).collect();
        terminals_beside(&tabs, near).iter().filter_map(|tty| listed.blocks.iter().find(|b| &b.tty == tty)).collect()
    };
    let nearest = beside(None).first().map(|b| b.session.clone());
    let (session, named) = match (place.new_terminal, &place.near.project) {
        (NewTerminal::Window, _) => (None, folder),
        (NewTerminal::Tab, _) => (shown_session().or(nearest), folder),
        // Named as it's made, so a long name or one with spaces at its ends finds it again.
        (NewTerminal::Project, Some(project)) => {
            let name = truncate(project.trim(), LABEL_CHARS);
            (listed.sessions.iter().find(|s| s.label.trim().to_lowercase() == name.to_lowercase()).map(|s| s.session.clone()), name)
        }
        (NewTerminal::Project, None) => (nearest, folder),
    };
    let session = session.unwrap_or_default();
    let after = if session.is_empty() { Vec::new() } else { beside(Some(&session)).iter().map(|b| b.window.clone()).collect() };
    Destination { session, named, after }
}

/// Opens a terminal in `dir` and types `input` there once its program starts. With `env`, its
/// program is the launcher, which sets it and becomes the login shell; Rex's terminals take no
/// environment of their own. See the module header for which session it goes in.
fn open_in(place: Placement, dir: &Path, input: &str, env: &[(String, String)]) -> Result<()> {
    let to = destination(place, dir);
    let mut args = json!({ "cwd": dir.to_string_lossy(), "input": input, "session": to.session, "session_label": truncate(&to.named, LABEL_CHARS), "focus": !place.behind, "after": to.after });
    if let Some(label) = place.label.filter(|l| !l.is_empty()) {
        args["label"] = json!(truncate(label, LABEL_CHARS));
    }
    let script_path = if env.is_empty() { None } else { Some(launcher(dir, env)?) };
    if let Some(path) = &script_path {
        args["command"] = json!(["/bin/sh", path.to_string_lossy()]);
    }
    let made = match script(NEW, args, true) {
        Ok(made) => made,
        Err(e) => {
            // It never ran, so it's still there holding the prompt.
            if let Some(path) = &script_path {
                let _ = std::fs::remove_file(path);
            }
            return Err(e);
        }
    };
    if !place.behind {
        // It started either way; the app not following is only where you look.
        let _ = show(made);
    }
    Ok(())
}

/// The session the Rex app shows, as its own settings note it (`Workspace.lastFocusedSession`,
/// `{"sessionID": …}` held as data), read the way `defaults` reads them. None when it hasn't
/// noted one, or they don't read as that.
fn shown_session() -> Option<String> {
    let exported = procs::run("/usr/bin/defaults", &["export", BUNDLE, "-"], None, Duration::from_secs(5)).ok()?;
    let prefs = plist::Value::from_reader_xml(exported.as_bytes()).ok()?;
    let noted = prefs.as_dictionary()?.get("Workspace.lastFocusedSession")?.as_data()?;
    let noted: Value = serde_json::from_slice(noted).ok()?;
    noted.get("sessionID")?.as_str().map(String::from)
}

/// Shows a block, by its `{session, window, block}` ids, in the Rex app and brings the app
/// forward, opening it when it isn't. The block gets focus in its session either way; the app goes
/// to the session only with Remote Control on. An app that doesn't answer within `ANSWER_WAIT`
/// goes there once it does.
fn show(ids: Value) -> Result<()> {
    let ticket = SHOWS.fetch_add(1, Ordering::SeqCst) + 1;
    let mut ids = ids;
    if let Some(ids) = ids.as_object_mut() {
        ids.insert("wait_ms".into(), json!(ANSWER_WAIT.as_millis() as u64));
    }
    let mut shown = ask(&ids, || true)?.unwrap_or_default();
    open::in_app(App::Id(BUNDLE), None, Duration::from_secs(10))?;
    // No app was connected: the one just opened is, once it has started. Or the app had every
    // window closed, and refuses any action until it has one: opened again, it makes one, on the
    // session it showed last.
    let started = std::time::Instant::now();
    while shown.shown == 0 && (shown.apps == 0 || !shown.windowless.is_empty()) && started.elapsed() < app_wait() {
        std::thread::sleep(Duration::from_millis(500));
        shown = ask(&ids, || true)?.unwrap_or_default();
    }
    if shown.shown > 0 {
        return Ok(());
    }
    // Late, it goes there once it gets to the request, unless its list of sessions had fallen
    // behind and it didn't know this one (SHOW refreshes it and asks again only when told so in
    // time). So once it's the active app, which wakes it, it's asked again, which costs nothing
    // where it went: unless a newer show came first, or it isn't brought forward. The windows
    // bring it forward once the open returns, and it may be in front already, just busy.
    if !shown.late.is_empty() {
        later(move || {
            let newest = || SHOWS.load(Ordering::SeqCst) == ticket;
            if wait_until(FRONT_WAIT, || app_active(BUNDLE), || !newest()) {
                let _ = ask(&ids, newest);
            }
        });
        return Ok(());
    }
    if shown.apps == 0 {
        bail!("Rex opened, but it didn't connect to its server in time to show this session's tab.")
    } else if !shown.refused.is_empty() {
        bail!(NO_REMOTE_CONTROL)
    } else if !shown.windowless.is_empty() {
        bail!("Rex opened no window to show this session's tab in.")
    } else {
        bail!("Rex didn't go to this session's tab: {}", shown.failed)
    }
}

/// Asks the Rex apps to show a block (SHOW), one ask at a time, if `still` says to once it's this
/// one's turn; None when it doesn't. An app answers requests in the order they came, so an ask
/// made again late, with its refresh and second select, would otherwise land between a newer
/// show's and take the app back to an older session.
fn ask(ids: &Value, still: impl Fn() -> bool) -> Result<Option<Shown>> {
    let _turn = ASKING.lock().unwrap_or_else(|e| e.into_inner());
    if !still() {
        return Ok(None);
    }
    Ok(Some(serde_json::from_value(script(SHOW, ids.clone(), false)?).unwrap_or_default()))
}

/// Runs `work` on a thread of its own; on the stage, at once on the test's, so what it sends is
/// played too.
fn later(work: impl FnOnce() + Send + 'static) {
    #[cfg(any(test, feature = "in-tests"))]
    if super::stage::playing() {
        return work();
    }
    std::thread::spawn(work);
}

/// What SHOW answered.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Shown {
    apps: u64,
    shown: u64,
    refused: String,
    windowless: String,
    late: String,
    failed: String,
}

/// Types `text` into the block on `tty` as a paste, then sends it with `submit`. `Ok(false)` when
/// no block has that TTY, so nothing was typed.
fn type_text(tty: &str, text: &str, submit: Submit) -> Result<bool> {
    let Some(b) = block_on(tty)? else { return Ok(false) };
    let after = match submit {
        Submit::Return => Key::Return.typed(),
        Submit::Keys(keys) => keys,
    };
    script(WRITE, json!({ "session": b.session, "block": b.block, "text": pasted(text), "after": after }), false)?;
    Ok(true)
}

/// Presses one key in the block on `tty`, as if typed: `write` sends the key's bytes as they are.
fn press(tty: &str, key: Key) -> Result<()> {
    let b = block_on(tty)?.ok_or_else(|| anyhow!("That session's Rex tab is gone."))?;
    script(WRITE, json!({ "session": b.session, "block": b.block, "text": key.typed(), "after": "" }), false).map(drop)
}

fn ttys() -> Result<Vec<String>> {
    Ok(blocks()?.into_iter().map(|b| b.tty).collect())
}

/// The tabs you may be in: with Rex the active app, the focused tab of each session, since Rex
/// doesn't say which session its app shows.
fn in_front() -> Result<Vec<String>> {
    if !app_active(BUNDLE) {
        return Ok(Vec::new());
    }
    Ok(blocks()?.into_iter().filter(|b| b.focused).map(|b| b.tty).collect())
}

fn close(ttys: &[&str]) -> Result<()> {
    let listed = blocks()?;
    let closing: Vec<Value> = listed.iter().filter(|b| ttys.contains(&b.tty.as_str())).map(|b| json!({ "session": b.session, "block": b.block })).collect();
    script(CLOSE, json!({ "blocks": closing }), false).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NewTerminal;

    /// Waits up to 10 s for `file` to hold `text`.
    fn holds(file: &Path, text: &str) -> bool {
        (0..50).any(|_| {
            std::thread::sleep(Duration::from_millis(200));
            std::fs::read_to_string(file).is_ok_and(|t| t.contains(text))
        })
    }

    /// Against this Mac's Rex: a terminal in a session of its own, with an environment and a line
    /// typed as it starts, found again by its TTY, typed into, a key pressed there, its session
    /// found by its name as a project's with a tab put after it, its tab split, and closed, with
    /// nothing brought forward. Every script runs on the server as written. Opt in, with Rex
    /// installed: `cargo test rex_round_trip -- --ignored`.
    #[test]
    #[ignore]
    fn rex_round_trip() {
        let dir = std::env::temp_dir().join(format!("codealong-rex-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // As its processes have it: /var is /private/var.
        let dir = dunce::canonicalize(&dir).unwrap();
        let out = dir.join("out");
        let place = Placement { new_terminal: NewTerminal::Window, near: &codealong_model::neighbours::ALONE, behind: true, label: Some("codealong check") };
        let env = [("CODEALONG_CHECK".to_string(), "it's here".to_string())];
        open_in(place, &dir, "echo \"$CODEALONG_CHECK\" > out\n", &env).unwrap();
        assert!(holds(&out, "it's here\n"), "the environment and the line reached its shell");

        let block = blocks().unwrap().into_iter().find(|b| Path::new(&b.cwd) == dir).expect("its block, listed with its folder");
        assert!(Rex.tabs().unwrap().iter().any(|t| t.id == block.tty));
        assert!(type_text(&block.tty, "echo typed >> out", Submit::Return).unwrap());
        assert!(holds(&out, "typed\n"), "a paste and Return ran there");
        let shown = Rex.screen(block.pid, &dir).unwrap().unwrap_or_default();
        assert!(shown.contains("echo typed >> out"), "its text, read back: {shown:?}");
        press(&block.tty, Key::CtrlC).unwrap();

        // Named for its folder, its session is found by that name as a project's, whatever the
        // case, and a tab there goes after the first, before one made in between elsewhere.
        let other = std::env::temp_dir().join(format!("codealong-rex-check-{}-other", std::process::id()));
        std::fs::create_dir_all(&other).unwrap();
        let second = script(NEW, json!({ "cwd": other.to_string_lossy(), "input": "", "session": block.session, "focus": false, "after": [] }), false).unwrap();
        let named = dir.file_name().unwrap().to_string_lossy().to_uppercase();
        let near = codealong_model::neighbours::Neighbours { folders: vec![vec![dir.to_string_lossy().into_owned()]], project: Some(named) };
        let to = destination(Placement { new_terminal: NewTerminal::Project, near: &near, behind: true, label: None }, &dir);
        assert_eq!((to.session.as_str(), to.after.as_slice()), (block.session.as_str(), std::slice::from_ref(&block.window)));
        let third = script(NEW, json!({ "cwd": dir.to_string_lossy(), "input": "", "session": to.session, "focus": false, "after": to.after }), false).unwrap();
        let order = "rex.session.attach{ session_id = rex.args.s }; local out = {}; for _, w in ipairs(rex.session.view{ session_id = rex.args.s }.windows) do table.insert(out, w.window_id) end; return out";
        let order = script(order, json!({ "s": block.session }), false).unwrap();
        assert_eq!(order, json!([block.window, third["window"], second["window"]]));
        // Split, its tab holds a second terminal.
        let split = script(SPLIT, json!({ "session": block.session, "window": block.window, "block": block.block, "cwd": dir.to_string_lossy() }), false).unwrap();
        let window_of = "rex.session.attach{ session_id = rex.args.s }; for _, b in ipairs(rex.session.list_blocks{ session_id = rex.args.s }.blocks) do if b.block_id == rex.args.b then return b.window_id end end; return ''";
        assert_eq!(script(window_of, json!({ "s": block.session, "b": split["block"] }), false).unwrap(), json!(block.window));
        assert_ne!(split["block"], json!(block.block));

        close(&[&block.tty]).unwrap();
        assert!(block_on(&block.tty).unwrap().is_none(), "its block closed");
        // A terminal meant for a session that's gone since gets a session of its own.
        let gone = json!({ "cwd": dir.to_string_lossy(), "input": "", "session": "session:00000000-0000-0000-0000-000000000000", "session_label": "codealong check", "focus": false });
        let made = script(NEW, gone, false).unwrap();
        let own = made["session"].as_str().unwrap_or_default().to_string();
        assert!(own.starts_with("session:") && !own.ends_with("000000000000"), "{made}");
        let bin = cli().unwrap();
        for session in [&block.session, &own] {
            let _ = procs::run(&bin.to_string_lossy(), &["--autostart=false", "session", "kill", session], None, TIMEOUT);
        }
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&other);
    }

    /// The session this Mac's Rex app notes as the one it shows is one of its server's. Opt in,
    /// with Rex open: `cargo test rex_notes_the_session_it_shows -- --ignored`.
    #[test]
    #[ignore]
    fn rex_notes_the_session_it_shows() {
        let shown = shown_session().expect("Rex's app notes the session it shows");
        assert!(blocks().unwrap().iter().any(|b| b.session == shown), "{shown} is one of the server's sessions");
    }
}
