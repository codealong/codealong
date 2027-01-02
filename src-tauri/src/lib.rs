//! Codealong: every agent runs in a worktree, and every worktree is a lane.
//!
//! This file is the app: its windows, its menus, and the commands the windows invoke that are
//! the app's own (`app_commands!`). The app has no engine. A command that reads or changes what
//! the engine, your devices or Codealong's files hold is the server's, in calls.rs, and the
//! invoke handler hands it over by name (`forward`); a command here reads the board the server
//! publishes through `view::Mirror`. A command without `async` runs on the main thread, so one
//! that can wait on a script, the server, `gh` or curl goes through `blocking`. A command is
//! the app's or the server's; the few in both lists are ones the app does more with (it brings
//! forward what they started), where the app's own runs first and calls the server's. The
//! tests at the foot of the file hold the two lists to that, and keep a command here from
//! asking for an engine it hasn't got.

// CI runs `cargo test --locked --lib` so codealong_lib isn't compiled a second time for main.rs's
// empty test target. Including main.rs here under cfg(test) still type- and warning-checks its
// calls into codealong_lib's public entry points on every engine run at zero extra compile cost.
#[cfg(test)]
extern crate self as codealong_lib;
#[cfg(test)]
#[allow(dead_code)]
mod bin_check {
    include!("main.rs");
}

// Headless engine, system helpers, and peer protocol re-exported so desktop shell modules keep
// referring to `crate::<mod>` cleanly without coupling the engine to Tauri or windowing.
pub(crate) use codealong_engine::{
    api, attachments, barfeed, boards, build_info, calls, chrome, cli, config, ear,
    editors, emblems, engine, geometry, harness, improve_model, install, irohnet, launch, listen,
    load, model, peerfeed, peers, perf, prdiff, procs, schedules, serve, server, session_target, shown, snapshot, sounds, start,
    starting, store, todos, util, views, windowfeed, zoom_scale,
};
#[cfg(test)]
pub(crate) use codealong_engine::{
    cliversion, experiments, ledger, mcp, resets, shortcut, signin, teamfile, training,
};

mod app_commands;
mod bar;
mod board_ask;
mod call;
mod caret;
mod dashpage;
mod filepage;
mod desktop;
mod dictation;
#[cfg(test)]
#[path = "../peer/types/src/fixtures.rs"]
mod fixtures;
mod flash;
mod frames;
mod front;
mod glass;
mod held;
mod improve;
mod kept;
mod lineage;
mod logo;
mod menubar;
mod os;
mod panel;
mod peek;
mod place_cmd;
mod pointer;
mod quick;
mod screens;
mod sentfiles;
mod startup;
mod updates;
mod view;
mod waiting;
// Holds src/types.ts to the model: tests only.
#[cfg(test)]
mod wiretypes;
mod zoom;

use tauri::{Emitter, Manager};
pub(crate) use app_commands::{blocking, APP_COMMANDS};
#[cfg(test)]
use app_commands::{another_window_label, answer_from, find_moved_copy, is_conversation_window, link_qr_svg, project_window_label};
use app_commands::MENU_LOOP;

// Each workspace crate reads the checkout guard so Cargo can't link another worktree's
// build from the shared target directory. The unused constant keeps the path out of the app.
const _CHECKOUT: Option<&str> = option_env!("CODEALONG_CHECKOUT");

/// What the windows that float are cut from beside each board: your other Macs' worktrees
/// (shown.rs `Elsewhere`), and the sound that goes with the bar's feed (sounds.rs). A board and
/// those worktrees each come on their own, so each publishes the bar's feed, the desktop cards and
/// the lines between them with the other's latest (`publish`), under this one lock, so the bar and
/// its sounds go by the feeds in the order they were cut.
#[derive(Clone, Default)]
pub(crate) struct Floating(std::sync::Arc<std::sync::Mutex<(shown::Elsewhere, sounds::Chimer)>>);

impl Floating {
    /// Makes `change` to your other Macs' worktrees, then, with a board, cuts the bar's feed, plays
    /// the sound for what came to wait on you by then (`now`, `Chimer::due`), and sends the bar,
    /// the desktop cards and the lines between them what they show.
    pub(crate) fn publish(&self, app: &tauri::AppHandle, board: Option<&model::Board>, now: i64, change: impl FnOnce(&mut shown::Elsewhere)) {
        let Ok(mut held) = self.0.lock() else { return };
        let (elsewhere, chimer) = &mut *held;
        change(elsewhere);
        let Some(board) = board else { return };
        let shown = elsewhere.beside(board);
        let feed = barfeed::feed(shown);
        // On a thread of its own, since the first one waits on macOS's audio to start.
        if let Ok(cfg) = config::current() {
            if let Some(kind) = chimer.due(board, &feed, &cfg.sounds, now) {
                let (name, volume) = (kind.sound(&cfg.sounds).to_string(), cfg.sounds.volume);
                std::thread::spawn(move || {
                    if let Err(e) = sounds::play(&name, volume) {
                        eprintln!("Couldn't play the sound for {kind:?}: {e}");
                    }
                });
            }
        }
        let hosted = board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.hosted && s.live).count();
        menubar::publish(app, &feed, hosted);
        bar::publish(app, feed);
        for s in board.lanes.iter().flat_map(|l| &l.sessions).filter(|s| s.visitor.is_none()) {
            if let Some(copy) = s.moved_to.as_deref().filter(|copy| board.session(copy).is_some()) {
                desktop::follow(app, &s.key, copy);
                kept::follow(app, &s.key, copy);
            }
        }
        desktop::publish(app, shown);
        lineage::publish(app, shown);
    }

    /// What the windows show with `board` (shown.rs), for a command that cuts something of it.
    /// The board's lock is taken before this one, as the engine's publish takes them.
    pub(crate) fn read<T>(&self, board: &model::Board, f: impl FnOnce(shown::Shown) -> T) -> T {
        match self.0.lock() {
            Ok(held) => f(held.0.beside(board)),
            Err(_) => f(shown::Shown::here(board)),
        }
    }
}

/// Serves kept images to the windows at `codealong-image://localhost/<name>`, and those a session
/// on another device refers to at `…/<name>?from=<its short id>`, or the picture beside a
/// teammate's at `…/<name>?from=<its key>`: kept here once that machine has sent them
/// (`actions::fetched_image`). Only names Codealong made are read, so nothing outside the
/// images folder can be.
fn serve_image(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder, page: String) {
    let name = request.uri().path().trim_start_matches('/').to_string();
    let from = image_whose(request.uri().query());
    std::thread::spawn(move || {
        let path = format!("{}{name}", attachments::IMAGES);
        let here = attachments::locate(&path).and_then(|p| std::fs::read(p).ok());
        // The server fetches it from that device and keeps it here (calls.rs `image_from`).
        let found = here.or_else(|| {
            let device = from.filter(|_| attachments::valid_image(&name))?;
            view::call("image_from", serde_json::json!({ "device": device, "path": path })).ok()?;
            attachments::locate(&path).and_then(|p| std::fs::read(p).ok())
        });
        responder.respond(image_answer(&name, found, &page));
    });
}

/// The kept image `name`, as the windows, whose pages' origin is `page`, are answered: not found
/// without its bytes.
fn image_answer(name: &str, found: Option<Vec<u8>>, page: &str) -> tauri::http::Response<Vec<u8>> {
    use tauri::http::{header, Response, StatusCode};
    let response = match found {
        Some(bytes) => Response::builder()
            .header(header::CONTENT_TYPE, attachments::mime(name))
            // A name is the image's content, so it never changes.
            .header(header::CACHE_CONTROL, "max-age=31536000, immutable")
            // An image shows on any page, but as a mask (a project's one-color icon, ProjectSaid.css)
            // only where the answer lets the page's origin read it: the app's own pages, and not
            // what they frame (a dashboard, a page a session made).
            .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, page)
            .body(bytes),
        None => Response::builder().status(StatusCode::NOT_FOUND).body(Vec::new()),
    };
    response.unwrap_or_else(|_| {
        let mut r = Response::new(Vec::new());
        *r.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
        r
    })
}

/// The origin of the app's own pages: `dev`, the server `npm run tauri dev` has them from, else as
/// Tauri serves them on each system.
fn page_origin(dev: Option<&tauri::Url>) -> String {
    match (dev, os::current()) {
        (Some(url), _) => url.origin().ascii_serialization(),
        (None, os::Os::Windows) => "http://tauri.localhost".into(),
        (None, _) => "tauri://localhost".into(),
    }
}

/// Whose image a window asks for (`from`), as api/todos.ts `imageUrl` writes it: a teammate's
/// session's key has colons, which come escaped.
fn image_whose(query: Option<&str>) -> Option<String> {
    let from = query?.split('&').find_map(|p| p.strip_prefix("from="))?;
    urlencoding::decode(from).ok().map(|v| v.into_owned())
}

/// The app's own appearance for a theme: `None` lets macOS decide. Window chrome, native menus
/// and each page's `prefers-color-scheme` all go by it.
fn native_theme(theme: config::Theme) -> Option<tauri::Theme> {
    match theme {
        config::Theme::System => None,
        config::Theme::Light => Some(tauri::Theme::Light),
        config::Theme::Dark => Some(tauri::Theme::Dark),
    }
}

/// Whether a window shows the board: the main one, or a project's. Only these take the menu's
/// commands.
fn shows_board(label: &str) -> bool {
    label == "main" || label.starts_with("project-")
}

/// The board window in front, which a menu command is for. It goes by which windows show the
/// board, not by which don't: the bar, the peek, the cards pinned to the desktop, the lines
/// between them and the sessions kept there say they're key while they aren't, and the windows
/// come in no set order, so one of those left in took the command from the window in front about
/// half the time (the lines' window did: Close idle terminals… opened nothing).
fn front_window(app: &tauri::AppHandle) -> Option<tauri::WebviewWindow> {
    app.webview_windows().into_values().find(|w| shows_board(w.label()) && w.is_focused().unwrap_or(false))
}

/// Puts Settings… (⌘,) in the app menu, under About. Choosing it tells the front window to
/// open Settings; without one, the main window comes back and opens it.
fn add_settings_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, PredefinedMenuItem};
    let Some(menu) = app.menu() else { return Ok(()) };
    let Some(MenuItemKind::Submenu(first)) = menu.items()?.into_iter().next() else { return Ok(()) };
    let item = MenuItem::with_id(app, SETTINGS_MENU_ID, "Settings…", true, Some("CmdOrCtrl+,"))?;
    let setup = MenuItem::with_id(app, SETUP_MENU_ID, "Set up Codealong…", true, None::<&str>)?;
    first.insert(&item, 2)?;
    first.insert(&setup, 3)?;
    first.insert(&PredefinedMenuItem::separator(app)?, 4)?;
    app.on_menu_event(|app, event| {
        // The setup wizard is a dialog over the main window, whichever window is in front.
        if event.id().as_ref() == SETUP_MENU_ID {
            let _ = front::show_main(app, None);
            let _ = app.emit_to("main", SETUP_MENU_ID, ());
            return;
        }
        if event.id().as_ref() != SETTINGS_MENU_ID {
            return;
        }
        // `emit_to`, not a window's `emit`: that one reaches every window.
        match front_window(app) {
            Some(w) => {
                let _ = app.emit_to(w.label(), "settings", ());
            }
            None => {
                let _ = front::show_main(app, None);
                let _ = app.emit_to("main", "settings", ());
            }
        }
    });
    Ok(())
}

const SETTINGS_MENU_ID: &str = "settings";
const SETUP_MENU_ID: &str = "setup";

/// Puts New window (⌘⇧N) at the top of the File menu, and Close idle sessions…, Close stale
/// terminals… and Clean up worktrees… under it. Choosing New window asks the front window for another window on the
/// project it shows; without one (closing the main window only hides it), the main window comes
/// back. The menu's shortcut works with no window open, where a page's own keys can't.
fn add_new_window_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, PredefinedMenuItem};
    let Some(menu) = app.menu() else { return Ok(()) };
    let file = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(s) if s.text().is_ok_and(|t| t == "File") => Some(s),
        _ => None,
    });
    let Some(file) = file else { return Ok(()) };
    let item = MenuItem::with_id(app, NEW_WINDOW_MENU_ID, "New window", true, Some("CmdOrCtrl+Shift+N"))?;
    let close_idle = MenuItem::with_id(app, CLOSE_IDLE_MENU_ID, "Close idle sessions…", true, None::<&str>)?;
    let close_stale = MenuItem::with_id(app, CLOSE_STALE_MENU_ID, "Close stale terminals…", true, None::<&str>)?;
    let clean_up = MenuItem::with_id(app, CLEAN_UP_MENU_ID, "Clean up worktrees…", true, None::<&str>)?;
    file.prepend_items(&[&item, &PredefinedMenuItem::separator(app)?, &close_idle, &close_stale, &clean_up, &PredefinedMenuItem::separator(app)?])?;
    app.on_menu_event(|app, event| {
        let id = event.id().as_ref();
        if ![NEW_WINDOW_MENU_ID, CLOSE_IDLE_MENU_ID, CLOSE_STALE_MENU_ID, CLEAN_UP_MENU_ID].contains(&id) {
            return;
        }
        match front_window(app) {
            Some(w) => {
                let _ = app.emit_to(w.label(), id, ());
            }
            None => {
                let _ = front::show_main(app, None);
                // Close idle sessions, Close stale terminals and Clean up worktrees are dialogs,
                // so the main window opens them.
                if id != NEW_WINDOW_MENU_ID {
                    let _ = app.emit_to("main", id, ());
                }
            }
        }
    });
    Ok(())
}

/// Puts Codealong Website in the Help menu, which is empty on macOS (Tauri makes no menu on
/// Linux): the front board window opens the website (src/App.tsx), or the main window when none
/// is open, so a browser that won't open is a toast there.
fn add_help_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, HELP_SUBMENU_ID};
    let Some(menu) = app.menu() else { return Ok(()) };
    let help = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(s) if s.id().as_ref() == HELP_SUBMENU_ID => Some(s),
        _ => None,
    });
    let Some(help) = help else { return Ok(()) };
    help.append(&MenuItem::with_id(app, WEBSITE_MENU_ID, "Codealong Website", true, None::<&str>)?)?;
    app.on_menu_event(|app, event| {
        if event.id().as_ref() != WEBSITE_MENU_ID {
            return;
        }
        match front_window(app) {
            Some(w) => {
                let _ = app.emit_to(w.label(), WEBSITE_MENU_ID, ());
            }
            None => {
                let _ = front::show_main(app, None);
                let _ = app.emit_to("main", WEBSITE_MENU_ID, ());
            }
        }
    });
    Ok(())
}

const WEBSITE_MENU_ID: &str = "website";

const NEW_WINDOW_MENU_ID: &str = "new-window";
const CLOSE_IDLE_MENU_ID: &str = "close-idle";
const CLOSE_STALE_MENU_ID: &str = "close-stale";
const CLEAN_UP_MENU_ID: &str = "clean-up-worktrees";

/// Puts Analytics… (⇧⌘U) at the foot of the View menu: the window that says what sessions used and
/// cost (src/ui/UsageDialog.tsx), a dialog the front board window opens, or the main window when
/// none is open.
fn add_usage_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, PredefinedMenuItem};
    let Some(menu) = app.menu() else { return Ok(()) };
    let view = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(s) if s.text().is_ok_and(|t| t == "View") => Some(s),
        _ => None,
    });
    let Some(view) = view else { return Ok(()) };
    let item = MenuItem::with_id(app, USAGE_MENU_ID, "Analytics…", true, Some("CmdOrCtrl+Shift+U"))?;
    view.append_items(&[&PredefinedMenuItem::separator(app)?, &item])?;
    app.on_menu_event(|app, event| {
        if event.id().as_ref() != USAGE_MENU_ID {
            return;
        }
        match front_window(app) {
            Some(w) => {
                let _ = app.emit_to(w.label(), USAGE_MENU_ID, ());
            }
            None => {
                let _ = front::show_main(app, None);
                let _ = app.emit_to("main", USAGE_MENU_ID, ());
            }
        }
    });
    Ok(())
}

const USAGE_MENU_ID: &str = "usage";

/// Puts Reload (⌘R) at the top of the View menu, over the zoom, as a browser has it: the front
/// board window reads again what it shows (src/reload.ts), else the waiting window when it's in
/// front (an ordinary window, key when it says so, waiting.rs), else the main window, shown. The
/// key reaches the page before the menu (zoom.rs `add_menu`), and every window that shows
/// something to read again takes it there, the ones that float too.
fn add_reload_menu(app: &tauri::AppHandle) -> tauri::Result<()> {
    use tauri::menu::{MenuItem, MenuItemKind, PredefinedMenuItem};
    let Some(menu) = app.menu() else { return Ok(()) };
    let view = menu.items()?.into_iter().find_map(|item| match item {
        MenuItemKind::Submenu(s) if s.text().is_ok_and(|t| t == "View") => Some(s),
        _ => None,
    });
    let Some(view) = view else { return Ok(()) };
    let item = MenuItem::with_id(app, RELOAD_MENU_ID, "Reload", true, Some("CmdOrCtrl+R"))?;
    view.prepend_items(&[&item, &PredefinedMenuItem::separator(app)?])?;
    app.on_menu_event(|app, event| {
        if event.id().as_ref() != RELOAD_MENU_ID {
            return;
        }
        let waiting = || app.get_webview_window(waiting::LABEL).filter(|w| w.is_focused().unwrap_or(false));
        match front_window(app).or_else(waiting) {
            Some(w) => {
                let _ = app.emit_to(w.label(), RELOAD_MENU_ID, ());
            }
            None => {
                let _ = front::show_main(app, None);
                let _ = app.emit_to("main", RELOAD_MENU_ID, ());
            }
        }
    });
    Ok(())
}

const RELOAD_MENU_ID: &str = "reload";

/// Every second while the perf log is on, posts to the main thread and logs how late it ran:
/// the main thread carries every click and pointer move to the windows, so its lag is theirs.
/// One still waiting after a second is stuck at that moment, so it's sampled then (a lag line
/// comes only once it's over): the sample says what it's stuck on (perf::sample_stall).
fn watch_main_thread(app: tauri::AppHandle) {
    use std::time::{Duration, Instant};
    // A probe still waiting this long means the main thread is stuck right now.
    const STUCK: Duration = Duration::from_secs(1);
    std::thread::spawn(move || {
        let mut sampling = perf::Sampling::default();
        loop {
            std::thread::sleep(Duration::from_secs(1));
            if !perf::enabled() {
                continue;
            }
            let post = |probe: perf::Probe| app.run_on_main_thread(probe).is_ok();
            // A right-click menu runs its own loop on the main thread until it closes: a wait
            // one was open in is the menu, not a stall, so it's neither sampled nor logged.
            let menus = MENU_LOOP.mark();
            let waited = perf::probe(post, STUCK, perf::HUNG, |after| {
                if MENU_LOOP.since(menus) {
                    return;
                }
                if sampling.due(after, Instant::now()) {
                    perf::sample_stall(format!("main thread stuck for {} s", after.as_secs()));
                }
            });
            if let Some(w) = waited.filter(|_| !MENU_LOOP.since(menus)) {
                perf::lag("main thread", w);
            }
        }
    });
}

/// Hands a window's command to the server (calls.rs), with the label of the window it came from,
/// and answers the window with what the server says, as the command itself would: on a thread of
/// its own, since the server may take a while.
fn forward(invoke: tauri::ipc::Invoke) {
    let name = invoke.message.command().to_string();
    let mut args = match invoke.message.payload() {
        tauri::ipc::InvokeBody::Json(v) if v.is_object() => v.clone(),
        _ => serde_json::json!({}),
    };
    if let Some(map) = args.as_object_mut() {
        map.insert("windowLabel".into(), invoke.message.webview_ref().label().into());
    }
    let resolver = invoke.resolver;
    tauri::async_runtime::spawn_blocking(move || match view::call(&name, args) {
        Ok(answer) => resolver.resolve(answer),
        Err(e) => resolver.reject(e),
    });
}

pub fn run() {
    let args: Vec<String> = std::env::args().collect();
    let plainly = server::opened_plainly(&args);
    if plainly {
        if let Some(code) = install::open_as_the_dock_does(tauri::is_dev()) {
            std::process::exit(code);
        }
    }
    perf::arm();
    // The settings the app runs on, before anything reads them (config.rs `follow_file`).
    config::follow_file();
    // When this app opened: of two, the one opened last stays (views.rs `serve`).
    let opened = util::now_ms();
    if let Err(e) = view::take_over(plainly, opened) {
        eprintln!("{e}");
        std::process::exit(2);
    }
    // Before Tauri builds NSApplication and its WKWebViews, keep macOS overlay scrollbars on
    // when System Settings is on Automatic so a connected wheel mouse doesn't add 17px tracks.
    os::windows::prefer_overlay_scrollbars();
    // What the main window's page asks while `setup` runs waits for the end of it (startup.rs).
    let startup = startup::Startup::default();
    tauri::Builder::default()
        .setup(startup.setup(move |app| {
            crate::os::system::no_app_nap();
            // Set before the page loads, so a window never opens in the wrong theme.
            let theme = config::theme();
            app.set_theme(native_theme(theme));
            // And at its zoom, and with glass if that's on: the main window is made before this
            // runs.
            zoom::follow(app.handle(), config::zoom());
            glass::follow(app.handle(), config::glass());
            // And where it was left, which brings it up.
            frames::setup(app.handle());
            // Codealong and Codealong Dev both say they open Codealong's links (Info.plist), and
            // left to itself macOS picks the one it registered last: this build of the repo says
            // each time it launches that it's the one, so a link clicked where both are installed
            // never opens the other, which would take over from the one running (view.rs
            // `take_over`). Codealong never says so: alone, it's the only one there is.
            if is_dev_build(app.handle()) {
                if let Some(bundle) = serve::this_binary().filter(|exe| install::in_a_bundle(exe)).and_then(|exe| exe.ancestors().nth(3).map(std::path::Path::to_path_buf)) {
                    os::apps::claim_links(&bundle, front::LINK_SCHEME);
                }
            }
            let shown = std::sync::Mutex::new(theme);
            let shown_logo = std::sync::Mutex::new(model::LogoStatus::Idle);
            let floating = Floating::default();
            app.manage(floating.clone());
            let shortcuts = config::shortcuts();
            let shortcut = std::sync::Mutex::new(quick::Keys::ALL.map(|which| which.in_config(&shortcuts).to_string()));
            // Whether voice was on at the last board: on at launch, its model is loaded then.
            let voice = std::sync::atomic::AtomicBool::new(config::experimental().voice);
            // The board the server publishes, and what the app does with each: the Dock icon, the
            // theme, the zoom, glass and the shortcuts, the windows' feed, and the windows that
            // float.
            let mirror = view::Mirror::new();
            app.manage(mirror.clone());
            let emitter = app.handle().clone();
            let windows = std::sync::Mutex::new(windowfeed::Feed::default());
            let publishing = floating.clone();
            let on_board = move |board: &model::Board, out: view::BoardOut<'_>| {
                // The server turns the perf log on as config.toml says, and the app follows it
                // from the board, so the app's own lines go in too: its windows' (`perf_mark`)
                // and its main thread's lag, which went nowhere once the engine moved into the
                // server, since only the engine turned it on. A server running in the app shares
                // the switch, and its first board says off before it has read config.toml.
                if !view::server_in_app() {
                    perf::set_enabled(board.perf_log);
                }
                if let Ok(mut shown) = shown_logo.lock() {
                    if *shown != board.logo_status {
                        match logo::update(&emitter, board.logo_status) {
                            Ok(()) => *shown = board.logo_status,
                            Err(e) => eprintln!("Couldn't update the Codealong icon: {e}"),
                        }
                    }
                }
                if let Ok(mut shown) = shown.lock() {
                    if *shown != board.theme {
                        *shown = board.theme;
                        emitter.set_theme(native_theme(board.theme));
                    }
                }
                zoom::follow(&emitter, board.zoom);
                glass::follow(&emitter, board.glass);
                // Registering waits on the main thread, so it gets a thread of its own: this one
                // may hold what a command on the main thread is waiting for.
                // Voice turned on: its speech model is loaded (and downloaded, the first time),
                // so the first words said aren't kept waiting on it.
                if board.experimental.voice && !voice.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    std::thread::spawn(dictation::warm);
                } else if !board.experimental.voice {
                    voice.store(false, std::sync::atomic::Ordering::SeqCst);
                }
                if let Ok(mut shortcut) = shortcut.lock() {
                    for (which, was) in quick::Keys::ALL.into_iter().zip(shortcut.iter_mut()) {
                        let now = which.on_board(board);
                        if was != now {
                            *was = now.to_string();
                            let (app, wanted) = (emitter.clone(), now.to_string());
                            std::thread::spawn(move || quick::apply_shortcut(&app, which, &wanted));
                        }
                    }
                }
                // What changed since the board before, which each window puts back together
                // (windowfeed.rs); a window that misses one reads the board whole. When the app
                // already translated a server `board-push` delta, emit it directly without
                // re-serializing or re-hashing the whole board in the app process.
                if let Ok(mut feed) = windows.lock() {
                    let t = std::time::Instant::now();
                    let pushed = match out {
                        view::BoardOut::Push(push) => {
                            *feed = windowfeed::Feed::default();
                            Ok(push)
                        }
                        view::BoardOut::Raw(json) => feed.push_raw(board, json),
                        view::BoardOut::Full => feed.push(board),
                    };
                    match pushed {
                        Ok(push) => {
                            let _ = emitter.emit("board", &*push.json);
                            if perf::enabled() {
                                let what = if push.whole { "whole" } else { "what changed" };
                                perf::log(&format!("windows sent {:.1} KB, {what}: {} sessions in {} lanes, in {} ms", push.json.get().len() as f64 / 1024.0, push.sessions, push.lanes, t.elapsed().as_millis()));
                            }
                        }
                        Err(e) => eprintln!("Couldn't write the board out for the windows: {e}"),
                    }
                }
                // The bar with a sound for what came to wait on you (sounds.rs), the desktop cards
                // and the lines between them.
                publishing.publish(&emitter, Some(board), board.generated_at, |_| {});
            };
            // Your other devices: the windows that float show their worktrees beside the board.
            let (devices_app, devices_floating, devices_mirror) = (app.handle().clone(), floating.clone(), mirror.clone());
            let on_devices = move |lanes: &[model::Lane], view: serde_json::Value| {
                devices_mirror.read(|board| devices_floating.publish(&devices_app, Some(board), util::now_ms(), |e| e.on_devices(lanes)));
                let _ = devices_app.emit("devices", view);
            };
            let (showing, asking, events, connecting) = (app.handle().clone(), app.handle().clone(), app.handle().clone(), app.handle().clone());
            let hooks = view::Hooks {
                board: Box::new(on_board),
                devices: Box::new(on_devices),
                show: Box::new(move |reveal| {
                    if let Err(e) = front::show_main(&showing, Some(reveal)) {
                        eprintln!("Couldn't show it in the main window: {e:#}");
                    }
                }),
                // A board the `codealong` command asks about, which the main window works out.
                ask: std::sync::Arc::new(move |what, payload| match what {
                    "board-ask" => {
                        #[derive(serde::Deserialize)]
                        struct BoardAsk {
                            board: String,
                            project: String,
                            ask: boards::Ask,
                        }
                        let a: BoardAsk = serde_json::from_value(payload).map_err(|e| e.to_string())?;
                        board_ask::ask(&asking, a.board, a.project, a.ask)
                    }
                    other => Err(format!("This Codealong doesn't know how to answer {other}; update it.")),
                }),
                event: Box::new(move |name, payload| {
                    let _ = events.emit(name, payload);
                }),
                // As a copy taking over ends the process (frames.rs says what that means for the
                // windows' places, which are written as they change).
                quit: Box::new(|| {
                    eprintln!("Another Codealong opened, or its server was stopped: quitting.");
                    std::process::exit(0);
                }),
                connected: Box::new(move |_| menubar::connected(&connecting)),
            };
            // A bare binary isn't what its bundle ID opens: that's whichever bundle has it.
            let bundle = std::env::current_exe().ok().and_then(|exe| updates::bundle_of(&exe)).map(|_| app.config().identifier.clone());
            view::follow(mirror, view::info(bundle, opened), hooks);
            std::thread::spawn(|| {
                install::follow_command_link();
                install::refresh_installed();
            });
            // Before the bar, which may be in the menu bar.
            menubar::setup(app.handle());
            if let Err(e) = bar::setup(app.handle()) {
                eprintln!("Couldn't make the floating bar: {e:#}");
            }
            if let Err(e) = quick::setup(app.handle()) {
                eprintln!("Couldn't make the quick panel: {e:#}");
            }
            if let Err(e) = waiting::setup(app.handle()) {
                eprintln!("Couldn't add Waiting on you to the menu: {e:#}");
            }
            if let Err(e) = peek::setup(app.handle()) {
                eprintln!("Couldn't make the floating bar's peek: {e:#}");
            }
            lineage::setup(app.handle());
            call::setup(app.handle());
            if let Err(e) = desktop::setup(app.handle()) {
                eprintln!("Couldn't put the cards pinned to the desktop back: {e:#}");
            }
            if let Err(e) = kept::setup(app.handle()) {
                eprintln!("Couldn't put the sessions kept on the desktop back: {e:#}");
            }
            if let Err(e) = panel::start_watchdog(app.handle(), &[bar::keep_up, desktop::keep_up, kept::keep_up]) {
                eprintln!("Couldn't start the floating panels' watchdog: {e:#}");
            }
            // Registering waits on the main thread, which this is.
            let handle = app.handle().clone();
            std::thread::spawn(move || {
                let shortcuts = config::shortcuts();
                for which in quick::Keys::ALL {
                    quick::apply_shortcut(&handle, which, which.in_config(&shortcuts));
                }
                // The speech model, so the first words said aren't kept waiting on it.
                dictation::warm();
            });
            if let Err(e) = add_settings_menu(app.handle()) {
                eprintln!("Couldn't add Settings to the menu: {e:#}");
            }
            if let Err(e) = add_new_window_menu(app.handle()) {
                eprintln!("Couldn't add New window to the menu: {e:#}");
            }
            if let Err(e) = zoom::add_menu(app.handle()) {
                eprintln!("Couldn't add zooming to the menu: {e:#}");
            }
            if let Err(e) = add_reload_menu(app.handle()) {
                eprintln!("Couldn't add Reload to the menu: {e:#}");
            }
            if let Err(e) = add_usage_menu(app.handle()) {
                eprintln!("Couldn't add Usage to the menu: {e:#}");
            }
            if let Err(e) = add_help_menu(app.handle()) {
                eprintln!("Couldn't add the website to the Help menu: {e:#}");
            }
            updates::setup(app.handle());
            held::watch(app.handle());
            watch_main_thread(app.handle().clone());
            Ok(())
        }))
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().with_handler(|app, shortcut, event| {
            // Only the keys held to talk do anything as they come up (dictation.rs).
            match event.state {
                tauri_plugin_global_shortcut::ShortcutState::Pressed => quick::pressed(app, shortcut),
                tauri_plugin_global_shortcut::ShortcutState::Released => quick::released(app, shortcut),
            }
        }).build())
        .on_window_event(|window, event| {
            front::on_window_event(window, event);
            frames::on_window_event(window, event);
            glass::on_window_event(window, event);
            bar::on_window_event(window, event);
            quick::on_window_event(window, event);
            waiting::on_window_event(window, event);
            call::on_window_event(window, event);
            peek::on_window_event(window, event);
            desktop::on_window_event(window, event);
            kept::on_window_event(window, event);
            dictation::on_window_event(window, event);
        })
        .register_asynchronous_uri_scheme_protocol("codealong-image", |ctx, request, responder| {
            let dev = ctx.app_handle().config().build.dev_url.as_ref().filter(|_| tauri::is_dev());
            serve_image(request, responder, page_origin(dev))
        })
        .register_asynchronous_uri_scheme_protocol("codealong-file", |_, request, responder| sentfiles::serve(request, responder))
        .register_asynchronous_uri_scheme_protocol("codealong-dash", |_, request, responder| dashpage::serve(request, responder))
        .register_asynchronous_uri_scheme_protocol("codealong-page", |_, request, responder| filepage::serve(request, responder))
        // A window's command is the app's own when it's one of these, and the server's when it's
        // one of its calls (calls.rs), which `forward` hands it.
        .invoke_handler(startup.commands({
            // Given where its type is known: Tauri's handler is a closure that can't say it itself.
            fn handler(f: impl Fn(tauri::ipc::Invoke) -> bool) -> impl Fn(tauri::ipc::Invoke) -> bool {
                f
            }
            let local = handler(app_commands::invoke_handler());
            move |invoke| {
                let theirs = {
                    let name = invoke.message.command();
                    !APP_COMMANDS.contains(&name) && calls::NAMES.contains(&name)
                };
                if theirs {
                    forward(invoke);
                    return true;
                }
                local(invoke)
            }
        }))
        .build(tauri::generate_context!())
        .expect("error while running Codealong")
        .run(|app, event| {
            // A click, in another app, on a link to a session or a todo (front.rs `open_links`).
            let links = os::apps::opened_links(&event);
            if !links.is_empty() {
                front::open_links(app, &links);
            }
            // The Dock icon brings the main window back after it was closed.
            match event {
                ref reopen if os::windows::reopened(reopen) => {
                    let _ = front::show_main(app, None);
                }
                // Where the windows are, for a move too recent to have been written (frames.rs).
                tauri::RunEvent::Exit => {
                    frames::save(app);
                    waiting::save(app);
                }
                _ => {}
            }
        });
}

/// Whether this is Codealong Dev: a build of this repo from relaunch.sh (tauri.dev.conf.json),
/// which goes by an id and icon of its own beside the Codealong in Applications.
pub(crate) fn is_dev_build(app: &tauri::AppHandle) -> bool {
    app.config().identifier.ends_with(".dev")
}

/// `codealong <subcommand>`: the command for agents and people (cli.rs).
pub fn cli_main(args: &[String]) -> i32 {
    cli::main(args)
}

/// What a command line starts: one program is all four (main.rs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// `codealong --snapshot …`.
    Snapshot,
    /// The server, which launchd runs (serve.rs).
    Server,
    /// A subcommand of the `codealong` command, or one of its global flags.
    Command,
    /// Anything else: Finder and `open` pass arguments of their own, which must not turn into a
    /// command line.
    App,
}

impl Start {
    pub fn of(args: &[String]) -> Start {
        if args.iter().any(|a| a == "--snapshot") {
            Start::Snapshot
        } else if args.get(1).map(String::as_str) == Some("serve") && args.len() == 2 {
            Start::Server
        } else if is_cli(args) {
            Start::Command
        } else {
            Start::App
        }
    }

    /// The console it runs in on Windows: what's typed prints in its terminal, and the app and the
    /// server, which nobody reads, have one that isn't seen.
    fn console(self) -> os::console::Console {
        match self {
            Start::Snapshot | Start::Command => os::console::Console::AsStarted,
            Start::Server | Start::App => os::console::Console::Unseen,
        }
    }
}

/// Before anything prints or starts a program (os/console.rs).
pub fn take_console(start: Start) {
    os::console::take(start.console());
}

/// Whether a command line is for the `codealong` command rather than the app (cli.rs `is_cli`).
/// In a home that isn't yours (os/dirs.rs `home_is_yours`) every one is but a plain open: there a
/// subcommand this build doesn't know, from a script written for a newer one, would start the app
/// in a test's throwaway home, a second Codealong whose server job outlived the home. Run as the
/// command, it's clap's error instead.
fn is_cli(args: &[String]) -> bool {
    is_cli_in(args, os::dirs::home_is_yours)
}

/// `is_cli`, asking whether the home is yours only of a line that isn't plainly either.
fn is_cli_in(args: &[String], home_is_yours: impl FnOnce() -> bool) -> bool {
    cli::is_cli(args) || (!server::opened_plainly(args) && !home_is_yours())
}

/// `codealong serve`: Codealong's server, which runs the engine without a window (serve.rs).
pub fn serve_main() -> i32 {
    serve::run()
}

/// `codealong --snapshot …`: the engine without a window, for checking what it does (snapshot.rs).
pub fn snapshot_cli(args: &[String]) -> i32 {
    snapshot::register_tab_png(improve::tab_png);
    snapshot::cli(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A subcommand this build doesn't know (a script's, written for a newer one) opens the app
    /// only in your own home: in a test's, it's the command's error, and the app isn't started.
    /// A plain open is the app in any home (a copy run to debug in one of its own).
    #[test]
    fn a_line_that_isnt_a_command_opens_the_app_only_in_your_home() {
        let line = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let unknown = line(&["/Applications/Codealong.app/Contents/MacOS/codealong", "frobnicate", "check", "--json"]);
        assert!(!is_cli_in(&unknown, || true));
        assert!(is_cli_in(&unknown, || false));
        assert_eq!(cli_main(&unknown), 2, "clap's error");
        let plain = line(&["/Applications/Codealong.app/Contents/MacOS/codealong"]);
        assert!(!is_cli_in(&plain, || false) && !is_cli_in(&plain, || panic!("a plain open needn't ask")));
        assert!(is_cli_in(&line(&["codealong", "todo", "list"]), || panic!("a command needn't ask")));
    }

    /// A terminal window opened beside the app on Windows, for what the app prints. Each way out has
    /// what it can't do without: Windows is told to open none, a shell waits only for a program
    /// that isn't marked as windowed, and the app and the server have a console all the same, or
    /// each git they run opens a window.
    #[test]
    fn windows_opens_a_terminal_for_nothing_but_the_command() {
        use os::console::Console::{AsStarted, Unseen};
        let console = |a: &[&str]| Start::of(&a.iter().map(|s| s.to_string()).collect::<Vec<_>>()).console();
        assert_eq!([console(&["codealong"]), console(&["codealong", "serve"])], [Unseen; 2]);
        assert_eq!([console(&["codealong", "todo", "list"]), console(&["codealong", "--help"]), console(&["codealong", "--snapshot", "--table"])], [AsStarted; 3]);
        let main = include_str!("main.rs");
        assert!(!main.contains("windows_subsystem"), "no shell would wait for the command");
        let takes = main.find("take_console(").expect("main.rs takes the console");
        assert!(["snapshot_cli(", "serve_main(", "cli_main(", "run("].iter().all(|runs| main.find(runs).is_some_and(|at| takes < at)), "a console before anything runs");
        let build = include_str!("../build.rs");
        assert!(build.contains(r#"("app.manifest");"#) && build.contains("app_manifest(APP_MANIFEST)"));
        let manifest = include_str!("../app.manifest");
        assert!(manifest.contains(r#"<consoleAllocationPolicy xmlns="http://schemas.microsoft.com/SMI/2024/WindowsSettings">detached</consoleAllocationPolicy>"#));
        // What Tauri's own asks for, and the form Tauri writes it in (build.rs `APP_MANIFEST`).
        assert!(manifest.contains(r#"name="Microsoft.Windows.Common-Controls""#) && manifest.starts_with("<assembly ") && manifest.is_ascii());
    }

    #[test]
    fn a_kept_image_can_be_a_mask_on_the_apps_own_pages_alone() {
        let origin = |r: &tauri::http::Response<Vec<u8>>| r.headers().get("access-control-allow-origin").map(|v| v.to_str().unwrap().to_string());
        let image = image_answer("0123456789abcdef.png", Some(vec![1, 2]), "tauri://localhost");
        assert_eq!((image.status().as_u16(), image.body().as_slice(), origin(&image).as_deref()), (200, &[1, 2][..], Some("tauri://localhost")));
        assert_eq!(image.headers()["content-type"], "image/png");
        let gone = image_answer("0123456789abcdef.png", None, "tauri://localhost");
        assert_eq!((gone.status().as_u16(), origin(&gone)), (404, None));
        for (on, page) in [(os::Os::MacOs, "tauri://localhost"), (os::Os::Linux, "tauri://localhost"), (os::Os::Windows, "http://tauri.localhost")] {
            os::as_if(on, || assert_eq!(page_origin(None), page, "{on:?}"));
        }
        // From the page's own server while it's being worked on.
        assert_eq!(page_origin(Some(&"http://localhost:1420/index.html".parse().unwrap())), "http://localhost:1420");
    }

    #[test]
    fn a_waiting_command_runs_on_the_blocking_pool_and_says_when_it_broke() {
        let worker = std::thread::current().id();
        let (ran_on, n) = tauri::async_runtime::block_on(blocking(|| (std::thread::current().id(), 7))).unwrap();
        assert_eq!(n, 7);
        assert_ne!(ran_on, worker, "the body ran off the caller's thread");
        let err = tauri::async_runtime::block_on(blocking(|| -> u8 { panic!("gone") })).unwrap_err();
        assert!(err.starts_with("That stopped partway"), "{err}");
    }

    /// More menus up at once than the async runtime has workers, each left open a while: other
    /// commands still run meanwhile.
    #[test]
    fn a_menu_left_open_holds_no_worker() {
        use std::time::{Duration, Instant};
        let open = std::thread::available_parallelism().map_or(8, |n| n.get()) * 2;
        let left_open = |show: Box<dyn FnOnce() + Send>| {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                show();
            });
            Ok(())
        };
        let menus: Vec<_> = (0..open).map(|n| tauri::async_runtime::spawn(answer_from(left_open, move || n))).collect();
        let started = Instant::now();
        assert_eq!(tauri::async_runtime::block_on(tauri::async_runtime::spawn(async { 7 })).unwrap(), 7);
        assert!(started.elapsed() < Duration::from_secs(1), "waited {:?} for a worker", started.elapsed());
        for (n, menu) in menus.into_iter().enumerate() {
            assert_eq!(tauri::async_runtime::block_on(menu).unwrap(), Ok(n));
        }
    }

    #[test]
    fn another_window_takes_the_first_free_label() {
        let spur = project_window_label("Spur");
        assert_eq!(another_window_label("Spur", |_| false), spur);
        let open = [spur.clone(), format!("{spur}:2")];
        assert_eq!(another_window_label("Spur", |l| open.iter().any(|o| o == l)), format!("{spur}:3"));
        // A project whose own label looks like a second window's still gets its own.
        assert_ne!(another_window_label("Spur", |l| l == spur), project_window_label("Spur 2"));
    }

    #[test]
    fn each_project_has_a_window_label_of_its_own() {
        // Readable where the name allows, and the same for the same name every time.
        assert!(project_window_label("All projects").starts_with("project-all-projects-"));
        assert_eq!(project_window_label("Spur"), project_window_label("Spur"));
        // Names that cut down the same, or to nothing, still differ.
        let names = ["Foo Bar", "Foo-Bar", "foo bar", "日本語", "中文", "Ünï", "Uni"];
        let labels: std::collections::HashSet<String> = names.iter().map(|n| project_window_label(n)).collect();
        assert_eq!(labels.len(), names.len(), "{labels:?}");
        assert_eq!(project_window_label("日本語").len(), "project-".len() + 8);
        // Only what a label may hold, and short whatever the name.
        for name in names.iter().copied().chain([&*"a very long project name ".repeat(20)]) {
            let label = project_window_label(name);
            assert!(label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'), "{label}");
            assert!(label.len() <= 60 && !label.contains("--"), "{label}");
        }
    }

    #[test]
    fn every_window_may_listen_for_events() {
        // A window the capability doesn't list is refused `listen`: its page runs commands but never
        // hears an event, so it shows only what it read as it loaded (the lines between desktop
        // cards drew one stale line that way).
        let capability: serde_json::Value = serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let listed: Vec<&str> = capability["windows"].as_array().unwrap().iter().filter_map(|w| w.as_str()).collect();
        let allowed = |label: &str| listed.iter().any(|w| *w == label || w.strip_suffix('*').is_some_and(|prefix| label.starts_with(prefix)));
        let card = format!("{}1", desktop::PREFIX);
        let kept = format!("{}1", kept::PREFIX);
        for label in ["main", project_window_label("Spur").as_str(), project_window_label("日本語").as_str(), bar::LABEL, peek::LABEL, quick::LABEL, waiting::LABEL, card.as_str(), kept.as_str(), lineage::LABEL, call::LABEL] {
            assert!(allowed(label), "{label} isn't in capabilities/default.json");
        }
    }

    #[test]
    fn menu_commands_go_only_to_windows_that_show_the_board() {
        let spur = project_window_label("Spur");
        for label in ["main", spur.as_str(), another_window_label("Spur", |l| l == spur).as_str(), project_window_label("日本語").as_str()] {
            assert!(shows_board(label), "{label}");
        }
        // These say they're key while they aren't, or never show a dialog.
        let card = format!("{}1", desktop::PREFIX);
        let kept = format!("{}1", kept::PREFIX);
        for label in [bar::LABEL, peek::LABEL, quick::LABEL, waiting::LABEL, card.as_str(), kept.as_str(), lineage::LABEL, call::LABEL] {
            assert!(!shows_board(label), "{label}");
        }
    }

    /// A window's command is the app's or the server's (calls.rs), and only the few the app does
    /// more with, bringing what they started forward, are both: the app's runs the server's.
    #[test]
    fn the_app_and_the_server_share_only_the_commands_the_app_does_more_with() {
        let mut both: Vec<&str> = APP_COMMANDS.iter().copied().filter(|n| calls::NAMES.contains(n)).collect();
        both.sort();
        assert_eq!(both, ["fork_session", "move_session", "resume_session", "run_command", "sign_in", "start_from_quick", "start_session", "switch_session_place"]);
    }

    /// The app has no engine: a command of its own reads the board the server publishes
    /// (`view::Mirror`), and one that needs the engine or your other devices is a call of the
    /// server's (calls.rs), which `forward` hands it.
    #[test]
    fn no_command_of_the_apps_reads_an_engine_it_hasnt_got() {
        for (file, text) in [("lib.rs", include_str!("lib.rs")), ("app_commands.rs", include_str!("app_commands.rs"))] {
            for state in ["engine::Handle>", "peers::Peers>"] {
                assert!(!text.contains(&format!("State<'_, {state}")), "a command in {file} takes {state}: move it into calls.rs");
            }
        }
        // Nor does anything of the app's look one up, which would find none and do nothing.
        fn rust_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).unwrap().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    rust_files(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let mut files = Vec::new();
        rust_files(&crate::fixtures::manifest_dir().join("src"), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            for held in ["engine::Handle>()", "peers::Peers>()"] {
                assert!(!text.contains(&format!("state::<crate::{held}")) && !text.contains(&format!("state::<{held}")), "{} looks up the app's {held}, which only the server has: ask the server (view::call) or read view::Mirror", file.display());
            }
        }
    }

    #[test]
    fn link_codes_draw_as_qr_codes() {
        let code = irohnet::Ticket::new(iroh::SecretKey::generate().public()).encode();
        let svg = link_qr_svg(&code).unwrap();
        assert!(svg.contains("<svg") && svg.contains("#000000") && svg.contains("#ffffff"), "{svg}");
    }

    #[test]
    fn find_moved_copy_matches_known_key_or_new_fork_origin() {
        let from = "claude:a:1";
        let old_fork = model::Session {
            key: "codex:b:old".into(),
            origin: Some(model::SessionOrigin { key: from.into(), how: model::OriginHow::Fork }),
            started_at: Some(100),
            ..model::Session::new(model::Harness::Codex, "b", "old")
        };
        let new_copy = model::Session {
            key: "codex:b:new".into(),
            origin: Some(model::SessionOrigin { key: from.into(), how: model::OriginHow::Fork }),
            started_at: Some(200),
            ..model::Session::new(model::Harness::Codex, "b", "new")
        };
        let mut lane = model::Lane::new("/r/app", "App", "app");
        lane.sessions = vec![old_fork, new_copy];
        let board = model::Board { lanes: vec![lane], ..model::Board::default() };
        let before = std::collections::HashSet::from(["codex:b:old".to_string()]);

        assert_eq!(find_moved_copy(&board, from, Some("codex:b:new"), &before).as_deref(), Some("codex:b:new"));
        assert_eq!(find_moved_copy(&board, from, Some("codex:b:missing"), &before), None);
        assert_eq!(find_moved_copy(&board, from, None, &before).as_deref(), Some("codex:b:new"));
        let all_before = std::collections::HashSet::from(["codex:b:old".to_string(), "codex:b:new".to_string()]);
        assert_eq!(find_moved_copy(&board, from, None, &all_before), None);

        // One that goes on with the start of the session it left is told by that one's move.
        let started = Some(model::SessionOrigin { key: "claude:a:boss".into(), how: model::OriginHow::Started });
        let left = model::Session { archived: true, moved_to: Some("codex:b:carried".into()), origin: started.clone(), ..model::Session::new(model::Harness::Claude, "a", "1") };
        let carried = model::Session { origin: started, started_at: Some(300), ..model::Session::new(model::Harness::Codex, "b", "carried") };
        let mut lane = model::Lane::new("/r/app", "App", "app");
        lane.sessions = vec![left, carried.clone()];
        let board = model::Board { lanes: vec![lane.clone()], ..model::Board::default() };
        assert_eq!(find_moved_copy(&board, from, None, &before).as_deref(), Some("codex:b:carried"));
        lane.sessions[1] = model::Session { archived: true, ..carried };
        assert_eq!(find_moved_copy(&model::Board { lanes: vec![lane], ..model::Board::default() }, from, None, &before), None);
    }

    #[test]
    fn an_image_is_asked_of_the_machine_or_the_teammates_session_the_page_names() {
        // As api/todos.ts `imageUrl` writes them: `encodeURIComponent` escapes a key's colons.
        assert_eq!(image_whose(Some("from=a1b2c3d4e5")).as_deref(), Some("a1b2c3d4e5"));
        assert_eq!(image_whose(Some("from=team%3Ar1%3Alaptop%3As1&again=2")).as_deref(), Some("team:r1:laptop:s1"));
        assert_eq!((image_whose(None), image_whose(Some("again=1"))), (None, None));
    }

    #[test]
    fn conversation_windows_stay_focused_on_account_move() {
        assert!(is_conversation_window(peek::LABEL));
        assert!(is_conversation_window(bar::LABEL));
        assert!(is_conversation_window(waiting::LABEL));
        assert!(is_conversation_window(&format!("{}1", kept::PREFIX)));
        assert!(!is_conversation_window("main"));
    }

    #[test]
    fn menus_take_the_editor_icons_as_pages_send_them() {
        // contextMenu.ts sends an item's icon as {rgba, width, height}: Tauri reads that as raw
        // RGBA, which needs none of its image features.
        let icon = editors::Icon { id: "zed".into(), size: 2, rgba: vec![0; 16] };
        let sent = serde_json::json!({ "rgba": icon.rgba, "width": icon.size, "height": icon.size });
        assert!(matches!(serde_json::from_value::<tauri::image::JsImage>(sent), Ok(tauri::image::JsImage::Rgba { .. })));
    }
}
