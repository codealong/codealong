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
2. A module with a struct implementing `harness::Adapter`, listed in `harness::ADAPTERS`. It must
   say `harness`, `spec` (its folder, the variable that moves it and its command, which is how
   detect.rs finds its accounts), `records`, `targets` (the ways to open a session) and `reader`;
   everything else defaults to saying it can't. What it can answer, by what asks:
   - a session's panel: `conversation`, `conversation_after` and `conversation_at` (`transcript.rs`
     pages a file of JSON lines given a line parser; `conversation_at` reads files for serving local
     Markdown/image links), `writing` (a reply the harness hands over as it's written,
     ahead of its record), `pending`, `answer`, `deny_saying`, `answer_questions`, `open_calls`,
     and `allow_for_review` (what an automatic review's session waits on that Codealong allows a
     reviewer itself, a web search);
   - opening: `targets`, `open` for a way of its own, `app` for its app's name (`app_label` where
     the UI's app label differs from `app`), and `app_bundle`
     for the app a way lands in (so it can be brought forward); the engine does `focus`,
     `resume` (`resume_typed`, `Session::resume_command` unless the harness types another) and
     `attach` for every harness;
   - sending (send.rs): `routes`, best first: typing into its terminal and resuming it in a new
     one (`resume` for what that types) are send.rs's, and a way in of its own (its service, a
     socket, its app) is a type in its module that implements `send::Own` and sends by it, told
     whose the message is and whether it goes in now (`send::Delivery`); `typed_attachments`,
     `clears_before_typing`, `takes_messages`, `takes_between_steps` (whether a running turn takes
     in held messages after its current step rather than after the turn), and for Send now `steers`
     and `sends_now_with`
     (the keys typed in place of Return); for a command of yours led by `!` (⌥⏎ in a window's
     box), `typed_shell_commands` where its terminal's box runs one, or `Own::runs_shell_commands`
     on a way of its own that does (`Delivery::shell_command`);
   - acting on it: `fork`, `fork_background`, `supports_edit_from` with `fork_from` (a copy from
     before a prompt of yours, Edit from here), `moves_accounts` with `move_to` and
     `move_to_background` (to another of its accounts), `supports_move_folder` with `move_folder`
     and `move_folder_background` (to another folder, as itself), `side` and `supports_fresh_side`
     with `fresh_side` (a throwaway conversation of a session's, or one of its own about a PR),
     `stop`, `wakes_at`
     (a wakeup it scheduled in its own process, which `codealong hygiene` keeps it for),
     `exit_command` (an exit that cleans up the worktree it made, with
     `Session::own_worktree`; `exit_keep` where it asks whether to keep it first, which Mark as
     done answers Keep before removing the worktree itself), `rename_support` and `name_kept` with
     `rename`,
     `interrupts` and `interrupt`, `archive`, `deletes` and `delete` (permanent deletion of a
     session's records on this Mac), `skips_permission_prompts`, `runs_its_commands`,
     `session_var` (the variable its commands are given the session's ID in);
   - switching a running session: `model_command` and `effort_command` (typed into its terminal),
     `switches_mid_turn` (whether those take effect mid-turn rather than waiting for the turn),
     `mode_picker` (the modes Shift+Tab steps through) and `press_in_job` (keys pressed in a
     background job's terminal UI, which has no tab to press them in);
   - what it left running in the background (`Session::tasks`, which its reader fills): `task_output`
     (the last of what one printed; by default the file `BackgroundTask::output` names), and
     `stop_task`, which by default ends the shell running it, found by `shell_script` (what a
     shell of its runs, by its command line) and `session_var`;
   - the Schedules view (schedules/harnesses.rs): `own_schedules`, the schedules the harness
     keeps itself (a loop in a session's process, its app's automations), and `open_link` for a
     link one of them gives;
   - pictures (emblems.rs): `draws_on` (`DrawsOn`) with `draw`, one picture from its own image
     generation in a run that keeps no record or is hidden as a side conversation is
     (Antigravity's `agy -p`), `DrawsOn::None` where its picture can't be read; `dyn Adapter::draws`
     and `src/harness.ts` `draws` both derive from `draws_on` via `HARNESS_CAPS`;
   - starting (start.rs): `places`, `start_in_terminal`, `runs_in_background` with
     `background_command` and `start_in_background`, `app_link` and `start_in_app`, `models`,
     `takes_model`, `offers_model`, `efforts`, `default_model`, `makes_worktrees`, `isolates`,
     `setup_worktree`, `teardown`, `before_start`, `app_projects`;
   - `background_jobs`, where it runs them in a service of its own that keeps their records
     (`BackgroundJobs`): `forget_worktree` as the worktree one held goes (cleanup.rs), and
     `finished_jobs` for the sweep of the rest (job_sweep.rs);
   - search (search.rs): `search_files` and `prose` for records that are files of lines, `said`
     for messages kept in a database;
   - the token ledger (ledger.rs): `records_tokens`, then `token_files`, `token_use` and (when
     older records omit the model per line) `token_model` for records that are files of lines,
     `token_uses_since` for calls kept in a database, each call
     named the same in every record that copies it;
   - analytics (turns.rs, `[experimental] analytics`): `turn_files` and `turn_step` (what came in
     to each session and who from; by default the files search reads, through `prose`), and
     `said_once` (what was said, each message once where a fork's copies repeat it);
   - skills (skills.rs): `worktree_skills` and `account_skills` (the folders it reads them
     from), `builtin_skills` (the ones its program holds), `skill_mention` (how a prompt runs one
     by name) and `skill_uses`;
   - its accounts: `is_account` (`false` for an auto-discovered integration outside `[[accounts]]`,
     like Aside), `installed`, `signed_in`, `local_sign_in`, `verify_sign_in` (signin.rs),
     `sign_in_command`, `folder_use`, `skills_dir`,
     `copies_settings` with `copy_settings` (what a new account takes from another's folder),
     `installs_plugin` (Codealong goes in as a plugin, not a skill copy), `acp` (its Agent
     Client Protocol adapter, an `Acp` of its own: `launch`, `steers_mid_turn`, and what differs
     about it),
     `session_cwds` (first run's projects), `chats` (the folder of sessions it starts without a
     folder of yours, which get one lane), `no_limits`, `polls_usage` with `read_usage` for
     usage asked from somewhere slow, `training` with `stop_training` for whether its
     provider may train on what the account sends (training.rs), and `resets` with `use_reset`
     for the limit resets its provider grants (resets.rs);
   - the engine: `scratch_owner` (the session a scratch folder of its own is for, whose worktrees
     show it), `databases` (the ones in WAL mode, whose `-wal` the watcher keeps), and, for its
     records read as text without parsing, `output_marks` and `folder_marks` (a tool's output,
     and what comes before the folder a command ran in) and `pr_needles` with `pr_made` (a PR
     the session made, for prlinks.rs) and `pushed` (a branch it pushed to), and
     `artifact_needles` with `artifact_made` (a page on the web it made, for artifacts.rs), and
     `same_page` where such a page has more than one address.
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
   codealong-peer); `board::session_headline`'s words for an approval, mirrored in
   `src/lanes.ts`; and the UI bits that aren't in `HARNESS_CAPS` (`HARNESS_WORD`, `HARNESS_APP`,
   `ACCOUNT_HARNESSES`, `MOVES_ACCOUNTS`, `MOVES_FOLDERS`, `FRESH_SIDES`, `EDITS`,
   `TAKES_BETWEEN_STEPS`, `NAME_KEPT`, `renames`, and `draws` in `src/harness.ts` are all derived
   from `src/wire/harness.ts` via `CODEALONG_WRITE_FIXTURES=1 scripts/cargo.sh test --lib
   wiretypes`, with expectations pinned in `src/harness.test.ts`): any
   special held-message tooltips (`SENDS_HELD_NOW`, `TAKES_ALL_OUT`) in `src/harness.ts`, which
   sessions take `/fork` and `/side` in `src/slash.ts`, a new account's defaults and help in
   `src/ui/AccountsSection.tsx`, and the reply box's words in `src/ui/SessionReply.tsx`.
