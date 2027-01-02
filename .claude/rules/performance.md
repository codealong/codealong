---
paths:
  - "src-tauri/crates/core/src/perf.rs"
  - "src-tauri/crates/core/src/perf/parts.rs"
  - "src-tauri/crates/engine/src/engine/publish.rs"
  - "src-tauri/crates/sys/src/throttle.rs"
  - "src/perf.ts"
  - "src/reuse.ts"
  - "src/ui/memoRow.ts"
  - "scripts/perf-summary.mjs"
  - "scripts/preview/*-bench.js"
  - "scripts/preview/rows-check.js"
---

# Checking performance

- `[debug] perf_log = true` in config.toml (no restart needed) makes the engine and every window
  append timings to `~/Library/Logs/Codealong/perf.log`; perf.rs's header says what's in it. It's
  cut at 200 MB, the older half kept as `perf.log.1` (perf.rs `CUT_AT`), so either reads whole in
  perf-summary.mjs; before 2026-11-14 nothing cut it, and it held 540 MB from seven weeks, too
  much for Node to read whole (cut out a week with `tail -n +<line>` and `--log` it). The server
  turns it on from config.toml and the app
  from the board's `perfLog` (lib.rs `on_board`), so the windows' `ui[<window>]` lines are the
  app's to write: from 2026-10-31, when the engine moved into the server, until 2026-11-06 only
  the server turned it on, and the log has no window lines from those days.
- Its `ui[<window>] box:` lines say what moved the caret in a session's reply box
  (src/typingTrace.ts): typing and where it went in, drafts taken from another window, focus,
  the page's own calls that place the caret with where in the bundle they came from (`file:line:col`
  of the minified build: build that commit with `sourcemap: true` to name them), and moves
  nothing in the page made.
- A main thread still stuck a second after the watcher's probe is sampled while it's stuck
  (`/usr/bin/sample`, two seconds, at most every five minutes, and again at ten seconds), and
  `stalls/` beside the log keeps the last 20 reports. The release build is stripped, so
  Codealong's own frames are offsets; a build of the same commit with
  `CARGO_PROFILE_RELEASE_STRIP=false` names them (`atos -o <binary> -l <load address>
  <address>`, the load address from the report's header). A right-click menu runs AppKit's own
  loop on the main thread until it closes, so a probe waits as long as the menu is open: the
  watcher leaves out a wait a menu was open in (lib.rs `MENU_LOOP`, perf.rs `Modal`). Before
  2026-12-01 it didn't, and a sample whose main thread is in `-[NSMenu
  popUpMenuPositioningItem:…]` is a menu held open, not a stall. The menu bar's menus run such a
  loop too and aren't left out. A server asked to become a new build that hasn't come back
  after 15 s and 45 s is read the same way, the perf log on or off: `ps -M`'s thread states (`U`
  is a wait in the kernel) and `sample`'s stacks, into `stalls/handover-<time>.txt`, the last 10
  kept, each named in `server.log` (perf.rs `sample_handover`).
- The engine's thread is watched the same way, with the same limits (perf.rs `watch_engine`,
  `Sampling`): stuck three seconds, and again at ten, the server is read into
  `stalls/engine-<time>.txt` (the threads' states and stacks, the last 20 kept) and the log says
  `engine stuck for 3 s, composing the board (<part>): <where its thread was>`. Its first scan is
  left out. On Linux there are only the states.
- `node scripts/perf-summary.mjs` sums up the app's latest run (its header has the options). A
  window that can't be seen holds pushes and renders the latest when it's shown, so its push
  times are for boards someone saw. A window still counted as shown while the display sleeps
  isn't held, and WebKit slows it then: a `ui[<window>] stall: a 1 s timer ran ~1000 ms late`
  every two seconds (1,800 an hour a window) and main-window commits of 250 to 300 ms, which
  were all of 2026-11-25 22:00 to 11-26 07:00, the display off throughout (`pmset -g log`,
  "Display is turned off"). Those hours are WebKit's throttling, not load: leave them out of a
  week's window numbers.
- The windows are sent what changed in each board, a session at a time (windowfeed.rs), and the
  log's `windows sent` lines say how much, and its `feed to <device>` lines what each linked
  device was fed (peerfeed.rs `perf_line`); only the first push, and a read after a window missed
  one, carry the whole board. The PRs, schedules, todos and bots go an item at a time too
  (windowfeed.rs `LISTS`), and once a bot or schedule has been sent, changes to it go field by
  field (`botPatches`, `schedulePatches`, leaving new items whole under `bots`/`schedules`), so a
  watch or time tick sends a few hundred bytes instead of resending a bot's standing prompt, past
  sessions and run history (12 to 28 KB an item) or a schedule's run config and history (up to
  15 KB). Any other field of the board goes whole when it changes: until
  2026-11-28 the schedules did (some 270 KB, changed by a check every few minutes), 1.5 GB of
  the 2.1 GB the windows were sent from 2026-11-21 to 11-28, a send of 230 to 290 KB with
  "0 sessions in 0 lanes" some thousand times a day. A whole board's cost in a window is
  `scripts/preview/push-bench.js` (forty pushes of the real board
  with one worktree changed, as most publishes are), the quick panel's open, keys and pushes
  `quick-bench.js`, and its keys after a prompt of up to 12,000 characters `quick-long-bench.js`
  (a key cost 48 ms there until the session search stopped marking titles it didn't match),
  typing in the notch's box `notch-keys-bench.js`, and a reply streaming into an open
  conversation, then pushes while it's open, `stream-bench.js`; each header has its command. Rows of the
  board and the sidebar skip rendering when nothing they show changed (`reuse.ts` keeps
  unchanged parts of a push as the same objects, `ui/memoRow.ts` compares rows), which
  `rows-check.js` checks, and so do a conversation's (SessionThread.tsx), its reply streaming in
  drawn on its own at most once a frame (`liveReply.ts`): 500 chunks of a 12,500-character reply
  over 160 rows took 2,000 ms of the page's work and 80,500 row renders before that, 625 ms and
  300 after, and a push 6 ms and 170 row renders, 3 ms and 1 (2026-11-18, in Chrome). The reply's
  Markdown is still drawn whole each frame.
  On this Mac's board (68 sessions, 102 PRs, 2026-11-18) the main
  window's lists (boardLists.ts `useBoardLists`) took 0.5 ms of a push's 8 ms commit in Chrome,
  0.2 ms of the 15 s tick's 6 ms and 0.3 ms of a find-box key's 4 ms, so their memos weren't worth
  narrowing further.
- Every window loads the one bundle (main.tsx imports every window's root). Splitting it was
  tried and left out (2026-11-18): giving the windows other than the board's a page of their own,
  with only their own root's code, took a kept session's first React commit in a WKWebView from 42
  to 34 ms, a desktop card's from 42 to 28 and the quick panel's from 49 to 39 (the bar, peek and
  quick panel are made at launch, so only kept, side, terminal, desktop, lineage and waiting
  windows would feel it), the main window's staying at 60: not worth a second page to keep. Loading
  the main window's dialogs and its Canvas and Schedules views only when opened saved it 3 ms and
  cost Settings 10 ms the first time it opened. Chrome compiles module chunks off the main thread
  and WebKit doesn't, so a split measured in Chrome looks better than it is in the app; in a
  WKWebView nobody sees, WebKit runs no frames, so its first commit is the number, not its paint.
- Every window's typed keys go to the log as `ui[<window>] keys:` lines (perf.ts `useKeyPerf`):
  from the time macOS had each key to the frame after it, and, from 2026-11-16, how much of that
  came before the page had the key. Before then only the quick panel and the peek wrote them, so
  the notch's box had none. A key's own work is small: in the notch 1 ms of script and 1 ms of
  layout in an offscreen WKWebView, in the quick panel 4 ms of script in Chrome (2026-11-16).
  The quick panel's median per second was 13 to 15 ms at a load under 100 and about 20 ms at 400
  (2026-11-10 to 11-14), and 29 ms at 300 on 2026-11-16. Most of it comes before the page has the
  key: at a load of 15 to 90 (2026-11-16) the notch's keys were drawn 18 to 24 ms after them, 13
  to 19 ms of it before the page had them, and the quick panel's 14 to 20 ms, 8 to 13 before. Real
  key events handed to an offscreen WKWebView (`keyDown:` on the web view, through WebKit's own
  handling and its message to the page's process) reached the page in 0 ms (median) and were
  drawn in 3, so that wait is before WebKit has the key: WindowServer handing it to the app, and
  the app's main thread taking it. A 5 s sample of the app's main thread while nobody typed found
  it 95% idle, its busiest work WebKit asking WindowServer which window is under the pointer on
  each mouse move (`windowNumberAtPoint`, a round trip to WindowServer), and WindowServer was
  using 60 to 76% of a core.
- A server's first pass over the search index logs `search index: read <MB> in <time>, <n>
  files`, and from 2026-12-08 `, <k> of them from the saved index, read in <time>` when it took
  back what the last server saved (search/saved.rs): then the MB are only what was written since,
  about 1 MB where a build from scratch read 5.6 to 5.8 GB, 7 s at a calm load and 67 to 111 s at
  330 to 540 (2026-12-07). A line without it was built from the records. Each save is a
  `search index: saved <MB>, <n> files` line. `saved_index_on_real_data` in search.rs (ignored)
  measures a build, a save and a take-back on this Mac's records.
- The engine thread's own costs on this Mac's real data (composing the board, hashing it, a
  big batch from the file watcher) are `bench_engine_on_real_data` in engine.rs, an ignored test
  whose doc has the command; `/usr/bin/sample` on it names the hot functions, which the stripped
  release build's stall reports can't. It's a debug build, where the engine's own code isn't
  optimized, so compare its numbers with each other, not with the log's. The shared build
  directory's test binary is rebuilt by whichever checkout tests next: copy it aside to compare
  before and after.
- A new line in a session's record reaches the board only when the engine's thread gets to
  it, so nothing on that thread may wait on another program: at a load of 200 to 700, `ps`
  took 3 to 7 s and an `lsof` half a second (2026-10-16), and it can take minutes on macOS, which
  is why the table is read without it there (`tauri.md`). The tick's process table is listed on
  a thread of its own (`engine/readers.rs` `Engine::list_processes`), the readers look at it as it lands
  (`Reader::processes`) and every look after has it, and open files come from the kernel
  (`procs::open_files`). Antigravity's reader goes over every conversation of an account at each
  change, some 900 on one Mac: 70 to 100 ms while macOS has their files at hand, 450 to 720 ms at
  a quiet load once something has looked up more files than it keeps (`kern.maxvnodes`, 263,168,
  which a `find` over the worktrees passes in seconds), and 4.4 s at the worst, 23 minutes after
  any conversation's last step (2026-12-14: 25 glances of a second or more). Waiting for `agy`'s
  databases wasn't it: over 2.4 hours the next morning, turns running, their locks were held 46
  times, 9 ms in the middle and 71 at the longest, none near that time's slowest glances, 634 to
  872 ms. Its reads go on a thread of their own (`antigravity/off_thread.rs`,
  `Reader::landed`), which the log has as `read antigravity, off the engine's thread`, and hold
  the engine's for 2 ms. The log's `engine lag` lines say the thread was held; the lines just
  before them say by what (`glance <harness>`, `tick <harness>`, `processes <harness>`, `engine
  tick`, `rescan repos`, each when it took 50 ms or more), and an engine stall with none of them
  is a sample's job, which the log now takes itself (`engine stuck`, above). Until 2027-01-01 a
  stall wrote a lag line for each second it lasted, all at its end; from then it writes one, as the
  main thread's does, so count lags apart across that day. A slow `fs batch` names its paths when
  it had three or fewer, or when it took a second or more (the first five, and how many more;
  perf.rs `batch_at`), and a big one the folders most were in. Before 2026-12-05 one of 4 to 999
  paths named none, however long it took.
- Composing a board waits on nothing that could take long: every change waits on the engine's
  thread, and a board is composed for each. Two in three days took 28.7 s (2026-12-29, at a load of
  674) and 15.7 s (12-31, at 69), where every other took 150 to 460 ms, and the log couldn't say on
  what. A board that takes a second now names its parts that took longest, `slow compose, 15661 ms:
  modes 15402 ms, usage 80 ms, …`, by what publish.rs and sessions.rs say they're on
  (`perf::doing`; a harness's name is its reader's sessions). Give a new part of the board its own.
  Looking for what those two waited on found four ways composing waited on another process, all
  closed:
  - KERN_PROC_PID, which waits for a process in the middle of an exec until it's over (`tauri.md`):
    it was asked of each live terminal session's process and of all those above it, for the modes it
    can be switched to and whether it can be stopped, several times a board. Shown with a process
    of our own held in its exec: the board took 4.9 s, as long as the exec, and 7 to 18 ms before
    and after; it takes 8 ms meanwhile now. This is the likeliest to have been behind the two, and it isn't proven: nothing
    recorded which process, if any, was in an exec then.
  - A login shell (`detect::shell_finds`), asked every ten minutes about an account whose command
    line isn't on the PATH: the engine's thread goes by what it last said
    (`detect::never_wait_for_shell`).
  - The side conversations' lock, held while a copy's process is started: what the engine's thread
    asks of them is as it was just before (side.rs `unless_starting`), Claude Code's reader's
    question too, which processes are copies (`side::runs`, outside composing). Not behind either:
    the board after it would have said `sides` changed.
  - The move queue's, held while a login shell was asked whether an account a bot's stopped session
    could go to has its command line (found 2027-01-01 by its test, on the engine's thread, whose
    `emit` runs the automations, and on two others). It's asked before the queue is taken, and the
    engine's thread leaves a pick the shell hasn't answered for to the 15 s clock (agentmove.rs
    `accounts_known`).

  What's left is locks another thread holds across a small file's write (origins.json, the held
  messages), milliseconds unless the disk stalls: the line would name them. And a session moved to
  another account as a copy of its side conversation starts waits for that start on the engine's
  thread (`side::follow`, which changes what the lock holds). KERN_PROCARGS2 is asked too and
  doesn't wait for an exec.
- What the log calls `compose` is all `publish` does before it hashes the board, so it includes
  what's asked of the decision models (`jev_look`). At 255 worktrees and 1,097 sessions, 988 of
  them archived, that was a quarter of the engine thread's time and the schedules a sixth, of 155 ms
  a board (2027-01-01): which model may read a session is looked for in every worktree
  (`decisions::worked_in`, `Path::starts_with`, 45 ms of CPU for them all), and was before asking
  whether there was anything to ask; and a rule's next time asked the clock for every time of its day
  (`schedules/rule.rs` `on_day`), a `mktime` of 3.4 µs each and 288 of them for `every 5m`. What
  runs on every board goes by what's new first. The release build is stripped, but the parts'
  names (`perf::doing`) are strings in it: `sample` the server, and the last one loaded before a
  hot return address (`objdump -d`, its `adrp`/`add` pairs) says which part it's in. `sample`
  counts waiting for a CPU as work, so at a high load go by how `ps -M`'s times grow.
- What you send and what comes of it are in the log by window (from 2026-12-25): `ui[<window>]
  sent: went in … ms, taken by … ms, read back by … ms` says how long after you sent it a message
  was in the session, on the board and in its conversation's record as read there (ahead.ts
  `delivered`), and `ui[<window>] read: <n> new, the last … ms after it was written` how far behind
  its session an open conversation was. Before then a conversation read its record only as a board
  said the session had done something, about a second after it had and three at worst; from then the
  watcher tells the windows reading it as the record grows (the engine's reading.rs), ahead of its
  batches and the board. A read of a step written long before (a reply its harness held back, a
  first read after a while away) says so in the same words, so go by the middle of many.
- Git is the engine's biggest cost and starts during load by construction. `throttle.rs` spaces
  runs in one worktree two seconds apart and publishes git-only changes in two-second batches
  (session changes still go out at once); `procs.rs` runs git at nice 10
  (`run_background`) and puts the git threads in the utility QoS class (`utility_thread`). At
  launch, worktrees with the latest activity go first.
- The file watcher has an FSEvents stream for the records and Codealong's own files, and one for
  each repo (`watch.rs` `streams_for`). When a build's burst overflows macOS's queue for a stream,
  FSEvents marks every folder it watches to be looked at again ("rescan: user dropped"). Until
  2027-01-01 one stream had them all, idle repos too: 6,298 such events in five minutes on 47
  folders (2026-10-28), and 145,948 in 15 minutes on 62, where a stream each was told 2,277 times
  and each time of its own folder (a trial of four setups side by side, load 500 to 670; a 250 ms
  latency or a raised callback thread changed nothing). Those run git only as throttle.rs
  `Drops` allows, and the log says `watcher dropped events in N folders`. Busy worktrees
  (changed within 2 min) run git at once and at most every 30 s; quiet worktrees defer until
  10 min after their first unserviced drop (changed 2026-12-26: in a week's log, overflows came
  in multi-wave episodes minutes apart and after restarts, so sweeping quiet worktrees on the
  first drop made nearly every episode sweep twice—58.5% of all git runs, cut ~39% by deferring
  quiet drops, ~30% without restarts). That left 76% of the 221,549 runs of the two weeks to
  2027-01-01 to sweeps of nearly every worktree, 40% of them 10 min after a drop and 26% at the
  186 times a server started, most in worktrees no agent had been in for days. So an idle one (no
  session running in it, nothing done there for an hour: engine/gitkept.rs) waits an hour after a
  drop, and a new server takes up what the last one wrote down of it (`git-kept.json`) while its
  HEAD, branch and default branch are where they were: `git at launch: N worktrees, M as the last
  server left them`. A git run that finds a worktree as it was asks for no
  publish, and `publish skipped` says what asked for it.
- The engine's own thread is user-initiated (`user_initiated_thread`), ahead of the agents'
  builds. In the utility class from 2026-09-24 it sat at priority 20 in `ps -M` and, at a load
  of 30 to 130 on ten cores, messages waited 15 to 40 s for it while it used ~4% of a core and
  composed a board in 66 ms (2026-10-20): its lag was waiting for the CPU, not work. A thread on
  macOS starts in the default class whatever its starter's, so the threads the engine spawns
  keep theirs.
