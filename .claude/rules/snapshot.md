---
paths:
  - "src-tauri/crates/engine/src/snapshot.rs"
---

# `--snapshot`: the engine without a window

`codealong --snapshot …` checks behavior without a window (snapshot.rs). With no mode it reads
everything once and prints the board; a mode prints one thing the app shows, or does one thing
it does, over a board read once. `"$(scripts/engine.sh)" --snapshot …` runs your checkout's
engine; the `codealong` on your PATH is the running app's build.

Every mode is a line of snapshot.rs `MODES` and a line here, with its arguments as `MODES` has
them: a test holds the two together (`every_mode_has_its_line_in_the_notes`), so a new mode or a
changed argument is written here in the same change.

- A session's modes are the app's own actions over a board read once (actions.rs), asked as
  another device asks them, so each does what a window's does and none claims to be you at a
  window.
- The ones marked **Real** act for real: a message is sent, a session ends, usage is spent. Real
  sessions are fine to test with; what reaches other people isn't (don't approve or merge PRs to
  test).
- Claude usage is read only with `--usage`, and its endpoint rate-limits: don't loop it.
- A line too short for its mode prints the mode's usage and exits 2, and a mode that fails says
  why and exits 1. Most modes don't look at words after the ones they take, so a mistyped
  option is passed over rather than refused: check an option's spelling before running a real
  mode. `--use-reset` and `--remove-worktree` do refuse what they don't know, anywhere on the
  line.
- A line names one mode. Two on it is a usage error (exit 2) and neither runs; a mode whose
  own option is another mode's flag (`--done … --stop`) is the one exception, listed in
  snapshot.rs `OWN_OPTIONS`.

## The board

- `--snapshot [--table] [--no-github] [--usage]`: one pass over everything, printed as JSON, or
  as a table with `--table`. GitHub is asked unless `--no-github` says not to.
- `--snapshot --bar [--no-github]`: the floating bar's feed.
- `--snapshot --checkout [state]`: the original build checkout when known. With `state`, the
  source digest scripts/engine.sh gave this preview binary at build time, empty for other builds.
- `--snapshot --improve`: where Improve Codealong starts (improve.rs), without the pictures.
- `--snapshot --fixture [name | bar | accounts | found | setup | config | start-options | skills [folder…] | editor-icons | shell-commands | transcript <session key> [--before <cursor>] | pending <session key>]`:
  a made-up Mac's board in place of this one's (fixture.rs: three projects under `/Users/me`,
  sessions in every state, PRs, todos, usage), or with a mode's name what that mode prints for
  it. The same on every Mac, with its times counted back from now: what `scripts/checks.sh
  --fixture` and `PREVIEW_FIXTURE=1 scripts/preview.sh` render. Its sessions' keys read as
  what they are (`claude:claude:checkout-approval`). A debug build's only; runs as if on macOS
  (`os::AsIf`) so Linux CI runners can build and snapshot it too.
  `name` prints `the made-up Mac` and nothing else: an engine from before it had one printed
  this Mac's board for `--fixture`, so `scripts/preview.sh` asks for the name first.

## Accounts and settings

- `--snapshot --accounts`: the configured accounts, each with whether it's signed in.
- `--snapshot --found`: accounts on this Mac that config.toml doesn't list.
- `--snapshot --config`: the settings and config.toml, as Settings gets them.
- `--snapshot --setup`: what the setup wizard offers (setup.rs).
- `--snapshot --training`: whether each account's provider may train on it and how its local
  privacy settings stand against `[privacy] level` (and any boundary override) (training.rs).
- `--snapshot --training-off <account>`: turns training off for the account at its provider, as
  the usage bar's flag does, and prints where it stands after. **Real.**
- `--snapshot --privacy-fix <account>`: fixes every fixable privacy setting required by the
  account's effective privacy level (cloud training and local harness settings) and prints where
  it stands after. **Real.**
- `--snapshot --resets`: the limit resets each account holds, read live (resets.rs).
- `--snapshot --use-reset <account> [credit id]`: uses one of the account's limit resets, the one
  named or else the first to expire, as the usage bar's card does. **Real:** it spends the reset,
  so anything else on the line (a `--dry-run`, say, which nothing here reads) is a usage error
  rather than a reset spent.
- `--snapshot --cli-versions`: each account's command line, its version and the newest there is,
  read now (cliversion.rs).
- `--snapshot --cli-update <account>`: brings the account's command line up to date, as Update on
  the usage bar's card does, and prints how that went. **Real.**
- `--snapshot --mcp`: each account's MCP servers and connectors (mcp.rs).
- `--snapshot --skills [folder…]`: the skills a session in each folder could be asked to run by
  name, and each account's own, as the `/` lists get them.
- `--snapshot --editor-icons`: the installed editors' app icons, as the Open in menus get them.
- `--snapshot --shell-commands`: what a new terminal's shell takes as a command's first word, as
  a conversation's code blocks get it for Run.

## Opening things

- `--snapshot --open <lane id> <target id>`: opens a target the way a click does. **Real:** the
  editor, terminal or page opens.
- `--snapshot --link <url>`: where a click on a web link in a conversation would open it, without
  opening it (a worktree's app opens in its preview's Chrome profile).

## Pull requests

- `--snapshot --pr <owner/name> <number>`: a PR's detail, as the PR panel gets it.
- `--snapshot --pr-card <owner/name> <number>`: a PR the board doesn't list, as a link to it gets
  it on hover.
- `--snapshot --merge-box <owner/name> <number>`: what a PR's merge box offers you. It only
  reads: what the box does is GitHub's, on the PR.
- `--snapshot --review-plan <owner/name> <number> [--usage]`: what an automatic review of it
  would do (autoreview.rs `plan`), without doing it. With `--usage`, a kept reviewer on an
  account at its limit is passed over as the server would.
- `--snapshot --pr-draft <owner/name> <number>`: your draft review of a PR with its comments, and
  an agent's review of yours you submitted, as its Review tab gets them.
- `--snapshot --pr-since <owner/name> <commit> <commit>`: what changed between two commits, as
  Changes shows it since your last review.
- `--snapshot --pr-side <owner/name> <number> <account> <question> [a follow-up…] [--model <model>] [--effort <level>]`:
  asks about a PR the board lists on an account, as Ask in its card's box does, and prints the
  questions with their answers. **Real:** it spends usage.

## The quick panel and decision models

`--decider <name>` names a decision model to ask instead (decisions.rs `named`, `trying`): one of
the `[[decisions.models]]` by name, or any provider's as `<provider>:<model>`
(`openai:gpt-6-luna`), which needn't be in config.toml. It stands in for `[decisions] default`
only, without fallbacks: what a project or boundary chose, a model or none, still binds, so
its words reach the model only where they chose it, and a prompt they keep from it isn't asked.

- `--snapshot --route <text> [--project <name>] [--decider <name>]`: what the project's decision
  model suggests in the quick panel for it, or with `--decider` that model, whatever `[decisions]
  quick_panel` says. Your other machines' sessions are offered as the running server has them
  (none without one), as `--routes --decider` replays them. **Real:** it asks the provider, a request that's paid for; it needs the key,
  and without `--decider` `[decisions] quick_panel` on.
- `--snapshot --routes [days] [--decider <name>] [--most <n>]`: how often what you did there was
  Jev's first suggestion, over the last days (7 unless given), with the times it wasn't
  (routelog.rs). With `--decider`, the latest `most` (20 unless given) are asked again of that
  model on today's board and its likeliest set beside what you did, with how long each took
  (`routelog::replay`); one typed in a project that chose another model is passed over, said as
  failed.
  **Real** then: a paid request each.
- `--snapshot --auto-snooze [how many] [--decider <name>]`: what auto-snooze picks for the newest
  active sessions on this Mac (15 unless given), and with `--decider` asks that decision model
  live for `snooze_for` and `waits_until` (`autosnooze::for_session`, `insights::SNOOZE_FOR`).
  That request is the turn's whole read, so each row has it too (`read`, `answers`, `ms`,
  `error`): two models' runs side by side compare every question a read asks. A session that
  model wasn't asked of, or gave no answer about, has no read there, never the board's own.
  **Real** with `--decider`: a paid request each.
- `--snapshot --jev-usage [days]`: what Settings › Decisions says decision models' requests used
  each of the last days (30 unless given), by feature and by model, from the app's ledger.

## A session, read

- `--snapshot --transcript <session key> [--before <cursor>]`: a page of a session's
  conversation, as its panel gets it.
- `--snapshot --pending <session key>`: what it waits on you to allow, as its panel shows it.
- `--snapshot --tab-picture <session key> <file>`: a session's terminal tab, as Improve Codealong
  pictures it, written to the file. **Real** as far as the file goes: it's written over
  whatever is there. macOS lets the process that runs this picture another app's window only
  with the Screen Recording permission of the app it runs in.

## A session, acted on

All **Real**.

- `--snapshot --answer <session key> <id> <allow|deny|always> [answers to its questions, as JSON]`:
  answers what it waits on, as the panel's buttons do. It answers in its own process as a linked
  device does, and isn't held to the command's deny-only (actions.rs `deny_only`) nor to the
  server's own windows (calls.rs `session_answer`), on purpose: it's how an agent answers an
  approval on a real session when testing (CLAUDE.md, *Testing against real data*). It can't
  reach a request the server holds for the plugin's hook (an `ask-` id), which it's told is gone.
- `--snapshot --send <session key> <text> [--now]`: sends it a message, as another device does;
  `--now` sends it into the turn it's taking, as Send now does.
- `--snapshot --tell <session key> <text>`: sends it what Codealong sends by itself, as a PR's
  news or a review handed back goes (send.rs `tell`).
- `--snapshot --steer <session key> <queued message id>`: sends a queued message into the running
  turn.
- `--snapshot --unqueue <session key> <queued message id>`: takes one out of the queue.
- `--snapshot --rename <session key> <name>`: names it where its harness keeps names, as Rename…
  in its menu does.
- `--snapshot --stop <session key>`: stops the turn it's taking, as its Stop does.
- `--snapshot --done <session key> [--stop] [--end-helpers]`: ends it as Mark as done does;
  `--stop` ends work under way too, as Mark as done pressed again does, and `--end-helpers` ends
  each helper under it whose work isn't over, as the dialog's choice does. The seen mark and
  Codealong's own archive are the app engine's to keep, so nothing here keeps them; a harness
  with an archive of its own (Codex) still archives the thread.
- `--snapshot --fork <session key> [prompt] [--from <cursor>]`: forks it into the background, as
  `/fork` in its box does; `--from` copies it up to just before that prompt of yours and goes on
  from `prompt` in its place, as editing the prompt does. A copy to remove after.
- `--snapshot --move <session key> <account | worktree folder>`: moves or hands off a session to
  another account (same harness or cross-provider), or to a worktree, as Move to in its menu does.
- `--snapshot --handoff-plan <session key> <account> [prompt] [--model <model>] [--effort <level>] [--place <terminal|background|claude-app|codex-app|codealong>] [--keep]`:
  what moving or handing off that session to `account` would do (native move vs. tiered handoff
  packet, transcript stats, prompt, launch plan), without launching or changing anything.
- `--snapshot --resume <session key> <terminal|background|claude-app|codex-app|codealong> [prompt] [--model <model>] [--effort <level>] [--mode <mode id>]`:
  goes on with a session that isn't running, there, as its box and Resume in do.
- `--snapshot --switch-model <session key> <model>`: switches a running session's model, or a
  Codex app thread's for its next turn, as its box does.
- `--snapshot --switch-effort <session key> <level>`: the same for its effort.
- `--snapshot --switch-mode <session key> <mode id>`: switches it to one of the modes it offers
  (`Session::modes`), as its mode chip does: in a terminal, by Shift+Tab pressed there (cycle.rs).
- `--snapshot --side <session key> <question> [a follow-up…]`: asks a throwaway copy of it, as
  `/side` in its box does, and prints the questions with their answers. It spends usage.
- `--snapshot --remove-worktree <worktree folder> [--dry-run]`: removes a worktree only where
  nothing in it would be lost, as Clean up worktree does; `--dry-run` says whether it can go and
  what would run. Anything else after the folder is a usage error, not a removal.
- `--snapshot --cpu [seconds]`: what each session and the rest of the machine uses of the CPU
  (cpu.rs), from two looks at the processes that many seconds apart (ten by default, 55 at most).
- `--snapshot --sweep`: the `worktrees` Mark as done left to remove later (`done-worktrees.json`)
  and every account's finished background `jobs`, and what the server's sweeps would do with each
  now: `goes`, `until` a time, `stays` while something holds, or `forget` (a worktree alone), with
  why (worktree_sweep.rs, job_sweep.rs). It says `goes` of every job that's due, however many the
  server takes at a look. Removes none.

- `--snapshot --retention [days]`: each account's conversations that `[sessions]
  keep_conversations` would delete now, or the days given for every account: `goes` with their
  `bytes`, `stays`, and `how` (`itself`, `asked` or `never`: retention.rs). Deletes none.

## Starting a session

Starting is checked without starting one.

- `--snapshot --start-options`: where each account can start a session.
- `--snapshot --start-plan <folder> <account> <terminal|background|claude-app|codex-app|codealong> [prompt] [--model <model>] [--effort <level>] [--worktree]`:
  what a start would run, without starting: where it would go now, whether Codealong would create a
  worktree (`createWorktree`), and for a terminal whether it would run in tmux (`start::plan_now`).
  `codealong` is a session Codealong runs itself.

## Terminals, hibernating and hearing

- `--snapshot --stale-terminals [how long unused: 90m, 24h, 3d, 1w]`: the tabs Close stale
  terminals would list, unused that long (a day unless given), closing none.
- `--snapshot --hibernate [how long idle: 30m, 2h, 1d]`: the sessions that would hibernate now
  and why the rest stay, after `[sessions] hibernate_after` (two hours while that's off) or the
  time given, closing none.
- `--snapshot --hearing`: what this Mac hears with, and the apps that record or play now
  (ear.rs), asking the person for nothing.
- `--snapshot --transcribe <sound file> [locale]`: a recording's words as a listening would write
  them to its transcript, the file in place of the microphone.
- `--snapshot --call-plan <session key | bot | queue[:<project>]>`: who a talk would be with, on whose
  voice, and what that voice would be told before anything is said (call.rs `rehearse`), calling nobody.
- `--snapshot --talk-plan <row, from 1> <something you'd say>… [--made-up]`: what each thing said on a
  talk with your queue, on that row (0 for none yet), would come to (call/queue.rs `rehearse`), doing
  none of it. It asks the decision model. `--made-up` has it on the made-up Mac's queue.
- `--snapshot --listen-plan [what you'd type] [--in <worktree folder>]`: what Listen now would
  start for a meeting that's in no calendar (meetings.rs `plan`), hearing nothing.

## Schedules

- `--snapshot --schedules`: the schedules as their view lists them, with when each runs next and
  its latest runs.
- `--snapshot --harness-schedules`: the ones the harnesses keep themselves
  (schedules/harnesses.rs).
- `--snapshot --bot-conversation <bot> [--last <n>]`: a bot's conversation as its log has it
  (`bots/voice.rs`: what you wrote, its replies and posts, notes of the turns you didn't start,
  where another session took over), the last `n` entries, with its status line. Reads only.
- `--snapshot --bot-draft <what it should take care of> [--account <account or group>] [--answer-to <question> <answer>] [--made-up]`:
  the bot New bot's *Fill in the rest* works out from those words (`bots/draft.rs`), as JSON, for a
  bot on that account (Auto without one), and with your answer to a question it asked before. It
  makes nothing, but **runs for real**: a turn on that account's usage. `--made-up` has it go by the
  made-up Mac's projects, which saves reading this one's board.
- `--snapshot --schedule-plan <schedule>`: what a run would start or send now, as Run now would,
  without doing it. For a schedule on spare usage, also what `--spare-plan` says of it.
- `--snapshot --spare-plan <account | routing group | auto> [percent left] [how long before the reset]`:
  what a schedule on spare usage on it would do now (30% and 8h unless said), with no schedule
  made: each account it watches, in time now or why not, and the run that would go. Reads usage
  as the sessions read have it (Codex's) and as the server last kept the rest (usage.json, under
  an hour old), never an account's endpoint.
- `--snapshot --schedule-check <schedule>`: runs its watch's command (or its check before each
  run) once and says what's new, noting nothing. **Real** as far as that command is: it runs
  in your login shell, and does whatever it does.
- `--snapshot --schedule-times <time, as a schedule writes it>`: a time as a schedule reads it.
- `--snapshot --schedule-run <schedule>`: runs it as Run now does, and notes the run. **Real:** a
  session starts, one is sent to, or its command runs.

## Analytics

Both read this Mac's records afresh into a ledger of the check's own: a temporary file, or the
one `--into` names, to keep and read on from. **Real** with `--into`: that file is written, so
name one of your own, never the app's ledger.

- `--snapshot --tokens [days] [--account <name>] [--session <key>] [--into <ledger file>]`: the
  Analytics window's report for the last days (30 unless given); `--session` prints that
  session's instead.
- `--snapshot --analytics [days] [--account <name>] [--into <ledger file>]`: Analytics' Your part
  and Sessions.
- `--snapshot --stance [how many] --into <ledger file> [--decider <name>]`: reads the newest
  prompts that wait on a read in such a ledger (10 unless given) and prints each with what the
  decision model that may read its session made of it, or `--decider`'s (see *The quick panel and
  decision models*). **Real:** it asks the provider, and keeps each read in that ledger.
- `--snapshot --archive-plan [--project <name>]`: dry-run preview of per-project transcript
  archiving (`transcript_archive/`) on the current board, without writing to any target or local
  ledger.
