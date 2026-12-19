---
paths:
  - "src-tauri/crates/engine/src/harness.rs"
  - "src-tauri/crates/engine/src/harness/**"
---

# Adding a harness

A harness is a module that knows its files, sockets and commands: a folder split by subject
(`claude/`, `codex/`, `opencode/`, `antigravity/`, `cursor/`, the adapter and reader in `mod.rs`
and each file's first lines saying what it holds). Two
things in it are what the rest of the app goes through (`harness.rs`): an `Adapter`, which
answers for a session and for an account, and a `Reader`, which reads its sessions for the
board. Nothing outside a harness's module branches on which harness it is: it asks
`harness::adapter(session.harness)` or `harness::of(account)`, or every adapter
(`harness::all()`) for what any of them may have, such as the PR a line of a record says a
session made. What a harness's own sockets and windows are written is pinned byte for byte by
tests beside the code that writes it (`the_daemon_is_written_these_lines`,
`a_sessions_socket_is_written_these_lines`, `the_codex_apps_windows_are_written_these_frames`):
a change to what's sent shows there. What each harness records and accepts is in
`.claude/rules/<harness>.md` (Claude Code's is `claude-code.md` and the `claude-*.md` files it
lists, a subject each). Adding one:

1. A variant of `model::Harness` with its name in `Harness::word` and its config string in
   `Harness::config` and `from_config` (codealong-peer's `model.rs`), in `config::HARNESSES`
   (codealong-core's `config.rs`),
   and regenerate `src/wire/` via `CODEALONG_WRITE_FIXTURES=1 scripts/cargo.sh test --lib wiretypes`
   (which exports `Harness` and `HARNESS_CAPS` from `harness::caps()` into `src/wire/harness.ts`,
   from which `src/harness.ts` derives its names, apps and capability lists).
2. A module with a struct implementing `harness::Adapter`, listed in `harness::ADAPTERS`, with
   `harness::Base` (`harness`: which harness it is) and an `impl harness::<Capability>` of every
   capability `Adapter` extends, `{}` where it takes every default (in its `mod.rs`, after its
   `impl Adapter`). It must say `harness`, `spec` (its folder, the variable that moves it and its
   command, which is how detect.rs finds its accounts), `records`, `targets` (the ways to open a
   session) and `reader`; everything else defaults to saying it can't.

   `Adapter`'s own methods are what every caller needs of any harness. The rest is a capability
   each, a trait in `harness/<capability>.rs` named for what asks for it, and a new method goes in
   the one it's for: `src/conventions.test.ts` holds the number left on `Adapter`, which only goes
   down. They move out of `Adapter` a capability at a time: one marked *on Adapter* below still has
   its methods there, though a new one goes in its trait. Five are an adapter's to have or not, as
   `copies` and `acp` are (`Option<&dyn …>`): `Pictures`, `MovesAccounts`, `MovesFolders`,
   `AsksAside` and `Background`. What it can answer, by what asks:
   - `Adapter` itself: `spec`, `peer_capability` (what a device must know to be sent its
     sessions, peerfeed.rs), `is_account` (`false` for an auto-discovered integration outside
     `[[accounts]]`, like Aside), `records`, `reader`, `copies`, `acp` (its Agent Client Protocol
     adapter, an `Acp` of its own: `launch`, `steers_mid_turn`, and what differs about it), `chats`
     (the folder of sessions it starts without a folder of yours, which get one lane),
     `scratch_owner` (the session a scratch folder of its own is for, whose worktrees show it),
     `databases` (the ones in WAL mode, whose `-wal` the watcher keeps), and opening: `targets`,
     `open` for a way of its own, `app` for its app's name (`app_label` where the UI's app label
     differs from `app`), and `app_bundle` for the app a way lands in (so it can be brought
     forward); the engine does `focus`, `resume` and `attach` for every harness;
   - `Conversation` (*on Adapter*), a session's panel: `conversation`, `conversation_after` and
     `conversation_at` (`transcript.rs` pages a file of JSON lines given a line parser;
     `conversation_at` reads files for serving local Markdown/image links), `tool_output` (a
     clipped call's whole output, as it's opened), `writing` (a reply the harness hands over as
     it's written, ahead of its record), and `open_calls` and `turn_calls` (the calls of its turn,
     which the `codealong` command finds its session by);
   - `Approvals` (*on Adapter*), what it waits on you for: `pending`, `answer`, `deny_stops`,
     `deny_saying`, `answer_questions`, `allow_for_review` (what an automatic review's session
     waits on that Codealong allows a reviewer itself, a web search), and `approval_phrase` (a
     headline's words for it); and in its trait already, the hooks Codealong puts in its accounts
     (`codealong session hook <event>`): `hook_runner`, what runs an event that is its own (no two
     harnesses share one, a test in harness.rs holds), and the server's side of the permission
     request one hands it, `hold_ask` (held until it's answered) and `overlay_held` (laid over its
     session);
   - `Sending` (*on Adapter*, send.rs): `routes`, best first: typing into its terminal and resuming
     it in a new one (`resume` for what that types) are send.rs's, and a way in of its own (its
     service, a socket, its app) is a type in its module that implements `send::Own` and sends by
     it, told whose the message is and whether it goes in now (`send::Delivery`);
     `typed_attachments`, `clears_before_typing`, `takes_messages`, `would_hold_messages`,
     `takes_between_steps` (whether a running turn takes in held messages after its current step
     rather than after the turn), and for Send now `steers` and `sends_now_with` (the keys typed in
     place of Return); for a command of yours led by `!` (⌥⏎ in a window's box),
     `typed_shell_commands` where its terminal's box runs one, or `Own::runs_shell_commands` on a
     way of its own that does (`Delivery::shell_command`); and what it holds until the turn ends:
     `queued_as`, `steer_queued`, `remove_queued` and `steer_queued_stops`; and in its trait
     already, `reply_shown` (a batch of a reply its hook hands the server as it's written);
   - `Resuming` (*on Adapter*): `resume` (what a new terminal types to go on with it), `resume_typed`
     (`Session::resume_command` unless the harness types another) with `resume_env`, `resumes_in`
     (where it can go on), `app_way` (its app's way), and `api_address` (where its requests go,
     which reconnect.rs waits to reach after a lost connection);
   - `Switching` (*on Adapter*), a running session: `model_command` and `effort_command` (typed
     into its terminal), `switches_mid_turn` (whether those take effect mid-turn rather than
     waiting for the turn), `type_switch`, `mode`, `mode_said`, `mode_picker` (the modes Shift+Tab
     steps through) and `press_in_job` (keys pressed in a background job's terminal UI, which has
     no tab to press them in);
   - `Stopping` (*on Adapter*): `stop`, `interrupts` and `interrupt`, and `exit_command` (an exit
     that cleans up the worktree it made, with `Session::own_worktree`; `exit_keep` where it asks
     whether to keep it first, which Mark as done answers Keep before removing the worktree
     itself);
   - `Processes` (*on Adapter*): `runs_its_commands`, `session_var` (the variable its commands are
     given the session's ID in), `wakes_at` (a wakeup it scheduled in its own process, which
     `codealong hygiene` keeps it for), `leftover`, and what it left running in the background
     (`Session::tasks`, which its reader fills): `task_output` (the last of what one printed; by
     default the file `BackgroundTask::output` names), and `stop_task`, which by default ends the
     shell running it, found by `shell_script` (what a shell of its runs, by its command line) and
     `session_var`;
   - `Permissions` (*on Adapter*): `skips_permission_prompts`, `starts_skipping_permissions`,
     `unconditionally_skips_permissions`, `effective_skips_permissions` and
     `effective_skips_permissions_without_account`;
   - `Forks` (*on Adapter*): `fork`, `fork_background`, `supports_edit_from` with `fork_from` (a copy
     from before a prompt of yours, Edit from here);
   - `Sides` (*on Adapter*): `side` and `supports_fresh_side` with `fresh_side` (a throwaway
     conversation of a session's, or one of its own about a PR);
   - `Renaming` (*on Adapter*): `rename_support` and `name_kept` with `rename`;
   - `Archiving` (*on Adapter*): `archive` with `has_own_archive`, and `deletes` and `delete`
     (permanent deletion of a session's records on this Mac);
   - `Schedules`, the Schedules view (schedules/harnesses.rs): `own_schedules`, the schedules the
     harness keeps itself (a loop in a session's process, its app's automations), and `open_link`
     for a link one of them gives;
   - `Starting` (*on Adapter*, start.rs): `places`, `start_in_terminal`, `app_link` and
     `start_in_app` with `app_takes_model`, `app_projects`, `makes_worktrees`, `names_at_start`,
     `isolates`, `setup_worktree`, `teardown`, `before_start`; and in its trait already,
     `place_bundle` (which app a place of its own is, by bundle ID, to bring it forward);
   - `Models` (*on Adapter*): `models`, `takes_model`, `offers_model`, `efforts`, `effort_for`,
     `default_model`, `default_effort`;
   - `Accounts` (*on Adapter*): `installed`, `missing_cli`, `cli_unavailable`, `signed_in`,
     `sign_in_note`, `local_sign_in`, `verify_sign_in` (signin.rs), `sign_in_command`,
     `remote_sign_in`, `folder_use`, `extra_dirs`, `managed_accounts`, `copies_settings` with
     `copy_settings` (what a new account takes from another's folder), `settings_path`, and
     `session_cwds` (first run's projects);
   - `Limits` (*on Adapter*): `no_limits`, `polls_usage` with `read_usage` for usage asked from
     somewhere slow, and `resets` with `use_reset` for the limit resets its provider grants
     (resets.rs);
   - `Training` (*on Adapter*): `training` with `stop_training` for whether its provider may train
     on what the account sends (training.rs);
   - `Skills` (*on Adapter*, skills.rs): `worktree_skills` and `account_skills` (the folders it reads
     them from), `builtin_skills` (the ones its program holds), `skill_mention` (how a prompt runs
     one by name), `skill_uses`, and `skills_dir` (where install.rs puts Codealong's);
   - `Installing` (*on Adapter*): `installs_plugin` (Codealong goes in as a plugin, not a skill
     copy), `install_prompt_hook`, `install_mcp_server`, and `mcp` (the MCP servers its agents
     have, mcp.rs);
   - `Search` (*on Adapter*): search (search.rs), `search_files` and `prose` for records that are
     files of lines, `said` for messages kept in a database; and analytics (turns.rs,
     `[experimental] analytics`), `turn_files` and `turn_step` (what came in to each session and
     who from; by default the files search reads, through `prose`), and `said_once` (what was said,
     each message once where a fork's copies repeat it);
   - `Ledger` (*on Adapter*, ledger.rs): `records_tokens`, then `token_files`, `token_use` and (when
     older records omit the model per line) `token_model` for records that are files of lines,
     `token_uses_since` for calls kept in a database, each call named the same in every record
     that copies it;
   - `Links` (*on Adapter*), its records read as text without parsing: `output_marks` and
     `folder_marks` (a tool's output, and what comes before the folder a command ran in),
     `pr_needles` with `pr_made` and `pr_marks_on` (a PR the session made, for prlinks.rs) and
     `pushed` with `pushes_on` (a branch it pushed to), `artifact_needles` with `artifact_made` (a
     page on the web it made, for artifacts.rs), `same_page` where such a page has more than one
     address, and `matches_author_line` (whether a commit's credit line names it); and in its trait
     already, `child_needles` with `children_in` and `link_children` (sessions of its own that
     another session's agent started by running its command, linked to that session as its
     helpers);
   - `Chrome` (*on Adapter*): `sync_chrome_profile`, `chrome_status`, `setup_chrome`, and
     `browser_events` (the browser calls in its records, for chrometabs.rs);
   - `Pictures`, an adapter's to have or not (`pictures`, none where it can't draw), for session
     emblems (emblems.rs): `draws_on` (`DrawsOn`) with `draw`, one picture from its own image
     generation in a run that keeps no record or is hidden as a side conversation is
     (Antigravity's `agy -p`); `dyn Adapter::draws` and `src/harness.ts` `draws` both derive from
     `pictures` and its `draws_on` via `HARNESS_CAPS`, `DrawsOn::None` where it has none;
   - `MovesAccounts`, an adapter's to have or not (`moves_accounts`), for Move to and a session
     stopped at its account's limit (start.rs, handoff.rs, limits.rs): `move_to`,
     `move_to_background` and `move_to_codealong`, a copy of the conversation going on under
     another of its accounts;
   - `MovesFolders`, an adapter's to have or not (`moves_folders`), for moving a session to another
     folder as itself (start.rs): `move_folder` and `move_folder_background`;
   - `AsksAside`, an adapter's to have or not (`asks_aside`), for questions its agent asks without
     waiting on them (actions/aside.rs, acp_answers.rs): `asked_aside`, `asked_aside_checked`,
     `recognizes_aside_id`, `aside_reply` and `aside_record_path`;
   - `Background`, an adapter's to have or not (`background`), its background service of its own,
     which runs a session with no terminal and keeps a record of each job (start.rs, where
     Background starts a harness without one in its terminal, behind your windows):
     `background_command`, `start_in_background` and `resume_in_background`; and, as its jobs' records
     go, `forget_worktree` as the worktree one held goes (cleanup.rs), and `finished_jobs` for the
     sweep of the rest (job_sweep.rs).
3. A `harness::Reader` in the module, which `Adapter::reader` makes and the engine keeps without
   looking inside: `scan` (every account's sessions afresh, at launch and when config.toml
   changes), `watch` (the folders to watch), `owns` and `apply` (taking in the files that
   change), what the watcher never says (`tick` every ten seconds, `glance` every second or two,
   `processes` once the processes are listed after a tick, `poll` for what's asked off the
   engine's thread; none of them runs a program, as the engine's thread would wait for it:
   processes come in `Look::ps`, open files from `procs::open_files`; one that looks up every
   session's files reads on a thread of its own, taken in by `landed` and, for a rename, waited
   for by `finish`: `antigravity/off_thread.rs`), `archives_changed`, and
   `sessions`, put together in `<harness>/session.rs` using `board::StatusFacts`,
   `board::resolve_status`, and `board::finalize_session` for its status rules (setting status,
   normalized title, and `open_target`), with
   where each came from (`Session::origin`: what it's a fork of, or which session started it)
   when its records say, and `Session::alive_at` for a sign that its turn is alive, or when it's
   next due, which its record's own times don't give (a turn quiet for two hours is stuck:
   `board::apply_stalled_turn`); `cwds` (the folders sessions ran in, for their lanes) and `logs` (records that are files
   of lines, searched for a session's worktrees and PRs). Plan usage that comes with the
   sessions is `Reader::usage`. A database is opened with `harness::open_database`, which reads
   a WAL database its writer has closed.
4. A device whose build is from before the harness can't read a session, account or usage of
   it: one in a feed or an answer would lose it the whole message. So it goes only to a device
   whose hello says it knows it (codealong-peer's `proto::KNOWS`, as `proto::CURSOR`), and
   `peerfeed.rs` (`reads_everywhere`) leaves it out for the others.
5. What's still said harness by harness, and so needs a line for a new one: a new way in of its
   own needs a `Way` in codealong-peer, for what the reply box says (`send::Own::way`); a new
   place a session starts is a `Place` there too; a worktree folder the harness makes for itself
   is known by its path in repos.rs (`callsign`, `origin`, with an `Origin` of its own in
   codealong-peer); its words for an approval (`Adapter::approval_phrase`), mirrored in
   `src/lanes.ts`; and the UI bits that aren't in `HARNESS_CAPS` (`HARNESS_WORD`, `HARNESS_APP`,
   `ACCOUNT_HARNESSES`, `MOVES_ACCOUNTS`, `MOVES_FOLDERS`, `FRESH_SIDES`, `EDITS`,
   `TAKES_BETWEEN_STEPS`, `NAME_KEPT`, `renames`, and `draws` in `src/harness.ts` are all derived
   from `src/wire/harness.ts` via `CODEALONG_WRITE_FIXTURES=1 scripts/cargo.sh test --lib
   wiretypes`, with expectations pinned in `src/harness.test.ts`): any
   special held-message tooltips (`SENDS_HELD_NOW`, `TAKES_ALL_OUT`) in `src/harness.ts`, which
   sessions take `/fork` and `/side` in `src/slash.ts`, a new account's defaults and help in
   `src/ui/AccountsSection.tsx`, and the reply box's words in `src/ui/SessionReply.tsx`.
