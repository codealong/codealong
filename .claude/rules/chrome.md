---
paths:
  - "src-tauri/crates/engine/src/chrome.rs"
  - "src-tauri/crates/engine/src/chrometabs.rs"
  - "src-tauri/crates/engine/src/previews.rs"
  - "src-tauri/crates/engine/src/devtools.rs"
  - "src-tauri/crates/engine/src/devtools/standin.rs"
  - "src-tauri/crates/engine/src/devtools/allow.rs"
  - "src-tauri/crates/engine/src/devtools/reach.rs"
  - "src-tauri/crates/engine/src/devtools/gate.rs"
  - "src-tauri/crates/engine/src/devtools/gate/link.rs"
  - "src-tauri/crates/sys/src/os/accessibility.rs"
  - "src-tauri/crates/engine/src/cli/browser.rs"
---

# Chrome

What Google Chrome and the Claude in Chrome extension keep and answer, as chrome.rs and
chrometabs.rs read them, moved from CLAUDE.md's Harness facts: Chrome 154 (Chromium's source and
this Mac, 2026-09-29) and Claude in Chrome 1.0.97, `fcoeoabgfenejglbffodgkkbkcdhcgfn`
(2026-09-30). Paths are under `src-tauri/crates/engine/src/`.

## Google Chrome

- Profiles in `Local State`, and opening a page in one with `open -n -b com.google.Chrome --args
  --profile-directory=<folder> <url>`: `chrome.rs` (module header). Not said there: Chrome
  rewrites `Local State` while it runs, not at once, so a profile made a moment ago can be
  missing from it.
- A tab's AppleScript `id` is the id extensions get for it, unique across all profiles'
  windows, and windows are held by id: `chrometabs.rs` (module header, `SHOW_TAB`). Not said
  there: that comes from Chromium's `tab_applescript.mm` and `extension_tab_util.cc`, and one
  Chrome process runs every profile's windows, which one `every window` lists. By
  `window_applescript.mm`, `set active tab index of w to i` activates the tab through the tab
  strip and `set index of w to 1` orders the window front. Windows have no profile property.
- A profile's History (`visit_time` in microseconds since 1601, read as immutable while Chrome
  holds it locked): `chrometabs.rs` (`by_history`, `open_history`).

## Claude in Chrome

- Chrome starts the native host (`Claude.app/Contents/Helpers/chrome-native-host`, or Claude
  Code's `~/.claude/chrome/chrome-native-host`) once per profile with the extension; each
  listens on `/tmp/claude-mcp-browser-bridge-$USER/<pid>.sock`, and nothing in its arguments
  names the profile.
- The "Tab Context" block that ends each result of its tools (`mcp__claude-in-chrome__*`), and
  `tabs_context_mcp`'s JSON: `chrometabs.rs` (module header, `result`). Not said there: a call
  that closed the group's last tab says "Group is now empty (auto-removed)", other tools'
  results can carry the JSON as "Tab context (from front-loaded tabs_context_mcp)", and a group
  closed under a session answers "This session's tab group no longer exists".
- `list_connected_browsers` answers `[{deviceId, name, osPlatform, connectedAt, isLocal,
  inUse}]`: a device is one profile's extension, and names like "Browser 2" change with the
  list. How `select_browser {deviceId}` and `switch_browser` answer: `chrometabs.rs` (`result`).
- The extension's storage (LevelDB: `bridgeDeviceId`, `tabGroups`, how soon a gone group's
  record is dropped): `chrometabs.rs` (module header). Not said there: it keeps `displayName`
  too, and rewrites `tabGroups` whole on each change.
- Claude Code keeps the Claude in Chrome device it talks to as `chromeExtension.pairedDeviceId`
  (and `pairedDeviceName`) in the account's state file (`claude/trust.rs` `state_file`);
  Codealong pairs an account whose `chrome_profile` has the extension signed in with that
  profile's `bridgeDeviceId` (`chrometabs.rs` `profile_bridge_device_in`, 2026-12-03/04).
- A profile is open when `Local State`'s `profile.last_active_profiles` lists it and its LevelDB
  `LOCK` is held. The plugin's `PreToolUse` hook for `mcp__claude-in-chrome__*` runs `codealong
  session hook chrome-ready`, which opens a closed one with `open -g -n` and waits for the lock
  (`chrometabs.rs` `ensure_chrome_profile_for_home`); a Chrome already running may still bring
  the window forward.
- Whether an account's agents can drive Chrome, as its card's Chrome line says: Claude in
  Chrome's extension and native host (`claude/mod.rs`), Chrome's remote debugging (`chrome.rs`
  `RemoteDebugging`), Codex's routes, chrome-devtools-mcp, Playwright MCP or the ChatGPT
  extension with its native host (`codex/mcp.rs`), and Antigravity's `mcp_config.json`
  (`antigravity/mod.rs` `mcp_config_file`).

## Chrome DevTools MCP

chrome-devtools-mcp 1.15.0 (its npm package's `out/Default/gen/src`, and a headless run,
2026-12-04), behind `codealong browser mcp`:

- What its results say of pages, and that `pageId` is required on page tools (`pageIdRouting`,
  on by default since the CLI resolves it so): `devtools.rs` (module header). Not said there:
  `structuredContent` (`pages`, `openedPages`, `navigatedToUrl`) is sent only with
  `--experimentalStructuredContent`, so the text is what's read; and `get_tab_id`'s "tab ID" is
  puppeteer's `_tabId`, the tab target's DevTools id, not the id AppleScript and extensions use,
  so a chip finds its tab by URL.
- `--autoConnect` reads the running Chrome's `DevToolsActivePort` (Chrome 144 and later, remote
  debugging turned on at `chrome://inspect/#remote-debugging`), Chrome asks before letting it in,
  and it has the tabs of every profile with a window open, there being no flag for one (up to
  1.17.0): its `list_pages` named two profiles' tabs together on Chrome 159 (2026-12-30), where this
  file said until then that it had the default profile's alone.
  `--remote-debugging-port` is refused on Chrome's default user data folder, so a Chrome started
  with a port has a separate profile, without your sign-ins.
- `--backgroundNewPages` opens `new_page`'s tabs in the background and takes `background` off the
  tool's schema; the new page is selected either way. Usage statistics go to Google unless
  `--no-usage-statistics`.
- What its `initialize` and `tools/list` answer, which `codealong browser mcp` answers for it until
  a session's first tool call (`devtools/standin.rs`): `McpServer` in its `index.js` declares
  `capabilities: { logging: {}, tools: { listChanged: true } }`, answers `logging/setLevel` with
  `{}`, and registers its tools once at start from its arguments (`createTools`) and its config
  file (`config/ConfigLocator.js`: `$PLUGIN_DATA/cd4a.config.json`, else
  `$XDG_CONFIG_HOME/cd4a/config.json` or `~/.config/cd4a/config.json`; `--watchConfig` reloads it
  and sends `tools/list_changed`). Its MCP library answers with the protocol version asked for
  when it supports it, so the answers are kept by version as well as by arguments and the config file's text. Once
  `initialized`, it asks the client `roots/list` if the client offered roots, and a tool call
  waits up to 5 s for that answer. It connects to Chrome only at the first tool call
  (`#ensureContext`), so Chrome's prompt to allow it came then before this too. Started by npx,
  it was 5 to 20 s from `npm exec` to the server's node on this Mac under load (2026-12-11), each
  about 45 MB.
- Chrome asks "Allow remote debugging?" for each session a server requests over `--autoConnect`,
  with nothing to remember the answer (developer.chrome.com's "Let your coding agent debug your
  browser session with Chrome DevTools MCP", read 2026-12-11), so the server an idle stop makes
  way for asks again. Watched on Chrome 154 (2026-12-13), with a bare WebSocket to the path in
  `DevToolsActivePort`: the prompt is a sheet (`AXSheet`) on Chrome's front window, whose
  Accessibility tree holds an `AXHeading` "Allow remote debugging?" and three `AXButton`s,
  "Turn off in settings", "Cancel" and "Allow", their titles and descriptions alike; System
  Events' `AXPress` on Cancel answered it. Until it's answered the connection is open at both
  ends (ESTABLISHED, Chrome's in the browser process, which also holds the listener) and the
  WebSocket upgrade unanswered; Cancel closed it (1006). chrome-devtools-mcp's end is held by its
  `chrome-devtools-mcp` node process, under `npm exec`, under the relay. With the screen locked,
  Accessibility listed no Chrome windows at all, so nothing there can be pressed, while a
  connection let in before the lock goes on working: a session that called every 15 minutes drove
  Chrome for ten hours behind the lock (2026-12-19), until an idle stop made way for a server
  whose every call then timed out. cli/browser.rs `Relay::rest` stops none while it's locked.
  devtools/allow.rs presses it. Pressing a button whose sheet has gone answers -25202
  (`kAXErrorInvalidUIElement`).
- chrome-devtools-mcp 1.15.0 makes one connection as it starts, and tries again only when one
  breaks (`BrowserManager.js` `#connectWithRetry`): counted by process at a proxy in front of a
  headless Chrome, in three runs (2026-12-30). Two `Allowed` lines in server.log for the same
  processes, about one press in three, are then most likely one sheet pressed twice, as it was
  slow to go; not watched, as the screen was locked. (Two runs on 2026-12-13 were read as two
  connections, each with a prompt.)
- What the DevTools protocol says of profiles (Chrome 159, a scratch Chrome with two of them,
  2026-12-30), which the gate goes by: `devtools/gate.rs` (header). Not said there:
  `Target.getBrowserContexts` lists only contexts a debugger made, never the other profiles', and
  its `defaultBrowserContextId` moves to the profile whose window was opened or used last. For a
  context that isn't the default, `Target.createTarget` and `Storage.getCookies` answer "Failed to
  find browser context", while tabs there can be attached to and driven. A trace started
  in a tab's session (`Tracing.start`, with chrome-devtools-mcp's categories) had nothing of a tab
  as busy in the other profile, so the gate passes it on. Headless Chrome opens no
  second profile (`--profile-directory` to a running one fails on its `SingletonLock`), so testing
  two takes windows: `devtools/gate/link/tests.rs` `a_real_chrome_shows_a_session_its_own_profile_alone`.
- `--autoConnect` with `--userDataDir=<folder>` reads `DevToolsActivePort` from that folder
  (`BrowserManager.js`), which lets a relay run under another HOME reach your Chrome.
- Its page ids are a count for the whole process (`McpContext.js` `nextPageId`), which goes on
  over a reconnect, so a stale id there is "No page found"; a new process counts from 1, and the
  id may be another tab's. 31 of its 33 tools require a `pageId`, all but `list_pages` and
  `new_page`: `devtools/standin.rs` (`ids_gone`). It leaves when its stdin ends
  (`bin/chrome-devtools-mcp-main.js`). Its own `--idleTimeout` only lets go of the browser: the
  two node processes stay.
- Harnesses open with `server/discover` (MCP 2026-07-28, which has no `initialize`): Claude Code
  2.1.346 (`id: "server-discover-probe-1"`), Codex 0.177.1 and Antigravity 1.5.29, each watched
  with a logging server on 2026-12-11. chrome-devtools-mcp 1.15.0 answers it `-32601`, though its
  library knows the method, and they go on to `initialize` (2025-11-25, 2025-06-18 and 2025-11-25),
  `notifications/initialized` and `tools/list`. The stand-in refuses it itself: passed on, it
  started the server at every launch. A newer chrome-devtools-mcp that takes it needs looking at.
- Under Codex's app-server (0.156.1 under codex-acp, 2026-12-04), each thread starts its own
  `codealong browser mcp`, a child of the app-server, in the thread's folder, with none of the
  thread's environment (no `CODEX_THREAD_ID`): its session is found by its calls
  (`devtools::Call`, `Conversation::turn_calls`), as `.claude/rules/codex.md` says Codex records them.

## Unchecked

- Chrome, 2026-09-29: `set active tab index` and `set index of w to 1` (in `SHOW_TAB`) not yet
  watched on a window in use.
