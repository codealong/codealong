---
paths:
  - "src-tauri/src/lib.rs"
  - "src-tauri/src/app_commands.rs"
  - "src-tauri/src/startup.rs"
  - "src-tauri/src/front.rs"
  - "src-tauri/crates/sys/src/procs.rs"
  - "src-tauri/capabilities/**"
  - "src-tauri/tauri*.json"
---

# Tauri and macOS under the app

What the app as a whole relies on in Tauri and macOS, apart from its floating windows
(`windows.md`): commands and the main thread, events and which windows hear them, menus, the
menu bar item, global shortcuts, quitting, the process table, and the links macOS opens with
it. From the Tauri 2.11 and tao 0.35 sources, and checks on this Mac, moved from `windows.md`;
read it before changing a command (`app_commands.rs`), an event or a menu in `lib.rs`. A bare file name is under
`src-tauri/src/`.

- A click in a non-activating panel leaves the app inactive, so the bar asks macOS to bring the
  app it opened forward: `front.rs` (`bring_forward`).
- `proc_pidinfo` answers fully (PROC_PIDTBSDINFO: its terminal and start among it) only for your
  own processes, and in short (PROC_PIDT_SHORTBSDINFO: parent, state, a name cut to 15 characters)
  for any, a zombie too when asked with an `arg` of 1; `sysctl` KERN_PROC_PID answers for any,
  but waits for one in the middle of an exec (below), so it's asked last, for another user's
  terminal: `os/procs/macos.rs` (`listed`, `parent_and_name`). A process can give itself another
  `pbi_name` (the simulator's `SimMetalHost (iPhone …)`), which `ps` doesn't show. A killed
  process stuck in the kernel is reaped on a thread of its own: `procs.rs` (`run`).
  KERN_PROCARGS2 gives your own processes' environments, but not those of Apple's own
  programs, which only root sees: `procs.rs` (`environment`). A process working on exiting
  (`P_WEXIT` in KERN_PROC_PID's `p_flag`, not yet a zombie) is refused by `proc_pidinfo` while
  `kill(pid, 0)` still finds it, and `proc_listchildpids` still lists its children, a worker
  that left its group among them, until it hands them to launchd: it's read as exiting, not as
  one that couldn't be read, kept as one of a tree's until it has gone, and its children still
  looked through, its start key read from KERN_PROC_PID's `p_starttime`: `os/procs/macos.rs`
  (`ended_in`, `Seen`, `kid_of`), `os/procs/mod.rs` (`ProcStatus::Exiting`).
- `ps` lists nothing while any process on the Mac is in the middle of an exec that takes long
  (`terminals.md` says what one waits on). Found 2026-12-26, with a small program becoming itself
  beside a thread in the background class, 300 more such threads busy: its exec took 25.4 s, and
  KERN_PROC_ALL, KERN_PROC_PID of it and every `ps`, of it or of all, took 25.4 s with it, while
  `proc_listallpids`, `proc_pidinfo`, `proc_pid_rusage`, `proc_pidpath` and KERN_PROCARGS2, asked
  of it too, answered within 7 ms, and KERN_PROC_PID of every other process within 2 ms. A thread
  in one long read does as well as a busy Mac (2 GB of `/dev/random`, 4 to 6 s: `os/procs/macos.rs`
  `an_exec_holds_up_only_what_asks_kern_proc_pid`, 2027-01-01), while a program with one thread
  becoming one never run before held it 0.6 ms at most. `ps -p`
  asks of one process, so it waits for that one alone; `ps -t` waits as the whole table does. On
  2026-12-25 the board's `ps` ran out of its 20 s 33 times, ten in a row at the worst, from 4 s
  after an iOS simulator booted; in another such run, the one process of 1,400 whose KERN_PROC_PID
  didn't come back was the simulator's `xpcproxy_sim`, which `launchd_sim` starts each of its
  daemons with, becoming one. So the table of processes is read without `ps`: `os/procs/macos.rs`
  (`table`).
- Only a plain Quit reaches `RunEvent::Exit`: a copy taking over ends the process itself (the
  server tells it to quit, view.rs `take_over`), relaunch.sh sends SIGTERM, and `AppHandle::restart` on the main
  thread skips the exit events (tauri 2.12.5), so what must survive a relaunch is written as it
  changes: `frames.rs` (module header). tao marks a window full screen in
  `windowWillEnterFullScreen`, before its animation, and clears that before the last resize on
  the way out, so `is_fullscreen` keeps the animation's frames from being noted.
- A plain JS `listen()` hears events sent to any window, and a window's own `emit` goes to every
  window: `src/api/core.ts` (`onWindowEvent`), and `lib.rs` beside the Settings menu's `emit_to`.
- A window's label must be listed in `src-tauri/capabilities/default.json` (a `*` at the end
  matches the rest), or its page's `listen` is refused and it never hears an event (2026-09-30):
  `lib.rs` (`every_window_may_listen_for_events`, whose list a new window's label goes in too).
  The preview's stub allows everything, so it can't show this.
- A menu item's icon as raw RGBA, `{rgba, width, height}`, which needs none of Tauri's image
  features though its JS types don't list it, and muda's 18-point item images: `src/contextMenu.ts`
  (`MenuImage`, `menuItems`), codealong-core's `editors.rs` (`ICON_PX`, `menus_take_the_icons_as_pages_send_them`).
- `show()` orders a window front without activating the app; `set_focus()` activates it.
  Commands without `async` run on the main thread; one marked `async` that can wait on something
  slow goes through `app_commands.rs` (`blocking`, which says why; tauri-macros 2.6), and errors go to a
  window as `util::words`.
- On Windows a page's command can run in the middle of `setup` (read from the sources of tauri
  2.13.1, wry 0.58.2, webview2-com 0.39.1 and tao 0.38.0, 2027-01-01, after issue 1381's log; not
  seen on a Windows, but a Mac build whose `setup` ran the main run loop for 4 s before
  `updates::setup` ended in the same panic). Tauri makes the config's windows, whose pages start loading, and then calls
  `setup` (`app.rs` `setup`), all inside the loop's first event. WebView2 makes an environment and a
  controller only while its thread handles messages, so wry runs a loop of them for each webview
  (`wait_with_pump`), and WebView2 hands over what a page already up asks from there, straight to
  the command handler. A panic under that call can't unwind, so it ends the app. tao keeps what
  comes to it meanwhile (window and menu events, `run_on_main_thread` from other threads) until the
  event is over (`runner.rs` `should_buffer`). macOS and Linux hear a page only once `setup` has
  returned: wry runs no loop there as it makes a webview. So commands wait for the end of `setup`
  on every OS: `startup.rs`.
- Transparent windows need `macOSPrivateApi` in tauri.conf.json and the `macos-private-api`
  feature. `data-tauri-drag-region="deep"` drags from anywhere inside except controls, and a
  double-click there zooms the window (its `drag.js`): what takes a double-click of its
  own says `"false"` there (SessionHeader.tsx `SessionName`), unless its tag, role or `tabindex`
  makes it a control.
- The menu bar item is Tauri's tray (tauri 2.13.0, tray-icon 0.27.0): `menubar.rs` (module
  header). Its calls wait for the main thread when made from another. tray-icon draws an image at
  its pixels over the scale it's given, at most 22 points tall (0.25 drew every image 18 points
  tall); Tauri's `Image` gives none, a pixel a point, so `put_mark` hands the 36-pixel template
  to tray-icon itself at two pixels a point. Its `set_icon` turns the template off, so a template
  goes on with `set_icon_templated`. Its menu's events reach every `on_menu_event`
  handler, the app's menus' too, so ids carry a prefix. On Linux the first item made loads
  libayatana-appindicator3, and a missing library panics there (`make`); with the library but
  nothing on the session bus to show items, it's made and never seen
  (`os::windows::tray_shown`).
- tauri-plugin-global-shortcut's `register` and `unregister` wait on the main thread, so they're
  called off it: `quick.rs` (`apply_shortcut`), `lib.rs`. Carbon's `RegisterEventHotKey`
  succeeds for keys another app already holds, so clashes can't be found by registering. Apps
  keep theirs in their preferences: the KeyboardShortcuts library as `KeyboardShortcuts_<name>`
  = `{carbonKeyCode, carbonModifiers}` (ChatGPT in `com.openai.chat`), macOS in
  `com.apple.symbolichotkeys`, which lists only the ones changed from their defaults.
- Tauri's `plugin:menu|popup` (2.11.6, the same in 2.12.0) keeps the page's resource table
  locked while a menu is up, which hung the app: `app_commands.rs` (`popup_menu`).
- A right-click's native menu (muda's `popUpMenuPositioningItem`) runs its loop while the button
  is still down, and the loop takes its release: WebKit then takes that button as held, so the
  next press of the left comes to the page as a `pointermove` naming button 0 (the Pointer Events'
  chorded press), not a `pointerdown`, every move of its drag names button 0 too (WebKit's last
  button stays the right's), and only its release comes as a `pointerup`. ⌃-click comes as a
  `pointerdown` of button 0 with `ctrlKey`, then `contextmenu`. Both seen in a WKWebView harness
  (Swift, events sent straight to the web view, the right button's release left out) on
  2026-11-14; that the real menu's loop takes the release is read from muda's code and AppKit's
  menu tracking, not seen. The terminal goes by both (`ui/terminal/controller.ts` `pointer`);
  anything else that reads presses from pointer events misses the first press after a menu.
- The links macOS opens with an app (LaunchServices, checked with two stub apps claiming a
  made-up scheme in `CFBundleURLTypes`, macOS 26.6, 2026-11-10). Left to itself it opens a
  scheme's links with the app it registered last. `NSWorkspace`'s
  `setDefaultApplication(at:toOpenURLsWithScheme:)` makes one app the scheme's from then on: it
  answered at once and asked nobody, for a scheme that's an app's own, from a program that
  wasn't either app. The choice is kept by bundle ID (`LSHandlers` in
  `com.apple.LaunchServices/com.apple.launchservices.secure`): it held when the other app
  registered again, went to the other while the chosen app was unregistered, and came back with
  it. A click that launches the app is delivered (`application:openURLs:`) before
  `applicationDidFinishLaunching`. An app under a temporary folder (`/private/tmp`) is
  registered `launch-disabled in-temp-dir` and opens no links, whatever it claims;
  `lsregister -dump` shows each app's flags and claimed schemes.
  `os/apps/macos.rs` (`opened_links`, `claim_links`), `front.rs` (`open_links`).

## Unchecked

- Not yet checked by hand (2026-11-10): a link to a session that launches Codealong, the app
  closed when it's clicked (`front.rs` `open_links`): that the main window takes the link once
  it's up and shows the session. With Codealong Dev running, `open codealong://session/<key>`
  and one with only the start of an id each showed its session (a capture of the window,
  2026-11-10), and the preview shows the page taking a link that came before it
  (`opened-link-check.js`). Nor a click on a link's words in a real terminal; nor a Codealong
  in Applications that claims the scheme beside Codealong Dev (the one installed then didn't
  yet), where the stub apps say Codealong Dev's claim holds.

## Elsewhere

- The windows that float (panels and their levels, which has the keyboard, the notch, the quick
  panel, the peek) and what WebKit does in a page are in `windows.md`.
- A terminal's app that macOS won't bring forward for a background process is in `terminals.md`
  (Ghostty) and `rex.md`.
