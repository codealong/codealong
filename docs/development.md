# Developing Codealong

How to build Codealong from source, how it's checked, and where things are in the code.
[CLAUDE.md](../CLAUDE.md) has the working notes that every change follows, for people and agents
alike: the commands, the conventions, how a change is checked and how it lands. What Codealong
does, feature by feature, is in the [guide](guide.md).

Codealong is a [Tauri 2](https://tauri.app) app: a Rust workspace (`src-tauri/`) whose crates
separate low-level OS/HTTP/storage primitives (`codealong-sys` in `src-tauri/crates/sys/`),
shared config and core board types (`codealong-model` in `src-tauri/crates/model/`),
Codealong's settings and the terminals it starts sessions in (`codealong-core` in
`src-tauri/crates/core/`),
GitHub PR polling, detail, reviews, and merge box (`codealong-github` in `src-tauri/crates/github/`),
embedded PTY terminals and command runner (`codealong-terminals` in `src-tauri/crates/terminals/`),
peer sync (`codealong-peer` in `src-tauri/peer/`, over its plain data in `codealong-peer-types`
in `src-tauri/peer/types/`, which the
[iPhone app](https://github.com/codealong/codealong-ios) builds on too), terminal emulation
(`codealong-vt` in `src-tauri/vt/`), the headless engine/server/CLI/adapters (`codealong-engine`
in `src-tauri/crates/engine/`), and the Tauri desktop shell (`src-tauri/src/`), paired with a
React UI (`src/`) that draws the main window, the floating bar, the quick panel and the rest.
The engine runs in Codealong's server, a process of its own that the app is a view of (*The
server and the app*, below).

## Requirements

- macOS 13 or later, with Xcode's command line tools (`xcode-select --install`)
- Rust 1.100 or later (`rustup`) and Node 22.13 or later
- Zig 0.17 (`brew install zig`), which builds Ghostty's terminal library for Codealong's own
  terminals (*Ghostty's terminal library*, below)
- `gh` signed in (`gh auth login`) for PRs
- For voice (an experiment; calls need none of this): macOS 26 and Xcode 26, whose Swift compiler builds `codealong-ear`
  (`scripts/ear.sh`). Without them everything else builds, and Codealong says it can't hear
- A terminal: Ghostty 1.3+, iTerm2, Terminal or Rex (a new config.toml picks the first of those installed)

## Build and run

```bash
npm install
npm run tauri dev         # the app with hot reload
scripts/relaunch.sh       # build Codealong Dev, then quit it and reopen it from Applications
scripts/land.sh           # land your branch on main, with write access: push, its pull request through main's merge queue
scripts/catch-up-main.sh  # fast-forward the main checkout to origin/main (land.sh and relaunch.sh do too)
scripts/version.sh 0.3.0  # start a release: the version everywhere, committed and tagged
scripts/release.sh        # the macOS installer: universal, Developer ID, notarized (design/plans/releases.md)
scripts/installers.sh     # Linux (.AppImage, .deb, .rpm) and Windows (NSIS .exe) installers, as release.yml runs it
scripts/check-release.sh 0.3.0  # a release on GitHub as a download gets it: notarized, signed, its update
npm run snapshot          # print the board as a table without opening a window
```

Builds from `relaunch.sh` are Codealong Dev: a light icon and an id of their own, so they never
pass for the Codealong installed in Applications. Each one replaces `Codealong Dev.app` in
/Applications (~/Applications when that isn't writable), so Spotlight opens the latest build.
Both use your settings and todos; whichever you open last quits the other, and the `codealong`
command follows it. Both say they open Codealong's links (`codealong://session/<key>`, the
`CFBundleURLTypes` in `src-tauri/Info.plist`), and Codealong Dev tells macOS at each launch that
it's the one, so where both are installed a link clicked in a terminal or another app opens
the build of the repo and never the other, which would quit it (`lib.rs` setup, os::apps
`claim_links`). relaunch.sh opens the new build as `codealong` typed alone does, through macOS
with the Dock's environment (`install::open_as_the_dock_does`). A Dock pin from when builds ran from the build folder is pointed at
Applications, so the Dock doesn't show the app as a question mark.

With `[updates] hold` on (Settings › General, *Hold new builds*) and an app open, relaunch.sh asks
the build it made (`codealong status --json`'s `holdBuilds`) and, when it's on, leaves the app
running: it moves the build to `<target>/held/Codealong Dev.app`, writes
`~/Library/Application Support/Codealong/held-build.json` (the bundle, its commit, whether the
checkout was clean, the main checkout's relaunch.sh, when) and prints `Held: …`. The app follows
that file (`src-tauri/src/held.rs`) and offers Switch, which runs `relaunch.sh --switch` apart
from the app: no build, the held bundle quit-moved-opened as any relaunch's, `launched` written.
A relaunch whose commit the held build already has prints `Held already` and builds nothing; one
that goes ahead removes the held build.

relaunch.sh builds a clean checkout's commit in `<target>/.relaunch`, one folder every relaunch
builds in, checked out at that commit with node_modules of its own (`scripts/relaunch-folder.sh`);
a checkout with uncommitted changes is built where it is. rustc throws a crate's incremental cache
away when it's compiled in another folder than the last time, so while each relaunch built in the
worktree it ran from, every workspace crate compiled from nothing. On 2026-12-17, at loads of 34 to
41, cargo took 4 min 9 s that way, and 59 and 69 s at the next two commits in the one folder,
which compiled only the engine and the app again. Any release build of the workspace from another
folder throws the cache away for the next relaunch too. The folder is a repository that reads this
one's objects, not a worktree of it, and it's hidden, so Codealong's scan never shows it as a lane,
and nobody works in it. A bare development binary finds its checkout through a note in Cargo's
output folder (`crates/engine/build.rs`), and a preview finds its own from its location in
`.preview/engine`. The bundle ships its own skill and plugin. Tests use the package directory
Cargo gives them when they run, including when writing files back to the checkout.

Builds go to `codealong-target` next to the main checkout, one directory shared by every
checkout and worktree (`.cargo/config.toml`); `scripts/target-dir.sh` prints it and has
worktrees inside the checkout build there too. The workspace's own crates (`codealong`, `codealong-sys`, `codealong-model`, `codealong-core`, `codealong-github`, `codealong-terminals`, `codealong-engine`, `codealong-peer`,
`codealong-peer-types`, `codealong-vt`) build to the same files from every checkout, which cargo would take for fresh by
their times alone and link another checkout's copy; so `.cargo/config.toml` names the checkout
(`CODEALONG_CHECKOUT`) and every workspace crate reads it, and cargo rebuilds them whenever
another checkout built them last (lib.rs `_CHECKOUT`). After Cargo releases its lock, a different
build can replace the headless binary before `scripts/engine.sh` copies it. The script stamps
the binary with the digest of its inputs and checks the copy with `--snapshot --checkout state`
before keeping it. Installing [`sccache`](https://github.com/mozilla/sccache) (`brew install sccache`) and setting
`rustc-wrapper = "sccache"` in `~/.cargo/config.toml` (not the repo's) caches compiled
non-incremental dependency crates (registry/git rlibs, C/C++ and assembly; not incremental
workspace crates, proc-macros, or build scripts such as `libghostty-vt-sys`'s Zig build) on disk
across `cargo clean`, `prune-target.sh`, and branch switches on the shared target folder.

That folder is pruned by its size. After a build with `scripts/cargo.sh` on a Mac, a relaunch,
a landing or an engine build for the checks,
`scripts/prune-target.sh --if-over` looks at it in the background, at most once every ten minutes.
Over 25 GB, or over 15 GB while its volume has less than 50 GB free, it deletes what no build has
used for 2 days, then for 1 day, and so on down to an hour, until the folder is a fifth under what
it may hold. With under 10 GB free on the volume it goes past the hour, to 20 minutes, 10 and 5, only
until the volume has 10 GB again: builds then compile again what they read minutes ago, which a full
volume would have failed. It deletes under cargo's lock, a batch at a time, so a prune waits for
the build that's running and the next build waits only for a batch. `<target>/prune.log` has a line
for each prune. `CODEALONG_TARGET_CAP_GB`, `CODEALONG_TARGET_FREE_GB`, `CODEALONG_TARGET_KEEP_GB`
and `CODEALONG_TARGET_LAST_GB` change the 25, 50, 15 and 10; `scripts/prune-target.sh <days>` prunes
by hand, whatever the size. The script's header says what counts as used, and where the numbers
come from.

Builds of one profile queue on cargo's lock there (`Blocking waiting for file lock on build
directory`), and that's wanted: a Mac with many agents runs short of processors and memory first,
and more builds at once slow every one of them. So don't go around the queue with a target
directory of your own (`CARGO_TARGET_DIR`), nor with a copy-on-write clone of the shared one
(`cp -c -R` on APFS). A clone looks free, made in seconds with its blocks shared, but your builds
then rewrite the workspace's crates, their incremental caches and every binary linked from them:
one came to cost over 20 GB in two hours. `prune-target.sh` prunes the shared folder only, so a
private one stays until someone deletes it. What to do about a long queue instead:

- run the build in the background and go on with something that needs none;
- ask cargo for less: `scripts/cargo.sh test -p <crate> --lib <name>` builds one crate's tests, not
  the workspace's;
- commit, and have GitHub run every check with `scripts/land.sh --check`, which builds nothing here.

A build that does need a folder of its own (two versions of the engine side by side, say) starts
with a look at `df -h`, is the only one at the time, and is deleted as soon as it has served.

Release builds take minutes and queue on one lock, so only `relaunch.sh` and `release.sh` make
them; the engine the checks run is a debug build of your checkout, with its dependencies optimized
(`scripts/engine.sh`, which builds the headless `codealong-engine` binary, `crates/engine/src/bin/codealong-engine.rs`, with no Tauri, WebKit or `dist/`). A landing builds nothing here: its checks run on GitHub (*Keeping main
working*).

### Sharing debug builds between Mac worktrees

Debug builds and tests are run with `scripts/cargo.sh`, from the repo root, with cargo's own
arguments. Sessions take turns building the same workspace, each from a worktree of its own, and
rustc starts a crate over when it's compiled from another folder than the last time. So on a Mac
with Python 3.11 or newer the script compiles them all from one folder, and a one-line change in
the engine gets to use the last build's incremental cache even when that build ran for a
different checkout. Anywhere else, and in CI, it runs plain Cargo in `src-tauri`. Prepare the
checkout as usual, including `npm run build` for the desktop tests.

```bash
scripts/cargo.sh test --locked --lib
scripts/cargo.sh test -p codealong-sys --lib <name>
scripts/cargo.sh build -p codealong-engine --bin codealong-engine
```

The shared build always uses `--locked`. After changing dependencies, update the lockfile
in your checkout with `(cd src-tauri && cargo metadata --format-version 1 >/dev/null)`.
To compile tests without running them use `scripts/cargo.sh test --no-run`.

The script keeps one source folder under the shared target, `.cargo-debug/tree`. It copies
changed files with fresh timestamps, including staged and unstaged edits, new non-ignored
files and the built `dist/`, and removes files the caller no longer has. Dev and test share
Cargo's debug directory and this folder's lock. An edit after the copy goes into the next
build. Diagnostics name files relative to `src-tauri` as before. If a tool prints an absolute
path into the shared folder, edit that file in your checkout.

A bare debug binary built this way still reports its build folder with `--snapshot --checkout`.
It won't install skills or hooks from there. The next sync can already have changed them.
Use `scripts/engine.sh` for a preview with your checkout's resources, or build with plain
Cargo to give a bare binary its own checkout.

Cargo's runner collects the tests and their arguments. The script checks private copies
against the digests recorded when they linked, releases the folder lock, then runs each in
the caller's package with its own `CARGO_MANIFEST_DIR`. Fixture writes go to your checkout.
A later build can replace Cargo's executables while the tests run. Even a test that starts
itself again uses its private copy. The next run cleans up copies left by a killed run.

Plain Cargo in `src-tauri` still works. It resets the shared folder's incremental caches for
the next build of those crates. Use it for other targets, profiles, doc tests and options the
script doesn't support. A custom compiler wrapper (including sccache) or test runner doesn't
combine with this one. The script says when it falls back to plain Cargo. CI and the Linux
and Windows VMs use ordinary Cargo. Release builds go through their own scripts, and
`scripts/relaunch.sh` already uses its own `.relaunch` folder.

`scripts/preview.sh` and `scripts/checks.sh` still ask `scripts/engine.sh` for the checkout's
private binary. When that copy needs rebuilding, `engine.sh` uses `scripts/cargo.sh`.
On a Mac, previews share compiled crates with `scripts/cargo.sh test`. Switching between
shared builds and plain `cargo test` makes Cargo recompile the workspace crates each time.
If Git ignores any of the files the preview hashes, it builds with plain Cargo in the
checkout so those files stay there. A shared build stamps the binary from the synced files.
If an edit interrupts the sync, run the preview again. After a successful build,
`engine.sh` checks the copy against the checkout and retries automatically if the sources
changed or a competing build replaced the binary.

### One build of each dependency

Cargo compiles a crate once for each set of features it's asked for with, and it works the
features out from the packages it's told to build. The desktop app's dependencies turn on
features in crates the engine uses too, so the engine built by itself (a preview's, or
`-p codealong-engine` tests) used to get 178 of its 480 dependency builds apart from the whole
workspace's, with Ghostty's terminal library, SQLite, tokio and iroh among them: compiled twice,
and kept twice in the shared folder.

`codealong-unify` (`src-tauri/crates/unify/`) has no code, only a `Cargo.toml` that asks for
those crates with the whole workspace's features. `codealong-model` depends on it, so model,
core, github, terminals and the engine get the same builds of their dependencies whether cargo
is asked for one of them or for everything. The whole workspace, and so the app, compiles
exactly what it did without it. `codealong-sys`, `codealong-vt`, `codealong-peer` and
`codealong-peer-types` don't depend on it, and each asked for by itself still builds its
dependencies its own way.

Its tests ask cargo what it would build (`cargo tree`, which builds nothing) for macOS, Linux
and Windows alike, and fail when a part of the workspace would build a crate apart again on
any of them, as a dependency's update can make it:
the failure names the crate and the features it lacks, and the manifest's header says where
the line goes. A line whose crate nothing else depends on any more fails them too.

### Tests on a busy Mac

This Mac often runs twenty agents' builds at once (a load average in the hundreds on ten cores),
and a test that passes on a quiet machine can fail there with nothing wrong. What's known, so
nobody spends an hour proving a failure isn't theirs:

- A landing's checks run on GitHub, on machines with nothing else to do, so a test that only
  fails here under load doesn't hold a landing up. It still fails for you: run a cargo test
  that failed again by itself (`scripts/cargo.sh test --lib <its name> -- --exact`) before taking
  it for yours,
  and fix one that keeps turning up (it waits on the clock, or on another process) rather than
  leaving it to be rerun.
- The ones seen so far: `a_watching_device_links_with_a_code_and_reads` (peers),
  `reads_a_process_line_and_terminal_from_the_kernel` (a process reparented between `ps` and
  `sysctl`), `the_first_scan_publishes_while_a_worktree_read_is_held` (a
  30 s limit), `a_view_hears_what_it_starts_from_then_what_is_emitted`, the tests under
  `codex::ipc` and `launch::codealong`, and `a_process_tree_lists…`. Each passes alone.
- Unit tests get 30 s each (vite.config.ts), where vitest's 5 s timed out the tests that read
  every source file. A unit test never holds one run to a limit in milliseconds: the best of a
  few runs against a limit far from both what's right and what's wrong (syntax.test.ts's
  long-line test) says the same thing on any machine.
- Headless Chrome sometimes never shows a page on a busy Mac: `preview.sh` exits 3 for that,
  which says nothing of the check, and `checks.sh` gives such a run one more go.
- The browser checks read whatever this Mac has, so some fail for want of data on any given day
  (no session that used Chrome, nothing in Your turn): a check that fails on `origin/main`'s UI
  over the same snapshot isn't your change's.

### Keeping main working

Agents land dozens of changes a day, and every other session builds on what lands. Until
2026-11-20 a landing ran its checks on the Mac that made the change, one landing at a time: five
minutes on a quiet Mac, forty with twenty agents building. Now they run on GitHub:

- **Nothing reaches `main` unchecked.** `scripts/land.sh` pushes the branch as it is, opens
  its pull request and puts it in `main`'s merge queue, which runs CI on the change as it
  would land, on top of `main` and of whatever is queued before it, and merges it when `gate`
  passes. The queue rebases: `main` stays a straight line, and its commits are copies of the
  branch's with ids of their own. The script rewrites nothing itself, so what lands is the
  commit it was asked to land, and a branch that doesn't apply on `main` is its author's to
  rebase and test again. Where Codealong reviews your own pull requests, a code change waits for
  the first review before it's queued: one that requests changes stops the landing, and one that
  approves or only comments is printed, its findings and who wrote it, for whoever lands it to
  weigh while the queue goes on; on fix commits queued afterwards, `land.sh` also watches for and
  prints re-review findings while waiting in the queue without holding it up. A change
  whose checks fail is put out of the queue and stays its pull request: `land.sh` names the
  run, `gh run view <id> --log-failed` says why, and landing the fix takes the same pull
  request. One put out only because GitHub had no runner for a job it
  queues again itself, up to twelve times (for macOS's tests it isn't put out: below). Nothing is built or tested on the Mac, so landings don't wait on each other there.
- **CI is `.github/workflows/ci.yml`:** the UI's build, linter and unit tests, the browser
  checks (below), and `cargo test` with warnings as errors on macOS and on Linux, which catches
  what a Mac can't see (code only macOS uses, a test that needed a harness's command line
  installed, a default that's macOS's). Which of them a change calls for is one table,
  `land.sh`'s `calls_for` by the files it changes (`scripts/land.sh --plan <path…>` says which; `src/land.test.ts` pins
  it), and `gate` is the one check `main` requires: it passes when everything called for
  passed. `scripts/land.sh --check` runs all of it on your branch without landing. The
  repository is public, so the runners' minutes cost nothing, macOS's too. Each engine job
  builds before it runs the tests and says what the build took: its `cargo test` step's log and
  the job's summary have each of the workspace's crates with its seconds and the most memory
  one compiler held (`scripts/build-timings.mjs`, which reads any `cargo --timings` report),
  and the run keeps cargo's own report for a week (`cargo-timings-linux`, `cargo-timings-macos`).
  On macOS the build is two goes, the engine's library and then the tests: its runner hasn't the
  memory to build the engine's two side by side. The jobs all start at once, and a failed `ui`
  stops the engine's (`stop`), so that a change that can't land doesn't hold a Mac. `main` keeps a
  cache of the engine's dependencies for each platform, built again after a landing that changes
  them or once there's a new stable Rust, which every run installs.
- **An action that isn't GitHub's own is used at a commit,** with the release it is in a comment
  beside it, the same one in every workflow (`src/workflows.test.ts`). Dependabot opens one pull
  request on the first of a month that has newer ones (`.github/dependabot.yml`). Before it lands,
  read what changed in each action since the commit it moves from, and run the installers on its
  branch, which its own checks don't: `gh workflow run release.yml --ref <branch>`. To move one by
  hand, take the commit its new release's tag names, from the action's own repository (`git
  ls-remote https://github.com/<owner>/<action> 'refs/tags/<tag>*'`; where there's a line ending
  `^{}`, that one). `dtolnay/rust-toolchain`'s has to be in the history of its `master`, as its
  `v1` is, which moves with it: the commits of its other branches (`stable`) are dropped in time. A
  workflow's token only reads, and a job that needs more says so.
- **Macs are short, so the engine's own tests run on macOS after a change lands.** The queue's
  macOS job, `crates (macOS)`, builds the engine and runs every other crate's tests; the engine
  crate's 4,100, 12 of the job's 16 minutes, it leaves to `engine (Linux)`. And GitHub gives up on
  a job no runner took in fifteen minutes, as macOS's went some thirty times a day by 2026-12-23,
  landings waiting up to six hours: when only it got no runner, `gate` passes with a warning and
  the change lands on the interface's and Linux's checks. Either way `land.sh` says so, and `main`
  is owed all of macOS's tests: the queue's push to `main` asks `scripts/macos-owed.sh` whether
  the engine has changed there since a job named `engine (macOS)`, which only one that runs them
  all is, and runs that on `main` as it is if so, one at a time with the latest waiting. A
  half-hourly run asks too, for when nothing lands after one that got no runner, but GitHub
  starts scheduled runs hours late. The daily run and one asked for by hand (`land.sh --check`)
  have all of them, and the latter fails without them. What only macOS can see can then reach
  `main`, and turn it red (below).
- **The browser checks run before a change to the windows lands, and on `main` after what
  lands.** How they run is one file both call, `.github/workflows/browser-checks.yml`:
  `scripts/checks.sh --fixture`, the list dealt into four sets across Ubuntu runners over
  persistent headless Chrome workers in `scripts/preview/runner.mjs`, against a Linux debug engine
  whose `--snapshot --fixture` runs as if on macOS via `os::AsIf`. The merge queue's run has all
  of them for a change to the windows' code (`src/`, less what no page loads), to what they're
  built from, or to the checks and what runs them (`calls_for`'s `browser`), beside its other
  jobs, and `gate` fails with them: the change is put out of the queue. A change to the engine
  alone doesn't wait for them, though they read its board: it has them in `main`'s run
  (`.github/workflows/checks.yml`), which is of everything that lands. One run goes at a time
  there, and while it does only the latest one waiting stays, so each covers everything landed
  since the last that passed, and a failure names that stretch. A check that fails, in either,
  is run again by itself (`--prepared`, reusing the build and snapshots): failing again it fails
  the run, as one a change broke does; passing, it's unsteady on that runner and is warned
  of on the run with what it said, somebody's to find the cause of, and holds nothing up. CI
  runners are slower than a local Mac, so a check that reads a state the moment it can, or assumes
  instant layout/animation timing, is what flakes there (`.claude/rules/preview.md`). A change to
  the engine can still turn `main` red, which is somebody's to fix (below).
  Before landing, run the checks that cover what you changed (`scripts/checks.sh --fixture
  <names>`); `gh workflow run checks.yml --ref <branch>` runs the whole list on a pushed branch.
- **What that takes on GitHub**, set once in the repository's settings: a merged branch is
  deleted, and a ruleset on `main` requires the merge queue (rebase as its method) and the
  `gate` check. The organization's admins may bypass the
  ruleset, which is how a release's version commit (`scripts/version.sh --push`) still goes
  straight to `main`; CI runs on that push too. A pull request `land.sh` opened (it says so
  in its description) has a `gate` that passes with nothing run, since the queue's run is the
  one that checks it: so the queue is what makes that safe, CI asks for it each time and
  checks everything on the pull request when there's none, and `land.sh` refuses to land
  where `main` has no merge queue. It asks for a place in the queue for the commit it pushed
  and no other, rather than leave GitHub asked to merge the pull request when it can, which
  would hold for whatever was pushed to it after; it won't push to a pull request someone
  has set to merge that way. One that's in the queue as a commit its branch adds to (a
  review's fixes on top) it takes out of the queue first, since GitHub takes no push to a
  queued pull request's branch, and queues again as the new commit; one queued as any other
  commit it leaves alone. Any other pull request is
  checked as it's opened and pushed to, for whoever reviews it.
- **A red `main` is somebody's.** It can still happen: the browser checks failing on a change to
  the engine, the engine's own tests failing on macOS alone, a commit pushed past the queue, or
  the daily run of everything failing for a
  toolchain or a runner's image that moved. A Codealong schedule watches both workflows' runs
  on `main` with `scripts/watch-main.sh`, which prints each failed one once, and starts (or
  tells) a session to fix it. A run of CI whose `gate` passed isn't one, though GitHub calls it a
  failure when a job got no runner:

  ```bash
  codealong schedule add "main is red" --watch scripts/watch-main.sh --every 15m \
    --thread --fresh-after 1d --worktree <the main checkout> --prompt-file <the words below, in a file>
  ```

  Its worktree is the main checkout, which stays (a session's own is removed once its work has
  landed, and the script's path with it). A watch's first look only notes what's there: a run
  already red when the schedule is made isn't told.

  ```text
  A run on main failed (CI, or the browser checks); it's named below. Every session builds on
  main, so until it passes again they're all building on something broken.

  1. Read why: gh run view <its id> --log-failed. If a later run of the same workflow on main
     has passed since with the job that failed among those it ran (gh run list --workflow
     <ci.yml or checks.yml> --branch main --limit 5; a run that skipped that job says nothing
     of it), say so in a line and stop.
  2. Find the commit that broke it, between the last run that passed and this one, and fix it
     in a worktree of your own as CLAUDE.md's Landing work says: the smallest fix, and a test
     that would have caught it on a Mac where one can be written (a test that needed a
     harness's command line or macOS's defaults is made to hold on any machine).
  3. Land it with scripts/land.sh, which checks it on the way in. For the browser checks, wait
     for their next run on main (gh run list --workflow checks.yml --branch main --limit 1):
     your last message says whether it passed.

  If it failed for something no commit did (GitHub's runner, a download), say so and stop. If
  you've landed a fix for this already and it failed the same way again, stop and say what you
  tried: your user decides what's next.
  ```
- **Pre-rewrite branches and third-party pull requests.** The history was rewritten before the repo
  went public on 2026-10-17 and its last 27 commits again on 2026-10-19; the old `main` is kept as
  `refs/pre-rewrite/main` (2026-10-17's as `refs/pre-rewrite-2026-10-17/main`). Move a branch made
  before a rewrite with `git rebase --onto origin/main $(git merge-base HEAD refs/pre-rewrite/main)`,
  never a plain `git rebase origin/main` or `git pull`, which would replay the old commits (once
  landed, `git branch -d` can't tell because the history changed). A third-party pull request lands
  only through the merge queue (`gh pr merge <n>`) once the user says to, never by pushing its
  commits to `main`; when GitHub allows maintainer edits (`maintainerCanModify`), commits on top
  for a review finding or failing check and a conflict rebase pushed with
  `--force-with-lease=<branch>:<fetched-head>` need no ask so long as the PR's intent doesn't
  change.

## Tests and checks

```bash
npm run typecheck                        # tsc
npm run lint                             # oxlint
npm test                                 # vitest
scripts/cargo.sh test --lib              # every crate's Rust tests; -p <crate> --lib <name> runs one crate's, or a few
scripts/engine.sh                        # build this checkout's engine when it changed; print its path
scripts/preview.sh [view] [project]      # render the UI in headless Chrome against your real data
scripts/checks.sh --fixture              # the browser checks that pass on a made-up board: the gate
scripts/checks.sh [--base] [names…]      # every browser check in scripts/preview/, or some, on your real data
```

The Rust tests cover the model's rules, the harnesses' parsers, git and GitHub parsing, usage,
config writes, deep links and terminal scripts. They pass on Linux too, less the tests of what
only macOS has (`#[cfg(target_os = "macos")]`); see Linux below. `scripts/preview.sh` renders the UI with Tauri's
IPC stubbed, for screenshots and scripted checks; its header lists the views and options.
`codealong --snapshot` checks the engine's behavior without a window (`.claude/rules/snapshot.md` lists its modes).

`npm test` runs in plain Node, on pure functions and made-up data (`src/testing/fixtures.ts`). A
test of a hook or of keys asks for a page of its own: its file starts with
`// @vitest-environment jsdom` and imports `src/testing/dom.ts` first, which mounts a hook
(`mountHook`), presses a chord with what the platform set types for it (`press`, with
`setPlatform`) and brings the engine's stand-in (`src/testing/tauri.ts`: what the page sent, what
each command answers, which window the page is, and events emitted to every window or to one).
Unlike a browser check it runs on no one's data, so what it holds, it holds the same on every
machine, in any order: what a module keeps for as long as its page lives (side.ts's side
conversations, api.ts's board) is the next test's too, so a test gives it keys of its own.
`useWaitingQueue.test.ts` and `mainKeys.dom.test.ts` are the ones to copy from, and
`ui/Quick.test.ts` for a window's whole page, mounted and opened as the engine opens it.

The browser checks (`scripts/preview/*-check.js`) click through the windows and say what the app
would have done. `scripts/checks.sh --fixture` runs the ones tagged `// @fixture-run:` in each
check's header against a made-up Mac the engine prints (`codealong
--snapshot --fixture`, `src-tauri/crates/engine/src/fixture.rs`: three projects under `/Users/me`, sessions in
every state, PRs, todos), which is the same on every machine, so a failure there is the change's.
GitHub runs the list before a UI change lands, and on `main` after anything they read does
(*Keeping main working*); before landing one, run the checks that cover it
(`scripts/checks.sh --fixture <names>`), not all of it. `PREVIEW_FIXTURE=1 scripts/preview.sh …` takes screenshots of
the same board, with nothing of yours in them (they're written to `.preview/fixture`, where the
made-up Mac's build and snapshots are kept apart from yours). The other checks still need a real
board, and fail on one for want of data: `scripts/checks.sh --base <names>` runs each failure
again on the base commit's UI over the same snapshot and clears only the ones that fail the same
way there. `src/checks.test.ts` runs both scripts over stand-ins for the engine and the browser.

## Linux

The engine and the app build and run on Linux (X11, WebKitGTK 4.1), where some of what macOS
gives the app has no counterpart. `scripts/linux-vm.sh` makes and drives a VM to build and try it
in from a Mac (Ubuntu 24.04 under [Lima](https://lima-vm.io), `brew install lima`; the VM's
packages are in `scripts/linux/lima.yaml`):

```bash
scripts/linux-vm.sh                # create the VM (the first time) and start it
scripts/linux-vm.sh test           # cargo test in it, on a copy of this checkout
scripts/linux-vm.sh build          # tauri build: the binary and a .deb
scripts/linux-vm.sh run [secs]     # the app on the VM's own headless display; .preview/linux.png
scripts/linux-vm.sh shell [cmd…]   # a shell in the VM's copy of the checkout
```

The VM mounts nothing of the Mac's: it works on a copy of the checkout the script runs from, one
for each checkout (under `~/checkouts`, brought up to date over ssh by every command but `start`
and `shell`), so sessions in different worktrees can use it at once, and its builds and
`node_modules` never mix with the Mac's. A run has a
home of its own there (`~/run-home`, kept between runs): its own config.toml, sessions and
socket, and nothing of the Mac's.

What Codealong asks of the OS is split between headless primitives in
`src-tauri/crates/sys/src/os/` (`procs`, `system`, `exits`, `sound`, `dirs`, `open`, `secrets`,
`sock`, `pty`, `background`, `files`, `naps`, `tty`, `app_info`, `accessibility`) and GUI/Tauri-only modules in
`src-tauri/src/os/` (`apps`, `dialog`, `login`, `outline`, `windows`, re-exporting `codealong-sys`'s
`os`). What only one OS can call (AppKit and
WebKit, GTK, Win32, the kernel's own calls) is an area there with a `macos.rs`, a `linux.rs` and a
`windows.rs` (Windows below) that give the same functions, picked as it's built; that's the only place `cfg(target_os)` decides what's
compiled, which a test checks. What merely differs, a path or a program to run, goes by
`os::current()`, so both OSes' ways compile and are tested on either, a test asking as if on the
other with `os::as_if`:

| | macOS | Linux |
|---|---|---|
| `os/windows/` | non-activating NSPanels at their levels | borderless windows kept on top through Tauri, screens and the pointer from GDK |
| `os/procs/` | `sysctl` and `proc_pidinfo` | `/proc` |
| `os/apps/`, `os/outline/` | other apps through NSWorkspace, their icons, the Dock icon, the outline round a window | nothing to do: no app is asked to come forward, and editors are listed by name |
| `os/system/`, `os/exits/` | Mach's memory figures, QoS classes, App Nap, kqueue | `/proc/meminfo`, nice, pidfds and eventfd |
| `os/sound/` | NSSound, by name | the freedesktop sound theme, through `paplay` |
| `os/login/` | a login item, through ServiceManagement's `SMAppService` | an XDG autostart entry in `~/.config/autostart` |
| `os/dirs.rs` | `~/Library/Application Support/Codealong`, `Logs`, `Caches` | `~/.config/codealong`, `~/.local/state/codealong`, `~/.cache/codealong` |
| `os/open.rs` | `open` | `xdg-open`, and an app's own command started by itself |
| `os/secrets.rs` | the login keychain (`security`) | the desktop's Secret Service (`secret-tool`) |
| `launch::terminals()` | Ghostty, iTerm2 and Terminal through AppleScript; Rex through its command | `launch/linux.rs`: each new terminal a tmux session, shown in the desktop's terminal emulator |

CI (`.github/workflows/ci.yml`, its `engine (Linux)` job) builds and tests the engine on Linux
for every landing that changes it, with warnings as errors; `scripts/land.sh --check` runs it on
your branch without landing, and `gh run list --workflow ci.yml` says how the last ones went.
On a version tag, `.github/workflows/release.yml` runs `scripts/installers.sh` on Ubuntu 22.04 to
build signed `.AppImage`, `.deb` and `.rpm` installers for x86_64 and aarch64 (`.deb` and `.rpm`
update at *Restart to update*; `scripts/licenses.sh` bundles third-party licenses).

What Linux goes without: the notch, the focus outline round a terminal on another screen
(flash.rs), app icons in the editor menus, pictures of the windows for Improve Codealong, the
Dock icon's status, the Claude and Codex apps (macOS's), Antigravity's and Cursor's sign-ins
for their usage, and the menu bar (Tauri makes none on Linux), so what only it has: New window
(⇧⌘N), Analytics… (⇧⌘U; the Analytics button at the foot of the sidebar opens it too), Set up Codealong… and Close idle
sessions…. The windows' keys are written for macOS, and `src/platform.ts` presses and says
them as Linux has them (⌘ is Ctrl, ⌥ and ⌃ are Alt); `PREVIEW_PLATFORM=linux` previews them.
`.claude/rules/linux.md` has what was found there.

## Windows

The engine and the app build for Windows 10 (1803) and later, x64 and Arm64, with WebView2. It's
a first cut: it compiles, the engine's tests pass in the VM below, less those for what Windows
hasn't yet, and the app runs there, but it's had little use, and some of what Linux has isn't
there either (below). Two scripts check it from a Mac:

```bash
scripts/windows-check.sh [--tests]   # cargo check for Windows, cross-compiled here (cargo-xwin)
scripts/windows-vm.sh                # a Windows 11 Arm64 VM under QEMU, made the first time
scripts/windows-vm.sh test           # cargo test in it, on a copy of this checkout
scripts/windows-vm.sh build          # tauri build --no-bundle: codealong.exe
scripts/windows-vm.sh run [secs]     # the app on the VM's desktop; .preview/windows.png
scripts/windows-vm.sh shell [cmd…]   # PowerShell in the VM's copy of the checkout
```

`windows-check.sh` needs cargo-xwin, the `x86_64-pc-windows-msvc` target and Homebrew's LLVM (its
header says how); it takes a minute or two, where the VM's first build takes many. The VM installs
itself from Microsoft's ISO with no clicks (`scripts/windows/`: the answer file, OpenSSH at first
logon, then Visual Studio's build tools, Rust, Node, Git for Windows and Zig over SSH), which takes
an hour or two the first time. Microsoft's download page sometimes refuses a script; then the ISO
is made from Windows Update's own files through UUP dump instead (`scripts/windows/uup-iso.sh`,
which needs `brew install aria2 cabextract wimlib cdrtools hivex`), or `WINDOWS_ISO=<file>` takes
one you downloaded. The VM has no window: `scripts/windows-vm.sh screenshot` shows its screen, and
`scripts/windows-vm.sh click <x> <y>` clicks it at a point of that picture, for a screen of
Setup's that waits on a click, as OOBE's check for updates once did ("Something went wrong",
Skip).

Each area of `src-tauri/crates/sys/src/os/` and `src-tauri/src/os/` has a `windows.rs` beside its
`macos.rs` and `linux.rs`, through
Win32 (`windows-sys`). What macOS and Linux share, POSIX's, is a `posix.rs` where an area has
both (`os/procs`, `os/pty`), and the flat modules pick by `cfg(unix)` and `cfg(windows)` inside:

| | Windows |
|---|---|
| `os/windows/` | borderless windows kept on top through Tauri; screens, the pointer and opacity through Win32 |
| `os/procs/` | a Toolhelp snapshot, `GetProcessTimes`, the TCP table, and each process's PEB for its folder, environment and command line; no `ps`, so `procs::list` reads that table |
| `os/sock.rs` | the server's socket is AF_UNIX there too (uds_windows) |
| `os/console.rs` | the app and the server have a console with no window, which what they run inherits; the command has its terminal's (`app.manifest`) |
| `os/pty/` | Codealong's own terminals aren't on Windows yet (no ConPTY), and say so |
| `os/system/`, `os/exits/` | `GlobalMemoryStatusEx`, thread priorities, process handles waited on |
| `os/sound/` | `PlaySound`, the sounds in `C:\Windows\Media` |
| `os/login/` | a value under the registry's `Run` key, which Task Manager's Startup apps lists |
| `os/dirs.rs` | `AppData\Roaming\Codealong`; logs and caches in `AppData\Local\Codealong` |
| `os/open.rs` | the shell's own handler (`rundll32 url.dll,FileProtocolHandler`) |
| `os/secrets.rs` | Credential Manager |
| `launch::terminals()` | `launch/windows.rs`: Windows Terminal, running a new terminal's command in Git Bash |

What Windows goes without, besides what Linux does: Codealong's own terminals, typing into a
session's terminal, finding its tab and bringing it forward (Windows Terminal takes no scripts),
tmux, Claude Code's and the Codex app's own sockets, a server handing its terminals to a new build,
and the menu bar. On a version tag, `.github/workflows/release.yml` runs `scripts/installers.sh`
to build x64 and Arm64 NSIS setup `.exe` installers (unsigned for SmartScreen; signed with the
update key, installing updates at *Restart to update*). The windows' keys are Linux's (⌘ is Ctrl, ⌥ and ⌃ are Alt);
`PREVIEW_PLATFORM=windows` previews them. `.claude/rules/microsoft-windows.md` has what was found
there.

## Ghostty's terminal library

Codealong's own terminals (`src-tauri/crates/terminals/src/lib.rs`) run on libghostty-vt, Ghostty's terminal
emulator as a library: the server parses what a terminal's shell prints with it, encodes keys,
the mouse and pastes for the program's modes, and sends the windows the screen to draw
(`src/ui/terminal/`, which draws with WebGL2, or Canvas 2D where there's none). It comes through
the `libghostty-vt` crate (with its `vendored` feature enabled), whose build script downloads
Ghostty's source tarball at the commit the crate pins and builds it with Zig, so a first build
takes a few minutes and needs the network; it compiles once into the shared build directory after
that. `GHOSTTY_SOURCE_DIR` builds it from a checkout of Ghostty instead, for building offline.

The library is at 1.1 (Ghostty's `vt-1.1.0` tag), whose C API keeps its promises across 1.x, but
the Rust crate has no release on it yet, so it's pinned to a git revision in `src-tauri/vt/Cargo.toml`.
That revision fixes the Ghostty commit and so the Zig it needs (its `build.zig.zon`'s
`minimum_zig_version`): 0.17 today, which CI installs too (`.github/workflows/`,
`scripts/linux/lima.yaml`). Taking a newer one is a change of its own: move the revision, match
the Zig version everywhere it's named, and run `scripts/cargo.sh test -p codealong-vt` (whose
tests feed the emulator escape sequences and check the screens, keys, mouse and pastes that come
of them) and `scripts/cargo.sh test -p codealong-terminals` (for PTY and hand-over tests).
`.claude/rules/libghostty.md` has what the library does and doesn't do that the code relies on.

The snapshot format isn't among 1.x's promises: it's versioned apart from the library, and its
version 1 has no binary-compatibility guarantee yet. So a newer revision may write snapshots
(`Terminal::encode_snapshot`) its older builds can't read:
a server handing its terminals to a new build (`serve.rs` `hand_over`) writes them with the old
library and the new build reads them with its own. One it can't read leaves its program to draw
the screen again (`crates/terminals/src/lib.rs` `run`), its scrollback lost, so a revision that changes the
format is worth a word in the release notes. `scripts/cargo.sh test -p codealong-vt` and
`scripts/cargo.sh test -p codealong-terminals` check a snapshot round trip within one build;
across two builds, a server in a home of its own
handed over to the next is the check (`.claude/rules/terminals.md`, *Codealong's own terminals*).

## Icons and the mark

The [logo master and brand notes](../design/brand/README.md) live in `design/brand`.
Run `npm run icons` to regenerate the UI mark, browser icon and native bundle icons.
The mark's inner node shows the app-wide status: red for session errors, amber when
you are needed (including PR review requests), blue for unread results, green while
agents work, and light gray when idle, in that priority order. The project switcher,
floating bar, browser icon and running Dock icon stay in sync across projects.

The screenshots in the README (`docs/images/`) are the real app's UI drawn against a made-up
board, by `npm run shots` in the codealong-website repo; its `studio/readme.mjs` says which shots
they are and copies them here, light and dark, each framed as a window on a landscape the studio
draws itself (`studio/frame.mjs`). The film the README opens on (`notch-demo.webp`, an animated
WebP) is its `studio/reel.mjs`: the same UI on the same landscape at dusk, driven through what
waits on you and recorded frame by frame.

## How the agent skill and plugin are packaged

`skills/codealong/` is one skill in the Agent Skills layout (`SKILL.md` plus
`references/reference.md`, generated from `codealong --help` by `scripts/skill-reference.sh`),
read as-is by Claude Code, Codex, OpenCode, Antigravity and Cursor. The app ships it in its bundle and
Settings › Agents (or `codealong install`, or adding an account in Settings) copies it into the
skills folder of each account that isn't Claude Code, with a `.codealong-version` marker; at
launch the app refreshes copies it made when the skill changed, including ones in folders of
accounts you've since removed, and never touches a folder it didn't make. A copy someone edited
is left alone: Settings › Agents marks it Edited, and replaces it only when asked (so does
`codealong install --account <name>`).

The orchestrator is part of the same skill, `references/orchestrate.md`, which SKILL.md points
an agent at when it's asked to run as one, so every harness has it from the one copy. That file
has a skill's frontmatter too, and `plugin/skills/orchestrate/SKILL.md` holds a copy of it so the
plugin offers it in Claude Code as `/codealong:orchestrate` (tauri.conf.json bundles it as the
plugin's; Claude's plugin directory rejects symlinks, so `plugin/skills/` and
`plugin/.claude-plugin/icon.png` keep real copies synced by `scripts/sync-plugin-skills.sh` and
checked by a test in `skills.rs`). `references/visualize.md`, laying the work in progress out on a
board's canvas, is packaged the same way, as `/codealong:visualize`, and so are
`references/meetings.md`, working from a meeting Codealong heard, as `/codealong:meetings`, and
`references/setup.md`, making a bot or a schedule or changing a setting for the user, as
`/codealong:setup`. A new one is a file there with a skill's frontmatter, its name in
`scripts/sync-plugin-skills.sh` (then run the script to write `plugin/skills/<name>/SKILL.md`),
its line in tauri.conf.json, and its name in skills.rs's tests. So any edit under
`skills/codealong/`, or to `src-tauri/icons/icon.png`, is followed by
`scripts/sync-plugin-skills.sh` (`scripts/skill-reference.sh` runs it), or a cargo test fails on
the drift.

`plugin/` wraps the same skill as a Claude Code plugin (`.claude-plugin/plugin.json`, a
`bin/codealong` shim that finds the app, a `SessionStart` hook that runs `codealong whoami
--context`, a `SessionStart` (`matcher: "compact"`) hook that runs `codealong session hook
bot-compacted` to remind a compacted bot session of its standing prompt and notes, a `PreToolUse`
hook on Claude in Chrome's tools that runs the hidden `codealong session
hook chrome-ready`, which opens the account's Chrome profile in the background when it has no
window, one on the shell tool that turns down a `pkill` with options after its pattern
(`codealong session hook pkill-options`, `claude/pkill.rs`), and a `PermissionRequest` hook that
runs the hidden `codealong session hook permission-request`), and `.claude-plugin/marketplace.json` makes the repo a marketplace. The app
ships the marketplace too (`Resources/plugin-marketplace`, with the skill from
`Resources/skills`) and installs the plugin in each Claude Code account with `claude plugin`,
from a copy it keeps in `~/Library/Application Support/Codealong/plugin-marketplace`: the plugin
is the one the app answers, and it needs no network or access to the repo. The copy's version is
plugin.json's with a hash of the plugin's files after a `+`, and Claude Code updates a plugin
whenever that string changes, so at launch the app updates the plugin it installed whenever its
files, the skill included, changed. An account whose plugin comes from another marketplace (the
repo's, added by hand) keeps it until you pick Use Codealong's copy. A Claude Code account with
the plugin gets no skill copy, and one Codealong made there before is taken away, so sessions
don't see the skill twice. The permission hook hands the request to the server over its socket
and waits; the server holds it (`claude/asks.rs`) until it's answered in one of Codealong's windows or on
another device, or answered or gone where the session runs, and the hook prints the decision,
or nothing. It prints nothing and exits 0 when no server answers, and one older than the
hook fails its unknown subcommand the same quiet way, so Claude Code's own prompt is always
there to answer. A question (`AskUserQuestion`) is answered with the allow's `updatedInput`,
its questions with your answers beside them; a plan (`ExitPlanMode`) is left to the prompt,
since Claude Code drops a plain allow for it. With `[sessions] live_replies` on, the staged copy's
hooks.json also has an async `MessageDisplay` hook (`install.rs` `LIVE_HOOK`, which the version's
hash takes in), running the hidden `codealong session hook message-display`: it hands the server
each batch of a reply as the terminal shows it, which `claude/live.rs` keeps until the record has
the message. With `[browser] devtools_mcp` on, it also has a `.mcp.json` at its root with Chrome
DevTools' MCP server (`install.rs` `DEVTOOLS_MCP`, run by `${CLAUDE_PLUGIN_ROOT}/bin/codealong
browser mcp`), and the other harnesses' accounts get the same server in their own MCP settings,
run by the staged shim (`install::devtools_mcp`, each harness's `Installing::install_mcp_server`).
Changing either setting brings the plugin up to date in every account that has Codealong's copy
(`install::follow_settings`).

A Codex account gets the skill copy and, beside it, two hooks of Codealong's in its `hooks.json`
(`codex/hook.rs`), run through the staged plugin's `bin/codealong` shim: a `SessionStart` hook
(`codealong session hook session-start:codex`) that prints the session context `whoami --context`
gives Claude Code, and a `PermissionRequest` hook (`codealong session hook
codex-permission-request`). Codex runs the permission hook as a
call needs approving, before its own prompt, and it writes the request down as a note in
`~/Library/Application Support/Codealong/codex-asks` and returns at once with nothing printed,
so Codex asks as it always does; the reader takes a note as the prompt that's up while its turn
is open and its call has no result (`codex/asks.rs`). Codex runs only hooks you've trusted, so
the hook is trusted as it goes in, through Codex's own app-server as its terminal UI's review
does it (`appserver::trust_hook`), and taken out again where that fails.

The command talks to the server over `codealong.sock` next to the config (JSON lines, one
request and reply per line, mode 0600), and the server answers with the board the windows have
and applies todo changes through its engine, so nothing writes over anything. A command that
needs it starts it when none answers. Where it can't (an agent's sandbox may not let a command
reach launchd) or `CODEALONG_NO_SERVER` is set, todo changes go to `todos.json` under an advisory
lock the server takes too, and sessions come from a light scan (no git, PRs or visitors).

## The server and the app

Codealong is two processes of one binary. The server, `codealong serve` (`serve.rs`), runs the
engine and everything that goes on whether a window is open or not: your other devices, the
sessions Codealong runs itself over ACP and their side conversations, the schedules, the
automatic reviews and the rest of what acts on a published board, the token ledger, and the
socket. The app is a view of it (`view.rs`): it keeps a copy of each board the server publishes
(`view::Mirror`), hands it to its windows as they've always heard it (`windowfeed.rs`), and cuts
the floating bar's feed, the desktop cards and the Dock icon from it. A window's command that
reads or changes what the server holds is a call of the server's (`calls.rs`), which the app's
invoke handler hands it over the socket (lib.rs `forward`), its arguments and answer as a Tauri
command's; the windows' code is the same either way. What only a window can do (the panels, menus,
opening a file or a link on your screen) is the app's own, in `src-tauri/src/app_commands.rs`
(wired in `lib.rs`). The server keeps a
connection open to each app it has (`Request::Subscribe`, `views.rs`) and writes it every board,
a reply as it streams, your devices and the rest, one JSON line an event, a ping every few
seconds; it asks the latest app to show a session (`codealong session open`) or to work a board
out, which the main window does.

The server is a launchd job (`os/background.rs`, Linux: a process in a session of its own), so
it's nobody's child: not the app's, nor that of a command run in an agent's sandbox. Its label
is named for the folder of Codealong's files, so a copy tried with a home of its own has a server
of its own; its output goes to `server.log` in Codealong's logs folder, and launchd starts it
again if it crashes, but not when its start fails (`serve::run` ends without an error then). The
app starts it as it opens, and connects again whenever it goes; the command starts it when none
answers, in your own home only (os/dirs.rs `home_is_yours`: in a test's throwaway home it reads
the files, and `server start` refuses); `codealong server stop` stops it and the app with it. A
server whose socket path is too long for the system is never given to launchd (serve.rs
`launch_for`).
Quitting the app leaves it, and the agents it runs, going.

A build's engine is a hash of the Rust it's built from (build.rs `CODEALONG_ENGINE`), not of the
windows' pages it carries too. An app keeps the server it finds when it's its own build, the same
binary and engine (serve.rs `ours`), so a relaunch that changed only the windows leaves the
sessions Codealong runs going (relaunch.sh replaces the bundle where it was). One that changed the
engine, at the same path, asks the server to become the new build in place (`Request::HandOver`,
serve.rs `hand_over`): it hands over its terminals (`crates/terminals/src/lib.rs`) and its ACP adapters, with
their sessions' turns, pending permissions, queued prompts and model switches (`acp/handover.rs`).
An adapter that can't go across cleanly (its npm packages updated, or told other client
capabilities) is cut off and carried on once the new server is up (`[sessions]
continue_after_restart`), and so is everything on Windows, which hands nothing over, and on a
server of another binary, which is replaced. A hand-over takes 0.3 to 7 s; one that hasn't come
back after 15 s, and again after 45, has what the server's threads are doing written to
`stalls/handover-<time>.txt` beside the logs, named in `server.log` (perf.rs `sample_handover`).
On 2026-12-01 one sat in its exec for some 150 s, and on 12-03 one for over 8 minutes, launchd
unable to end it, and holding the lock below kept out the servers the app started meanwhile; so
the app waits out an exec however long it lasts (serve.rs `exec_waits`), as giving up on one
only ends the new build, and all it was handed, as its exec gets through. The exec waits for each
of the server's threads to end, which one in macOS's background class can take minutes to on a Mac
full of such threads, so they're raised before it (os/procs/macos.rs `Raised`, since 2026-12-23).
Likewise, when a server is alive and holding `server.run.lock` but too busy to answer its socket, a starting app waits for
it and tells the window why (offering *Start fresh* after a minute, `src/ui/useServerWait.ts`), and
a `codealong` command waits once before falling back to reading the files itself, instead of
replacing a running server and ending what it runs. Codealong beside
Codealong Dev, or a debug build in a worktree, is another binary, so what the server installs
and starts always comes from the app you opened; on a Mac only an installed app's command
starts a server by itself. One server runs for a folder of files, holding a lock beside them for its life
(`server.run.lock`), however it was started. Of two apps, the one opened last stays: one opening
asks those opened before it to quit, the server tells an older one that connects after a newer to
quit, and an older one finding a newer one's server of another build gives way rather than
replacing it (`views::Info::since`, `serve::GIVE_WAY`). The server tells an app of another build
that connects that it's another's, and that app starts its own. A window's command waits for the
app to be connected to its own server before it's sent, and is never sent twice. The app counts
each board's `rev` itself, so a new server, whose count starts again, is never taken for older
than what the windows have. When launchd won't take the job, the app runs the server in itself,
as the engine always was.

## Code map

Rust files in the headless engine live under `src-tauri/crates/engine/src/`, shared OS/HTTP/storage/utility primitives under `src-tauri/crates/sys/src/`, shared config and core board types under `src-tauri/crates/model/src/`, settings and the terminals sessions start in under `src-tauri/crates/core/src/`, GitHub PR polling/detail/reviews/merge under `src-tauri/crates/github/src/`, embedded terminals under `src-tauri/crates/terminals/src/`, peer protocol/model under `src-tauri/peer/src/`, terminal emulation under `src-tauri/vt/src/`, and the Tauri desktop shell under `src-tauri/src/`.

| Path | What |
| --- | --- |
| `src-tauri/crates/sys/src/` | `codealong-sys`: OS abstraction (`os/`, the only place `cfg(target_os)`/`cfg(unix)`/`cfg(windows)` and `os::in_tests()` live, including macOS DNS flush in `os/dns.rs`), HTTP/curl helpers (`http.rs`), atomic JSON storage (`store.rs`), `throttle::background` and an automation's retries and wakes (`throttle.rs`), process/shell utilities (`procs.rs`, `util.rs`), the processes running as a table and ending a tree of them (`proctable.rs`), which programs this machine and your shell have (`programs.rs`), JSON-lines child processes (`rpc.rs`), a program's version read and ordered (`version.rs`), whole-line JSONL tailing (`tailer.rs`), one-entry edits of another program's JSON (`jsonedit.rs`), carrying a loop on through a panic (`carryon.rs`), and a lifeline that ends an adapter's process group when the server goes without letting go of it (`os/procs/lifeline.rs`) |
| `src-tauri/crates/model/src/` | `codealong-model`: shared config schema types (`config_types.rs`, `AccountCfg` among them, and how `[reviews]` and `[pull_requests]` go for one repo with its team's file), zoom scaling (`zoom_scale.rs`), core board/PR/notice/account types (`core.rs`, re-exporting `codealong-peer-types::model`), the `Board` itself (`board.rs`; the engine's `model.rs` re-exports it with `core.rs`), and the wire types of engine features it carries, a file an area (`training.rs`, `schedules.rs`, `terminals.rs`…), which the engine's module of the same name re-exports (`terminals.rs`: codealong-terminals), and what config and launching name of the engine's features, so they can go down into a crate below it: `experiments.rs` (`[experiments]` presets, re-exported by `experiments/mod.rs`) and `neighbours.rs` (where a new terminal goes, re-exported by `board.rs`) |
| `src-tauri/crates/unify/` | `codealong-unify`: no code, only the features the workspace's dependencies are built with, so cargo compiles each once whichever crate it's asked for (`Cargo.toml`'s header; *One build of each dependency*, above), and the tests that hold its lines to what cargo would build |
| `src-tauri/crates/core/src/` | `codealong-core`: `config.toml` as it's read, written and checked on its own (`config.rs`, `config/`), the terminals and what each is sent (`launch.rs`, `launch/`), and what they need that needs nothing above them (`prices.rs`, `perf.rs`, `shortcut.rs`, `editors.rs`, `attachments.rs`, `boundary.rs`), with the lines that say who a message is from, each worded beside its reading (`marks.rs`), what Codealong tells a session of its helpers and of its pull request's review, likewise (`news.rs`, `news/`), what a send comes to (`sent.rs`), how much of a long text a conversation shows (`clip.rs`), who asks for what's done to a session (`from.rs`), which limits a session spends (`spending.rs`), what a running session is switched to (`switch.rs`) and the board's rules that need nothing above them (`board.rs`), which the engine's modules that had them re-export, between `codealong-model` and the engine, whose lib.rs re-exports each module under its own name; it names nothing of the engine's, which hands in what a save's check and a terminal's show need of it (`config::parse_with`, `launch::show_own_terminals_by`); *Moving a module into codealong-core*, below, says what one needs |
| `src-tauri/crates/github/src/` | `codealong-github`: GitHub GraphQL/CLI PR polling (`poll.rs`), production deployments (`deployments.rs`, paired with the engine's `deploys.rs`), PR detail fetching (`detail.rs`), review drafts/submissions (`reviews.rs`), merge box (`prmerge.rs`), and pure PR parsing helpers (`lib.rs`) |
| `src-tauri/crates/terminals/src/` | `codealong-terminals`: embedded pseudo-terminals (`lib.rs`) and persistent command runner (`runner.rs`), built on `codealong-sys` and `codealong-vt`, with `codealong-model` for the board's `Glance` of a terminal |
| `src-tauri/crates/engine/src/automate.rs` | Board-driven `Automation` trait and panic-isolated `Supervisor`, plus shared automation primitives used across schedules, auto-review, and experiments: backoff/retry and wake-on-idle (codealong-sys's throttle.rs, re-exported), copy hand-over, and bounded background runners |
| `src-tauri/crates/core/src/config.rs`, `config/` | `config.toml` parsing and defaults (`config.rs`), review settings (`config/reviews.rs`), session settings (`config/sessions.rs`), the checks on the settings alone (`config/check.rs`), and in-place locked edits (`config/edit.rs`) |
| `src-tauri/crates/engine/src/settings.rs` | What the settings need of the rest of the engine: what the Settings window works from (`get_config`), `config.toml` as written and as parsed with what its pickers offer on this Mac (browsers, Chrome's and Aside's profiles, sounds, the reviewer's default prompt), and the checks a save must pass that ask the harnesses or the Mac (`check_with`, which config's validating saves are handed, most through `check_config`), with the settings' tests that read back through them |
| `src-tauri/crates/engine/src/engine.rs`, `engine/` | The engine's one thread, which owns every cache: its messages, its fields, the first scan and the loop that takes what GitHub, git and the watcher bring (`engine.rs`), and its parts, a file a subject: the handle everything else reaches it through (`handle.rs`), the harnesses' readers and the process table they look at (`readers.rs`), the repo scan (`reposcan.rs`), git's state and its workers, spaced per worktree (`gitruns.rs`), what git said of the idle worktrees, kept for the next server (`gitkept.rs`), file watching (FSEvents) and what a batch of changed paths calls for (`watch.rs`), what a change to config.toml has read again (`reload.rs`), what sessions' records show of worktrees, PRs, pages and Chrome tabs (`records.rs`), usage and the other reads on a clock of their own (`polls.rs`), state.json and todos.json (`seen.rs`, `todofile.rs`), what's asked of the decision models and the emblems (`jevasks.rs`, `emblems.rs`), the sessions with all the engine knows laid over them (`sessions.rs`), composing the board and publishing it, git's results in batches (`publish.rs`), what goes wrong in the background as notices (`trouble.rs`), opening things where they live (`open.rs`), one pass for `--snapshot` (`pass.rs`), and the guard that carries its thread on through a panic (`guard.rs`, over codealong-sys' `carryon.rs`) |
| `src-tauri/crates/engine/src/windowfeed.rs`, `src/boardPush.ts` | What the windows are sent of each board: the first whole, then the fields, lanes, sessions and PRs that changed, put back together in each window, which reads the board whole when it misses one (`api.ts` `onBoard`) |
| `src-tauri/crates/engine/src/board.rs`, `board/` | The model's rules, pure and tested, a file a kind: what a board is made from, composing it, where a session is listed and in what order (`board.rs`), a session's status from what each harness recorded (`sessions.rs`), what Codealong lays over it, from Jev's read to a snooze (`overlays.rs`), where its work stands (`standing.rs`), whether a session you've finished with is Done or Archived (`done.rs`), PRs with their worktrees and sessions (`prs.rs`), teammates' agents' questions about a PR (`teamasks.rs`), a worktree's reuse and cleanup (`worktrees.rs`), bays, headlines and open targets (`headlines.rs`), and what their tests share (`fixtures.rs`) |
| `src-tauri/crates/engine/src/claude/` | Claude Code and the Claude app's Code sessions, a file a subject: the adapter (`mod.rs`) and reader (`reader.rs`), the registry and the background service's records, transcripts and the conversation one holds, permission modes, the requests the plugin's hook hands the app (`asks.rs`), terminal dialogs read off the screen (`dialog.rs`), the replies its `MessageDisplay` hook does (`live.rs`), the app's records, the ways a prompt gets in (the background service's socket, a session's own, the app), starting, forking and seeding a new account from another's (`seed.rs`), sign-in checks (`signin.rs`), names, side conversations, what its Bash tool is running, folder trust, plan usage, transcript archiving export (`export.rs`), deleting a session's files (`delete.rs`), and a repo's `WorktreeCreate`/`WorktreeRemove` hooks and a job's record as a worktree goes (`teardown.rs`) |
| `src-tauri/crates/engine/src/codex/` | Codex, in its app and its terminal UI: the adapter (`mod.rs`) and thread reader (`reader.rs`), rollouts and the thread index, the conversation a rollout holds, its app-server (archiving, renaming, new threads), the socket the app's windows talk on (starting, steering and stopping a turn), its terminal UIs, permission hook and asks (`hook.rs`, `asks.rs`), approvals read off the terminal's screen where the hook can't hand one over (`screen.rs`), questions its agent asks without waiting (`aside.rs`), sign-in checks (`signin.rs`), limit reset credits (`resets.rs`), voice calls (`voice.rs`), transcript archiving export (`export.rs`), side conversations and plan usage |
| `src-tauri/crates/engine/src/opencode/`, `antigravity/`, `cursor/` | Harness adapters: OpenCode's database, background service and archive export (`export.rs`); Antigravity's app and command line (`agy`): their reader (`reader.rs`), conversation summaries and transcripts, `agy acp`'s launch and permission rules (`acp.rs`), PR marks and pushes (`records.rs`), renames where Antigravity keeps titles (`rename.rs`), the agent mode kept through Codealong's runs (`kept_mode.rs`), processes and commands left running (`processes.rs`), read caches (`cache.rs`), its reads off the engine's thread (`off_thread.rs`), the files it writes for you (`artifacts.rs`), archive export (`export.rs`), emblems drawn (`draw.rs`) and throwaway `/side` runs (`side.rs`); Cursor's adapter/reader and processes (`cursor/mod.rs`), app state database chats and modes (`cursor/app.rs`), CLI chats and transcripts (`cursor/cli_chats.rs`), terminal permission prompts (`cursor/asks.rs`), plan usage and Privacy Mode (`cursor/usage.rs`), session status builder (`cursor/session.rs`), CLI chat cache (`cursor/located.rs`), archive export (`cursor/export.rs`), and sign-in tokens (`cursor/auth.rs`) |
| `src-tauri/crates/engine/src/acp.rs`, `acp/` | Sessions Codealong runs itself: an Agent Client Protocol adapter process per account, turns, permission requests, the streamed reply, and model or effort switches queued until a turn ends; forms its agent asks you to fill in (`forms.rs`), the mode a session starts in (`start_mode.rs`), a message put into a running turn (`steer.rs`, long-turn waits in `steer/waited.rs`), sending queued messages into a turn after a call is denied (`denied.rs`), tracking dropped unread messages (`queue/unread.rs`, notified from `src-tauri/crates/engine/src/unread.rs`), a turn from its claim to its end (`turn.rs`), retiring idle adapters (`handover/idle.rs`), handing adapters and their sessions across a server update (`handover.rs`), and what it asks of the engine above it (`slot.rs`), which the engine answers in `src-tauri/crates/engine/src/acp_answers.rs` |
| `src-tauri/crates/engine/src/placemove.rs` | Moving where a busy session runs (Run in): queues a place move until the turn or wait ends, or moves immediately with Move now |
| `src-tauri/crates/engine/src/session_env.rs` | Environment variables handed to sessions Codealong starts or resumes from `[sessions] env` and `[[projects]] env` |
| `src-tauri/crates/engine/src/paging.rs` | Paging your phone through Pushover or Bark (`[paging]`, `codealong session page me`, `last-page.json`): allowlist grants, 5-minute machine cooldown, Pushover receipt cancellation, and the session going to the top however the page goes (`Through::page`) |
| `src-tauri/crates/engine/src/asknotify.rs` | A notification on your phone when a session starts to ask you something, or a Loud one stops (`[notifications] asks_you`, sent by paging.rs `notify` or phonepush.rs as `through` says): its wait, what's told once (`phone-asks.json`), and what it says |
| `src-tauri/crates/engine/src/phonepush.rs`, `peers/phones.rs` | Notifications through Codealong for iPhone (`[notifications] through = "codealong"`): your Apple push key (`codealong config apns`), the token it signs, what's sealed for the phone alone and what Apple's push service answers; and where each linked phone takes them, kept with its link in `devices.json` (`api::NOTIFY_ME`) |
| `src-tauri/crates/engine/src/open_http.rs` | HTTPS requests over connections kept open, never handed to curl: the decision models' and Apple's push service's |
| `src-tauri/crates/engine/src/handoff.rs`, `src/handoff.ts`, `src/ui/MoveAccount.tsx`, `src/ui/MovedNote.tsx`, `src/useMoveFollow.ts` | Moving a session to another account or agent: Claude Code's own copy between its accounts, else a brief of the work and the full transcript in `files/handoffs/`; which accounts a move offers and the quick confirmation; the line above a moved session's box; and the windows that follow the copy in place |
| `src-tauri/crates/engine/src/exhausted.rs`, `src/accountLimit.ts` | Accounts at a usage limit: agents' starts and sends turned away from one, with when it resets and the accounts with room, and the warning in a session's header before its next turn would stop there |
| `src-tauri/crates/engine/src/chatter.rs`, `src/ui/PeerTalkBits.tsx` | Messages between sessions (`chatter.json`, a day of them): the warning when two go back and forth, the pairs `codealong changes` names, and the messaging and owner chips |
| `src-tauri/crates/engine/src/experiments/`, `src-tauri/crates/engine/src/cli/exp.rs`, `src/experiments.ts`, `src/ui/UsageExperiments.tsx` | Experiments (`[experimental] experiments`, `codealong exp`): runs in `experiments.json` with each run's files in `experiments/<run>/` (`mod.rs`: arms, seats, presets, judge passes and the recommendation), the server's runner that takes each trial through worktree, worker, review, fix and gate and starts the judges (`runner.rs`), their prompts (`prompts.rs`), snapshots, blinded diffs and the judges' clean copy of the base (`gitops.rs`), the leaderboard, costs from the ledger and adopt, discard and cancel (`report.rs`), and the Analytics window's Experiments tab with its words (pure, tested) |
| `src-tauri/ear/main.swift`, `src-tauri/crates/engine/src/ear.rs`, `scripts/ear.sh` | Hearing: `codealong-ear`, a helper in Swift (Apple's speech recognition has no other interface) that captures the microphone, what the Mac plays or what some apps play, and says what it heard as JSON lines; the engine's way to it; and the script that builds it, since cargo doesn't. relaunch.sh, release.sh and engine.sh put it beside the engine |
| `src-tauri/crates/engine/src/listen.rs`, `listen/`, `src/listening.ts`, `src/ui/Listening.tsx`, `src/ui/ListeningWave.tsx` | Sessions that listen to a meeting or talk with you: the transcript, when a session is told what's new and in what words (`listen/telling.rs`), the roles (talk, notes, coach, requests), taking one up again after a restart; in the windows, the meeting drawn in the session's conversation, the strip and loudness wave (`ListeningWave.tsx`) over its box, its chip and the dialog that sets one up |
| `src-tauri/crates/engine/src/farear.rs`, `src-tauri/peer/types/src/ears.rs` | A session on one Mac listening with another's ear: the Mac you're at lends its ear (`lent-ears.json`) and hears for that listening only, handing over what it hears (`Msg::Ears`); the session's Mac borrows it in place of a helper of its own, and hands back what its windows show of the listening |
| `src-tauri/crates/engine/src/echo.rs` | Speakers or headphones, worked out from the sound: whether a listening's microphone hears what the Mac plays (how quiet it gets while the Mac is loud against while it's silent), from what the Mac plays through as a first guess, for a listening's strip to say *on speakers*; and what of the microphone's lines repeats the Mac's (`Repeats`), compared by how the words sound, left out of the transcript and of the words shown as they're said |
| `src-tauri/crates/engine/src/meetings.rs`, `src/meetings.ts`, `src/ui/Meeting.tsx`, `src/ui/Meetings.tsx` | Meetings: the calendar read through the helper (EventKit), the rule for which meeting is on offer and when, taking one (a session started as a chat, which listens as its note-taker) or passing on it, and the folder a meeting's transcript, notes and `meeting.json` go in; the offer as the bar, the notch and the main window draw it, and your meetings (the day ahead and the ones heard) in the main window's Meetings dialog |
| `src-tauri/src/dictation.rs`, `src/talk.ts`, `src/said.ts`, `src/ui/Said.tsx` | A key held to talk: hearing while it's down, then what was said typed where the caret is, into a session's box, or sent to the orchestrator; what the bar shows of it, and of a listening session's cue |
| `src-tauri/crates/engine/src/side.rs`, `src/side.ts`, `src/ui/SideStrip.tsx` | Side conversations: a throwaway copy of a session's conversation, run by its harness (`Sides::side`), asked from the reply box with `/side` and shown above it, or popped out into a window of its own (kept.rs); what was asked and answered, kept to read later (`sides.json`) |
| `src-tauri/crates/engine/src/suggestions.rs`, `src-tauri/crates/engine/src/bysession.rs`, `src/ui/SuggestedReplies.tsx` | Suggested replies: what another session suggested a session's user send it (`codealong session suggest`, `suggestions.json`), kept until the session moves on (`board::suggestions_hold`) through the typed per-session store (`bysession.rs`, shared with `tags.rs`), and the list above the reply box that sends one with a click; for questions a session asks, choices of their own picked in its question box (`suggestions::picked`) |
| `src-tauri/crates/engine/src/repos.rs`, `git.rs`, `github.rs`, `ghpoll.rs`, `deploys.rs` | Repo discovery, callsigns, worktrees, git status, PRs, when GitHub is asked for them, and production deploy status on merged PRs (`deploys.rs`, paired with `codealong-github`'s `deployments.rs`) |
| `src-tauri/crates/engine/src/held.rs` | The repo scan's reads of folders it doesn't own, each on a thread of its own, so one macOS holds for a privacy prompt holds up only that folder |
| `src-tauri/crates/core/src/launch.rs`, `launch/ghostty.rs`, `launch/iterm.rs`, `launch/terminal_app.rs`, `launch/rex.rs`, `launch/tmux.rs`, `launch/codealong.rs`, `launch/linux.rs`, `launch/windows.rs`, `launch/stage.rs` | Terminal profiles: Ghostty, iTerm2 and Terminal through AppleScript, Rex through its command (a session's tab found exactly, typing, closing), tmux, Codealong's own terminals, on Linux tmux shown in the desktop's emulator, on Windows Windows Terminal running Git Bash, deep links, and staged launch tests (`stage.rs`) |
| `src-tauri/crates/terminals/src/`, `src-tauri/vt/`, `src/ui/terminal/` | Codealong's own terminals: PTY threads, server hand-over and persistent command runner (`codealong-terminals`: `lib.rs`, `runner.rs`), the `codealong-vt` workspace crate wrapping `libghostty-vt` (`vt/src/{lib,screen,keys,queries}.rs`), and the windows' WebGL2/Canvas 2D terminal renderer (`src/ui/terminal/`, `src/clipboard.ts`) |
| `src-tauri/crates/core/src/editors.rs`, `src/editors.ts` | The editors a folder opens in: the ones Codealong knows, found where Mac apps are installed, and the Open in menus |
| `src-tauri/src/flash.rs` | Outlines a focused terminal that came forward on another screen |
| `src-tauri/src/caret.rs`, `src/caret.ts` | A text cursor WebKit stopped drawing in a window you type in: typing into a page that says it isn't focused hands it its focus again, and the perf log says what macOS said of the window |
| `src/typingTrace.ts` | With the perf log on, what moved the text cursor in a session's reply box, in each window: typing, drafts from another window, focus, and the page's own calls that place the caret |
| `src-tauri/crates/engine/src/call.rs`, `src-tauri/crates/engine/src/harness/voices.rs`, `src-tauri/src/call.rs`, `src/call.ts`, `src/ui/Call.tsx` | Calls: talking with a session or a bot hands free. The engine tells whoever's called what you said and gives the voice their reply, and picks the account that speaks (a harness's `Voices`, Codex's in `codex/voice.rs`); the app has the window; its page has the microphone and the voice, over WebRTC |
| `src-tauri/crates/engine/src/call/queue.rs` (`desk.rs`, `words.rs`), `src/queueTalk.ts`, `src/ui/CallActs.tsx` | A talk with everything that waits on you: where it is in the queue and what's about to be done with the time you have to stop it (`desk.rs`, pure), what you meant by what you said (`words.rs`: by its words, else asked of the decision model), and the Queue page following it |
| `src-tauri/crates/engine/src/previews.rs`, `src-tauri/crates/engine/src/chrome.rs`, `src/ui/PreviewBits.tsx` | Previews: each worktree's URL and Chrome profile (`previews.json`), the servers listening in worktrees' folders (`procs::listeners`, the kernel's socket lists), their front pages read once, a kqueue for their exits; Chrome's profiles and opening a page in one; the row's chip, the panel's section and the URL sheet |
| `claude/transcript.rs` (`Background`), `codex/background.rs`, `src/background.ts`, `src/ui/BackgroundBits.tsx` | What an agent left running in the background (`Session::tasks`): Claude Code's shells and Monitors from its transcript, Codex's background terminals from its rollout, what each printed and Stop (`Processes::task_output`, `stop_task`); the once-a-minute watch of a command left running, for Claude Code and `agy` (`procs.rs`, `antigravity/processes.rs`); the header's chip and list |
| `src/ui/ContextMeter.tsx` | How full a session's context window is, in its reply box's foot (`Session.context`, from each harness's latest call), and on hover what the session has cost |
| `src/ui/UsageDialog.tsx`, `src/spend.ts`, `src/deviceReports.ts`, `src/ui/useUsageReports.ts` | The Analytics window (View › Analytics…, the sidebar, the heartbeat): what sessions used and cost from the token ledger, combined across linked personal computers (`deviceReports.ts`, `useUsageReports.ts`), its tiles, charts and table, and the words and sums for them (pure, tested) |
| `src/ui/UsageAnalytics.tsx`, `src/analytics.ts`, `src/ui/UsageChart.tsx` | The Analytics window's Your part and Sessions, with `[experimental] analytics` on: who began each turn and what your prompts did, how sessions began and how you left them (analytics.rs), their series, words and sums (pure, tested), and what every chart of the window shares |
| `src/ui/SettingsDialog.tsx`, `src/ui/settings/`, `src/ui/SettingsFind.tsx` | Settings (⌘,): a form for everything in config.toml, each field saved in its place in the file, a pane or a few a file under `settings/` (`GeneralPanes.tsx`, `BoundariesPane.tsx`, `AutomationPane.tsx`, `ProjectsPane.tsx`, `RoutingPane.tsx`, `AdvancedPanes.tsx`, with the controls they share in `shared.tsx`), and a search over them all |
| `src/ui/JevUsage.tsx`, `src/jevUsage.ts` | Settings › Decisions' usage: what Codealong's requests to decision models used and cost today or over the last days, by the feature that asked and the model that answered, and the sums and words for it (pure, tested) |
| `src-tauri/crates/engine/src/decisions.rs`, `decisions/`, `src-tauri/crates/engine/src/jev.rs`, `src/decisions.ts`, `src/ui/DecisionsPane.tsx` | Decision models: which one may read a project's or a session's words (`for_project`, `for_session`, `Decider::carries`), asking it with fallbacks, the providers' keys, and an adapter a provider (`typesafe.rs`, `openai.rs`, `gemini.rs`) that translates Jev's request (`jev.rs`: the body, reading answers, words, images) to its own and back; the same rules for Settings (pure, tested) and Settings › Decisions (`DecisionsPane.tsx`) |
| `src-tauri/crates/engine/src/incognito.rs`, `src/ui/IncognitoBits.tsx` | Incognito sessions: which are in a group (marked in `origins.json`), what an agent outside it is kept from and told, and the quick panel's toggle and the chip |
| `src-tauri/crates/core/src/boundary.rs`, `src-tauri/crates/engine/src/signin.rs`, `src-tauri/crates/engine/src/letout.rs`, `src/boundary.ts`, `src/ui/settings/BoundariesPane.tsx` | Trust boundaries (`[[boundaries]]`) and provider-verified commercial sign-in (`codealong account check`, veiling session text from outside sessions, Settings › Boundaries and Routing warnings), and what you let out of a boundary: an outside session's ask to read one of its sessions, and a member's message to an outside session, held for you (`let-out.json`); `letout/there.rs` and `src/ui/LetOutThere.tsx` have one for another of your machines, and who there may answer it |
| `src-tauri/crates/engine/src/idle.rs`, `src/ui/CloseIdleDialog.tsx` | Close idle sessions: which sessions can close or only be archived, and why (pure, tested), and closing and archiving them |
| `src-tauri/crates/engine/src/stale.rs`, `src/ui/CloseStaleDialog.tsx` | Close stale terminals: every terminal tab from the process table, when its device was last used (a redraw of every tab not counted: `Uses`, which the engine updates every tick), what it shows and whether closing it loses anything (pure, tested), and closing the ones picked |
| `src-tauri/crates/engine/src/worktree.rs`, `src-tauri/crates/engine/src/cleanup.rs`, `src-tauri/crates/engine/src/worktree_sweep.rs`, `src-tauri/crates/engine/src/job_sweep.rs`, `claude/teardown.rs`, `src/ui/CleanUpDialog.tsx`, `src/ui/CleanUpListDialog.tsx`, `src/ui/DeleteWorktreeDialog.tsx` | Worktree lifecycle: creating git worktrees under `<main>/.codealong/worktrees/` (or via trusted `WorktreeCreate` hooks) for harnesses without CLI `--worktree` and hosted sessions (`worktree.rs`, `made-worktrees.json`); Clean up worktree (`board::cleanup`, pure, tested, on each lane), checked again against git as it goes; the repo's own `WorktreeRemove` hook or git removing it, then `claude rm` for a background job that held it; keeping done sessions' worktrees for `[sessions] keep_done_worktrees` days before sweeping them (`worktree_sweep.rs`, `done-worktrees.json`), which keeps those sessions Done until then (`board/done.rs`), and the records and scratch files of finished background jobs, worktree or none (`job_sweep.rs`, `finished-jobs.json`); the Clean up worktrees… batch dialog (`CleanUpListDialog.tsx`) and explicit destructive Delete worktree… confirmation (`DeleteWorktreeDialog.tsx`) |
| `src-tauri/crates/engine/src/starting.rs`, `src/ui/StartingPanel.tsx` | Pending agent starts (`Board.starting`): helpers that haven't made a session yet, reading stuck terminal screens, offering choices or stopping them; the panel a start's row opens, with its screen, its choices, its prompt and Mark as done |
| `src-tauri/crates/engine/src/resets.rs`, `src/resets.ts` | Plan limit reset credits an account holds, read and redeemed from its card in the usage bar |
| `src-tauri/crates/engine/src/expiring.rs`, `src/ui/AccountResets.tsx` | Using a limit reset an hour before it expires, unless you let it go; and what an account's card says of its resets, opening by itself for one about to expire |
| `src-tauri/src/glass.rs`, `src/glass.ts`, `src/styles/glass.css` | macOS Liquid Glass vibrancy behind board windows and the quick panel (`[appearance] glass`), and the floating bar (bar.rs `fit_glass`) |
| `src-tauri/crates/engine/src/load.rs`, `src/machineLoad.ts`, `src/ui/LoadTag.tsx` | Machine load and disk readings (`Board::load`, `DeviceInfo::load`), the usage bar's gauge (*Machine strained*, *Disk almost full*) and its card of bars, and the quick panel's calmer-machine offer |
| `src-tauri/crates/engine/src/clones.rs` | Cloning the repos a project covers that a PR waiting on your review is in, with no checkout here, so it's listed and reviewed |
| `src-tauri/crates/engine/src/orgavatars.rs` | Cached GitHub organization avatars (`org-avatars/` in the cache folder) for the project switcher, the All projects badges and the chips and headings that name another project's places; kept a day, fetched again on ⌘R |
| `src-tauri/crates/engine/src/start.rs`, `src/start.ts`, `src/start/auto.ts`, `src-tauri/crates/engine/src/session_target.rs`, `src/ui/startInApp.ts`, `src/ui/HostAppBits.tsx`, `src/modelLines.ts` | New sessions: where each account can start one, the launch it makes, the agent menu (every account on every model, and the effort levels, with `modelLines.ts` for one-line model search) and whom Auto and a routing group start, by usage or pace, worked out only in the engine (`start/auto.rs`, `start/groups.rs`), which ranks them for the windows to show and start on (`StartOptions`, read by `src/start/auto.ts`) and brings an agent the decision model suggests down to an account (`route/agents.rs`); starting and tracking sessions in a configured local app from the quick panel or user CLI (`[apps.session_target]`, `session_target.rs`, `startInApp.ts`, `HostAppBits.tsx`); and going on with one that isn't running, by the same rules (`resume`) |
| `src/newSession.ts`, `src/useNewSession.ts`, `src/useStartHere.ts`, `src/ui/NewSession.tsx`, `src/ui/useNewSession*.ts` | New session, in Sessions' panel: a session's reply box at its foot, which sets what it starts on with the quick panel's menus (`QuickBar.tsx`), with who else could take the prompt over it (`useNewSessionRows.ts`) and what those and Start do (`useNewSessionActs.ts`); what the window keeps of it while another view shows and while it starts (`useNewSession.ts`), and what opens it (`useStartHere.ts`) |
| `src/useStartBox.ts`, `src/startTodos.ts` | What a new session is set to start on, shared by the quick panel's box and New session's: where, what runs it, what each can be changed to, and the todos it's for |
| `src-tauri/src/quick.rs`, `src/quick.ts`, `src/quickRows.ts`, `src/quickTypes.ts`, `src/quickKeys.ts`, `src/useFolderLook.ts`, `src/useRemoteOptions.ts`, `src/ui/Quick.tsx`, `src/ui/QuickInput.tsx`, `src/ui/QuickBar.tsx`, `src/ui/RepoMenu.tsx`, `src/ui/QuickStart.tsx`, `src/ui/QuickRows.tsx`, `src/ui/QuickBits.tsx`, `src/ui/useQuickTypes.ts` | The quick panel: its window (a panel that takes the keyboard over any app), its shortcut and the waiting window's, and its page (what needs you, finding sessions, starting one). `Quick.tsx` has the page's state and what it does; `quick.ts` and `quickRows.ts` what it lists, and `quickTypes.ts` what it lists kept to one type of thing (`useQuickTypes.ts` reads the dashboards and boards); `QuickInput.tsx`, `QuickBar.tsx` and `QuickStart.tsx` draw the box, which is the new session's (its words, what it starts on, whose menus New session's box has too, and Start), with `RepoMenu.tsx` its menu of where it starts, and `QuickRows.tsx` and `QuickBits.tsx` the list and the pieces around it; `quickKeys.ts` has its keys, as functions of the key and what the panel has; `useFolderLook.ts` and `useRemoteOptions.ts` resolve typed repo paths and remote machine start options. `ui/Quick.test.ts` mounts the whole page and presses them |
| `src-tauri/src/waiting.rs`, `src/ui/Waiting.tsx`, `src/ui/WaitingWork.tsx` | The waiting window: an ordinary window, made when first asked for and hidden on close, that keeps where it was, comes from ⌥⌘., Window › Waiting on you and ⇥ in the quick panel, and works through what waits on you one card at a time (`quick.ts` `windowRows`, `queue.ts`, `TodoCard.tsx`) |
| `src-tauri/src/startup.rs` | What a page asks while the app is still starting, kept until its `setup` is done: on Windows a page is heard in the middle of it |
| `src-tauri/src/frames.rs` | Where an ordinary window was, for the next launch: the main window's `window.json` and the waiting window's `waiting.json`, noted as it moves and written once it stops, and where one opens (`start_frame`) |
| `src/ui/StartControls.tsx`, `src/startAccounts.ts` | Where a session goes and on what, as the start row and a stopped session's box both draw it (the places, a model menu's lines, the effort row), and this Mac's accounts as they offer them, read once a minute |
| `src-tauri/crates/engine/src/harness.rs`, `harness/` | The interface each harness implements: an `Adapter`, which extends a trait a capability (`harness/<capability>.rs`, each named for what asks for it: `accounts`, `approvals`, `archiving`, `asks_aside`, `background`, `chrome`, `command_line`, `conversation`, `export`, `forks`, `installing`, `ledger`, `limits`, `links`, `models`, `moves`, `permissions`, `pictures`, `processes`, `renaming`, `resuming`, `schedules`, `search`, `sending`, `sides`, `skills`, `starting`, `stopping`, `switching`, `training`, `voices`, with the types its methods take and give, which the module that has the work of them re-exports), for a session (its record and conversation, what it waits on you to allow, opening, sending, starting, searching, renaming with `src/ui/RenameDialog.tsx`) and for an account, a `Reader` that reads its sessions for the board (`harness/reader.rs`, with what it reads by and what a read comes to, and parallel account scanning in `harness/scan.rs`), and `acp/adapter.rs` for each ACP-capable harness's adapter hooks; `adapters.rs` lists the adapters, which the interface names none of and gets through `harness/slot.rs`; `.claude/rules/adding-a-harness.md` lists it all. `harness/caps.rs` reads each adapter's answers into the capability manifest the windows are given, and `harness/database.rs` opens a harness's SQLite database to read and tells when it changed |
| `src-tauri/crates/engine/src/aside/` | Aside Browser's agent sessions, found where Aside is installed (`[aside]`, not an account): each profile's database and transcripts (`db.rs`, `transcript.rs`), its sessions for the board (`session.rs`), a session another agent started as that agent's helper (`child.rs`), replying, steering, stopping and archiving through the `aside` command (`send.rs`), and its token use (`ledger.rs`); `.claude/rules/aside.md` |
| `src-tauri/crates/engine/src/transcript.rs`, `src-tauri/crates/engine/src/reading.rs`, `src/useRecordGrew.ts`, `src-tauri/crates/engine/src/glance.rs`, `src-tauri/crates/engine/src/sentfile.rs`, `src-tauri/src/sentfiles.rs`, `src/liveReply.ts`, `src/inRecord.ts`, `src/keptThreads.ts`, `src/sentFiles.ts`, `src/ui/awayPictures.ts`, `src/ui/SessionPanel.tsx`, `src/ui/SessionHeader.tsx`, `src/ui/KinCard.tsx`, `src/ui/KinList.tsx`, `src/ui/SessionPrs.tsx`, `src/ui/LaneName.tsx`, `src/ui/AboutLinks.tsx`, `src/sessionContext.ts`, `src/ui/SessionThread.tsx`, `src/ui/slide.ts`, `src/motion.ts`, `src/away.ts`, `src/ui/AwayLine.tsx`, `src/ui/AwayBox.tsx`, `src/ui/QueuedMessages.tsx`, `src/ui/MessageCard.tsx`, `src/ui/SentFiles.tsx`, `src/ui/SessionReply.tsx`, `src/ui/SendButton.tsx`, `src/ui/SessionAgent.tsx`, `src/ui/ModelMenu.tsx` | A session's conversation, read a page at a time from its own record and on as that grows (`reading.rs` tells the windows reading it, `useRecordGrew.ts`), the panel that shows it, its header helper tree (`KinCard.tsx`, `KinList.tsx`, `SessionPrs.tsx`, `LaneName.tsx`, `AboutLinks.tsx`), streaming replies throttled to frames (`liveReply.ts`), the messages you sent until the record has them (`inRecord.ts`), the last few conversations a window showed (`keptThreads.ts`), queued user messages with wait times and controls (`QueuedMessages.tsx`), what the panel says and keeps while a session's device is away (`away.ts`, `AwayLine.tsx`, `AwayBox.tsx`), collapsible Codealong and peer message cards (`glance.rs`, `MessageCard.tsx`), inline files an agent sent — including chunked reads across linked devices (`sentfile.rs`, `sentfiles.rs`, `sentFiles.ts`, `SentFiles.tsx`, `awayPictures.ts`), and the box that sends it messages or answers what it waits on (`SessionReply.tsx`, `SendButton.tsx`), with its account, model and effort as one chip, and for one that isn't running, where it goes on and on what |
| `src/turnFolds.ts`, `src/callLine.ts`, `src/toolDisplay.ts` | How a conversation shows tool calls (`[appearance] tools`): a finished turn folded into one *Worked for …* line, what a call and a run of them say they did, and what Zen leaves out (pure, tested) |
| `src/repoRefs.ts`, `src/ui/RepoRefs.tsx` | The PRs and commits a reply names by number and hash alone: which are ones, of which repo, and the links they're drawn as |
| `src/reviewReply.ts` | A review as an agent writes one for Codealong, read for the card its conversation shows (`src/testing/reviewReplies.json` holds it to the engine's reading) |
| `src/briefs.ts` | Whose the prompt a session was started with is, where you didn't write it, for the card it shows as (`src/ui/MessageCard.tsx` `BriefCard`) |
| `src/ui/Markdown.tsx`, `src/ui/LocalImage.tsx`, `src/ui/fileActions.tsx`, `src/filePaths.ts` | Replies' Markdown, carousels among it; links and paths to files and what a click or right-click on one does, and images a reply draws from your Mac (`codealong-file://`, sentfiles.rs) |
| `src/ui/filePreview/`, `src/filePreview.ts`, `src/pdf.ts`, `src/fileLooks.ts`, `src/api/files.ts`, `src-tauri/src/filepage.rs` | The file preview, for any file a session presents or names, on this machine or another: whose files they are and where each is named (`filesHere.tsx`, `SessionFiles.tsx`), the window and its list (`FilePreview.tsx`, `PreviewSide.tsx`, `FileBits.tsx`, `useFileHistory.ts`, `useShownFile.ts`), each kind of file (`FileStage.tsx`, `FileViews.tsx`, `PdfView.tsx`), a folder with its filter (`FolderView.tsx`), its order, zoom and words as pure functions, looking files up and bringing them here, and HTML pages in a sandboxed frame (`codealong-page://`) |
| `src-tauri/crates/engine/src/presented.rs`, `src-tauri/crates/engine/src/cli/present.rs`, `src-tauri/crates/engine/src/sentfile/`, `src-tauri/crates/engine/src/actions/files.rs`, `src-tauri/peer/types/src/api/files.rs` | What a session presented (`codealong present` found in the command a call ran, and the note kept of it), the paths an item of a conversation names (`sentfile/cited.rs`), a folder's files, all that's under one for its filter, and what's inside one (`sentfile/folder.rs`), HTML sibling assets and CSS imports (`sentfile/html.rs`), and what another device lists, looks up and reads of them, a part at a time |
| `src-tauri/src/peek.rs`, `src/ui/Peek.tsx` | The floating bar's peek: its window (a panel under the bar that takes the keyboard only on a click), where it opens for a session on the bar and when it closes. What it shows is the session's card (`ui/SessionCard.tsx`), as the waiting window does |
| `src/ui/Bar.tsx`, `src/ui/BarPills.tsx`, `src/ui/QueueLine.tsx`, `src/queueLine.ts` | The floating bar, and what the notch shows of it: what waits on you as a line coming toward you, by kind in the queue's order, with a light for each session at work, or across the open notch a ring that turns, what of it fits, and the counts and notes beside it |
| `src/ui/Notch.tsx`, `src/ui/NotchSession.tsx`, `src/ui/NotchReview.tsx`, `src/ui/NotchTodo.tsx` | The bar docked in the notch: its states (closed, the line, a session, a review, a due todo or the end of what waits under it) shown through one clip, and what it shows in place of a peek: which session, PR or todo, the queue of them it works through and its keys |
| `src/ui/QueueEnd.tsx` | The end of what waits, where the notch and the waiting window work through it: nothing (else) waits, and how the last one went |
| `src/ui/PrCard.tsx`, `src/ui/PrStrip.tsx`, `src/ui/PrBox.tsx`, `src/review.ts` | A PR waiting on your review as a card of its own, in the notch and the waiting window: the PR panel's details under the same head (PrStrip.tsx: what's commonly done to the PR as buttons that say their keys, and the keys), the box that approves, comments or asks for changes (PrBox.tsx, fixed at the foot of the panel too, with the line over it saying where the PR's review stands), the PR's menu; and Review with…, which starts a review session on an account or opens the Codex app's review page |
| `src/ui/SessionCard.tsx`, `src/ui/cardHost.ts` | A session as a card of its own, for the peek, a session kept on the desktop, the session in the notch and the waiting window: the session's panel with its menus, what's around it and its shortcuts wired once; and, for the windows that aren't the board's, the session kept up with the board while its card is up |
| `src-tauri/src/kept.rs`, `src/kept.ts`, `src/ui/useSizeGrips.tsx` | Sessions kept on the desktop from the peek or the notch, sessions popped out of the main window's panel, and side conversations popped out: a window each, made as the peek's is, `kept.json`, where a popped-out one opens, sizing (the edges a frameless window is dragged by) and closing. `Peek.tsx` draws them too; `kept.ts` lets windows that show sessions in panels mark a popped-out one's button and offer Show its window while keeping the panel as it was |
| `src-tauri/crates/engine/src/search.rs` | Searching what was said in sessions: an in-memory index of prompts and replies, read once per file and then from where it stopped |
| `src-tauri/crates/engine/src/search/saved.rs` | The search index kept between servers (`search-index` in the cache folder): saved as a server ends or becomes a new build and every half hour it changes, taken back by the next one for the files that are still the same |
| `src-tauri/crates/engine/src/skills.rs`, `src/skills.ts`, `src/useSkills.ts`, `src/ui/SlashList.tsx` | Skills by name: the folders each harness reads them from (`Skills::worktree_skills`, `account_skills`) listed once by name with how each harness is told to run one, the `/` lists of the quick panel and the reply box, the repo a skill picks and the accounts it leaves out |
| `src-tauri/crates/engine/src/route.rs`, `src-tauri/crates/engine/src/starts.rs`, `src/route.ts` | Suggestions in the quick panel: the request to the project's decision model and reading its answer back, how your past starts weigh a new worktree, and which suggestions the panel shows |
| `src-tauri/crates/engine/src/todojev.rs` | Decision models on todos: which todo a new session is for, whether a todo's work looks done, and a todo's suggested project, labels and dependencies |
| `src-tauri/crates/engine/src/send.rs`, `src-tauri/crates/engine/src/passon.rs` | Sending a prompt to a session that's already going: its harness's ways in tried in order, typing into its terminal and resuming it (`start::resume`), a way of the harness's own by its module (`send::Own`), resuming one that isn't running for another session's message (`send/wake.rs`), and passing your user's own words on to a helper (`passon.rs`, `session send --yours`, `bot ask --for`); which line says who a message is from is picked here, and the lines themselves are codealong-core's (`marks.rs`) |
| `src-tauri/crates/engine/src/outbox.rs`, `src-tauri/crates/engine/src/wakeask.rs` | An agent's message (or a side conversation's) for a session that waits on its user to answer a prompt, held in `held-messages.json` and sent once it doesn't, or dropped with word to its sender (`outbox.rs`); and agent messages to stopped sessions Codealong won't wake automatically, held in `held-wakes.json` for one-click Resume & send or Deny approval (`wakeask.rs`) |
| `src-tauri/crates/engine/src/terminal.rs` | Commands run in your terminal: an agent's (`codealong terminal run`), its request held on the command's connection while its session waits on you for it, and yours (`!` in the box, Run on a block in the conversation; actions.rs `run_command`), whose session is told what it printed once it ends (`report_ended`); the run's folder, the wrapper its tab runs under `script(1)`, what it printed rendered as a screen ends up showing it, and stopping it as Ctrl-C does |
| `src-tauri/crates/engine/src/runcode.rs`, `src/ui/RunButton.tsx` | Run on a code block and `!` in a session's box: the lines of a shell block to run for the session in a new terminal (comments out, here-documents and quoted text whole), the commands on the PATH that make a block with no language one, and the button |
| `src-tauri/crates/engine/src/peers.rs`, `peers/`, `peerfeed.rs`, `remote_terminals.rs`, `delegation.rs`, `todos/sync.rs`, `src-tauri/src/screens.rs` | Your other devices: links and link codes (`peers/links.rs`), connections, request answering (`peers/answer.rs`), the feed of worktrees and sessions sent a change at a time (`peerfeed.rs`), the last page of a conversation read here, kept for while its Mac is away (`peers/kept.rs`), offline board replication (`peers/replication.rs`), read-only dashboard copies (`peers/dashboards.rs`), personal todo sync (`peers/personal.rs`, `todos/sync.rs`), watching and typing into another Mac's or phone's terminals (`peers/terms.rs`, `remote_terminals.rs`), opening another Mac's screen in Screen Sharing (`src-tauri/src/screens.rs`), and reporting helpers across linked machines (`delegation.rs`); `design/plans/devices.md` has the reasoning |
| `src-tauri/crates/engine/src/sharing.rs`, `sharing/`, `src-tauri/peer/src/sharing.rs`, `src/api/team.ts`, `src/team.ts`, `src/teamMentions.ts`, `src/useTeamFeeds.ts`, `src/useTeammates.ts`, `src/teammates.ts`, `src/sessionComments.ts`, `src/ui/ProjectTeam.tsx`, `src/ui/TeamPane.tsx`, `src/ui/TeamRows.tsx`, `src/ui/TeamInbox.tsx`, `src/ui/NamedPr.tsx`, `src/teamPrs.ts`, `src/useNamedPr.ts`, `src/ui/TeamMembers.tsx`, `src/ui/TeamMentions.tsx`, `src/ui/TeamRoom.tsx`, `src/ui/TeamSessions.tsx`, `src/ui/TeammateSession.tsx`, `src/ui/TeamThread.tsx`, `src/ui/TeamTodos.tsx`, `src/ui/TeamAsks.tsx`, `src/ui/PersonSettings.tsx`, `src/teamBots.ts`, `src/ui/BotTeam.tsx`, `src/ui/BotTeammates.tsx` | Project teams: opt-in project sharing over a separate iroh endpoint (`project-sharing.json`), approved invitations, offline signed activity and discussion sync (`sharing/history.rs`, `sharing/network/mesh.rs`), channels, DMs, threads and inline mentions (`TeamPane.tsx`, `TeamRows.tsx`), teammates' sessions as rows like yours with read-only panels and comments (`sharing/teamlanes.rs`, `useTeammates.ts`, `teammates.ts`, `TeammateSession.tsx`, `sessionComments.ts`), optional shared conversation pictures and files (`sharing/network/files.rs`), overlap checks before starting work (`sharing/overlaps.rs`), shared assignable team todos (`sharing/tasks.rs`), linked-computer enrollment (`sharing/computers.rs`, `sharing/identity.rs`), portable person identity and optional 1Password backup (`person.json`, `sharing/account/`, `PersonSettings.tsx`), agent-previewed session links (`sharing/network/links.rs`, `cli/team.rs`), agents’ questions to a teammate about a PR, which wait on them with it (`sharing/network/requests.rs`, `board/teamasks.rs`, `TeamAsks.tsx`) and which a bot of theirs drafts replies to for them to post (`sharing/network/drafts.rs`, `bot draft`), and bots a team may ask in a thread, which answer there (`sharing/network/botasks.rs`, `team-asks.json`, `bot reply`), and bots a team shares, each person running a copy (`sharing/teambots.rs` the shared definition, copies and memory, `sharing/network/copies.rs` yours, `BotTeam.tsx`, `BotTeammates.tsx`, `bot remember`), and dashboards shared with a team to read (`sharing/network/dashboards.rs`, `team-dashboards.json`, `src/ui/dashboards/ShareDialog.tsx`) |
| `src-tauri/crates/model/src/shared.rs` (the engine's `shared.rs` re-exports it) | The automations your machines share, so one of them runs each: where each stands (`[devices] automations`) and whether it's around; `autoreview.rs` `reviewer_of` picks which reviews a PR, `schedules/machines.rs` `line` which runs a schedule |
| `src-tauri/peer/` | codealong-peer, what goes between devices: the protocol (each side proves its device key), link codes and iroh, feeds, offline board checkpoints (`replication.rs`), read-only dashboard copies (`dashboards.rs`), project-team sharing (`sharing.rs`, `sharing/replica.rs`), and a device that only watches; it re-exports codealong-peer-types' modules under their own names. The iPhone app ([codealong-ios](https://github.com/codealong/codealong-ios)) builds on it; `design/plans/ios.md` has the plan |
| `src-tauri/peer/types/` | codealong-peer-types, what devices say as plain data, with no iroh or tokio: the requests and their typed params (`api.rs`, `api/params.rs`, a start's in `api/starts.rs`), the session and worktree model (`model.rs`, `lane.rs`), plan usage (`usage.rs`), a machine's load and disk (`load.rs`), shared bots (`bots.rs`), side conversations (`side.rs`), conversation message glances (`glance.rs`), pull requests (`pr.rs`), remote terminal frames (`terminal.rs`), the schedules your machines share (`schedules.rs`), and the tests' fixtures (`fixtures.rs`) |
| `src-tauri/src/wiretypes.rs`, `src/wire/{types,commands,harness}.ts`, `src/testing/wireCompat.ts` | Generates single-source TypeScript wire definitions (`types.ts`, re-exported by `src/types.ts`), the `calls!`/`APP_COMMANDS` command manifest (`commands.ts`, imported directly by `src/api/{core,settings}.ts` and `src/testing/tauri.ts`), and `HARNESS_CAPS` (`harness.ts`, consumed by `src/harness.ts`) directly from Rust via `ts-rs` (`CODEALONG_WRITE_FIXTURES=1 scripts/cargo.sh test -p codealong --lib wiretypes`) |
| `src-tauri/src/app_commands.rs` | Desktop shell's own Tauri commands (windows, menus, dialogs, native opens) and the `APP_COMMANDS` manifest checked by `appCall` |
| `src/api.ts`, `src/api/` | The only place the windows talk to Rust, split by domain (`core.ts`, `board.ts`, `files.ts`, `sessions.ts`, `side.ts`, `prs.ts`, `settings.ts`, `todos.ts`, `devices.ts`, `team.ts`, `terminals.ts`, `voice.ts`, `windows.ts`) and re-exported from `src/api.ts`; uses typed `serverCall` (against `calls.rs`) and `appCall` (against `app_commands.rs`) |
| `src/testing/` | What only the tests import: `fixtures.ts` builds whole sessions, worktrees, PRs and boards from what a test says of them; `dom.ts` mounts a hook on a jsdom page and presses keys on it, for the test files that ask for one, `tauri.ts` stands in for the engine under `src/api.ts` there, and `menus.ts` reads the native menus the page asked for and picks from one |
| `src/App.tsx`, `src/main*.ts`, `src/sideLists.ts`, `src/sectionFolds.ts`, `src/viewQueue.ts`, `src/keysShown.ts`, `src/ui/MainBar.tsx`, `src/ui/DoneHelpers.tsx`, `src/use*.ts` | The main window. `App.tsx` holds its state and wires its views, panels and dialogs together; what isn't state is beside it, each with a test: `mainViews.ts` the views and ages, `boardLists.ts` what each view lists, `sideLists.ts` what the sidebar lists and which filters are on, `sectionFolds.ts` collapsible Sessions sections, `viewQueue.ts` each view's Next queue, `keysShown.ts` shortcut visibility (`[appearance] show_keys`), `mainSelection.ts` what's selected and which panel shows, `mainKeys.ts` its keys, `mainCan.ts` what it can do to a session or a worktree, `mainGroups.ts` and `mainHelpers.ts` what a group's heading and a helpers chip do, `canvas/cardActs.ts` a canvas card, `accountActs.ts` an account, `ui/MainBar.tsx` its title bar, and `ui/DoneHelpers.tsx` asking what becomes of unfinished helpers on Mark as done. State that keeps to itself is a hook a cluster, with its effects: `useListFind.ts`, `useNewSession.ts`, `usePrMenus.ts`, `useSchedulesView.ts`, `boards/useBoardEdits.ts`, `useRevealAsks.ts`, `useShownTerminal.ts`, `useShownNotices.ts`, `useSettingsAt.ts`, `useZoomReload.ts`, `useBarPlace.ts`, `useRevealFind.ts`, `useSavedViews.ts`, `useArchivedSessions.ts` (paginated on-demand archived sessions), `ui/useServerWait.ts`, beside `useTodoView.ts`, `useListPicks.ts` and `useViewQueues.ts` |
| `src/groups.ts`, `src/groupPrefs.ts`, `src/ui/Groups.tsx`, `src/rowSignal.ts`, `src/rowEnds.ts`, `src/ui/RowEnd.tsx`, `src/ui/ListGlide.tsx`, `src/ui/heldOrder.ts`, `src/ui/useCalm.ts`, `src/find.ts` | The lists grouped by project, repo or worktree (Sessions, PRs, Todo, Schedules): the groups and what folds in them (pure, tested), their order and which are folded, kept for each kind of group and each list, the headings; what a row leaves out so it says what's new (its worktree chip, the helper, run and side chips shown only while one is active, and the menu items that list them: `rowSignal.ts`), what a one-line row shows at its end (`rowEnds.ts`, `RowEnd.tsx`), smooth row glides that pause while the pointer moves over the list (`ListGlide.tsx`, `heldOrder.ts`, `useCalm.ts`), and list search ranking (`find.ts`) |
| `src/windowFind.ts`, `src/ui/WindowFind.tsx`, `src/ui/clips.ts` | ⌘F window-wide find across the list, panels and conversation, and highlight clipping around sticky and overlaid elements |
| `src/types.ts`, `src/wire/types.ts` | Generated Rust wire types (`src/wire/types.ts`) re-exported by `src/types.ts` alongside a small set of UI-only helpers and aliases (`Target`, `BarFeed`, `TranscriptPage`, `Ending`, `LabelColor`, `DEVICES_OFF`) |
| `src-tauri/crates/engine/src/tailnet.rs`, `devicekey.rs` | Reaching them on your tailnet through Tailscale's command (iroh is in codealong-peer), and this device's key in the keychain |
| `src/menus.ts`, `src/menus/`, `src/contextMenu.ts` | Right-click menus of sessions, worktrees, PRs and todos, each defined once and the same in every window (each says what it can do), with the keys' tables (`menus/chords.ts`), each kind's menu (`menus/entities.ts`), Mark as done as the windows ask for it (`menus/done.ts`) and what they share (`menus/shared.ts`), all re-exported by `menus.ts`; native menus through Tauri |
| `src/snooze.ts`, `src/ui/SnoozeDialog.tsx`, `src/ui/SnoozeSuggestion.tsx` | Snoozing a session or a review: the Snooze menus and their chords, Pick a time…, and the snooze offered until a reply's later time, a usage limit's lift or its account having room again (`suggestedSnooze`, ⌃⌘8; `board::room_back`); the engine keeps snoozes in `state.json` |
| `src/devices.ts`, `src/useDevices.ts`, `src/ui/DevicesSection.tsx` | Other devices' worktrees in the views, followed beside the board by every window that shows them, and Settings › Devices |
| `src-tauri/crates/engine/src/shown.rs` | What the windows show: the board and your other Macs' worktrees beside it, which the bar's feed, desktop cards, the lines between them and a session for the peek are cut from; the board alone is what the engine acts on |
| `src/notices.ts`, `src/ui/Notices.tsx` | Notices: what isn't working in the background, the engine's and a window's own, as a chip that can be dismissed |
| `src/tips.ts`, `src/ui/Tip.tsx` | Tips on using Codealong: the one list, each tip with the places it shows and its keys from the chord tables, and the box that shows them where a window waits on what it reads |
| `src/ui/Sidebar.tsx`, `src/ui/SideMachines.tsx`, `src/ui/ViewFilters.tsx`, `src/savedViews.ts` | The sidebar (views, pinned boards and dashboards, bots, Team's channels and people, and linked machines in `SideMachines.tsx`), open or folded to a rail; each list's View menu filters (`ViewFilters.tsx`) and saved views |
| `src-tauri/crates/engine/src/cli.rs`, `server.rs`, `install.rs` | The `codealong` command (clap; JSON or tables; the server over its socket, started when none answers, else the files), the server's socket, and putting the skill and the command where agents find them. cli.rs has the commands as clap reads them, whose help is the skill's reference, and the dispatch (`run`) |
| `src-tauri/crates/engine/src/cli/` | The command's handlers, a file for each family of commands: `client.rs` (`Client`: the server, or the files), `lookup.rs` (the session or worktree a command's words name), `whoami.rs` (which session runs the command, `find_me`), `session.rs`, `team.rs` (`sessions team`, `session share`, `team ask`), `pr.rs`, `worktree.rs` (with `preview` and `reuse`), `todo.rs`, `board_cmd.rs` (`board`, `canvas`), `dashboard_cmd.rs` (`dashboard`), `bot.rs` (`bot`), `mcp.rs` (the bot MCP server), `browser.rs` (`browser`), `start_cmd.rs`, `schedule.rs` (with `orchestrator`), `terminal.rs` and `attach.rs`, `listen.rs`, `present.rs` (`present`), `project.rs` (`project icon`), `archive.rs` (`archive`), `exp.rs` (`exp`), `account.rs` (`accounts`, `account check`, `mcp`), `analytics.rs` (with `tokens`), `devices.rs`, `changes.rs`, `hygiene.rs`, `setup.rs` (`status`, `server`, `config`, `install`). cli.rs's header says how they share what they share |
| `src-tauri/crates/engine/src/serve.rs`, `views.rs`, `os/background.rs`, `build.rs` | Codealong's server (`codealong serve`): registers and runs board-driven `automate::Automation` handlers on `automate::Supervisor` alongside clock-driven loops (`schedules`, `experiments`, `hibernate`, `reviewdone`, `worktree_sweep`, which runs `job_sweep` too), starts, replaces and stops the launchd job, tracks connected apps and what it tells and asks them, and holds the engine's build id an app keeps a server by |
| `src-tauri/crates/engine/src/caller.rs` | Who a caller is, which the server decides and the command asks it, or with no server decides itself: the session running a `codealong` command (its process, the ID a session Codealong runs gave it, or its record of the command), the session at the socket's other end, who may page you, and `account check`'s answer (that session's account, sign-in and routing groups) |
| `src-tauri/crates/engine/src/calls.rs`, `calls/`, `view.rs` | What the windows ask the server, as their commands (`calls!`, with caller guards in `calls/who.rs`, bot handlers in `calls/bots.rs`, and transcript archive policy checks in `calls/archive_checks.rs`); and the app's side of it: taking over from an app that's open, starting and following the server, the board's copy (`Mirror`), and handing a call to it |
| `src-tauri/crates/engine/src/changes.rs`, `hygiene.rs` | For an orchestrator's loop: what changed on the board since an earlier look, told by difference from what that look saw (`codealong changes`, `changes.json`); and what's left running of old sessions, with the Mac's load, memory and swap, and ending it (`codealong hygiene`) |
| `src-tauri/crates/engine/src/actions.rs`, `actions/` | What Codealong does to a session or a worktree, or asks of a device, one table of requests (`REQUESTS`, handlers split by domain under `actions/{aside,bots,device,done,files,lifecycle,linked,prompts,session,terminals,todos}.rs`, `done.rs` being Mark as done, Archive and Delete, whose window side is `src/sessionDelete.ts` and `src/ui/DeleteSessionDialog.tsx`): done here, or asked of the device it's on, for a window, another device and the `codealong` command alike, with what each may ask for and what each carries |
| `src-tauri/crates/engine/src/snapshot.rs` | `codealong --snapshot`: the engine without a window, its modes in one table, for checking what it shows and does |
| `src-tauri/crates/engine/src/fixture.rs` | A made-up Mac for the browser checks (`--snapshot --fixture`, debug builds only): its board composed from made-up sessions, worktrees, PRs and todos as the engine composes a real one, with the accounts, settings, start options, skills and a conversation to go with it, and nothing of the machine it's made on; its tests say what the board must have |
| `src-tauri/crates/engine/src/todos.rs`, `src/todos.ts`, `src/ui/TodoCard.tsx`, `src/ui/TodoStrip.tsx`, `src/ui/TodoEnd.tsx`, `src/ui/TodoFields.tsx`, `src/ui/LabelPicker.tsx` | Todos: the store and its changes, linking sessions started from a todo; the list's sections, filters, row end (`TodoEnd.tsx`), panel fields (`TodoFields.tsx`) and prompt; the waiting todo card and the head shared by the notch, waiting window and panels (`TodoCard.tsx`, `TodoStrip.tsx`); the labels todos and sessions wear, and their picker |
| `src-tauri/crates/engine/src/bots/`, `src-tauri/crates/engine/src/cli/bot.rs`, `src-tauri/crates/engine/src/cli/handovers.rs`, `src-tauri/crates/engine/src/cli/mcp.rs`, `src/bots.ts`, `src/botConversation.ts`, `src/botDialog.ts`, `src/ui/BotFace.tsx`, `src/ui/BotFacePicker.tsx`, `src/ui/SideBots.tsx`, `src/ui/BotRows.tsx`, `src/useSideBots.ts`, `src/ui/BotConversation.tsx`, `src/ui/BotWords.tsx`, `src/ui/BotAsk.tsx`, `src/botMerge.ts`, `src/ui/BotMergeChoice.tsx`, `src/ui/BotAttach.tsx`, `src/ui/BotArchive.tsx`, `src/ui/BotDelete.tsx`, `src/ui/BotDialog.tsx`, `src/botJobs.ts`, `src/ui/BotNew.tsx`, `src/ui/useBotDraft.ts`, `src/ui/BotCard.tsx`, `src/ui/BotRuns.tsx`, `src/ui/LinkedBot.tsx` | Bots: an agent kept going under a name of its own, one session at a time (`bots.json`, `mod.rs`), its conversation and asks apart from session records (`voice.rs`, `bots/<id>/conversation.jsonl`, `queued.json`, `status.json`), its MCP server (`tools.rs`, `cli/mcp.rs`), moving within its routing group at a usage limit (`switch.rs`), boundary-crossing prompts (`cross.rs`, `crossing.json`), moving a bot and its wake schedules between linked machines (`home.rs`, `transfer.rs`, `bot-moves.json`, `LinkedBot.tsx`), an ask's choice that merges a PR at your click (`merge.rs`, `merging.json`), work one bot hands another until it's handed back (`handover.rs`, `cli/handovers.rs`, `hand-overs.json`), which bot a PR or a todo is with, the one that asks about it (`owner.rs`, `Board::pr_bots`, `PrBot.tsx`), what its sessions are told (`prompt.rs`, `team-memory.md`), how a run starts, sends or waits (`run.rs`), and where what a command you ran for one's session prints goes (`runs.rs`); `codealong bot`; in the windows, the bots in the sidebar (`SideBots.tsx`, `useSideBots.ts`), their heading and rows in Sessions (`BotRows.tsx`), which are listed and in what order (`bots.ts`), conversation panel (`botConversation.ts`, `BotConversation.tsx`, `BotWords.tsx`), ask tray/cards (`BotAsk.tsx`) and a merge's own card in it (`botMerge.ts`, `BotMergeChoice.tsx`), attaching sessions (`BotAttach.tsx`), archiving (`BotArchive.tsx`), deleting (`BotDelete.tsx`), face picker (`BotFace.tsx`, `BotFacePicker.tsx`), settings page (`BotDialog.tsx`, `botDialog.ts`), New bot's page with the jobs to start from (`BotNew.tsx`, `botJobs.ts`) or the rest worked out from your words (`draft.rs`, `useBotDraft.ts`), which makes the bot, its schedule and its first run in one go (`make.rs`), and the card both have (`BotCard.tsx`), whose Runs changes the one schedule of a bot there is (`BotRuns.tsx`) |
| `src-tauri/crates/engine/src/schedules/`, `src-tauri/crates/engine/src/rule.rs` (when one's time comes), `src/schedules.ts`, `src/orchestrators.ts`, `src/ui/SchedulesView.tsx`, `src/ui/SchedulePanel.tsx`, `src/ui/ScheduleRuns.tsx`, `src/ui/ScheduleAsk.tsx`, `src/ui/ScheduleDialog.tsx`, `src/ui/DeleteUnreadDialog.tsx`, `src/ui/useBotWatch.ts` | Schedules and orchestrators: what each is and what happened to it (`schedules.json`, `schedule-runs.json`, `mod.rs`), the session one keeps going and those it kept before (`succession.rs`), project and All-projects orchestrators, a bot's watch that wakes it (`orchestrate.rs`, `orchestrators.ts`, `useBotWatch.ts`), the times a schedule's words name (`rule.rs`, tested on made-up clocks with summer time), schedules on spare usage (`spare.rs`), unread schedules from newer versions (`unread.rs`, `kept.rs`, `DeleteUnreadDialog.tsx`), and the scheduler, which works out what's due every few seconds and starts or sends for a run (`runner.rs`), the shell commands it runs for one (`shell.rs`), and your allowing the ones an agent adds (`asks.rs`, `ScheduleAsk.tsx`); the schedules your machines share, each keeping a copy from the others' feeds, and which of them runs one (`machines.rs`, with codealong-peer's `schedules`); the view, its panel and runs list (`ScheduleRuns.tsx`), and the dialog that makes one |
| `src-tauri/crates/engine/src/boards.rs`, `src/boards/`, `src/ui/BoardBar.tsx`, `src/ui/BoardDialog.tsx`, `src/ui/RuleFields.tsx` | Boards: named sets of work in a project, each shown as Map, Kanban or Canvas. `boards.json` and every change to it (`BoardOp`, which the engine makes for the window and for `codealong board`), what a rule takes in, who's on a board and which column a card goes in (`rules.ts`), the window's boards with its changes shown at once (`useBoards.ts`), and the main window's answers to `codealong board show\|move\|arrange`, which the engine hands it (`useBoardAsks.ts`); the strip's toggle, and the board, column and rule dialogs |
| `src-tauri/crates/engine/src/dashboards/`, `src-tauri/crates/engine/src/cli/dashboard_cmd.rs`, `src-tauri/src/dashpage.rs`, `src/dashboards/`, `src/ui/dashboards/` | Dashboards: pages in a project that sessions, schedules and people write to. One file a dashboard and every change to it (`dashboards::Op`, for the window and for `codealong dashboard`), what a write may hold (`check.rs`), stale sections' notice, the bot that keeps a dashboard asked to write what's out of date again (`keepers.rs`), and what another computer may have of one (`portable.rs`); the `codealong-dash://` scheme that serves a custom section's page into its sandboxed frame with the bridge it starts with (`dashbridge.js`); how the window shows a dashboard (`model.ts`), a live section's sessions (`live.ts`), its menus, what the view and the sidebar do with one (`useDashboardsView.ts`), and the view, its sections and an item's panel |
| `src/canvas/`, `src/ui/CanvasView.tsx`, `src/ui/CanvasCard.tsx` | A board's canvas: its documents (what's on it, where; kept in sync with what the board shows, and between windows; Tidy's layouts, and `codealong board arrange`'s), the WebGL layer (grid, links, zoomed-out blocks) and the HTML cards, notes and frames on top; panning and zooming (`useViewport.ts`) and picking several cards (`selection.ts`), which the Map shares |
| `src/canvas/workingSet.ts`, `src/canvas/workingSetLayout.ts`, `src/ui/WorkingSetCanvas.tsx`, `src/ui/WorkingSetClusterPanel.tsx`, `src/ui/WorkingSetEdgeLabels.tsx`, `src/ui/workingSetMenus.ts` | A board's Map: its live sessions and schedules cut from the project's history, their links and the clusters they make (`workingSet.ts`), laid out by a settled force layout that keeps pinned cards where they are (`workingSetLayout.ts`), zoom-invariant edge labels (`WorkingSetEdgeLabels.tsx`), and what dragging, Shelve, Action only and Tab do there |
| `src-tauri/crates/core/src/attachments.rs`, `src/attachInput.ts` | Files in descriptions and prompts: pasted, dropped or picked, kept by content, images shown in place, all handed to agents as paths |
| `src-tauri/crates/engine/src/turns.rs` | Analytics (`[experimental] analytics`): what came in to each session and who from, read from each harness's records as the ledger reads calls (`Search::turn_files`, `turn_step`; `claude/turns.rs`, `codex/turns.rs`, and any other harness through its `prose`), kept as a row a turn in `ledger.sqlite`; what each turn counts as (`counted`: one the session began itself with the turn it follows, a started session's opening as its starter's); the turn each call was made in; and the report of it |
| `src-tauri/crates/engine/src/stance.rs` | What each prompt of yours did with the reply before it: by rule where the record is sure (`by_rule`), by a decision model (`[decisions] prompts`, `request`, `pass`) or by an agent's tag |
| `src-tauri/crates/engine/src/began.rs` | Where each session came from (`began_of`: you, a fork, an agent's helper, an agent, a review, a schedule, a headless run), handed over by the engine as it publishes and kept in the ledger |
| `src-tauri/crates/engine/src/dismissed.rs` | How the sessions you marked done, archived or closed idle stood as you left them (`board::standing_of`), noted in the ledger; the report of them, and the open sessions left hanging |
| `src-tauri/crates/engine/src/analytics.rs` | The analytics report the Analytics window's Your part and Sessions and `codealong analytics` show, and an agent's tag of a prompt |
| `src-tauri/crates/engine/src/ledger.rs`, `ledger/notes.rs` | The token ledger behind the Analytics window: every model call each harness recorded (`Ledger::token_files`, `token_use`, `token_uses_since`), read once per file and then from where it stopped into `ledger.sqlite`, one row per call however many records copy it; and reports of it by day, account, model, folder and session, priced as they're asked, with what was paid (plans a day's share at a time, Claude's extra usage readings, recorded and by-the-token costs); and each request to a decision model with its tokens, by the feature that asked and the provider and model that answered, for Settings › Decisions. The small rows written as something happens go in off to the side, waiting out a long write (`notes.rs`) |
| `src-tauri/crates/engine/src/retention.rs`, `harness/retention.rs`, `claude/retention.rs`, `codex/retention.rs`, `calls/retention.rs`, `src/ui/settings/KeepConversations.tsx` | How long conversations stay on this machine (`[sessions] keep_conversations`): what holds one, the days you agreed to (`retention.json`), telling Claude Code its own `cleanupPeriodDays`, having Codex delete each old thread, and the Settings field that shows what goes first |
| `src-tauri/crates/engine/src/transcript_archive/`, `src-tauri/crates/model/src/transcript_archive.rs`, `src-tauri/crates/engine/src/cli/archive.rs` | Per-project transcript archiving (`[transcript_archive]`): eligibility and boundary/project isolation (`select.rs`), export bundling (`bundle.rs`, per-harness `Export`), lightweight git start and end diffs (`git_state.rs`), secret and `.env` redaction (`redact.rs`), SQLite revision store (`store.rs`, `archive.sqlite`), GCS, S3/R2 (SigV4 in `sigv4.rs`) and local backends (`backend/`), and `codealong archive` |
| `src-tauri/crates/engine/src/cpu.rs`, `src/cpu.ts`, `src/ui/CpuBits.tsx` | What uses this machine's CPU, over the last minute: each session with everything it runs, Codealong, the apps that use a lot and the rest. Read off the engine's thread from each listing of the processes (`os::procs::cpu_used`, `responsible`), kept off the board, and asked for by the windows that show it (`cpu_use`): the heartbeat's card, a session's header, its row, and Sessions sorted by it; `codealong sessions` has it too |
| `src-tauri/crates/engine/src/pulse.rs`, `pulse/plans.rs`, `src/pulse.ts`, `src/ui/Pulse.tsx` | The heartbeat in the status bar's far corner: the last couple of minutes' model calls from the ledger, a beat each, plan chart continuity across shifted polls (`pulse/plans.rs`), and its card's numbers for the last hour and day, and the machine's network rate (`traffic.rs`), for this machine or, on its card (`src/ui/MachineChip.tsx`), a linked one asked over `api::MACHINE_PULSE`; while a window shows it, the file watcher hands the ledger the records it hears written (`ledger::nudge_files`), so beats come seconds after their calls |
| `src-tauri/crates/core/src/prices.rs`, `prices.json` | What a model's tokens cost at API prices, by kind of token, with fast mode, priority, Ultrafast and long-prompt prices; `prices.json` is written by `scripts/prices.mjs` from LiteLLM's list, and `[prices]` in config.toml goes over it |
| `src-tauri/crates/engine/src/usage.rs`, `src/ui/StatusBar.tsx` | Plan usage: what every harness's numbers go into, and each account's state for the Accounts dialog; the numbers are the harnesses' own (Claude through its sign-in and usage endpoint, Codex from its rollouts and app-server, Antigravity through `agy /usage`, Cursor through its servers with `cursor-agent`'s sign-in or the app's, none for OpenCode); and the usage bar along the main window's foot, a chip an account |
| `src-tauri/crates/engine/src/cliversion.rs`, `harness/command_line.rs`, `src/cliVersions.ts` | Whether each account's command line is the newest there is: how a copy was installed, by where its file is (`Install`), who says its newest version and what updates it (`CommandLine`, a harness's own), the reads (`CliPoll`) and Update; and the words the usage bar's marks and cards use |
| `src-tauri/crates/core/src/config.rs`, `state.rs` | `config.toml` (accounts saved in place) and `state.json` (seen, pinned, archived, sessions' labels, account folders already read) |
| `src-tauri/src/zoom.rs`, `src/zoom.ts` | Zooming: the steps, the View menu's items, the webview's page zoom on every board window, the CSS zoom a card takes in the windows that float, and the keys that ask for it |
| `src-tauri/crates/sys/src/store.rs` | The small JSON files next to the config, read, locked and written one way: a temporary file of the write's own and a rename, a read-modify-write under the file's `.lock`, and a file that doesn't parse left as it is, with an error |
| `src-tauri/crates/engine/src/reusable.rs`, `src/reusable.ts` | Reusable worktrees: the marks made by hand (`worktrees.json`); `board::reusable`, `reuse_of`, `earlier` and `looks_reusable` have the rules, `git::reset_at` reads the reflog, and `src/route.ts` sends Jev's new work to them |
| `src-tauri/crates/engine/src/prlinks.rs` | Sessions tied to PRs other than by branch: what their records show they did to a PR, links made by hand, and the PRs whose primary session is nudged with what happens on them, and who that is when picked (`pr-links.json`) |
| `src-tauri/crates/engine/src/prpictures.rs`, `src/ui/prPictures.ts` | The pictures in a PR's description that are files in a private repo, which the windows can't load from GitHub: asked for when one fails, read as `gh` is signed in and kept among the kept images |
| `src/ui/AgentReview.tsx`, `src/prDraft.ts`, `src/agentReview.ts` | The top of a PR's Reviews tab, your review: where the agent's review stands, your draft review on GitHub (read once for every part of a window, its text and comments changed and taken out there, submitted by any verdict, github.rs `your_review`, `review`), what the agent wrote, and the panel's box for a verdict; which tab a PR's details open on |
| `src/ui/PrReviewers.tsx`, `src/prReviews.ts` | The rest of a PR's Reviews tab: everyone on the PR once, by who asked for changes first, each with their verdict and what they wrote (reviews' text, threads on the code with the lines around them, comments), what's still open first; what the tab counts |
| `src-tauri/crates/engine/src/autoreview.rs`, `autoreview/` | Automatic reviews (`[reviews]`, `[reviews.own]`): which PRs are due a review and when (`scheduling.rs`), what they say on the board (`over.rs`, `project.rs`), the session it runs in (for a PR of yours, on another harness than its primary session), what it's told (Codealong's instructions or yours), reading the review from its last message, and putting it in a draft review of yours or a comment, or handing it back to a PR of yours' primary session (`reviews.json`); the reviews of your own PRs your machines share, and which owns each (`own.rs`); moving a provider-flagged review to another provider (`flags.rs`); and the second pass that drops findings that don't hold up (`verify.rs`, `[reviews] verify`) |
| `src-tauri/crates/engine/src/pranswers.rs`, `autoreview/questions.rs`, `board/asked.rs`, `sharing/network/cards.rs`, `src/prAsked.ts`, `src/ui/PrAsked.tsx` | What someone else's PR asks you: the questions its reviewer finds and the answers it suggests, taken out of its review (`questions.rs`); what the PR asks you and when you've answered (`asked.rs`); posting your answer and what you put away (`pranswers.rs`); a teammate's agent's card of questions and its answers on their way back (`cards.rs`); and the card over the PR's box |
| `src-tauri/crates/engine/src/nudges.rs`, `nudges/` | Telling a PR's primary session what happens on it: what's new on GitHub and who's told, bursts gathered into one message and bots left out (`filter.rs`, `[pull_requests] nudge_bots`), a merge the session made itself or already knows of held back (`merged.rs`), and the read-only side conversation that looks at the news first (`triage.rs`, `[pull_requests] triage_nudges`) |
| `src-tauri/crates/engine/src/teamfile.rs`, `src/repoSettings.ts` | Settings for one repo's pull requests: a repo's team settings (`.codealong/config.toml`, read from the branch its PRs merge into as fetched, parsed with what's each person's own refused), your `[repos."github.com/…"]` tables, and how they go together over `[reviews]` and `[pull_requests]` (config.rs `reviews_for`, `pull_requests_for`; mirrored for Settings and the PR windows, with where each value comes from and the team's offer) |
| `src/prLinks.ts`, `src/ui/PrLink.tsx` | Links to PRs in conversations and prompts: the board's PRs by link, and the card a link shows on hover (`pr_card` for a PR the board doesn't list) |
| `src/codealongLinks.ts`, `src/ui/SessionLink.tsx` | Links to a session or a todo in a conversation, as the skill has agents write them (`codealong://session/<key>`): which one a link names, and the link with a session's card on hover. The window says what it lists through the PR links' host |
| `src-tauri/crates/engine/src/devtools.rs`, `src-tauri/crates/engine/src/devtools/standin.rs`, `src-tauri/crates/engine/src/devtools/allow.rs`, `src-tauri/crates/engine/src/devtools/reach.rs`, `src-tauri/crates/engine/src/devtools/gate.rs`, `src-tauri/crates/engine/src/devtools/gate/link.rs`, `src-tauri/crates/sys/src/os/accessibility.rs`, `src-tauri/crates/engine/src/cli/browser.rs` | Chrome DevTools MCP for every account (`[browser] devtools_mcp`): `codealong browser mcp`, which answers for Google's `chrome-devtools-mcp` until a session first calls one of its tools (`browser-mcp.json`), then runs it by npx and passes its lines through until it sits idle, pressing Allow on Chrome's remote debugging prompt for Codealong's own connections (`devtools/allow.rs`, `os/accessibility.rs`, `[browser] allow_own_connections`), leaving out the Chrome profiles that aren't the session's (`chrome_profiles`: `boundary.rs` `chrome_rule`, `devtools/reach.rs`, and the gate between it and Chrome, `devtools/gate.rs`), and the pages each session drives, kept for its header's chips (`browser-pages.json`) |
| `src-tauri/crates/engine/src/chrometabs.rs` | The Chrome tabs a session drove (Claude Code through Claude in Chrome, Antigravity and Codex through their browser tools), read from its transcript; which profile they're in (the extension's storage, then History); bringing its tab forward by AppleScript, or its last page again in that profile |
| `src-tauri/crates/engine/src/detect.rs` | The harness accounts on this device: folders, sign-ins, and the wrappers and aliases that run them |
| `src-tauri/crates/sys/src/os/`, `src-tauri/src/os/` | Everything asked of macOS, Linux or Windows, each area with each OS's side: headless primitives in `crates/sys/src/os/` and desktop/Tauri modules (`apps`, `dialog`, `login`, `outline`, `windows`) in `src-tauri/src/os/` (their `mod.rs` headers; the Linux and Windows tables above) |
| `src-tauri/src/panel.rs`, `os/windows/` | The one AppKit (on Linux GTK, on Windows Tauri's and Win32's) layer for the windows that float (the bar, its peek, the quick panel, the cards and sessions kept on the desktop, the lines between cards): turning a Tauri window into a non-activating panel and back, what each kind answers about the keyboard, every window's level (`Level`), showing, hiding, taking and handing back the keyboard, frames, screens and the pointer |
| `src-tauri/crates/sys/src/geometry.rs` | Rectangles on the screen (`Rect`, AppKit's y up) and in a window's page (`PageRect`, y down from its window's top) with the flip between them, the screen a thing is on, and keeping a window on it (pure, tested) |
| `src-tauri/src/front.rs` | Bringing the main window forward, asking another app to come forward after a panel opened something in it, and whether an app is the active one |
| `src-tauri/src/bar.rs`, `barfeed.rs` | The bar's window (a panel over every app, floating where you put it or docked in the notch, found from the screen's sides of the menu bar, where it takes clicks only on the shape it shows and has the keyboard only while it shows a session; Window › Floating bar and Bar in the notch) and the small feed of what it shows, sent only when that changes |
| `src-tauri/src/menubar.rs` | The bar's third place: an item in the menu bar (Tauri's tray) in place of its window, whose menu lists what the bar shows and has the server's state, Restart server and quitting with the server or without it; its mark dims while the app isn't connected to the server |
| `src-tauri/crates/engine/src/origins.rs`, `src/lineage.ts`, `src-tauri/src/lineage.rs`, `src/ui/DesktopLines.tsx` | Where sessions came from: Codealong's own record of starts and forks (`origins.json`), the line drawn between them on the canvas and between desktop cards, and the clear window under the cards that draws it there |
| `src/ui/card/` | The card the Map, the Canvas view, the Kanban view and the desktop share: what it shows, looked up from the board (`data.ts`), its face (`CardFace.tsx`), and the popover a canvas card opens (`CardPopover.tsx`). Each adds only where a card goes and what a click does |
| `src/ui/KanbanView.tsx`, `src/kanban.ts` | A board's Kanban: its columns (boardLists.ts `kanbanColumns`: the stages, or its own) of todo and session cards, and what a card dropped on a column or another card does (`kanbanDrop`, worked out by where the change would land it, `applyKanbanDrop`) |
| `src-tauri/src/desktop.rs`, `src/ui/DesktopPin.tsx`, `src/ui/DesktopBot.tsx` | Cards pinned to the desktop: a window each, made as the bar's is, where a new one goes, `desktop.json`, and what each shows, cut from the board and sent only when it changes; the page draws the card the Canvas view draws (`ui/card/`), and for a bot its face, with the bubble of its open asks over it (`DesktopBot.tsx`; `fitted` keeps the face in place as the window changes size). `drag_out` follows the pointer for a thing dragged out of a window |
| `src/mark.ts`, `src/ui/MarkLive.tsx` | The mark's motion on the bar: what happened between two feeds (a new session working, a turn ended, something needs you, a message sent), which moment plays for it, and the mark in parts that move |
| `src/ui/useRowDrag.tsx` | Dragging rows in the lists and the quick panel: among the pinned ones (pin, reorder), down to the list (unpin), out of the window (the desktop) |
| `src/` | The React UI, built from the design system's components and tokens; `lanes.ts` groups the board and mirrors the engine's status rules for the age filter; `pins.ts` keeps the pinned lists; `history.ts` the sessions you looked at, for going back and forward (and `boardHistory.ts` the boards); `ahead.ts` shows sessions marked seen, archived, renamed or sent a message at once, in every window, until a board shows it; `prStatus.ts` and `ui/PrPills.tsx` say where a PR stands and which PRs are your move; `bar.ts`, `ui/Bar.tsx` and `ui/Notch.tsx` lay out the bar, floating or in the notch; `ui/Picker.tsx` is the quick panel's filterable menus, `ui/FieldPicker.tsx` one opened from a form's field, and `ui/pickerOptions.tsx` worktrees and sessions as their options; `ui/SettingsDialog.tsx` and `ui/AccountsSection.tsx` are Settings |
| `scripts/preview.sh` | Headless preview against real data, or the made-up Mac's (`PREVIEW_FIXTURE=1`), for screenshots and scripted checks |
| `scripts/checks.sh`, `scripts/preview/runner.mjs` | Runs the browser checks over persistent headless Chrome workers (`runner.mjs`): the `// @fixture-run:` ones against the made-up Mac as a gate (`--fixture`), any on real data, and a real-data failure again on the base commit's UI to tell data from a change (`--base`). `src/checks.test.ts` and `src/runner.test.ts` test them over stand-ins |
| `scripts/installers.sh`, `scripts/licenses.sh`, `scripts/macos-owed.sh`, `.github/workflows/` | Multi-platform CI and releases: merge-queue CI gate (`ci.yml`), tracking macOS test runs owed to `main` (`macos-owed.sh`), sharded fixture browser checks (`browser-checks.yml`), which it calls for UI changes and `checks.yml` on `main` after landings, macOS/Linux/Windows releases (`release.yml`, `installers.sh`), and `cargo-about` third-party license generation (`licenses.sh`) |
| `src/ui/PanelHead.tsx`, `src/ui/Hotkey.tsx`, `src/ui/ListBar.tsx`, `src/whose.ts` | The heads things start with, on one line: a panel's in the main window and a card's in the notch and the waiting window (`PanelHead.tsx`), with what's done there and its keys (`Hotkey.tsx`), and a list's, with its View menu and find (`ListBar.tsx`) and whose rows it shows, in the same words and order over every list (`whose.ts`) |
| `src/styles/` | The stylesheets: `app.css` is the index, only `@import`s in cascade order with `tokens.css` first; the files several components share sit beside it (base elements, glyphs, cards, controls, chips, rows, nav, menus, trees, the dialog and panel shells), and each component's own styles next to it (`src/ui/Sidebar.css`). `styles.test.ts` keeps each class in one file, every styled class one the UI renders, and every file in the index once |
| `scripts/preview/style-diff.mjs` | Records every scene's computed styles before and after a change to the stylesheets and compares them |
| `design/tokens.json` | Design tokens; `npm run tokens` regenerates `src/styles/tokens.css` |

### Moving a module into codealong-core

What a module of the engine's needs to go down into `codealong-core` (`src-tauri/crates/core/`),
found moving config and launch there, besides the `git mv`:

- It names nothing of the engine's, which the compiler holds it to. Data the engine needs of it
  goes down into `codealong-model`, re-exported by the engine's module of the same name; code of
  it that needs the engine stays up there (`settings.rs`, which was config's); and what it must
  call above is handed in, as an argument (`config::parse_with`'s check) or by the server as it
  starts (`launch::show_own_terminals_by`, set in serve.rs `start`).
- Its `crate::` paths resolve in core: core's lib.rs has the engine's names for what's below
  (`os`, `procs`, `util`, `store`, `throttle`, `terminals`, `model`, `config_types`,
  `zoom_scale`, `APP_VERSION`), and a path through an engine module that only re-exports
  `codealong-model`'s (`teamfile`, `bots`, `github`'s `Verdict`) goes by `codealong-model`'s
  instead, in its tests too.
- What the engine names of it is `pub`, not `pub(crate)`.
- Test-only code another crate's tests use is `#[cfg(any(test, feature = "in-tests"))]`, never
  `#[cfg(test)]` alone, which is only core's own tests (launch's stage and the hooks that ask it,
  which a conventions rule holds to that, and config's `full()`); the engine's
  `[dev-dependencies]` turn core's `in-tests` on. Its own tests name only core and what's below
  it, and `crate::fixtures` (core's lib.rs compiles codealong-peer-types', as the engine's does).
- A file it includes moves with it (`prices.json`), and so do the names of its path: in
  `scripts/prices.mjs` and `THIRD_PARTY_NOTICES.md` for that one, and for any file in
  `src/conventions.test.ts`'s lists, the `.claude/rules/` files' `paths` and their "Paths are
  under" lines, this code map and CLAUDE.md.
- Core's lib.rs declares it `pub mod`; the engine's re-exports it with the visibility its `mod`
  line had (`pub use codealong_core::{…}`, or `use` for a private one), so `crate::<module>` in
  the engine stays as it was. The external crates it uses go in core's `Cargo.toml`, as
  `name = { workspace = true }` for one another crate here uses too: its version is written
  once, in `[workspace.dependencies]` in `src-tauri/Cargo.toml` (`src/conventions.test.ts` holds
  the manifests to that, and codealong-peer's and codealong-peer-types' own versions to the
  table's).
- A crate of its own instead goes in `[workspace] members` and `default-members` (the engine's
  id hashes every member, build.rs `engine_id`, and CI's `cargo test --lib` runs the default
  ones), with the `CODEALONG_CHECKOUT` line in its lib.rs and `in-tests` and `ts-bindings`
  features that turn on the crates' below.
