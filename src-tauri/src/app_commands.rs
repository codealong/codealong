//! App-side Tauri commands (`app_commands!`) and their typed manifest for `wiretypes.rs`.
//!
//! These are the commands that act on windows, native menus, OS dialogs, files, or `view::Mirror`.
//! Anything that reads or changes what the engine, other devices, or Codealong's data files hold
//! belongs in `crates/engine/src/calls.rs` (`calls!`) and is forwarded by `lib.rs::forward`.

use tauri::{Manager, State};

use crate::util::words;
use crate::{
    api, attachments, bar, barfeed, board_ask, call, caret, chrome, config, desktop, dictation, editors,
    engine, filepage, flash, front, geometry, glass, harness, improve, irohnet, kept, launch,
    lineage, listen, model, os, panel, peek, peerfeed, peers, perf, place_cmd, pointer, prdiff,
    quick, schedules, screens, sentfiles, serve, sounds, start, starting, updates, util, view,
    waiting, zoom, Floating,
};

use codealong_engine::sentfile;

/// `Acme` → `project-acme-37036cd8`. Window labels allow letters, digits, `-`, `/`, `:` and `_`,
/// so the name is cut down to those, and the start of a hash of the whole name keeps apart two
/// projects that cut down the same (`Foo Bar` and `Foo-Bar`, or names in a script that leaves
/// nothing). A long name is cut short, so the label stays short too.
pub(crate) fn project_window_label(project: &str) -> String {
    use sha2::{Digest, Sha256};
    let slug: String = project.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let slug: String = slug.trim_matches('-').chars().take(40).collect();
    let hash = Sha256::digest(project.as_bytes());
    let short: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
    match slug.trim_end_matches('-') {
        "" => format!("project-{short}"),
        slug => format!("project-{slug}-{short}"),
    }
}

/// A label for one more window on a project: the project's own if no window has it, else
/// `project-acme-37036cd8:2`, `:3`… A slug has no `:`, so these never take another project's label.
pub(crate) fn another_window_label(project: &str, taken: impl Fn(&str) -> bool) -> String {
    let own = project_window_label(project);
    std::iter::once(own.clone()).chain((2..).map(|n| format!("{own}:{n}"))).find(|l| !taken(l)).unwrap_or(own)
}

/// Opens a project in a window of its own, or brings that window forward; with `another`
/// (File › New window), always opens one more. The window reads its project from
/// `window.__CODEALONG_PROJECT__`, set before the page loads.
#[tauri::command(async)]
fn open_project_window(app: tauri::AppHandle, window: tauri::WebviewWindow, project: String, another: Option<bool>) -> Result<(), String> {
    let label = if another.unwrap_or(false) {
        another_window_label(&project, |l| app.get_webview_window(l).is_some())
    } else {
        let label = project_window_label(&project);
        if let Some(w) = app.get_webview_window(&label) {
            let _ = w.unminimize();
            let _ = w.show();
            return w.set_focus().map_err(|e| e.to_string());
        }
        label
    };
    let script = format!("window.__CODEALONG_PROJECT__ = {};", serde_json::to_string(&project).map_err(|e| e.to_string())?);
    let builder = tauri::WebviewWindowBuilder::new(&app, &label, tauri::WebviewUrl::App("index.html".into()))
        .title(format!("Codealong · {project}"))
        .inner_size(1320.0, 860.0)
        .min_inner_size(980.0, 600.0)
        .initialization_script(&script);
    let mut builder = os::windows::overlay_title_bar(builder, Some((18.0, 20.0)));
    // Cascade from the window you asked in so the new one opens on the same screen but doesn't
    // sit exactly on top of it. The main window can be closed, which only hides it.
    if let (Ok(pos), Ok(scale)) = (window.outer_position(), window.scale_factor()) {
        let at = pos.to_logical::<f64>(scale);
        let step = 28.0 * app.webview_windows().len() as f64;
        builder = builder.position(at.x + step, at.y + step);
    }
    let window = builder.build().map_err(|e| format!("Couldn't open a window for {project}: {e}"))?;
    zoom::fit(&window);
    glass::fit(&window);
    Ok(())
}

/// Runs a command's body on the blocking pool, for the commands that can wait on a script,
/// another device, `gh` or curl. Tauri's macro runs a sync command marked `async` inline on one
/// of the async runtime's few workers, so a handful of them waiting at once would hold up every
/// other async command.
pub(crate) async fn blocking<T: Send + 'static>(body: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(body).await.map_err(|e| format!("That stopped partway: {e}"))
}

/// Hands `body` to `run` (`run_on_main_thread`, say) and awaits what it gives back, holding no
/// worker of the async runtime meanwhile, however long that takes: a menu runs on the main
/// thread until it closes.
pub(crate) async fn answer_from<T: Send + 'static>(run: impl FnOnce(Box<dyn FnOnce() + Send>) -> Result<(), String>, body: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    let (tx, mut rx) = tauri::async_runtime::channel(1);
    run(Box::new(move || {
        // The one message on a channel that holds one: it always goes, unless the command has
        // stopped waiting, when there's nobody to tell.
        let _ = tx.try_send(body());
    }))?;
    rx.recv().await.ok_or_else(|| "It was dropped before it could run.".to_string())
}

/// Off the main thread, as the floating bar's feed and the devices view are: the board is big to
/// copy and send. It's the app's copy of the server's (view.rs).
#[tauri::command(async)]
fn get_board(mirror: State<'_, view::Mirror>) -> model::Board {
    (*mirror.board()).clone()
}

/// Opens one of a worktree's or session's targets where it lives, from this app, the one you
/// clicked in (`open_and_bring`).
#[tauri::command]
async fn open_target(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, lane_id: String, target_id: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || open_and_bring(&app, &mirror.board(), &lane_id, &target_id)).await?
}

/// Fetches a single archived session entry on demand from the server when a key is not present
/// in the app's live `Mirror` (must run off the main thread, e.g. inside `blocking`). Propagates
/// server/decode errors so callers do not misreport RPC failures as missing sessions.
fn archived_entry(key: &str) -> Result<Option<codealong_engine::archived::ArchivedEntry>, String> {
    archived_entry_with(key, |query| view::call_as("archived_sessions", serde_json::json!({ "query": query })))
}

fn archived_entry_with(
    key: &str,
    call: impl FnOnce(codealong_engine::archived::ArchivedQuery) -> Result<codealong_engine::archived::ArchivedPage, String>,
) -> Result<Option<codealong_engine::archived::ArchivedEntry>, String> {
    let query = codealong_engine::archived::ArchivedQuery { keys: Some(vec![key.to_string()]), ..Default::default() };
    Ok(call(query)?.items.into_iter().next())
}

/// Opens a target where it lives (`engine::open_here_with`) and has the server mark the session
/// it opened seen. Resolves archived session keys on demand from the server when they aren't on
/// the live mirror board. It's opened here, by the app you clicked in, which macOS lets bring what
/// it opens forward, and the app it landed in is asked to come forward too: the terminals
/// Codealong scripts bring themselves forward; Rex, driven through its command, can't.
/// The session key `open_and_bring` must look up in the archived index when `target_id` names a
/// session not currently on `lane_id` of `board`, or `None` for a live session or non-session target.
fn archived_key_for_target<'a>(board: &model::Board, lane_id: &str, target_id: &'a str) -> Option<&'a str> {
    target_id
        .strip_prefix("s|")
        .and_then(|t| t.rsplit_once('|'))
        .map(|(key, _)| key)
        .filter(|key| board.lanes.iter().find(|l| l.id == lane_id).and_then(|l| l.sessions.iter().find(|s| s.key == *key)).is_none())
}

/// The session key when `target_id` asks to open a session hosted by `[apps.session_target]`
/// (`s|<key>|target`). Forwarded to the server (`open_hosted_session`) because only the server
/// owns and updates the live hosted-session map.
fn target_open_key(target_id: &str) -> Option<&str> {
    target_id.strip_prefix("s|")?.strip_suffix("|target").filter(|k| !k.is_empty())
}

fn open_and_bring(app: &tauri::AppHandle, board: &model::Board, lane_id: &str, target_id: &str) -> Result<(), String> {
    if peerfeed::split_remote(lane_id).is_some() {
        return Err("That's on another device: it opens there, and its sessions show in their panel here.".into());
    }
    if let Some(key) = target_open_key(target_id) {
        view::call("open_hosted_session", serde_json::json!({ "key": key }))?;
        let has_side = board.session(key).is_some_and(|(_, s)| s.side_answer.is_some());
        if !has_side {
            if let Err(e) = view::call("mark_seen", serde_json::json!({ "keys": [key] })) {
                eprintln!("Couldn't mark {key} seen: {e}");
            }
        }
        return Ok(());
    }
    let archived = match archived_key_for_target(board, lane_id, target_id) {
        Some(key) => archived_entry(key)?.map(codealong_engine::archived::ArchivedIndex::from_entry),
        None => None,
    };
    let from = flash::pointer();
    if let Some(key) = engine::open_here_with_restore(board, archived.as_ref(), lane_id, target_id, |_, s| {
        view::call("archive_session", serde_json::json!({ "key": s.key, "archived": false }))
            .map(|_| ())
            .map_err(anyhow::Error::msg)
    })
    .map_err(words)?
    {
        if let Err(e) = view::call("mark_seen", serde_json::json!({ "keys": [key] })) {
            eprintln!("Couldn't mark {key} seen: {e}");
        }
    }
    if let Some(bundle) = target_app(board, archived.as_ref(), lane_id, target_id) {
        front::bring_forward(app, bundle);
    }
    flash_focused(app, board, archived.as_ref(), lane_id, target_id, from);
    Ok(())
}

/// After a session's terminal came forward, shows where when it's on another screen (flash.rs).
fn flash_focused(app: &tauri::AppHandle, board: &model::Board, archived: Option<&codealong_engine::archived::ArchivedIndex>, lane_id: &str, target_id: &str, from: Option<(f64, f64)>) {
    if !target_id.ends_with("|focus") {
        return;
    }
    if let Some(bundle) = target_app(board, archived, lane_id, target_id) {
        flash::after_focus(app, from, bundle);
    }
}

/// The app an open target lands in (`bar::target_app`): for a session's terminal, the app its
/// process runs under, whichever terminal config.toml names.
fn target_app(board: &model::Board, archived: Option<&codealong_engine::archived::ArchivedIndex>, lane_id: &str, target_id: &str) -> Option<&'static str> {
    let session = target_id.strip_prefix("s|").and_then(|t| t.rsplit_once('|')).and_then(|(key, action)| {
        let s = board
            .lanes
            .iter()
            .find(|l| l.id == lane_id)
            .and_then(|l| l.sessions.iter().find(|s| s.key == key))
            .or_else(|| archived.and_then(|a| a.get(key)).map(|(_, s)| s))?;
        Some((s, action))
    });
    // A start whose session isn't here yet is in the tab of its harness's process too.
    let start = target_id.strip_prefix("start|").and_then(|t| t.split('|').next()?.parse().ok()).and_then(|at| starting::find(board, at));
    let host = session.and_then(|(s, _)| launch::session_app(s.pid?)).or_else(|| launch::session_app(start?.pid?));
    let own = session.and_then(|(s, action)| harness::adapter(s.harness).app_bundle(action));
    bar::target_app(target_id, &board.apps.terminal_id, host, own)
}

#[tauri::command]
async fn open_config(mirror: State<'_, view::Mirror>) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || mirror.read(engine::open_config).map_err(words)).await?
}

#[tauri::command]
async fn open_account_settings(mirror: State<'_, view::Mirror>, account: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || mirror.read(|b| engine::open_account_settings(b, &account)).map_err(words)).await?
}

/// The installed editors' app icons, for the Open in menus. Off the main thread: the first
/// drawing of each takes a moment, and AppKit draws into a bitmap on any thread.
#[tauri::command(async)]
fn editor_icons() -> Vec<editors::Icon> {
    editors::icons()
}

/// A window's own timing line for the perf log (see perf.rs), while `[debug] perf_log` is on.
#[tauri::command(async)]
fn perf_mark(window: tauri::Window, line: String) {
    perf::log(&format!("ui[{}] {line}", window.label()));
}

/// The page saw a key typed into a text field while WebKit had it as unfocused, which hides the
/// text cursor (caret.rs).
#[tauri::command]
fn page_unfocused(window: tauri::WebviewWindow) {
    caret::refocus(&window);
}

/// Whether the window asking has the keyboard, as the OS has it (os/windows `has_keys`): a page's
/// own `document.hasFocus()` is true in a panel that floats while it isn't. A terminal takes its
/// size and colors from the window you're in (src/terminals.ts `hasKeys`).
#[tauri::command]
fn window_keys(window: tauri::WebviewWindow) -> bool {
    panel::has_keys(&window)
}

/// Where the page has the pointer it rests on and its lists scrolled, to compare with macOS and
/// WebKit's drawing side while `[debug] perf_log` is on (pointer.rs).
#[tauri::command]
fn pointer_probe(window: tauri::WebviewWindow, probe: pointer::PageProbe) {
    pointer::compare(&window, probe);
}

/// A right-click menu is on its way up or open.
static MENU_UP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// While a right-click menu is open, its loop on the main thread, which the main thread's
/// watcher leaves out of its lags and samples (`watch_main_thread`).
pub(crate) static MENU_LOOP: perf::Modal = perf::Modal::new();

/// Pops up a menu the page made with `Menu.new`, in place of Tauri's `plugin:menu|popup`, which
/// keeps the page's resource table locked until the menu closes. The menu runs its own loop on
/// the main thread, and the page's other menu commands (`Menu.new`, closing one) run there too
/// and take that lock: one that came in while a menu was opening, from a second right-click,
/// hung the app for good. A menu asked for while another is opening or open (a burst of
/// right-clicks) is dropped; once that one has closed, the next is shown. The menu's closing is
/// awaited rather than waited on: it stays up as long as you leave it, and a thread of the async
/// runtime's few held that long would hold up every other async command.
#[tauri::command]
async fn popup_menu(app: tauri::AppHandle, webview: tauri::Webview, window: tauri::Window, rid: tauri::ResourceId, at: Option<tauri::Position>) -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use tauri::menu::ContextMenu;
    // The table is unlocked again at the end of this statement.
    let menu = webview.resources_table().get::<tauri::menu::Menu<tauri::Wry>>(rid).map_err(|e| e.to_string())?;
    if MENU_UP.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    // Lowers the flag once the menu has closed, or when it never gets to open.
    struct Up;
    impl Drop for Up {
        fn drop(&mut self) {
            MENU_UP.store(false, Ordering::Release);
        }
    }
    let up = Up;
    let shown = answer_from(
        |show| app.run_on_main_thread(show).map_err(|e| e.to_string()),
        move || {
            // On the main thread Tauri shows the menu at once and returns when it has closed, so
            // the flag is down before the click that closed it reaches the page.
            let shown = MENU_LOOP.run(|| match at {
                Some(at) => menu.popup_at(window, at),
                None => menu.popup(window),
            });
            drop(up);
            shown
        },
    );
    shown.await?.map_err(|e| e.to_string())
}

/// Opens a native folder picker attached to `window`, starting in your home folder, and returns
/// the folders picked as config.toml writes them (`~` for home); empty when cancelled.
#[tauri::command]
async fn pick_folders(window: tauri::Window) -> Result<Vec<String>, String> {
    let home = util::home();
    let picked = os::dialog::pick(window, Some(home.clone()), os::dialog::TO_ADD).await?;
    Ok(os::dialog::tilde_paths(picked, &home))
}

/// Opens a native file picker attached to `window`, where you last were in one, for files to
/// attach to what's being written there, and returns the paths of those picked, which the page
/// keeps as it does dropped ones (`import_attachment`); empty when cancelled. The quick panel, which
/// goes away as it loses the keyboard, stays up under its own (quick.rs `picking`).
#[tauri::command]
async fn pick_files(window: tauri::Window) -> Result<Vec<String>, String> {
    let _held = (window.label() == quick::LABEL).then(|| quick::picking(window.app_handle()));
    let picked = os::dialog::pick(window, None, os::dialog::TO_ATTACH).await?;
    Ok(picked.iter().map(|p| p.to_string_lossy().into_owned()).collect())
}

/// The floating bar's page measured itself.
#[tauri::command]
fn fit_bar(app: tauri::AppHandle, width: f64, height: f64) {
    bar::fit(&app, width, height);
}

/// Brings the main window forward; `reveal` is a session or PR for it to select.
#[tauri::command]
fn show_main(app: tauri::AppHandle, reveal: Option<serde_json::Value>) -> Result<(), String> {
    front::show_main(&app, reveal).map_err(words)
}

/// The link macOS asked Codealong to open (front.rs `open_links`), for the main window's page to
/// show what it names: given once, to that window alone, then none until another is clicked.
#[tauri::command]
fn take_opened_link(window: tauri::Window) -> Option<String> {
    front::take_opened_link(window.label())
}

/// Opens a session from the floating bar, then asks macOS to bring its app forward: a click in the
/// bar doesn't make Codealong the active app.
#[tauri::command]
async fn open_from_bar(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, lane_id: String, target_id: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        if let Some(key) = target_id.strip_prefix("s|").and_then(|t| t.strip_suffix("|hosted")) {
            // Codealong runs it: its panel in the main window is where it lives.
            if let Err(e) = view::call("mark_seen", serde_json::json!({ "keys": [key] })) {
                eprintln!("Couldn't mark {key} seen: {e}");
            }
            return front::show_main(&app, Some(serde_json::json!({ "kind": "session", "laneId": lane_id, "key": key }))).map_err(words);
        }
        open_and_bring(&app, &mirror.board(), &lane_id, &target_id)
    })
    .await?
}

/// Shows a session in the floating bar's peek: for a hover over its pill or a click on a card on
/// the desktop (where the window's page measured it), or with `beside` a click on its row in the
/// main window's PR or todo panel, or with `face` a click on a bot's face on the desktop, which it
/// opens under or over with its tail at the face (`peek::from_face`); with `focus` ready to type
/// into, with `rename` its name ready to change, and with `find` its conversation's find bar open
/// on those words (peek.rs).
#[tauri::command]
async fn peek_open(app: tauri::AppHandle, window: tauri::WebviewWindow, mirror: State<'_, view::Mirror>, floating: State<'_, Floating>, key: String, pill: Option<geometry::PageRect>, beside: Option<bool>, face: Option<bool>, focus: Option<bool>, rename: Option<bool>, find: Option<String>) -> Result<(), String> {
    let mut target = mirror.read(|b| floating.read(b, |shown| peek::target(shown, &key)));
    if target.is_none() {
        let lookup_key = key.clone();
        if let Some(entry) = blocking(move || archived_entry(&lookup_key)).await?? {
            target = Some(mirror.read(|b| peek::target_entry(b, entry.lane, entry.session)));
        }
    }
    let target = target.ok_or_else(|| "That session isn't on the board any more.".to_string())?;
    let target = peek::Target { find, ..target };
    let rename = rename.unwrap_or(false);
    let focus = focus.unwrap_or(false);
    let app_main = app.clone();
    answer_from(
        |run| app_main.run_on_main_thread(run).map_err(|e| e.to_string()),
        move || {
            // Kept on the desktop, it's up already: its own window comes forward, to type into if asked.
            if !rename && kept::raise_session(&app, &key, focus) {
                return Ok(());
            }
            // The pill is in the page of the window that asked, and measured from it: the bar, which
            // reaches past its window while that's cropped, a card on the desktop, or a row in a board
            // window, whose page is under the title bar on Linux and Windows.
            let beside = beside.unwrap_or(false).then(|| window.label().to_string());
            let host = panel::content(&window);
            let pill = pill.and_then(|p| host.map(|host| (host, p)));
            peek::open(&app, target, pill, beside, face.unwrap_or(false), focus || rename, rename).map_err(words)
        },
    )
    .await?
}

/// A session with its worktree and the apps, as the board has them: for a window that doesn't
/// get the board (the floating bar) to build a session's menu on a right-click (menus.ts).
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct SessionAt {
    lane: model::Lane,
    session: model::Session,
    apps: model::AppNames,
}

/// A PR the board lists, with the worktrees that hold it and the ones its sessions are listed
/// under, and the apps: for a window that doesn't get the board (the notch) to show the PR's
/// card with where it lives on this Mac (PrCard.tsx, `prPlaces`).
#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
struct PrAt {
    pr: model::PrItem,
    lanes: Vec<model::Lane>,
    apps: model::AppNames,
}

#[tauri::command(async)]
fn pr_at(mirror: State<'_, view::Mirror>, key: String) -> Option<PrAt> {
    mirror.read(|b| {
        let pr = b.prs.iter().find(|p| p.key == key)?.clone();
        let lanes = b.lanes.iter().filter(|l| pr.lanes.contains(&l.id) || pr.sessions.iter().any(|s| s.lane == l.id)).cloned().collect();
        Some(PrAt { pr, lanes, apps: b.apps.clone() })
    })
}

#[tauri::command]
async fn session_at(mirror: State<'_, view::Mirror>, floating: State<'_, Floating>, key: String) -> Result<Option<SessionAt>, String> {
    // From the worktree it runs in, not one it only visits, on whichever Mac it's on; falls back
    // to on-demand archived session lookup when not on the live mirror.
    let found = mirror.read(|b| {
        floating.read(b, |shown| {
            let (lane, session) = shown.session(&key)?;
            Some(SessionAt { lane: lane.clone(), session: session.clone(), apps: b.apps.clone() })
        })
    });
    if found.is_some() {
        return Ok(found);
    }
    let Some(entry) = blocking(move || archived_entry(&key)).await?? else {
        return Ok(None);
    };
    Ok(Some(SessionAt { lane: entry.lane, session: entry.session, apps: mirror.read(|b| b.apps.clone()) }))
}

/// The peek's page is laid out for the open `id`, at this height.
#[tauri::command]
fn peek_ready(app: tauri::AppHandle, id: u64, height: f64) {
    peek::ready(&app, id, Some(height));
}

/// The peek's page changed size while up.
#[tauri::command]
fn peek_fit(app: tauri::AppHandle, height: f64) {
    peek::fit(&app, height);
}

/// A click in the peek: it takes the keyboard.
#[tauri::command]
fn peek_focus(app: tauri::AppHandle) {
    peek::take_keys(&app);
}

#[tauri::command]
fn peek_hide(app: tauri::AppHandle) {
    peek::hide(&app);
}

/// You're dragging the peek's edge: it takes that size (peek.rs).
#[tauri::command]
fn peek_resize(app: tauri::AppHandle, width: f64, height: f64) {
    peek::resize(&app, width, height);
}

/// You're dragging the peek by its header, and the pointer has gone this far since the button went
/// down: from here the peek goes where the pointer takes it, and it's kept on the desktop where
/// the button comes up (peek.rs).
#[tauri::command]
fn peek_drag(app: tauri::AppHandle, dx: f64, dy: f64) {
    peek::drag(&app, dx, dy);
}

/// Keeps the session the peek shows on the desktop, in a window of its own where the peek is
/// (kept.rs): its Keep button, or its edge dragged and let go. Its header dragged and let go
/// keeps it from the engine (`peek::drag`).
#[tauri::command]
fn keep_session(app: tauri::AppHandle) -> Result<(), String> {
    kept::keep_peeked(&app).map_err(words)
}

/// The session a kept window shows, for its page.
#[tauri::command]
fn kept_session(app: tauri::AppHandle, window: tauri::Window) -> Option<String> {
    kept::session(&app, window.label())
}

/// A kept session's page has laid it out: its window shows.
#[tauri::command]
fn kept_ready(app: tauri::AppHandle, window: tauri::Window) {
    kept::ready(&app, window.label());
}

/// A click in a kept session: it takes the keyboard.
#[tauri::command]
fn kept_focus(app: tauri::AppHandle, window: tauri::Window) {
    kept::take_keys(&app, window.label());
}

/// You're dragging a kept session's edge: its window takes that size.
#[tauri::command]
fn kept_resize(app: tauri::AppHandle, window: tauri::Window, width: f64, height: f64) {
    kept::resize(&app, window.label(), width, height);
}

/// Takes a kept session off the desktop; that closes the window it came from.
#[tauri::command(async)]
fn kept_close(app: tauri::AppHandle, window: tauri::Window) {
    kept::close(&app, window.label());
}

/// Pops a session out of the window that asked (its panel in the main window) into a window of
/// its own beside it (kept.rs `pop_session`), or brings the one it has forward, with the keyboard
/// if `keys`.
#[tauri::command]
fn session_window(app: tauri::AppHandle, window: tauri::WebviewWindow, key: String, keys: Option<bool>) -> Result<(), String> {
    kept::pop_session(&app, key, panel::frame(&window), keys.unwrap_or(false)).map_err(words)
}

/// The sessions kept in windows of their own; `session-windows` events say when that changes.
#[tauri::command]
fn session_windows(app: tauri::AppHandle) -> Vec<String> {
    kept::sessions(&app)
}

/// Pops a session's side conversation out into a window of its own beside the window that asked
/// (kept.rs `pop_side`), or brings the one it has forward, with the keyboard if `keys`.
#[tauri::command]
fn side_window(app: tauri::AppHandle, window: tauri::WebviewWindow, key: String, keys: Option<bool>) -> Result<(), String> {
    kept::pop_side(&app, key, panel::frame(&window), keys.unwrap_or(false)).map_err(words)
}

/// The sessions whose side conversations have windows of their own; `side-windows` events say
/// when that changes.
#[tauri::command]
fn side_windows(app: tauri::AppHandle) -> Vec<String> {
    kept::sides(&app)
}

/// Pops a session's terminal out of the drawer under its box into a window of its own beside the
/// window that asked (kept.rs `pop_terminal`), or brings the one it has forward, with the keyboard
/// if `keys`.
#[tauri::command]
fn terminal_window(app: tauri::AppHandle, window: tauri::WebviewWindow, key: String, id: String, keys: Option<bool>) -> Result<(), String> {
    kept::pop_terminal(&app, key, id, panel::frame(&window), keys.unwrap_or(false)).map_err(words)
}

/// Puts a popped-out terminal back in its drawer: its window closes.
#[tauri::command(async)]
fn terminal_put_back(app: tauri::AppHandle, id: String) {
    kept::put_back_terminal(&app, &id);
}

/// The terminals that have windows of their own; `terminal-windows` events say when that changes.
#[tauri::command]
fn terminal_windows(app: tauri::AppHandle) -> Vec<String> {
    kept::terminals(&app)
}

/// The terminal a kept window shows, for its page.
#[tauri::command]
fn kept_terminal(app: tauri::AppHandle, window: tauri::Window) -> Option<String> {
    kept::terminal(&app, window.label())
}

/// What the floating bar shows, for its first render; after that it gets `bar-feed` events.
#[tauri::command(async)]
fn bar_feed(mirror: State<'_, view::Mirror>, floating: State<'_, Floating>) -> barfeed::BarFeed {
    mirror.read(|b| floating.read(b, barfeed::feed))
}


/// What's pinned to the desktop, for the windows' menus; after that they get `desktop-pins` events.
#[tauri::command]
fn desktop_pins(app: tauri::AppHandle) -> Vec<desktop::Pinned> {
    desktop::pinned(&app)
}

/// Pins a session, worktree or todo to the desktop, or brings its card up (desktop.rs).
#[tauri::command(async)]
fn pin_to_desktop(app: tauri::AppHandle, pin: desktop::Pinned) -> Result<(), String> {
    desktop::pin(&app, pin, None).map(|_| ()).map_err(|e| format!("Couldn't pin it to the desktop: {e}"))
}

/// A thing is being dragged out of the window that asks (a pill off the bar, a row out of a list,
/// a result out of the quick panel): its card follows the pointer onto the desktop (desktop.rs
/// `drag_out`).
#[tauri::command]
fn drag_to_desktop(app: tauri::AppHandle, window: tauri::Window, pin: desktop::Pinned) {
    desktop::drag_out(&app, pin, window.label());
}

/// Takes a card off the desktop; from the card's own menu, that closes the window it came from.
#[tauri::command(async)]
fn unpin_from_desktop(app: tauri::AppHandle, pin: desktop::Pinned) {
    desktop::unpin(&app, &pin);
}

/// What a desktop card shows, for its first render; after that it gets `desktop-feed` events.
#[tauri::command]
fn desktop_feed(app: tauri::AppHandle, window: tauri::Window, mirror: State<'_, view::Mirror>, floating: State<'_, Floating>) -> Option<desktop::Feed> {
    mirror.read(|b| floating.read(b, |shown| desktop::feed_for(&app, window.label(), shown)))
}

/// A desktop card's page measured itself, and says which of its points stays in place (a bot's
/// face, as the bubble over it opens and closes: desktop.rs `fitted`).
#[tauri::command]
fn fit_desktop(app: tauri::AppHandle, window: tauri::Window, width: f64, height: f64, keep: Option<(f64, f64)>) {
    desktop::fit(&app, window.label(), width, height, keep);
}

/// The pointer came onto a desktop card or left it: a session's card shows lines to the cards of
/// the sessions it came from or that came of it (lineage.rs).
#[tauri::command(async)]
fn desktop_hover(app: tauri::AppHandle, window: tauri::Window, on: bool) {
    lineage::hover(&app, window.label(), on);
}

/// What the window of lines between desktop cards shows, for its first render; after that it gets
/// `lineage-feed` events.
#[tauri::command]
fn lineage_feed(app: tauri::AppHandle) -> lineage::Feed {
    lineage::current(&app)
}

/// Opens the quick panel for what a window asks (a worktree, a todo, a prompt), or brings it
/// back after a failed start. `improve: true` opens it to improve Codealong itself, with pictures
/// of the windows (improve.rs).
#[tauri::command]
fn show_quick(app: tauri::AppHandle, context: Option<serde_json::Value>) {
    let context = context.unwrap_or(serde_json::Value::Null);
    if context.get("improve").and_then(serde_json::Value::as_bool) == Some(true) {
        improve::open(&app, context);
    } else {
        quick::open(&app, context);
    }
}

#[tauri::command]
fn hide_quick(app: tauri::AppHandle) {
    quick::hide(&app);
}

/// The microphone buttons, the quick panel's and a session's box's: talking to what you're
/// looking at as the key held to talk does (dictation.rs), begun with `on` and ended without, so
/// it needs no key held. Shift down as it ends starts a session with what was said in the quick
/// panel, as it does as the key comes up. With `drop`, the press of that id (`Talk::id`) ends
/// with what it heard put nowhere, begun by the key or the button: the panel asks that of the
/// press it was hearing as it's put away, a box of the one it began as it goes. Says the id of
/// a press begun.
#[tauri::command]
fn talk(app: tauri::AppHandle, on: bool, drop: Option<u64>) -> Result<Option<u64>, String> {
    let cfg = config::current().map_err(words)?;
    listen::turned_on(&cfg).map_err(words)?;
    if let Some(id) = drop {
        dictation::drop_press(&app, id);
    } else if on {
        return Ok(dictation::click(&app));
    } else {
        dictation::release(&app);
    }
    Ok(None)
}

/// The quick panel's page is laid out for the open it was asked for, at this height.
#[tauri::command]
fn quick_ready(app: tauri::AppHandle, height: f64) {
    quick::ready(&app, Some(height));
}

/// Brings up the window that works through what waits on you (waiting.rs), on a session or PR
/// waiting on your review when the context names one (`key`).
#[tauri::command]
fn show_waiting(app: tauri::AppHandle, context: Option<serde_json::Value>) {
    waiting::open(&app, context.unwrap_or(serde_json::Value::Null));
}

/// What the latest open of the waiting window asked for, for its page as it comes up.
#[tauri::command]
fn waiting_asked(app: tauri::AppHandle) -> serde_json::Value {
    waiting::asked(&app)
}

/// Brings up the window that calls `with`, a session or a bot (call.rs).
#[tauri::command]
async fn open_call(app: tauri::AppHandle, with: String) -> Result<(), String> {
    blocking(move || call::open(&app, with).map_err(words)).await?
}

/// Who the latest call is to, for the call window's page as it comes up.
#[tauri::command]
fn call_asked(app: tauri::AppHandle) -> Option<String> {
    call::asked(&app)
}

/// The call is over, or wasn't made: its window is put away.
#[tauri::command]
fn close_call(app: tauri::AppHandle) {
    call::close(&app);
}

/// A local app owns this start. Never send it to a peer or fall back to an ordinary start.
#[tauri::command]
async fn start_in_app(mirror: State<'_, view::Mirror>, request: crate::session_target::AppStart) -> Result<(), String> {
    let board = mirror.board();
    blocking(move || {
        if let Some(receipt) = crate::session_target::send_with_receipt(&board, request)? {
            if let Err(e) = view::call("note_hosted_session", serde_json::json!({ "receipt": receipt })) {
                eprintln!("Couldn't note hosted session {}: {e}", receipt.key);
            }
        }
        Ok(())
    })
    .await?
}

/// Starts a session from the quick panel, which has already hidden itself, then asks macOS to
/// bring the app it started in forward: the panel never makes Codealong the active app. A
/// worktree on another device starts there, where whatever it opens comes forward.
#[tauri::command]
async fn start_from_quick(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, spec: start::StartSpec, allow_boundary: Option<bool>) -> Result<start::Started, String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let started: start::Started = view::call_as("start_from_quick", serde_json::json!({ "spec": spec, "allowBoundary": allow_boundary }))?;
        if peerfeed::split_remote(&spec.lane_id).is_none() {
            if let Some(bundle) = quick::start_app(spec.place, &mirror.read(|b| b.apps.terminal_id.clone())) {
                front::bring_forward(&app, bundle);
            }
        }
        Ok(started)
    })
    .await?
}

/// One of the shortcuts that work in every app (the quick panel's when `which` is left out) and
/// why it isn't working, if it isn't.
#[tauri::command(async)]
fn quick_shortcut(app: tauri::AppHandle, which: Option<quick::Keys>) -> quick::ShortcutStatus {
    quick::status(&app, which.unwrap_or(quick::Keys::Quick))
}

/// Turns the shortcuts off while Settings records a new one, and back on.
#[tauri::command(async)]
fn pause_quick_shortcut(app: tauri::AppHandle, paused: bool) {
    quick::pause_shortcuts(&app, paused)
}

/// Where the bar shows (floating, in the notch, or off), with the notch it docks into.
#[tauri::command]
fn bar_mode(app: tauri::AppHandle) -> bar::ModeView {
    bar::mode_view(&app)
}

/// The shape the docked bar shows now, in its page's points from the top left, and how far past it
/// the page draws, on each `side` and `under` it: the window takes clicks only on the shape, and at
/// rest is no bigger than what's drawn.
#[tauri::command]
fn notch_shape(app: tauri::AppHandle, x: f64, y: f64, w: f64, h: f64, side: f64, under: f64) {
    bar::set_shape(&app, geometry::PageRect { x, y, w, h }, (side, under));
}

/// The notch itself is being dragged, `dx` across since the button went down: the engine takes
/// the docked bar where the pointer goes and docks it on the screen it's let go on. Whether it
/// started: only a docked bar is dragged.
#[tauri::command]
fn notch_drag(app: tauri::AppHandle, dx: f64) -> bool {
    bar::drag(&app, dx)
}

/// Floats the bar, docks it in the notch, or turns it off.
#[tauri::command]
fn set_bar_mode(app: tauri::AppHandle, mode: bar::Mode) {
    bar::set_mode(&app, mode);
}

/// Keeps the bar docked in the notch open, or lets it close when the pointer leaves.
#[tauri::command]
fn set_notch_open(app: tauri::AppHandle, keep: bool) {
    bar::set_keep_open(&app, keep);
}

/// The bar docked in the notch shows a session under its pills and takes the keyboard for it, or
/// has put it away and hands the keyboard back to the app you're in.
#[tauri::command]
fn notch_keys(app: tauri::AppHandle, on: bool) {
    bar::set_keys(&app, on);
}

/// Keeps the session the docked bar shows on the desktop, in a window of its own where its card
/// is (kept.rs): the card as the bar's page measured it, in its own points from the top left.
#[tauri::command]
fn keep_notch_session(app: tauri::AppHandle, window: tauri::WebviewWindow, key: String, x: f64, y: f64, w: f64, h: f64) -> Result<(), String> {
    let host = panel::content(&window).ok_or_else(|| "The bar isn't there.".to_string())?;
    let card = geometry::PageRect { x, y, w, h }.to_screen(host);
    kept::keep(&app, key, card, true).map(|_| ()).map_err(words)
}

/// Opens a PR in Codex's review.
#[tauri::command]
async fn review_in_codex(url: String) -> Result<(), String> {
    blocking(move || launch::open_codex(&launch::codex_review_url(&url)).map_err(words)).await?
}

/// Opens a web link (in a conversation, a PR's description) in the browser: one into a
/// worktree's app in the Chrome profile its preview opens in, a page a session made in the one
/// its account names (`engine::open_link`). With `account`, a link a session on that account asks
/// you to open (`Pending::link`) goes to the profile signed in to it (`engine::open_link_for`).
#[tauri::command]
async fn open_url(mirror: State<'_, view::Mirror>, url: String, account: Option<String>) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        web_link(&url)?;
        mirror
            .read(|b| match account.as_deref() {
                Some(account) => engine::open_link_for(b, &url, account),
                None => engine::open_link(b, &url),
            })
            .map_err(words)
    })
    .await?
}

/// Only web links open from the windows: a link in a transcript is the agent's to write.
fn web_link(url: &str) -> Result<(), String> {
    if url.starts_with("https://") || url.starts_with("http://") {
        Ok(())
    } else {
        Err("Only web links open from here.".into())
    }
}

/// Chrome and Aside Browser profiles, ordered with `[apps] browser` first, for a link's menu
/// (src/menus.ts `linkMenu`) and browser profile pickers.
#[tauri::command]
async fn chrome_profiles() -> Result<Vec<chrome::Profile>, String> {
    blocking(|| {
        let preferred = config::current().ok().and_then(|c| chrome::Browser::from_id(&c.apps.browser));
        Ok(chrome::all_profiles(preferred))
    })
    .await?
}

/// Opens a web link in one of Chrome's or Aside's profiles, by its folder (`chrome::Profile::dir`)
/// and browser (`chrome::Profile::browser`, defaulting to Chrome), as a link's menu offers.
#[tauri::command]
async fn open_in_chrome(url: String, dir: String, browser: Option<chrome::Browser>) -> Result<(), String> {
    blocking(move || {
        web_link(&url)?;
        let which = browser.unwrap_or_default();
        let profile = chrome::profiles_of(which).into_iter().find(|p| p.dir == dir).ok_or_else(|| format!("{} no longer has the profile in {dir}.", which.word()))?;
        chrome::open(&url, &profile).map_err(words)
    })
    .await?
}

/// Opens a schedule a harness keeps (schedules/harnesses.rs `Kept::link`) in its app. It can wait
/// on the app to come forward.
#[tauri::command]
async fn open_harness_link(harness: model::Harness, url: String) -> Result<(), String> {
    blocking(move || harness::adapter(harness).open_link(&url).map_err(words)).await?
}

/// Opens one of a PR's changed files in your editor, as a diff or at a line (prdiff.rs). It can
/// wait on GitHub for the file's two sides.
#[tauri::command]
async fn open_pr_file(mirror: State<'_, view::Mirror>, ask: prdiff::Ask) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let place = mirror.read(|b| prdiff::place(b, &ask.pr)).map_err(words)?;
        let cfg = config::current().map_err(words)?;
        prdiff::open(place, &cfg.apps.editor, &ask).map_err(words)
    })
    .await?
}

/// Runs a command you ran for a session (led by `!` in its box, or with `block` Run on a shell
/// block in its conversation) in a terminal under the session, or a new tab of your terminal as
/// `[apps] run_in` says, in `folder`, and has the session told what it printed once it ends
/// (actions.rs `run_command`, run by the server). Says how it went, in a sentence.
#[tauri::command]
async fn run_command(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, key: String, folder: String, text: String, block: bool, fresh: Option<bool>) -> Result<String, String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let said: String = view::call_as("run_command", serde_json::json!({ "key": key, "folder": folder, "text": text, "block": block, "fresh": fresh.unwrap_or(false) }))?;
        // In a terminal of Codealong's own it shows under the session (terminal.rs `start`), and
        // your terminal app stays where it is.
        if mirror.read(|b| b.apps.run_in) == config::RunIn::Terminal {
            bring_terminal_forward(&app, &mirror, &key);
        }
        Ok(said)
    })
    .await?
}

/// Brings your terminal forward after the server opened a tab in it for session `key`: a program in
/// the background, the server can't bring an app forward, where the app you clicked in can
/// (front.rs `bring_forward`). Not for a session on another device, which opens there.
fn bring_terminal_forward(app: &tauri::AppHandle, mirror: &view::Mirror, key: &str) {
    if peerfeed::split_remote(key).is_some() {
        return;
    }
    if let Some(bundle) = launch::bundle_id(&mirror.read(|b| b.apps.terminal_id.clone())) {
        front::bring_forward(app, bundle);
    }
}

/// Goes on with a session that isn't running where `resume` says, as the server does it
/// (calls.rs `resume_session`), then brings forward the app it went on in.
#[tauri::command]
async fn resume_session(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, key: String, resume: start::ResumeIn, prompt: Option<String>, done_after: Option<bool>) -> Result<api::Sent, String> {
    let place = resume.place;
    place_cmd::call_and_front(app, mirror.inner().clone(), key.clone(), place, move || view::call_as("resume_session", serde_json::json!({ "key": key, "resume": resume, "prompt": prompt, "doneAfter": done_after }))).await
}

/// Moves a session to another place (`calls.rs` `switch_session_place`), then brings forward the
/// app it went on in. One that's busy and moves once it's free (`later`, placemove.rs) brings
/// nothing forward: it goes on there later, out of your way.
#[tauri::command]
async fn switch_session_place(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, key: String, place: start::Place, later: Option<bool>, stop: Option<bool>) -> Result<api::Sent, String> {
    let args = serde_json::json!({ "key": key, "place": place, "later": later, "stop": stop });
    if later == Some(true) {
        return blocking(move || view::call_as("switch_session_place", args)).await?;
    }
    place_cmd::call_and_front(app, mirror.inner().clone(), key, place, move || view::call_as("switch_session_place", args)).await
}

/// Forks a session as the server does it (calls.rs `fork_session`), then brings your terminal
/// forward for a copy that went on in one: neither `background` nor from a prompt's cursor, whose
/// copies run out of sight or in Codealong.
#[tauri::command]
async fn fork_session(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, key: String, background: Option<bool>, prompt: Option<String>, from: Option<u64>, side: Option<String>) -> Result<start::Started, String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let in_a_terminal = from.is_none() && background != Some(true);
        let started: start::Started = view::call_as("fork_session", serde_json::json!({ "key": key, "background": background, "prompt": prompt, "from": from, "side": side }))?;
        if in_a_terminal {
            bring_terminal_forward(&app, &mirror, &key);
        }
        Ok(started)
    })
    .await?
}

/// Signs an account in, in a new terminal the server opens, then brings that terminal forward.
#[tauri::command]
async fn sign_in(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, name: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        view::call("sign_in", serde_json::json!({ "name": name }))?;
        if let Some(bundle) = launch::bundle_id(&mirror.read(|b| b.apps.terminal_id.clone())) {
            front::bring_forward(&app, bundle);
        }
        Ok(())
    })
    .await?
}

/// Plays a sound `[sounds]` can name, at a volume in percent: Settings' play button.
#[tauri::command]
async fn play_sound(name: String, volume: u32) -> Result<(), String> {
    blocking(move || sounds::play(&name, volume).map_err(words)).await?
}

/// What the app's start waits on while the windows have no board yet, with this machine's load
/// read now (view.rs `server_wait`): None once the server's board is in.
#[tauri::command]
fn server_wait() -> Option<view::ServerWait> {
    view::server_wait()
}

/// Stops waiting on Codealong's server switching to this build: it's ended, with the agents and
/// terminals it carries over, and a fresh one starts (serve.rs `start_fresh`). The loading screen's
/// Start fresh, once a switch has gone on a while.
#[tauri::command]
fn start_server_fresh() {
    serve::start_fresh();
}

/// The local DNS notice's button. The window supplies neither the host nor the command.
#[tauri::command]
async fn flush_dns(mirror: State<'_, view::Mirror>) -> Result<String, String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let board = mirror.board();
        if !board.notices.iter().any(|n| n.key == "dns") {
            return Ok("The DNS notice has cleared. Nothing was flushed.".into());
        }
        let addresses: std::collections::BTreeSet<_> = board.lanes.iter()
            .filter(|l| l.device.is_none()).flat_map(|l| &l.sessions)
            .filter(|s| s.visitor.is_none() && !s.archived && s.connection_lost.as_ref().is_some_and(|l| l.continues))
            .filter_map(|s| harness::adapter(s.harness).api_address()).collect();
        os::dns::flush_if_needed(&addresses.into_iter().collect::<Vec<_>>()).map_err(words)
    }).await?
}

/// Where automatic updates stand, for Settings and the sidebar (updates.rs).
#[tauri::command]
fn update_status(app: tauri::AppHandle) -> updates::View {
    updates::view(&app)
}

/// Looks for a newer release now; `update-status` events say how it goes.
#[tauri::command]
fn check_for_updates(app: tauri::AppHandle) {
    updates::check_soon(&app);
}

/// Quits and opens the version an update put in place, or installs the one it kept first
/// (updates.rs `restart`): what comes back is why that couldn't be.
#[tauri::command]
async fn restart_to_update(app: tauri::AppHandle) -> Result<(), String> {
    blocking(move || updates::restart(&app)).await?
}

/// Switches to the build relaunch.sh kept aside while Hold new builds is on (held.rs): starts
/// `relaunch.sh --switch`, which quits this app a moment later and opens that build.
#[tauri::command]
async fn switch_build() -> Result<(), String> {
    blocking(crate::held::switch).await?
}

/// Whether the app opens when you log in, as the system has it (os/login): Settings › General.
#[tauri::command]
async fn open_at_login(app: tauri::AppHandle) -> Result<os::login::AtLogin, String> {
    blocking(move || os::login::status(&app)).await
}

/// Has the app open when you log in, or not; how it stands after.
#[tauri::command]
async fn set_open_at_login(app: tauri::AppHandle, on: bool) -> Result<os::login::AtLogin, String> {
    blocking(move || os::login::set(&app, on).map_err(words)).await?
}

/// Whether a terminal's app is kept awake behind other windows (os/naps.rs), as the system has
/// it: Settings › General. None for one macOS doesn't nap: tmux, or any off macOS.
#[tauri::command]
async fn terminal_awake(terminal: String) -> Option<bool> {
    blocking(move || launch::bundle_id(&terminal).and_then(os::naps::awake)).await.ok().flatten()
}

/// Keeps a terminal's app awake behind other windows, or lets macOS nap it again, from the next
/// time it opens; how it stands after.
#[tauri::command]
async fn set_terminal_awake(terminal: String, awake: bool) -> Result<Option<bool>, String> {
    blocking(move || {
        let bundle = launch::bundle_id(&terminal).ok_or_else(|| format!("{} isn't an app macOS naps.", launch::terminal_name(&terminal)))?;
        os::naps::keep_awake(bundle, awake).map_err(words)?;
        Ok(os::naps::awake(bundle))
    })
    .await?
}

/// Opens a repo's `.codealong/config.toml` from its main checkout in the editor.
#[tauri::command]
async fn open_team_file(mirror: State<'_, view::Mirror>, repo: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || mirror.read(|b| engine::open_team_file(b, &repo)).map_err(words)).await?
}

/// A link code as a QR code (SVG) of the link the phone app opens, so a phone's camera links it.
#[tauri::command]
fn link_code_qr(code: String) -> Result<String, String> {
    link_qr_svg(&code)
}

pub(crate) fn link_qr_svg(code: &str) -> Result<String, String> {
    let qr = qrcode::QrCode::new(irohnet::link_url(code).as_bytes()).map_err(|e| e.to_string())?;
    Ok(qr.render::<qrcode::render::svg::Color>().min_dimensions(176, 176).dark_color(qrcode::render::svg::Color("#000000")).light_color(qrcode::render::svg::Color("#ffffff")).build())
}

/// Shows another of your Macs' screens in Screen Sharing (screens.rs `show`). `screen` is where the
/// engine said it is (`DeviceView::screen`).
#[tauri::command]
async fn open_screen(app: tauri::AppHandle, name: String, screen: peers::DeviceScreen) -> Result<(), String> {
    blocking(move || screens::show(&app, &name, &screen).map_err(words)).await?
}

/// Starts a session in a worktree, as the server does it (calls.rs `start_session`), then brings
/// the app it started in forward, as an open from the main window does (`open_target`).
#[tauri::command]
async fn start_session(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, spec: start::StartSpec) -> Result<start::Started, String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let started: start::Started = view::call_as("start_session", serde_json::json!({ "spec": spec }))?;
        if peerfeed::split_remote(&spec.lane_id).is_none() {
            if let Some(bundle) = quick::start_app(spec.place, &mirror.read(|b| b.apps.terminal_id.clone())) {
                front::bring_forward(&app, bundle);
            }
        }
        Ok(started)
    })
    .await?
}

/// Whether `label` is a floating or dedicated conversation window (peek, kept, notch, waiting)
/// that stays open to follow a moved session instead of yielding focus to a terminal or external
/// app.
pub(crate) fn is_conversation_window(label: &str) -> bool {
    label == peek::LABEL || label == bar::LABEL || label == waiting::LABEL || label.starts_with(kept::PREFIX)
}

/// Finds the session `from` moved to on `board`: `known` when the launch returned its key right
/// away, else, of the sessions not already on the board in `before`, the copy the engine says it
/// moved to (`Session::moved_to`) or the newest non-archived fork whose `origin.key == from`
/// (matched asynchronously by `origins::pending_handoff`). A copy that goes on with the start of
/// the session it left is noted as started by that one's starter, not as its fork (origins.rs
/// `carried_start`), so only the move says it's this one's (handoff.ts `findMovedCopy`).
pub(crate) fn find_moved_copy(board: &model::Board, from: &str, known: Option<&str>, before: &std::collections::HashSet<String>) -> Option<String> {
    if let Some(copy) = known {
        return board.session(copy).map(|_| copy.to_string());
    }
    let moved = board.session(from).and_then(|(_, s)| s.moved_to.as_deref()).filter(|to| !before.contains(*to));
    if let Some(to) = moved.filter(|to| board.session(to).is_some_and(|(_, s)| !s.archived && s.visitor.is_none())) {
        return Some(to.to_string());
    }
    board
        .lanes
        .iter()
        .flat_map(|l| &l.sessions)
        .filter(|s| {
            s.key != from
                && !s.archived
                && s.visitor.is_none()
                && !before.contains(&s.key)
                && s.origin.as_ref().is_some_and(|o| o.key == from && o.how == model::OriginHow::Fork)
        })
        .max_by_key(|s| s.started_at.unwrap_or(s.last_activity))
        .map(|s| s.key.clone())
}

/// Moves or hands off a session to another account (same harness or cross-provider), or with
/// `lane` to that worktree, as the server does it (calls.rs `move_session`). Unless `keep` is
/// true, its card on the desktop and its kept window follow the copy once the board has it.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
async fn move_session(
    app: tauri::AppHandle,
    window: tauri::Window,
    mirror: State<'_, view::Mirror>,
    key: String,
    account: Option<String>,
    lane: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    place: Option<start::Place>,
    prompt: Option<String>,
    keep: Option<bool>,
) -> Result<start::Started, String> {
    let mirror = mirror.inner().clone();
    let kept = keep.unwrap_or(false);
    let stay_in_codealong = lane.is_none() && is_conversation_window(window.label());
    blocking(move || {
        let before: std::collections::HashSet<String> = if !kept && lane.is_none() {
            mirror.read(|b| {
                b.lanes
                    .iter()
                    .flat_map(|l| &l.sessions)
                    .filter(|s| s.origin.as_ref().is_some_and(|o| o.key == key && o.how == model::OriginHow::Fork))
                    .map(|s| s.key.clone())
                    .collect()
            })
        } else {
            std::collections::HashSet::new()
        };
        let started: start::Started = view::call_as(
            "move_session",
            serde_json::json!({ "key": key, "account": account, "lane": lane, "model": model, "effort": effort, "place": place, "prompt": prompt, "keep": keep }),
        )?;
        // Bring the terminal or target app forward when the new session opens in one, unless the
        // move came from a conversation window that stays up to follow the copy.
        if !stay_in_codealong {
            match place {
                Some(start::Place::Codealong | start::Place::Background) => {}
                Some(p) => {
                    if let Some(bundle) = quick::start_app(p, &mirror.read(|b| b.apps.terminal_id.clone())) {
                        front::bring_forward(&app, bundle);
                    }
                }
                None if lane.is_some() => bring_terminal_forward(&app, &mirror, &key),
                None => {
                    // Only bring the terminal forward when the started message says it went to one.
                    if started.message.as_deref().is_some_and(|m| m.contains("terminal") || m.contains(&mirror.read(|b| b.apps.terminal.clone()))) {
                        bring_terminal_forward(&app, &mirror, &key);
                    }
                }
            }
        }
        if !kept {
            let known = started.key.clone().filter(|c| *c != key);
            if known.is_some() || lane.is_none() {
                std::thread::spawn(move || {
                    let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
                    let copy = loop {
                        if let Some(found) = mirror.read(|b| find_moved_copy(b, &key, known.as_deref(), &before)) {
                            break found;
                        }
                        if std::time::Instant::now() > until {
                            return;
                        }
                        std::thread::sleep(std::time::Duration::from_millis(500));
                    };
                    desktop::follow(&app, &key, &copy);
                    kept::follow(&app, &key, &copy);
                });
            }
        }
        Ok(started)
    })
    .await?
}

/// The main window's answer to a `codealong board …` request (boards.rs `ask`).
#[tauri::command]
fn board_answer(id: u64, result: serde_json::Value, error: Option<String>) {
    board_ask::answer(id, error.map_or(Ok(result), Err));
}

/// A schedule's time as it's being written: in words, and its next few times.
#[tauri::command]
fn schedule_times(rule: String) -> schedules::Times {
    schedules::times(&rule, util::now_ms(), &schedules::rule::Local)
}

/// Keeps a file pasted or picked into a description or a prompt. The window sends its bytes as
/// they are, not as JSON, and its name in `x-name` (URL-encoded, as headers are ASCII); the reply
/// says how text refers to it. A photo can take `sips` a second or more to make an image a window
/// shows (`attachments::converted`), so both run on the blocking pool.
#[tauri::command]
async fn save_attachment(request: tauri::ipc::Request<'_>) -> Result<attachments::Attachment, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("That wasn't a file.".into());
    };
    let bytes = bytes.clone();
    let name = request.headers().get("x-name").and_then(|v| v.to_str().ok()).and_then(|v| urlencoding::decode(v).ok()).map(|v| v.into_owned()).unwrap_or_default();
    blocking(move || attachments::keep(&bytes, &name).map_err(words)).await?
}

/// A file chosen in Projects, sent as raw bytes as for a pasted picture.
#[tauri::command]
async fn save_project_picture(request: tauri::ipc::Request<'_>) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("That wasn't a picture.".into());
    };
    let bytes = bytes.clone();
    blocking(move || crate::emblems::keep_project_picture(&bytes).map_err(words)).await?
}

/// Keeps a copy of a file dropped from the Finder.
#[tauri::command]
async fn import_attachment(path: String) -> Result<attachments::Attachment, String> {
    blocking(move || attachments::import(std::path::Path::new(&path)).map_err(words)).await?
}

/// Text with its attachments as full paths, for copying a todo as a prompt.
#[tauri::command]
fn expand_attachments(text: String) -> String {
    attachments::expand(&text, attachments::Style::Path)
}

/// Opens a kept attachment in the app that opens its kind (Preview for an image, say).
#[tauri::command]
async fn open_attachment(path: String) -> Result<(), String> {
    blocking(move || {
        let file = attachments::locate(&path).ok_or("That isn't one of Codealong's attachments.")?;
        if !file.exists() {
            return Err("That attachment is gone: it's cleared 30 days after no todo uses it.".into());
        }
        launch::open_url(&file.to_string_lossy()).map_err(words)
    })
    .await?
}

/// Puts a picture a window shows on the clipboard, for Copy image in its menu: a kept one
/// (`images/<name>`, fetched here from its device before it showed) or one a conversation names
/// on this Mac.
#[tauri::command]
async fn copy_image(path: String) -> Result<(), String> {
    blocking(move || {
        let file = attachments::locate(&path).unwrap_or_else(|| util::expand(&path));
        if !file.exists() {
            return Err("That picture isn't on this machine any more.".into());
        }
        os::system::copy_image(&file).map_err(words)
    })
    .await?
}

/// Opens a file a conversation names on this Mac: one an agent sent you, a file Codex cites, or a
/// path it writes (`~/` is home). Something opening would run is shown in the Finder instead
/// (`launch::open_file`).
#[tauri::command]
async fn open_file(path: String) -> Result<(), String> {
    blocking(move || launch::open_file(&util::expand(&path)).map_err(words)).await?
}

/// Shows a file a conversation names in the Finder, selected.
#[tauri::command]
async fn reveal_file(path: String) -> Result<(), String> {
    blocking(move || launch::reveal_file(&util::expand(&path)).map_err(words)).await?
}

/// Opens a file a conversation names in your editor, at `line` where the path gave one.
#[tauri::command]
async fn edit_file(mirror: State<'_, view::Mirror>, path: String, line: Option<u64>) -> Result<(), String> {
    let editor = mirror.read(engine::your_editor).id;
    blocking(move || launch::edit_file(&editor, &util::expand(&path), line).map_err(words)).await?
}

/// Your editor, which a file's menu names in Open in.
#[tauri::command]
fn your_editor(mirror: State<'_, view::Mirror>) -> config::Profile {
    mirror.read(engine::your_editor)
}

/// Opens a new terminal in your terminal app at `path`, or at its parent folder when `path` is a
/// file.
#[tauri::command]
async fn terminal_file(app: tauri::AppHandle, mirror: State<'_, view::Mirror>, path: String) -> Result<(), String> {
    let mirror = mirror.inner().clone();
    blocking(move || {
        let board = mirror.board();
        engine::terminal_at_file(&board, &util::expand(&path)).map_err(words)?;
        if let Some(bundle) = launch::bundle_id(&engine::your_terminal(&board).id) {
            front::bring_forward(&app, bundle);
        }
        Ok(())
    })
    .await?
}

/// Your terminal (`[apps] terminal`), which a file's menu names.
#[tauri::command]
fn your_terminal(mirror: State<'_, view::Mirror>) -> config::Profile {
    mirror.read(engine::your_terminal)
}

/// What each path a conversation names is on this Mac, a file, a folder or nothing, which the
/// windows ask before making one open on a click. Off the main thread: a path on a network volume
/// can take its time to look up.
#[tauri::command]
async fn path_kinds(paths: Vec<String>) -> Result<Vec<Option<launch::PathKind>>, String> {
    blocking(move || launch::path_kinds(&paths)).await
}

/// What each file a session sent you is here, for a conversation to show it in place, wait for
/// you to ask, or name it alone (sentfiles.rs `states`). Off the main thread, as `path_kinds` is.
#[tauri::command]
async fn sent_files(paths: Vec<String>) -> Result<Vec<sentfiles::State>, String> {
    blocking(move || sentfiles::states(&paths)).await
}

/// What each file a conversation here names is, for the file preview and the names that open it
/// (the engine's sentfile/folder.rs `find`): `roots` are the folders one written without a full
/// path is taken from. Only looked up, so one in a folder macOS protects asks for nothing.
#[tauri::command]
async fn file_look(roots: Vec<String>, files: Vec<api::FileAt>) -> Result<Vec<Option<api::FileEntry>>, String> {
    blocking(move || {
        let roots: Vec<std::path::PathBuf> = roots.iter().map(|r| util::expand(r)).collect();
        files.iter().map(|at| sentfile::find(at, &roots).map(|(path, _)| sentfile::look_up(&path))).collect()
    })
    .await
}

/// What's in a folder a conversation here names, or in one under it. One macOS asks about first
/// says so until `asked`: you clicked to show it.
#[tauri::command]
async fn file_folder(roots: Vec<String>, at: api::FileAt, asked: bool) -> Result<api::FolderList, String> {
    blocking(move || folder_named(&roots, &at).and_then(|(path, root)| sentfile::list(&path, &root, asked))).await?
}

/// All that's under such a folder, by name, for the filter over it.
#[tauri::command]
async fn file_folder_tree(roots: Vec<String>, at: api::FileAt, asked: bool) -> Result<api::FolderTree, String> {
    blocking(move || folder_named(&roots, &at).and_then(|(path, root)| sentfile::tree(&path, &root, asked))).await?
}

/// Where a folder a conversation here names is, and the one nothing listed in it leads out of.
fn folder_named(roots: &[String], at: &api::FileAt) -> Result<(std::path::PathBuf, std::path::PathBuf), String> {
    let roots: Vec<std::path::PathBuf> = roots.iter().map(|r| util::expand(r)).collect();
    sentfile::find(at, &roots).ok_or_else(|| "That folder isn’t on this machine any more.".into())
}

/// A file's text, for the file preview (sentfiles.rs `read_text`).
#[tauri::command]
async fn file_text(path: String, asked: bool) -> Result<sentfiles::FileText, String> {
    blocking(move || sentfiles::read_text(&util::expand(&path), asked)).await?
}

/// A PDF's bytes, for the file preview (sentfiles.rs `read_pdf`), sent raw over Tauri's IPC.
#[tauri::command]
async fn file_pdf(path: String, asked: bool) -> Result<tauri::ipc::Response, String> {
    blocking(move || sentfiles::read_pdf(&util::expand(&path), asked).map(tauri::ipc::Response::new)).await?
}

/// Opens an HTML page to the preview's frame (filepage.rs). `from` says where its assets live.
#[tauri::command]
fn file_page(path: String, asked: bool, from: filepage::PageFrom) -> Result<String, String> {
    filepage::open(util::expand(&path), asked, from)
}

/// Asks for a folder and saves a copy of each file in it, then shows the first in the Finder. The
/// folder, or none where you picked none.
#[tauri::command]
async fn save_copies(window: tauri::Window, files: Vec<String>) -> Result<Option<String>, String> {
    let start = util::home().join("Downloads");
    let picked = os::dialog::pick(window, Some(start), os::dialog::TO_SAVE_IN).await?;
    let Some(folder) = picked.into_iter().next() else { return Ok(None) };
    blocking(move || {
        let saved = sentfiles::save_in(&folder, &files)?;
        if let Some(first) = saved.first() {
            launch::reveal_file(first).map_err(words)?;
        }
        Ok(Some(util::tilde(&folder)))
    })
    .await?
}

/// The app's own commands, handed to `$then`: `tauri::generate_handler` for the handler, and
/// `names_of` for their names. A window's command that isn't one of these goes to the server when
/// it's one of its calls (`forward`).
macro_rules! app_commands {
    ($($then:tt)*) => {
        $($then)*![open_project_window, get_board, open_target, open_config, open_account_settings, editor_icons, perf_mark, page_unfocused, window_keys, pointer_probe, popup_menu, pick_folders, pick_files, fit_bar, show_main, take_opened_link, open_from_bar, peek_open, pr_at, session_at, peek_ready, peek_fit, peek_focus, peek_hide, peek_resize, peek_drag, keep_session, kept_session, kept_ready, kept_focus, kept_resize, kept_close, session_window, session_windows, side_window, side_windows, terminal_window, terminal_put_back, terminal_windows, kept_terminal, bar_feed, desktop_pins, pin_to_desktop, drag_to_desktop, unpin_from_desktop, desktop_feed, fit_desktop, desktop_hover, lineage_feed, show_quick, hide_quick, talk, quick_ready, show_waiting, waiting_asked, open_call, call_asked, close_call, start_in_app, start_from_quick, quick_shortcut, pause_quick_shortcut, bar_mode, notch_shape, notch_drag, set_bar_mode, set_notch_open, notch_keys, keep_notch_session, review_in_codex, open_url, chrome_profiles, open_in_chrome, open_harness_link, open_pr_file, run_command, resume_session, switch_session_place, fork_session, sign_in, play_sound, server_wait, start_server_fresh, flush_dns, update_status, check_for_updates, restart_to_update, switch_build, open_at_login, set_open_at_login, terminal_awake, set_terminal_awake, open_team_file, link_code_qr, open_screen, start_session, move_session, board_answer, schedule_times, save_attachment, save_project_picture, import_attachment, expand_attachments, open_attachment, copy_image, open_file, reveal_file, edit_file, your_editor, terminal_file, your_terminal, path_kinds, sent_files, file_look, file_folder, file_folder_tree, file_text, file_pdf, file_page, save_copies]
    };
}

macro_rules! names_of {
    ($($name:ident),* $(,)?) => {
        &[$(stringify!($name)),*]
    };
}

/// The app's own commands, by name.
pub(crate) const APP_COMMANDS: &[&str] = app_commands!(names_of);

/// Builds the Tauri invoke handler for all app-side commands.
pub(crate) fn invoke_handler() -> impl Fn(tauri::ipc::Invoke) -> bool + Send + Sync + 'static {
    app_commands!(tauri::generate_handler)
}

#[cfg(test)]
pub(crate) struct AppCmdMeta {
    pub name: &'static str,
    pub args: Vec<(&'static str, String, bool)>,
    pub raw_bytes: bool,
    pub result: String,
    /// Normalized Rust wire argument types (`(name, rust_type)`) captured from `manifest()` so
    /// the parity test catches argument type and optionality drift against `#[tauri::command]`.
    pub rust_args: Vec<(&'static str, String)>,
    /// Normalized Rust return type captured from `manifest()` so the parity test catches return
    /// type drift against `#[tauri::command]`.
    pub rust_result: String,
}

/// Mirrors `tauri::Position`'s serde wire format for `popup_menu`'s `at` parameter.
#[cfg(test)]
#[derive(ts_rs::TS)]
#[allow(dead_code)]
enum MenuPosition {
    Logical { x: f64, y: f64 },
    Physical { x: i32, y: i32 },
}

/// Mirrors `tauri::ipc::Response`'s binary wire format (`ArrayBuffer` in `@tauri-apps/api`).
#[cfg(test)]
struct RawResponse;

#[cfg(test)]
impl ts_rs::TS for RawResponse {
    type WithoutGenerics = Self;
    type OptionInnerType = Self;
    fn name(_: &ts_rs::Config) -> String {
        "ArrayBuffer".to_string()
    }
    fn inline(_: &ts_rs::Config) -> String {
        "ArrayBuffer".to_string()
    }
}

/// Compile-time check that `tauri::ResourceId` remains `u32` (as `manifest()` declares for
/// `popup_menu`'s `rid` parameter).
#[cfg(test)]
const _: fn(tauri::ResourceId) -> u32 = |id| id;

/// Strips Rust comments and whitespace from a type expression, and rewrites Tauri wire-only types
/// (`tauri::ResourceId`, `tauri::Position`, `tauri::ipc::Response`) to their manifest TS-backed
/// equivalents (`u32`, `MenuPosition`, `RawResponse`) on exact type-path boundaries.
#[cfg(test)]
fn normalize_rust_type(raw: &str) -> String {
    let compact: String = strip_rust_comments(raw).chars().filter(|c| !c.is_whitespace()).collect();
    replace_type_path(
        &replace_type_path(&replace_type_path(&compact, "tauri::ResourceId", "u32"), "tauri::Position", "MenuPosition"),
        "tauri::ipc::Response",
        "RawResponse",
    )
}

#[cfg(test)]
fn strip_rust_comments(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < bytes.len() {
        if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
            i += 2;
            let mut depth = 1usize;
            while i + 1 < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            out.push(' ');
        } else {
            let ch = src[i..].chars().next().unwrap();
            out.push(ch);
            i += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
fn replace_type_path(compact: &str, needle: &str, replacement: &str) -> String {
    let is_ident = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b':';
    let bytes = compact.as_bytes();
    let mut out = String::with_capacity(compact.len());
    let mut i = 0;
    while i < compact.len() {
        if compact[i..].starts_with(needle) {
            let before_ok = i == 0 || !is_ident(bytes[i - 1]);
            let after = i + needle.len();
            let after_ok = after == bytes.len() || !is_ident(bytes[after]);
            if before_ok && after_ok {
                out.push_str(replacement);
                i = after;
                continue;
            }
        }
        let ch = compact[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(test)]
fn ts_type<T: ts_rs::TS + 'static>(cfg: &ts_rs::Config, v: &mut impl ts_rs::TypeVisitor) -> (String, bool) {
    <T as ts_rs::TS>::visit_generics(v);
    <T as ts_rs::TS>::visit_dependencies(v);
    v.visit::<T>();
    (<T as ts_rs::TS>::name(cfg), <T as ts_rs::TS>::IS_OPTION)
}

#[cfg(test)]
fn ts_return<T: ts_rs::TS + 'static>(cfg: &ts_rs::Config, v: &mut impl ts_rs::TypeVisitor) -> String {
    if std::any::TypeId::of::<T>() == std::any::TypeId::of::<()>() {
        return "void".to_string();
    }
    let (ty, _) = ts_type::<T>(cfg, v);
    ty
}

/// TypeScript metadata for every command in `APP_COMMANDS`, collecting all referenced wire types.
#[cfg(test)]
pub(crate) fn manifest(cfg: &ts_rs::Config, v: &mut impl ts_rs::TypeVisitor) -> Vec<AppCmdMeta> {
    macro_rules! app_cmd {
        ($name:ident($($arg:ident: $ty:ty),* $(,)?) -> $ret:ty) => {{
            #[allow(unused_mut)]
            let mut args = Vec::new();
            #[allow(unused_mut)]
            let mut rust_args = Vec::new();
            $(
                let (ty, opt) = ts_type::<$ty>(cfg, v);
                args.push((stringify!($arg), ty, opt));
                rust_args.push((stringify!($arg), normalize_rust_type(stringify!($ty))));
            )*
            AppCmdMeta {
                name: stringify!($name),
                args,
                raw_bytes: false,
                result: ts_return::<$ret>(cfg, v),
                rust_args,
                rust_result: normalize_rust_type(stringify!($ret)),
            }
        }};
    }
    macro_rules! app_cmd_raw {
        ($name:ident -> $ret:ty) => {{
            AppCmdMeta {
                name: stringify!($name),
                args: Vec::new(),
                raw_bytes: true,
                result: ts_return::<$ret>(cfg, v),
                rust_args: Vec::new(),
                rust_result: normalize_rust_type(stringify!($ret)),
            }
        }};
    }
    vec![
        app_cmd!(open_project_window(project: String, another: Option<bool>) -> ()),
        app_cmd!(get_board() -> model::Board),
        app_cmd!(open_target(lane_id: String, target_id: String) -> ()),
        app_cmd!(open_config() -> ()),
        app_cmd!(open_account_settings(account: String) -> ()),
        app_cmd!(editor_icons() -> Vec<editors::Icon>),
        app_cmd!(perf_mark(line: String) -> ()),
        app_cmd!(page_unfocused() -> ()),
        app_cmd!(window_keys() -> bool),
        app_cmd!(pointer_probe(probe: pointer::PageProbe) -> ()),
        app_cmd!(popup_menu(rid: u32, at: Option<MenuPosition>) -> ()),
        app_cmd!(pick_folders() -> Vec<String>),
        app_cmd!(pick_files() -> Vec<String>),
        app_cmd!(fit_bar(width: f64, height: f64) -> ()),
        app_cmd!(show_main(reveal: Option<serde_json::Value>) -> ()),
        app_cmd!(take_opened_link() -> Option<String>),
        app_cmd!(open_from_bar(lane_id: String, target_id: String) -> ()),
        app_cmd!(peek_open(key: String, pill: Option<geometry::PageRect>, beside: Option<bool>, face: Option<bool>, focus: Option<bool>, rename: Option<bool>, find: Option<String>) -> ()),
        app_cmd!(pr_at(key: String) -> Option<PrAt>),
        app_cmd!(session_at(key: String) -> Option<SessionAt>),
        app_cmd!(peek_ready(id: u64, height: f64) -> ()),
        app_cmd!(peek_fit(height: f64) -> ()),
        app_cmd!(peek_focus() -> ()),
        app_cmd!(peek_hide() -> ()),
        app_cmd!(peek_resize(width: f64, height: f64) -> ()),
        app_cmd!(peek_drag(dx: f64, dy: f64) -> ()),
        app_cmd!(keep_session() -> ()),
        app_cmd!(kept_session() -> Option<String>),
        app_cmd!(kept_ready() -> ()),
        app_cmd!(kept_focus() -> ()),
        app_cmd!(kept_resize(width: f64, height: f64) -> ()),
        app_cmd!(kept_close() -> ()),
        app_cmd!(session_window(key: String, keys: Option<bool>) -> ()),
        app_cmd!(session_windows() -> Vec<String>),
        app_cmd!(side_window(key: String, keys: Option<bool>) -> ()),
        app_cmd!(side_windows() -> Vec<String>),
        app_cmd!(terminal_window(key: String, id: String, keys: Option<bool>) -> ()),
        app_cmd!(terminal_put_back(id: String) -> ()),
        app_cmd!(terminal_windows() -> Vec<String>),
        app_cmd!(kept_terminal() -> Option<String>),
        app_cmd!(bar_feed() -> barfeed::BarFeed),
        app_cmd!(desktop_pins() -> Vec<desktop::Pinned>),
        app_cmd!(pin_to_desktop(pin: desktop::Pinned) -> ()),
        app_cmd!(drag_to_desktop(pin: desktop::Pinned) -> ()),
        app_cmd!(unpin_from_desktop(pin: desktop::Pinned) -> ()),
        app_cmd!(desktop_feed() -> Option<desktop::Feed>),
        app_cmd!(fit_desktop(width: f64, height: f64, keep: Option<(f64, f64)>) -> ()),
        app_cmd!(desktop_hover(on: bool) -> ()),
        app_cmd!(lineage_feed() -> lineage::Feed),
        app_cmd!(show_quick(context: Option<serde_json::Value>) -> ()),
        app_cmd!(hide_quick() -> ()),
        app_cmd!(talk(on: bool, drop: Option<u64>) -> Option<u64>),
        app_cmd!(quick_ready(height: f64) -> ()),
        app_cmd!(show_waiting(context: Option<serde_json::Value>) -> ()),
        app_cmd!(waiting_asked() -> serde_json::Value),
        app_cmd!(open_call(with: String) -> ()),
        app_cmd!(call_asked() -> Option<String>),
        app_cmd!(close_call() -> ()),
        app_cmd!(start_in_app(request: crate::session_target::AppStart) -> ()),
        app_cmd!(start_from_quick(spec: start::StartSpec, allow_boundary: Option<bool>) -> start::Started),
        app_cmd!(quick_shortcut(which: Option<quick::Keys>) -> quick::ShortcutStatus),
        app_cmd!(pause_quick_shortcut(paused: bool) -> ()),
        app_cmd!(bar_mode() -> bar::ModeView),
        app_cmd!(notch_shape(x: f64, y: f64, w: f64, h: f64, side: f64, under: f64) -> ()),
        app_cmd!(notch_drag(dx: f64) -> bool),
        app_cmd!(set_bar_mode(mode: bar::Mode) -> ()),
        app_cmd!(set_notch_open(keep: bool) -> ()),
        app_cmd!(notch_keys(on: bool) -> ()),
        app_cmd!(keep_notch_session(key: String, x: f64, y: f64, w: f64, h: f64) -> ()),
        app_cmd!(review_in_codex(url: String) -> ()),
        app_cmd!(open_url(url: String, account: Option<String>) -> ()),
        app_cmd!(chrome_profiles() -> Vec<chrome::Profile>),
        app_cmd!(open_in_chrome(url: String, dir: String, browser: Option<chrome::Browser>) -> ()),
        app_cmd!(open_harness_link(harness: model::Harness, url: String) -> ()),
        app_cmd!(open_pr_file(ask: prdiff::Ask) -> ()),
        app_cmd!(run_command(key: String, folder: String, text: String, block: bool, fresh: Option<bool>) -> String),
        app_cmd!(resume_session(key: String, resume: start::ResumeIn, prompt: Option<String>, done_after: Option<bool>) -> api::Sent),
        app_cmd!(switch_session_place(key: String, place: start::Place, later: Option<bool>, stop: Option<bool>) -> api::Sent),
        app_cmd!(fork_session(key: String, background: Option<bool>, prompt: Option<String>, from: Option<u64>, side: Option<String>) -> start::Started),
        app_cmd!(sign_in(name: String) -> ()),
        app_cmd!(play_sound(name: String, volume: u32) -> ()),
        app_cmd!(server_wait() -> Option<view::ServerWait>),
        app_cmd!(start_server_fresh() -> ()),
        app_cmd!(flush_dns() -> String),
        app_cmd!(update_status() -> updates::View),
        app_cmd!(check_for_updates() -> ()),
        app_cmd!(restart_to_update() -> ()),
        app_cmd!(switch_build() -> ()),
        app_cmd!(open_at_login() -> os::login::AtLogin),
        app_cmd!(set_open_at_login(on: bool) -> os::login::AtLogin),
        app_cmd!(terminal_awake(terminal: String) -> Option<bool>),
        app_cmd!(set_terminal_awake(terminal: String, awake: bool) -> Option<bool>),
        app_cmd!(open_team_file(repo: String) -> ()),
        app_cmd!(link_code_qr(code: String) -> String),
        app_cmd!(open_screen(name: String, screen: peers::DeviceScreen) -> ()),
        app_cmd!(start_session(spec: start::StartSpec) -> start::Started),
        app_cmd!(move_session(key: String, account: Option<String>, lane: Option<String>, model: Option<String>, effort: Option<String>, place: Option<start::Place>, prompt: Option<String>, keep: Option<bool>) -> start::Started),
        app_cmd!(board_answer(id: u64, result: serde_json::Value, error: Option<String>) -> ()),
        app_cmd!(schedule_times(rule: String) -> schedules::Times),
        app_cmd_raw!(save_attachment -> attachments::Attachment),
        app_cmd_raw!(save_project_picture -> String),
        app_cmd!(import_attachment(path: String) -> attachments::Attachment),
        app_cmd!(expand_attachments(text: String) -> String),
        app_cmd!(open_attachment(path: String) -> ()),
        app_cmd!(copy_image(path: String) -> ()),
        app_cmd!(open_file(path: String) -> ()),
        app_cmd!(reveal_file(path: String) -> ()),
        app_cmd!(edit_file(path: String, line: Option<u64>) -> ()),
        app_cmd!(your_editor() -> config::Profile),
        app_cmd!(terminal_file(path: String) -> ()),
        app_cmd!(your_terminal() -> config::Profile),
        app_cmd!(path_kinds(paths: Vec<String>) -> Vec<Option<launch::PathKind>>),
        app_cmd!(sent_files(paths: Vec<String>) -> Vec<sentfiles::State>),
        app_cmd!(file_look(roots: Vec<String>, files: Vec<api::FileAt>) -> Vec<Option<api::FileEntry>>),
        app_cmd!(file_folder(roots: Vec<String>, at: api::FileAt, asked: bool) -> api::FolderList),
        app_cmd!(file_folder_tree(roots: Vec<String>, at: api::FileAt, asked: bool) -> api::FolderTree),
        app_cmd!(file_text(path: String, asked: bool) -> sentfiles::FileText),
        app_cmd!(file_pdf(path: String, asked: bool) -> RawResponse),
        app_cmd!(file_page(path: String, asked: bool, from: filepage::PageFrom) -> String),
        app_cmd!(save_copies(files: Vec<String>) -> Option<String>),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[derive(Debug, PartialEq, Eq)]
    struct ParsedSig {
        name: String,
        wire_args: Vec<(String, String)>,
        raw_bytes: bool,
        result: String,
    }

    /// Splits a comma-separated list at depth 0 across `<>`, `()`, and `[]`.
    fn split_top_level(s: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut depth = 0usize;
        for ch in s.chars() {
            match ch {
                '<' | '(' | '[' => {
                    depth += 1;
                    cur.push(ch);
                }
                '>' | ')' | ']' => {
                    depth = depth.saturating_sub(1);
                    cur.push(ch);
                }
                ',' if depth == 0 => {
                    if !cur.trim().is_empty() {
                        out.push(cur.trim().to_string());
                    }
                    cur.clear();
                }
                _ => cur.push(ch),
            }
        }
        if !cur.trim().is_empty() {
            out.push(cur.trim().to_string());
        }
        out
    }

    /// Extracts the normalized wire return type from a function's `-> ...` clause (between `)`
    /// and `{` / `where`), unwrapping `Result<T, E>` to `T` and treating an omitted return as `()`.
    fn unwrap_command_return(clause: &str) -> String {
        let trimmed = clause.trim();
        let Some(rest) = trimmed.strip_prefix("->") else {
            return "()".to_string();
        };
        let norm = normalize_rust_type(rest);
        let inner = norm
            .strip_prefix("Result<")
            .or_else(|| norm.strip_prefix("std::result::Result<"))
            .and_then(|s| s.strip_suffix('>'));
        if let Some(args) = inner {
            if let Some(ok_ty) = split_top_level(args).into_iter().next() {
                return normalize_rust_type(&ok_ty);
            }
        }
        norm
    }

    /// Parses every `#[tauri::command]` signature in `app_commands.rs` (name, wire argument names
    /// and normalized Rust types, raw-bytes flag, and unwrapped Rust return type) so `manifest()`
    /// stays 1-to-1 with the actual handlers.
    fn parse_command_sigs(src: &str) -> Vec<ParsedSig> {
        let body = strip_rust_comments(src.split("#[cfg(test)]").next().unwrap_or(src));
        let bytes = body.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while let Some(pos) = body[i..].find("#[tauri::command") {
            let start = i + pos;
            let Some(fn_rel) = body[start..].find("fn ") else { break };
            let fn_pos = start + fn_rel + 3;
            let Some(paren_rel) = body[fn_pos..].find('(') else { break };
            let name = body[fn_pos..fn_pos + paren_rel].trim().to_string();
            let params_start = fn_pos + paren_rel + 1;
            let mut depth = 1usize;
            let mut j = params_start;
            while j < bytes.len() && depth > 0 {
                match bytes[j] {
                    b'(' => depth += 1,
                    b')' => depth -= 1,
                    _ => {}
                }
                j += 1;
            }
            let params_str = &body[params_start..j - 1];
            let mut wire_args = Vec::new();
            let mut raw_bytes = false;
            for part in split_top_level(params_str) {
                if let Some((pname, pty)) = part.split_once(':') {
                    let pty_norm = normalize_rust_type(pty);
                    if pty_norm.starts_with("tauri::ipc::Request<") {
                        raw_bytes = true;
                        continue;
                    }
                    if ["tauri::AppHandle", "tauri::Window", "tauri::WebviewWindow", "tauri::Webview", "State<"]
                        .iter()
                        .any(|inj| pty_norm.starts_with(inj))
                    {
                        continue;
                    }
                    let clean_name = pname.trim().strip_prefix("mut ").unwrap_or(pname.trim()).trim().to_string();
                    wire_args.push((clean_name, pty_norm));
                }
            }
            let Some(brace_rel) = body[j..].find('{') else { break };
            let ret_slice = &body[j..j + brace_rel];
            let ret_before_where = ret_slice.split("where").next().unwrap_or(ret_slice);
            let result = unwrap_command_return(ret_before_where);
            out.push(ParsedSig { name, wire_args, raw_bytes, result });
            i = j + brace_rel;
        }
        out
    }

    fn check_manifest_parity(items: &[AppCmdMeta], src: &str) -> Result<(), String> {
        let parsed = parse_command_sigs(src);
        if parsed.len() != items.len() {
            return Err(format!("parsed #[tauri::command] count ({}) differs from manifest() ({})", parsed.len(), items.len()));
        }
        for (item, sig) in items.iter().zip(parsed.iter()) {
            if item.name != sig.name {
                return Err(format!("command order/name mismatch: manifest has {}, signature has {}", item.name, sig.name));
            }
            if item.raw_bytes != sig.raw_bytes {
                return Err(format!("{}: raw_bytes flag mismatch (manifest {}, signature {})", sig.name, item.raw_bytes, sig.raw_bytes));
            }
            let manifest_args: Vec<(&str, &str)> = item.rust_args.iter().map(|(a, t)| (*a, t.as_str())).collect();
            let sig_args: Vec<(&str, &str)> = sig.wire_args.iter().map(|(a, t)| (a.as_str(), t.as_str())).collect();
            if manifest_args != sig_args {
                return Err(format!("{}: wire args/types differ from #[tauri::command] signature (manifest {:?}, signature {:?})", sig.name, manifest_args, sig_args));
            }
            for ((arg_name, _, is_opt), (_, rust_ty)) in item.args.iter().zip(item.rust_args.iter()) {
                let expect_opt = rust_ty.starts_with("Option<");
                if *is_opt != expect_opt {
                    return Err(format!("{}: optionality mismatch for `{arg_name}` (ts optional={is_opt}, rust type={rust_ty})", sig.name));
                }
            }
            if item.rust_result != sig.result {
                return Err(format!("{}: return type differs from #[tauri::command] signature (manifest {}, signature {})", sig.name, item.rust_result, sig.result));
            }
        }
        Ok(())
    }

    fn build_manifest() -> Vec<AppCmdMeta> {
        let cfg = ts_rs::Config::new().with_large_int("number");
        struct Noop;
        impl ts_rs::TypeVisitor for Noop {
            fn visit<T: ts_rs::TS + 'static + ?Sized>(&mut self) {}
        }
        let mut noop = Noop;
        manifest(&cfg, &mut noop)
    }

    #[test]
    fn manifest_matches_every_app_command_and_its_wire_args() {
        let items = build_manifest();
        let manifest_names: Vec<&str> = items.iter().map(|m| m.name).collect();
        assert_eq!(manifest_names, APP_COMMANDS, "manifest() must list the exact same commands as APP_COMMANDS");
        let unique: BTreeSet<&str> = manifest_names.iter().copied().collect();
        assert_eq!(unique.len(), manifest_names.len(), "duplicate command in APP_COMMANDS");
        check_manifest_parity(&items, include_str!("app_commands.rs")).unwrap();
    }

    #[test]
    fn manifest_parity_rejects_arg_optionality_and_return_type_drift() {
        let items = build_manifest();
        let src = include_str!("app_commands.rs");
        let drift = |from: &str, to: &str| {
            assert!(src.contains(from), "fixture snippet not found in app_commands.rs: {from}");
            check_manifest_parity(&items, &src.replacen(from, to, 1)).unwrap_err()
        };

        // Return Ok-type drift with identical command and arg names.
        let err = drift(
            "fn link_code_qr(code: String) -> Result<String, String>",
            "fn link_code_qr(code: String) -> Result<u32, String>",
        );
        assert!(err.contains("link_code_qr") && err.contains("return type"), "{err}");

        // Unit vs non-unit return type drift.
        let err = drift(
            "fn window_keys(window: tauri::WebviewWindow) -> bool",
            "fn window_keys(window: tauri::WebviewWindow)",
        );
        assert!(err.contains("window_keys") && err.contains("return type"), "{err}");

        // Return optionality drift inside Result<...>.
        let err = drift(
            "-> Result<Option<SessionAt>, String>",
            "-> Result<SessionAt, String>",
        );
        assert!(err.contains("session_at") && err.contains("return type"), "{err}");

        // Argument type drift with identical parameter name.
        let err = drift(
            "fn fit_bar(app: tauri::AppHandle, width: f64, height: f64)",
            "fn fit_bar(app: tauri::AppHandle, width: u32, height: f64)",
        );
        assert!(err.contains("fit_bar") && err.contains("width"), "{err}");

        // Argument optionality drift with identical parameter name.
        let err = drift(
            "project: String, another: Option<bool>",
            "project: String, another: bool",
        );
        assert!(err.contains("open_project_window") && err.contains("another"), "{err}");

        // Tauri wire-mapped argument optionality drift (`Option<tauri::Position>` -> `tauri::Position`).
        let err = drift(
            "rid: tauri::ResourceId, at: Option<tauri::Position>",
            "rid: tauri::ResourceId, at: tauri::Position",
        );
        assert!(err.contains("popup_menu") && err.contains("at"), "{err}");
    }

    #[test]
    fn archived_entry_with_propagates_rpc_errors_instead_of_returning_none() {
        let missing = archived_entry_with("claude:a:1", |_| Ok(codealong_engine::archived::ArchivedPage::default())).unwrap();
        assert!(missing.is_none());

        let err = archived_entry_with("claude:a:1", |_| Err("server disconnected".into())).unwrap_err();
        assert_eq!(err, "server disconnected");
    }

    #[test]
    fn browser_tab_target_resolves_live_without_archive_rpc_and_extracts_archived_key() {
        let live = model::Session::new(model::Harness::Claude, "claude", "live-1");
        let mut lane = model::Lane::new("/r/app", "Northwind", "app");
        lane.sessions.push(live);
        let board = model::Board { lanes: vec![lane], ..Default::default() };

        // Live session tab target skips archived lookup.
        assert_eq!(archived_key_for_target(&board, "/r/app", "s|claude:claude:live-1|tab:id:412"), None);
        // Archived session tab targets extract the exact session key (not `<key>|tab`).
        assert_eq!(archived_key_for_target(&board, "/r/app", "s|claude:claude:arch-1|tab:id:412"), Some("claude:claude:arch-1"));
        assert_eq!(archived_key_for_target(&board, "/r/app", "s|claude:claude:arch-1|tab:url:https%3A%2F%2Fexample.com"), Some("claude:claude:arch-1"));
    }
}
