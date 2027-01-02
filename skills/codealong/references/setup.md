---
name: setup
description: Set up or change the user's own Codealong - make, change or fix a bot, a schedule, a watch or a reminder, or change Codealong's settings (accounts, projects, shortcuts, notifications, reviews, routing). Use when the user wants something looked after, or done regularly or whenever something happens, asks why a bot or schedule does what it does, or wants a Codealong setting changed (/codealong:setup). Not for changing Codealong's source code.
---

# Setting up your user's Codealong

Your user says what they want in a sentence ("triage my inbox every morning", "tell me when the
docs page changes", "use the dark theme"), often in a general chat with no repo around it. You
work out what to make, make it, see that it works, and say what they have now.

The `codealong` skill has every command (its SKILL.md, and `references/reference.md` for each
command's help).

## Ground rules

- What they asked for is your go-ahead: make it, then tell them, rather than show a plan and wait.
  Everything here can be changed or removed after.
- Ask only what you can't find out and what would change what you make: whose mail, which repo,
  which of two bots they mean. Look first: `codealong bot list --table` and `mcp --table`, then
  `schedule list --table` and `worktrees --table`, which can be long, so search them for the words.
  (Their JSON runs to hundreds of kilobytes.) Ask it all at once, with your question tool if you have
  one, and give the answer you'd pick. Take the ordinary choice for the rest, and say what you chose.
- Change what they asked to have changed. A bot, a schedule or a setting you'd do differently is
  something to mention.
- Something that reaches other people or can't be undone (sending mail, posting, merging, paying,
  deleting) goes in a bot's or schedule's instructions only when your user asked for that. Otherwise
  have it write a draft, or ask them first.
- Remove only what they named, and say what goes with it: a bot's schedules (`bot remove
  --with-schedules`), a schedule's runs and notes. To stop something for now, pause it.
- Keys, tokens and passwords never go in instructions, `config.toml` or a reply.
- Files you make on the way (instructions, a copy of `config.toml`) go in your scratch folder, never in
  a repo you happen to be in: they have your user's accounts, paths and business in them.

## What to make

First see whether something there does it already, by its name, then what it's told (`bot show`,
`schedule show`). A bot whose work this is wants another schedule or a line in its instructions, not
a second bot beside it: when your user asked for a new bot all the same, say which one has the work
and ask. A schedule that nearly does it wants `schedule edit`, and a paused one may only want
resuming.

| They want | Make |
| --- | --- |
| Something looked after over time, that they'll talk to, or that has to remember, follow up or start work | A bot, and the schedules that wake it |
| The same task at set times, each run on its own | A schedule with `--prompt`: a new session each run, with `--notes` when it should know what the last found, or one that goes on with `--thread` |
| To hear when something changes that a command can print (a page, a feed, a deploy, a file) | A schedule with `--watch`, which costs no usage until there's something new |
| Something done when a PR merges, a PR's checks fail or a todo is ready | A schedule with `--on` |
| A script run, with nothing for an agent to judge | A schedule with `--command` |
| Something once, later | A schedule with `--once`: `--to me` when this conversation should go on with it |
| Their sessions watched over: what waits on them, who's in whose way | `codealong orchestrator start` |

Between a bot and a schedule, a schedule is less to keep: make a bot when it needs a conversation or
a memory.

## A bot

1. **Its instructions**, which each of its sessions starts from. Write them to the bot, in plain
   words, as you'd brief a capable person who has never met your user:
   - what it looks after, for whom, and what good looks like;
   - where to look: the services, repos, folders and pages, by name;
   - what to tell your user, how short, what comes first and what to leave out;
   - what it may do by itself, and what it asks about first;
   - what to keep in its notes, so it never tells them the same thing twice.

   Half a page does for most. Keep a long procedure in a runbook in the bot's own folder
   (`codealong bot notes <bot>` names it) and point at it. Leave out how a bot works (its notes, how
   it talks to your user, helpers): Codealong tells each of its sessions that. Leave out the times
   too, which are its schedules'.
2. **Where it works.** `--worktree` with the repo's main checkout when it works on a repo, since a
   branch's worktree goes when the branch does, or `--chat` for a job in no repo. Always say which:
   without either it starts where you are, and a chat's folder is no place for a bot.
3. **Its account.** Leave it out and Codealong picks one at each start, or give the routing group
   their other bots and schedules use (`codealong accounts --groups`). A bot that reads a service
   (mail, a calendar, Slack) needs an account that reaches it, which `codealong mcp <service>` lists.
   It doesn't say who each is signed in to the service as, and two can be different mailboxes: ask
   whose, unless your user said, and name that one account, never a group, which would change the
   mailbox from one start to the next. What an account in a boundary reads stays inside it
   (`codealong accounts --boundaries`): put work of a project they keep in one on an account in it.
4. **Make it**, with the instructions in a file, so nothing in them is lost to the shell, and with
   the times that wake it:

   ```bash
   codealong schedule times "weekdays 9:00"
   codealong bot add "Morning brief" --emoji ☀️ --prompt-file brief.md --chat --takes "What needs me today, and what changed" --at "weekdays 9:00" --each-run "Write today's brief." --run-now
   ```

   `--each-run` is what each of those times wants of the bot; the rest is in its instructions. It
   prints the bot, with its `slug`, and its `schedules`, with when each runs next (`nextAt`). If any
   of it can't be made, none of it is: put right what it says and run it again. Leave out `--at` for
   a bot they'll only write to. One that runs on something else (`--watch`, `--on`), or wants
   something else of the bot at another time, is a schedule you add once the bot is there: `codealong
   schedule add "<name>" … --to-bot <slug> --prompt "<what it wants>"`.
5. **Its first run** is what `--run-now` starts, the way it will run from then on. Leave it out when
   they said to wait or the run would reach other people. Within a minute or two `codealong bot show
   morning-brief` has the `session` it started, or in `runs` why it couldn't. What the bot writes
   comes in its own conversation, so don't wait for it to finish. Where its work changes a lot of
   what's your user's (archiving mail, moving files), have its instructions say that the first pass
   changes nothing: it says what it would do, and goes on once they've agreed.

## A schedule

```bash
codealong schedule add "Dependency check" --at "mon 8:00" --worktree ~/projects/northwind --prompt-file check.md --notes --quiet
codealong schedule add "Docs page" --watch "curl -fsS https://docs.example.com/changelog.txt" --every 1h --chat --prompt "Tell me what's new in it, in a few lines."
codealong schedule add "Tidy scratch" --at "daily 7:00" --command "sh ~/bin/tidy.sh"
```

- `codealong schedule times "<when>"` says how a time reads and when it comes next. Read it back
  before you add one.
- Say where its sessions start (`--worktree`, `--chat`), and its account, as for a bot.
- `--quiet` keeps a run out of your user's turns unless it needs them. Leave it off when the run's
  reply is what they want to read.
- Try a watch's command yourself first. Each new line it prints is one thing that happened, and its
  first look only notes what's there, so it says nothing until something changes. `--value` is for a
  command whose whole output is one value.
- One with a shell command (`--command`, `--watch`, `--only-if`) runs nothing until your user allows
  the command, once: Codealong asks them on your session as your turn ends, and again only if you
  change the command or where it runs. Say so as you finish, and try it after that.
- Unless they said to wait or its run would reach other people, try it with `codealong schedule run
  "<name>"`, and look at the run in `schedule show`, with its `outcome` and why (`said`) if it didn't
  go. A trial doesn't use up `--once`: it runs again at its time, so don't try one whose job is to be
  done once. For `--watch` and `--on` it tries nothing but the prompt, with nothing found to go on,
  so leave it: `schedule show` has how a watch's own look went (`check`).

## Changing a bot or a schedule

- Read it first: `bot show` or `schedule show`, which have its instructions and its latest runs.
- To say why it did something, or didn't, start from the run: when it went, or why it didn't (`said`).
  One that woke a bot says only that it was sent. What came of it is in the session the bot had then:
  `bot show` has its session now and the ones before it (`past`, each with its `from` and `to`), and
  `codealong session transcript <key>` what one did. Where the bot's account is in a boundary yours is
  outside of, ask your user before you read that, or its notes.
- `bot edit` and `schedule edit` change only what you give them and keep the id, the runs and the
  notes. Never remove one and make it again to change it. For instructions, write the `prompt` that
  `show` prints to a file, change that, and give it back with `--prompt-file`.
- A bot's session at work goes on from the instructions it started with. When the change should
  count now, tell it as well: `codealong bot send <bot> "<what changed>"`.
- Some of what a bot may do is your user's alone to turn on: its messages going as theirs, asking
  before it changes anything turned off again, where its helpers run, and Loud. Codealong turns you
  down; tell them it's in the bot's settings in the app.

## Settings

Most of Codealong's settings are in one file, `config.toml`, which the app applies as soon as it's
saved. SKILL.md's *Configuring Codealong* has the common ones. Every setting, with what it does, is in
the annotated `config.toml` in Codealong's README
(`https://raw.githubusercontent.com/codealong/codealong/main/README.md`): look a name up there
rather than guess it.

1. `codealong config show --table` prints the file, and `codealong status` has its path (`config`).
   Keep a copy in your scratch folder, so you can put it back. What they ask for may be set already.
2. Change just the lines for what was asked, in the file as it is now: Codealong and other sessions
   write to it too. Mind the table: `quick_panel` is a key in `[shortcuts]` and a switch in
   `[decisions]`. Keep its comments and order.
3. `codealong config check`. If it fails, fix it at once or put your copy back. Its `warnings` name
   what no setting has (misspelt, or in the wrong table), which does nothing: put yours right, and
   mention one that was there before. It doesn't know which keys macOS or another app has: when you
   change a shortcut, say so if you know it's taken, and have them press it.
4. Say what it was and what it is now.

Some things aren't in the file. How a list is sorted, filtered or laid out is kept by the window, so
tell your user where to change it. A picture for a project is `codealong project icon`. What signs
in or holds a key (an account, paging, a decision model) needs your user: say where in Settings, or
which command to run in their own terminal.

If no setting does what they want, say so plainly, without editing something close to it. It's then
a change to Codealong itself, which the bulb at the right end of the app's title bar (Improve
Codealong) starts a session for.

## What to tell them

A few lines, the result first:

- what they have now, as a link (`[Morning brief](codealong://bot/morning-brief)`,
  `[Docs page](codealong://schedule/<id>)`), and when it next runs, in words;
- what you chose for them that they might want otherwise: the account, what it won't do without
  asking;
- how the first run went, or that it's under way, and where they'll see it.

To change it, they can tell you here, or write to the bot. Leave out the commands you ran.
