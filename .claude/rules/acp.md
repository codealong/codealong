---
paths:
  - "src-tauri/crates/engine/src/acp.rs"
  - "src-tauri/crates/engine/src/acp/**"
  - "src-tauri/crates/engine/src/acp_answers.rs"
  - "src-tauri/crates/sys/src/rpc.rs"
---

# Agent Client Protocol

What the Agent Client Protocol (schema v1) and its adapters take and do, for the sessions
Codealong runs itself (acp.rs), moved from CLAUDE.md's Harness facts; initially checked on
2026-09-27, with `claude-agent-acp` 0.114.0 re-checked on 2026-12-02. Paths are under `src-tauri/crates/engine/src/`.

- The protocol as Codealong speaks it: `initialize` (no `fs` or `terminal` offered),
  `session/new`, `session/prompt` and its `stopReason`, `session/cancel`, `session/resume` or
  `session/load`, `session/fork {sessionId, cwd, mcpServers}` where the agent offers
  `sessionCapabilities.fork`, `session/set_config_option`, the `session/update`s it reads and
  `session/request_permission` with its answers: `acp.rs` (header, `Agent::initialize`,
  `start`, `adopt`, `fork`, `load`, `cancel`, `on_update`), `acp/turn.rs` (`run_turn`) and
  `acp/permissions.rs` (`on_permission`, `answer`). A new session that's to go by a name (a
  schedule's or a bot's) is given it with `session/set_title {sessionId, title}` before its first
  prompt, where the agent offers `sessionCapabilities.title`: codex-acp 2.14.1 does, without the
  `_session/rename`
  (JetBrains AIR's, behind the `sessionIndex` client capability) it also has; claude-agent-acp
  0.114.0 has neither for Codealong (`acp/start_mode.rs` `entitle`). Other
  updates it passes over include `usage_update` and `session_info_update`. ACP has no word for
  where a fork ends; both adapters take JetBrains AIR's `_meta` for it (`acp.rs` `fork_point`).
- `@agentclientprotocol/claude-agent-acp` 0.114.0 (`@anthropic-ai/claude-agent-sdk` 0.3.333,
  bundling native `claude` 2.1.333 via its platform optional dependency; `dist/serve.js` routes
  `protocolVersion: 1` to `dist/v1/acp-agent.js`), run with the account's folder as
  `CLAUDE_CONFIG_DIR`, but none for `~/.claude`, whose sign-in a named folder's keychain item
  doesn't hold (`claude/mod.rs` `usual_folder`, `acp_launch`; named, every turn ended "Not logged
  in"): sign-in, settings and skills are the account's. The ACP session id is the Claude session
  id, and the transcript is the usual `projects/<cwd>/<id>.jsonl`. Its `entrypoint` was `sdk-cli`
  in early runs; from 0.81.2 (`claude` 2.1.280, 2026-10-13) through 0.114.0 (`claude` 2.1.333,
  2026-12-02) the SDK sets `CLAUDE_CODE_ENTRYPOINT=sdk-ts`, `kind: interactive`. acp.rs (`overlay`)
  marks it hosted, and never headless. Modes `default` (asks), `acceptEdits`, `plan`, `auto` (when
  not disabled by settings), `bypassPermissions`; its `model` option takes `opus`, `sonnet`,
  `haiku`, `opus[1m]`… A denied call doesn't end the turn: the agent carries on and says so, so a
  deny sends what you'd queued into it (`acp/denied.rs`). The adapter says the call is over with a
  `tool_call_update` of `failed` about 10 ms after the answer, and gives a `_session/steering` to
  Claude Code at once only with no request of its own open (`steeringPriority`, else `later`):
  steered from then on, it's the next thing the agent reads, its reply to the deny dropped, and
  two in a row come in order (checked 2026-12-10 on 0.114.0 over stdio). Taken in `now`, a message
  has Claude Code move the command that's running to the background and cancel a call of the same
  step still waiting behind it, answered "The user doesn't want to take this action right now. STOP
  what you are doing and wait…", though nobody turned it down: 11 calls on 2026-12-23, 10 of whose
  agents stopped there. So a steer that isn't the user's ends with a text block saying so
  (`Acp::said_going_in`, `claude/transcript.rs` `CANCELLED_TO_GO_IN`), which the reader leaves out. A
  session its command line started (an `sdk-cli` one from `claude -p` among them) is taken on by
  its ID with `session/resume`, its conversation and all, and its model set after (`acp.rs`
  `adopt`, `acp_takes_on_a_session`; checked 2026-10-06): the transcript gets a `/model` line for
  the settings' model as it's resumed and another for the one asked for. In 0.114.0
  `session/resume` and `session/load` also read the transcript tail (`dist/resumed-session.js`
  `readResumedTail`) to restore the last user record's permission mode as well as the model.
- Form elicitation (`elicitation/create`, `mode: "form"`, answered `{action: "accept", content}`,
  `decline` or `cancel`) is how the adapters ask their harness's own questions, and only of a
  client that says in `initialize` it takes them (`clientCapabilities.elicitation.form: {}`),
  which Codealong does: claude-agent-acp 0.114.0 still puts `AskUserQuestion` in `disallowedTools`
  otherwise (`dist/v1/acp-agent.js` `handleAskUserQuestion`, `dist/elicitation.js`; checked
  2026-12-02), codex-acp 1.13.1 answers Codex's `request_user_input` with no answers
  (`handleUserInput`), and `agy acp` completes `ask_question` without asking. In 0.114.0
  `askUserQuestionsToCreateRequest` omits `_meta._askUserQuestionCustomAnswer` for non-AIR
  clients while keeping the `question_<n>` / `question_<n>_custom` field keys (`acp/forms.rs`
  recognizes both); `applyAskElicitationResponse` also marks skipped/dismissed answers in
  `annotations[q].unanswered` when the CLI advertises `ask_user_question_unanswered_v1`, and
  `isConfirmQuestion` bridges Claude Code's `confirm_<uuid>` confirmations. Each also passes on
  an MCP server's form (codex-acp keeps a form with no fields, an MCP tool's approval, as a
  `session/request_permission`), and claude-agent-acp the consent to retry a refused prompt on its
  fallback model (`answerUserDialog`). Decline lets every one's agent go on, told you skipped
  (claude-agent-acp answers `AskUserQuestion` with no answers; cancel aborts the call). What each
  writes in a form, and how Codealong shows one as questions and answers it: `acp/forms.rs`. A
  form waits as a permission request does (`Permission::form`), so a Stop or `$/cancel_request`
  cancels it. `url` mode (a link to open) isn't offered, and one that comes anyway is cancelled
  (codex-acp sends its URL requests as permissions instead, below).
- claude-agent-acp's `claude` is the adapter's child, started with `--permission-mode <mode>`
  and `--setting-sources=user,project,local`, so it runs the account's hooks, the Codealong
  plugin's `PermissionRequest` hook among them; its `sessions/<pid>.json` (2.1.280) lets that
  hook find its process. The board gives a hosted session no pid (`acp.rs` `overlay`); the
  `claude` itself isn't started with `CLAUDE_CODE_SESSION_ID`, but the shells it runs commands
  in are given the session's ID, which is how the `codealong` command run there finds its
  session (`caller.rs` `hosted_above`; the app's own environment had none, 2026-10-16). A call
  it asks about comes both ways: as the adapter's `session/request_permission` and through the
  hook. The app holds only the first (claude/asks.rs
  `hold_request`, `acp::runs`): one held through the hook as well showed the session
  waiting on a call the panel couldn't answer (2026-10-14). Claude Code reads files in
  parallel, and each read outside the folder asked at once, three requests waiting together
  (2026-10-14, Opus 5.5 reading three pasted images in `default` mode): each waits for its own
  answer (`Hosted::permissions`). The ACP SDK withdraws one whose call was aborted with a
  `$/cancel_request {requestId}` notification and still waits for its answer (`acp/permissions.rs` `on_withdrawn`).
- A turn the agent takes by itself once a prompt's turn has ended (a background command's or
  `Monitor`'s `<task-notification>`, another session's message: the origins in claude-agent-acp
  0.114.0's `dist/result-end.js` `AUTONOMOUS_RESULT_ORIGINS`: `task-notification`, `peer`,
  `coordinator`, `observer`, `observer-activity`) comes with no `session/prompt` to answer, but
  the adapter goes on streaming it as out-of-turn `session/update`s, and asks its permissions out
  of turn too. Its `claude`'s `sessions/<pid>.json` says `busy` from the turn's start
  (`statusUpdatedAt` then) to `idle` at its end, so the board takes the records' word for a turn
  that began, or wrote something, after Codealong's last ended (`acp.rs` `overlay`: a
  notification that comes as a prompt's turn ends may follow it without an `idle` between, by the
  adapter's notes on 2.1.270, and Codealong hears the prompt's answer only after the turn it
  answers has ended); before, such a session showed as
  your turn while it worked (2026-10-29, a Haiku session woken by its `sleep 20` in the
  background). Such a turn puts the error Codealong's last turn ended on behind the session
  (codealong-core's board.rs `went_on_by_itself`): when Claude Code gave up on a turn after
  45 minutes without a connection, the task notifications that had queued meanwhile carried the
  work on at once, with no `idle` between, and the session showed that turn's error again once it
  had landed the work an hour later (2026-12-14). That `claude` never says `shell`: between turns, while
  what it left running in the background goes on, it says `idle`, so the transcript says which shells it started and
  the process table whether one runs (board/sessions.rs `untold_shell`, `claude-code.md`), and `overlay`
  leaves a session waiting on one waiting. The adapter publishes background tasks
  (`dist/async-tasks.js`) only to a client that says it takes AIR's async tasks, which Codealong
  doesn't yet.
  In claude-agent-acp 0.114.0 (checked 2026-12-02), a `session/prompt` sent while an autonomous
  turn is running and folded by `claude` into that turn is matched by `answersPendingPrompt`
  (`dist/v1/acp-agent.js`, checking `user_message_uuids` / `user_message_uuid`), so the turn's
  result takes the user lane and settles the pending `session/prompt` instead of hanging as 0.81.2
  did. On `session/cancel`, `cancelTurns` tracks `cancelledThrough` so prompts sent after a cancel
  aren't cancelled by it, and arms a 30 s `forceCancelTimer` (`DEFAULT_FORCE_CANCEL_GRACE_MS`)
  that forces `stopReason: "cancelled"` if a wedged SDK query doesn't yield to `interrupt()`.
- A turn that starts subagents in the background (`Agent` with `run_in_background`) is held open
  by claude-agent-acp 0.114.0 after its result until they've all ended (`Turn.deferredSettle`,
  `settleOrDefer`, `turnAwaitingSubagents` in `dist/v1/acp-agent.js`): its `session/prompt` gets
  no answer meanwhile, though the transcript has the turn's last reply and the registry says
  `busy`, as it does while background agents run. Background shells never hold a turn. Only a
  client in the `rfd` form of subagent sessions (`clientCapabilities.subagents`), or one
  declaring AIR's `backgroundSubagents` (`_meta.jetbrains.air`, which makes the adapter treat it
  as JetBrains AIR throughout), gets the turn answered at its result (`endsTurnsWithLiveSubagents`).
  A `_session/steering` into a held turn moves its outcome into the steer lane and goes on with
  the message ("the steer resumes it"), so a send to such a session goes in that way rather than
  queueing behind agents nothing waits on (`acp/steer.rs` `steer_into`, send.rs); its CLI withholds
  `idle` until the agents drain, so the steered turn too stays open until they end. Messages that
  waited in Codealong's queue when a hold began go in the same way, the first at once and each
  next once the records say a turn ended since the last went in (`Session::turn_ended`; they
  leave out the prompt of a message from Codealong or an agent) (`steer_held_queues`, run on each
  board by serve.rs); one the adapter refuses (its own commands, such as `/plugin`, during the
  hold) waits for the turn's end, and one that left the queue without an answer is a notice
  (`Trouble::HeldQueue`). What waited goes in even when the held turn ended on an error, where a
  turn ending on one otherwise sends nothing that waited: `settleOrDefer` holds every outcome,
  and while the records say so of an API error or a usage limit, a refusal or the token limit
  they don't keep. A session stopped so is told to carry on into the held turn too (reconnect.rs,
  `acp/steer.rs` `taking_turn`).
- `session/cancel` always ends in Claude Code's interrupt (`cancelTurns`, `query.interrupt()`),
  which kills the agents and workflows running in the background too unless the query declared
  `perTaskStopAffordance` (the SDK's `Options`, "Stop only aborts the turn"): a Stop during a hold
  ended an agent writing a fix, its `killed` task-notification saying "stopped by the user or by
  the app connected to this session" and its `subagents/agent-<id>.meta.json` `stoppedByUser:
  true` (2026-12-08). claude-agent-acp 0.114.0 passes a client's `_meta.claudeCode.options` to the
  SDK after its own options (`createSession`, `userProvidedOptions`), and declares it itself only
  for the `rfd` subagent form; Codealong opens every Claude Code session with it
  (`Acp::session_meta`, `start_mode::with_session_meta`, beside a fork's own `_meta`),
  so a Stop ends only the turn
  (checked 2026-12-08 against 0.114.0 over stdio: a Stop while a turn was held for its background
  agent's `sleep 90` answered `cancelled` and left the agent running; the same without the option
  marked it `stoppedByUser` and wrote a `killed` notification). The
  adapter then still stops background workflows itself (`stopBackgroundWorkflows`,
  `stopsWorkflowsOnCancel`, `local_workflow` tasks only). Claude Code's own interrupt request has
  `spare_background_tasks` for the same, which the adapter doesn't send. With nothing in Codealong
  to stop one background agent (the adapter offers that only to AIR, `_session/async_task/stop`),
  one is stopped by asking the session, or by closing it. A session an adapter opened before
  then keeps how it was opened: `start_mode::told_for` counts the session `_meta` with what the
  adapter was told, so a hand-over restarts an adapter told otherwise once it's idle.
- claude-agent-acp's modes are its config option `mode` (category `mode`), each `{value, name,
  description}` (`dist/session-mode.js` `buildAvailableModes`: default "Manual", acceptEdits,
  plan, auto when `allowAuto` is true, and bypassPermissions when bypass is allowed, as
  Codealong's launch allows it). In 0.114.0 (2026-12-02), a new session starts at
  `permissions.defaultMode` from the account's settings, else `auto` when offered and `default`
  otherwise (`resolveInitialPermissionMode`, matching interactive Claude Code, silently falling
  back to `default` if the model doesn't take auto), and a resumed/loaded session continues in
  the mode of the transcript's last user record (`readResumedTail`). `session/set_config_option`
  with `configId: "mode"` switches it at once, mid-turn too (`query.setPermissionMode`, whose
  answer on 2.1.332+ reports the mode in effect), and the agent says of switches it makes itself
  (a plan approved "and use auto mode", a model that doesn't take auto, or a `status`/`init`
  frame via `modeReported`) with `current_mode_update {currentModeId}` and `config_option_update
  {configOptions}`, which also comes before its answer to a `set_config_option`: `acp/options.rs`
  (`switch_mode`, `modes_offered`) and `acp.rs` (`on_update`).
- A plan to approve is a `session/request_permission` whose `toolCall.kind` is `switch_mode`,
  the plan in `rawInput.plan` (`acp/permissions.rs` `is_plan`). claude-agent-acp 0.114.0 (2026-12-02) asks so
  for `ExitPlanMode` (`toolCall.name` too, title "Approve Plan"; `_meta.jetbrains.air.permission`
  is AIR-only), with these options (`dist/permissions/options/tools.js`
  `buildExitPlanModePermissionOptions`):
  `exit-plan-clear-auto` / `-bypass` / `-accept-edits` "Yes, clear context (12% used) and use
  auto mode" (allow_always: only offered when `showClearContextOnPlanAccept` is true in settings;
  the call is denied with `interrupt`, and the same ACP turn goes on in a fresh query on
  "Implement the following plan:" and the plan, the conversation gone); `exit-plan-auto` "Yes,
  and use auto mode" and `exit-plan-bypass` "Yes, and bypass permissions" for the modes the
  session offers, bypass first when it bypassed before it planned (`prePlanMode`), else
  `exit-plan-accept-edits` "Yes, auto-accept edits"; `exit-plan-default` "Yes, manually approve
  edits" (allow_once, the mode then `default`); `reject` "No, keep planning" (reject_once: a deny
  with `interrupt`, the turn ending as cancelled). `dist/permissions/effects.js` says what each
  does. codex-acp 1.13.1 asks "Implement this plan?" with `implement_plan` (allow_once) and
  `revise_plan` (reject_once). Which option each of Codealong's answers gives: `acp/permissions.rs`
  (`pick`, `clears_context`).
- `@agentclientprotocol/codex-acp` 2.14.1 runs `codex app-server` from `@openai/codex` (`^0.177.3`,
  pinned in `acp/install.rs` `OVERRIDES` to `0.177.3` so older Codex versions don't get refused
  models — 0.156.1 refused GPT-6.2-Astra on 2026-11-17; 0.169.0 refused GPT-6.3-Astra on
  2026-12-11), with `CODEX_HOME` and `CODEX_CONFIG={"thread_unload_delay_secs":0}` (`codex/mod.rs`,
  `Acp::launch`, `Acp::launch_stamp`) so `session/close` (`thread/unsubscribe`) unloads the thread
  and drops `<CODEX_HOME>/thread-writer-locks/<id>.lock` in ~50–200 ms instead of holding it for
  60 s (`acp/release.rs` waits for the exclusive lock to drop before handing off to a terminal or
  app; pre-handover adapters without that launch stamp, custom `acp` commands, and older packages
  stay conservative until retired). A model Codex's own terminal
  offers and a session in Codealong refuses that way wants a newer override. `CODEX_PATH` would run
  another Codex instead, which Codealong doesn't set. The session id is the thread id, and the
  rollout is an ordinary one with `originator: "codealong"`. The board gives such a session no
  process; its commands carry the thread's ID in `CODEX_THREAD_ID`, which is how the `codealong`
  command run there finds its session however it was run (`caller.rs` `hosted_above`). Its hooks
  don't: the app-server runs every thread's hooks as its own children with no thread ID (a guard
  hook's `codealong account check` found no session in 19 to 49 ms, 2026-12-19), and one app-server
  serves all the account's sessions, so `account check` answers with the account whose adapter the
  hook runs under and names the session only when it's the one on that adapter in a turn
  (`caller.rs` `adapter_caller`, `acp::live_adapters`). With
  `approvals_reviewer = "auto_review"` in config.toml it doesn't ask: its reviewer model decides.
  Its `mode` config option offers `read-only`, `workspace-write`, `agent` ("Auto review", default),
  `agent-full-access`, plus custom permission profiles grouped as `SessionConfigSelectGroup`
  (`acp/options.rs` `select_options`). It puts a prompt into the running turn via `_session/steering
  {sessionId, prompt, _meta}` (`turn/steer` underneath), advertised in `initialize` as
  `_meta.steering.supported: true` (checked 2026-12-12 on 2.14.1 over stdio). Unlike 1.13.1 (which
  dropped `_meta` and started an untracked `startedNewTurn` when idle), 2.14.1 honors
  `_meta.steering.idleBehavior = "promptRequired"`, returning `{outcome: "promptRequired", reason:
  "noRunningTurn"}` when idle or on non-steerable compact/review turns and `{outcome: "injected"}`
  mid-turn, so hosted Send now (`acp::can_steer`, `acp/steer.rs`) enables it for `codex-acp >=
  2.14.1` alongside `claude-agent-acp >= 0.81.2`. Its `AsyncQuestionElicitations` sends non-blocking
  `elicitation/create` forms marked `_meta.codex.delivery: "async"` (and treats `{action: "cancel"}`
  as a steered cancellation message, or `"accept"` when idle as a detached turn); `acp/permissions.rs`
  `on_form` refuses those with JSON-RPC `-32601` so `codex-acp` closes them silently and Codealong
  keeps handling async questions via `codex/aside.rs` + `actions/aside.rs`. A `session/prompt`
  during a turn starts a new turn rather than steering. 2.14.1 asks to approve an MCP tool's call
  with only the call's id (`toolCall: {toolCallId, kind: "execute", status: "pending"}`; its title
  `<server>: <tool>` and `rawInput` `{server, tool, arguments}` only in the `tool_call` that
  announced it, "Run MCP tool?" only in a v2 client's `_meta.permission_prompt`), so Codealong
  fills it in from the announced call (`acp/permissions.rs` `Calls`). An MCP server's URL
  elicitation (Codex's `codex_apps` asking you to sign in to a ChatGPT app or reconnect one,
  `codex-mcp/src/auth_elicitation.rs`) comes as a `session/request_permission` too, never as
  `elicitation/create`: toolCallId `elicitation-<id>`, kind `fetch`, title "MCP server requests to
  open a URL", `rawInput {serverName, description, url}`, options `accept` (allow_once),
  `decline` and `cancel` (reject_once). Nothing opens the link but the client, and Codex answers
  the call it held as soon as it's accepted ("Authentication for Northwind was requested and accepted.
  Retry this tool call now."), its agent retrying at once (2026-12-17): so the windows open it
  before they allow it (`acp/permissions.rs` `link_asked` checks `fetch` kind and an
  `elicitation-` id so ordinary MCP tool arguments aren't misread as sign-ins, `Pending::link`;
  opened state is kept in storage across peek/notch closes, and Always isn't offered).
- `opencode acp` (built in) is a client of OpenCode's service; its ids are the `ses_…` rows.
  Where it's installed and the PATH it gets: `acp.rs` (`adapter_path`).
- `agy acp` (built in, checked on `agy` 1.5.14–1.5.15, 2026-11-22/23; `antigravity/mod.rs`
  `Acp::launch`, with `--process-per-session` to isolate workspace roots/rules/hooks per session
  and `--log-file` in Codealong's logs folder) runs Antigravity sessions without a presence lock,
  writing the usual `antigravity-cli` records (`conversation_summaries.db`, `conversations/<id>.db`,
  `transcript_full.jsonl`) and passing `ANTIGRAVITY_CONVERSATION_ID` to commands it runs. Its
  `configOptions` split `agy models`'s compound names across `model` and `thought_level` (recombined
  in `acp.rs` `overlay` and split in `acp/options.rs` `set_model` for harnesses with no separate effort picker), and
  offer `mode` (`default`, `accept-edits`, `auto`, `plan`); `session/new` and `session/resume`
  start a session in `default` whatever `settings.json`'s `agentMode` says, so Codealong switches it
  (`acp/start_mode.rs`, `Acp::start_mode`). Its `session/request_permission` puts
  shell commands in `rawInput.CommandLine` and forwards `PreToolUse` `force_ask` confirmations even
  under `always-proceed` or `--dangerously-skip-permissions`; `acp/permissions.rs` `on_permission` delegates to
  `Acp::auto_allows` so Antigravity matches its terminal UI in `default` mode under
  `toolPermission: "always-proceed"` (never for plans). It offers `session/resume`, `session/load`,
  `session/close`, `additionalDirectories` and `promptCapabilities.image`, and no `session/fork`;
  `session/resume` resets `configOptions` to the default model and level, so Codealong puts a
  session it picks up back on what its latest turn ran on (`Acp::resumed_model`; claude-agent-acp
  and codex-acp go on with the session's own). `session/new` starts on that default too, not the
  model `/model` saved in `settings.json`, so a session started with none asked for is put on the
  saved one (`Acp::start_model`). Rather than `_session/steering`,
  `agy acp` (since 1.5.0, checked on 1.5.22, 2026-12-02) steers a running turn when sent a
  concurrent `session/prompt`: `promptTurn` acquires a steer lease (`Lease.Steer`), injects the
  user message, and on success (`FinishSteer`) supersedes the prior `session/prompt` (which
  returns `stopReason: "end_turn"` immediately) while the new `session/prompt` takes over awaiting
  turn release; if injection fails, the new `session/prompt` returns JSON-RPC `-32603` without
  superseding the active prompt (`acp/steer.rs`). Mid-turn `session/set_config_option`
  returns immediately (checked on 1.5.16, 2026-11-24), and Codealong queues mid-turn model/effort
  switches uniformly across all hosted ACP adapters (`Hosted::pending_model`, `pending_effort`) so
  they apply right after the running turn ends and before any queued prompt starts. See
  `.claude/rules/antigravity.md`.
- claude-agent-acp runs a `claude` for each session, and one can end with the adapter going on
  (0.114.0, `dist/v1/acp-agent.js` `processDied`; its log says "Session <id>: Claude Agent process
  died: Claude Code process exited with code 143"). The turn it was taking fails with `-32603`
  "Internal error: The Claude Agent process exited unexpectedly. Please start a new session.", and
  the adapter forgets the session: every request about it after gets `-32002` "Resource not found"
  with `data.sessionId` (`RequestError.sessionNotFound`), until `session/resume` starts it another
  `claude`, conversation and all. No session need be new. One that ends between turns the adapter
  tells no client but AIR of, so the next request is the first Codealong hears of it
  (`acp/lost.rs`, `Acp::session_ended`). Its log has the reason with no time (a SIGTERM, which
  `claude` takes itself, as code 143), so the server's log gets it as Codealong finds out
  (`Acp::end_logged`). A stream that ends without the process (`query stream error` in the log,
  never seen here) leaves a session every prompt to which fails with "The Claude Agent session has
  ended", which one already handed to the `claude` gets too, so it doesn't say the prompt never
  ran, and which a `session/resume` with the same folder and options hands back as it is: it's
  closed first (`Acp::session_over`). codex-acp 2.14.1 answers `-32002` "Session <id> not found"
  with `data.sessionId`, also before a turn starts; what OpenCode's, Antigravity's and Cursor's
  answer isn't checked.
- What a session is picked up in after `session/close` or a new adapter, asked of each on 2026-12-28
  (a mode set, a prompt, then another mode set and no prompt, `session/resume` after each):
  claude-agent-acp 0.114.0 goes by the last prompt, so a mode set since is gone; codex-acp 2.14.1 is
  back in `agent` and `agy acp` in `default` whatever was set or prompted in. So the mode a session
  was last switched to is kept in hosted.json and set again at the pick-up (`acp/modes.rs`,
  `Acp::resumes_in_mode`). An agent lists its modes only as it opens a session, so what each
  account's offered last is kept in hosted-modes.json for the sessions it doesn't hold
  (`acp/offered.rs`).
- What ended them all at once (2026-12-28: the 22 Claude Code sessions four adapters held, all but the
  one whose agent did it) was an agent's `pkill -f "xcodebuild …" -u $(id -u)`: BSD's `pkill` reads
  no options after the first pattern, so `-u` and `501` were patterns too, and with `-f` they're in
  most command lines (`/tmp/claude-501/…`). Options go first: `pkill -u "$(id -u)" -f …`, tried
  with `pgrep` before. The plugin turns such a command down in a Claude Code session since
  2026-12-30 (`claude/pkill.rs`).
- The adapter processes, one per account and children of Codealong's server (serve.rs), their stderr logs and
  `hosted.json`: `acp.rs` (header, `agent`, `log_path`, `remembered_path`). An adapter goes by
  what `initialize` told it Codealong takes and the managed package version it was launched on
  for as long as it runs. On a server hand-over whose package stamp or `client_capabilities`
  differ, an idle adapter restarts at once; one with any open turn, pending permission/form, or
  queued work is kept until every hosted session on that account is idle, preserving its original
  stamp/capabilities across further hand-overs too, and then retired cleanly so the next use
  starts the updated package (`acp/handover.rs` `take_over` and `retire_if_stale`). One whose
  harness keeps what it loaded (`Acp::retire_idle_after`: Codex, 15 minutes) is retired
  the same way once it has sat that long unleased with no session's turn begun or ended, and
  nothing under way on it: not while a session on it left a command running (the board's
  `tasks`, which `account_busy` doesn't see), while its account is off, or if it can't load a
  session again (`acp/handover/idle.rs` `Keep`, looked at once a minute).
- Each adapter leads a process group of its own with a watcher in it (`os/procs/lifeline.rs`)
  that ends the group, SIGTERM then SIGKILL five seconds later, when the server goes without
  handing the adapter over, a crash or SIGKILL included: what the adapter started (its `claude`
  or `codex app-server`, MCP servers, shells) no longer outlives the server. A hand-over passes
  the watcher's pipe on with the adapter's (serve.rs `acp-life:`) to a build that says it takes
  it (`Request::HandOver` `lifelines`); to one from before, which would close it and so end the
  adapter, the watchers are told to go first. Since 2026-12-04 that SIGTERM
  comes as the adapters' input closes when the server ends; what follows about quitting was seen
  before then, and whether the records still read so isn't checked.
- When the app quits, each adapter's input closes and codex-acp 1.13.1 interrupts the turns it
  runs: the rollout ends the turn with `turn_aborted`, `reason: "interrupted"`, as a Stop does, and
  its log has `write_stdin failed: Unknown process id …` for the commands it was running and
  `failed to record rollout items: thread … not found` (2026-10-12: a Codex review cut off by a
  relaunch, its `turn_aborted` 1.5 s before the next app's start). So the record can't tell that
  from a Stop: hosted.json notes each turn while it runs, and one still noted at launch was cut off
  (`acp/remember.rs` `note_turn`, `Hosted::cut_off`, `overlay`). claude-agent-acp 0.81.2's `claude`
  (2.1.280) ends the call it was making with the result "The user doesn't want to proceed with
  this tool use. The tool use was rejected…" and then "[Request interrupted by user for tool
  use]", as if you had said no (2026-10-15: three relaunches cut one session off, each about 5 s
  before the next app's perf log began). Codealong tells such a session to carry on as it comes
  back, saying the rejection was the cut (reconnect.rs, `CARRY_ON` in codealong-core's marks.rs).
