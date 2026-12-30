---
paths:
  - "src-tauri/crates/engine/src/antigravity/**"
---

# Antigravity

What Antigravity's hub app 2.17.0 and its command line, `agy` 1.2.14, record and accept, moved
from CLAUDE.md's Harness facts, which came from the app bundle, the command line's binary and
runs on this Mac (2026-10-01). Paths are under `src-tauri/crates/engine/src/`, or `src-tauri/crates/core/src/` for `launch`, `config`, `perf`, `prices`, `editors`, `attachments`, `shortcut` and `boundary` (codealong-core's).

- Two programs on one sign-in: `antigravity/mod.rs` (header, `APP_BUNDLE_ID`, `processes.rs` `is_app_agent`,
  `cli_installed`). The hub app is Electron (`/Applications/Antigravity.app`), not the earlier
  VS Code fork; its agent, `Contents/Resources/bin/language_server` (Go; "gemini_coder"
  protos), serves the UI on random local ports (logged in
  `~/Library/Logs/Antigravity/language_server.log`) behind a CSRF token and has none of the
  command line's flags. `agy` is a Go binary signed by Google that updates itself; its
  installer puts it in `~/.local/bin` and adds that to the PATH in `~/.zshrc`.
- `agy`'s newest version and `agy update`: `antigravity/mod.rs` (its `CommandLine`). It looks at
  most every fifteen minutes as it runs (`~/.gemini/antigravity-cli/last_check.timestamp`, how the
  last look went in `updater/update_status.json`), unless `AGY_CLI_DISABLE_AUTO_UPDATE` is set, and
  keeps the copies before as `~/.local/bin/agy.<ns>.old`. `agy update` run with no terminal took a
  1.6.3 in a home of its own to 1.6.4 (2026-12-25).
- The two folders under `~/.gemini`, read as one account, and the shared sign-in:
  `antigravity/mod.rs` (`folders`, `signed_in`, `local_sign_in`) and `antigravity/usage.rs`
  (`stores`, `signed_in_info`, `local_oauth_email`, `token_email`). A separately installed IDE uses
  `antigravity-ide`. The sign-in was a token file (`~/.gemini/jetski-standalone-oauth-token`, mode
  600, carrying a JWT `id_token` with an `email` claim) until `agy` 1.3.4 moved it into the
  login keychain (service `gemini`, account `antigravity`; go-keyring, whose item `security
  find-generic-password` without `-w` finds without a prompt), and newer `agy` (1.5.x,
  `compositeTokenStorage`) mirrors every save/refresh/logout to
  `~/.gemini/antigravity-cli/antigravity-oauth-token` with `id_token_email`. Signing in with `agy`
  1.6 makes a "unified" sign-in instead (its log: "keyringAuth: loaded unified token
  (scopeSet=consumer)"): keychain account `antigravity-unified`, the same service and the same
  value as before (`go-keyring-base64:` of `{token: {access_token, token_type, refresh_token,
  expiry}, auth_method, id_token_email}`) with `unified: true`, and an empty
  `~/.gemini/antigravity-unified-session` that marks it. That mark says which one 1.6.4 goes by:
  with it, `agy login --status` read only `antigravity-cli/antigravity-oauth-token-unified` (the
  file it falls back to without a keychain), and without it only `antigravity-oauth-token` (made-up
  tokens in a home of its own, 2026-12-25; not tried with two keychain items). On this Mac, signed
  in again on 2026-12-23, there's no `antigravity` item, no mirror of it and no unified file
  either; a Mac first signed in with 1.6 has only the unified item.
- `~/.gemini/config` holds the skills, plugins and MCP servers both share (`mcp_config.json`, which
  was in the app's own folder before; `antigravity/mod.rs` `Antigravity::mcp`). Checked with `agy mcp list`
  (2026-12-04): `agy` only loads `~/.gemini/config/mcp_config.json` and does not fall back to
  `<account_home>/mcp_config.json` even when `~/.gemini/config` has no `mcp_config.json` yet. The
  command line can't go on with one of the app's conversations ("trajectory not found").
- `conversation_summaries.db` (SQLite in WAL mode, written by gorm), its columns, statuses and
  times, and each folder's table listing the other's conversations: `antigravity/mod.rs`
  (`read_from`, `Conversation`, `timestamp`). `title` was empty in every row seen until `agy`
  1.4.2, which gives a conversation a title of its own ("Review Pull Request 56") and writes it as
  the `preview` too, where rows before had an empty preview (every row of 2026-10-18), so what a
  conversation was first asked and when it started are read from its transcript (`first_request`
  returns `Option<(String, Option<i64>)>`, populating `Conversation::asked` and
  `Conversation::started_at` -> `Session::started_at` from the first `USER_INPUT` step's
  `created_at`).
  How soon the title lands isn't known: one review's session was found by the full prompt in its
  row and another's, started two minutes before in the same folder, never was. `raw_summary` is a
  protobuf. No status says error or waiting. `workspace_uris` doesn't keep
  the order `agy` took its folders in, so its first isn't always the folder it ran in
  (`work_folder`). The app's table can claim the command line's conversations as its own: after
  the app (2.25.0) was restarted on 2026-10-22 its table had two rows with `source`
  `CORTEX_TRAJECTORY_SOURCE_CLI` and `app_data_dir` `antigravity`, one of them for an `agy` still
  running in a terminal and writing its steps and transcript in `antigravity-cli`, the app's row
  kept up to date and `IDLE`. The app files such conversations under a project of its own,
  `default-cli-project` in `agyhub_summaries_proto.pb`, which its sidebar shows as "CLI Project",
  but can't open them: its `language_server.log` says "trajectory <id> not found in any store"
  every few seconds, the steps being in `antigravity-cli`, and the sidebar shows "No conversations
  yet". A conversation both tables claim is read from the folder that keeps its record
  (`once_each`).
- Drawing (`antigravity/draw.rs`, `Antigravity::draw`, checked on `agy` 1.5.16, 2026-11-24):
  `agy -p <prompt> --output-format json --disable-slash-commands --log-file <logs/agy-draw.log>`
  invokes Antigravity's built-in `image-generator` subagent, which writes a `.jpg` (or `.png`)
  into `<cli_dir>/brain/<conversation_id>/` and returns `{conversation_id, status, response}` on
  stdout. The conversation id is hidden immediately via `antigravity/side.rs` (`side::hide`) so it
  stays off the board, out of search, and out of the token ledger, and the brain folder is removed
  once the image is read.
- Renaming (`antigravity/rename.rs`, `Antigravity::rename`, checked on `agy` 1.5.15, 2026-11-23):
  `/rename` isn't available in print mode (`"print mode has no conversation manager"`), and
  `agy acp` exposes no rename RPC. When `agy`'s own terminal UI runs `/rename`, it writes the title
  to three places in the conversation's folder (`antigravity-cli` or `antigravity`):
  `annotations/<id>.pbtxt` (`exa.jetski_cortex_pb.ConversationAnnotations`, top-level `title:"…"`),
  `conversation_summaries.db` (`title`, `preview`, and `raw_summary`, a `CascadeTrajectorySummary`
  proto with field 1 `summary` and field 15 `annotations.title`, leaving `last_modified_time`
  unchanged), and `jetbox_summaries_proto.pb` / `agyhub_summaries_proto.pb` (`SummariesState`
  field 1 `map<string, CascadeTrajectorySummary>`). Codealong writes all three so the rename
  survives `agy`'s startup reconciliation and shows in `agy` (`session/list`, `/resume`) and the
  Antigravity app; `Reader::reread_at` also reads `annotations/<id>.pbtxt` so an already-running
  `agy` writing its older in-memory summary at turn end doesn't revert the title on the board.
- Opening a WAL database whose harness has quit: `harness/database.rs` (`open_database`). Its immutable
  fallback can read a stale `conversations/<id>.db` without its WAL (`latest_step` returns `None` or
  an older timestamp than `latest_step_at`), so `Reader::reread` counts a read as behind only where
  a step was read before, keeps prior `failed` and `.max()` timestamps (`prompted_at`,
  `latest_step_at`), and sets `read_again` to bypass the cache on the next reread.
- `conversations/<id>.db` holds a conversation's steps (`steps`: `idx`, `step_type`, `status`,
  and protobuf blobs). The numbers are in the binary's own definitions: status 1 pending,
  2 running, 3 done, 4 invalid, 5 cleared, 6 canceled, 7 error, 8 generating, 9 waiting,
  11 queued, 12 interrupted. A step whose permission prompt is up is waiting (9, `STEP_WAITING`);
  a call a print run couldn't ask about is canceled (6). A reply is generating (8) from its first
  words, so while the model thinks before them no step is under way (`STEP_UNDER_WAY`,
  `steps_now`). Escape in the terminal UI cancels a running call (6), which never reaches the
  transcript, or keeps a reply cut short as done; Escape while the model thinks writes no step,
  your prompt staying the latest, and only the row says the turn ended. The terminal UI closes
  the database about 30 seconds after its last write, its WAL and `-shm` going with it.
- Step types seen (1.3.5, 2026-10-14): 14 your prompt, 15 the model's reply, 17 an error's
  note, 101 a system message (a background command's result, which starts the agent again), 132
  a command, and an `ask_question` too. The note a failed turn ends with ("Agent execution
  terminated due to error", an `agent executor error` after it) has words for you in its payload (field 24.3.1, and 24.5 is
  1); the notes the agent goes on after carry only the error (24.3.2): a request it tries again,
  "API error (attempt N): …", one a try (eight in a row while the network was down), and a
  stream cut off that it picks up, "The stream was interrupted. Please continue…" (every note on
  this Mac; `ERROR_FOR_YOU`, `ends_turn`). In the transcript a note the agent goes on after is
  `ERROR_MESSAGE`, with `error` and `content` ("Error: …"); the note that ends a turn never gets
  there (its step's index is skipped), so how a turn failed is read from the database
  (`latest_step`, `turn_failed`). A reply that makes calls turns done in
  the same write that adds its first call's step (watched every 4 ms), so a done reply or a
  turn's error note as the latest step is a turn's end (`STEP_ENDS_TURN`, `steps_now`). A call that fails
  (7) hands its error to the model, which goes on (19 of 19 here); a canceled one (6) ended its
  turn every time (`STEP_CANCELED`). No step was ever interrupted (12).
- A reply the safety filter blocks (2026-12-29, one conversation) is an error note too: "A response
  attempt was blocked by content safety filters", which goes to the model with a request for another
  answer, and is in the transcript. After the fifth in a row the turn ended on a note only the
  database has, the filter's reason in it. `antigravity/mod.rs` (`BLOCKED`, `says_blocked`,
  `FailedOn::Blocked`), and `antigravity/cache.rs` (`blocked_a_turn`), which looks at every note of
  the conversation's, for a turn since doesn't unflag it.
- Why a turn failed, from its note's payload (the error, Google's `google.rpc` details as JSON,
  the HTTP status): `antigravity/mod.rs` (`ERROR_SAID`, `ERROR_DETAILS`, `failed_of`, `FailedOn`),
  and what the board makes of it, `board/sessions.rs` (`antigravity_session`). Every turn that stopped
  partway in two days of use here (2026-10-14 and 15) ended on such a note, never by the model's
  own choice: four on `write: broken pipe`, sent on a connection the network dropped while the
  agent waited minutes on a permission prompt or a command, which `agy` doesn't try again though
  it tries a failed dial eight times (`CONNECTION_LOST`, carried on by reconnect.rs through
  `api_address`); one on the quota (`429 RESOURCE_EXHAUSTED`, `ErrorInfo` reason
  `QUOTA_EXHAUSTED` with `quotaResetTimeStamp`); and one on a 404 for the model that the same
  prompt sent again got past. In 30 days of 2,000 conversations (to 2026-12-24), the only others:
  a start with no model (*A worker that can't reach Google*, below), and three on a 401 in one day
  (`UNAUTHENTICATED (code 401)`, HTTP status 401 in the note): a request Google held for five minutes
  and then turned down, whose renewal of the sign-in timed out too (30 s). The account was signed in
  all along, and the next renewal went through (`FailedOn::SignIn`, carried on by reconnect.rs once
  the account's usage reads signed in). A background command's wait ("I'll proceed once they finish")
  always came back by itself.
- The transcript (`brain/<id>/.system_generated/logs/transcript_full.jsonl`, and
  `transcript.jsonl` with each argument a string of JSON), its fields, the `<USER_REQUEST>`
  wrapping, results as steps of their own in the calls' order, lines out of step order, and a
  result's text: `antigravity/transcript.rs` (`transcript_file`, `step`, `request_of`, `Call`, `tail_of`,
  `result_of`). Steps are written as they finish, `created_at` to the second, so a step that
  waits on you isn't there until it's answered: the planner's call is the last line. Images sent
  with a prompt (including ACP `image` blocks, which strip `![…](images/…)` out of the text) are
  saved under `brain/<id>/.user_uploaded/uploaded_media_…` and listed in the `USER_INPUT` step's
  `media` array (`{mime_type, uri}`), read by `user_media` into `Item::images` so `transcript::shown`
  keeps and renders them in place.
- Tool arguments (`toolAction`, `toolSummary`, `CommandLine`, `Cwd`, `AbsolutePath`,
  `TargetFile`): `antigravity/transcript.rs` (`call`). `run_command` runs in a PTY and writes its result in a
  separate `GENERIC` line (or `SYSTEM_MESSAGE` on background task completion, referencing its call
  step as `task-<step_index>`) under `Command exited with code …` / `Command output:` (older `agy`:
  `The command exited with code …` / `Output:`). `antigravity/records.rs` pairs each candidate
  output line back to its originating `PLANNER_RESPONSE` `run_command` call and checks that the
  shell command actually executed `gh pr create` or `git push` (not a script or inspection command
  printing another session's records), alongside `Reader::logs()` and incremental `Applied::lines`
  / `Applied::found`. A subagent's transcript (a conversation whose summary row has a
  `parent_conversation_id`) counts for its root session (`antigravity/mod.rs` `logs`).
  `write_file` / `edit_file` name their file in `Path` as well as `TargetFile`; one written for the
  user carries `ArtifactMetadata: {UserFacing: true, Summary}`, an object in `transcript_full.jsonl`
  and a JSON string in `transcript.jsonl` (`antigravity/artifacts.rs`), and an artifact writes a
  slide carousel as a `carousel` fence with `<!-- slide -->` lines between slides
  (`src/ui/Markdown.tsx`).
- `agy` opens its terminal UI: `-i <prompt>`, `--conversation <id>`, `--model` with what `agy
  models` lists, and `--add-dir` are in `antigravity/mod.rs` (`Antigravity::start_in_terminal`,
  `Antigravity::resume`, `models`, `listed_models`, `cli_args`). `agy models` asks Google and
  answered in 4 s at a load near 900 (1.3.5, 2026-10-14), so its list is read in the background,
  kept an hour, asked again a minute after a read that got none, and kept in
  `~/Library/Caches/Codealong/agy-models.json` for the next launch (`KeptModels`,
  `kept_models_path`). `-c` goes on with the folder's
  last conversation (`cache/last_conversations.json`), `--add-dir` repeats, and it takes
  `--effort`, `--mode accept-edits|plan` and `--sandbox`. A prompt that starts with `-` is taken
  as the option's value. There's no way to choose a conversation's id.
- `-p <prompt>` is a print run: one turn, then it exits. `--output-format json` prints
  `{conversation_id, status, response, num_turns, usage}`; `stream-json` prints an `init`
  event, `step_update`s (`step_type` user_input, agent_response with `text_delta`, tool with
  `tool_info`) and a `result`. `--input-format stream-json` takes `{"event":"user","message":
  {"content":…}}` lines, a turn each, and stays up while its stdin is open. A print run can't
  ask: a call that needs permission is denied, the turn ends with `denied_actions` in its
  result and exit 0. `--dangerously-skip-permissions` allows everything, and
  `~/.gemini/antigravity-cli/settings.json` (`permissions.allow`) what it lists; reads and
  writes in the workspace aren't asked about. With `--input-format stream-json` the prompt
  still has to be given, empty, as `-p ''` and first: `-p --input-format …` takes the flag as
  the prompt. Its `init` event names the tools and `permission_mode` (`request-review`), but
  1.3.1 has no event to ask a permission over stdin or answer one.
- Side conversations (`antigravity/side.rs`, `Antigravity::side`): `agy` has no native
  `session/fork`, so `/side` runs a fresh throwaway `agy acp --log-file <logs>/agy-side.log`
  process (with `--dangerously-skip-permissions` when the session is in `Skips` mode, and
  `additionalDirectories` including `brain/<id>` and attachments), seeded on its first turn with
  the rules and a chronological excerpt of the session's transcript, and tuned via
  `session/set_config_option` (`model`, `thought_level`, `mode`). Speaking ACP gives side
  conversations native `session/cancel` (stop without killing the copy) and concurrent
  `session/prompt` mid-turn steering (Send now). Each throwaway run's `sessionId` (from
  `session/new`) is recorded in memory and
  persisted to `antigravity-sides.json` so `Reader::reread`, `search_files`, `session_cwds` and
  `token_files_for` keep it off the board, while `side::runs(pid)` skips its process in `processes`.
  A server that becomes a new build (serve.rs `hand_over`) doesn't hand its copies over: each
  runs its turn out as a child of the new build, which knows its process only from
  `side-copies.json` (side.rs `note_running`), and `reread` doesn't bring a hidden id back from
  the process that holds it either (2026-12-01: a PR triage's copy showed for a minute as a
  working session titled "<system-reminder>", and the new build ran the triage again).
- A print run writes its summary row only as it ends (1.2.14; 1.5.21 writes it running, at 0
  steps, a couple of seconds in, seen once on 2026-12-01). The terminal UI writes its row as a turn
  starts (running, the time and step count as they were), when a step waits on you, as a
  command's step starts (running, counting that step; 1.3.5) and as the turn ends (idle, with
  the time and count of its latest step), not at each step: `antigravity/transcript.rs` (`started`),
  `board/sessions.rs` (`antigravity_session`). A command that runs long goes to the background on its
  own: the turn ends with the agent saying it waits, the row idle with `not_fully_idle` 1, the
  command's step running (2); its result comes back as a `SYSTEM_MESSAGE` step (type 101) that
  starts the agent again, the row written running (1.3.5, in tmux, 2026-10-14). How long a
  command runs before it goes there is the call's `WaitMsBeforeAsync` (10000 as Gemini writes
  it); its result step (132) says `Tool is running as a background task with task id:
  <conversation>/task-<step>` and `Task Description: <command>`, its `task_details` column has the
  task's id and its log (`brain/<id>/.system_generated/tasks/task-<step>.log`), and it runs as
  `zsh -c <command>` under the `agy` process. A command killed there leaves its step canceled (6)
  and the row idle, with no message to the agent, which doesn't wake (1.5, 2026-11-24). One that
  can't end holds the row "not fully idle" for as long as the process lives, so Codealong watches
  the shell's processes as it does a Claude Code session's (`procs::LeftRunning`): *Waiting on*
  while they do something, *Left running* after 15 minutes still: `antigravity/processes.rs`
  (`Background`), `board/sessions.rs` (`antigravity_session`). Codealong's own `agy acp` sessions
  aren't watched so.
- A terminal UI opened with no prompt (`agy` alone) takes a conversation at once: it holds the
  presence lock, and its row has gorm's zero for every time, no steps, and status idle. A slash
  command (`/model`) writes no input line to its log. One left so from one evening to the next
  read as working, at the time of each read, until its rows were read whatever their time
  while a process holds them (1.5.12, 2026-11-19): `antigravity/reader.rs` (`Reader::reread`),
  `antigravity/transcript.rs` (`started`), `board/sessions.rs` (`antigravity_session`).
- Every `agy` that starts, print runs too (Codealong's usage read every 5 minutes among
  them), writes every conversation it doesn't run itself back to the command line's table as
  idle (`IDLE`, `not_fully_idle` 0; "summary store: starting background reconciliation
  (trigger=startup)" in its log), the rest of the row from its own copy,
  `jetbox_summaries_proto.pb` beside the table, which can be far older: on 2026-10-14 a turn
  the UI had written at 182 steps went back to 114 steps and a time 30 minutes earlier, exactly
  the file's copy, and a finished conversation's row from 93 steps to 78. Its log counts them
  ("[Summaries] reconcile checked 33 conversations, restored 1", at 17:28, 17:34 and 17:38
  during that turn). So a turn in a
  terminal UI reads idle, with an older time and count, until that UI writes its row again,
  which can be minutes: `antigravity/mod.rs` (`idled_by_another`), `board/sessions.rs`
  (`antigravity_session`). A row's step count matches its database's steps after its own UI's
  turn end, but a finished one's can be put back too, so a count short of the steps doesn't by
  itself say a turn is under way. The copy can be from a conversation's start: two `agy acp`
  sessions whose worker went with a server that didn't become its new build (2026-12-02, 1.5.23)
  were written back with gorm's zero time and no steps over records of 268 and 336 steps, and left
  every window: a row with no time is read by its transcript's time since (`read_from_in`).
  Neither `ANTIGRAVITY_APP_DATA_DIR` nor `JETSKI_APP_DATA_DIR`
  moves a run to another folder, and another `HOME` loses the sign-in, so a usage read can't
  keep out of the table (1.3.4, 2026-10-13).
- Which `agy` has which conversation, by the `presence/<id>.lock` it holds open: `antigravity/processes.rs`
  (header, `held_conversation`, `processes`). The lock files stay behind after. The lock and its
  logs are open descriptors, so the kernel's list of them (`procs::open_files`) has them as
  `lsof` does, in milliseconds where an `lsof` took half a second at a load of 500 (2026-10-16).
- Each `agy` writes a log, `log/cli-<YYYYMMDD_HHMMSS>.log` by its local start time, keeps it open,
  and names itself in its third line (`Starting language server process with pid N`); a UI was
  seen holding another `agy`'s log open beside its own (`open_logs`, `own_log`). Its lines are
  glog's, `I1014 17:45:37.928030 <thread> <file>:<line>] <text>`, this Mac's time without the
  year. What a terminal UI writes of its conversation (every log on this Mac, 1.3.4 and 1.3.5,
  2026-10-14): `HandleUserInput called with text: "<text>"` as Return sends what's typed,
  Codealong's typing too; `Forwarding user message to conversation <id>` as a prompt goes in,
  milliseconds after the input when no turn runs, and for `-i`'s prompt with no input line before
  it, ahead of the prompt's step, which is written once the agent's settings are worked out
  (`SEND_USER_CASCADE_MESSAGE_LATENCY` on the next line: `resolve_agent_config_latency_ms:471`
  of 548 on one prompt, 7 ms on others, 2026-11-20); the row's `last_user_input_time` copies that
  step's time, so when you last prompted goes by the step and the line counts only until the
  step is there (`latest_prompt`, `Reader::reread`); `Cancelling in-progress response for conversation <id>` at Escape while a reply is on its
  way. A message typed while a turn runs is held until the turn ends (`Queued Messages` in
  `/config`: Queue by default, or Send Immediately, `"queuedMessages": "send-immediately"` in
  `settings.json`), and then `Auto-flush: sending N queued input(s)` and one forwarding line send
  them all as one prompt. From the binary's strings, unseen: `Auto-flush SendUserMessage failed,
  restoring N pending input(s)` holds them again, and `Pending inputs cancelled (N regular + M
  shell dropped)` drops them. Nothing else says a held message came: on 2026-10-14 one typed at
  17:45 waited 31 minutes, behind a request that hung for 18 and failed, and reached the
  transcript only then. No line marks a model request's start, only its response
  (`streamGenerateContent … ResponseID`), so a request in flight can't be seen; a turn its UI
  started and no step has ended can (`Said`, `LogRead`, `Conversation::ui_turn_open`).
- The terminal UI's first run asks for a color scheme and then shows Terms of Service and a
  data-use choice, ticked by default; print runs go ahead without it
  (`cache/onboarding.json`). A prompt given with `-i` runs behind those screens, in the
  command line's `scratch` folder with no workspace on its row (`Antigravity::chats`).
- In the terminal UI (1.3.4, 2026-10-13, in tmux), a folder not in `settings.json`'s
  `trustedWorkspaces` is asked about first (↑/↓ and Return, no digits), and a yes adds it there.
  A permission prompt is a menu: for a command 1 run it, 2 always in this conversation for
  commands that start the same way, 3 always (written to `settings.json`), 4 no, cancel; for a
  file outside the workspace 1 allow, 2 always allow non-workspace access (not always there), then
  no. ↑/↓ and Enter pick, the digit alone answers, Tab amends a command and Ctrl+G edits it,
  Escape cancels. The call's step is waiting (9) while it's up. Escape stops a turn
  ("Interrupted · What should Antigravity CLI do instead?"). Codealong answers a prompt with 1 or
  Escape (`Antigravity::answer`) and doesn't stop its turns.
- Questions (`ask_question`, 1.3.5, in tmux, 2026-10-14): the call's arguments, the dialog's keys
  and the result's `A1: …` lines are in `antigravity/transcript.rs` (`questions_of`, `question_keys`,
  `answers_of`). Its step waits (9) while the dialog is up, under `always-proceed` too, and the
  transcript has the call but no result until it's answered, so its questions show at once.
  Not said there: the dialog asks one question at a time ("Question 1/3"), ↑/↓ and → move,
  Space toggles too, a skipped question shows `(skipped)` in the terminal, and Ctrl+C only says
  "press ctrl+c again to exit". Its keys go only to 9 (`KeyChoice1` to `KeyChoice9` in the
  binary), and none clears a question's ticks except skipping it. Keys arriving together as fast
  as tmux sends them, a paste among them, are taken in order. The binary also names "auto-answer
  ask_question" (`skipped=true`) and "user cancelled ask_question", which nothing seen did.
- Workspace trust: which folders count, how the path is taken, and trusting one before a start:
  `antigravity/mod.rs` (`TRUSTED_WORKSPACES`, `trust_folder`, `Antigravity::before_start`). The
  settings are `settings.json` in the command line's folder, written by agy indented by two
  spaces with a newline at the end, mode 600. A signed-out agy shows its sign-in before the trust
  question; a hub project's `folderUri` (`~/.gemini/config/projects/<id>.json`) is trusted too.
  Behind the trust question a `-i` prompt ran with no workspace at all, and asked before reading
  each file of the folder it was started in (two helpers' reviews on 2026-10-13); one started
  in a folder trusted from outside went straight in (1.3.4, in tmux). In a home of its own agy
  is signed out: it reads the keychain through `/usr/bin/security`, which follows `HOME`.
- The permissions a turn ran with, in its prompt's step (`steps.step_payload`, a
  `gemini_coder.Step`; step type 14 is a prompt): `antigravity/mod.rs` (`turn_mode`, `TOOL_CONFIG`,
  `policy_mode`, `proto_at`). The settings' keys (`/config` writes them, a default removes its
  key): `agentMode` (`accept-edits`, `auto`, `plan`), `toolPermission` (`strict`, `always-proceed`,
  `proceed-in-sandbox`; `request-review` when absent), `enableTerminalSandbox`,
  `allowNonWorkspaceAccess`, `artifactReviewPolicy`, `permissions {allow, deny, ask}`.
  `--mode`, `--sandbox` and `--dangerously-skip-permissions` are never saved. The command line's
  log names its process (`Starting language server process with pid N`) and says
  `toolPermission` as it starts (`CLI settings initialized: permissions=…, toolPermission=…`,
  the permissions printed as Go prints a struct, so any words; every log here said
  `request-review`), and, the binary says, each override a flag made (none seen).
- The agent mode (1.4.5, 2026-10-22, from the log and Shift+Tab pressed as `ESC [ Z` into a
  terminal UI run under a pseudo-terminal): Auto came in 1.4 ("approves file edits and safe
  commands without asking and still prompts before irreversible actions", its changelog).
  Shift+Tab steps default, accept-edits, auto, plan and round, mid-turn too ("auto mode:
  auto-approving file write" followed in the same turn), and isn't saved. The log says
  `SetCycleMode called: <mode>` as it starts in the settings' `agentMode` (nothing when the
  settings have none) and at every switch, Shift+Tab or `/config`, the default written as
  nothing: `antigravity/mod.rs` (`AGENT_MODES`, `Said::agent_mode`, `session_mode`), switched by
  cycle.rs. The binary also has `SetCycleMode(%q) ignored: agent mode is overridden by remote
  agent` (unseen). The agent mode goes into a turn's policy: a turn in Auto ran with AUTO (2)
  where the one before, in the default, ran with OFF (1), so only the log says the default's own
  permissions (`Said::tool_permission`). Plan puts `/plan ` before the prompt, by its code
  (unseen).
  The hub app's own settings are `userSettings` in `~/.gemini/config/config.json`, per project
  under `settings` in `projects/<id>.json`; its conversations seen had only the model per turn.
- The model a turn ran on, its level in its name as `--model` takes it, is in the
  conversation's `executor_metadata`, the command line's and the app's alike: `antigravity/mod.rs`
  (`turn_model`, `TURN_MODEL`). Not in the steps. A conversation that went from
  `gemini-3.8-flash-high` to `-low` between turns had a row for each (2026-10-15).
- The model a start with none named goes on (1.6.0, 2026-12-18): the one `/model` saved,
  `settings.json`'s `model`, kept by its name in `agy models` (`"Gemini 4 Neon (XHigh)"`), which
  stays as it was saved when `agy` renames the model: 1.6.0 lists `gemini-4-neon-xhigh` as "Gemini
  Neon (XHigh)" and takes the old name as an alias (`model alias "Gemini 4 Neon (XHigh)" resolved
  to "Gemini Neon (XHigh)"`), so Codealong goes by the listed id the name's words make. Every
  `agy` run but `agy acp` logs it as `selected model override to backend: label="…"`, print runs
  too. `agy acp` starts each session on a default of its own whatever the settings say (its
  worker's log: `Setting default model override: Gemini Neon (High)`, then `Advertising available
  models to client: current=gemini-4-neon-high`), so Codealong puts a session it starts with no
  model asked for on the saved one (`Acp::start_model`, `acp/start_mode.rs` `start_model`), and
  Default means one model in both places (asked 2026-12-18). Routing holds a member that names no
  model to the limits of the saved one (`Antigravity::default_model`, `antigravity/acp.rs`
  `settings_model`): before, with no default known, it counted the Claude & GPT pool against a
  Gemini start.
- What each call used, for the token ledger: `antigravity/transcript.rs` (`token_files_for`, `token_use`,
  `token_model_for`). Since 2026-10-08 `agy` writes `input_tokens` (uncached: each step's
  `cache_read_tokens` equals the previous step's `input_tokens + cache_read_tokens`),
  `cache_read_tokens` and `output_tokens` (thinking included) on every `PLANNER_RESPONSE` and
  compaction `CHECKPOINT` line of `transcript_full.jsonl`, and since 2026-11-17 also `model` on
  `PLANNER_RESPONSE` lines (`gemini-4-neon-high`, `gemini-4-carbon-medium`…). Older transcripts and
  checkpoints omit `model` and fall back to `executor_metadata`'s latest `turn_model` (so an older
  conversation that switched models mid-way is priced at its last model). Subagent
  conversations have their own transcripts under `brain/<id>` and name their parent in
  `conversation_summaries.parent_conversation_id`, which rolls their calls up to the parent
  session with `sub: true`. Hub app conversations (`~/.gemini/antigravity`) had no token fields in
  their transcripts (2026-11-19).
- `agy acp` (checked on 1.5.14–1.5.15, 2026-11-22 and 2026-11-23) is built in and runs
  Antigravity sessions In Codealong (`Antigravity`'s `Acp::launch`, `agy acp --process-per-session
  --log-file <logs_dir>/agy-acp-<account>.log`): `initialize` offers `loadSession`,
  `promptCapabilities.image`, `sessionCapabilities.{resume, close, load, list,
  additionalDirectories}` (no `fork`). Without `--process-per-session`, one server process
  accumulates workspace roots across sessions, leaking one repo's `AGENTS.md` and
  `.agents/hooks.json` into another session's turns; with `--process-per-session`, the front
  process spawns one `agy acp --worker` per session (each writing `<log-file>.<pid>`, which `agy`
  never removes, so Codealong removes those a week old as it starts `agy acp`, and exiting
  on `session/close` and when the front's stdin closes). It writes the usual `antigravity-cli`
  records (`conversation_summaries.db` once a prompt runs, `conversations/<id>.db`,
  `brain/<id>/.system_generated/logs/transcript_full.jsonl`), holds no `presence/<id>.lock`, and
  adds its own process cwd (`~`) to `workspace_uris` alongside the session's `cwd` and
  `additionalDirectories` (`work_folder` skips `home` when another workspace is present). Its
  `configOptions` split compound `agy models` names across `model` (`gemini-4-neon`,
  `gemini-3.8-flash`…) and `thought_level` (`low`..`xhigh`, absent on models without levels such
  as `gemini-pro-orchestrator-neon` and `gpt-oss-120b-medium`), plus `mode` (`default`,
  `accept-edits`, `auto`, `plan`; `session/new` starts at `default` even when `settings.json`
  sets `agentMode`, and `session/resume` puts a session back in `default`): `acp/options.rs`
  (`set_model`) and `acp.rs` (`overlay`) split and recombine them, `Antigravity::mode` names the four modes, and
  `acp/start_mode.rs` switches a session to the settings' `agentMode` as it starts and as it's picked up
  (`Antigravity`'s `Acp::start_mode`). `agy` 1.5.16 deletes `agentMode` from settings.json in nearly
  every run that isn't its terminal UI or `agy acp` (print runs, `agy models`), which Codealong
  starts every few minutes, so it puts the mode back after each (`antigravity/kept_mode.rs`). In `auto` the worker still asked (`session/request_permission`)
  about commands its `agy_tool_safety` monitor flagged for `unquoted_shell_operators` (a heredoc,
  a pipe, `&&`), whatever its model monitors (`sir_flash_lite`, then `severe_internal_risks_agy` on
  the whole conversation) made of them: one `sir_flash_lite` passed as a read of a local diff
  waited 42 s for an answer, and a `python3 - <<'PY'` waited on its user; calls it passed as
  `allowed_tool` (reads) went ahead (a PR review's log, 1.5.15, 2026-11-24). Its
  `session/request_permission` sends `run_command` with `rawInput.CommandLine` and `allow_once` / `reject_once` options (a denied call ends the
  turn cleanly; `session/cancel` returns `cancelled`); `ask_question` completes without prompting
  when no elicitation capability is declared, and with one (Codealong declares it) comes as an
  `elicitation/create` form whose id is a string (`jetski-acp-front:2`): `acp/forms.rs`. Unlike the terminal UI (`tool_confirmation_manager.go`,
  which auto-approves waiting tool confirmations under `toolPermission: "always-proceed"`),
  `agy acp` forwards a `PreToolUse` hook's `force_ask` as `session/request_permission` even with
  `--dangerously-skip-permissions` (while a hook's `deny` still blocks before any permission
  request); Codealong matches the terminal UI in `acp/permissions.rs` `on_permission` via
  `Antigravity`'s `Acp::auto_allows` when the session is in `default` mode and `settings.json` has
  `toolPermission: "always-proceed"` with no non-default `agentMode` (never for plans or
  `ask_question`). Checked on 1.6.4 (2026-12-25): `agy acp`'s `settingsProvider.GetAutoExecutionPolicy`
  returns `0` (`UNSPECIFIED`), so `agy acp` still prompts via `session/request_permission` for
  `run_command` even with `toolPermission: "always-proceed"` in `settings.json`; `setSessionMode`
  (`session/set_config_option` for `mode`) only updates `session.State.mode` in memory, while
  `applyAutoModeIfInEffect` attaches `AutoModeTurnToolConfig` only inside `prepareTurnRequest` on
  the next `session/prompt` (mid-turn `autoReview` only approves file writes via
  `writeAutoApprovable`, never `run_command`), and both `autoModeInEffect` and
  `applyAutoModeIfInEffect` explicitly return `false` whenever `settings.json` has
  `toolPermission: "always-proceed"` or `"strict"`. Shell commands it runs receive `ANTIGRAVITY_CONVERSATION_ID=<id>`
  (`Antigravity::session_var`, `caller.rs` `hosted_above`). `session/resume` reopens a CLI
  conversation without replaying history and resets `configOptions` to the default model and
  level until tuned (1.5.30, 2026-12-13: a session on `gemini-4-neon-xhigh` for five days went on
  with `-high` once a server restart had it picked up again), so Codealong puts one it picks up
  with no model asked for back on the one its latest turn ran on (`turn_model`) before the prompt
  goes (`antigravity/acp.rs` `resumed_model`, `acp/start_mode.rs` `picked_up`). Sending a concurrent `session/prompt` while a turn is running steers that turn (since
  1.5.0, checked on 1.5.22, 2026-12-02): the prior `session/prompt` returns `end_turn` as
  superseded and the new `session/prompt` stays open until the turn ends (or returns `-32603`
  without superseding on failure): `acp/steer.rs`. `cli_args` ignores `acp` (both front and `--worker` processes) so `agy acp` isn't
  mistaken for an interactive terminal UI process. External `agy acp` processes (not Codealong's
  own `acp::owns_process` or `side::runs`, and skipping `--process-per-session` router fronts)
  are matched separately via `acp_args` and `acp_conversations` from their open `<app_data>/brain/<id>`
  directories or `conversations/<id>.db` files (workers keep `brain/<id>` directory FDs open for
  their lifetime with no `presence/<id>.lock`): they show as live non-terminal sessions (`pid: None`)
  whose `STEP_WAITING` steps surface read-only approvals (`Session::no_open`, derived from
  `harness::no_open` / `Adapter::targets`, omits the terminal button in `SessionApproval`), and they
  don't use `tail.turn_open` (which stays true across canceled/failed turns while the worker stays
  alive). Google says running the binary as a child
  process on the user's sign-in is supported and counts against the same limits.
- A worker that can't reach Google as a session begins (`loadCodeAssist` on
  `daily-cloudcode-pa.googleapis.com` failing; seen with lookups failing, `no such host`, and
  reproduced with an `HTTPS_PROXY` that refused, 1.5.20, 2026-11-30) answers `session/new` with
  only `mode` among its `configOptions` (`default`, `accept-edits`, `plan`: no `auto`, no `model`,
  no `thought_level`), and the session is on no model: each prompt ends `end_turn` with the agent
  message `⚠ failed to construct executor: plan model not specified; you must specify a valid
  model`, and goes on doing so once it reaches Google again (it fetches the models then, but
  says nothing of them by itself), until a `session/set_config_option` sets `model` or
  `thought_level`. Any `session/set_config_option`, the mode set to the one it's in among them,
  is answered with every option once it can list them, and followed by a `config_option_update`
  listing them too, the session still on no model: what it lists doesn't say whether it's on one.
  Codealong marks such a session and sets it on a model before its next prompt:
  `acp/modelless.rs`.
- Google does this too, off and on, with the network fine: `loadCodeAssist` answers nothing for a
  minute, then `503 UNAVAILABLE` (4 of the 25 workers begun 2026-12-22 and 23, none of 120 in the nine
  days before), so `session/new` or `session/resume` itself takes a minute and the session is on
  no model (a resumed one's prompt can end on `unknown model key MODEL_PLACEHOLDER_M…: model not
  found` instead). The next try got through 17 to 60 seconds on. `agy` keeps the failure for some
  12 s, answering from it at once, and asks Google again only when it's next asked for the options
  (1.6.3, behind a proxy that refused for 25 s), so a prompt to such a session waits up to three
  minutes, asking every few seconds (`Acp::waits_for_models`, `MODELS_WAIT`).
- Every `agy`, print runs too, runs its agent as a language server inside its own process, on
  two random ports on localhost: HTTPS for gRPC and plain HTTP, both ConnectRPC, named in its
  log (`log/cli-<time>.log`, "Language server listening on random port"). It serves the hub's
  `exa.language_server_pb.LanguageServerService` (`StartCascade`, `SendUserCascadeMessage`,
  `HandleCascadeUserInteraction`, `CancelCascadeInvocation`…), but every call without the
  `x-codeium-csrf-token` header is refused ("missing CSRF token", 401), and the token is never
  in its arguments, its environment or a file (checked on 1.3.1, 2026-10-08). So Codealong
  can't drive a running `agy` through it.
- Remote Control (`agy --remote-control`, `/remote-control`, or the `agy remote-control
  start|status|stop` daemon, which runs the hidden `agy remote-control serve` from a
  LaunchAgent) carries that same server to Google's own clients, the dashboard on
  antigravity.google.com and the hub app, over WebRTC and a reverse tunnel signed in as the
  user (antigravity.google/docs/remote-control). From there you can follow a terminal
  session, send it prompts, answer its permission prompts and, through the daemon, start
  conversations on the Mac. Nothing local comes of it: no port, socket or token for another
  program. The daemon signs in with the command line's own sign-in, kept in the keychain
  (`serve` says "not signed in: run `agy`, sign in" before `start` has run); the daemon name
  is `cliRemoteControlHostname` in `~/.gemini/config/config.json`; an account or org can have
  it turned off ("Remote control is not enabled for your account.").
- No deep link opens or starts a conversation: `launch.rs` (`open_antigravity`).
- Plan usage is the command line's `/usage` (or `/quota`, the same) in a print run, `agy -p
  /usage --output-format json`, which since 1.1.11 answers without a turn, spends no quota and
  leaves no conversation (its changelog, `~/.gemini/antigravity-cli/cache/CHANGELOG.md`; the
  conversation count held): `antigravity/usage.rs` (`read_usage`, `usage_answer`, `usage_meters`).
  The answer's `command.data.groups` are groups of models that share a limit, each with
  `buckets` of `{id, name, window, remaining_fraction, reset_time}`; on 1.3.4 (2026-10-13) two
  weekly ones, "Gemini Models" and "Claude and GPT models", "tied directly to your individual
  tier", with no tier's name. An untouched bucket's `reset_time` is a week from the asking, a
  little later each time; one in use has a fixed one. A read takes about two seconds and needs
  only the sign-in, not the app. Each run, print runs too, writes a log of about 18 KB in
  `log/cli-<time>.log` (a thousand there by then) unless `--log-file` names a file, which it
  writes over. Signed out, it prints a Google sign-in URL on stderr and waits for the browser
  instead of exiting, so the sign-in is checked first. `/credits` (AI credits) said "no credits
  info found" for this account. AI credits (G1, Google One's) pay for use past the plan's quota
  while "Use AI Credits" is on (`useG1Credits`), drawn as you go: there's nothing like a limit
  reset to hold and use (agy 1.5.11 and the app's 2.24.0, 2026-11-18; `remaining_credits` 0
  here; agy 1.5.30's `/changelog` still has none, 2026-12-14, only a `Quota reset time` status
  line indicator for when a bucket resets by itself). `/boost` is a command for several agents, not a quota. The app reads the same quotas from
  `cloudcode-pa.googleapis.com/v1internal:fetchAvailableModels` and its language server has
  `GetUserStatus` and `RetrieveUserQuotaSummary`, both behind its CSRF token, so without the
  command line there's nothing Codealong reads (`Antigravity::no_limits`).
- Enable Telemetry (whether Google collects interactions to improve its models) is the
  account's on Google's servers, which the app and `agy` read as they start and change in their
  settings: `antigravity/usage.rs` (Enable Telemetry section). `agy` never writes it to its
  `settings.json`, whatever the docs list there (its field is `json:"-"`), and reads it as off
  when the read fails. Google turns away a call whose User-Agent doesn't say Antigravity. Gemini
  Code Assist for individuals has an opt-out of its own on the same backend
  (`getCodeAssistGlobalUserSetting`, `freeTierDataCollectionOptin`), which nothing in Antigravity
  calls; it read false here (2026-10-13).

## Unchecked

- How the terminal UI takes a paste of several lines, though Codealong types into a command line
  conversation's terminal (`Antigravity::routes`, `Route::Type`); a message of one line it typed
  arrived whole, as one input (2026-10-14).
- What taking queued messages back into the editor (↑) writes to the log, and whether Escape
  drops the queue or sends it.
- A plan-mode or accept-edits turn's record, and the `strict` and `proceed-in-sandbox` policies on
  a real turn: read from its code only.
- What the app writes mid-turn.
- Where the conversations that Remote Control's daemon starts are written, and how they'd
  show on the board: starting the daemon registers the Mac with Google, so it wasn't run.
- How its terminal UI runs the hooks in `~/.gemini/config/hooks.json` (the binary names
  `PreToolUse` and `PostToolUse`); what `agy acp` does with a repo's `.agents/hooks.json` is above.
