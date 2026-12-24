---
paths:
  - "scripts/preview.sh"
  - "scripts/checks.sh"
  - "scripts/preview/**"
---

# Browser checks

`scripts/preview.sh`'s header lists the views and every `PREVIEW_*` variable, `scripts/checks.sh`'s
how a check's own header names its runs, `prelude.js`'s what a check gets (`say`, `wait`, `until`,
`waitFor`, `press`, `mockInvoke`, `check`, `note`, `calls`, `q`, `all`, `pointAt`, `rightClick` with
`menuLabels` and `menuItem`, `done`, `stopped`) and how its result is printed, and `fake-tauri.js`'s
how commands are recorded (`window.__calls`) and which went unanswered (`window.__unknown`). What
they don't say:

- In single-check mode (`scripts/preview.sh`) Chrome runs on virtual time, which stands still while
  scripts run, and draws no frames, so scroll events never arrive; and it resizes the page just
  before a screenshot, which closes whatever closes on resize. `PREVIEW_WAIT=<ms>` runs it on the
  real clock with frames instead. Under `scripts/checks.sh` (the default persistent-Chrome CDP
  runner, `scripts/preview/runner.mjs`), every check runs on the real clock in an isolated
  `BrowserContext` sized to the exact viewport and completes as soon as `done()` calls
  `__codealongDone` (with `CHECKS_LEGACY=1` falling back to per-check `preview.sh` spawns).
- A check's page is the size its view asks for (the bar's 1200 by 64, say): `runner.mjs` sets the
  exact viewport via `Emulation.setDeviceMetricsOverride`, while `preview.sh` sizes the window
  taller by Chrome's own frame (on virtual time a browser window is 500 wide at least); the prelude
  notes one that isn't. Off macOS, `runner.mjs` and `preview.sh` emulate a macOS user agent whenever
  `PREVIEW_PLATFORM` is unset or `mac` so macOS key checks hold on Ubuntu CI runners.
- The engine the preview runs is this checkout's own: `scripts/engine.sh` builds it (debug) when
  src-tauri has changed and copies it to `.preview/engine/codealong`. `PREVIEW_BIN` runs another.
- `scripts/checks.sh --fixture` is the gate: it runs the `// @fixture-run:` lines declared in
  each `scripts/preview/*-check.js` header against the engine's made-up Mac (`src-tauri/crates/engine/src/fixture.rs`,
  `codealong --snapshot --fixture`), which is the same everywhere, so a failure there is the
  code's. GitHub runs it before a change to the UI or the checks lands, where a failure puts it
  out of the merge queue, and on `main` after anything it reads lands
  (`.github/workflows/checks.yml`), where one is a red `main`; before landing such a change, run the checks that cover it
  (`scripts/checks.sh --fixture <names>`) rather than the whole set, which loads a busy Mac for
  half an hour (`--jobs=6` runs its sets side by side; `gh workflow run checks.yml --ref <branch>`
  runs it on a pushed branch instead). A new check is written to pass there
  (`scripts/checks.sh --fixture <name>`) with `// @fixture-run:` run lines in its header; what it
  needs that the made-up Mac lacks (a session in some state, a PR, a todo) is added to fixture.rs,
  whose own test says what the board must have, rather than left to chance on a real board. Tag a
  run `// @fixture-run:` only once it passes against the made-up Mac every time
  (`scripts/checks.sh --fixture <name>`, twice), and remove the tag only when its check comes to
  need what a real board has: a run that passes some times and fails others has a cause to find in
  the check or in the window, and untagging it isn't the fix. A check without `@fixture-run:`
  assumes something of a real board; it still runs on real data. Only runs the gate can run may be
  tagged `@fixture-run:`: one made by hand (`<key>`) or with a malformed `scripts/preview.sh`
  command fails discovery (`--list-fixture`) and the gate.
- Nothing of this Mac's may reach the made-up Mac's page, and nothing of whoever runs the gate
  may change what it checks. Its build and snapshots are in `.preview/fixture`, apart from this
  Mac's in `.preview`; a folder says which Mac it's of (`snapshot-of`) only once every snapshot
  is in it, and `PREVIEW_PREPARE=skip` stops at one that says anything else; the engine is asked
  for the made-up Mac's name first (`--snapshot --fixture name`), since one built before it had
  one prints this Mac's board for `--fixture`; and `checks.sh --fixture` takes away every
  `PREVIEW_*` variable it was started with but `PREVIEW_BIN` and `PREVIEW_DIR`. fixture.rs reads
  nothing of the machine it runs on but its time zone (not its home, its temporary folder, its
  sounds or the day on its clock): a rule that would is given the made-up Mac's instead.
- `checks.sh` builds the UI every time, whatever is exported: `--prepared` is the one way to
  run against the folder as an earlier run left it, and such a run's last line says the UI
  wasn't built, so a pass on yesterday's build isn't taken for today's code.
- A check that reads a date holds on every day of the year, or it fails the gate on an unchanged
  UI when its day comes (due-check.js did from December 20, when a todo due in 12 days is next
  year's and its chip says the year). It says what the window's own rule gives, and has a run on
  the day that differs: `PREVIEW_DATE=2026-12-28` sets the page's clock to noon that day
  (`scripts/preview/clock.js`; only the page's: the board's times stay as snapshotted, so it's
  for what the page dates by itself, the sample todos' due dates). Such a run asserts the day
  it asked for (`window.__PREVIEW_DATE__`) and what the window says on it in so many words: an
  expectation worked out from the page's clock passes on whatever day that clock is on. Only
  `due.ts` words a date by its year today.
- Two `preview.sh` runs at once in one folder share its page, its check and its snapshots
  (`preview.html`, `check.js`, `board.json`), and one can be given the other's: give each a
  `PREVIEW_DIR` of its own, as `checks.sh` gives its `--jobs` sets. That has always been so of
  `.preview`; two runs of `checks.sh` at once in one checkout meet there too. A port is another
  matter: `preview.sh` opens its page only once its own server answers on the port with a word
  of this run's, so a server that already had the port (or took it first) is never read for it.
- On real data the checks read this Mac's board, so one can fail for want of data (no session
  that used Chrome) and says what it missed. `scripts/checks.sh --base <names>` tries each
  failure again with the base commit's UI and checks over the same snapshots, and clears only a
  failure the base's check words the same: one that passes there, fails there on something
  else or on fewer, or gave no result here or there still counts, and so does one whose report
  is cut short, here or there: `prelude.js` keeps the first 2,400 characters of a list of
  failures and ends them with an ellipsis, and what's left out can't be told from what the
  base's leaves out, so it needs a look. It's for real data only (`--fixture --base` is
  refused), and builds the base's UI with the base's own packages when its `package-lock.json`
  isn't this checkout's.
- A run that gives no result (Chrome never showed the page, the run was stopped, a `--jobs` set
  stopped short before it got to it) goes again by itself once the rest are through; every run
  that said how it went keeps what it said, a set saying each as it has it. `src/checks.test.ts`
  runs both scripts over stand-ins and pins all of this, opening no socket, so it runs in a
  sandbox too (`preview.sh` picks its port only when it starts its server).
- The made-up Mac's sessions have keys that read as what they are
  (`claude:claude:checkout-approval`, a session waiting on a call to allow;
  `claude:claude2:checkout-question`, on a question): `PREVIEW_FIXTURE=1
  PREVIEW_TRANSCRIPT=<key>` shows one's made-up conversation and what it waits on, so a run that
  names one needs no real session picked by hand.
- Chrome doesn't drop a hidden page to background priority as WebKit does, so a window slowed by
  that in the app looks fast here (`.claude/rules/windows.md`).
- `scripts/preview/chip-lanes-check.js` checks that no list cuts a chip off.
- After moving CSS rules or reordering `src/styles/app.css`, `scripts/preview/style-diff.mjs` (its
  header says how) records every scene's computed styles from the build before and the build
  after and compares them, element by element, light and dark.
