---
paths:
  - "src-tauri/src/aside/"
---

# Aside

What Aside Browser (`1.0.1125.1` / Aside CLI `1.26.1126.1735`) records and accepts on macOS and
Windows. Paths are under `src-tauri/src/`.

- **App and bundle:** Chromium-based browser (`Aside.app`, bundle ID `at.studio.AsideBrowser`),
  with Chromium's `scripting.sdef` (`NSAppleScriptEnabled = true`). `CFBundleURLTypes` only
  registers `http`, `https` and `file` — there is no `aside://` OS deep link.
- **Accounts and folders:** `~/.aside/accounts.json` lists accounts (`id: 0, 1, 2, …`, `name`,
  `email`, `authStatus`, `hasSession`, `profileBindings: [{ profileId, profilePath }]`). Each
  account keeps its own state under `~/.aside/u/<id>/`, so each maps to its own Codealong account
  (`Adapter::extra_dirs`). `u/0` is the default (`~/.aside/u/0`).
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
- **Opening in Aside:** `sessions.browser_binding` stores `windowId`, which matches Chromium
  AppleScript's `id of every window` on `application id "at.studio.AsideBrowser"` 1:1. Raising
  that window (and selecting the tab matching `session_tabs.url`) lands in the session's window;
  when closed, Codealong falls back to opening Aside with `--profile-directory=<dir>` from the
  account's `profileBindings`.
- **Guard suspensions & questions:** `sessions.suspension` (JSON) and `sessions.tool_state.question`
  capture pauses requiring user input; Aside restricts Guard approval to its browser UI, so
  Codealong surfaces them as `Status::Needs` and opens Aside.
- **Providers & limits:** Aside connects to Claude Pro/Max and ChatGPT/Codex via OAuth directly
  from `Aside Daemon` (writing nothing to `~/.claude` or `~/.codex`), alongside API keys and
  local models; Codealong marks Aside accounts `no_limits` to avoid duplicate quota bars.
