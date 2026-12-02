---
paths:
  - "src-tauri/crates/engine/src/acp.rs"
  - "src-tauri/crates/engine/src/acp/**"
  - "src-tauri/crates/sys/src/rpc.rs"
---

# Agent Client Protocol

What the Agent Client Protocol (schema v1) and its adapters take and do, for the sessions
Codealong runs itself (acp.rs), moved from CLAUDE.md's Harness facts; the adapters were checked
on 2026-09-27. Paths are under `src-tauri/src/`.

- The protocol as Codealong speaks it: `initialize` (no `fs` or `terminal` offered),
  `session/new`, `session/prompt` and its `stopReason`, `session/cancel`, `session/resume` or
  `session/load`, `session/fork {sessionId, cwd, mcpServers}` where the agent offers
  `sessionCapabilities.fork`, `session/set_config_option`, the `session/update`s it reads and
  `session/request_permission` with its answers: `acp.rs` (header, `Agent::initialize`,
  `start`, `adopt`, `fork`, `load`, `run_turn`, `cancel`, `on_update`, `on_permission`, `answer`). Other
  updates it passes over include `usage_update` and `session_info_update`. ACP has no word for
  where a fork ends; both adapters take JetBrains AIR's `_meta` for it (`acp.rs` `fork_point`).
- `@agentclientprotocol/claude-agent-acp` 0.81.2 (the Claude Agent SDK and its own `claude`),
  run with the account's folder as `CLAUDE_CONFIG_DIR`, but none for `~/.claude`, whose sign-in
  a named folder's keychain item doesn't hold (`claude/mod.rs` `usual_folder`, `acp_launch`;
  named, every turn ended "Not logged in"): sign-in, settings (its mode
  starts at the account's `defaultMode`, e.g. bypassPermissions) and skills are the account's.
  The ACP session id is the Claude session id, and the transcript is the usual
  `projects/<cwd>/<id>.jsonl`. Its `entrypoint` was `sdk-cli` in early runs; on 2026-10-13 a
  0.81.2 session's transcript and its claude's (2.1.280) `sessions/<pid>.json` both said
  `sdk-ts`, `kind: interactive`. acp.rs (`overlay`) marks it hosted, and never headless. Modes `default` (asks),
  `acceptEdits`, `plan`, `auto`, `bypassPermissions`; its `model` option takes `opus`,
  `sonnet`, `haiku`, `opus[1m]`… A denied call doesn't end the turn: the agent carries on and
  says so. A session its command line started (an `sdk-cli` one from `claude -p` among them)
  is taken on by its ID with `session/resume`, its conversation and all, and its model set after
  (`acp.rs` `adopt`, `acp_takes_on_a_session`; checked 2026-10-06): the transcript gets a
  `/model` line for the settings' model as it's resumed and another for the one asked for.
- Form elicitation (`elicitation/create`, `mode: "form"`, answered `{action: "accept", content}`,
  `decline` or `cancel`) is how the adapters ask their harness's own questions, and only of a
  client that says in `initialize` it takes them (`clientCapabilities.elicitation.form: {}`),
  which Codealong does: claude-agent-acp 0.81.2 otherwise puts `AskUserQuestion` in
  `disallowedTools` (`dist/acp-agent.js` `handleAskUserQuestion`; the 0.112.0 of 2026-11-24 still
  does), codex-acp 1.13.1 answers Codex's `request_user_input` with no answers
  (`handleUserInput`), and `agy acp` completes `ask_question` without asking. Each also passes on
  an MCP server's form (codex-acp keeps a form with no fields, an MCP tool's approval, as a
  `session/request_permission`), and claude-agent-acp the consent to retry a refused prompt on its
  fallback model. Decline lets every one's agent go on, told you skipped (claude-agent-acp answers
  `AskUserQuestion` with no answers; cancel aborts the call). What each writes in a form, and how
  Codealong shows one as questions and answers it: `acp/forms.rs`. A form waits as a permission
  request does (`Permission::form`), so a Stop or `$/cancel_request` cancels it. `url` mode (a link
  to open) isn't offered, and one that comes anyway is cancelled.
- claude-agent-acp's `claude` is the adapter's child, started with `--permission-mode <mode>`
  and `--setting-sources=user,project,local`, so it runs the account's hooks, the Codealong
  plugin's `PermissionRequest` hook among them; its `sessions/<pid>.json` (2.1.280) lets that
  hook find its process. The board gives a hosted session no pid (`acp.rs` `overlay`); the
  `claude` itself isn't started with `CLAUDE_CODE_SESSION_ID`, but the shells it runs commands
  in are given the session's ID, which is how the `codealong` command run there finds its
  session (`cli/whoami.rs` `hosted_above`; the app's own environment had none, 2026-10-16). A call
  it asks about comes both ways: as the adapter's `session/request_permission` and through the
  hook. The app holds only the first (server.rs
  `hold_permission_ask`, `acp::runs`): one held through the hook as well showed the session
  waiting on a call the panel couldn't answer (2026-10-14). Claude Code reads files in
  parallel, and each read outside the folder asked at once, three requests waiting together
  (2026-10-14, Opus 5.5 reading three pasted images in `default` mode): each waits for its own
  answer (`Hosted::permissions`). The ACP SDK withdraws one whose call was aborted with a
  `$/cancel_request {requestId}` notification and still waits for its answer (`on_withdrawn`).
- A turn the agent takes by itself once a prompt's turn has ended (a background command's or
  `Monitor`'s `<task-notification>`, another session's message: the origins in claude-agent-acp
  0.81.2's `AUTONOMOUS_RESULT_ORIGINS`) comes with no `session/prompt` to answer, but the adapter
  goes on streaming it as out-of-turn `session/update`s, and asks its permissions out of turn
  too. Its `claude`'s (2.1.280) `sessions/<pid>.json` says `busy` from the turn's start
  (`statusUpdatedAt` then) to `idle` at its end, so the board takes the records' word for a turn
  that began, or wrote something, after Codealong's last ended (`acp.rs` `overlay`: a
  notification that comes as a prompt's turn ends may follow it without an `idle` between, by the
  adapter's notes on 2.1.270, and Codealong hears the prompt's answer only after the turn it
  answers has ended); before, such a session showed as
  your turn while it worked (2026-10-29, a Haiku session woken by its `sleep 20` in the
  background). That `claude` never says `shell`: between turns, while what it left running in
  the background goes on, it says `idle`, so the transcript says which shells it started and
  the process table whether one runs (board/sessions.rs `untold_shell`, `claude-code.md`), and `overlay`
  leaves a session waiting on one waiting. The adapter publishes background tasks
  (`dist/async-tasks.js`) only to a client that says it takes AIR's async tasks, which Codealong
  doesn't yet.
  In claude-agent-acp 0.81.2, a `session/prompt` sent while such an autonomous turn is already
  running is folded by `claude` into that turn as a `queued_command` attachment; when the turn
  ends, its `result` still carries the autonomous origin (`AUTONOMOUS_RESULT_ORIGINS`), so the
  adapter skips settling the pending prompt and increments `owedTrailingIdles`, absorbing the
  trailing `idle` as well and leaving `session/prompt` unanswered indefinitely (fixed upstream in
  later adapter releases such as 0.114.0 via `answersPendingPrompt`). Scoped to that managed
  package (`FOLDED_PROMPT_PACKAGE`), Codealong recovers an orphaned `session/prompt` once the
  adapter-owned Claude process reports an explicit `"idle"` transition after the prompt was
  written and stays quiet past `HARNESS_IDLE_GRACE_MS` (`Adapter::acp_turn_ended`, `acp.rs`
  `settle_ended_turn`, serialized via `rpc::Link::notify_if` and waiting for adapter settlement),
  through a server hand-over too.
- claude-agent-acp's modes are its config option `mode` (category `mode`), each `{value, name,
  description}` (`dist/session-mode.js` `buildAvailableModes`: default "Manual", acceptEdits,
  plan, auto, and bypassPermissions when bypass is allowed, as Codealong's launch allows it). A
  session starts at `permissions.defaultMode` from the account's settings, else `default`, so
  without that setting it asks, even where Claude Code's terminal starts in auto
  (`hasSeenAutoDefaultNotice` in `~/.claude.json`, 2026-10-14). `session/set_config_option`
  with `configId: "mode"` switches it at once, mid-turn too (`query.setPermissionMode`), and the
  agent says of switches it makes itself (a plan approved "and use auto mode", a model that
  doesn't take auto) with `current_mode_update {currentModeId}` and `config_option_update
  {configOptions}`, which also comes before its answer to a `set_config_option`: `acp/options.rs`
  (`switch_mode`, `modes_offered`) and `acp.rs` (`on_update`).
- A plan to approve is a `session/request_permission` whose `toolCall.kind` is `switch_mode`,
  the plan in `rawInput.plan` (`acp.rs` `is_plan`). claude-agent-acp 0.81.2 asks so for
  `ExitPlanMode` (`toolCall.name` too, title "Approve Plan", `_meta.permission.title` "Ready to
  code?"), with these options (`dist/permissions/options/tools.js`
  `buildExitPlanModePermissionOptions`, sorted allow_once, allow_always, reject):
  `exit-plan-default` "Yes, manually approve edits" (allow_once, the mode then `default`); with
  a plan, `exit-plan-clear-auto` / `-bypass` / `-accept-edits` "Yes, clear context (12% used)
  and use auto mode" (allow_always: the call is denied with `interrupt`, and the same ACP turn
  goes on in a fresh query on "Implement the following plan:" and the plan, the conversation
  gone); `exit-plan-auto` "Yes, and use auto mode" and `exit-plan-bypass` "Yes, and bypass
  permissions" for the modes the session offers, bypass first when it bypassed before it
  planned (`prePlanMode`), else `exit-plan-accept-edits` "Yes, auto-accept edits"; `reject` "No,
  keep planning" (reject_once: a deny with `interrupt`, the turn ending as cancelled).
  `dist/permissions/effects.js` says what each does. codex-acp 1.13.1 asks "Implement this
  plan?" with `implement_plan` (allow_once) and `revise_plan` (reject_once). Which option each
  of Codealong's answers gives: `acp.rs` (`pick`, `clears_context`).
- `@agentclientprotocol/codex-acp` 1.13.1 runs `codex app-server` from the `@openai/codex` it
  depends on, with `CODEX_HOME` (`codex/mod.rs`, `acp_command`). It asks for 0.156.1, which
  OpenAI's server doesn't offer GPT-6.2-Astra or -Sol to ("not supported when using Codex with a
  ChatGPT account"), so the adapters' package.json overrides it to 0.169.0, which 1.13.1 runs
  (`acp.rs` `OVERRIDES`, 2026-11-17). A model Codex's own terminal offers and a session in
  Codealong refuses that way wants a newer override. `CODEX_PATH` would run another Codex
  instead, which Codealong doesn't set. The session id is the thread id, and the
  rollout is an ordinary one with `originator: "codealong"`. The board gives such a session no
  process; its commands carry the thread's ID in `CODEX_THREAD_ID`, which is how the `codealong`
  command run there finds its session however it was run (`cli/whoami.rs` `hosted_above`). With `approvals_reviewer =
  "auto_review"` in config.toml it doesn't ask: its reviewer model decides. It can put a prompt
  into the running turn, which Codealong uses only for answers to questions Codex asked without
  waiting on them (`acp/steer.rs`, `codex/aside.rs`): the extension request
  `_session/steering {sessionId, prompt}` (`turn/steer` underneath), offered in `initialize`'s
  answer as `_meta.steering.supported` (checked 2026-10-13). Its `outcome` is `injected`,
  `failed`, or `startedNewTurn` when the turn had ended, a turn it starts itself whose end no
  answer reports, so `acp.rs` would show it done while it runs, and a queued prompt sent then
  would start a turn over it. Its `thread/status/changed` comes as a `session_info_update` with
  `_meta.codex.threadStatus`, which might mark that end (not checked). A `session/prompt` during a
  turn starts a new turn rather than steering.
- `opencode acp` (built in) is a client of OpenCode's service; its ids are the `ses_…` rows.
  Where it's installed and the PATH it gets: `acp.rs` (`adapter_path`).
- `agy acp` (built in, checked on `agy` 1.5.14–1.5.15, 2026-11-22/23; `antigravity.rs`
  `acp_command`, with `--process-per-session` to isolate workspace roots/rules/hooks per session
  and `--log-file` in Codealong's logs folder) runs Antigravity sessions without a presence lock,
  writing the usual `antigravity-cli` records (`conversation_summaries.db`, `conversations/<id>.db`,
  `transcript_full.jsonl`) and passing `ANTIGRAVITY_CONVERSATION_ID` to commands it runs. Its
  `configOptions` split `agy models`'s compound names across `model` and `thought_level` (recombined
  in `acp.rs` `overlay` and split in `acp/options.rs` `set_model` for harnesses with no separate effort picker), and
  offer `mode` (`default`, `accept-edits`, `auto`, `plan`); `session/new` and `session/resume`
  start a session in `default` whatever `settings.json`'s `agentMode` says, so Codealong switches it
  (`acp/start_mode.rs`, `Adapter::acp_start_mode`). Its `session/request_permission` puts
  shell commands in `rawInput.CommandLine` and forwards `PreToolUse` `force_ask` confirmations even
  under `always-proceed` or `--dangerously-skip-permissions`; `on_permission` delegates to
  `Adapter::acp_auto_allows` so Antigravity matches its terminal UI in `default` mode under
  `toolPermission: "always-proceed"` (never for plans). It offers `session/resume`, `session/load`,
  `session/close`, `additionalDirectories` and `promptCapabilities.image`, and no `session/fork`;
  `session/resume` resets `configOptions` to the default model. Mid-turn `session/set_config_option`
  returns immediately (checked on 1.5.16, 2026-11-24), and Codealong queues mid-turn model/effort
  switches uniformly across all hosted ACP adapters (`Hosted::pending_model`, `pending_effort`) so
  they apply right after the running turn ends and before any queued prompt starts. See
  `.claude/rules/antigravity.md`.
- The adapter processes, one per account and children of Codealong's server (serve.rs), their stderr logs and
  `hosted.json`: `acp.rs` (header, `agent`, `log_path`, `remembered_path`). An adapter goes by
  what `initialize` told it Codealong takes for as long as it runs, so a server hand-over lets
  one told otherwise go, and it restarts (`acp/handover.rs` `take_over`, `client_capabilities`).
- When the app quits, each adapter's input closes and codex-acp 1.13.1 interrupts the turns it
  runs: the rollout ends the turn with `turn_aborted`, `reason: "interrupted"`, as a Stop does, and
  its log has `write_stdin failed: Unknown process id …` for the commands it was running and
  `failed to record rollout items: thread … not found` (2026-10-12: a Codex review cut off by a
  relaunch, its `turn_aborted` 1.5 s before the next app's start). So the record can't tell that
  from a Stop: hosted.json notes each turn while it runs, and one still noted at launch was cut off
  (`acp.rs` `note_turn`, `Hosted::cut_off`, `overlay`). claude-agent-acp 0.81.2's `claude`
  (2.1.280) ends the call it was making with the result "The user doesn't want to proceed with
  this tool use. The tool use was rejected…" and then "[Request interrupted by user for tool
  use]", as if you had said no (2026-10-15: three relaunches cut one session off, each about 5 s
  before the next app's perf log began). Codealong tells such a session to carry on as it comes
  back, saying the rejection was the cut (reconnect.rs, `start::CARRY_ON`).
