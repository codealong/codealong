---
paths:
  - "src-tauri/crates/engine/src/aside/**"
---

# Aside

What Aside Browser (`1.0.1125.1` / Aside CLI `1.26.1126.1735`) records and accepts on macOS and
Windows. Paths are under `src-tauri/crates/engine/src/`, or `src-tauri/crates/core/src/` for `launch`, `config`, `perf`, `prices`, `editors`, `attachments`, `shortcut` and `boundary` (codealong-core's).

- **App and bundle:** Chromium-based browser (`Aside.app`, bundle ID `at.studio.AsideBrowser`),
  with Chromium's `scripting.sdef` (`NSAppleScriptEnabled = true`). `CFBundleURLTypes` only
  registers `http`, `https` and `file` — there is no `aside://` OS deep link.
- **Accounts and folders:** `~/.aside/accounts.json` lists accounts (`id: 0, 1, 2, …`, `name`,
  `email`, `authStatus`, `mode`). Real `accounts.json` omits `hasSession` on signed-in cloud
  accounts (`authStatus == "active"` with an `email`), while unused local-only accounts have
  neither `email` nor sessions. Aside is an auto-discovered integration (`[aside]` in
  `config.toml`, Settings › General) rather than a coding-subscription entry in `[[accounts]]`
  (`Adapter::is_account() -> false`, `Accounts::managed_accounts`), so active `u/<id>` folders
  are synthesized in memory for readers, helper linking, search, `harness::find`, and the token
  ledger without appearing in Settings › Accounts, Routing, Reviews, Usage, or Setup.
- **Database (`state.db`, WAL mode):** `<home>/state.db` holds `sessions`, `session_turns`,
  `projects` (`workspace_path`), `session_tabs` (`target_id`, `url`) and `routines_v1`. Open with
  `harness::open_database` (never `?immutable=1`, which misses WAL writes and ephemeral deletes)
  and watch `state.db-wal` via `DatabaseMarks` (`Adapter::databases() -> &["state.db"]`).
- **Timestamps:** `state.db` columns (`created_at`, `updated_at`, `read_at`, `started_at`,
  `finished_at`, `aborted_at`) are Unix **seconds**; `tool_state.execution.startedAt` and
  `messages.jsonl` `timestamp` / `completedAt` are Unix **milliseconds** (`aside/db.rs` `to_ms`).
- **Transcripts (`messages.jsonl`):** `<home>/sessions/<YYYY-MM-DD>_<id>/messages.jsonl`. Lines
  have `role` (`user`, `assistant`, `toolResult`, `turn-lifecycle`). `assistant` content parts
  are `thinking`, `text`, and `toolCall` (`id`, `name`, `arguments`). When a JSONL file is absent
  (e.g. an ephemeral session before flush), `session_turns` provides a prompt/answer fallback.
- **Ephemeral CLI sessions & `cwd`:** `aside exec` ignores the caller's working directory and
  sets `cwd = ~/.aside/u/<id>` (`ephemeral = 1`, `trigger = {"type":"user","source":"cli"}`).
  With `aside settings save-sessions disable` (the default), `Aside Daemon` purges ephemeral rows
  and session folders ~15 minutes after completion (`[SessionLifecycle] Purged … ephemeral`).
  Codealong keeps a 10-minute in-memory summary (`aside::EPHEMERAL_KEEP_MS`, including cached
  turns) after a purge so completed helpers stay inspectable briefly; `aside settings
  save-sessions enable` persists them on disk.
- **Child/helper session linking (`aside/child.rs`):** Aside-internal child sessions
  (`sessions.parent_id`) are emitted directly as helpers of their parent Aside session. External
  coding agents invoking `aside exec`, `aside "<prompt>"`, `aside session resume`, or `aside mcp`
  are linked as helpers via live process ancestry (`board::run_started_by` + prompt/ID/account
  matching) and a transcript backstop (`engine/records.rs` extracting 16-char Aside IDs from
  `.aside/u/*/sessions/*_<id>/`, `aside exec --json`, `mcp__aside__exec`, and `aside session`
  commands), persisted in `origins.json` (`origins::ended_helpers`).
- **Where a session runs:** always in Aside's browser, whatever started it, so its `surface` is
  `App`. A row's `trigger` (`{"source":"sidepanel"}`, `"cli"` for `aside exec`) says only who
  started it, which `aside/child.rs` goes by to tell a caller's session from one you opened.
- **Opening in Aside & Chromium profiles:** `sessions.browser_binding` stores `windowId`, which
  matches Chromium AppleScript's `id of every window` on `application id "at.studio.AsideBrowser"`
  1:1. Raising that window (and selecting the tab matching `session_tabs.url`) lands in the
  session's window; when closed, Codealong falls back to opening Aside with
  `--profile-directory=<dir>` from the account's `profileBindings` or by matching `email` against
  Aside's Chromium `Local State` (`~/Library/Application Support/Aside/Local State`). `chrome.rs`
  also exposes Aside's `Local State` profiles alongside Chrome's (`aside:<name>` IDs, keeping plain
  Chrome IDs backwards-compatible) for `[apps] browser` (`""`, `"aside"`, `"chrome"`), project,
  worktree preview, and account profile pickers, and right-click link menus (which list whichever
  browser matches `[apps] browser` first).
- **Guard suspensions & questions:** `sessions.suspension` (JSON) and `sessions.tool_state.question`
  capture pauses requiring user input; Aside restricts Guard approval to its browser UI, so
  Codealong surfaces them as `Status::Needs` and opens Aside.
- **Providers & limits:** Aside connects to Claude Pro/Max and ChatGPT/Codex via OAuth directly
  from `Aside Daemon` (writing nothing to `~/.claude` or `~/.codex`), alongside API keys and
  local models; Codealong marks Aside accounts `no_limits` to avoid duplicate quota bars.
- **Reply, steer, queue, stop & archive (`aside/send.rs`, `Way::Aside`):**
  - Busy session: `aside session steer --host local --account u<id> --json <id> -- <prompt>`
    when `now == true`, else `aside session queue ...` (runs after the current step, so
    its adapter's `takes_between_steps` is true, which `src/harness.ts` `TAKES_BETWEEN_STEPS`
    reads from the generated harness table).
  - Idle session: `aside session resume --host local --account u<id> --timeout 2s --json <id> -- <prompt>`.
    When the turn runs past `--timeout`, the CLI exits `1` with stdout JSON `{"outcome":"timed_out",...}`
    while the turn keeps running in `Aside Daemon`; Codealong treats `timed_out` (and other
    running/suspended outcomes) as successful delivery.
  - Stop: `aside session stop --host local --account u<id> --json <id>`.
  - Archive: `aside session archive --host local --account u<id> --json <id>`. Aside CLI has no
    unarchive command, so unarchiving a session archived in Aside fails clearly while local-only
    archives unarchive cleanly.
- **Token ledger (`aside/ledger.rs`):** Reads `<home>/sessions/*/messages.jsonl` `assistant`
  lines (`usage`: `input`, `output`, `cacheRead`, `cacheWrite`, `cacheWrite1h`, `reasoning`,
  `cost: { total, totalFromProvider }`), seeding `folder` and `parent` from `state.db`.
  - `cacheWrite` includes `cacheWrite1h` (`input + output + cacheRead + cacheWrite == totalTokens`),
    so map `cache_write = cacheWrite.saturating_sub(cacheWrite1h)` to prevent double-counting.
  - Pass `TokenUse::cost = Some(total)` only when `cost.totalFromProvider` is true; OAuth
    subscription estimates (`totalFromProvider: false`) stay `None` so `prices.rs` prices them.
  - Ephemeral CLI sessions' tokens are captured while their JSONL is on disk (or permanently when
    `aside settings save-sessions enable` is set).
