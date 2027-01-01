---
paths:
  - "src-tauri/crates/engine/src/codex/**"
---

# Codex

What Codex's app and CLI record and accept, moved from CLAUDE.md's Harness facts, which were
checked on this Mac, most of them by reading the apps' own bundles and files. Paths are under
`src-tauri/crates/engine/src/`, or `src-tauri/crates/core/src/` for `launch.rs` and `config.rs` (codealong-core's).

- Rollouts, `archived_sessions/` and the thread index (`session_index.jsonl`):
  `codex/rollout.rs` (header, `archived_rollout_files`). Codex's shared state is in
  `state_5.sqlite`. A rollout is made empty before its session meta is written, so a reader can
  find it without its first line (`codex/rollout.rs` `never_shown`); archiving a thread moves its
  rollout from `sessions/` into `archived_sessions/`, so the reader drops the old `sessions/` path
  immediately when the archived copy appears (`codex/reader.rs`), and archiving one already in
  `archived_sessions` is refused ("no rollout found for thread id", `codex/mod.rs`
  `already_archived`).
- Turns (`task_started` … `task_complete` or `turn_aborted`), reading back for the event that
  opened one, and how prompts are recorded and wrapped: `codex/rollout.rs` (`parse_rollout`,
  `prompt_of`, `request_of`).
- A turn cut off partway, and how Codealong knows nothing is running it any more: a terminal UI
  killed in a command (0.157.1 run without the daemon, in tmux, 2026-10-12) leaves its rollout
  after `task_started`, the call and its output, and a `token_count`: no `task_complete` or
  `turn_aborted`, and its command runs on. Whatever has a thread loaded holds its rollout open:
  the terminal UI without the daemon, the daemon behind one with it, the app's app-server (every
  thread it has loaded), the app-server under codex-acp. `codex/terminals.rs` (`held_rollouts`),
  `codex/reader.rs` (`let_go_now`, `let_go`: not when `ps` failed, nor for a rollout grown since the
  last look, which a half-written last line from a killed writer doesn't keep doing), `board/sessions.rs` (`codex_session`'s `cut_off`). Not said there: the
  0.157.1 CLI couldn't use the 0.162.1 daemon here ("Cannot use the background server ·
  Experimental feature request failed", offering "Run without daemon this time"), so whether the
  daemon finishes a turn whose terminal UI died is unchecked; it holds the rollout while it runs
  one, so it isn't taken as cut off meanwhile.
- A turn the app stopped as it quit: the app-server's `shutdown` aborts every running turn as a
  Stop does (`turn_aborted`, `reason: "interrupted"`, the same `<turn_aborted>` developer
  message), so the rollout can't tell the two apart, and only the app's logs say when its process
  ended. On the restart of 2026-10-19 the app logged `[mac-system-shutdown] macOS system shutdown
  requested; allowing app quit` (nothing is logged for a Stop, nor for Cmd-Q), its last line came
  0.36 s later, and its three running turns were aborted 0.12 to 0.18 s after that last line:
  `codex/applog.rs` (module header, `Quits`), `codex/rollout.rs` (`ThreadInfo::interrupted_at`),
  `board/sessions.rs` (`codex_session`'s `quit`). Not checked: the terminal UI or the CLI's daemon as the
  Mac shuts down, which may abort their turns the same way, with no log of the app to show it.
- One process writes a thread: whatever loads it holds `<CODEX_HOME>/thread-writer-locks/<thread>.lock`
  open with a lock on it (`lsof` shows the holder), and another is refused ("thread … already has
  an active writer"). A 0.162.1 terminal UI in tmux held its thread's lock itself, not through the
  daemon, and let go of it as `/quit` ended it (2026-10-16). So the app can't go on with a thread a
  terminal runs, and Open in Codex waits for it to end (`codex/mod.rs` `targets`). `codex app
  [PATH]` opens only a folder in the app; the CLI has nothing like Claude Code's Remote Control.
- The permissions a turn ran with, as Codex's own status line names them (0.157.1's tui
  `permissions_display`, `approval_mode_display`): `codex/rollout.rs` (`turn_mode`). Switching a
  terminal UI's with its `/permissions` list, and the `thread_settings_applied` line a pick writes
  at once (`active_permission_profile.id` `:workspace`, `:read-only` or `:danger-full-access` in
  place of a sandbox): `codex/rollout.rs` (`settings_mode`, `PICKED`, `mode_at_end`),
  `codex/mod.rs` (`mode_picker`), `cycle.rs` (`pick`). Not there (0.162.1, in tmux, 2026-10-24):
  config.toml's own profiles are listed after the four; `/permissions` is taken mid-turn too;
  Shift+Tab steps the collaboration mode (Plan), not the permissions; the keymap's
  `chat.next_permission_mode` and `previous_permission_mode` have no keys unless you give them
  some. A `turn_context` also has `permission_profile` and `file_system_sandbox_policy`;
  `approvals_reviewer` is `auto_review` where config.toml says `guardian_subagent`. Its `effort`
  is the turn's reasoning effort (`xhigh`; `collaboration_mode.settings.reasoning_effort` repeats
  it), which a session shows after its model (`codex/rollout.rs` `apply_event`).
- Approvals aren't recorded anywhere on disk: not in the rollout, `logs_2.sqlite` or the app's
  logs. A call left without its output past its tool's limit is taken as Needs you:
  `codex/rollout.rs` (`ThreadInfo::pending_calls`, `call_limit_ms`), `board/sessions.rs`
  (`codex_unanswered`). Where Codealong's `PermissionRequest` hook is in the account, it says so
  for sure as Codex asks: what Codex hands a hook (0.162.1), how a note is matched to its call and
  let go, and the prompt's keys: `codex/asks.rs` (module header, `waiting`), `codex/mod.rs`
  (`pending`, `answer`). When the hook yields no answerable prompt (`Approve for me` escalations,
  multiple asks in one turn, MCP/permissions prompts, custom `[tui.keymap]`, or no hook),
  `codex/screen.rs` falls back to reading Codex's live `ApprovalOverlay` off the terminal screen
  (`launch::screen_of`: tmux, Rex, Codealong terminals) and answering it with arrows and Return.
- A `SessionStart` hook (0.172.0, the 0.177.3 codex-acp runs, and the app's 0.152.1) runs once on a
  thread's first turn after `thread/start` or `thread/resume`, never on later turns, with
  `{session_id, source, transcript_path, cwd, model, permission_mode, hook_event_name}` on stdin
  (`source` startup, resume, clear, compact or fork; `session_id` the thread's id) and only
  `CODEX_HOME` in its environment, no thread id. What it prints, plain or as
  `hookSpecificOutput.additionalContext`, goes to the model as a developer message
  (`hooks.additional_context`) ahead of the request: a scratch `CODEX_HOME`'s app-server recorded
  it before its unsigned request failed (2026-12-05). Codealong's: `codex/hook.rs`
  (`SESSION_START`), whose command is `cli/whoami.rs` (`codex_session_start`). Not checked: whether
  the terminal UI shows what it printed, and whether subagent threads run it.
  Its hook in `hooks.json` and trusting it: `codex/hook.rs`,
  `codex/appserver.rs` (`trust_hook`). Not there (0.162.1's code): hooks are stable and on
  (`features.hooks`), `hooks.json` beside config.toml and config.toml's `[hooks]` are both read,
  a plugin's `hooks/hooks.json` too, and a hook's key is `<file>:permission_request:<group>:<index>`;
  the hook runs before the reviewer agent (Approve for me) and before the prompt, and a decision
  it prints (`hookSpecificOutput.decision.behavior` allow or deny, or exit 2 with words on
  stderr) skips both; a hook that's still running holds the prompt back, so Codealong's returns
  at once. Its timeout defaults to 600 s. The prompt's keys are `[tui.keymap]` settings
  (`approval.approve` `y`, `approve_for_session` `a`, `approve_for_prefix` `p`, `deny` `d`, which
  goes on without running it, `decline` Escape or `n`, which stops the turn, `cancel` `c`), which
  Codealong takes as they come. A hook's run left nothing in the TUI's screen when it printed
  nothing, and the hook's environment had no `CODEX_HOME` for `~/.codex` (in tmux, 2026-10-24).
- Questions the agent asks without waiting on them (`request_user_input_async`, 0.169.0's Default
  mode, where the model's catalog gives it that tool; `request_user_input` is Plan mode's, which
  codex-acp asks as a form, acp/forms.rs): the call answers `{"accepted":true}` at once, the
  questions are an `item_completed` `AgentMessage` with `delivery: "async"` and `questions`, and
  the agent goes on, ends its turn, or sleeps in it a minute at a time waiting (2026-11-24). Your
  next message answers them, in Codex's `<send_user_message_question_reply>` envelope with each
  question's id; its terminal UI steers that into the live turn and lets an unanswered question
  expire after 30 s. codex-acp 1.13.1 passed none of it on, and 2.14.1's async form elicitation
  (`_meta.codex.delivery: "async"`) is refused with `-32601` (`acp/permissions.rs` `on_form`) so
  it stays non-blocking and handled through `codex/aside.rs` (module header),
  `codex/rollout.rs` (`ThreadInfo::asked_aside`), `board/sessions.rs` (`codex_session`), and for
  a session Codealong runs `acp.rs` (`overlay`), `acp/steer.rs`, `actions/aside.rs` (`answer`).
- Commands (`CommandExecution`, with the folder the agent chose as a `file://` URL), file edits
  (`FileChange`) and the PRs a thread made: `codex/rollout.rs` (`work_of`, `file_path_of`,
  `pr_made`). Scripts don't `cd`, and many run outside the thread's own folder.
- The app runs every thread's commands under its one `codex app-server` process, so `codealong`
  finds the thread that runs it by the calls with no output yet at the end of a rollout:
  `codex/conversation.rs` (`open_calls`, `call_items`), `codex/background.rs` (`runs_its_commands`).
  The app's `exec` tool's `input` is JavaScript holding the command in a string literal
  (`tools.exec_command({cmd:\"…\"})`); a `function_call`'s `arguments` are JSON.
- Background terminals, a command still running when its `exec_command` call returned (the TUI's
  `/ps` lists them and `/stop` ends them all; the app-server has `thread/backgroundTerminals/list`,
  `terminate` and `clean`): how the rollout says one started, what it printed and that it ended,
  and why an end can come before its start there: `codex/background.rs` (module header),
  `board/sessions.rs` (`codex_tasks`). Each runs as `/bin/zsh -c <command>` (`-lc` for a login shell) under
  the Codex process that runs the thread (macOS's `ps` writes a tab and a newline in it as `\011`
  and `\012`), and a plain command takes its shell's place, so the table shows the command itself
  (`zsh -c 'sleep 8'` is `sleep 8`; checked through Codex's own exec tool too). So the table is
  no sign of whether one runs: a thread runs its terminals while a Codex process holds its
  rollout and they started after it took the thread up, as far as that's known: after it started,
  and after the thread was last let go of or handed from a process that's gone to another, which
  can happen between two looks (`codex/reader.rs` `let_go_now`, which looks at threads with terminals
  running as at open turns, `note_holders`, `terminals_since`; `codex/terminals.rs`
  `held_rollouts`), since a process that goes may write no end for them and one that loads the
  thread later, even one running already, doesn't have them. Stop
  finds one under the thread's own terminal UI, or for the app's threads by `CODEX_THREAD_ID`
  where no other session's variable is there too (`harness::names_only`), which macOS hides from
  other processes for its own programs (`/bin/zsh`), so only once the command is a program of its
  own (`node`): `harness::task_shell`.
- A thread's commands are given `CODEX_THREAD_ID` and `CODEX_SESSION_ID`, both the thread's ID,
  and keep what Codex was started with (a `CLAUDE_CODE_SESSION_ID` among them): `codex exec` on
  0.156.1 (codex-acp's) and on 0.163.0-alpha.10.2 (the app's, which adds `CODEX_TOOL_CALL_ID`),
  2026-10-27. Codealong goes by it only for a thread it runs itself (`codex/mod.rs`
  `session_var`, `caller.rs` `hosted_above`), and for a headless run no session is above
  (`engine/sessions.rs` `with_run_origins`); the app's own threads are still found by their calls, since a
  terminal or tmux server started from a thread's shell keeps its ID after the thread moves on.
- `codex exec` runs (`originator: "codex_exec"`, `source: "exec"`, `thread_source: "user"`,
  0.157.1) are threads like any other, with nobody at them: `codex/rollout.rs`
  (`ThreadInfo::exec`), `board/sessions.rs` (`Session::headless`). An exec run doesn't hold its rollout
  open while it runs, nor does an app-server for it (lsof every half second through a 40-line
  reply, 0.157.1, 2026-10-14), so its process can't be told from its thread by open files, and
  `codex_session` gives it no pid: its session isn't found by its process's parents
  (`board::started_by`), and it's listed on its own rather than on the row of the session that
  ran it.
- Forks (`forked_from_id`), threads the app's agent made (`thread_source:
  "agent_created_thread"`, named in the `<codex_delegation>` that opens them) and subagents,
  which aren't threads of their own: `codex/rollout.rs` (`ThreadInfo::forked_from`,
  `started_by`, `parse_meta`, `delegated_by`).
- Side conversations, as Codex's `/side` makes them (0.157.1): `codex/side.rs` (`SideThread`,
  `last_turn`). Not there: without `excludeTurns` the fork is refused ("ephemeral paginated
  thread/fork requires `excludeTurns: true`"); `thread/start {ephemeral: true}` runs turns with
  nothing written too, and `thread/delete {threadId}` removes a thread and its rollout, archived
  or not (0.177.3, on a scratch `CODEX_HOME` 2026-12-16: Delete, `codex/appserver.rs`
  `delete_thread`), but refuses one a fork reads its history from, and takes a subagent forked
  from it along (0.180.0, `codex/retention.rs`); a
  `turn_context` line also names the turn's `effort`, and its `sandbox_policy` its roots. Codex's
  own `/side` injects a "Side conversation boundary" user message, gives its copy the thread's
  permissions too, and tells it to change nothing unless asked. Its terminal won't `/fork` while
  a side conversation is open ("Close the side conversation before forking another task", read
  in 0.162.1's program, not tried). A conversation of its own about a
  PR is `thread/start {ephemeral: true, cwd, sandbox: "read-only", approvalPolicy: "never",
  developerInstructions}` on the same app-server (`SideThread::fresh`); read-only, it read and
  `rg`'d files under Codealong's support folder outside its `cwd` (0.160, 2026-10-07). With its
  input and output closed partway through a turn, as a server becoming a new build closes them,
  the app-server ended within 4 seconds, exit 0, and an ephemeral thread writes no rollout: a
  copy doesn't outlive the server that started it (0.172.0, 2026-12-02). Running side turns support
  `turn/interrupt` to stop the turn and `turn/steer` (falling back to interrupting and starting a
  new turn) for Send now (`codex/side.rs`).
- Drawing pictures (session emblems): `codex/draw.rs` (module header). Not there (0.162.1,
  2026-10-27): `codex features list` has `image_generation` stable and on; a turn asked for a
  picture read the bundled `imagegen` skill (`~/.codex/skills/.system/imagegen/SKILL.md`) before
  drawing when it wasn't told not to; `background=transparent` is refused by gpt-image-2 (the skill keys out a
  chroma background instead); a run without `--ephemeral` is an ordinary `exec` thread. Pixel art
  asked for on a 16 by 16 grid came back as sprites on a looser grid of hard square pixels, at the
  picture's full size.
- A prompt's images, which are in the rollout twice: `codex/conversation.rs` (the comment above
  `prompt_images`, and `sent_images`). A pasted one's `local_image` path is
  `$TMPDIR/codex-clipboard-<uuid>.png`.
- Whether OpenAI trains on the account, read and changed with `auth.json`'s token on
  chatgpt.com's backend: `codex/training.rs`, and `http.rs` for why calls go over HTTP/1.1
  (Cloudflare challenges curl's HTTP/2 to `/settings/*` whatever it sends; `/me` and `/wham/*`
  pass). The token's audience is `api.openai.com/v1` with none of the web app's scopes, yet
  `/settings/user`, `/me`, `/accounts/check/v4-2023-04-27` and `/accounts/data_usage_for_training`
  answered 200 (2026-10-13). A workspace's switch is hidden in ChatGPT unless
  `GET /accounts/data_usage_for_training` (with `ChatGPT-Account-Id`) says `permitted`; a personal
  Pro account said `permitted`. The plan is the token's `chatgpt_plan_type` claim, which reads
  `business` for Enterprise too, and `self_serve_business_prolite` for a self-serve Business
  workspace (2026-12-01). Codex's own list of plan ids, their aliases and which are workspaces is
  `KnownPlan` (`is_workspace_account`) in openai/codex `codex-rs/protocol/src/auth.rs`; the model
  catalog in its binary (`available_in_plans`) names more it doesn't know (`finserv`, `law`,
  `quorum`, `free_workspace`).
- Signing an account in for you at another device (0.173.0, 2026-12-04): `codex login
  --device-auth` prints `1. Open this link in your browser and sign in to your account`,
  `https://auth.openai.com/codex/device`, `2. Enter this one-time code (expires in 15 minutes)`
  and the code (`JB0K-TOE3M`), then waits, and signs in by itself once you've entered it there
  (`Successfully logged in`, ending 0; `Error logging in: …`, 1). Plain `codex login` serves
  `localhost` here and says to use `--device-auth` "On a remote or headless machine". The
  app-server has the same as `account/login/start` `{type: "chatgptDeviceCode"}` (answering
  `loginId`, `verificationUrl`, `userCode`, then `account/login/completed`), unused so far. Its
  output was read as far as the code here, signing nothing in: `codex/mod.rs`
  (`remote_sign_in`, `device_code`).
- Who an account is signed in as and on what plan, for `codealong account check` and
  boundaries: the access token's claims (`chatgpt_account_id`, `chatgpt_plan_type`, the profile's
  `email`), and `GET chatgpt.com/backend-api/accounts/check/v4-2023-04-27`, which answered 200 over
  HTTP/1.1 with the account keyed by its id, `structure` `personal` for a Pro account
  (2026-11-17): `codex/signin.rs` (module header).
- An MCP tool call, in the code mode the app's threads and codex-acp's run (0.156.1,
  2026-12-04), is JavaScript in an `exec` `custom_tool_call`, written before it runs:
  `await tools.mcp__chrome_devtools__new_page({url:"…"})`, the server's name with `-` as `_`.
  Each thread starts its own MCP servers, children of the app-server, in the thread's folder and
  without `CODEX_THREAD_ID`: `codex/conversation.rs` `turn_calls`, `devtools.rs` `browser_pages_on`.
- An account's MCP servers and ChatGPT apps (0.160.1, 2026-10-20): `codex/mcp.rs` (module
  header). Not there: `app/list` also says each app's `isAccessible` and `pluginDisplayNames`;
  `mcpServerStatus/list` names `codex_apps`, the one server the apps go through (525 tools here),
  with each other server's `pluginId`, `authStatus` and tools, and `runtimeStatus` null with
  `detail: "toolsAndAuthOnly"`.
- Plan usage, from each turn's `token_count` event: `codex/rollout.rs` (`RateLimit`,
  `parse_rate_limit`), `codex/usage.rs`. The same event's `info` has the thread's context meter:
  `last_token_usage.total_tokens` and `model_context_window` (258,400 for gpt-6-astra on
  0.157.1), `ThreadInfo::context`. The event's `rate_limits` also has `credits: {has_credits,
  unlimited, balance}` and `plan_type`.
- Limit reset credits ("Full reset", granted for 30 days), read and used through the app-server
  as the terminal UI does, and the read's limits taken as a report like a turn's:
  `codex/resets.rs` (module header). Not there (0.169.0's binary and schema, 2026-11-18): the
  terminal UI checks for them at startup (`rate_limit_reset_startup_check`), offers one when a
  limit is hit (`rate_limit_reset_confirmation`), and has `/usage` list them; the read's
  `rateLimitUpsell` and `ordinaryUsageAllowed` were null and true here; the read's
  `rateLimits.credits.balance` is a decimal string (`"62500.0000000000"`), the flexible credits
  bought for use past the limits, which are another thing. One used with the week at 21% went
  through (`reset`, not `nothingToReset`; 2026-12-25): the week read 0% at once, and its reset
  moved to seven days from the use.
- What came in to a thread and who from, for the analytics (turns.rs): `codex/turns.rs` (module
  header). Not there: recent rollouts write a prompt only as an `item_completed` `UserMessage`
  (136 of them here had a `client_id` on 52, which marks nothing known), and an `AgentMessage`
  has a `phase`, `commentary` or `final_answer`, used by Fork from here. Archived threads' rollouts
  are read too (`Codex::turn_files`): a review's or a helper's thread is archived once it's done,
  and without them a week's calls had $476 of $4,129 with no turn (2026-11-11).
- What each call used, for the token ledger: `codex/rollout.rs` (`token_use`, `all_rollouts`).
  A guardian review's rollout (`source: {subagent: {other: "guardian"}}`) and a spawned agent's
  count from nothing (0.156, 2026-10-12), so a subagent's tokens aren't its parent's again; a
  spawned agent's calls count for the thread that spawned it (`session_meta`'s
  `source.subagent.thread_spawn.parent_thread_id`, and `depth` 2 and more for an agent's agent,
  whose chain the ledger follows to the root thread), and a guardian's for the thread whose call
  it reviews, which its `session_meta` names as `parent_thread_id` beside `source` (with
  `session_id` the same and `thread_source: "guardian_review"`). Every guardian rollout here had
  it, from 0.169.0 (the oldest kept, 2026-11-19) through 0.177.3 (2026-12-14, 354 of them), and
  spawned agents' rollouts carry the same field beside their `thread_spawn` one; 0.156's
  guardians named none, and one that names none counts for itself (`subagent_parent`). Guardians
  are most of a Codex account's threads (60-70 a day here in December), so before this they were
  most of Analytics' sessions begun by Not known. The ledger read Codex's rollouts again once for
  it (`rollout::TOKEN_READING`, `ledger::TokenFile::reading`), moving the calls it had given a
  guardian's own session. An event that repeats the running total is the same call. The model
  is `turn_context`'s, and `codex-auto-review` is a server alias priced as GPT-5.6 Luna (`scripts/prices.mjs`). The
  app-server's `account/usage/read` answers the account's daily token totals for as long as it
  has had them (`dailyUsageBuckets`, with lifetime and streak figures in `summary`), and with a
  `threadId` an estimate of one thread's cost in credits and dollars (`threadUsage`), which was
  empty for an ordinary thread (0.157.1); Codealong reads neither yet.
- The app (ChatGPT.app, known by its bundle id), the CLI inside it, and its links:
  `codex/mod.rs` (`APP_BUNDLE_ID`, `codex_app_cli`), `codex/terminals.rs`
  (`codex_cli`), `launch.rs` (`open_codex`, `codex_thread_url`, `codex_review_url`). For live model
  runs (`side`, `fresh_side`, `draw`) and terminals, `codex/appserver.rs` (`newest_codex_binary`)
  compares the app-bundled CLI's version against `codex` on the user's `PATH` and picks the newer
  one so a lagging app bundle doesn't reject newer models. The app
  reads a `codex://threads/<uuid>` thread first and ignores one it can't.
- The socket the app's windows talk on (`<CODEX_HOME>/ipc/ipc.sock`): its frames, joining it,
  answering the router, finding the window that owns a thread and starting a turn there:
  `codex/ipc.rs` (`ipc_frame`, `Ipc::connect`, `Ipc::response`, `Ipc::owner`,
  `codex_start_request`). Starting a turn from an app-server of your own would make a second
  copy of the thread the app doesn't see.
- A window owns only the threads it has loaded, and takes one as it starts loading it, before
  its settings are in: `codex/ipc.rs` (`Ipc::owner`, `codex_start_turn`). A thread its
  app-server hasn't loaded is taken only once the window's `thread/resume` returns, which waits
  for the thread's MCP servers to start: 10.5 s for a thread Codealong had just made, taken
  13 s after its link opened (26.1111, 2026-11-17: `maybe_resume_started`, then
  `response_routed … method=thread/resume durationMs=10537` and `thread_stream_role_changed …
  role=owner` in the same millisecond). The router gives the window a request's `timeoutMs` to
  answer whenever it's sent, so Codealong waits that long from the send (`Ipc::answer`), not what's
  left of the time it spent finding the window.
- The router runs in whichever process started it first: the app, or the Codex extension in VS
  Code or Cursor, which has the same code (26.908's `out/extension.js`). Each of the app's
  clients has a router manager of its own, and each that finds no router, as the app starts or
  when the process running it quits, starts one, removing the socket the one before it made; the
  path leads only to the last, and a client that joined an earlier one stays with it until the
  app is reopened. So the app usually has more than one router on `ipc.sock` (two after a fresh
  start on 26.930, 2026-10-10, the window that had the thread on the last), and when a window is left on another,
  Codealong's lookups never reach it (`no-client-found` after ten seconds). Seen 2026-10-10: five
  listening sockets since the router moved at 2026-10-08 19:57Z, and the window that owned the
  thread on one of the others. netstat counts the routers, and the app's log says a window took
  the thread: `codex/ipc.rs` (`routers_split`, `routers_at`, `taken_in_log`). The logs are in
  `~/Library/Logs/com.openai.codex/<year>/<month>/<day>/`, a file a day for each process, named
  with its pid; `thread_stream_role_changed … role=owner` is logged as a window takes a thread,
  and nothing as it lets one go. `[IpcRouter] I am the router` is logged for each client that
  joins a router in that process, not for each router. Seen 2026-11-06 on 26.1013, open since
  2026-10-22: both routers in the app's main process, and the primary window on the old one, so
  no thread it opened could be reached. A send then goes through the thread's follow-up queue
  (`codex/ipc.rs` `through_queue`): the app-server behind the windows has the thread loaded once
  the window takes it, and started the message 3 s after Codealong's own app-server queued it;
  the primary window showed the turn and its finished notice, and the hotkey windows logged
  "Received turn/started for unknown conversation" for it (a scratch thread, 2026-11-06).
- Stopping a thread's turn in the app (`thread-follower-interrupt-turn`, `user-stop`):
  `codex/ipc.rs` (`codex_interrupt_request`). With `expectedTurnId` (version 4) it stops the turn
  only while it's still the one running. The window sends `turn/interrupt` and kills the exec
  running the call; the rollout gets `turn_aborted`. A command already handed to a background
  terminal keeps running, as after Escape in the CLI; `thread/backgroundTerminals/clean
  {threadId}` ends those (checked 2026-09-29).
- Sending into a running turn in the app (`thread-follower-steer-turn`, with the composer's
  message as `restoreMessage`): `codex/ipc.rs` (`codex_steer_request`, `codex_steer_turn`). Not
  there: its params also take `serviceTier`, `additionalContext` and `toolOutput`; the window
  sends `turn/steer {threadId, input, expectedTurnId}`, and refuses a thread whose turn has
  ended ("Cannot steer conversation … because its active turn already ended"); the router's
  refusals before it hands a request on are `no-client-found`, `no-handler-for-request` and
  `request-version-mismatch` (26.924's code).
- Setting the model and effort a thread's next turn runs on (`thread-follower-update-thread-settings`,
  version 2, as a window's box does), and the `thread_settings_applied` line the app-server writes
  for it: `codex/ipc.rs` (`codex_settings_request`, `codex_update_settings`), `codex/rollout.rs`
  (`apply_event`). Not there: the app-server's `thread/settings/update` (experimental API) also
  takes `approvalPolicy`, `sandboxPolicy`, `permissions` (a profile id), `serviceTier` (`null`
  clears it), `summary`, `cwd` and `collaborationMode`, and writes the thread's `model` and
  `reasoning_effort` to `state_5.sqlite`'s `threads` too (0.160.1 on a scratch `CODEX_HOME`,
  2026-10-17). The app writes `thread_settings_applied` before each turn as well, so a rollout has
  one per turn (2,004 of this Mac's rollouts had them); a guardian review's rollout has its own,
  on `codex-auto-review`. Checked on 26.930 (2026-10-17): a thread a window had answered
  `{applied: true}` and its rollout and database followed effort to `high` and back.
- What's sent while a thread's turn runs in the app (26.1007): the app's box steers it in or
  queues it to start once the turn ends, as `[desktop] followUpQueueMode` in config.toml says
  (`steer` unless set, `queue`, or `interrupt`). The queue is the app-server's
  (`thread/queue/add`, `list`, `delete`, `reorder`, `update` and `start`, which take
  `capabilities.experimentalApi` at `initialize`; an addition needs a `clientUserMessageId`),
  kept in `queue_1.sqlite`. The app-server that has the thread loaded starts its head as each
  turn ends, and notices another process's addition within seconds while the thread is idle
  (`PRAGMA data_version`, `queued_thread_revisions`); one that hasn't loaded it starts nothing
  (two app-servers on one CODEX_HOME, 2026-10-12; again on the app's 0.163.0-alpha.10.2,
  2026-11-06, which started it 3.3 s after the addition and then listed the queue empty). `thread-follower-start-turn` during a turn
  doesn't wait for it: the window shows a turn of its own holding the prompt, and its
  `turn/start` puts the prompt into the running turn, so the window shows it twice (seen
  2026-10-12). A follower window's queue goes to the owner whole
  (`thread-follower-set-queued-follow-ups-state` replaces the owner's), so Codealong adds to the
  app-server's instead: `codex/ipc.rs` (`queues_follow_ups`, `InApp::deliver`),
  `codex/appserver.rs` (`queue`). Only yours is queued: another agent's message, or Codealong's,
  is steered in. Queued in a long turn, agents' messages were recorded in that turn 2.5 to 6.5
  minutes after they were sent, two of them together (2026-10-13). What's in the queue, and how a
  row is kept (`queued_items`, its `payload_json`): `codex/queue.rs`, which the reader looks at
  every glance (`Reader::glance`) for `Session::queued`, each message by its `clientUserMessageId`,
  which a send from Codealong picks and answers (`appserver::queue`, `Sent::queued`), so a window
  knows which of what's held is its own. The app's windows list the queue again
  as another process adds to it (`thread/queue/list`, logged in the app's own log), and a queued
  message's Steer sends `turn/steer` and then `thread/queue/delete`; the steered message reached
  the rollout 38 seconds later, at the turn's next step (26.930, 2026-10-17). Codealong's Send now
  on a queued message does the same, through its own app-server and the window that runs the
  thread: `codex/ipc.rs` (`steer_queued`), `codex/appserver.rs` (`Queue`); Remove deletes it alone
  (`Queue::take_out`; the real CLI's delete of one already gone answered `deleted: false`,
  2026-10-29), which is Edit's way too (`SessionThread.tsx` `edit`). Not there: 0.162.1 also
  lists `thread/queue/update`, `thread/queue/reorder` and `thread/queue/start`, unused and not
  tried: an update wouldn't keep a message from going while you changed it.
  `thread/queue/list` (0.160.1's schema) answers `{data: [{id, clientUserMessageId, input}],
  nextCursor}`, `input` in `turn/start`'s items (a pasted image an `image` item with a data URL),
  and `thread/queue/delete {threadId, queuedSubmissionId}` answers `{deleted}`. The app-server that
  makes a thread starts what's queued for it at once while the thread is idle, so a queue to look
  at needs a second app-server (`thread/queue/list` answered `[]` otherwise).
- A thread made for the app to run, its first turn started through the window socket:
  `codex/appserver.rs` (`new_thread`), `codex/ipc.rs` (`codex_start_request`), `codex/mod.rs`
  (`start_in_app`). `thread/inject_items` refuses an empty list, and the app can't open a
  thread without its rollout ("rollout_not_found"). Such a thread says `originator:
  "codealong"`; the app's thread list doesn't filter on originator for local threads.
- The CLI inside the app bundle (0.158.0-alpha.2 in 26.924) can be older than the account's
  default model, which the API then refuses ("requires a newer version of Codex"); `-m` picks
  another. A new folder asks to be trusted, then about new or changed hooks. On a ChatGPT sign-in
  an older CLI warns it has no metadata for the model and then fails with "The '<model>' model is
  not supported when using Codex with a ChatGPT account": the same one-line `codex exec` on
  `~/.codex`, set to `gpt-6.3-astra`, answered on Homebrew's 0.177.3 and failed so on the app's
  0.171.0-alpha.13.2 and Codex.app's 0.152.1 (2026-12-12), so every emblem drawing failed while
  the app lagged. Either copy can be the older, as each updates on its own. What runs a turn of
  Codealong's own (a drawing, a side conversation, a terminal UI it opens) goes on the newer of
  the app's CLI and the PATH's by `--version` (`codex-cli 0.177.3`), asked again after five
  minutes: `codex/appserver.rs` (`newest_codex_binary`, `pick_newest_binary`),
  `codex/terminals.rs` (`codex_cli`). The limit-reset read tries the PATH's first and falls back
  (`codex/resets.rs` `clis`). Both the app (26.1120) and the cask lay their CLI out with a
  `codex-package.json` beside its `bin` (`layoutVersion`, `version`, `entrypoint`), which says
  the version without running it; Codex.app's older single `Resources/codex` has none.
- Its newest version and `codex update`: `codex/mod.rs` (its `CommandLine`). Codex asks Homebrew's
  cask page, npm or GitHub's releases by how it was installed, and keeps what it last read in
  `<CODEX_HOME>/version.json`, only as its terminal UI starts, so that lags; `codex doctor --json`
  reads it live (`checks."updates.status"`). `codex update` runs `brew upgrade --cask codex` or
  `npm install -g @openai/codex` itself, or its installer again, which puts the new version in the
  `CODEX_HOME` it's run with and points `~/.local/bin/codex` there; run with no terminal it took npm's 0.177.3 to 0.180.0 (2026-12-25).
- The models an account offers, as its `/model` picker lists them, and the effort levels:
  `codex/models.rs` (`listed`, `EFFORTS`). Codex fetches the list for the account into
  `<CODEX_HOME>/models_cache.json` (`fetched_at`, `etag`, `client_version` of the client that
  fetched it, 0.157.1 here on 2026-10-16), each model with `slug`, `display_name`, `visibility`,
  `priority`, `default_reasoning_level` and `supported_reasoning_levels` (each `{effort,
  description}`), `context_window` and much else. In 0.177.3 (checked 2026-12-12 on `gpt-6.3-astra`),
  Codex exposes Persistent mode as the reasoning effort `"persistent"` ("Keep working on
  long-running tasks") in `supported_reasoning_levels`, alongside `persistent_instructions` and
  `persistent_turn_budget`; `models::listed` carries each model's known levels on `ModelOption::efforts`
  so menus narrow to what the chosen model supports (`src/start.ts` `effortsForModel`), and
  `codex-acp` passes `supportedReasoningEfforts` dynamically from `model/list` with no hardcoded enum.
  While resting in a persistent turn, Codex calls `clock.sleep` (`response_item` `function_call`
  with `name: "sleep"`, `namespace: "clock"`, `arguments: "{\"duration_ms\":…}"`), followed on wake
  or interruption by `event_msg` `item_completed` `Extension` (`kind: "clock.sleep"`, `durationMs`,
  `started_at_ms`, `completed_at_ms`) and `function_call_output`; `codex-acp` 1.13.1 and 2.14.1
  both ignore `sleep` items over ACP, so the rollout is where active sleeps (`ThreadInfo::sleeping`,
  keeping `fresh` alive past `CODEX_STALE_MS` while resting) and completed sleeps (`conversation.rs`
  `sleep_label`) are read. The app-server's `model/list` answers the same
  list, which codex-acp offers as its `model` option (values the slugs) and its model's levels as
  `reasoning_effort` (category `thought_level`). The terminal UI takes `-m` and `-c
  model_reasoning_effort="<level>"`, after `resume` too (0.162.1's `codex resume --help`), `-c`'s
  value read as TOML, else as a string. In the app, `thread/start {model}` and the first turn's
  `model` and `effort` (`codex_start_request`) set them: `codex/mod.rs` (`start_in_app`). A
  terminal UI resuming without `-m` goes on with the account's model, not the thread's (a Luna
  thread went on with GPT-6-Astra, 0.162.1), while the app-server's `thread/resume` answers the
  thread's own (`gpt-6-luna`, `low`), which codex-acp goes on with: `start.rs` (`resume`'s
  `runs_on`). It took `ultra` for Luna, whose list hasn't it, where codex-acp offers only a
  model's own levels: `codex/models.rs` (`nearest_effort`). Not checked: whether the terminal
  UI's `/model` takes a name after it.
- Folder trust and trusting a folder before a start: `codex/trust.rs` (module header,
  `trust_folder`), `Codex::before_start`. The terminal UI's question ("Folder access … Trust this
  folder?", 1 Trust and continue, 2 Quit) shows when the folder has no entry; an entry written
  from outside was taken (0.157.1, in tmux, 2026-10-13). Before it, the TUI can stop on two more
  screens Codealong doesn't answer: "Cannot use the background server · Experimental feature
  request failed" (1 Run without daemon this time, 2 Cancel, picked to begin with), when its
  version can't use the running app-server daemon (0.157.1 against 0.162.1 here; the hidden
  `--no-daemon` runs without it), and an "Update available" offer (Esc skips). 0.162.1's binary
  also has the first for "Background server has incompatible feature settings" (Run without
  daemon this time, Restart with these settings) and names `--no-daemon` in its own errors
  (checked with `strings`, 2026-10-14). Its `check_for_update_on_startup` is a real setting: `-c
  check_for_update_on_startup=notabool` fails ("failed to load bootstrap configuration") where a
  key it doesn't know is ignored, and `-c` goes before `resume` and `fork`. Codealong passes it
  as false to every terminal UI it opens (`codex/mod.rs` `terminal_ui`), so those never offer an
  update; the background server is left as Codex sets it (asked 2026-10-14). A repo's own
  `.codex/config.toml` hooks (`[[hooks.SessionStart]]`, `[[hooks.PreToolUse]]`) bring up a fourth
  until they're trusted: "Hooks need review · 3 hooks are new or changed. · Hooks can run outside
  the sandbox after you trust them." (1 Review hooks, 2 Trust all and continue, 3 Continue without
  trusting (hooks won't run); "enter confirm · esc skip"). A Codex helper started in Rex in a
  worktree of a repo with three such hooks sat on it with no rollout written (2026-11-15). Trust
  is kept in the account's config.toml as `[hooks.state."<file>:<event>:<group>:<index>"]`
  `trusted_hash`, by the file's path, so a worktree's copy is likely asked about again; the
  app-server (Codealong's own sessions) didn't ask. In a scratch repo with two such hooks
  (0.162.1 in tmux, 2026-11-15): Continue without trusting is asked again at the next start; on
  the hooks screen a digit picks its choice at once, while on the folder trust screen `1` only
  moved to it and took Return; the arrows and Return work on both; and a prompt given on the
  command line went on once the screen was answered. Codealong answers none of these screens by
  itself: a start in a terminal still without its session is listed under the session that asked
  as starting (starting.rs), its tab read a minute on where its terminal can be (not Ghostty), and
  three minutes on the session that asked needs you for it and its line offers the screen's
  choices, picked with the arrows and Return (starting.rs `answer`), Show and Stop; one of yours
  is said in a notice with what the tab shows; and a reporting helper's session is told
  (origins.rs `Pending::stuck`, helpers.rs). Once the process found by its prompt has ended
  without making its session, the start is forgotten (starting.rs `ended`), a reporting helper's
  once its session is told (origins.rs `Store::ended`, helpers.rs `News::Closed`): an agent stopped
  the Codex helper it had started, which sat on the hooks review in Ghostty, after five minutes,
  and its line said it waited there for 49 minutes more (2026-12-16). A Codex review started in
  a terminal sat on one for 66 minutes (2026-10-14).
- The CLI (Homebrew cask `codex`, `/opt/homebrew/bin/codex`) runs its TUI against a shared
  app-server daemon it spawns, `~/.codex/packages/app-server-daemon/releases/<version>/bin/codex
  app-server --listen unix:// --managed-daemon`, beside a `codex app-server daemon
  pid-update-loop` (seen running 0.160.1, 2026-10-05). The daemon, not the TUI, holds the rollout
  open, so a TUI's thread isn't in its open files, and a thread made through it says `source`
  "vscode". Any `-c` but a few feature flags, `--profile` and some others keep a TUI off the
  daemon, in an app-server of its own (0.162.1's `tui/src/daemon_startup.rs` `exclusion`), so
  every terminal UI Codealong starts, with its `-c check_for_update_on_startup=false`, runs
  without it. The daemon listens on `<CODEX_HOME>/app-server-control/app-server-control.sock`
  (JSON-RPC over a WebSocket), sends an approval to every connection subscribed to the thread,
  replays the ones still waiting to one that `thread/resume`s it, and its `thread/read` says
  `waitingOnApproval` among a loaded thread's `activeFlags`; the 0.162.1 TUI takes up settings
  another connection sets (`thread/settings/updated`) and drops an approval another one answered
  (`serverRequest/resolved`). Read in its code, not tried, and Codealong doesn't connect to it.
  The app-server's `thread/fork {threadId, cwd, …}` copies a thread as `codex fork` does. Escape
  in the TUI stops a running turn ("Conversation interrupted", `turn_aborted`) and leaves its
  background terminals running. In code: telling TUIs from Codex's other processes and pairing
  them with threads, `codex/terminals.rs` (`terminals`, `terminal_args`, `pair_terminals`);
  `originator`, `codex/rollout.rs` (`parse_meta`); starting, resuming and forking, `codex/mod.rs`
  (`start_in_terminal`, `resume`, `fork`); Return steering and Tab queueing, `codex/mod.rs`
  (`steers`); the `@` list in its box, `send.rs` (`boxed`).
- `!` in the terminal UI's box runs the rest as a shell command of yours, typed or pasted
  (bracketed), in the thread's folder, unsandboxed: "You ran …" and what it printed, and no reply
  (0.162.1 on a scratch `CODEX_HOME` in tmux, 2026-11-03). It's recorded as a turn of its own
  (`task_started`, a `CommandExecution` item with `source: "user_shell"`, a user `response_item`
  `<user_shell_command><command>…</command><result>Exit code … Output: …</result>`, then
  `task_complete` with `last_agent_message: null`), so the model reads it with the next prompt:
  `codex/mod.rs` (`typed_shell_commands`), `codex/conversation.rs` (`user_shell`), send.rs
  (`shell_routes`). The app-server's `thread/shellCommand {threadId, command, timeoutMs}` is the
  same (one hour by default, run by the thread's shell with full access), but a thread has one
  writer (above), so for one of the app's threads it would have to come from the app, and its
  window socket has nothing like it (not tried).
- Going back to a point in a thread (0.162.1's schema, `codex app-server generate-json-schema`):
  `thread/fork` takes `lastTurnId`, the copy going through that turn (not one in progress), and
  `beforeTurnId`, which the published schema leaves out; `thread/revert {threadId,
  beforeTurnId}` cuts a paginated thread's own history there, sends `thread/reverted`, and leaves
  the files as they are. The TUI's Esc Esc edits a previous message itself. Fork from here forks
  through codex-acp, which copies through the turn holding an item it's named (acp.rs
  `fork_point`), by the ids the rollout's `item_completed` lines give them: `codex/rollout.rs`
  (`item_before_turn`) for a prompt, `codex/conversation.rs` (`reply_id`) for a reply.
  The window says Fork after this turn on a progress update. Only a `final_answer` without
  `delivery: "async"` means the reply itself ends the turn. Checked on a two-turn `exec` thread,
  2026-10-20: the copy answered from the turn before the cut.
- The app's own automations (`<CODEX_HOME>/automations/<id>/automation.toml`, heartbeats and
  crons), their next runs in its database, their links, and that only the app runs them:
  `codex/automations.rs` (module header), listed read only in the Schedules view.
- Links that fill a prompt in (`codex://threads/new?path=<folder>&prompt=<text>`,
  `codex://threads/<uuid>?prompt=`) and the projects a new folder is added to: `codex/mod.rs`
  (`app_link`, `start_in_app`), `codex/ipc.rs` (`InApp`), `codex/rollout.rs`
  (`app_project_roots`). Not there: the new-thread link also takes `originUrl`, `projectId`,
  `mode` and `browserUrl`, and no images, and nothing in 26.924's link parser sends the prompt;
  `mode` is chat, work or codex, not a worktree choice (the new-thread page has its own Local or
  Worktree). The app sends images as `{type: "localImage", path}`, and so does the app-server's
  `turn/start` input.
- Projectless chats, each in a folder the app makes under `~/Documents/Codex`, all in one lane:
  `codex/rollout.rs` (`chats_dir`), `codex/mod.rs` (`chats`). `.codex-global-state.json` lists
  them in `projectless-thread-ids` (26.924's code).
- The app's unread dots are in that file too, `electron-thread-read-state-v1.unreadByIdentity.
  <account hash>.<host key>`: the ids of threads with a turn you haven't looked at, rewritten as
  one changes. Only the app's own threads and their subagents were ever in it (none from the
  CLI, `exec` or Codealong), and threads Codealong called Your turn were read there (checked
  2026-09-28). Codealong doesn't read it yet.
- Actions (archiving, naming, making a thread) go through an app-server of Codealong's own, a
  short-lived `<the app's CLI> app-server --listen stdio://` with `CODEX_HOME` set, never the
  CLI's daemon: `codex/appserver.rs` (header, `codex_binary`, `with_server`, `serve`). The app's
  CLI, "so the protocol matches the app's own" (since the first archive, 2026-09-24), for what the
  app reads back as it was written: its queue (`thread/queue/*`, experimental), a thread made for
  it to run, archives, names, hooks trusted. None of those runs a model; turns go on the newer CLI
  (above). `codex app-server generate-json-schema --out <dir>` dumps the protocol. Logs:
  `~/Library/Logs/com.openai.codex/`. Your own app-server can't archive a thread the app has
  loaded ("thread … already has an active writer"), nor one codex-acp holds for a session
  Codealong runs, even after its `session/close`; codex-acp's `session/delete` archives it
  through its own app-server and lets go of it (`codex/mod.rs` `archive`, `acp::delete_held`;
  checked 2026-10-11). codex-acp's `session/close` is a `thread/unsubscribe`: by default Codex's
  app-server unloads a thread 60 s after its last subscriber lets go (`thread/closed`), stopping its
  MCP servers and deleting its `thread-writer-locks/<id>.lock`, and only then may another app-server
  archive or resume it; `thread/archive` from the server that has it loaded unloads it at once
  (checked 2026-12-08 on 0.169 on a made-up CODEX_HOME). Starting `codex-acp` (2.14.1, `@openai/codex`
  0.177.3) with `CODEX_CONFIG={"thread_unload_delay_secs":0}` forwards that per-thread override into
  `thread/start`, `thread/resume`, and `thread/fork` (overriding `config.toml`), so `session/close`
  unloads the thread and deletes `thread-writer-locks/<id>.lock` in ~50–200 ms while `codex-acp`
  stays running for other sessions (`codex/mod.rs` `Acp::launch`, `Acp::holds_lock_after_close`,
  `Acp::session_lock_file`; checked 2026-12-24 on a made-up CODEX_HOME). Each loaded thread runs its own copy of every MCP server
  config.toml lists, children of the app-server in the thread's folder with none of its
  environment, which live as long as the thread stays loaded.
- codex-acp (1.13.1, and 2.13.0 still, checked 2026-12-08) names a new session itself: after its
  first completed turn (in 2.14.1, as soon as its first prompt is recorded, and only while no
  title has been set: checked 2026-12-17 in its code), `TitleGenerator` starts an `ephemeral`
  thread in the session's folder, runs one turn on it (`gpt-5.6-luna`, "3–7 words, sentence
  case") for a title and sets the session's thread name, and never unsubscribes it,
  so it stays loaded, its MCP servers running, until the adapter exits. An ephemeral thread
  leaves no rollout; its id is in `logs_2.sqlite` (`logs.thread_id`, beside `process_uuid`
  `pid:<app-server pid>:…`). An adapter that ran four days held 23 such sets, ~75 MB each
  (2026-12-08), which is why an idle Codex adapter is retired (`Acp::retire_idle_after`). The app's app-server (a child of the app, spoken to over its stdio) holds
  the writer lock of every thread the app has opened while it runs: one opened at 17:01 was
  still held at 17:20, its turn long over, and Codex 0.169's `thread/archive` from another
  app-server was refused at once (2026-11-18). Its windows' socket has no archive (the
  `thread-follower-*` requests in 26.1111's bundle: start, steer and interrupt a turn, settings,
  queue, approvals, compact, edit last turn, load history); `thread-archived` there is only the
  broadcast a window sends after archiving through its own app-server. So such a thread is
  archived in Codealong only, and Mark as done says Codex still lists it (`codex/mod.rs`
  `archived_in_codex`); state.json marks that archive (`ArchivedSession::only_here`), which the
  reader takes until the thread is active again, and reads at any age as it reads Codex's own
  archive while it hasn't been written since (`read_now`); any other Codex thread is archived as Codex says. Codex keeps most
  archived rollouts compressed (`.jsonl.zst`: 1,507 of 1,742 here on 2026-11-18), which
  `already_archived` counts too. Codex logged neither the refused request nor the app-server that asked
  (`logs_2.sqlite`), so the absence of a `thread/archive` there isn't a sign nothing was asked.
- Naming a thread (`thread/name/set`), which refuses an archived one: `codex/appserver.rs`
  (`set_name`), `codex/mod.rs` (`rename`). It works on a thread the app has loaded too; the
  window socket has no rename, so the app shows a new name when it next reads its threads. It
  names a thread that has had no turn yet, writing its `session_index.jsonl` line at once (0.177.3,
  checked 2026-12-17), which is how a session Codealong runs goes by a schedule's or a bot's name
  from its start: codex-acp's `session/set_title` comes to it, and keeps codex-acp's own title
  from being written (`acp/start_mode.rs` `entitle`).
- Directives in replies, which Codex's app draws and Codealong draws near enough (`src/directives.ts`,
  `src/ui/Markdown.tsx`); the model is told about them in the developer message of each turn
  (26.1007, 2026-10-13). A writing block is a finished piece of writing to use elsewhere:
  `:::writing{variant="…" id="<five digits>"}` alone on its line, the writing, and `:::` alone
  on one. Variants are `email` (with `subject`, and `recipient`, `cc` and `bcc` addresses in the
  fence), `chat_message`, `social_post`, `document`, `standard`, or one a skill defines (the
  app's own `slides` is a presentation outline); a revision keeps its `id`; at most three blocks
  in a reply; two or three versions each start with `---tone <label>` alone on a line. The app
  shows a card titled by `title` or "Writing" ("Email" for an email) with Copy, and its body
  can be edited. Also `::code-comment{title body file start end priority}`, one per comment on
  its own line; `- :codex-followup[label]{prompt="…"}`, a follow-up to click;
  `:codex-file-citation{path="…" purpose="source|output"}`, which the app shows as a card that
  opens the file; and `:codex-annotation{index="N" id="…"}`, where a reply answers the Nth
  passage of an earlier reply you selected and commented on. Alone on a line (remark-directive's
  leaf; its renderer's list in the ChatGPT app 26.1120, which is Codex's app now, bundle id
  `com.openai.codex`): `::created-thread{threadId="…"}` (or `clientThreadId`, a worktree still
  being set up; `kind="chatgpt"` for a ChatGPT chat) after `create_thread`; the steps it took in
  git at the end of a reply, `::git-stage{cwd}`, `::git-commit{cwd}`,
  `::git-create-branch{cwd branch}`, `::git-push{cwd branch}`, `::git-create-pr{cwd branch url
  isDraft}`, one after another; an automation run's result, exactly one
  `::inbox-item{title summary}` at its end, which goes to the app's inbox; `::archive-thread{…}`,
  on which the app archives the run's thread; `::browser-complete{title}`, what the browser
  plugin did, which the app shows by its title; and `::thread-purpose-changed`,
  `::pr-auto-fix-progress`, whose attributes weren't seen. The app takes these lines out of the
  reply and shows them its own way. Codealong draws them all (directives.ts `leavesAt`,
  Markdown.tsx `Leaves`), and any other `::name{key="value"}` alone on a line by its name.
  In this Mac's `thread_history_1.sqlite` (40,799 replies, to 2026-12-16): 446 inbox items, 176
  commits, 164 pushes, 146 stages, 102 code comments, 43 file citations, 35 PRs, 19 created
  threads, 2 branches, 1 follow-up, 1 writing block. The app's own `:::github-details{summary
  open}` (GitHub's `<details>`), `:codex-resource{…}`, `automation-citation`, `task-stub` and
  `::artifact-template{…}` (template-creator skill) weren't seen in a reply; a `:::` block of any
  name is still a card.

- Provider flags: recorded `event_msg` / `task_complete` lines have a nested `error` with
  `codex_error_info: "cyber_policy"` (checked local records, 2026-10-19). The protocol also has
  direct `error` events; 0.162.1 names `bio_policy` and `misalignment_policy_violation` too.
  Content filtering reaches a stream error's message as `content_filter`; newer upstream code
  calls it `ContentFilter`. `codex/rollout.rs` (`flagged`) reads both error shapes and typed assistant
  refusal content. A flag survives later turns and large append gaps, with earlier history read
  once on a cold read and cached by `providerflags.rs` for later launches. Opaque
  `turn_moderation_metadata` and `safety_buffering` alone aren't a refusal, and tool-approval denials aren't provider flags.
- A thread resumed in a terminal goes on with the sandbox and approvals its last turn ran with, whatever
  config.toml says, unless `-s`, `-a` and `-c 'approvals_reviewer="…"'` say others, which its next
  `turn_context` then has (0.180.0, 2027-01-01, threads run read-only and with full access under a
  `workspace-write` config): `codex/mod.rs` (`tuned`, `resume_modes`).

## Unchecked

- Not yet checked by hand (2026-10-02): a steer sent through `thread-follower-steer-turn`,
  since that needs a running turn in the app.
