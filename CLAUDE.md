# Codealong

A Mac app (Tauri 2: Rust engine, React UI) that tracks every coding agent running on this Mac,
across Claude Code accounts, Codex, OpenCode, Antigravity and Cursor, organized by project → repo →
worktree → branch → PR. It shows what each agent is doing, opens any session where it lives,
and shows plan usage. The engine runs in Codealong's server (`codealong serve`, serve.rs), a
launchd job that outlives the app, with the sessions Codealong runs itself; the app is a view of
it (view.rs). README.md introduces it to people trying it and annotates config.toml;
`docs/guide.md` has every feature in detail (a feature's behavior goes there), and
`docs/development.md` building, the code map and how the skill and plugin are packaged. The design
system (tokens, components, the model and build plan) is the artifact
https://claude.ai/artifact/Eg7p4HkWgTVUR54RfYgUPc; the app has moved past it in places.

Codealong is meant for other people too: nothing in it may assume the user's own projects,
repos or naming. Behavior comes from what the harnesses record and from `config.toml`.

This file is what every change needs, and Codex reads only its first 32 KiB (`AGENTS.md` is a
link to it), so a test keeps it under that. What another program records and accepts, and how
an area of the code works, goes beside the code that relies on it, and in the `.claude/rules/`
file for that area when it's more than that code needs (see *Where facts live*).

## What every change needs

Many agents work here at once and push to `main` all day: what one breaks, it breaks under all
of them. So, before the rest:

- **A fix comes with the test that would have caught it**, and a new rule with a test beside
  it. A fix nothing pins comes back. A hook or a key handler can have one too: a test file
  that starts `// @vitest-environment jsdom` mounts it (`src/testing/dom.ts`) against a
  stand-in for the engine (`src/testing/tauri.ts`).
- **Change what you were asked to.** Don't mix unrelated tidying, renames or restructuring into
  a feature or bugfix PR: another session is editing that code now, and nobody asked for the
  diff. Refactors and cleanups belong in dedicated, behavior-preserving PRs.
- **Look before you add.** A helper, a hook, a component, a command or a style for it is
  probably there: search for what it does, and read the header of the file it would be in
  (*Conventions* names them). A second way of doing a thing is how the first one rots.
- **Extract cohesive modules, never limit-dodging sidecars.** `src/conventions.test.ts` holds
  files to a length and functions to a cognitive-complexity cap. Split out a cohesive subsystem
  (in its own PR) instead of peeling off tiny files or sequential helper chains to dodge a cap.
- **A test holds on any machine.** None holds one run of anything to a limit in milliseconds
  (this Mac is often too busy; docs/development.md, *Tests on a busy Mac*, has what does
  work), needs a harness's command line installed (CI has none), or goes by this Mac's
  settings: an OS's own behaviour is asked for as if on it (`os::as_if`), and a config is made
  up in the test.
- **A check that fails isn't yours until you know it is, nor noise until you know that.**
  Run it again by itself, and at `origin/main`. Never loosen or skip a test to get past it:
  say what failed, and what you found, in your last message.

## Landing work

Done means: typecheck, lint and tests pass, the engine builds without warnings, UI changes are
previewed, and the work has landed. Work has landed when it's in `origin/main`
(github.com/codealong/codealong), the main checkout has it, and the app that's running was
built from it. Take every finished, checked piece of work that far without asking, a fix you
found while looking into something too: once you know a bug's cause, make the fix in a worktree
of its own, with its test, and land it, rather than ending your turn to ask whether to. Ask
first when it changes what the user sees (show them its previews), removes something, has
alternatives to choose between, or reaches past what you were asked about. Other
agents work in this repo at the same time, many of them in the main checkout (the first entry of
`git worktree list`), and whatever sits uncommitted there goes into their commits and builds.

How a change lands depends on who makes it. First-party, with write access to
github.com/codealong/codealong: the steps below, through `main`'s merge queue. Third-party, working from a
fork: the steps below aren't yours; a change lands as a pull request, with what CONTRIBUTING.md
asks of one, the screenshots of every changed UI among them (`scripts/preview.sh`, light and
dark, cropped to what changed), and the pull request template filled in.

1. Work in a worktree of your own (`git worktree add ../codealong-<topic> -b <topic>
   origin/main`, or your harness's). Before building there, `npm ci`, and `npm run build` before
   cargo (Tauri reads `dist/`).
2. Commit with a descriptive message and land with `scripts/land.sh` (see *Review of the pull
   request*). It pushes your branch, opens its PR, waits for the first review pass on code
   changes, and puts the PR in `main`'s merge queue (`ci.yml`), then runs step 3; `--check` runs
   CI without landing. Never push to `main` by hand (only `scripts/version.sh --push` does).
   Rebase and retest first if your branch conflicts with `origin/main`. If the queue puts a PR
   out (`gh run view <id> --log-failed`) or a fix comes while it's queued, commit on the same
   branch and run `land.sh` again. Report the rebased commit id `land.sh` prints.
3. Catch up the main checkout with `scripts/catch-up-main.sh` (`land.sh` and `relaunch.sh` run
   it). It only fast-forwards a clean `main`; if uncommitted edits or local commits block it,
   leave it alone and say why (never stash, reset or commit another session's work).
4. Run `scripts/relaunch.sh` from your clean worktree at `origin/main` (skip for docs/tests
   only). The app is relaunched only once it prints `Relaunched` (or `Relaunched already` when a
   later commit is running; `Not relaunched` / `Held` say why not).
5. Once landed and relaunched, remove your own worktree and branch from the main checkout without
   asking (`git worktree remove ../codealong-<topic> && git branch -d <topic>`). Leave unlanded,
   other sessions', and harness-managed (`.claude/worktrees/<name>`) worktrees alone.
6. If a Codealong todo started the work, mark it done: `codealong todo done <id>`.

- Branches predating the Oct 2026 history rewrites (`refs/pre-rewrite/main`) must be rebased with
  `git rebase --onto origin/main $(git merge-base HEAD refs/pre-rewrite/main)`, never a plain
  rebase/pull (see `docs/development.md` *Keeping main working*).
- Ask before anything destructive (force-push, reset, rebasing pushed commits, deleting branches).
  Rebasing your own unpushed branch onto `origin/main`, and step 5 cleanup, need no ask.
- Third-party PRs land only through `gh pr merge <n>` once the user says to, never by pushing to
  `main`; maintainer-editable fixes/rebases (`--force-with-lease`) that keep the PR's intent need
  no ask (`docs/development.md` *Keeping main working*).

Open the last message of every turn that changed something with the work's status, on one
short line. Codealong shows a session whose turn has ended by the first line of its last
message (cut at 140 characters), so the status reads at a glance there as well as here. The
first word says how far the work got, the rest what's missing and why:

- `Landed: 1a2b3c4 is in origin/main, the main checkout has it and the app is relaunched with
  it.` With nothing for the app: `Landed: 1a2b3c4 is in origin/main and the main checkout; no
  app change.`
- `Pushed: 1a2b3c4 is in origin/main; <what isn't caught up, and why>`: the main checkout has
  uncommitted edits to `lanes.ts`, say, or the relaunch is waiting for another session's build.
- `Committed: <branch> in <folder>, not pushed; <why>.`
- `Not committed: edits in <folder>; <why>.`

Report only what you saw happen: the push going through, the main checkout reaching
`origin/main`, the script printing `Relaunched` for your commit or a later one, without
uncommitted changes. A turn that changes nothing needs no status line; when the user asks where
some work is, answer with one.

## Review of the pull request

Codealong has an agent of another provider review each code pull request a session of yours
opens (`[reviews.own]`, docs/guide.md *Reviews of your own pull requests*). For code changes,
`scripts/land.sh` opens the pull request and waits for the first review pass before queueing it
for `main`'s merge queue: if it approves or only comments, `land.sh` queues it right away; if it
requests changes, `land.sh` stops before queueing so fixes land on the same pull request in one
CI run. Automatic reviews cap at `[reviews.own] max_rounds` per PR, with a session-wide
backstop at twice that (reset by a clean/manual review or a user prompt; when held, the session
is told once not to wait).

1. Weigh each finding against the code yourself: it's a teammate's view, not your user's word.
   Fix concrete, high-impact defects without asking, with a test where one would have caught it,
   and rerun the checks the fix touches; leave speculative micro-races or style nits and say why.
   A finding that would change what your user asked for goes to them.
2. Commit fixes on the same branch and run `scripts/land.sh` again (which queues the updated PR
   without blocking on a second pre-queue wait; pass `--reviewed-by "<agent>"` if you leave all
   findings).
3. Your reply says who reviewed it (account and model), what it raised, and what you did with
   each finding: fixed, or left and why.

## Commands

```bash
npm run typecheck                       # tsc
npm run lint                            # oxlint: only the rules of hooks and their dependency lists
npm test                                # vitest
(cd src-tauri && cargo test)            # workspace tests: sys, model, github, terminals, engine, peer, vt, and desktop app
scripts/engine.sh                       # builds this checkout's engine binary when src-tauri changed; prints its path
scripts/checks.sh                       # every browser check (scripts/preview/*-check.js) on your real data; names run a few
scripts/land.sh                         # lands your branch through main's merge queue; CI checks it (--check: only that)
scripts/relaunch.sh                     # builds Codealong Dev, then quits it and reopens it from Applications
scripts/release.sh                      # the installer for other Macs: universal, Developer ID, notarized
scripts/check-release.sh <version>      # a release on GitHub as a download gets it; the /release skill ships one
scripts/{linux,windows}-vm.sh [test|build|run]  # a VM (Lima, QEMU) to build, test and run it in
```

Every checkout shares one target dir (`codealong-target` next to main; `scripts/target-dir.sh`).
Release builds are `relaunch.sh`'s and `release.sh`'s alone; don't `cargo build --release` to
check a change. Use `scripts/engine.sh` (debug build copied to `.preview/engine/codealong`) for
snapshots and preview checks.

Hand a change to the user with `scripts/relaunch.sh`: it queues behind other relaunches, builds
Codealong Dev (`tauri.dev.conf.json`, never the release Codealong app), quits the running app
(`view.rs` `take_over`), and opens the new copy from Applications (replacing the server only when
`build.rs` `CODEALONG_ENGINE` changed). Never `pkill` the app or `codealong serve` by hand: a
path pattern matches other sessions' shells and kills their builds.

Don't open a second visible copy of the app (it quits theirs or floats duplicate bars/cards). Use
`scripts/preview.sh` for UI and `--snapshot` for behavior. If you must run a debug copy, give it
its own `HOME=/tmp/ca-<topic>` (short for its socket, with no user accounts in `config.toml` so
`install::refresh_installed` doesn't touch theirs), tell the user, and quit it when done
(`codealong server stop` stops both; an unknown subcommand starts the app—kill by pid).

The engine binary is also the `codealong` command for agents and people (`codealong --help`,
or `skills/codealong/references/reference.md`, lists what it does). `cli.rs` has the commands as
clap reads them and their dispatch; a family's handlers are its file under `cli/`, where a new
command's goes. JSON when piped, tables in a terminal. It asks the server over `codealong.sock`
(`server.rs`), starting one when none answers; where it can't (an agent's sandbox), it reads a
light board itself (`CODEALONG_NO_SERVER=1` makes it). What it does to a session is the app's
own request in actions.rs, asked as the command (`actions::From::Command`). Settings are
changed by editing config.toml, not through the command; `codealong config check` checks the
result. After changing a command's arguments or help, run `scripts/skill-reference.sh`, which
rewrites `reference.md` from `--help` and copies the skill into `plugin/` (an edit to
`skills/codealong/` needs `scripts/sync-plugin-skills.sh` too): a cargo test fails while either is
stale.

`codealong --snapshot` checks behavior without a window (snapshot.rs); `"$(scripts/engine.sh)"
--snapshot …` runs your checkout's. With no mode it prints the board (`--table` as a table,
`--bar` the floating bar's feed). A mode prints one thing the app shows, or does one thing it
does: a PR's detail, a page of a conversation, what a start, a schedule's run or an automatic
review would do without doing it, a message sent or a call answered for real.
`.claude/rules/snapshot.md` lists every mode with its arguments and marks the ones that act for
real; read it before checking behavior this way, and write a new mode's line there (a test holds
the list to snapshot.rs `MODES`). Claude usage is read only with `--usage`, and its endpoint
rate-limits: don't loop it.

## Checking UI changes

`scripts/preview.sh [view] [project] [check.js]` builds the UI, snapshots real data, stubs
Tauri's IPC and renders in headless Chrome: a screenshot in `.preview/`, or with a check
(`scripts/preview/*-check.js`), its result. Its header lists the views and every `PREVIEW_*`
variable (sample todos, usage, devices, a real transcript, dark mode…); `scripts/checks.sh` runs
every check, or the ones named. Check UI changes in light and dark (`PREVIEW_SCHEME=dark`), and
ones that show keys on Linux too (`PREVIEW_PLATFORM=linux`).
Native menus, window creation and real opens can't be seen this way: say so rather than claiming
they were checked. `.claude/rules/preview.md` has what writing a check needs.

`scripts/checks.sh --fixture` runs the `// @fixture-run:` checks declared in each
`scripts/preview/*-check.js` header against a made-up Mac the engine prints (`fixture.rs`), the
same on every machine, so a failure there is the change's. GitHub runs them on `main` after what
lands (`.github/workflows/checks.yml`): before landing, run the checks that cover your change
(`--fixture <names>`), not all of it, which loads this Mac for half an hour. A new check is
written to pass there with `// @fixture-run:` run lines. On real data a check can fail for want
of data: `--base` tells those failures from the ones a change made.

Performance work starts from `[debug] perf_log = true` in config.toml: see
`.claude/rules/performance.md`.

## Testing against real data

Real sessions are fine to test with, actions included: typing into them, sending prompts,
answering approvals, archiving. What reaches other people isn't: don't approve or merge PRs to
test. Starting sessions is checked without starting one:
`--snapshot --start-plan` prints the launch. The opt-in tests that open real windows or reach
real accounts say so in their own docs and in their area's rules file (terminals, devices;
Codex's archive round trip is in `codex/appserver.rs`); don't type on the Mac while one types
into a terminal.

## Conventions

Each rule names the file whose header has the rest. The ones a search can check are counted
by `src/conventions.test.ts` (keys and chords, `localStorage`, a harness named outside its
module, a status set outside the rules, curl's `-q`, `cfg!(test)` / platform `cfg(...)`
outside `os/`, file length, cognitive complexity), in their plain form: its lists only go down.

- The Rust workspace splits into `codealong-sys` (`src-tauri/crates/sys/`, OS/http/store/util/
  throttle), `codealong-model` (`src-tauri/crates/model/`, shared config/core board types),
  `codealong-github` (`src-tauri/crates/github/`, PR polling/detail/reviews/merge),
  `codealong-terminals` (`src-tauri/crates/terminals/`, embedded PTY terminals and command
  runner), `codealong-engine` (`src-tauri/crates/engine/`, headless engine/server/CLI/adapters;
  no Tauri/GUI imports), `codealong-peer` (`src-tauri/peer/`), `codealong-vt` (`src-tauri/vt/`),
  and the Tauri desktop shell (`src-tauri/src/`).
- The frontend never shells out: every side effect is a command invoked from `src/api/`
  (re-exported by `src/api.ts`), via typed `serverCall` or `appCall`:
  - One that reads or changes what the engine, your devices or Codealong's files hold is the
    server's, in `crates/engine/src/calls.rs` (`calls!`, typed structs/enums — no raw
    `serde_json::Value`); the app hands it over (lib.rs `forward`).
  - Any other (the app's windows, opening things on your screen) is the app's own, in
    `src-tauri/src/app_commands.rs` (wired in `lib.rs`). It reads the board through
    `view::Mirror`: the app has no engine of its own.
  - An app command without `async` runs on the main thread; one that can wait on a script, the
    server, `gh` or curl goes through `app_commands.rs`'s `blocking`.
- What goes between devices is codealong-peer (`src-tauri/peer/`; its `lib.rs` says what each
  module holds). A new field on a session or a lane:
  - goes in `peer/src/model.rs`, with its neutral value in `Session::new` or `Lane::new`, which
    everything that builds one starts from (tests through `peer/src/fixtures.rs`);
  - bumps `feed::READS` when another device shows it, so a kept copy without it is sent again.

  The windows' wire types, IPC command manifests and harness capabilities are generated directly
  from Rust by `wiretypes.rs` (`ts-rs`, writing `src/wire/{types,commands,harness}.ts`: `types.ts`
  is re-exported by `src/types.ts`, `commands.ts` is imported by `src/api/`, and `harness.ts` feeds
  `src/harness.ts`). A new message goes only to peers that say
  they know it: the iPhone app builds on `codealong-peer` at a pinned commit and talks to Macs
  of other builds.
- Other Macs' worktrees never go into the board, which is what the engine acts on and sends
  them: what the engine cuts for a window from both goes through `shown.rs` (`Shown`), and a
  window that shows both follows them through `src/useDevices.ts`, never on its own.
- `crates/engine/src/board.rs` and `board/` hold the model's rules as pure functions with tests, a
  file a kind of rule (`board.rs`'s header maps them; callers write `board::rule` as before). A
  new rule goes in the file of its kind with its test beside it. Each harness's reader gathers
  a session's inputs and calls them, and the engine the rest. `src/lanes.ts` mirrors `bay_of`
  and the agent bays' headlines (`board/headlines.rs`) and the order of sessions
  (`sort_sessions`) for the filters; `src/rules.test.ts` holds them in step, on what
  `rule_cases` in `board.rs` composes.
- What the main window's views list is worked out from the board, the filters and the search in
  `src/boardLists.ts`, as pure functions with tests; a new list or filter goes there, not into
  `App.tsx`. The quick panel's words are pure functions in `start.ts`, `route.ts` and
  `quick.ts`, with tests that pin them.
- The engine's subsystems are structs of their own with `on_*` methods, as `GhPoll`
  (`ghpoll.rs`) is, with rules tested on made-up clocks; board-driven automations implement
  `automate::Automation` under `automate::Supervisor` (run by `serve.rs` alongside clock-driven
  loops). Work the engine waits on from
  another thread goes through `throttle::background`, so its flag comes off however the work ends.
- What Codealong does to a session or a worktree, or asks of a device, is a request in
  `crates/engine/src/actions.rs` (`REQUESTS`, handlers under `actions/`), and who may ask for it
  from another device is its `Reach` in codealong-peer's `api::REQUESTS`. A new session action
  is a line in each, with its params a struct, not a command with its own remote branch or its
  own "that's on another device".
- Nothing outside a harness's module branches on which harness it is (ask
  `harness::adapter(session.harness)` or `harness::of(account)`), and nothing outside a
  terminal's module on which terminal it is (`launch::terminal_app`, `launch::terminal_kind`).
  A terminal is a module under `crates/engine/src/launch/`, a variant of `HostKind` and a line in
  `launch::terminals()`; `launch/stage.rs` pins what each is sent. send.rs, usage.rs,
  transcript.rs and search.rs keep what every harness shares and ask the adapter for the rest.
  `.claude/rules/adding-a-harness.md` says how to add a harness.
- One thing, one component, wherever it shows. A change goes there, never into one window's
  file:
  - a card's face: `src/ui/card/` (`CanvasCard.tsx` and `DesktopPin.tsx` add where it goes and
    what a click does);
  - a session with its conversation: `ui/SessionPanel.tsx`, its header `ui/SessionHeader.tsx`;
  - one session as a card (the peek, a kept session, the notch, the waiting window):
    `ui/SessionCard.tsx`, the windows that aren't the board's reading through `ui/cardHost.ts`;
  - a PR waiting on your review, with a box to review it (the notch, the waiting window):
    `ui/PrCard.tsx`, of the PR panel's `PrDetails`, `PrStrip.tsx` and the box, its chords in
    `menus.ts` `PR_CHORDS`. A review is one engine command, `review_pr`.
- No key is written into one window or into the strip:
  - an action's key is in `menus.ts` `CHORDS`, and shows on the queue strip, in the menus and
    in every window at once;
  - the keys for getting about what waits on you are `src/queue.ts`'s (`QUEUE_CHORDS`,
    `keyStep`), which `useWaitingQueue` runs for each window over its rows: sessions, reviews
    and todos as one list (`bar.ts` `notchRows` for the notch, `quick.ts` `windowRows` for the
    waiting window, `useViewQueues.ts` per main-window view), one leaving it through `left`.
- Keys are written for macOS (`Ctrl+Cmd+W`, ⌃⌘W) and `src/platform.ts` presses and says them as
  the platform has them: a key is matched with `chordPressed`, `held` or `cmd`, never by reading
  `metaKey` or `ctrlKey`, and text that names one goes through `keysIn` (a keycap, `Kbd`, does
  it itself). A new chord goes in `platform.test.ts`'s list, which holds each to keys of its own
  on Linux.
- Skills are listed by the engine (skills.rs) and named by each harness's adapter; the windows
  write `/name` whatever the harness, and only one that starts the text is a skill (asked
  2026-10-14), swapped as they send or start (`src/skills.ts` `writtenFor`). Only accounts whose harness can run a skill by name are offered one (asked
  2026-10-04: no plain-words fallback).
- A side conversation (side.rs, `Adapter::side`) is a harness's throwaway copy of a session: it
  may do what its session may without asking and no more, and leaves no record in its harness.
- A child process that speaks JSON lines on its stdin and stdout goes through `rpc.rs`.
- What goes wrong in the background is a notice (`Board.notices`; a window's own through
  `reportNotice` in `src/notices.ts`, and `clearNotice` once it works again); what goes wrong
  with something you just did is a toast in the window you did it in. A failure left unsaid
  (`.catch(() => {})`) says why it doesn't matter.
- Codealong's JSON files next to the config are read and written through
  `crates/sys/src/store.rs`: a file that doesn't parse is an error and is never overwritten. What
  a window remembers in localStorage goes through `src/stored.ts`, and a key and the way its
  value is written never change. A value that a listener, timer or callback reads after its
  render is `useLatest` (`latest.ts`).
- Settings are read with `config::current()`; nothing reads config.toml again for itself.
  Codealong writes it only from config.rs, under its lock (`config::update`).
- What the window system is told about the windows that float goes through
  `src-tauri/src/panel.rs` (AppKit's side of it is `os/windows/macos.rs`) and nowhere else;
  rectangles, the flip between AppKit's y and a page's, and which screen a thing is on are
  `crates/sys/src/geometry.rs`, not arithmetic where they're used.
- A session's, worktree's, PR's or todo's right-click menu is defined once, in `src/menus.ts`,
  and every window builds it from there, from the row it's for, never from the selection. A
  right-click on a row opens its menu and doesn't select it.
- A dialog, a list row, a segmented control, a checkbox and a chip are each one component in
  `ui/primitives.tsx` (`Dialog`, `Row`, `Seg`, `CheckBox`, `Chip`; `HarnessChip`,
  `WorktreeChip`, `PrChip`), a dismissal one hook (`ui/useDismiss.ts`), and a class list goes
  through `cx`. A row's chips go in a `.ca-chips` lane, which never cuts one off. A session's
  account is said last, never before its title (asked 2026-10-01).
- Styles are plain global CSS, every class named `ca-…`; a component's styles go in a file
  beside it and what several share in `src/styles/` (read those before styling something new).
  `src/styles/app.css` is the one stylesheet code imports, and its order is the cascade (its
  header says where a new file goes). Colors only through CSS variables; type, spacing,
  durations and stacking from tokens (`design/tokens.json`, `npm run tokens`); a new type style
  is a new token, not a hand-written `font:` nor a family, size, line height or weight beside one.
  `styles.test.ts` says what else it holds. Icons are Tabler outline paths in `src/ui/icons.ts`.
- UI copy is sentence case and plain words. Comments explain why, in plain sentences.
- It builds for Linux and Windows too. What it asks of the OS is `crates/sys/src/os/` (its
  `mod.rs` header), and only there does `cfg(target_os)` pick what's compiled: a call to
  AppKit, GTK, Win32 or an OS's own `libc` function goes in an area's `<os>.rs`. Use
  `os::in_tests()` (not `cfg!(test)`) for test-isolation guards across crates. What merely
  differs (a path, the program that opens a link, which terminals there are) goes by
  `os::current()`, so both sides compile and are tested on either (`os::as_if`). A side with
  nothing to do says why; one asked for what only macOS does fails with `os::only_on_macos`.
  `scripts/linux-vm.sh test` checks it builds and passes there, as CI does for every landing
  that changes the engine.
- Rust isn't formatted by `rustfmt` and nothing checks its layout: match the code around
  yours, and don't run it over a file (it would rewrite all of it, under every other session).

## Where facts live

What other programs record and accept (most of it found by reading their code and testing on
this Mac) is written beside the code that relies on it, and what's more than that code needs is
in `.claude/rules/`. In Claude Code each file there loads when a session reads or edits a file
its `paths` name; no other harness loads them, so read the one for the area you're changing
yourself, a harness's before changing its adapter, and add what you find to it, not here.

- `claude-code.md`, `claude-transcript.md`, `claude-conversation.md`, `claude-start.md`,
  `claude-send.md`, `claude-asks.md`, `claude-side.md`: Claude Code and the Claude app. `codex.md`, `opencode.md`,
  `antigravity.md`, `cursor.md`, `aside.md`, `acp.md` (the Agent Client Protocol adapters). `skills.md`: skills and the
  plugin, in every harness. `adding-a-harness.md`.
- `terminals.md`, `rex.md`: Ghostty, iTerm2, Terminal, Rex, and starting a session in them.
  `libghostty.md`: Ghostty's terminal library, under Codealong's own terminals. `chrome.md`:
  Chrome's profiles and tabs, Claude in Chrome.
- `windows.md`, `tauri.md`: Tauri, AppKit and WebKit (panels and their levels, the notch, the keyboard,
  events). `macos-privacy.md`: macOS's privacy prompts and Gatekeeper's. `linux.md`, `microsoft-windows.md`: Linux and Windows,
  their desktops, the harnesses there, and their VMs.
- `github.md`: `gh`, GraphQL points and polling. `jev.md`: TypeSafe, and the other decision models. `devices.md`: Tailscale,
  iroh and testing linked devices.
- `preview.md`: writing browser checks. `snapshot.md`: every `--snapshot` mode.
  `performance.md`: the timing log and benches.
  `voice.md`: macOS's speech recognition and audio capture (codealong-ear).

