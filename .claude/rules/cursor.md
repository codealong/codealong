---
paths:
  - "src-tauri/crates/engine/src/cursor/**"
---

# Cursor

What the Cursor app 3.22.7 and its command line, `cursor-agent` 2026.08.11, record and accept,
from the app's bundle (`Contents/Resources/app/out/vs/workbench/workbench.desktop.main.js` and
`workbench.glass.main.js`, the Agents window's), the command line's bundle (its `*.index.js`
chunks) and this Mac's files (2026-10-09). Paths are under `src-tauri/crates/engine/src/`, or `src-tauri/crates/core/src/` for `launch`, `config`, `perf`, `prices`, `editors`, `attachments`, `shortcut` and `boundary` (codealong-core's).

- One account, `~/.cursor`, read as the app's chats and the command line's: `cursor/mod.rs`
  (header, `app_db`). The app's data folder is `~/Library/Application Support/Cursor`; the
  command line's config folder is `CURSOR_CONFIG_DIR`, else `$XDG_CONFIG_HOME/cursor`, else
  `~/.cursor`. Neither lists the other's chats: the command line never writes `composerHeaders`,
  and the app never reads `store.db`. They share the transcripts, worktrees
  (`~/.cursor/worktrees/<repo>/<name>`) and plans.
- Every app chat is in the global `User/globalStorage/state.vscdb` (SQLite in WAL mode, ~97 MB
  here); the per-workspace databases have an empty `composerHeaders`. `composerHeaders` is a row
  a chat (`composerId`, `workspaceId`, `createdAt`, `lastUpdatedAt`, `isArchived`, `isSubagent`,
  `recency`, `checkpointAt`, `value` JSON): `cursor/app.rs` (`read_app_chats`). A new window makes
  empty composers (no name, no `lastUpdatedAt`), and drafts have `isDraft`; subagents' chats are
  `task-…` ids or have `subagentInfo.parentComposerId`. A deleted chat is kept archived with its
  name gone. The folder is `value.workspaceIdentifier.uri.fsPath` (a multi-root workspace has
  `configPath` and no `uri`, an empty window `id: "empty-window"`). The header is written up to
  a minute late (VS Code's flush), and the ItemTable key `composer.composerHeaders.version` is
  bumped with each write.
- `cursorDiskKV`'s `composerData:<id>`: `status` (`none`, `generating`, `completed`,
  `aborted`, the only four the code sets), `fullConversationHeadersOnly` (the messages' order),
  `hasBlockingPendingActions`, `gitWorktree {worktreePath, branchName}`, `modelConfig`,
  `generatingBubbleIds`: `cursor/app.rs` (`read_state`, `message_ids`). The model is
  `modelConfig.selectedModels[0].modelId`, else `modelConfig.modelName` (`default` is Auto), as
  the app reads it: older chats keep a legacy `modelName` (`claude-4.5-sonnet`) beside a newer
  pick. The effort is that entry's `parameters` (`[{id, value}]`): `reasoning_effort`, `effort` or
  `reasoning` by model (`effort_of`), beside `context`, `fast` and `thinking`; a model left at
  its own levels has none listed. Its
  `lastUpdatedAt` is when you last sent something, not when the reply ended, so a chat's last
  activity is its newest message's time (`Tail::last_at`). It's rewritten with each message and
  every 30 seconds while a turn runs, so its length says whether to read it again (`written`).
  On loading a chat the app rewrites a `generating` left by a crash to `aborted`; until then it
  stays, which is why a generating chat counts only while the app runs and has written lately
  (`cursor/session.rs` `cursor_session`, `CURSOR_STALE_MS`).
- Values are declared BLOB but stored as JSON text (the `agentKv` blobs aside), so they're read
  through `CAST(value AS TEXT)`. `LIKE 'bubbleId:<id>:%'` passes over the key's index (210 ms
  here); exact keys and `IN` lists use it. Don't scan `agentKv` (48 MB of protobuf blobs).
- A message, `bubbleId:<chat>:<message>`: `type` 1 yours, 2 the agent's, `text`, `createdAt` as
  an ISO string, `errorDetails {title, message}`, `thinking`; each tool call is a message of its
  own with `toolFormerData` (`name` such as `run_terminal_command_v2`, `edit_file_v2`,
  `read_file_v2`, `ripgrep_raw_search`, `mcp-<server>-<tool>`; `params` and `result` strings of
  JSON; `status` `completed`, `cancelled`, `error` or `loading`; `userDecision`;
  `additionalData`): `cursor/app.rs` (`bubble`, `call`, `tool_word`). A call that waits to be allowed
  is `loading` with `additionalData.reviewData.status: "Requested"` (and a `blockReason`); a
  question (`ask_question`) waits with `additionalData.status: "pending"`. The app's sidebar says
  "needs attention" for `hasBlockingPendingActions` or a pending plan, else in progress while
  generating. An aborted chat can keep `hasBlockingPendingActions`.
- `hasUnreadMessages` (header) is set when a run ends in a chat that isn't showing, and cleared as
  it's opened; Codealong goes by its own seen marks, as for the other harnesses' apps.
- The transcript both write, `~/.cursor/projects/<slug>/agent-transcripts/<id>/<id>.jsonl`
  (subagents' under `subagents/`): `{role, message: {content: [text, tool_use{name, input}]}}`
  lines and `{"type": "turn_ended", "status": "success|error|aborted"}`, no tool results and no
  times but the one in each prompt's `<timestamp>`, the words in `<user_query>`: `cursor/cli_chats.rs`
  (`line`, `prompt_of`, `prompt_time`, `transcript_tail`). That time is the minute the prompt
  was written in (`1:12 PM` for 13:12:47), so a review's reply is dated by its prompt, from the
  minute it was asked for in (`autoreview::reply_after`; a review read none until 2026-10-20).
  `session wait` takes such a reply only once the session has held still a minute. What came
  after a prompt is dated by it, and the last line the transcript's last write (`timed`), never 0. `store.db`'s protobuf blobs do carry millisecond times, a start and an end
  for each step (a review's, 2026-10-28), but they aren't read: tying them to the transcript's
  lines wasn't worked out, and that review's store stopped at its last checkpoint, a minute into
  a turn whose error came five hours later. Its tools are named as Claude Code's
  (`Shell`, `Read`, `StrReplace`…). The app writes it at checkpoints. The slug is the folder's
  path with each run of other characters one `-`, so the folder is found by walking the disk
  (`slug`, `unslug`).
- A turn that ended on an error has its reason on the `turn_ended` line, `error`: `cursor/cli_chats.rs`
  (`turn_error`). Seen here: "[resource_exhausted] Error", Cursor's servers turning a review's
  request away while its plan was at 7% (2026-10-22), and "Agent turn stopped after repeated
  resume attempts made no progress". Sending `continue` rewrote the transcript without that
  line: the reason is in the records only until the turn after it. The second is cursor-agent's
  own (2026.10.22's `index.js`, not Codealong's): its turn loop resumes a dropped stream from its
  last checkpoint, and once two resumes in a row stream without saving one it stops ("Resume
  attempts are streaming but not producing checkpoints; stopping automatic resume"), its
  `displayInfo` saying "The connection was interrupted repeatedly without saving progress… Retry
  to continue from the last saved state" and `isRetryable: true`. Two reviews ended so in one night
  (2026-10-23), each hours into its turn and straight after a `GetDynamicTools` call for Cursor's
  `WebSearch`, the session showing as working all that while. A review whose turn ends on an error
  is tried once more by itself (`autoreview.rs` `Part::errored_in`, `Tracked::retries`). A third
  (2026-10-28, 2026.10.22) ended so five hours in, its PR given new commits meanwhile; the next
  round's prompt, typed into its terminal (Rex) after the error, never reached the transcript, so
  no round goes to a session that shows such an error (`autoreview.rs` `past_error`).
- A command line chat is `chats/<md5 of its folder>/<id>/store.db` (`blobs`, sha256-addressed
  protobufs, and `meta`, one row `"0"` whose value is hex for JSON: `name`, `createdAt`,
  `lastUsedModel`, `mode`…, no folder): `cursor/cli_chats.rs` (`read_cli_chats`, `parse_meta`). Beside it
  is `meta.json` (`{schemaVersion, createdAtMs, updatedAtMs, hasConversation, title, cwd,
  isSubagent}`, 2026.08.11 to 2026.10.16), which has the folder and is written as the chat is
  made, before the transcript: `cursor/cli_chats.rs` (`Sidecar`, `parse_sidecar`). Its own list of chats
  leaves out subagents' and ones with no conversation yet. A subagent's chat is in the same
  `chats/<hash>` folder with no `meta.json` (2026.10.16), its `meta` row naming it a subagent's
  (`subagentInfo {parentAgentId, rootParentAgentId}`, name "New Agent"): a review's agent started
  three (2026-10-18), which Codealong leaves out (`Meta::subagent`). The folder's hash is the
  MD5 of its resolved path (`src/state/index.ts`), and the terminal UI takes `--resume <id>` as
  given (2026.10.22): in another folder than the chat's it makes a new chat there under the
  same id, with its own `createdAt`, encryption key and transcript (under that folder's slug),
  and nothing of what was said before. A review resumed in its repo's main checkout after its
  worktree was removed (`start::to_fork` falls back to the lane's folder) did so (2026-10-27),
  and the reader listed both copies as two sessions under one key, the stale one quiet for days
  and holding the resumed process, which `codealong hygiene` then ended mid-review, each round.
  The copy written last is the chat (`cli_chat_dir`), and its transcript the one under its own
  folder's slug (`cli_transcript`), which every chat here with a `meta.json` had (75 of 75),
  none until it's written. Its ACP sessions are in
  `acp-sessions/<id>/` (`store.db` and `meta.json {cwd, title}`); Codealong doesn't run it over
  ACP yet.
- Two folders (2026.08.11's code): `chats` and `cli-config.json` are in
  `CURSOR_CONFIG_DIR`, else `$XDG_CONFIG_HOME/cursor`, else `~/.cursor`; `projects` (transcripts
  and trust) in `CURSOR_DATA_DIR`, else `~/.cursor`: `cursor/mod.rs` (`config_dir_of`, `data_dir`,
  `launch_var`: a start gets it from the account's command or the login shell, not from Codealong).
  An account of its own is `CURSOR_CONFIG_DIR=<folder> cursor-agent` (detect.rs `naming`), so
  its transcripts are with everyone's, where its reader doesn't look for them yet. A folder's
  long path also gets a short records folder of its own for its worker's socket
  (`projects/<slug cut to 84 characters>-<7 hex of its sha256>`), empty once the socket's gone.
- Before it writes its chat the terminal UI asks, each in a box of its own, in a folder it doesn't
  trust "Workspace Trust Required" (`a` trusts, `q` quits), for each folder it works in, one
  `--add-dir` adds too; then, in a trusted one, "MCP Server Approval Required" for servers in the
  workspace's `.cursor/mcp.json` not yet approved. Nothing is written while it waits there:
  `cursor/mod.rs` (`Chat::unwritten`), `cursor/session.rs` (`CURSOR_STARTING_MS`). Trust is a
  `.workspace-trusted` file (`{trustedAt, workspacePath}`; `trustMethod` too from `--trust`) in
  the folder's `projects/<slug>` in the data folder, or in that of a folder above that isn't your home or one of the
  top two: `cursor/mod.rs` (`TRUSTED`, `trust_folder`, `Cursor::before_start`). `--trust` trusts
  every folder it works in, in the terminal UI from 2026.08.11 (2026.07.x took it with `-p`
  only). Started behind your windows without either, a review's `cursor-agent` sat at the trust
  box and wrote nothing (2026-10-18; 2026.08.11 and 2026.10.16 alike, in tmux).
- The command line's launcher runs its bundled node as the name it was run by (`exec -a`), so
  `ps` shows that name, `--use-system-ca`, the bundle's `index.js`, and the arguments; the
  version folder's `.running` holds an empty file a pid while one runs, with no chat in it:
  `cursor/mod.rs` (`cli_args`, `held_chat`, `processes`).
- Starting and resuming: `--new-session-id <uuid>` (hidden; a v4 UUID, not with `--resume`),
  `--resume <id>`, `--model`, `--add-dir`, `-w/--worktree [name]` (the name is optional, so it
  goes after the prompt): `cursor/mod.rs` (`Cursor::start_in_terminal`, `Cursor::resume`). It has
  `-p` with `--output-format stream-json`, `--mode plan|ask`, `-f/--yolo`, `--trust`, `ls` and
  `resume` (pickers only), `create-chat`, `models`, and a hidden `acp` command, a full Agent
  Client Protocol server (`loadSession`, `unstable_listSessions`, permission options
  `allow-once`, `allow-always`, `reject-once`).
- A chat's mode and auto-run setting: `cursor/mod.rs` (`Chat::mode`, `Chat::approval`) and
  `cursor/app.rs` (`AutoRun`, `read_auto_run`, `chat_mode`). The app's modes are `agent`, `chat` (Ask), `edit` (Manual),
  `plan`, `spec`, `debug`, `multitask`, `triage`, `project` and `background` (read as `agent`
  on load), and ones you make; `forceMode`, `isAgentic` and each message's `unifiedMode` number
  are kept in step with it and say nothing more. The agent's `switch_mode` tool changes it, and
  so does building a plan. A chat's `agentApprovalModeOverride` is written only as
  `unrestricted`; a subagent's chat takes its parent's. `approvalMode` (`manual`, `allowlist`,
  `unrestricted`) in `~/.cursor/permissions.json` wins over both (`enforced_approval`); a
  project's `.cursor/permissions.json` can set one too, which isn't read, its precedence
  unchecked. With `cursor/sandboxAutoRunSettingEnabled`
  on, the auto-run names say "(with Sandbox)". The command line's `approvalMode` is written by
  `-f/--force/--yolo` (`unrestricted`, after the screen first draws; with `-p` only
  `isRunEverything`), `--auto-review`, `/run-everything` and `/auto-review`;
  `~/.cursor/cli-config.json` holds the defaults (3.22.7's and 2026.08.11's code, 2026-10-13).
- The terminal UI's permission prompt takes `y`, `n` or Escape (skip and say what to do
  instead), `p`, Tab (allow from now on), Shift+Tab (run everything) and arrows with Return; a
  call waiting there isn't written anywhere (the transcript has its `tool_use` line, then nothing
  until it's answered; the session reads as working), so Codealong reads the prompt off the
  chat's terminal: `cursor/asks.rs` (`Asked`, `asked_on`), `cursor/mod.rs` (`Reader::poll`), `launch.rs`
  (`Terminal::screen`). What its box looks like and how it ends: `Asked`. Not said there
  (2026.11.05 in tmux, 2026-11-09): under auto-review a `curl` to example.com ran without asking
  while a `rm -rf … && sudo -n true` was asked about ("Retrying with approval so you can authorize
  that exact command", then the box); `n` on a web search's skips it at once ("User Rejected" on
  its line, the turn going on), where `n` on a command's opens a box ("Tell the agent what to do
  instead (Enter to send, empty to skip, Esc to cancel)") whose empty Enter skips it ("Rejected",
  "The command was blocked and approval was declined, so it did not run"). A Return before that box
  is drawn would answer the prompt with its highlighted choice, Run (once), so Codealong waits for
  the box on screen first (`skip`).
- A turn cut off partway (its terminal closed while a call sat at the prompt) never gets a
  `turn_ended` line, so its transcript leaves it open for good. Resuming the chat (`--resume <id>`
  with no prompt) writes its database's `-wal` and `-shm` as it opens and nothing else: the
  transcript and `meta.json` stay as they were, the terminal UI shows the conversation up to where
  it stopped, and it waits at `→ Add a follow-up` without asking again (2026.11.05, a reviewer
  resumed 16 hours after it was closed at a web search's prompt, 2026-11-10). So an open turn is
  the process's only when the transcript was written since that process began: `cursor/session.rs`
  (`cursor_turn_under_way`), `cursor/mod.rs` (`Process::started`).
- A web search asks every time, whatever the approval mode short of Run Everything: the policy
  (2026.11.05's `requestWebSearchApproval`) approves one only for `forceApprove`, Run Everything
  (`-f`, `--yolo`) or `autoAcceptWebSearch` in `cli-config.json`, which is every chat's; there's no
  flag for it alone, and `preToolUse` hooks run for every tool before the server decides whether
  to ask, so they can't tell which calls will prompt. A web fetch is approved for a domain in
  `permissions.allow` (`WebFetch(<domain>)`), Run Everything, or a fetch the server marks
  `skipApproval` (one of a search's results went through so). Two automatic reviews sat at a web
  search's prompt in Rex for an hour and a half (2026-11-09), so Codealong allows an automatic
  review's web search itself (`Approvals::allow_for_review`, autoreview.rs `Job::Allow`), and
  nothing else of a reviewer's. A chat at that prompt takes nothing typed (a send is turned down
  as waiting on you), so the allow comes before a round makes way for new commits (autoreview.rs
  `next`): four reviews whose PR moved on while they sat there had their terminal closed with the
  prompt up and a new chat started, the old one left with a turn that never ended (2026-11-09 and
  11-10, from server.log's "starts afresh" lines and reviews.json).
- Sign-in: the app keeps it in its ItemTable (`cursorAuth/accessToken`, `cursorAuth/cachedEmail`,
  `cursorAuth/stripeMembershipType`…). From Cursor 3.30.14 (`cursorAuthTokenStorageCodec.js`),
  once `cursor.storage.authTokenEncryptionAtRest` is `"true"`, `cursorAuth/accessToken` and
  `cursorAuth/refreshToken` are encrypted with Electron `safeStorage` and stored prefixed with
  `cursor-safe-storage:v1:` (never a bearer token). The command line (`cursor-agent` 2026.11.22,
  `../cli-credentials` and `../keychain`) stores its sign-in on macOS in the login keychain
  (account `cursor-user`, services `cursor-access-token`, `cursor-refresh-token`) written through
  `/usr/bin/security -i`, so reading it with `/usr/bin/security` doesn't prompt (as Claude Code's
  doesn't); on Linux in the Secret Service (`secret-tool`, service `cursor-credentials`, account
  `cursor-user`, JSON `{accessToken, …}`, with `auth.json` holding `{"storedIn": "os-secret-store"}`);
  or in `auth.json` (`~/.cursor/auth.json` on macOS, `$XDG_CONFIG_HOME/cursor/auth.json` on Linux,
  `%APPDATA%\Cursor\auth.json` on Windows, or in a custom `CURSOR_CONFIG_DIR` folder) with
  `AGENT_CLI_CREDENTIAL_STORE=file`. Usage and Privacy Mode try `auth.json`, then the app's
  plaintext token (skipping `cursor-safe-storage:`), then the command line's OS secret store,
  falling through when a token is turned down (`cursor/auth.rs` `ask_tokens`, `call_dashboard`;
  `cursor/mod.rs` `Cursor::signed_in`).
- Usage: `GetCurrentPeriodUsage` on the DashboardService with `{}`, as the app's
  `UsageDataService` asks it, and `GetPlanInfo` for the plan's name: `cursor/usage.rs` (Plan usage
  section, `read_usage`, `usage_meters`). Spends are cents, percents out of 100, times strings of
  epoch milliseconds. How Settings shows them is the app's settings' (`usage_display`, 3.22.7's
  `usageDisplay`): a plan that spills over (`hasTieredSelfServeTeamSpillover`, or
  `hasAutoSpillover` other than Enterprise's) as two bars, Cursor Models (Auto, Composer,
  Cursor Grok; `autoPercentUsed`) and Other Models (`apiPercentUsed`), its chat box's line
  saying "Cursor Models: N% used · Other Models: N% used" with 0 < N < 1 shown as 1; Express
  (`membershipType` `express`) the first alone; any other as "Total N% used"
  (`totalPercentUsed`) with the two shares beneath it, though the answer has them all whatever
  the plan. `displayMessage` ("You've used 2% of your included usage") goes by spend. The titles can come from Cursor's server config (`auto_spillover_ui_config`); older
  ones were "Auto + Composer" and "API". On 2026-10-14 a Pro+ account answered spend 138 of
  7,000 cents, auto 0.06%, API 0.62%, total 0.11%.
- Banked usage resets (app 3.30.14 and cursor-agent 2026.11.17's bundles, 2026-11-18), which
  Codealong doesn't read yet (resets.rs): on the same DashboardService, `ListBankedUsageResets
  {}` answers `resets[] {id, created_at, expires_at?, kind}` (`BANKED_USAGE_RESET_KIND_USER` or
  `_TEAM`) and `next_redeem_allowed_at` (with `next_team_…` and `next_user_…`), and
  `RedeemUserBankedUsageReset {}` or `RedeemTeamBankedUsageReset {}` uses one the server picks,
  answering `{redeemed, redeemed_at, next_redeem_allowed_at, remaining[]}`. Neither client calls
  them (no call sites, no copy). The Pro+ account here was answered 400 `failed_precondition`,
  "Banked usage resets are only available on unified accounts". Its usage then said "You've hit
  your usage limit": 22,682 of 7,000 cents, 15,682 of them `bonusSpend` (free usage past the plan
  Cursor gives by itself, which can't be held). `SetUserPrivacyModeResponse` has
  `usage_reset_performed` ("Limits reset! Thank you for helping us improve Grok Bot"): turning on
  data sharing there resets the limits, which Codealong's turn-off never does.
- Privacy Mode (whether Cursor trains on the account) is the account's on Cursor's servers,
  read and set with the same sign-in as usage (the token order above, `cursor/auth.rs`
  `call_dashboard`): `cursor/usage.rs` (Privacy Mode section). The enum is
  `aiserver.v1.PrivacyMode`: 0 unspecified, 1 `NO_STORAGE` (Legacy, offered only to accounts
  already on it), 2 `NO_TRAINING` (Privacy Mode), 3 `USAGE_DATA_TRAINING_ALLOWED` and 4
  `USAGE_CODEBASE_TRAINING_ALLOWED` (Share Data). The answer can also carry
  `hoursRemainingInGracePeriod`, `isEnforcedByTeam` and `partnerDataShare` (prompts shared with
  a model's provider when you pick its model), and an `accountPrivacyMode` the app's code doesn't
  define. The app sends `x-ghost-mode` on every request by it; the command line caches it in
  `cli-config.json` as `privacyCache` and picks private or other agent servers by it. The app
  goes by its teams' most private setting, and for Enterprise hides the picker.
- Links: `cursor://anysphere.cursor-deeplink/…` (the built-in `cursor-deeplink` extension).
  `/prompt?text=&workspace=<folder name>&mode=` fills in a new chat after a confirmation dialog
  and doesn't send it, in the Agents window too; `/agent?id=<composer id>` opens the Agents
  window on that chat (`glass.openCloudAgentById`, which looks the id up among the chats the
  window lists, local ones included, and hydrates only `bc-` cloud ids; tried on a local chat
  2026-10-14). So an app chat opens there (`cursor/mod.rs` `chat_link`, `open_chat`) and a prompt
  for it goes on the clipboard (`OnClipboard`). The extension activates `onUri`, so the link
  opens Cursor when it isn't running.
- The app runs Claude Code's hooks from `~/.claude/settings.json` and a project's
  `.claude/settings*.json` too, on by default (`UserPromptSubmit`, `Stop`, `PreToolUse`…, not
  `Notification` or `PermissionRequest`), with Cursor's payload; its own are in
  `~/.cursor/hooks.json`, every payload with `conversation_id` (the composer id) and
  `transcript_path`.
- Skills, which both read from `~/.cursor/skills`, the shared `.agents/skills` and Claude Code's
  and Codex's folders, and which the command line runs from a prompt's `/name`: `skills.md`.
- Models the app offers: ItemTable
  `src.vs.platform.reactivestorage.browser.reactiveStorageServiceImpl.persistentStorage.applicationUser`
  → `availableDefaultModels2` (half a megabyte: read with `json_extract`), each with `name`, its
  id, and `clientDisplayName`, which the picker shows and a session says (`model_names`); the
  default is `aiSettings.modelConfig.composer.modelName`. Each has `defaultOn`, and the picker
  shows one on by default or in `aiSettings.modelOverrideEnabled` and not in
  `modelOverrideDisabled` (3.22.7's `autoEnableSelectedModels`; `offered_models`). A start and a
  resume offer those (`start_models`, `Cursor::models`), `default` as the command line's `auto`.
- The command line's models (2026.08.11): `cursor-agent models` lists every model at every
  setting as an id of its own (`grok-4.7-high-fast`, about 260 here), and says "use --model <id>
  (or /model <id> in interactive mode) to switch. Parameterized models also accept quoted
  overrides, e.g. --model 'claude-opus-4-8[context=1m,effort=high,fast=false]'". The app's
  `name`s are the parameterized models' ids, and `--model <name>` takes one on its default
  settings (`handleInitialModel`); an id it doesn't know stops it ("Cannot use this model: …
  Available models: …"). Both `--model` and `/model` save the pick as its default
  (`cli-config.json` `model`, `selectedModel`, `hasChangedDefaultModel: true`), so a start
  without one goes on the last one asked for, and Codealong types no `/model` into a running
  chat. Signed out it says "Authentication required" for `models`; it takes
  `CURSOR_AUTH_TOKEN` (the app's token worked), which Codealong doesn't hand it, since a
  session's terminal would pass it to every command the agent runs. `cli-config.json` has
  `hasChangedDefaultModel` and `modelSlashCommands` (true here) but no model of its own. A
  model's effort isn't asked for: the parameter differs by model (`effort_of`), and a start's
  effort is one list an account.

## Unchecked

- Typing into the command line's terminal and Escape weren't tried. Its chats, transcripts,
  processes' arguments and `--new-session-id` were seen on real chats on 2026-10-18 (2026.08.11
  and 2026.10.16, signed in).
- A chat generating or waiting on a call while Codealong read it: no chat ran during the work,
  so `generating`, `hasBlockingPendingActions` and `reviewData.status: "Requested"` are as the
  code and old chats have them.
- `/agent?id=` with Cursor not running, and on a chat the Agents window doesn't list (an
  archived one, say), which shows "We can't find this agent, or it doesn't exist on this
  machine." in Cursor: only a listed chat, with the window open, was tried.
- Usage on a plan without spillover, and with an on-demand limit set: read from the app's code
  only (`usage_meters`).
- A start or a resume with `--model <name>` (and `auto`): read from the command line's code and
  its `models` text.
- MCP servers: `~/.cursor/mcp.json` (`mcpServers`), the app's and the command line's; a workspace's
  `.cursor/mcp.json` beside it asks approval first. One turned off in Cursor's settings stays in
  the file: `cursor/mod.rs` (`Cursor::mcp`). The file was empty (0 bytes) here, 2026-10-20.
- A background task its agent started ending writes a prompt into the chat's transcript as a
  prompt of yours is written, opening "Briefly inform the user about the task result and perform
  any follow-up actions (if needed)." (seen 2026-11-11): nobody typed it, so the analytics count
  it as the session's own doing: `cursor/mod.rs` (`TASK_ENDED`, `Cursor::turn_step`). Whether the
  app's own chats in `state.vscdb` have the same wasn't looked into.
- Two more kinds of line are written as prompts of yours with no `<user_query>` (seen 2026-11-29 in
  this Mac's transcripts: 28 of some 1,000 such lines in 355 chats, every typed or sent prompt
  having one): a `<timestamp>` alone, just before the task-ended prompt above, and Cursor's list
  of subagents and tools (`<available_subagent_types>`…`</dynamic_tools>`), just before a prompt.
  Neither is read as a line (`cursor/cli_chats.rs` `cursors_own`). Which versions write them, and why the
  list comes before some prompts and not others, wasn't looked into.
- Its newest version and `cursor-agent update`: `cursor/mod.rs` (its `CommandLine`). The version
  comes from Cursor's servers by the channel in `cli-config.json` (`getCliDownloadUrl`), which no
  public page gives; `about --format json` prints it (`latestVersion`, `latestStatus`), signed in or
  not. A bare `update` first tries the switch below, unless you opted out of it; `update --channel
  cursor` never does, records the opt-out (`grok-switch-opt-out.json`) and keeps the account's
  channel. Run with no terminal it took 2026.12.15 in a home of its own to 2026.12.23 (2026-12-25).
- Background switch to Grok Build (`agent-host`, seen 2026-11-30 from `cursor-agent`
  `2026.11.30-6facbbb`'s `agent-host-switch/background-switch.ts`): Cursor's CLI replaces
  `~/.local/bin/cursor-agent` and `~/.local/bin/agent` with symlinks to `~/.grok/bin/agent-host`
  (`grok 2.0.6`, native binary, "Grok Build TUI" + `grok-host-server`), recording the switch in
  `~/.cursor/grok-switch.json` (`state: "active"`, `previous.cursorAgentTarget` pointing at the
  still-installed `2026.11.30-6facbbb/cursor-agent`, `grokHost.version` / `binaryPath`) and
  `~/.cursor/grok-switch-background.json` (`lastResult: "switched"`).
  - Sign-in is NOT migrated from Cursor's macOS keychain or `~/.cursor/auth.json`: `agent-host`
    reads `~/.grok/auth.json` (or `CURSOR_API_KEY` / `XAI_API_KEY`). Without it, `-p` exits 1
    ("Not signed in. Run `grok login`…") and an interactive launch accepts Cursor compat flags
    (`--new-session-id`, `--trust`, `--model`, `--add-dir`, `--resume`, `-w`) then sits on the
    "Choose a sign-in method" screen indefinitely.
  - Because `agent-host` is a native binary (no `.../cursor-agent/.../index.js` in `ps`),
    `cursor/mod.rs` `cli_args` doesn't see its processes; and its session storage moved to
    `~/.grok/agent-host/sessions/` (`data.sqlite` + `<id>/session.sqlite`) on the daemon route and
    `~/.grok/sessions/<encoded-cwd>/<id>/` (`summary.json`, `updates.jsonl`) on the shell route,
    with folder trust in `~/.grok/trusted_folders.toml` instead of `.workspace-trusted`.
  - The previous `cursor-agent` build still works and stays signed in; running
    `<previous>/cursor-agent update --channel cursor` switches the symlinks back. While
    `cursor-agent` resolves to `agent-host`, `cursor/auth.rs` `cli_unavailable` pauses Cursor
    starts, resumes and automatic reviews, marks the account not signed in (`usage::describe_in`),
    and surfaces a `cli:cursor` board notice.
