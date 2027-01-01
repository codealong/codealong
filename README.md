<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" alt="" width="112" height="112" />
</p>

<h1 align="center">Codealong</h1>

<p align="center"><strong>Every coding agent you run, in one window.</strong></p>

<p align="center">
  Answer your agents from your MacBook's notch. Have an agent review every pull request,<br />
  on the plans you already pay for. Start work from any app, on the account with room.
</p>

<p align="center">
  It works beside the agents you already run: Claude Code, Codex, OpenCode, Antigravity, Cursor and Aside,<br />
  in your own terminal and in their desktop apps, on every account and machine you have.<br />
  Free and source-available, for macOS and Linux.
</p>

<p align="center">
  <a href="https://www.codealong.com/download"><img src="docs/images/download.svg" alt="Download for macOS" width="232" height="48" /></a>
</p>

<p align="center">
  or <code>brew install --cask codealong/tap/codealong</code>
</p>

<p align="center">
  <a href="https://github.com/codealong/codealong/releases/latest"><img src="https://img.shields.io/github/v/release/codealong/codealong?label=release&color=1f6feb" alt="Latest release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MITNC--1.0-red.svg" alt="MIT + NO CLAUDE License (MITNC-1.0)" /></a>
  <a href="#what-works-with-each-agent"><img src="https://img.shields.io/badge/macOS_13%2B_%C2%B7_Linux-555" alt="macOS 13 or later, and Linux" /></a>
  <a href="https://github.com/codealong/codealong"><img src="https://img.shields.io/github/stars/codealong/codealong?style=flat&color=d4a72c" alt="Stars on GitHub" /></a>
</p>

<p align="center">
  <a href="https://www.codealong.com"><strong>codealong.com</strong></a>
  &nbsp;·&nbsp; <a href="#get-started">Get started</a>
  &nbsp;·&nbsp; <a href="#a-tour">Tour</a>
  &nbsp;·&nbsp; <a href="#what-works-with-each-agent">Supported agents</a>
  &nbsp;·&nbsp; <a href="#faq">FAQ</a>
  &nbsp;·&nbsp; <a href="docs/guide.md">Full guide</a>
  &nbsp;·&nbsp; <a href="#on-linux">Build for Linux</a>
</p>

<p align="center">
  <img src="docs/images/notch-demo.webp" alt="A short film of the bar docked in the MacBook notch, over a dusk landscape, working through what waits on you: Command-Return allows a session's git push and goes on to a session that asks a question, an answer is picked, a teammate's pull request that an agent already reviewed is approved, three finished turns are marked seen, and the notch closes with nothing waiting and six agents at work." width="100%" />
</p>

<p align="center">
  <sub>Everything that waits on you, a keystroke each, over whatever app you're in:<br />
  allow a command, answer a question, sign off on a pull request an agent has reviewed.</sub>
</p>

## Why Codealong

Running coding agents in parallel gets messy fast: a dozen terminal tabs, the Claude and Codex
apps, two or three accounts, and no way to tell which agent is waiting on you without clicking
through all of them. Then the pull requests they open pile up, waiting on a review.

**Codealong works beside the agents you already run. There's nothing to move into.** It finds
every agent session on your machine, wherever it started, shows what each one is doing, and brings
the ones that need you to wherever you are. Keep starting agents in your own terminal and in the
Claude, Codex and Cursor apps: Codealong reads the records each one already writes. It doesn't
wrap, proxy or replace anything, and it needs no account, no API key and no server.

## Every agent, account and machine on one board

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/sessions-dark.webp" />
    <img src="docs/images/sessions-light.webp" alt="Codealong's Sessions view: every agent session on two machines in one list, each with an emoji beside its title to know it by, the three that need you first, then finished turns and running agents. One open on the right wants to run git push, with Deny, Always and Allow. Plan usage for every account runs along the foot." width="100%" />
  </picture>
</p>

Every session from every agent and account, wherever you started it: your terminal tabs,
background jobs, the Claude and Codex apps. Sorted into *Needs you*, *Your turn*, *Working*, *In
review* and *Idle*, and organized the way your work is:
**project → repo → worktree → branch → pull request**.

- **Read and reply.** Any session's whole conversation, with its tool calls, images and links,
  searchable, and a box to reply. Or double-click to open it where it lives: its exact terminal
  tab, its Claude app session or its Codex thread.
- **Know where your plan limits stand.** Each account's limits along the window's foot, always in
  view, and what your sessions used against what your plans cost.
- **All your machines.** Link them and each shows the others' sessions beside its own; allow it,
  and you answer an agent on your desktop from your laptop. Settings › Accounts shows each account
  on every machine, and signs one in on a machine you aren't at. An
  [iPhone app](https://github.com/codealong/codealong-ios) is on the way.

## Keep the agents you already run, where you run them

Apps that host your agents, in their own window or their own terminal panes, see only what you
start inside them. Codealong sees what you already run, and leaves it running where it is.

- **Start agents the way you do now.** In your own terminal, as a background job, in the Claude,
  Codex, Cursor or Antigravity app. Each shows on the board as it starts: nothing has to be
  launched from Codealong, and the quick panel is there for when it's quicker.
- **The desktop apps are on the board too.** A Claude app session or a Codex thread sits beside
  your terminal sessions, with its conversation and its status. It takes your reply from
  Codealong, and a double-click opens it in its own app.
- **Each agent stays its maker's.** Its own tools, prompts and permission rules, and its new
  features the day they ship. Nothing sits between an agent and its model.
- **Nothing to move out of, either.** Quit Codealong and every agent in your terminal or its app
  carries on, asking you the usual way.

[What works with each agent](#what-works-with-each-agent) says what Codealong can do with every
one. Where it can't act, it opens the session where it lives.

## An agent reviews every pull request, at no extra cost

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/pr-review-dark.webp" />
    <img src="docs/images/pr-review-light.webp" alt="The PRs view: a teammate's pull request waiting on your review, which an agent has read first. Its pill says Agent approves, and its Reviews tab shows the review the agent drafted on your account, with a comment on a line of the migration and a box to approve, comment or ask for changes." width="100%" />
  </picture>
</p>

Turn on automatic reviews and each pull request that asks for your review is read by an agent
first, on the account, model and effort you pick, told what to look for by instructions you can
edit. It leaves a **draft review on your own GitHub account**, its comments on the lines they're
about, for you to finish and submit; it can approve for you when it finds nothing that needs
fixing. The PR waits on you only once the agent is done, new commits are reviewed again, and your
sign-off is one keystroke from the notch.

- **No new bill.** A review is an ordinary agent session on the Claude or ChatGPT plan you already
  pay for, on whichever account has room. No review bot to pay for by the seat, no API key, no
  charge by the token. The Analytics window shows what your sessions would have cost at API prices,
  against what your plans cost.
- **Nothing to install on GitHub.** No GitHub App, no admin to ask, no review service in between:
  the agent runs on your machine in your checkout, reads the PR through your own `gh` sign-in, and
  your code goes only to the model provider you already use.
- **Another model reads what one wrote.** The reviewer prefers another agent than the one that
  wrote the PR: Codex reviews what Claude Code wrote, and the other way round.
- **Checked before you read it.** A second agent tries each finding against the code and drops
  false positives and nits before the review is drafted or handed back.
- **Your own agents' PRs too.** Each PR a session of yours opens can be reviewed the same way, and
  the review handed back to the session that wrote it to fix, before a teammate looks. Nothing
  goes on GitHub.
- **Shared with your team.** A `.codealong/config.toml` committed to the repo carries what every
  review looks for, and which verdicts an agent may never submit.

*Review with…* (⌃⌘R) starts the same review by hand on any PR, and *Ask* puts questions to an agent
that has read the whole diff. More in
[Pull requests, with their agents](#pull-requests-with-their-agents).

## Your notch is an inbox for your agents

Codealong docks in your MacBook's notch. Closed, it counts everything that waits on you: agents
that want to run something, questions, pull requests to review, finished turns. Press **⌥⌘.** in
any app and it opens on the agent that has waited longest, with the call it wants to run and
**Allow**, **Always** and **Deny**. **⌘⏎** answers and brings up the next one. You never leave
your editor.

- **Approvals, questions and replies.** A question comes as choices to pick, with a box for an
  answer of your own. Deny a call and say what to do instead in the same keystroke.
- **Pull requests too.** A PR waiting on your review is in the same queue, with its diff and its
  checks: ⌘⏎ approves it.
- **No notch needed.** An external display gets one drawn for it. Or float the bar over every app,
  as it does on Linux, keep it in the menu bar, pin a session to your desktop, or work through
  everything in the *Waiting on you* window.
- **Later is a key away.** ⇧⌘H snoozes what can wait for as long as it needs, until its CI
  finishes, its turn ends or its usage limit lifts, say, ⌃⌘1 to ⌃⌘7 for a time of your own, and a
  short sound says when something new needs you.

Approvals and questions are answered there for Claude Code, OpenCode, Antigravity's command line
and any agent you run inside Codealong, and approvals for Codex's and Cursor's command lines in the
terminals that let Codealong answer them; the rest show what they wait on and open where they ask
([what works with each agent](#what-works-with-each-agent)). More in
[Answer agents without switching apps](#answer-agents-without-switching-apps).

## Say what you want done, from any app

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/quick-dark.webp" />
    <img src="docs/images/quick-light.webp" alt="The quick panel: a prompt typed, the todo it matches found, and the agent menu open on Auto, which would start it on claude-work with Opus, above each account's plan usage and models." width="720" />
  </picture>
</p>

Press **⌥⌘/** and type. Codealong finds the session, todo or pull request you mean, by its title,
its branch or what was said in it. Or keep typing a prompt and start it: in the worktree it belongs
in or a new one, inside Codealong (where it goes by default), in a terminal tab, in the background
or in the Claude or Codex app, on this machine or another of yours.

Leave the account on *Auto* and the work goes where there's room: an account near its plan's limit
is passed over, and among the rest it picks the one whose week resets soonest, so no week's
allowance goes unused. More in
[The quick panel](#the-quick-panel-say-what-you-want-done).

## And a lot more

- **[Todos your agents can work.](#todos-your-agents-can-work)** A list for work you mean to hand
  an agent, which agents read, pick up and finish themselves.
- **[Schedules.](#schedules)** Start a session, message one, wake a bot or run a script, every
  weekday at 9, when a deploy goes out, when a PR merges or its checks fail, or on spare plan
  usage before a weekly reset. Nothing is spent watching: an agent runs only when something
  happens.
- **Sessions that pick themselves back up.** Out of plan usage mid-task? A session offers to move
  to an account with room, of its own agent or another, and carry on (a Claude Code one moves by
  itself if you let it), or to snooze until its account has room again. Lid closed
  and the network dropped? It's told to carry on once the connection is back.
- **Agents that hear about their PRs.** Turn on nudges and a review, a request for changes or a
  failing check goes to the session that opened the PR, which takes it from there. Updates come in
  batches, bots' comments are left out, and a read-only copy of the session looks at a failing
  check or a comment first, so a flaky one doesn't interrupt it. It's never told to merge.
- **[A board your agents can read too.](#a-board-your-agents-can-read-too)** With the `codealong`
  command, agents see what the others are doing in the same repo, message one another and hand
  work to another model. One can keep watch over all of them for you.
- **Bots.** An agent Codealong keeps going under a name of its own (`bot:triage`), with a standing
  prompt, notes it keeps between its sessions and the schedules that wake it. You, your schedules
  and other sessions write to it by name; it keeps one session going at a time, compacted as it
  fills and replaced from its notes once its context passes 300k tokens (or on a schedule when you
  opt in), can ask before changing anything, ask you questions and merge a PR on your say-so,
  answer your team or draft your replies to teammates' agents, move with its schedules and notes
  to another of your machines, or be archived and restored later.
- **Project teams.** Share a project's sessions (with pictures and files when you choose to),
  bots, dashboards, channels, direct messages, threads and assignable team todos with teammates,
  and let agents ask a teammate about a PR, directly over iroh with no Codealong server in between.
- **Transcript archiving.** Opt in per project to archive scrubbed transcripts and lightweight git
  diffs to Google Cloud Storage, AWS S3 or R2, or a local folder, keeping boundary accounts local
  unless allowed.
- **Paging your phone.** Let a whole project or selected sessions, bots or schedules page you through
  Pushover or Bark (`codealong session page me`) when a build fails or something needs you, or
  have it notified each time a session asks you something. One that paged you goes to the top of what
  waits on you, and one can mark its work urgent to go ahead of the rest (`codealong session urgent me`).
- **Boundaries.** Keep a set of accounts' sessions' words inside their boundary (optionally
  requiring commercial plans), with their own decision model and emblem drawing: Codealong asks
  you before a read or a message crosses out.
- **Ask on the side.** `/side <question>` asks a throwaway copy of a session, which never hears of
  it. Fork a session, or switch its model or effort, without starting over.
- **[Boards and a canvas](#boards-and-the-canvas)**, dashboards and
  **[voice](#voice-and-meetings)**: a map of the work that's live with what needs you marked, your
  work as a Kanban or laid out in space, pages your agents and scripts keep up to date, a key held
  to talk, a session that takes a meeting's notes. Experiments, off until you turn them on.
- **An app you can change.** Press **⌥⌘,** and a session opens on Codealong's own source, with a
  picture of every window: describe what to change, and it improves Codealong itself.

If Codealong is useful to you, [star it](https://github.com/codealong/codealong): it's
how other people who run agents find it.

## Get started

### Install

#### On macOS

With [Homebrew](https://brew.sh), which also puts the `codealong` command on your PATH:

```bash
brew install --cask codealong/tap/codealong
```

Or by hand:

1. [Download `Codealong.dmg`](https://www.codealong.com/download), the
   [latest release](https://github.com/codealong/codealong/releases/latest)'s.
2. Open it and drag Codealong into Applications.
3. Open Codealong.

It runs on Apple silicon and Intel Macs, is signed and notarized by Apple, and keeps itself up to
date: when a new version is ready, *Restart to update* shows at the foot of the sidebar. Prefer to
build it yourself? See [Building from source](#building-from-source).

#### On Linux

Download an `.AppImage`, `.deb` or `.rpm` (x86_64 or aarch64) from the
[latest release](https://github.com/codealong/codealong/releases/latest); each is signed for
automatic updates (`.deb` and `.rpm` install updates when you choose *Restart to update*). Or build
it from source, under X11. You need Rust 1.100 or later, Node
22.13 or later (not 23), and Zig 0.17.0; Zig builds the Ghostty terminal library Codealong uses.
On Ubuntu 24.04 and Linux Mint 22.x, install the system packages Tauri needs:

```bash
sudo apt update
sudo apt install -y build-essential curl wget file git pkg-config libssl-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev
```

Install Zig and add it to your `PATH`:

```bash
mkdir -p "$HOME/.local/zig"
curl -fsSL "https://ziglang.org/download/0.17.0/zig-$(uname -m)-linux-0.17.0.tar.xz" |
  tar -xJ --strip-components=1 -C "$HOME/.local/zig"
export PATH="$HOME/.local/zig:$PATH"
```

If Linuxbrew's `pkg-config` is earlier on your `PATH` and bundling reports `Can't detect any
appindicator library`, point it at Ubuntu's package metadata:

```bash
export PKG_CONFIG=/usr/bin/pkg-config
export PKG_CONFIG_PATH="/usr/lib/$(gcc -print-multiarch)/pkgconfig:/usr/share/pkgconfig"
```

Then clone and build:

```bash
git clone https://github.com/codealong/codealong.git
cd codealong
npm ci
npm run tauri build -- --bundles deb   # the binary in ../codealong-target/release, the .deb in its bundle/deb
```

Each session Codealong starts runs in tmux, shown in your terminal emulator: Ghostty, kitty,
WezTerm, Alacritty, foot, Konsole, GNOME Terminal, Ptyxis, Xfce Terminal or xterm (`$TERMINAL`
picks one). Keys are Linux's: ⌘ is Ctrl, and ⌥ and ⌃ are Alt. A few things are macOS's alone,
the notch, the Claude and Codex apps, and Antigravity's and Cursor's usage among them;
[the development notes](docs/development.md#linux) say what else differs.

#### On Windows

An early build: download the x64 or Arm64 setup `.exe` from the
[latest release](https://github.com/codealong/codealong/releases/latest) (it isn't signed with a
Windows code-signing certificate yet, so SmartScreen warns; updates are signed and go in at
*Restart to update*), or build from source. It builds, its tests pass and it runs on Windows 11 on
Arm, but it hasn't had much use there. With Visual Studio's C++ build tools (and their clang, on Arm),
Rust, Node, [Git for Windows](https://gitforwindows.org) and [Zig](https://ziglang.org) 0.17:

```powershell
git clone https://github.com/codealong/codealong.git
cd codealong
npm install
npm run tauri build -- --no-bundle   # codealong.exe in ..\codealong-target\release
```

Sessions open in [Windows Terminal](https://aka.ms/terminal), running their commands in Git Bash,
as Claude Code does on Windows. Keys are as on Linux. Codealong's own terminals aren't there yet,
nor typing into a session's terminal, finding its tab or bringing it forward, besides what Linux
goes without; [the development notes](docs/development.md#windows) say what else differs.

**You'll need:**

- macOS 13 or later, Linux under X11, or Windows 10 (version 2004) or later (early build),
  where sessions open in Windows Terminal
- At least one coding agent: [Claude Code](https://code.claude.com/docs), the
  [Codex](https://openai.com/codex/) CLI or app, [OpenCode](https://opencode.ai),
  [Antigravity](https://antigravity.google) or [Cursor](https://cursor.com)
- A terminal: on macOS, [Ghostty](https://ghostty.org) 1.3 or later (the best supported), iTerm2,
  Terminal or [Rex](https://www.superlogical.com/rex) (in beta), and
  [tmux](https://github.com/tmux/tmux) (`brew install tmux`) to start sessions while the screen is
  locked; on Linux, tmux and a terminal emulator
- For pull requests, the [GitHub CLI](https://cli.github.com) signed in: `gh auth login`

### Your first five minutes

1. **Open Codealong.** It finds your agents' accounts by the files they keep: Claude Code's
   `~/.claude` and any sibling folders like `~/.claude-work`, Codex's `~/.codex`, OpenCode,
   Antigravity and Cursor, including accounts your shell's aliases point at. It looks for git
   repos in the folders your agents worked in, and makes a project for each GitHub owner your
   recent sessions worked in. Your sessions show up straight away, wherever you started them.
2. **Go through Set up Codealong**, which opens over the window the first time: tick the
   accounts to show, the folders your code lives in, and your terminal and editor, and, if you
   like, give each session an emblem beside its title, an emoji a decision model picks or a small picture a
   Codex account (or, on macOS, an Antigravity one) draws, so the ones side by side read apart. Its last step
   installs the agent tools: the `codealong` command on your PATH, Codealong's plugin in each
   Claude Code account (so you can answer its permission prompts and questions from Codealong),
   and a skill in every other agent that tells it how to use the board. On macOS, the app menu's
   Set up Codealong… opens it again, and Settings (⌘,) changes any of it. Group your repos into
   projects under Settings › Projects.
3. **On macOS, say yes when it asks.** The first time Codealong opens or focuses a terminal tab,
   macOS asks whether it may control Ghostty, iTerm2 or Terminal. Allow it, so Codealong can bring
   the right tab forward and type your replies into it.
4. **Keep working the way you do.** Start agents in your terminal or their apps as usual. When
   you want something done, press **⌥⌘/** from any app. When agents are waiting on you, press
   **⌥⌘.** to work through them.

## A tour

### The board

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/worktrees-dark.webp" />
    <img src="docs/images/worktrees-light.webp" alt="Sessions grouped by worktree: each worktree a group that folds, with its repo and how far it is from main, the agents working in it beneath, and the ones on a Mac Studio marked." width="100%" />
  </picture>
</p>

Eight views of your work, each in a window of its own if you like (⇧⌘N):

| View | What it shows |
| --- | --- |
| **Queue** | Everything that waits on you, whichever kind it is and whichever of your machines it's on: the sessions that need you, the PRs waiting on your review, yours ready to merge, todos due and finished turns, each open beside the list to answer and go on to the next. |
| **Sessions** | Every agent session in one list, the ones that need you first, or grouped under each project, repo or worktree (its branch, its PR, how far it is from main), in groups you fold and put in your own order. Pin the ones you're watching. |
| **PRs** | Every pull request in your repos, with its review, checks and the sessions that worked on it. Tabs for yours, others' and all of them, what needs you first in each: Review requested, Ready to merge, Needs work, plus Fixing and Working for PRs an agent is at work on. Group them by project, repo or worktree too. |
| **Todo** | Work you mean to hand an agent, with notes, screenshots, labels and what each todo waits on, grouped by project, repo or worktree if you like, with a Mine and Team switch for a project team's shared todos. |
| **Schedules** | Sessions started, messages sent, bots woken or commands run, at the times you set, when something happens or on spare usage, with every run and how it went. |
| **Team** | A project team's inbox, channels, direct messages, threads and settings, synced directly over iroh (with optional offline history and 1Password identity backup); teammates' sessions show in Sessions, shared PRs in PRs, team todos in Todo and shared dashboards in Dashboards. |
| **Board** (experimental) | Your work on boards you make, for the whole project or for a release or a fix: as a **Map**, its live sessions in clusters of related work, what needs you marked and a key to the next; as **Kanban**, todos and sessions as cards in To do, In progress, Validating, In review, Ready to merge and Done (or columns of your own), what needs you first in each; as **Canvas**, laid out in space, a frame per repo, a column per worktree, cards you arrange. |
| **Dashboards** (experimental) | Pages in a project that your agents, schedules and scripts keep up to date with `codealong dashboard`: headline numbers with their history, items by severity or due date, a feed, notes, a board's live sessions, and pages an agent draws itself. |

Select anything to see it in the panel on the right; right-click anything for its menu. The
sidebar, a rail of icons until you open it, holds your places: views, pinned boards and
dashboards, bots, a team's channels and people, and your linked machines. Each list's View menu
narrows it by machine, time span, status, agent, repo and label, and keeps saved views. Plan usage
for every account runs along the window's foot.

Every session and worktree has a status:

| Status | What it means |
| --- | --- |
| **Needs you** | The agent asked you something, wants to run something or hit an error, or a turn has gone quiet, with nothing new for two hours (30 minutes in Claude Code's own sessions), and looks stuck. |
| **Your turn** | It finished a turn you haven't looked at yet. |
| **Working** | It's mid-turn, or a command it left running is still doing something. |
| **In review** | The worktree's pull request is open. |
| **Merged** | The worktree's pull request was merged or closed. |
| **Idle** | Nothing new. A session whose agent has quit is *Stopped*, its conversation kept to resume. |

The Codealong mark shows the most urgent of them all at a glance: red for an error, amber when
you're needed (a review request too), blue for finished work you haven't seen, green while agents
work, and gray when all is quiet.

The bottom bar shows each account's plan limits. Click an account to open *New session* on it,
with its default model selected. An account whose provider
may train its models on what you send (Help improve Claude, ChatGPT's Improve the model for
everyone, Cursor's Share Data, Antigravity's telemetry) has its chip in amber, and its card on hover
turns that off; one whose command line is out of date shows a mark, with Update on its card.

The [heartbeat](docs/guide.md#heartbeat) at the lower right beats once per model call. Its dot
shows how busy your machine is. Hover for machine load and model usage, or click for Analytics.
It compares what you paid with what your sessions would have cost at API prices, day by day
and by account, model, project and session.

### Answer agents without switching apps

When an agent wants to run a command, Codealong shows the call with **Allow**, **Always** and
**Deny**. When it asks you a question, you get its choices to pick from and a box for your own
answer. You can deny a call and say what to do instead in the same keystroke. The agent's own
prompt stays up too, and whichever you answer first counts.

You can answer from wherever suits you:

- **The notch.** The bar starts docked in your MacBook's notch (an external display gets one
  drawn for it; drag the notch there to keep it on that display). Closed, what waits on you is a
  line through the camera: the first few on one side, how many in all and a light for each agent at
  work on the other. Click it and it opens on the agent that has waited longest.
- **The floating bar.** Or float the bar, over every app, on every Space, even over full-screen
  apps, with what waits on you as a line coming toward you, the first of it named: agents that need
  you or have just finished, PRs waiting on your review, your PRs ready to merge and todos that are
  due, with a light behind them for each agent at work. Hover an agent to read the conversation and
  reply. It never takes your keyboard until you click.
- **The menu bar.** Or keep the bar as an icon in the menu bar, with the count of agents that need
  you beside it and a menu that lists them, says whether Codealong's server is running, restarts
  it, and quits the app with the server or without it.
- **Queue** (⇧⌘I) shows everything waiting on you in the main window. Use ⌘] for the
  next card, ⌃- to revisit one you just handled, and ⌃⇧- to go forward again.
- **Waiting on you** (⌥⌘. from any app) lists every agent that needs you, the PRs waiting on your
  review and yours ready to merge, unassigned todos that are due, and finished turns, oldest first
  (or most recent first), in the order Settings › Queue sets. Answer one and the next slides in:
  inbox zero, for agents.
- **Pinned to your desktop.** Keep a session floating over your other windows, pin a session,
  worktree, todo or PR there as a small card, or pin a bot as its face with what it asks you
  popping up over it.

A short sound tells you when an agent starts to need you or finishes its turn, so you hear it from
another app: not for the session you just answered, and one at most every few seconds. Pick the
sounds, or turn them off, in Settings › Sounds.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/bar-dark.webp" />
    <img src="docs/images/bar-light.webp" alt="The floating bar: a line of what waits on you, the first of three sessions that need you named and the rest behind it, then a PR to review and three finished turns, each a ring with its emoji or icon, four lights for the agents at work, and three todos ready to start." width="480" />
  </picture>
</p>

The keys are the same everywhere: **⌘⏎** sends your reply (or allows the call) and moves on to the
next agent waiting, **⌘⌫** denies, **⌘E** marks a finished turn seen, **⌘]** skips, and
**⇧⌘H** snoozes a session or a PR for as long as what it waits on takes, and brings it back when
that happens: its CI finishing, its turn ending, its usage limit lifting, something new on its PR,
or the day its reply says the work goes on. **⌃⌘1** to **⌃⌘7** snooze it for 15 minutes, half an
hour, an hour, three hours, until 5 PM, until tomorrow morning or until next week, and its Snooze
menu's Pick a time… for any other.

Approvals and questions can be answered for Claude Code (in a terminal, as a background job or in
the Claude app), OpenCode, Antigravity's command line in a terminal that takes keypresses, and any
agent you run inside Codealong; approvals for Codex's command line too, in a terminal that takes
keypresses, and for Cursor's in Rex, tmux or Codealong's own terminal, where its prompt can be
read. The Codex, Cursor and Antigravity apps and Aside Browser show what they're waiting on, and
open where they ask.

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/waiting-dark.webp" />
    <img src="docs/images/waiting-light.webp" alt="The Waiting on you window: Claude Code asks whether to keep rate-limit counters in Redis or in-process, each choice with what it means, and a box for an answer of your own." width="640" />
  </picture>
</p>

### Pull requests, with their agents

Every pull request in your repos is joined to the worktree and sessions behind it, including the
agent that opened it, pushed to it or commented on it. Colored pills show its review, checks,
conflicts and, in repos that record GitHub Deployments, whether a merged PR is deploying, deployed
or failed to deploy; rows that are your move are marked. Select one for its description, reviews,
checks, comments and diffs.

- **Review, approve and merge** without opening GitHub: merge commit, squash or rebase,
  auto-merge, the merge queue, updating the branch. A merge shows everywhere as you confirm it,
  and comes back with why if GitHub refuses it.
- **Snooze** a review request until later.
- **Nudge a PR's agent**: its primary session (the one that pushed to it most, usually the one that
  opened it, or one you pick) is told when someone reviews, asks for changes or comments, or when
  checks fail, so it takes it from there; it's never told to merge. A session whose next step
  hangs on a PR can watch it (`codealong pr watch`), and is told of its approval, merge or close
  too, resumed for it if it has stopped.
- **Ask about a PR**: put questions to an agent that has read its whole diff.
- **Automatic reviews** (optional): an agent on the account, model and effort you pick reviews each PR
  that asks for your review, told what to look for by instructions you can edit (which can have it
  start subagents of its own), and leaves a draft review on your account with its comments on the
  lines they're about, for you to finish and submit. The agent says whether it would approve or ask
  for changes, which the PR's box suggests, and it can approve for you when it finds nothing that
  needs fixing. The PR waits on you only once it's done, and new commits get reviewed again.
- **A second opinion on your agents' PRs** (optional): each PR a session of yours opens is
  reviewed by an agent on another model or provider (Codex reviews what Claude Code wrote, say),
  kept in Codealong and handed back to its primary session to act on. Nothing goes on
  GitHub.
- **Settings per repo, and shared with your team**: pick a repo in Settings › Automation to set how
  its PRs are reviewed and nudged. A `.codealong/config.toml` committed to the repo shares words
  for every review, which verdicts an agent may never submit, and what to suggest turning on, with
  everyone on the team; each person takes the suggestions or doesn't.

### The quick panel: say what you want done

Press **⌥⌘/** in any app. With nothing typed, it lists what needs you. Start typing and it finds
sessions (by title, branch or PR, or by what was said in them), todos and pull requests: with three
words or fewer, **⏎** opens the first thing found. Four words or more, or anything with a file
attached, is a prompt, and **⏎** starts it, or ⌘F sends it to another session or a bot. At the foot
of the box, choose:

- **the repo** (⌘T), which starts where new work goes in it, and in the same menu **the worktree** in
  it (⌘B): a new one, one ready for new work, the main checkout, or one with work under way;
- **the account, model and effort** (⌘L), or leave it on *Auto*;
- **where it runs** (⌘O, in the same menu): a terminal tab, in the background, the Claude or Codex
  app, or inside Codealong itself. Each account starts where Settings › Accounts says unless you
  pick another for that start; *Make default* there changes it;
- and, with other machines linked, **which machine** (⌘D).

*Auto* picks the account with room (or from your routing group in Settings › Routing): an
account at its usage cap (90% by default) has none, and among those with room it picks the one
whose week resets soonest, so no week's allowance goes unused, until it's within 5% of its cap
(`[routing] buffer`) and what's left is for the sessions already on it. A
question that isn't about any of your repos can go to a chat of its own. Type `/` to find your
repos' skills by name.

**New session in the main window.** **⌘N**, or the + at the title bar's right end, opens *New session*
in place of the selected session's panel, with the same choices at the foot of its box. What you
write is the first message of the conversation, which carries on right there.

**Improve Codealong.** The bulb at the title bar's right end, or **⌥⌘,** in any app, opens the panel on
Codealong's own source with a picture of every Codealong window as it is: describe what to change,
and the session improves Codealong itself. With Codealong's source in none of your projects, the
panel offers to add one. In the installed app, it first offers to have an agent switch you to
Codealong Dev, a build of the source that runs what you change.

**Optional suggestions.** Turn on a decision model (Settings › Decisions, with your own API key for
[TypeSafe](https://typesafe.ai)'s Jev, OpenAI's or Google's, chosen per project) and the panel
suggests where else your prompt could go: the agent already working on it, a worktree of
its own, a new chat, or a todo for later, each with how likely it is and a key to pick it.
Suggestions never change what ⏎ does. It warns you when a running agent may already be doing the
same work, so two agents don't quietly race each other. Everything else works without it.

### Every conversation, readable and answerable

Select a session to read its whole conversation, straight from the agent's own records: your
prompts, the replies as formatted text, and every tool call, which opens to show what went in and
what came out (click a file a tool call read or changed to open it); each finished turn folds into
one *Worked for …* line, and Settings › Appearance picks how much shows (Folded, Compact, Detailed
or Zen). Images you sent, images a reply points to and files an agent presents to you (images,
videos, folders, documents) show in place, and any file it names opens in a preview, wherever the
session runs: on this machine or another of yours. Links to pull requests
show their status, and ⌘F finds words anywhere in the window, the whole conversation among it.

The box at the bottom replies the way that agent takes a prompt: typed into its terminal tab, sent
through Claude Code's background service, started as a new turn in the Codex app, through
OpenCode's service, or straight to the agent, for a session Codealong runs. Paste screenshots or files into it. From there you can also:

- **stop** a turn (Esc twice or ⌘.), **send now** to slip a message into the running turn (⌃⏎),
  **send and mark done** once the turn finishes cleanly (⌥⌘⏎), or turn on
  **Dangerously accept all**, at the foot of the mode menu of a session Codealong runs, so it
  allows tool calls on its own (plans, questions and sign-in links still wait on you);
- **switch a session's model or effort** without starting over (a running Claude Code session, a
  Codex app thread, or any session run in Codealong);
- **ask on the side**: `/side <question>` asks a throwaway copy of a Claude Code, Codex or Antigravity session,
  which never hears of it;
- **fork** a session into a copy that carries on alongside (`/fork`), or **rewind** to an earlier
  question in a copy;
- **copy** any code block, or **run** a shell block (in replies and in ask or approval cards) in
  the session's own shell under its box, where a `cd` carries on to the next block;
- **rename, label, pin, snooze, quiet, mark as done** (which closes its terminal and keeps its
  worktree a few days under Done & Archived), **archive** (which cleans up its worktree right away),
  **delete** (which removes a Claude Code or Codex session and its conversation for good), or
  **move** a session to another account or agent (Claude Code to Codex, say, with a brief of the
  work so far), a Claude Code session to another worktree, or a running session between your
  terminal, the background and Codealong (**Run in**, queued until a busy session is free or moved
  at once with Move now);
- **pop it out** of the main window into a window of its own, to keep it in view as you work.

Out of room mid-task? A session stopped by its usage limit offers to move to an account with room,
of its own agent or another, and carry on (a Claude Code one moves by itself if you let it), or to
snooze until its account has room again; one whose account hit its limit since warns before its
next turn would stop there. Lid closed and the network
dropped? Codealong tells the session to carry on once the connection is back. Terminal quit
partway through a turn? The session says it was cut off, and Carry on picks it up; one running in
Codealong itself is told to carry on as Codealong comes back from a restart.

### Todos your agents can work

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/todo-dark.webp" />
    <img src="docs/images/todo-light.webp" alt="The Todo view: todos in progress with the sessions working on them, todos ready to start and ones waiting on others. The one picked shows its description, labels, what waits on it, and its worktree and sessions." width="100%" />
  </picture>
</p>

A todo list for work you mean to hand an agent, with notes, screenshots and files, labels, and the
todos each one waits on. Start a session from a todo (⌘N) and the two stay linked: the todo moves
to *In progress*, and the first session on it owns it, so a second agent started on the same todo
is told to send its findings to the first instead of redoing the work. Agents can read and update
the list themselves with the `codealong` command.

### Schedules

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/schedules-dark.webp" />
    <img src="docs/images/schedules-light.webp" alt="The Schedules view: a morning CI triage, a check after each deploy, a changelog line when a PR merges and more. The one picked runs when a deploy script prints something new, with its last look and every run." width="100%" />
  </picture>
</p>

Work that comes round by itself: a session started, a message sent to one you keep going or to a
bot, or a shell command run with no agent at all, at times you write in a few words (`weekdays 9:00`, `every 2h`, `monthly 1 9:00`), when a command it
runs every few minutes prints something new (a deploy, a failing build, a new message; a watch that
keeps failing says so on its row and in a notice after an hour), when a PR
merges or its checks fail or a todo is ready, when an account has spare plan usage left before its
weekly reset (`--spare`), or when a script fires it (`codealong schedule
fire`). Each run goes on the account, routing group or Auto you pick, picked again each time, and
what it was for goes to the agent as a file to read, not as words of yours. The Schedules view
(⇧⌘L) lists them with every run and how it went; a run missed while the Mac slept goes once it's
back.

### Open anything where it lives

Double-click a session to bring forward its exact terminal tab in Ghostty, iTerm2, Terminal or Rex,
its Claude app session or its Codex thread, or to resume it in a new terminal. Open a worktree in
your editor: VS Code, Cursor, Windsurf, Kiro, Zed, Sublime Text, Nova, BBEdit, Xcode, the JetBrains
IDEs or Android Studio. ⌃` opens a terminal in the folder of whatever you're looking at. A worktree
whose dev server is running shows a green globe: click it to open the app, in the Chrome profile
you choose.

### All your machines on one board

Turn on Settings › Devices on each machine and link them once: on your
[Tailscale](https://tailscale.com) network both show the same six digits and you say yes; anywhere
else, you enter a link code. Each machine then shows the others' worktrees and sessions beside its
own, with a badge saying which machine each one is on. Read any conversation from any machine, and
see combined Analytics across your linked computers. Turn on remote control at a machine, and your
other machines can send its sessions messages, answer their approvals, open and type into their
Codealong terminals, run commands there and start work there; opt in under Settings › Devices to
merge personal todos or share read-only dashboard copies too. Machines talk to each other encrypted
end to end, through Tailscale or [iroh](https://iroh.computer): directly where they can, otherwise
through iroh's public relays, which pass along packets they can't read. There's no Codealong server
in between.

**On your iPhone**, [Codealong for iPhone](https://github.com/codealong/codealong-ios) links with
your machines the same way and lists every session, most urgent first, to read, and where a machine
has remote control on, to reply to, approve and start. It's early, and for now you build and install
it yourself: Get the iPhone app, in Settings › Devices, starts an agent that does it with you.

### A board your agents can read too

The `codealong` command (installed from Settings › Agents) and its skill let your agents see what
other agents are doing in the same repo, pick up and finish todos, check which account has room,
message another session, or start one. It answers in JSON when an agent runs it, and in tables
in your terminal.

```bash
codealong whoami                     # which session am I, who else works here, my todos
codealong sessions find "rate limits"
codealong todo list --ready
codealong accounts --usage
codealong start --todo <id>
```

`codealong --help` lists everything, and so does
[the skill's reference](skills/codealong/references/reference.md).

A bot can also keep watch over your sessions for you, as an orchestrator: Keeps watch over in its
settings, or `codealong orchestrator start [project]`, has one keep watch over a project or all of them.
Codealong wakes it only when something needs a look, at most every 15 minutes; it tags what waits on
you, suggests replies and flags agents getting in each other's way, without messaging any of them,
and speaks only for what you don't see already ([its skill](skills/codealong/references/orchestrate.md)).
Each orchestrator is a bot: an agent Codealong keeps going under a name of its own, with notes it
keeps between its sessions and a conversation view of its own apart from its sessions' records.
Make your own with **New bot** in the sidebar: say what it should take care of, or start from a job
like a morning brief or inbox triage, and when it runs. (Or drag a session onto Bots or New bot, or
run `codealong bot add`.) Wake it with more schedules, or write to it by name (`bot:triage`). Any bot or session can delegate work to [helpers](skills/codealong/SKILL.md#helpers)
that report back to it (`codealong start --helper --report`). Helpers can use an existing worktree
or start in a new one.

### Boards and the canvas

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/images/map-dark.webp" />
    <img src="docs/images/map-light.webp" alt="A board as a Map: live sessions in three clusters of related work, lines joining the ones that belong together, the five that need action outlined in amber and marked Approve, Merge or Asks you, and the ones at work in green." width="100%" />
  </picture>
</p>

Your work laid out in space, on boards you make: for the whole project, or for a release, a fix or
an investigation. A board holds what its rule takes in (a label, a stage, a repo, what needs you)
and what you add from any row's menu, and shows it three ways:

- **Map**: what's live now, related sessions drawn together in clusters, each card led by what it
  wants of you. Tab goes to the next one that needs you.
- **Kanban**: todos and sessions in columns by how far the work has got, or columns of your own.
- **Canvas**: a frame per repo and a column per worktree, to remember work by where it is. Add notes
  and frames, and pan and zoom as in Figma; zoomed out, every card becomes a block in its status
  color.

Agents can put their work on a board with `codealong board add`. Boards are an experiment, off until
you turn them on in Settings › Experimental.

### Voice and meetings

Voice is an experiment too (macOS 26, Settings › Experimental). Hold ⌥⌘[ and talk, and what you
said is typed where your caret is in Codealong, or from another app into the quick panel, which
opens to hear it; hold ⌥⌘] to talk to the bot that keeps watch from any app. Or talk with a session or
a bot hands free (Talk in its menu): it does what you say and its replies are read out, by
a voice on a ChatGPT plan of yours. Use Talk in Queue to go through everything waiting on you
out loud, and what can't be taken back shows on screen first, with time to cancel it.
And a session can listen to you (Talk, written replies) or to a
meeting (Listen…), using this Mac, another linked Mac's ear or your iPhone's: it takes your spoken turns,
keeps notes, coaches you a few words at a time beside your camera, or files a todo for each thing
a customer asks for. Press ⌥⌘= as one begins (Listen now) and Codealong hears it from then on, with
a session started for it; or have a session you already have listen (Listen… in its menu). Let it
read your calendar and it counts down to each meeting and offers to take its notes as it starts,
keeping each meeting's transcript and notes in a folder of its own for any session to work from
afterwards. Speech becomes text on your Mac, with macOS's own model, except in Talk, whose audio
goes to OpenAI; Codealong keeps none ([the guide](docs/guide.md#voice) has the rest).

## What works with each agent

**Agents:** Claude Code (in a terminal, as background jobs and in the Claude app), Codex (the CLI
and the app), OpenCode, Antigravity, Cursor and Aside Browser (new). The table below says what Codealong can do with every
one.

**Systems:** macOS 13 or later, on Apple silicon or Intel. Linux too, under X11 (`.AppImage`,
`.deb` and `.rpm` on the releases page, or [built from source](#on-linux)): sessions run in tmux,
shown in your terminal emulator, and a few things are macOS's alone, the notch and the Claude and
Codex apps among them ([what differs](docs/development.md#linux)). Windows is an early build
(unsigned setup `.exe` on the releases page, or [built from source](#on-windows)): sessions open in
Windows Terminal, and Codealong's own terminals aren't there yet.

Codealong reads what every agent already writes, so it sees all of them. What it can do from
there depends on what each one lets another program do. **Where it can't act, it opens the
session where it lives.**

| Agent | Sees it | Sends prompts | Answers approvals | Starts sessions | Several accounts | Usage limits |
| --- | :-: | --- | --- | --- | :-: | --- |
| **Claude Code** in a terminal | ✓ | Types into its tab | ✓ | ✓ | ✓ | Weekly, per model; 5-hour where the plan has it |
| **Claude Code** background jobs | ✓ | Its background service | ✓ | ✓ | ✓ | Weekly, per model; 5-hour where the plan has it |
| **Claude app** | ✓ | As a message from another session | ✓ (with the plugin) | Opens it with the prompt | Its signed-in account | Shared with Claude Code |
| **Codex CLI** | ✓ | Types into its tab | In Ghostty, iTerm2, Rex, tmux and Codealong's terminal (with the skill's hook); in Rex, tmux and Codealong's terminal also the ones the hook can't hand over, read off its screen | ✓ | ✓ | Weekly; 5-hour where the plan has it |
| **Codex app** | ✓ | Starts a new turn | In the app | ✓ | Its signed-in account | Weekly; 5-hour where the plan has it |
| **OpenCode** | ✓ | Its own service | ✓ | ✓ | ✓ | You bring the provider |
| **Antigravity** | ✓ | Types into `agy`'s tab, or In Codealong (`agy acp`); the app opens with the prompt on the clipboard | `agy` in a terminal or In Codealong; the app in the app | `agy` in a terminal or In Codealong; the app in its own window | — | Weekly, per model group (with `agy`) |
| **Cursor** (new) | ✓ | `cursor-agent` in a terminal; app chats open with the prompt on the clipboard | `cursor-agent` in Rex, tmux and Codealong's terminal; app chats in Cursor | `cursor-agent` | — | Monthly, Cursor's models and the others (with the app's sign-in, or `cursor-agent`'s) |
| **Aside Browser** (new) | ✓ | Its command line, `aside` (replies, steering, stop) | In Aside | — | Each Aside profile | — (the providers you connect in Aside) |
| **In Codealong** (Claude Code, Codex, OpenCode or Antigravity) | ✓ | ✓ | ✓ | ✓ | ✓ | Per account |

Terminals: Ghostty (the exact tab, keypresses, new tabs beside their worktree), Rex (the same, with
a Rex session for each project), iTerm2 and tmux (typing and keypresses), and Terminal (typing).
Approvals for Claude Code go through Codealong's plugin, which Settings › Agents installs into each
account, and Codex's through a hook it puts in each Codex account beside the skill or, in Rex,
tmux and Codealong's terminal, read off the screen where the hook can't hand one over. *In
Codealong* means the agent runs in Codealong's own panel, over the
[Agent Client Protocol](https://agentclientprotocol.com); it's where Claude Code, Codex, OpenCode
and Antigravity accounts start new sessions unless Settings › Accounts says otherwise. Claude Code,
Codex and Antigravity sessions are joined to the PRs they open or push to from their own records;
OpenCode and Cursor ones by the branch they're on, or by hand (`codealong pr link`).

## Keyboard shortcuts

From any app (change them in Settings › General):

| Keys | What they do |
| --- | --- |
| ⌥⌘/ | The quick panel: find anything, start a session |
| ⌥⌘' | The quick panel on General chat, to start a chat of its own in no project |
| ⌥⌘. | Work through what waits on you, in the notch or the *Waiting on you* window |
| ⌥⌘, | Improve Codealong: the quick panel on Codealong's own project, with pictures of its windows |
| ⌥⌘; | Codealong's window, the one you were in last; pressed there, it hides Codealong |

<details>
<summary>Every key in Codealong's own windows</summary>

| Keys | What they do |
| --- | --- |
| ⇧⌘I · ⇧⌘S · ⇧⌘P · ⇧⌘T · ⇧⌘L · ⇧⌘K · ⇧⌘B | Queue, Sessions, PRs, Todo, Schedules, the board as Kanban, as its Map or Canvas, whichever showed last (with boards turned on); from the notch, the quick panel or the waiting window, Codealong's window on that view |
| ⌘P | Switch project (⌥⌘1 – ⌥⌘9 jump to one, ⌥⌘0 shows them all) |
| ⌘K | The quick panel, in this window's project |
| ⌘N / ⇧⌘N | New session / new window |
| ⏎ | Open the selected session, worktree or PR where it lives |
| ⌘1 – ⌘5 | Open the selected worktree in its terminal, editor, the Claude app, the Codex app or its preview |
| ⌘O | Open the selected PR on GitHub |
| ⇧⌘M | Merge the selected session's PR once it's ready, and mark the session done (it asks first) |
| ⌃⌘↑ / ⌃⌘↓ | Move the selected bot, pin, todo, or worktree heading (Sessions grouped by worktree) up or down |
| ⌘⏎ | In the reply box: send your reply (or allow the call) and go on to the next agent waiting |
| ⌥⌘⏎ | In the reply box: send your reply and mark the session done once its turn finishes cleanly |
| ⌘⌫ | Deny the call (with nothing typed in the box) |
| ⌃⏎ | Send now, into the running turn (with nothing typed: your queued messages) |
| ⌘1 – ⌘6 | Send a suggested reply, from the reply box (from anywhere in the notch and the waiting window) |
| ⌘. (or Esc twice in the reply box) | Stop the turn |
| ⌘E / ⇧⌘E | Mark seen / mark as done |
| ⌘] / ⌘[ | Next / previous of what waits on you (in Sessions, the notch and the waiting window) |
| ⌃⌘1 – ⌃⌘7 | Snooze: 15 minutes, 30 minutes, 1 hour, 3 hours, 5 PM, tomorrow morning, next week |
| ⇧⌘H (or ⌃⌘8) | Auto Snooze: for as long as what it waits on takes (its CI, its turn, its usage limit, its PR, the day its reply names), back when that happens |
| ⌃⌘P · ⌃⌘A · ⌃⌘R · ⌃⌘U | Pin, archive, rename, mark as unread |
| ⌃⌘0 | Move to top: first in every queue of what waits on you |
| ⌃⌘W | Close the session's terminal (the conversation stays, to resume) |
| ⌘F | Find in the window, as a browser does: the list, the panels, the whole conversation |
| ⌘G / ⇧⌘G | Next / previous match (⏎ / ⇧⏎ in the find) |
| ⌥⌘F | Filter where you are: a PR's files, else the view's list |
| ⌃- / ⌃⇧- | Back / forward through the views and items you visited, or the files in the file preview |
| ⌃` | A new terminal in the folder of what's shown |
| ⌘C / ⌥⌘C | Copy the selected worktree's branch / path |
| ⇧⌘F | Expand the session panel (in Sessions) or the PR panel (in PRs) to the whole window |
| ⌃⌘S | Open or fold the sidebar |
| ⌘= · ⌘- · ⌘0 | Zoom in, out, actual size |
| ⌘R | Reload: read again what the window shows, from GitHub too, keeping your place |
| ⇧⌘U | Analytics: what sessions used and cost, at API prices and paid |
| ⌘, | Settings |

</details>

In the quick panel: **⏎** starts a prompt or opens what a search found, **↓** goes to the rows and
**⏎** then does the one it's on, **⌘⏎** always starts a session, **⌥⏎** opens a session where it
lives, **⇥** answers a session in the *Waiting on you* window, **⌘1** – **⌘9** do a row, **⌘F**
sends the prompt to another session or a bot, **⌘S** lists one type of thing, and **⌘P**, **⌘T**,
**⌘B**, **⌘L**, **⌘O**, **⌘D** choose the project, repo, worktree, agent, place and machine.
On a PR waiting on your review, in the notch or the waiting window, **⌘⏎** approves it, **⌥⌘⏎** comments, **⌃⌘R** has an agent review it and **⌃⌘G** opens it on GitHub. Right-click menus
show every action's keys.

On Linux, ⌘ is Ctrl, and ⌥ and ⌃ are Alt, but for a few keys that would clash there: ⌥⌘1 – ⌥⌘9
are Alt and the digit, ⌃⏎ is Ctrl+Shift+Enter, ⌃\` is Ctrl+\`, and ⌃⌘↑ / ⌃⌘↓ are
Ctrl+Shift+PageUp / PageDown. The menus and buttons show every key as Linux has it. ⇧⌘N and ⇧⌘U
are the macOS menu bar's, which Linux doesn't have; the Analytics button at the foot of the sidebar opens Analytics there.

## Settings

Everything is in Settings (⌘,), as a form and as the text of
`~/Library/Application Support/Codealong/config.toml` (on Linux, `~/.config/codealong/config.toml`).
Codealong writes that file on first run from what it finds on your machine, and watches it, so you
can edit either. The form saves each change in its place, keeping your comments and order, and
`codealong config check` checks a file you edited by hand.

A repo can share settings with everyone who works on it in `.codealong/config.toml`, read from the
branch its pull requests merge into (so a change goes for the team once it's merged), and
`codealong config check --repo <folder>` checks one before you push it:

```toml
[reviews]
instructions_file = "review.md"  # .codealong/review.md, added after each person's own instructions; or `instructions = "…"`
never_submit = ["approve"]       # verdicts never submitted as anyone's review, whatever their `submit` says
auto = true                      # suggested: each person takes it in Settings or a PR's Reviews tab, or doesn't
post = "comment"                 # suggested

[reviews.own]
instructions = "Check the tests cover what changed."
auto = true                      # suggested
send = true                      # suggested

[pull_requests]
nudge_about = "feedback-and-checks"  # for everyone
reviews_first = true             # for everyone: PRs waiting on your review come first, before everything else
nudge_by_default = true          # suggested
rerequest_after_fixes = true     # suggested

[team]
agents_ask = true                # suggested: agents ask teammates about the repo's PRs, where a project team shares it
```

Accounts, models, a person's own prompt and what's submitted as them stay each person's: a file
that sets one goes unused, with a notice saying why.

<details>
<summary>An annotated <code>config.toml</code></summary>

```toml
scan = ["~/projects"]          # where repos are found, three levels deep

[apps]
terminal = "ghostty"           # or "iterm2", "terminal", "rex", or "codealong": sessions start in a terminal of Codealong's own, in their panel
editor = "cursor"              # or "vscode", "zed", "xcode"… (Settings lists those installed), or an app's name
browser = ""                   # where links open when no project or account names a profile: "" the system's default, "aside" or "chrome" (Settings › General)
new_terminal = "project"       # a tab beside the same worktree, repo or project (in Rex, the project's own session); or "tab", "window"
move_pointer = false           # move the pointer to a terminal brought forward on another screen
close_command_tabs_after = 10   # minutes after a command Codealong runs in your terminal ends that its tab closes; 0 keeps it (Settings › General)
tmux = "when-locked"           # sessions Codealong starts run in tmux, shown in your terminal: "always"; "when-locked", only while the screen is locked, when Ghostty can't start one; "never" (Settings › General). Either but never, Background starts of agents with no background service run in tmux with no window
run_in = "codealong"           # a session's new terminals (⌃`) and the commands you run from it open in a terminal of Codealong's own under the session; "terminal" opens them in your terminal app

# An optional app in the quick panel's Runs in row and `codealong start --in <name|slug>`
# (from your own terminal) for these accounts in existing local worktrees or folders.
# The listening app gets one newline-terminated JSON object with version (1), cwd, account,
# harness, model, effort and prompt. It answers with {"ok":true} or {"ok":false,"error":"…"}
# and a newline. The same socket can also answer {"version":1,"action":"sessions"} with the
# native session ids the app owns and {"version":1,"action":"open","id":"…"} to open one, so
# Codealong marks those sessions with its name and opens them there instead of resuming them in
# a terminal. Use only a trusted app with a private socket. The pick lasts for one start.
# [apps.session_target]
# name = "Atlas Desktop"
# socket = "~/.atlas/start.sock"
# accounts = ["claude", "codex"]

[appearance]
theme = "system"               # follows the system; or "light", "dark"
zoom = 100                     # the windows and the cards in the notch and peek, in percent, 50 to 200 (⌘= ⌘- ⌘0)
glass = true                   # the main window and the project windows show what's behind them through macOS's glass (on by default; macOS only)
show_keys = true               # keyboard shortcuts beside what they do (on by default); false shows them only while you hold ⌘ or ⌃
tools = "folded"               # a conversation's tool calls: "folded" folds each finished turn into one line you can open; "compact", "detailed", or "zen", your prompts and the agent's final replies alone

[shortcuts]                          # macOS's defaults; on Linux they're Ctrl+Alt+/ and so on
quick_panel = "Option+Cmd+/"        # works in every app; "" turns it off (Settings › General)
chat = "Option+Cmd+'"               # the quick panel on General chat, to start a chat in no project
waiting = "Option+Cmd+."            # the first session that waits on you: the notch, or the waiting window
improve = "Option+Cmd+,"            # the quick panel to improve Codealong itself, with pictures of its windows
main_window = "Option+Cmd+;"        # Codealong's window you were in last; pressed there, hides Codealong
talk = "Option+Cmd+["               # with voice on: held while you talk to the session you're looking at (Settings › Experimental)
talk_orchestrator = "Option+Cmd+]"  # with voice on: held while you talk to the bot that keeps watch
listen = "Option+Cmd+="             # with voice on: opens the quick panel set to listen to a meeting from then on (Listen now)

[decisions]                    # decision models, each feature off until turned on (Settings › Decisions); an old [jev] reads as this
default = "jev"                # the model a project that names none goes to; "none" for none. jev is TypeSafe's Jev, always there
quick_panel = false            # suggestions as you type in the quick panel
sessions = false               # how each turn ended: asks you, stuck, landed, finished, risk
todos = false                  # links sessions to todos, done hints, new todos' labels
pull_requests = false          # review comments that ask for a change
prompts = false                # with [experimental] analytics: what each prompt you typed did with the reply before it

[[decisions.models]]           # a model of your own naming; each provider's key is in the keychain (Settings › Decisions)
name = "luna"
provider = "openai"            # "typesafe" (jev-preview, jev-latest, jev-1.14.0), "openai" (gpt-6-luna) or "gemini" (gemini-decision-1)
model = "gpt-6-luna"
fallback = "jev"               # asked when this one fails for now (429, overloaded, unreachable), for what goes by the default only

[emblems]                      # something to know each session by beside its title (Settings › Appearance)
kind = "off"                   # "emoji" (a decision model picks one) or "drawn" (an account draws one)
account = "codex"              # drawn: the account that draws them; the first that can when unset
prompt = "Pixel art on a 16 by 16 grid, with a dark outline."  # drawn: how; Codealong's own when unset

[search]
days = 14                      # prompts and replies searched this far back; 0 is titles only (Settings › General)

[devices]                      # your other devices (Settings › Devices)
enabled = false
name = ""                      # this machine's name on your other devices; "" is the computer's name
tailscale = true               # find them on your tailnet
port = 47471                   # the TCP port Codealong listens on there, on this machine's tailnet address only (1024 and up)
iroh = true                    # reach linked devices anywhere
remote_control = false         # let linked devices act on sessions here
in_bar = true                  # their sessions show in the bar, the notch and Waiting on you too, while they're connected
sync_dashboards = false        # share read-only dashboard copies with linked desktops that also opt in (Settings › Devices)
sync_todos = false             # merge personal todos across linked desktops that also opt in (Settings › Devices)
automations = "first"          # what your machines share (a review of a PR, a schedule that runs on one of them) runs on one; "backup" runs when no first choice can or a first choice is strained; "never" never runs them locally while still letting other machines review this one's PRs

[limits]
when_hit = "suggest"           # a session stopped at its usage limit offers a move; "move" moves it (Settings › Automation)
continue_when_lifted = true    # tell a session still stopped at its limit to carry on once it lifts (Settings › Automation)
use_expiring_resets = true     # use a limit reset an account holds an hour before it expires, unless you say to let it go (Settings › Automation)

[sessions]
block_flagged_sessions = true # block automatic messages, resumes and account moves once its provider's safety filter ended a turn (Settings › Automation)
continue_after_network_error = true  # tell a session a lost connection stopped to carry on once it's back (Settings › Automation)
continue_after_sign_in = true  # tell a session its account's sign-in stopped to carry on once the account is signed in again (Settings › Automation)
continue_after_restart = true  # tell a session Codealong runs to carry on when Codealong quitting cut off its turn (Settings › Automation)
resume_for_sessions_it_started = true  # resume a session that isn't running, out of sight, when one it started, or the one that started it, sends it a message, or a reporting helper finishes (Settings › Automation)
resume_for_any_session = true  # the same for any session's message, telling it it had stopped; the line above is part of it while it's on (Settings › Automation)
resume_for_pr_news = true      # resume a PR's primary session that isn't running, out of sight, when its nudge has news that asks for work, or any news of a PR it watches, unless another of the PR's sessions runs (Settings › Automation)
live_replies = false           # Claude Code sessions hand Codealong a reply as their terminal shows it, so Codealong shows it as it's written; their terminals then show a reply a paragraph at a time; new sessions only (Settings › Agents)
hibernate_after = 0            # minutes a session in a terminal, a Claude Code background job, or a hosted ACP session sits idle, wanting nothing from you, before it closes to free what its agent holds; opening it or replying resumes it; 0 is off (Settings › Automation)
keep_done_worktrees = 3        # days the worktree made for a session stays after you mark it done (it's Done meanwhile, and Archived once that's gone; Archive removes it at once), before Codealong removes it where nothing in it would be lost, and how long a Claude Code background job's record and scratch files stay once it has finished and its session is done (its conversation stays); 0 removes a worktree as its session is done (Settings › Automation)
keep_conversations = 0         # days a session's conversation is kept on this machine after it was last active, before it's deleted for good (14 or more); 0 leaves it to each agent (Claude Code deletes after 30 days, Codex keeps everything); fewer days than you've agreed to in Settings delete nothing until you do there (Settings › Automation)
keep_conversations_for = {}    # an account's own days, by its name, such as { claude-work = 14 }; 0 leaves that one to its agent
show_started = false           # a session the quick panel starts in the background or in Codealong comes up in the main window as it starts, rather than only joining the list (the quick panel's agent menu, Settings › General)
agent_move = "ask"             # an agent moving its own session to another account (`codealong session handoff me`): "ask" asks you in the session first; "move" moves it once its turn ends, still asking when that account skips permission prompts where this one doesn't (Settings › Automation)
when_bot_signed_out = "move"   # a bot whose session stopped because its account is signed out moves itself to another account of its routing group with room, and carries on; "ask" asks you first, as at a usage limit (a move to another agent, or to an account that skips permission prompts where it doesn't, always asks) (Settings › Automation)
env = {}                       # environment variables for every session Codealong starts or resumes in a terminal, tmux or Claude Code's background service (as its --settings' env there), such as { GOMAXPROCS = "2" }; a project's env goes over them; not for sessions in an app or run by Codealong; not CODEALONG_… (config.toml only)

# [paging]                     # let whole projects or selected local sessions, bots or schedules page your phone (`codealong session page me`, config.toml only; keys stay in the OS secret store via `codealong config pushover` or `codealong config bark`)
# enabled = false              # off until turned on
# provider = "pushover"        # "pushover" (repeats up to 5 minutes until acknowledged) or "bark" (iPhone critical notification)
# allow = ["project:Northwind", "bot:nightly", "schedule:s-daily", "claude:atlas:oak"]  # exact project names (all their sessions, including helpers), bot slugs, schedule ids or full session keys
# include_note = false         # share the first line of `--note` (up to 240 chars) with the service; never from a session in a boundary, or a bot that has been in one
# session_link = false         # a tap opens the session in Codealong for iPhone (shares its key with the service); one in a boundary opens Queue there, by a link that names no session, unless its boundary has session_link too

# [notifications]              # ordinary notifications on your phone (config.toml only)
# asks_you = false             # one when a session has asked you something for 30 seconds, or a Loud one has stopped that long
# through = "paging"           # "paging": the service [paging] names while it's enabled, saying only what it allows; or "codealong": Codealong for iPhone, with [paging] on or off (needs your Apple push key, `codealong config apns`)

[privacy]                      # Settings › Accounts › Privacy checks
level = "private"              # "off", "no-training", "private" (default: no training, error reports, feedback surveys, session sharing, Codex analytics or Cursor desktop telemetry), "no-telemetry" (also disables Claude Code telemetry, breaking Remote Control & live feature flags), or "strict"

[[boundaries]]                 # Settings › Boundaries (disjoint trust boundaries; legacy `[[routing.groups]]` with `boundary = true` are read as these too)
name = "authorized"            # `codealong account check --boundary authorized` (or `--group authorized`) for a repo's guard hook
accounts = ["claude-work", "codex"]  # accounts inside the boundary (disjoint across boundaries; empty matches none)
require_commercial = true      # when true (the default), only members whose provider says they're on a commercial plan count as in it
decisions = "jev"              # the one decision model that may read its sessions, or "none"; without it, Jev, whatever [decisions] default says
# emblems = ""                 # "" (default): follow [emblems], drawing with an account inside this boundary; or a drawing account in this boundary, "emoji", or "none"
# privacy = "strict"           # omit to inherit [privacy] level; or "off", "no-training", "private", "no-telemetry", or "strict"
# session_link = false         # with [paging] session_link on, let an alert link to one of its sessions, which sends that session's key (harness, account name, id) to the paging service (config.toml only)
# chrome_profiles = ["Work"]   # Chrome profiles that are its own: through [browser] devtools_mcp its sessions reach only these, and no others do (config.toml only)
# other_chrome_profiles = false # true lets its sessions reach every other profile too, but for another boundary's; no one else reaches its own either way (config.toml only)
# send_to_machines = false     # true asks you to read and send its sessions' messages to sessions on your other machines, rather than turning them down (Settings › Boundaries)
# share_teams = ["Acme"]       # project names whose teams may receive this boundary's sessions (as Team settings › Sharing shares them), shared dashboard sections, agent PR questions and shared bot memory (Settings › Boundaries)

[routing]                      # Settings › Routing
auto = ""                      # the routing group Auto uses for new sessions and reviews, where a project's `default` names none; "" picks among accounts of the first harness with room
prompt = ""                    # instructions for the decision model in the quick panel to suggest an agent, model or routing group for what you type
buffer = 5                     # percent below each account's usage_cap left for the sessions already running there: Auto stops favoring its soonest reset, and a fallback group moves on, once it's this close (0 to 50)

[[routing.groups]]
name = "reviewers"             # offered in the quick panel, `codealong start --account`, and as the reviewer for PRs
strategy = "alternate-harness" # "usage" (most room / soonest reset), "pace" (balance burn rate toward each reset), "alternate-harness" (rotates across harnesses), "round-robin", or "fallback" (the members in order, each until it's within `buffer` of its cap)
members = [{ account = "claude-work", model = "opus", effort = "high" }, { account = "codex" }]  # each an account on a model (none: Auto's) at an effort (none: the account's own), added in order; [] includes every enabled account that can start

[reviews]
auto = false                   # an agent reviews each PR that waits on your review, and again on new commits (Settings › Automation)
account = ""                   # the account or routing group it runs on; "" for the one Auto would start
model = ""                     # the model it starts on; "" for the account's or group member's own
effort = ""                    # the effort it starts at, with an account named; "" for the account's or group member's own
other_harness = true           # prefer a harness other than the PR author's (from its session here or Co-Authored-By / Generated with trailers)
drafts = true                  # review a draft that asks for your review too; being assigned to one doesn't ask
prompt = ""                    # what it's told to do (what to look for, subagents to start); "" for Codealong's own
start = "no-terminal"          # where its session runs, yours too: "no-terminal" (Claude Code's background service, else Codealong); "codealong"; "background" (tmux with no window where the account has neither); "terminal" (in front, as new_terminal says)
post = "draft"                 # "draft": a draft review of yours to finish; "comment": a comment; "none": stays in the session
submit = "never"               # submit the agent's verdict as your review once posted: "approve", "approve-or-request-changes", "approve-or-comment"; "request-changes" or "comment" never approve
verify = true                  # a second, read-only pass drops false positives and nits from a review before it's posted or handed back, yours too (Settings › Automation)
verify_account = ""            # the account or routing group that pass runs on; "" for a quick one that can run it
verify_model = ""              # and its model; "" for that account's own

[reviews.own]
auto = false                   # an agent reviews each PR a session of yours opened here, and again on new commits (Settings › Automation)
account = ""                   # the account or routing group it runs on; "" for Auto's
model = ""                     # the model it starts on; "" for the account's or group member's own
effort = ""                    # the effort it starts at, with an account named; "" for the account's or group member's own
other_harness = true           # prefer a harness other than the PR's session or trailers
prompt = ""                    # what it's told to do; "" for Codealong's own
send = true                    # hand each review to the PR's primary session; nothing goes on GitHub
send_comments = false          # hand back a review whose verdict is only a comment too, not just one that asks for changes (Settings › Automation)
max_rounds = 3                 # automatic reviews of a PR before they stop (and twice that caps consecutive automatic handbacks to one session across a repo's PRs until a clean/manual review or a prompt from you resets it); 0 for no limit; one you ask for still runs
drafts = false                 # review your draft PRs too; others' go by [reviews] drafts

[pull_requests]
nudge_by_default = false       # every open PR of yours tells its primary session what happens on it (Settings › Automation)
nudge_about = "everything"     # what a nudge tells of: "feedback" only comments and changes asked for; "feedback-and-checks" adds failing checks and conflicts; "feedback-and-merges" and "feedback-checks-and-merges" add a merge to those
triage_nudges = true           # a read-only copy of the PR's session looks at failing checks and comments first, so a flaky check or what's already handled doesn't interrupt it (Settings › Automation)
nudge_bots = []                # bots whose comments tell the session too, by login; [] leaves every bot out, ["*"] takes them all
rerequest_after_fixes = false  # ask a reviewer who asked for changes to look again, as you, once fixes are pushed and nobody said so (Settings › Automation)
reviews_first = false          # PRs waiting on your review come before everything else in the notch, the waiting window and the quick panel

[queue]                        # what waits on you, in the order the notch, the waiting window and the main window's panels go through it (Settings › Queue)
order = ["needs", "reviews", "merges", "due", "unread", "ready"]  # sessions that need you, PRs waiting on your review, yours ready to merge, unassigned todos due, sessions whose turn ended, unassigned todos ready to start (always last); one left out doesn't wait on you, but the sessions' two always do
due_within = 0                 # how many days before its due date an unassigned todo comes due: 0 on the day
newest_first = false           # within a kind, the latest to wait on you goes first, not the one that has waited longest

[sounds]                       # a short sound when something starts to wait on you (Settings › Sounds)
needs_you = "Pop"              # a session asks you something, waits on a call to allow, or stops with an error (on Linux, "message-new-instant")
your_turn = "Tink"             # a session's turn ended (on Linux, "complete")
review_requested = ""          # a PR asks for your review; "" is no sound
meeting = "Glass"              # a meeting in your calendar is about to start, with [voice] meetings on
volume = 60                    # in percent of the system's own; any sound in /System/Library/Sounds or ~/Library/Sounds, or on Linux the freedesktop sound theme's or ~/.local/share/sounds

[repos."github.com/acme/web".reviews]  # yours for one repo, over the above and its team's file (Settings › Automation, the repo picked)
account = "claude-work"        # any of [reviews] but start, [reviews.own] (as reviews.own) and [pull_requests]; what's left out is as they say
post = "none"

[updates]
check = true                   # look for a new version by itself, and of each account's command line (Settings › General); Codealong Dev looks at origin/main
hold = false                   # Codealong Dev only: while it's open, a relaunch keeps the new build aside until you Switch (Settings › General)

[experimental]                 # features still being tried out, each off until it's turned on (Settings › Experimental)
boards = false                 # the Board view, as Map, Kanban and Canvas, Add to board in the menus, and `codealong board`
voice = false                  # the keys held to dictate, Talk (in a session's or a bot's menu), sessions that listen to a meeting (Listen…), and `codealong listen`
analytics = false              # who began each session and turn, what your prompts did, how the sessions you marked done stood (the Analytics window, `codealong analytics`)
experiments = false            # `codealong exp`: one task run by different agents side by side from the same commit, judged, and compared in the Analytics window's Experiments tab
dashboards = false             # the Dashboards view: pages in a project that agents, schedules and scripts write to with `codealong dashboard`

[experiments."two-ways"]       # an experiment by name, once [experimental] experiments is on: `codealong exp run --preset two-ways`; `codealong exp presets` lists them
arms = ["claude-work:opus", "codex+claude-work"]  # at least two, each a worker and, after a +, the account that reviews its work once; a seat is <account>[:<model>][:<effort>]
judges = ["claude-work:opus:high", "codex"]       # blind judges, of different providers if you like, that rank the results; or one `judge`
# judge_mode = "auto"          # auto (rank for 3+ survivors, pairwise for 2), rank, or pairwise
# rubric = ""                  # optional extra criteria for the blind judge(s)
# eval = "npm test"            # a command each result must pass; none needed when the judges decide
# eval_timeout = 600           # gate command timeout in seconds (default 600 when `eval` is set)
# skip_base_check = false      # skip running `eval` on a clean base worktree before launching arms
# max_parallel = 2             # max concurrent trials (default 2)

[voice]                        # once [experimental] voice is on (Settings › Experimental)
locale = ""                    # the language spoken, such as "en-US"; "" for this Mac's own
send_on_release = false        # what you say to the bot that keeps watch is sent as you let go of the key, not put in its box first
tell_every = 20                # how often, in seconds, a session that listens is told what's new, at most (5 at the least)
meetings = false               # as a meeting in your calendar is about to start, offer to take its notes; macOS asks once for your calendar
meetings_folder = ""           # where your meetings are kept, a folder each (transcript.md, notes.md, meeting.json); "" for meetings beside this file
meeting_account = ""           # the account a meeting's session starts on: an account, a routing group, or "" for Auto
meeting_model = ""             # and its model; "" for the account's own
meeting_lead = 1               # how many minutes before a meeting starts it's offered (0 for as it starts, 30 at the most)
meeting_countdown = 5          # from how many minutes before it starts the notch, the floating bar and the Meetings button count down to it, quietly, until it's offered (0 for none, 60 at the most)
meeting_calendars_off = []     # the calendars whose meetings aren't offered, by id; Settings lists them to untick

[aside]                        # Aside Browser's agent sessions, found by themselves when Aside is installed (Settings › General)
enabled = true                 # show them on the board, with the helpers agents start through `aside`, replies from Codealong and their tokens in Analytics
exclude = []                   # Aside profiles to leave out, by their number in ~/.aside/accounts.json (0 for the first)
# command = "aside"            # the Aside command line Codealong replies, steers, stops and archives through

[browser]
devtools_mcp = false           # every account's agents get Chrome DevTools' MCP server (`chrome-devtools`): in the Codealong plugin for Claude Code, in each other agent's own MCP settings; off takes out only Codealong's
# allow_own_connections = true # press Allow when Chrome asks "Allow remote debugging?", only while every connection to it came from Codealong's chrome-devtools-mcp (macOS, with Accessibility for Codealong)
# chrome_profiles = ["Personal"] # the only Chrome profiles sessions reach that way, but for a boundary's own; without it, every one no boundary has

[debug]
perf_log = false               # true logs timings to ~/Library/Logs/Codealong/perf.log, on Linux ~/.local/state/codealong/perf.log (Settings › Advanced)

[prices."some-new-model"]      # API prices for a model Codealong has none for yet, dollars per million tokens (the Analytics window); optional overrides: cache_read, cache_write, cache_write_1h, search, above, priority, ultrafast, fast
input = 3
output = 15
context = 1000000              # its context window in tokens, which a session's context pie fills

[[accounts]]                   # in the usage bar's order: dragging a chip there moves its table
name = "claude-work"           # what the board shows
harness = "claude"             # claude, codex, opencode, antigravity or cursor
home = "~/.claude-work"
command = "claude-work"        # used for `claude-work --resume <id>`
start = "background"           # where new sessions start: terminal, background, claude-app (~/.claude only), codex-app (~/.codex only), codealong; Make default in the quick panel sets it; unset, codealong for Claude Code, Codex, OpenCode and Antigravity where the adapter is installed, else a terminal (the Codex app for ~/.codex)
# acp = "my-adapter --stdio"   # the Agent Client Protocol adapter Codealong runs its sessions through, in place of the installed one
usage_cap = 90                 # Auto, routing groups and reviews pass over it once a meter reaches this percent (default 90)
monthly = 200                  # what its plan costs you a month, in dollars: Paid in the Analytics window
# per_token = true             # it pays by the token (an API key): what its work cost at API prices was paid
# disabled = true              # turned off: Codealong starts nothing on it and leaves it out of the usage bar; its sessions still show
# chrome_profile = "Work"      # the browser profile signed in to it ("aside:Work" for Aside's): the pages its sessions make (Claude's artifacts) open there, and Claude in Chrome pairs with it; without it, [apps] browser
# effort = "max"               # default effort for sessions started on this account, overriding [harnesses.<harness>] effort and the harness's own config

# [harnesses.claude]           # per-harness defaults inherited by accounts of that harness unless an account sets its own override
# effort = "high"              # Claude Code: low, medium, high, xhigh, max; Codex: low, medium, high, xhigh, max, ultra, persistent

[[accounts]]
name = "codex"
harness = "codex"
home = "~/.codex"
command = "codex"              # used for `codex resume <id>`

[[accounts]]
name = "opencode"
harness = "opencode"
home = "~/.local/share/opencode"  # OpenCode's data folder, with opencode.db
command = "opencode"           # used for `opencode --session <id>`

[[accounts]]
name = "antigravity"
harness = "antigravity"
home = "~/.gemini/antigravity" # the app's data folder; its command line's, ~/.gemini/antigravity-cli, is read with it

[[accounts]]
name = "cursor"
harness = "cursor"
home = "~/.cursor"             # the command line's folder; the Cursor app's chats are read with this one

# [transcript_archive]         # per-project transcript archiving to GCS, S3/R2 or a local folder (off per project until opted in)
# idle_minutes = 10            # minutes after last activity before snapshotting an idle session (0 for immediately on idle)
# redact = "redact"            # "redact" (scrub recognized secrets with placeholders), "quarantine" (refuse upload on a high-severity match), or "off" (no scrubbing)
# include_images = false       # keep inline base64 images in raw transcripts (false strips them)
# normalize_paths = true       # rewrite your home folder path to ~ before uploading
# include_git_diff = true      # capture lightweight git start and end diffs alongside transcripts
# max_patch_bytes = 2097152    # uncompressed cap in bytes per captured diff; larger diffs store only `git diff --stat`
#
# [[transcript_archive.targets]]  # named destinations referenced by `[[projects]] archive`
# name = "team-gcs"
# provider = "gcs"             # "gcs", "s3" (AWS S3, Cloudflare R2, MinIO, B2) or "local"
# bucket = "acme-transcripts"  # bucket name for gcs or s3, or destination folder path for local
# prefix = "codealong/v1"      # key prefix inside the bucket or folder
# endpoint = ""                # custom S3 endpoint URL (R2, MinIO, B2)
# region = "us-east-1"         # S3 signing region ("auto" for Cloudflare R2)
# path_style = false           # use path-style S3 URLs (`<endpoint>/<bucket>/<key>`)
# auth = "adc"                 # gcs: "adc", "gcloud", "service_account", "env"; s3: "keychain" (`codealong archive auth`), "aws_cli", "env"; local: "none"
# impersonate_service_account = ""  # GCS service account email to impersonate
# gcloud_account = ""          # `--account` passed to `gcloud auth print-access-token`
# aws_profile = ""             # `--profile` passed to `aws configure export-credentials`
# credentials_file = ""        # path to a GCS service account JSON key (`auth = "service_account"`)
# project_id = ""              # GCP billing or quota project (`X-Goog-User-Project`)

[[projects]]
name = "Acme"
repos = ["github.com/acme/*"]   # with [reviews] auto, a repo of these you haven't cloned is cloned into scan's first folder when a PR there waits on your review
folders = []                   # folders that belong to it too; a repo in one is this project's, whatever its remote
# icon = { picture = "0123456789abcdef.png", dark_picture = "fedcba9876543210.png", monochrome = true }  # kept image(s) chosen in Settings › Projects or `codealong project icon Acme --picture <file>` (`--dark-picture` for dark mode)
chrome_profile = "Work"        # its worktrees' previews, and links into them, open in this browser profile ("aside:Work" for Aside's); without it, [apps] browser
default = "reviewers"          # the routing group a start here on Auto goes on (sessions, schedules, reviews, meetings), in place of [routing] auto; without it, [routing] auto's
routing_prompt = ""            # instructions for the decision model in the quick panel to suggest an agent, model or routing group for new work in this project (combined with [routing] prompt)
# default_bot = "b-abc12345"   # the id of the bot the quick panel offers first for a prompt in this project (Settings › Projects)
decisions = "luna"             # the one decision model its sessions' words may go to, or "none"; without it, [decisions] default
env = { NX_PARALLEL = "2" }    # environment variables for the sessions Codealong starts or resumes in its worktrees, over [sessions] env name by name (config.toml only)
# archive = { target = "team-gcs" }  # opt this project into transcript archiving; optional fields: prefix, include_boundary (default false), only_repos, exclude_repos, include_accounts, exclude_accounts, include_git_diff, include_images, redact, env_redact_files, custom_redact_patterns
```

</details>

Codealong finds each agent by the files it keeps: Claude Code's `~/.claude` and sibling folders,
`~/.codex` and its siblings, OpenCode's and Antigravity's databases, Cursor's `~/.cursor`, Aside's
`~/.aside`, and the
folders your shell's wrappers and aliases point `CLAUDE_CONFIG_DIR`, `CODEX_HOME`,
`CURSOR_CONFIG_DIR` or `XDG_DATA_HOME` at, which also name the account and start it. On first run,
the ones in use or signed in go into config.toml; the rest, and any found later, wait under
Settings › Accounts › *Found on this machine*. What else Codealong keeps beside config.toml is listed
in the guide's [Files Codealong keeps](docs/guide.md#files-codealong-keeps).

## Privacy and safety

- **Nothing of your work leaves your machine unless you turn it on.** Transcripts stay on the
  machine that ran them (per-project transcript archiving is off by default; when opted in, default
  redaction scrubs recognized secret patterns and selected `.env` values before upload, though
  other sensitive values can still remain and `redact = "off"` disables scrubbing), and Codealong keeps only titles, statuses, short excerpts and a local
  search index (`search-index` in the cache folder, only yours to read) on this machine.
  There's no sign-up, and no Codealong server holds anything of yours. Codealong talks only to
  your agents' providers, with their own sign-ins, for plan usage and training settings; to them,
  Homebrew or npm, whichever installed an agent's command line, for its newest version (public
  pages, asked for with nothing of yours); to GitHub through your own `gh` sign-in; and to
  codealong.com to check for updates, which it answers from this repo's releases (or, when the site can't be reached, it asks the releases itself). A check
  tells codealong.com the version and platform you run, which is how copies in use are counted. It
  keeps those with a hash of your IP address, never the address, made with a salt it deletes the
  next day (its database can restore deleted rows for 30 days). `[updates] check = false` turns
  the checks off.
- **Decision models are opt-in, and chosen per project.** Each feature is off until you add your
  own key (TypeSafe's, OpenAI's or Google's) and switch it on, and Settings › Decisions says what
  each one sends (what you type, and your sessions' titles, branches and latest lines). A
  project's sessions' words go only to the model chosen for that project, or to none; a boundary's
  only to its own. Keys stay in your login keychain (on Linux, the desktop's Secret
  Service).
- **Linked devices talk to each other**, encrypted end to end (directly, or through relays that
  can't read what they pass along), and read a conversation or search what was said only by
  asking the machine it's on. Remote control is off until you turn it on at that machine;
  then your linked devices can send prompts, answer approvals, start sessions and end them there,
  and each request is written to `~/Library/Logs/Codealong/devices.log` (on Linux,
  `~/.local/state/codealong/devices.log`).
- **Git is read-only, except for worktrees you ask for or clean up.** Codealong never commits,
  checks out, fetches or resets. When you ask for a new worktree, Claude Code and `cursor-agent`
  make their own; for other agents and sessions run in Codealong, Codealong creates a git worktree
  under `.codealong/worktrees/` (or runs the repo's trusted `WorktreeCreate` hook). Clean up
  worktree…, File › Clean up worktrees…, and the sweep that removes a done session's worktree
  after `[sessions] keep_done_worktrees` days (3 by default) remove a worktree and delete its
  branch only when nothing in it would be lost: no uncommitted file, no commit that isn't on a
  remote (or at a merged PR's commit), nothing running in it. Delete worktree… (only from the app,
  never by an agent or the CLI) lists the first 12 uncommitted or untracked files and the first 12
  unpushed commits with remaining counts (ignored files are deleted too without being listed) and
  discards them only after you confirm. A repo whose worktrees a hook makes has them taken down by its
  own `WorktreeRemove` hook. Git runs with `GIT_OPTIONAL_LOCKS=0`, so it never holds a lock your
  agents need. A pull request is merged only when you press Merge.
- **Only you allow what an agent does.** Agents can see what another agent is waiting on, and deny
  it, but never allow it. With Codealong closed, your agents ask you the usual way.
- **It acts only when you ask.** Codealong types into a session only what you send it, or what
  a schedule you made sends when its time comes. Mark as done, Close idle sessions and Close stale
  terminals end only the sessions and tabs you pick, and their conversations stay, to resume. A
  few days after a Claude Code background job has finished and its session is done, its record and
  scratch files go as `claude rm` removes them (`[sessions] keep_done_worktrees`), and its
  conversation stays. Conversations are deleted by age only once you've picked how long to
  keep them and seen what goes (`[sessions] keep_conversations`, off by default).
- **Sessions you start** in a terminal open in a new one running the account's own command, with
  your prompt passed in the window's environment (`CODEALONG_PROMPT`), so nothing in it is typed or
  needs quoting. A session run *In Codealong*, where new sessions start by default, is a child of
  Codealong's server, allowed what the agent's own permission settings allow, and asks only you; it
  stops if the server does.

macOS will ask you about two things. The first time Codealong opens or focuses a terminal tab, it
asks whether Codealong may control Ghostty, iTerm2 or Terminal (Automation); without that,
Codealong can still open plain Ghostty windows. And a repo in Documents, Desktop or Downloads, or
on a removable drive, makes macOS ask whether Codealong may open that folder, again after each
update. Until you answer, those worktrees show without git, and after ten seconds or so the board
names the folders it's waiting on.

## FAQ

**Is Codealong really free?**
Yes. It's free and source-available under the MIT + NO CLAUDE License (MITNC-1.0), with no account, no trial and no paid
tier. You pay only for what you already pay for: your agents' subscriptions, and a decision model's
key (TypeSafe's, OpenAI's or Google's) if you turn one on.

**What do automatic reviews of pull requests cost?**
Nothing beyond the plans you already pay for. A review is an agent session on one of your accounts,
so it counts against that plan's usage as any session does, and a reviewer passes over an account
that's near its limit. There's no fee by the seat and no API key. An account that pays by the
token, with an API key of its own, pays for a review's tokens as for any other work.

**Do I have to start my agents from Codealong?**
No. Codealong finds every session on your machine, wherever it started: your terminal tabs, Claude
Code's background jobs, the Claude and Codex apps. Keep starting agents the way you do now, and use
the quick panel when it's quicker.

**Does it wrap or proxy my agents?**
No. Codealong reads the files each agent already writes, and starts new work in the official tool:
by default inside Codealong, over the agent's own Agent Client Protocol adapter, or in your
terminal or the maker's own app, as Settings › Accounts says for each account. Nothing sits between
your agent and its model, and no API keys are involved. The optional plugin adds the `codealong`
command, its skills and a few small hooks to Claude Code: with them you can answer its permission
prompts from Codealong, a new session is told its todo and worktree, and a `pkill` that would end
everything on the Mac is turned down.

**Can I use several Claude Code accounts?**
Yes. Each account runs the official Claude Code with its own config folder (`CLAUDE_CONFIG_DIR`),
and Codealong finds them on its own, even from an alias in your shell. Settings › Accounts adds
one, starting it with another account's settings, plugins, skills and MCP servers if you like; the
guide's [Another account of the same agent](docs/guide.md#another-account-of-the-same-agent) has
the steps. With your Macs linked, Settings › Accounts matches each account with the same one on
the others and says how it stands there, and **Sign in…** signs one in on another Mac from this
one. Follow each provider's terms for how you use your accounts.

**Does it change my git repos?**
Only when you ask for a new worktree (Claude Code and `cursor-agent` make their own; for other
agents and sessions run in Codealong, Codealong creates one under `.codealong/worktrees/` or runs
the repo's trusted `WorktreeCreate` hook), when you clean up a worktree or its done-session sweep
runs (removing it and its branch only when nothing in it would be lost: no uncommitted file and no
unmerged commit that isn't on a remote), or when you explicitly confirm Delete worktree… in the app
after reviewing what would be discarded. Otherwise it runs git read-only, and a pull request is
merged only when you press Merge.

**Which systems, terminals and editors does it support?**
macOS 13 or later, on Apple silicon or Intel, and Linux under X11. On macOS, Ghostty is the best
supported terminal; iTerm2, Terminal, Rex and tmux work too, and sessions Codealong starts can run in
tmux shown in your terminal, always or only while the screen is locked. On Linux, sessions run in
tmux, shown in your terminal emulator. It opens worktrees in VS Code, Cursor, Windsurf, Kiro, Zed, Sublime Text,
Nova, BBEdit, Xcode, the JetBrains IDEs and Android Studio, or any editor you name.

**Does it run on Linux?**
Yes, under X11, with `.AppImage`, `.deb` and `.rpm` installers on the releases page or built from
source ([On Linux](#on-linux)): sessions in tmux, shown in your terminal emulator's windows, and
editors found by their commands. Some of what macOS gives it has no counterpart there, the notch
among them; [the development notes](docs/development.md#linux) say what, and how to try it in a VM.

**And Windows?**
An early build, with x64 and Arm64 installers (unsigned) on the releases page or built from source:
[On Windows](#on-windows) says how, and what it hasn't yet. Help is welcome:
[Contributing](#contributing) says where Windows support starts.

**Can I answer my agents from my phone?**
Soon: [Codealong for iPhone](https://github.com/codealong/codealong-ios) is early, and for now you
build and install it yourself (Get the iPhone app, in Settings › Devices, has an agent do it with
you). Today you can answer an agent from any of your machines: link them, and turn on remote
control on the machine the agent runs on.

**How is it different from apps that run agents in their own window, or their own terminal?**
Those apps see only the agents you start inside them. Codealong reads the agents you already run,
wherever they run, the Claude and Codex apps among them, across harnesses, accounts and machines,
and sends new work to the right one. You keep your terminal and your apps.
[How Codealong compares](https://www.codealong.com/compare/) goes through them one by one.

### If something's missing

- **An agent's sessions don't show.** Look under Settings › Accounts › *Found on this machine*, or add
  the account there by hand.
- **A repo's worktrees don't show.** Add the folder it's in to Settings › General (Codealong looks
  three levels deep). Sessions outside your folders are listed under *Elsewhere*.
- **No pull requests.** Sign in to the GitHub CLI with `gh auth login`. A chip at the end of the
  accounts bar says when GitHub is signed out or out of requests.
- **Codealong can't bring a terminal tab forward or type into it.** On macOS, allow it under
  System Settings › Privacy & Security › Automation.
- **Your terminal answers only once you bring it forward.** macOS naps it while it's behind other
  windows. Turn on Settings › General › Keep \<terminal> awake, then quit and reopen the terminal.
- **Something stopped working in the background.** Codealong says so in a chip at the end of the
  accounts bar; click it for what happened and what to open to fix it.

## Contributing

**Contributions are welcome**, most of all another harness (Gemini CLI, Copilot CLI, Amp, Pi, or
whichever one you run) and Windows support. A harness is one module behind the `Adapter` and
`Reader` in `src-tauri/crates/engine/src/harness.rs`, and [adding a
harness](.claude/rules/adding-a-harness.md) says what one needs. Everything Codealong asks of the OS
is in `src-tauri/crates/sys/src/os/`, and what its windows ask in `src-tauri/src/os/`: each area
that makes the OS's own calls has a `macos.rs`, a `linux.rs` and a `windows.rs` giving the same
functions, and what merely differs, a path or a program to run, goes by `os::current()`. The Windows
side is a first cut: it builds, the engine's tests pass and the app runs, but it's had little use;
[what it goes without](docs/development.md#windows) is where to start. [Building from
source](#building-from-source) and [docs/development.md](docs/development.md) have the rest, and
[CONTRIBUTING.md](CONTRIBUTING.md) what a pull request needs: an issue first for anything bigger
than a fix, and screenshots of any changed UI.

## Building from source

```bash
git clone https://github.com/codealong/codealong.git
cd codealong
npm install
npm run tauri dev
```

You'll need Rust 1.100 or later (`rustup`) and Node 22.13 or later (not 23), with Xcode's command line tools
on macOS, or on Linux the packages [On Linux](#on-linux) names. Builds go to `codealong-target`, a
folder beside the clone, which every checkout and worktree of it shares. A development build uses
the same settings and todos as an installed Codealong, and quits it while it runs.
[docs/development.md](docs/development.md) has the rest: building an app bundle, running the tests
and the UI checks, and a map of the code. [CLAUDE.md](CLAUDE.md) has the notes every change follows.

## Learn more

- **[codealong.com](https://www.codealong.com)**: the website, with what Codealong does, how it
  compares with the other tools, and what it costs.
- **[The guide](docs/guide.md)**: every feature in detail, view by view and window by window.
- **[Developing Codealong](docs/development.md)**: building, testing and the code map.
- **[Codealong for iPhone](https://github.com/codealong/codealong-ios)**: your sessions on your
  phone.
- **[Third-party notices](THIRD_PARTY_NOTICES.md)**: the icons, fonts and libraries Codealong
  includes, and their licenses.

## License

Copyright 2026 Gordon L. Hempton. The code is under the
[MIT + NO CLAUDE License (MITNC-1.0)](LICENSE) (`LicenseRef-MITNC-1.0`, source-available:
MIT-style permissions for everyone except Anthropic, PBC); copies carry the
[NOTICE](NOTICE). What it includes from others is under their own licenses, listed in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The Codealong name and logo are trademarks, and
the license doesn't grant rights to them: a fork should go by its own name.
