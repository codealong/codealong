# The Codealong guide

Everything Codealong does, in detail: every view, window, menu and key, and what Codealong does
with each harness. New to Codealong? Start with the [README](../README.md), the short tour: what
it is, how to install it and how to get going. The settings file is annotated in the README's
[Settings](../README.md#settings) section, and building from source and the code map are in
[development.md](development.md).

## Contents

- [The main window](#the-main-window)
- [Finding and starting work](#finding-and-starting-work)
- [Answering agents from anywhere](#answering-agents-from-anywhere)
- [Opening things where they live](#opening-things-where-they-live)
- [What Codealong works out](#what-codealong-works-out)
- [Tidying up](#tidying-up)
- [Project teams](#project-teams)
- [Your other devices](#your-other-devices)
- [For agents](#for-agents)
- [Codealong's server](#codealongs-server)
- [Files Codealong keeps](#files-codealong-keeps)

## The main window

It opens where you left it, at the size you left it, however Codealong last ended; if that screen
is gone, on the screen with the pointer. A window left in full screen comes back at the frame it
had before. On Linux the window manager places it.

**Eight views** of the current project, each in a window of its own if you like (⌘⇧N): Queue
(everything that waits on you, whichever kind it is), Sessions (grouped by project, repo or
worktree if you like), PRs, Todo, Schedules (every project's), Team (shared work and discussions for a project team, everywhere but Elsewhere: see *Project teams*), its
boards, each shown as Map, Kanban or Canvas, and its dashboards (two experiments, off until
Settings › Experimental turns them on: see *Boards* and *Dashboards*). The project switcher (⌘P) shows each project's key: ⌥⌘1 to ⌥⌘9 switch
projects, ⌥⌘0 shows them all.

**Project icons.** In Settings › Projects, edit a project and pick **Choose image…**. Save keeps
a 64-pixel copy on this computer. For a logo with a transparent background, **Use text color**
makes the mark follow the surrounding text, including in dark mode. Leave it off for a color image.
**Use default** restores the automatic icon. Neither choice changes anything on GitHub.

A session can make or regenerate an icon. `codealong project icon Northwind` shows the current
choice and its local path. Give it `--picture ~/Pictures/northwind.png` to install a new image,
adding `--monochrome` for a single-color mark. If a logo uses different colors in dark mode,
pair the light image with `--dark-picture ~/Pictures/northwind-dark.png`. Codealong shows the
version for the app’s current theme. Choosing a new image replaces the pair.
PNG works everywhere, and macOS also reads JPEG, GIF and WebP. Or give it `--draw "a green sailboat"` to have the account that draws emblems
draw a new icon from those words. Each drawing uses an image turn. Use `--reset` to restore the
default. The choice is saved as `icon` in the project's `[[projects]]` table and takes effect
as soon as the file is saved.

By default, a project whose repos belong to one GitHub organization shows that
organization's avatar in the switcher button and dropdown, the quick panel's repo chip and project menu, and the All projects badges (fetched through `gh api users/<owner>`, cached locally for a
day under `org-avatars/` in Codealong's cache folder and fetched again with ⌘R; personal accounts,
multi-org projects and Elsewhere keep the folder icon in menus and Codealong's logo in the switcher
button, as All projects does). Under All projects the avatar also takes the folder's or book's place
on a row's worktree and repo chips, a group's heading and a session's header, before the project's
name. Under All projects, wherever a worktree or a PR's repo is named
(a row's chip, a group's heading, a session's header and a PR's, the quick panel's rows, the
floating bar's tooltips and menus), its project is said quietly before it, `Northwind /
fix-login`, unless the name already is the project's; a todo's row says its own on a tag. The
waiting window and a session kept on the desktop say it always, and the peek as the floating bar
does. Add project… at its foot opens Settings › Projects with a new project's form, and Edit
projects… the list. ⇧⌘S,
⇧⌘P, ⇧⌘T, ⇧⌘L, ⇧⌘K and ⇧⌘B go straight to Sessions, PRs, Todo, Schedules (L for later), and the
board as Kanban and as its Map or Canvas, whichever showed last (B for board: ⇧⌘C is often a
clipboard manager's), and ⇧⌘I to Queue, from a text field too. Codealong opens again on the view you left and on
what its panel showed: the row of Sessions, PRs, Todo or Kanban (each view keeps its own), or in
Schedules the schedule and a session picked under it, each window its own. One that's gone by then
gives way to the list's first. In the windows that float (the notch's session, the quick panel, the waiting window, the
peek and a session kept on the desktop) they bring Codealong's window forward on that view, putting
the notch's session, the quick panel and the peek away as Open in main window does. A view in the
sidebar shows its keys while you point at it (the folded rail says them; the Board's are those of
the layout a click on it shows); ⌃Tab and ⌃⇧Tab go through
the views (`v` too, outside Sessions), ⌥↑ ⌥↓ move along a list as the arrows do, and ⌃⌘↑ ⌃⌘↓ reorder
what's pinned, a bot listed under Bots, and a worktree's heading in Sessions grouped by worktree. ⌘F finds in the whole window, as a browser's find does (*Find in the window*), and
⌥⌘F filters where you are, as Mail and Notes filter their lists: a PR's files in its panel, else
the view's list (*Find in the list*), which `/` opens too. ⌘K, or the box in the middle of the
title bar, opens the quick panel, to find a session, a todo or a PR anywhere or to start one.
The three icons at the title bar's right end are New session (+, ⌘N: *In the main window*), General chat (the speech
bubble, ⌥⌘' from any app: *Chats*) and Improve Codealong (the bulb). ⌃- goes back to what you
were looking at before and ⌃⇧- goes forward again, from any view or text field. The two arrows
beside the sidebar toggle do the same and say where they go. They remember Queue cards, sessions,
PRs, todos, schedules and the sessions you opened under them, dashboards and Team. A board comes
back in its layout (Map, Kanban or Canvas) with its selected session.
⌃` opens a new terminal in the folder of what's shown, as VS Code opens its terminal,
from any view or text field and in every window that shows a session: the session's own folder, else
the selected worktree's, or the worktree of the todo or PR selected. An item counts after a second (a board, a quarter of a second),
so rows passed over on the way down a list aren't stops,
and each window keeps its own history across launches. One you mark done or archive is still a
stop: ⌃- right after ⇧⌘E brings back the one you just finished (in Queue, on its card, and in Sessions, in the
Done & Archived fold). A session's or worktree's actions have letters (`p` pin, `a` archive, `r` rename,
`e` mark seen) and chords that work in every view (⌃⌘P,
⌃⌘A, ⌃⌘R, ⌘E, and five with no letter of their own: ⌃⌘W closes a session's terminal, ⇧⌘E marks it
done, ⇧⌘M asks to merge its PR and mark it done (Merge and done, see *Merging*), ⇧⌘H auto-snoozes
it (picking the time and wake trigger from its state), and ⌃⌘1 to ⌃⌘7
snooze it for one of the Snooze menu's times); the right-click menu shows them.
A click on a row's chips selects the row, as a click anywhere on it does, and a double-click does
the chip's own thing (the session where it runs, its todo, its app) in place of opening the row; in
a panel, a click does. A PR's chip is the same wherever it is, a row, a panel or a card: a click
shows the PR in Codealong, and a double-click opens it on GitHub; a PR Codealong doesn't list opens
on GitHub on a click too. In Sessions, Todo and Kanban, the PR's panel shows in place of the one
beside the list, the chip's row selected, with a link back to the row's own panel over it, so the
list stays as it was; a click on the row goes back too. From PRs, the canvas (its card, when the canvas has one) and the floating
windows, it's the PR's row in PRs. A click waits a quarter of a second for a second one, so a
double-click doesn't show the PR first. After the number, a mark says where its review stands:
approved, approved only before its latest commits (an amber clock), changes asked for, your review
asked for (amber), or Codealong's agent still reviewing it; a chip that says its state in words (a
session's header) marks only the last three, so Approved shows the amber clock beside it when its
approval is of an earlier commit.
A right-click (or ⌃-click) opens a row's menu and leaves the selection where it was; the row is
ringed while its menu is up. A right-click on the header of a
panel (a session's, a worktree's, a PR's, a todo's, or the rows picked together) is its row's menu,
a todo's title too unless you're typing in it. In every list ⌘-click picks a row beside the selected
one or leaves it out, ⇧-click (or ⇧↑ ⇧↓ from the list) picks a run and ⌘A picks every row: the panel
then lists them with what's commonly done to all of them at once, a right-click on one of them is
the menu for all of them, the keys act on all of them, and Esc goes back to one. Chips are one shape
and size in every list, and none is cut off: on a row short of room a long name shortens inside its
chip, and the last chips drop out whole.

Sessions, PRs, Todo and Schedules list their rows alike: each row's status at the left, what it is, and its
age at the right, with no lines between them or round them, each set in from the list's edges and
rounded, so hover and selection float on the page. Every heading reads alike too, whatever it
heads (a status, Pinned, a project, a repo or a worktree): its words and count in grey after
a caret, which folds what's under it or opens it again. The bar over each of those lists starts with View,
which opens the list's settings, each a row of choices, and stays open while you change several:
Sort orders the rows by status, as it starts, or the newest first by when each started, was
opened or was added, each row's age then saying when; Group puts them under their status headings,
as it starts, under their projects, repos or worktrees, or under none (see [Grouped by project, repo
or worktree](#grouped-by-project-repo-or-worktree)); Rows puts each row on one line, as they start, or on two; and
in Sessions, Started sessions says where a session another one started goes. Under them is what
narrows the list (*What narrows a view*). The button names
whichever setting isn't as it starts (View · by repo · two lines), so how the list is shown reads
without opening it. After it, each filter narrowing the list (devices, age, statuses, agents,
repos, labels and authors) is a chip, whose × takes it off, and with several, Clear takes them all
off, so a narrowed list never looks whole. Board has a View of its own, with what narrows it alone.
Dashboards and Team have no View: nothing narrows them. Each list keeps its own choices. On
one line a row leads with its title, then what it's doing or says while there's room, then its
chips at the line's end, the last of them giving way first, then the title.

### Queue

Queue (⇧⌘I) is the first view in the sidebar. It counts and lists everything that waits on you in the project shown, whichever kind it is and
whichever of your machines it's on: the sessions that need you, the PRs waiting on your review, yours
ready to merge, the todos due and the sessions whose turn ended, under a heading each, in the order
Settings › Queue has them (*What waits on you, and in what order*), with what you moved to the top,
what paged you, urgent work and Loud ones under Ahead of the rest. Each row says what it is, what it wants
of you, where it is and since when: on one line, as it starts, with its project's picture at the end, or on
two (Rows, in View), with its worktree in words. A session with a reply suggested for it (*Suggested replies*) has the first one
on its row: a click sends it, wherever you are in the list. A right-click has the row's menu.

Beside the list is the one you're on, as the card the waiting window shows it as, with the same keys
(*Waiting on you*): ⌘⏎ answers and goes on, ⌘] goes on through every kind, and one that's dealt with
gives its place to the next. ⌃- brings back the previous card in Queue, even after a quick reply
or Next. You can read a finished card again without putting it back on the list. ⌃⇧- goes forward
again. ↑ ↓ on the list show the row before or after, and ⏎ goes to its box; a
click does both. Show in Sessions, Show in PRs and Show in Todo, in a row's menu, go to it there. At
the foot is what isn't waiting: how many sessions are at work, how many things come back from a snooze
later today, and how many todos are ready to start. With nothing waiting, the page says so across its
whole width, with a light going round for each session at work, how many there are, and *View all
sessions*, which shows them in Sessions; the next to wait on you takes its place by itself. Click the
gear at the head of the list to open Settings › Queue. Under Order, choose
*Longest wait first* or *Most recent first*. Point at the gear to see the current choice.
You can also change which kinds of items appear and in what order. These settings apply
everywhere the queue shows, including the notch. With voice on too, *Talk* beside it
goes through the queue with you out loud (*Talking with your queue*, under [Voice](#voice)).

### Sessions

Every session, under headings as the other views have them, once it has something in it: an agent
just opened in a terminal and still at its start screen joins the list with its first prompt, so
it's never an empty card or Your turn. Pinned ones come first in your order
(drag or ⌃⌘↑ ⌃⌘↓). A pinned one you snoozed is out of sight there, with what's under it, until its
time: Pinned's heading counts it, and a chip beside the count (the snooze icon and how many) lists
the snoozed ones in their places, quieter, until you click it again or the app next opens. A search
lists them too, as does showing one from elsewhere, and one with a helper that waits on you stays in
sight. Drag any session up among them to pin it there,
and a pinned one down to the rest to unpin it. View, the round button at the head of the list, has its four
settings: Sort, Group (see [Grouped by project, repo or worktree](#grouped-by-project-repo-or-worktree)), Started
sessions (see [Where a session came from](#where-a-session-came-from)) and Rows. Group puts the
rest under the headings the other views have, as it starts: Needs you, Your turn and Working
first, as the floating bar orders them, then Idle, and Snoozed last. Sort orders them: Status, under Needs
you, Your turn and Working the longest first (Needs you and Your turn the latest first where Settings ›
Queue puts the most recent first), Idle the one you last sent a prompt first, Snoozed the
soonest back first; with no groups, every one in that order under no heading. A session under Working keeps its place there while it stays: its helpers starting and
reporting, its going from waiting on them to working itself, or a turn starting on the heels of
the last doesn't move it. One that comes back goes by when its status began: after a turn of
yours, at Working's end; after its helper's ask took it to Needs you, where it was, since it
never stopped working. A row that changes places slides to its new one, the ones around it making way, and one that's new fades in
(macOS's Reduce motion turns both off). In a list you've scrolled, what you're looking at stays where it is as
rows come in above it. While your pointer moves over the list the order waits until it rests, two seconds
at most, so a row doesn't move out from under a click; what you do yourself shows at once. Started puts the newest session first, under each heading or with no groups
in all of them, and each row's age then says when it started. CPU puts the session that uses the most of this
machine's first the same way, counting what's listed under it, and each row's last column says how many cores it uses
([What uses the CPU](#what-uses-the-cpu)). A row leads with the session's title, then what it's doing or said last, which
while it works changes every two seconds at most; one
that needs you has a label beside its title for what it waits on (Asks you, Needs approval,
Message, Stuck, Error). Its second line says where and why: its worktree, its todo, its
[labels](#labels) and Jev's read, then its account, with the worktree's PR and diff at the right: that's on two lines (Rows, in
View). On one line, as it starts, a row is its title, what it's doing or said last, and at the
line's end only what would change which row you open next, since the panel beside the list has the
rest. A pill says what waits on you some other way than by asking (Needs approval, Message, Stuck)
or went wrong (Cut off, Blocked, a destructive command); grey words, that the next step is yours,
that its work isn't committed or pushed, or that it's finished. Then come the helpers it has at
work, its labels as dots (a double-click shows only the sessions with one), and two columns that
line up down the list: its project's picture, whose name and repo show when the pointer rests on it
(no column with one project showing, which every row would repeat), and its open PRs, as one icon,
green once one is approved, with how many there are. A failing check or a conflict is left to the
agent, which is told of it, and to PRs. Resting the pointer on that brings up the PR's card, or with several a card of all
of them, the ones that need something first and the merged and closed folded at its foot: a click
on one shows it, its arrow opens it on GitHub, and a right-click has its menu. Its status says its
account when you point at it. On two lines, a reusable worktree's chip
names it; any other names its repo (a main checkout adds `/ main` on two lines), since a one-off
worktree's own name says nothing, and under a repo's heading a row names only a reusable worktree,
or one on another Mac. A working session's age is how long its turn has gone on. A snoozed session's row says how long until it's
back, and on two lines a quiet one's says Quiet. Here letters alone do nothing, so a word typed on the list by
mistake doesn't pin, archive or rename: the keys are the chords, and they work from the panel's box
too. Sessions are pinned here, with ⌃⌘P or the right-click menu, and their pins show only here. Clicking any section heading's caret (Bots, Orchestrator/Orchestrators, Listening, Pinned, Needs you, Your turn, Working, Idle, Snoozed, or Done & Archived) folds or opens its rows; grouped, the groups take the status headings' place, and with no groups there are none. Ambient sections (Bots, Orchestrator/Orchestrators, Pinned, Working, Idle, Snoozed) stay folded across launches, while urgent sections start open and Done & Archived starts folded.
Done & Archived reads none of its sessions until it's opened or the list searched (its heading counts
them all, your other Macs' too); then it loads them 50 at a time, this Mac's and the others' together,
with Show more at its foot for the next, and Retry where a read failed. The Done ones (see
[Archive, close, mark as done and delete](#archive-close-mark-as-done-and-delete)) are listed first, with a check
where the Archived ones have the archive box, and a chip saying how long what was made for them is kept (`2d`), or
Kept once that's past and something still keeps their worktree, which its tooltip names. Searching temporarily opens folded active sections so matches aren't hidden, and jumping to a session or worktree opens its section.

#### Grouped by project, repo or worktree

Group, in View over Sessions, PRs, Todo and Schedules, lists the rows that aren't pinned under
their status headings (Status), as it starts; under their project, their repo or their worktree;
or as one list under no heading (None), in Sort's order: by status, the headings' order. Each list
keeps its own, and either way the folded sections at the end (Done & Archived, Merged & closed,
Done and Archived, Finished) keep their headings. Grouped by place, the list has no status headings: each project, repo or worktree heads its rows once,
the groups in alphabetical order until you put them in an order of your own, and Sort orders the
rows inside each group rather than the groups. A heading says how many rows it has, and the chevron
at its left folds the group away or opens it again (a click anywhere on a project's or a repo's
heading does too); folded groups stay folded across launches, each list its own, and a search opens
them while it's on. A group lists five rows and folds the rest behind Show N
more (never a session that waits on you or is working, a review asked of you, a todo in
progress or in review, or a schedule with such a session of its own, and none while a search is on), and a helper is in its session's group,
under it, wherever it works. A row selected while its group hides it (shown from elsewhere,
say) opens its group.

In PRs a PR is under the worktree here that holds it, or under its repo by its name on GitHub; in
Todo a todo is under the worktree its actions use (the first linked, else its newest session's).
The ones in no worktree here go under No worktree here (No worktree in Todo), last in the list,
and Merged & closed (Done in Todo) stays
folded, grouped among its own. Grouped, todos keep your order but aren't reordered by hand. In
Schedules a schedule is under the worktree it runs in, or that of the session it sends to or of the
bot it wakes; one that starts a chat of its own is under No worktree, the one-offs, the paused and
the finished are grouped among themselves, and the harnesses' own schedules aren't grouped. Schedules
also groups by Bot: each bot heads the schedules that wake it, and the ones that
wake none go under No bot. The schedule selected never folds
away, wherever pausing it or another order takes it. A press on a worktree's heading shows the
worktree in the schedule's panel's place, with the way back in its head.

A worktree's heading is one line of what belongs to the worktree: its chevron, its name and how many
rows it has, then where it is (its
device, its repo and its branch), Free when it's a reusable worktree new work can start in
(Landed once its work merged, else Reusable, its tooltip saying what it holds; see [Reusable
worktrees](#reusable-worktrees)), Looks finished when Jev reads every session there as done, its
app (a globe, green while it runs) and its PR; and at the line's end where it stands against the
default branch on the remote (`origin/main`), whatever its branch tracks: lines added and removed
(a dot for uncommitted files), then `↑3` for commits it has that the remote doesn't and `↓42` for
commits the remote has that it doesn't. Canvas cards show the same. Its sessions' rows leave out
what the heading says: the worktree, its PR and its diff. The heading is a row of its own: a click
shows the worktree's panel (all of its sessions, earlier work too, its todos, its app and its git),
a double-click opens its most recent session, a right-click is its menu (Clean up worktree…
beside Reuse for new work, dimmed with why when it can't go: see [Clean up
worktrees](#clean-up-worktrees)), ⌘E marks its sessions seen, and ⌘-click or ⇧-click picks
worktrees together, for Mark as seen, Pin, Reuse for new work, Clean up worktrees… and copies of
their paths and branch names. In PRs and Todo it isn't a row to select: a click on it shows the
worktree's panel in place of the one beside the list, with the way back, as a worktree's chip
does. A repo's heading has a menu (Open on GitHub, Copy repo name), and a click on it
folds its group, as one on a project's does; neither is a row to select. Under All projects a
worktree's or a repo's heading leads with its project's name.

Drag a group's heading up or down to put the groups in an order of your own; in Sessions grouped by
worktree, ⌃⌘↑ ⌃⌘↓ move the selected worktree's heading too. One order is kept for projects, one for
repos and one for worktrees, shared by the four lists (and one for Schedules' bots), and a group new since you placed them goes
after them, alphabetically. The rows in no project, repo or worktree (No project, No repo, No
worktree here) are always last. Pin worktree, in a worktree heading's menu (⌃⌘P), keeps the worktree
listed whatever age the sidebar narrows the list to. A worktree shown from elsewhere (its chip in a session's panel, a PR's Show worktree, a link)
is its heading, selected, where the list has one, else its panel in place of the one beside the
list, with the way back.

An agent is listed under the worktree it's working in, where most of its latest commands ran and
edits landed, even if it started somewhere else; resuming it still happens where it started.
Sessions outside your projects are listed under Elsewhere, in the repo or folder each ran in, and
in All projects with every project's. Chats you start without a folder in the Claude app,
or outside a project in the Codex app, are one worktree for each app, Claude app chats and Codex
chats.

#### Archive, close, mark as done and delete

A session you've finished with is Done or Archived. Mark as done keeps what was made for it a while,
so it can come back whole: it's Done. Archive cleans that up at once: it's Archived. Both end it the
same way, and list it under Done & Archived at the end of Sessions.

Archive a session with ⌃⌘A (`a` elsewhere) or its right-click menu. It ends the session as Mark as
done does (below), marks it seen and archives it, and the worktree made for it goes at once, as
Clean up worktree… does, unless something in it would be lost (the toast says what), and a
background job's record goes at the next cleanup. Work under way holds it, as it holds Mark as done:
Archive again soon after ends that too. Codex threads are archived in
Codex itself, except one the Codex app or a terminal has open, which Codex archives only from
there: that one is archived in Codealong only, still listed in Codex, and Mark as done says so. An Aside Browser session is archived in Aside too; Aside has no way to
take one back out, so a session archived there is unarchived in Aside itself. A message you send an archived session, or a resume, takes it out of the archive as
it goes (a Codex thread out of Codex's too, since Codex resumes no archived thread); an agent's
message through the `codealong` command leaves it there. Close terminal, in the right-click menu of a session running in a Ghostty, iTerm2,
Terminal or Rex tab, closes that tab whatever the session is doing, and End background job stops a Claude
Code background job; either way its conversation is kept and resumes. A session Codealong runs
itself that's archived some other way (moved, or a helper's) has its session closed in its agent, once a
turn under way ends (unless its adapter can't release one session's lock on its own, such as a custom Codex `acp` command); a message to
it, or taking it out of the archive, starts it again. Mark as done (⇧⌘E, or Done at the head of its panel) is for
a session you're finished with but may come back to: it closes the session's terminal, ends its
background job or closes its agent where Codealong runs it, as Close does, and marks it seen and
archives it, so it leaves every list but Done & Archived. There it's Done, with a check for its box,
while what was made for it is kept (below), and a search finds it without opening the section; then
it's Archived. News on a PR of a Done session's brings it back (see *PRs*), as does a message from the
session that marked it done, for a helper (see *Helpers*); an Archived one stays archived, except
that a schedule set to send to it (*A session*) unarchives and wakes both Done and Archived
sessions — Mark as done and Archive note any active schedules still pointing at it in the toast. It stays listed on the PRs it worked on (see *PRs*), and wherever an archived session
shows, its status glyph is an archive box, unless it's still at work, waiting on you or failed. It closes nothing that would take more than the session with it: a terminal that shows
other sessions too stays open, and a session in the Claude or Codex app is only archived, since the
app has no way for another program to close it.

**Delete…**, at the foot of a session's right-click menu, removes it for good. It asks first, saying
what goes, and then ends the session as Archive does (stopping what it's doing, and removing the
worktree made for it unless something in it would be lost), and deletes its conversation where its
harness keeps it: Claude Code's transcript, its subagents' logs and saved tool output, and what it
keeps for `/rewind` and its shell, by the session's id; a Codex thread, through Codex, so the Codex
app no longer lists it either. Nothing of it is left to list, search or resume, and there's no Undo.
When the session has helpers (active or already archived), the dialog lists them with every
deletable helper ticked to delete with it (and lets you untick any you'd rather spare: unticked
unfinished helpers become sessions of your own, finished ones are archived, and already-archived
ones stay archived; helpers on a harness that can't delete fall back to the same).
When unfinished schedules still send to the session (*A session*), the dialog warns that their next
runs will start fresh sessions without its conversation.
A session that doesn't end (a terminal that won't close) has nothing deleted, and the dialog says
why; one whose harness won't let go of its conversation (a Codex thread the Codex app has open) is
archived and says its conversation stays.
It's offered for sessions of Claude Code and Codex on this Mac, not for one in the Claude app, which
keeps its own, nor for a bot's or an orchestrator's own session; and only from a window, never from
the `codealong` command, so an agent can't delete one.

The worktree made for a session (a Claude Code background job's, one Claude Code made for it with
`--worktree` or EnterWorktree, or one Codealong created under `.codealong/worktrees/` — see *New
worktrees*) doesn't go with it at once when it's marked done: it stays three days, so a session that
comes back finds it as it was, and the toast says how long (Settings › Automation › Clean up after a
done session, `[sessions] keep_done_worktrees`). The session is Done until the worktree has gone,
past its days too while something keeps it, and its row's chip says what. A Claude Code session in a terminal that holds a worktree Claude
Code made has its terminal closed rather than being sent Claude Code's own `/exit`, which would
remove the worktree at once where it's unchanged. Once its days are up, Codealong removes it as
Clean up worktree… does (see [Clean up worktrees](#clean-up-worktrees)), looking once an hour, even
with the app closed: not while its pull request is open (GitHub is asked first where Codealong
shows none for its branch) or another session listed there isn't done, nor where the repo has a
`WorktreeRemove` hook that no account trusts, which git alone would leave half taken down; and not
where something in it would be lost, which it looks at again a day later. The worktrees of helpers
done with it wait the same way. A session at work there again (a reply, a resume) takes it off
that list, as does another branch checked out in its folder, and marking a session there done puts
it back, its days counted again. A removal that fails is a notice.
`codealong --snapshot --sweep` says what it would do with each now.

Claude Code keeps a record of every background job, and the scratch folder its agent worked in
(`<config folder>/jobs/<job>`), long after the job has finished, and that can come to many
gigabytes. So at the same look, Codealong drops each account's finished jobs (done, stopped, failed,
or left waiting on an answer) with `claude rm <job>`, worktree or none, once the record hasn't
changed for the same `[sessions] keep_done_worktrees` days and the session is archived, or no longer
listed in Codealong at all; one whose session is Archived rather than Done goes at the next look,
whatever its days. The conversation stays, and `claude --resume` still lists it. Not a job
that a process still runs, nor one whose scratch folder another session works in, nor one whose
worktree is still there, which goes first and takes the record with it. Nor one with work in its
scratch folder that's nowhere else: a repository or worktree the agent made there, with uncommitted
files or commits on no remote (a clean clone goes with the rest). At most 30 go at a look, the
longest finished first, so weeks of them take a day or so. One that stays for what's in it, or that
Claude Code refuses to remove, is looked at again a day later; what went and what stayed is in the
server's log. `codealong --snapshot --sweep` lists these too.

Set to At once, a session that holds a worktree made for it has its job stopped or terminal closed
and the worktree removed after it, as Clean up worktree… does (see [Clean up worktrees](#clean-up-worktrees)),
unless something in it would be lost: then it stays, and the toast says why ("1 commit on no
remote"). A Claude Code session in a terminal that holds a worktree Claude Code made is
exited with Claude Code's own `/exit`, which removes a worktree that's unchanged and otherwise asks
whether to keep it. What it asks about doesn't say whether anything would be lost: commits since
the worktree was made, pushed and landed ones too (a branch rebased onto a `main` that moved on
counts them all), every worktree a repo's `WorktreeCreate` hook made, which it can't count at all,
and a worktree whose session went on to a branch of its own, with nothing counted. So Codealong
answers Keep worktree itself, whatever the question says, and once the session has exited removes
the worktree as Clean up worktree… does, with the same check: it goes unless something in it would
be lost (anything uncommitted, a commit that's on no remote and not in the default branch, a rebase
or merge under way, files saved from connectors, another session at work there), and then it
stays, and the toast says why. The repo's `WorktreeRemove` hook, where there is one, takes it down.
Its branch goes with it where git's `branch -d` lets it, which keeps a branch whose work is merged
nowhere. A [reusable worktree](#reusable-worktrees) is never removed, so a session that holds one
has its terminal closed instead, with no `/exit`. Codealong answers the question where it can read it off the session's terminal (a Rex or
tmux terminal, or one of its own), so the session leaves your lists at once and doesn't come back
to ask. One it can't answer stays, waiting on you: in a terminal it can't read (Ghostty, iTerm2,
Terminal), where a key pressed blind could answer some other dialog, and in a session started
with `--tmux`, whose answer decides its tmux session too, ending it ends every pane in it. It's
answered on its box as any question is (Keep worktree, Remove worktree),
or Cancel to call the exit off; once it's answered, here or in its terminal, the session exits, its
terminal closes and it's archived (one whose terminal doesn't close stays in its list, for you to
see). Mark as done again ends it without an answer: its terminal closes and the worktree stays.
Codealong reads the
question, with what removing would lose, off a Rex or tmux terminal or one of its own; in another
terminal it offers the two choices, and that terminal says what would be lost. A question asked by
an `/exit` you typed yourself is answered the same way, from a terminal Codealong can read. A
session still working, or one that left a command
running in the background, isn't ended by surprise, nor is one that's stuck: Mark as done says so
and stays on it, and pressed again within 15 seconds ends that too. A session on another Mac is
done there, when that Mac lets its linked devices act on its sessions (remote control); otherwise it's only marked seen and archived, and the
toast says why its terminal is still open. Here the toast says what was done (clicking it opens the acting or archived session), and its Undo takes it
out of the archive; the windows that float (the bar, the notch, the waiting window) say only what
didn't go as asked, such as a terminal left open, since the session leaving their list says the
rest.

A session whose worktree is gone (removed once its work was done, by Mark as done, Clean up
worktree… or its own agent) is still listed, under its repo's main checkout, and among what that
archived once you archive it. Of a worktree outside the repo's folder, Codealong tells the repo by
the folder's name, beside the main checkout and named after it (`../northwind-app-fix`) or named
as the repo is (a Codex worktree), else by a pull request the session worked on; a session it
can't tie to a repo that way isn't listed. It comes back whole when you resume it, send it a
message, fork it or move it: its worktree is made again where it was, from the branch it worked on (one only its
remote still has too), without what git doesn't track, such as installed dependencies and env
files; the toast of a resume, a message or a fork says so. That takes a worktree in the repo's
`.claude/worktrees/` (Claude Code's) or `.codealong/worktrees/` (Codealong's). Where it can't be
made again (its branch is gone or checked out in another worktree, the repo makes its worktrees
with a `WorktreeCreate` hook, or it was somewhere else) the session goes on in its repo's main
checkout, and that toast says so instead, and why.

#### Picking several

⌘-click (or ⇧-click, ⇧↑ ⇧↓ from the list, ⌘A for all) picks several sessions: the panel lists them
with Seen, Done, Snooze, Close and Archive for all of them at once, each saying how many it takes
where that's fewer, a right-click on one of them is the menu for all (Pin, Quiet, Stop turn, Add 3
sessions to board › and Copy session IDs too), and the same chords act on all of them; Esc goes back
to one. Archive and Mark as done have one Undo for the lot. Where any of them was cut off (a
restart leaves many so), Carry on leads: each cut off resumes where its own Carry on would take it,
one after another, told to carry on. A finished session's right-click menu picks all finished
sessions for you once two or more are listed (**Select N finished**; see
[Finished sessions](#finished-sessions)), each saying Finished or Looks
finished in the panel, with why in its tooltip. With a search typed, Sessions' Done & Archived
heading counts the archived sessions it finds. The Done ones among them are listed under it even
while the section is shut, so what you finished lately is found as the rest of the list is; **Show
N earlier** at their foot (or the heading) lists the Archived ones it found too. Finding none Done,
the section stays shut, its count saying how many Archived ones match.

#### Emblems

Session emblems (Settings › Appearance, `[emblems]`) give each session something you can name beside
its title, so the sessions beside each other read apart at a glance and you can remember one as
"the dinosaur". They're off until you pick a kind, there or in the setup wizard's Your sessions
step (see *Set up Codealong*), which offers the same choices. Each is one of two kinds:

- **Emoji**: the project's or default decision model (Jev unless you chose OpenAI or Google in
  Settings › Decisions) picks an emoji for what the session works on, from its title and first prompt
  (the latest, for OpenCode, which keeps only that), out of some 250 that each stand for
  something sessions work on, a pun where one is handy (a spool for threads, a dinosaur for Rex).
  Where another session of the project shows the emoji it likes best, the session gets the next
  that fits nearly as well. It needs that provider's key (Settings › Decisions), and a question costs a fraction of
  a cent; picked while there's no key, Emoji shows a box to paste one into, which saves it to the
  keychain as Settings › Decisions does.
- **Drawn**: an account that can draw (Codex with its image tool, or on macOS Antigravity with
  its own: the one you pick, else the first that can) draws a small picture of one
  thing that stands for what the session works on, told what the sessions beside it show so it
  draws something else, and mostly in the color you gave the session with Claude Code's `/color`,
  if you did. For a session inside a boundary (`[[boundaries]]`, Settings › Boundaries), Codealong
  draws with an account inside that boundary (its `emblems` setting if named, else `[emblems]
  account` if it's in the boundary, else the first drawing account inside the boundary), or follows
  the boundary's `emblems = "emoji"` or `"none"` setting. How they're drawn is yours to say in Settings' box (`prompt`): flat colors with a dark
  outline on white unless you write otherwise, pixel art on a 16 by 16 grid, say, or a white
  silhouette on a tile of one color. A plain white background is made clear, so the picture sits on
  any window. Each takes half a minute to a minute and an image turn of the account's usage: Codex
  draws in a run of `codex exec` that keeps no record, and Antigravity in a run of `agy -p` whose
  conversation Codealong keeps off the board, out of search and out of Analytics (it draws a JPEG,
  which only macOS turns into the PNG an emblem is read from, so Linux and Windows don't offer
  it); the newest sessions are drawn first, one at a time,
  and a session shows its emoji, if it has one, until its picture comes. A drawing that fails says
  why in a notice, and none is tried for five minutes.

A session gets its emblem once it has a prompt, and only while it's recent: one quiet for two days
or archived keeps the one it had, and a run nobody is at (`claude -p`, `codex exec`) gets none. A
helper shows the emblem of the session it works for. What a session is given stays for its life,
however its title changes; changing the prompt changes only the sessions drawn after. A schedule
that starts sessions has an emblem of its own, and its sessions show that instead (see *Schedules*). The emblem
shows wherever the session's title does: its rows, its header, the floating bar's
and the notch's line, cards on the canvas and the desktop, the list of what waits on you, and the quick panel's
rows and Jev's suggestions to send to it there, with what it is as its tooltip. Emblems are kept in `emblems.json`, the pictures with the kept images, and your other
devices show the ones each Mac gave its sessions. So do your teammates, for the sessions whose
titles you share with them (*What others can see*).

An agent can give a session one of its own, itself (`me`) or another, on any of your Macs, as it
can rename one: `codealong session emblem <session> --emoji 🦜` any one emoji, not only those
Codealong picks from; `--picture <file>` a picture on that machine (a PNG, and on a Mac a JPEG,
GIF or WebP, at most 20 MB), of which a copy is kept, never the path, made 64 pixels square as a
drawn one is: a plain white background made clear and the picture cut to what's on it, or a photo
with nothing clear or white round it cut to its middle square; `--draw "a red shield with eyes"`
one drawn there and then by the account that draws emblems, of what the words say, which the
command waits a minute or so for and says why if it fails (`--draw` with no words draws it again
of the words it was drawn as last, else of what the session works on). Drawing sends the words and
the session's title to that account, so it draws only where the session's boundary lets that
account read them, as a bot's face does, and one picture asked for this way, or for a bot's face,
is drawn at a time. It runs on the session's Mac, on that Mac's drawing account, so drawing for a
session on another of your Macs needs remote control on there (Settings › Devices), as starting a
session does; an emoji, a picture or `--reset` doesn't. One given this way shows whatever kind of emblem Settings › Appearance has on,
and with emblems off; nothing picked or drawn later, nor a schedule's, takes its place, however its
title changes, until `--reset` gives it back the one Codealong would. A helper given one shows its
own rather than its session's. A bot's session wears its bot's face, which `bot edit` sets. With
none of these, the command says what the session shows.

#### Rename

Rename a session with ⌃⌘R (`r` elsewhere) or its right-click menu, here or wherever a session has
one (the floating bar and cards on the desktop change the name in place, and the quick
panel's rows in the waiting window). Double-click its name over its conversation, in its panel or
any card, to change it in place: ⏎ renames it, Esc keeps the old name. The name goes where its
harness keeps names, so the harness shows it too: a Claude Code session's transcript, which
`/resume` lists it by and a running session takes up, in its terminal's title too, the next time it
reads its transcript's end; a Codex thread, which the Codex app shows the next time it reads its
threads (not an archived one); an OpenCode session, through its service, so OpenCode must be
running; an Antigravity conversation, in its annotation and summary files, which `agy` and the
Antigravity app read. Cursor's can't be renamed here. Renaming a bot's session renames the bot,
wherever it's listed; it stays `bot:<slug>` in a command. An agent that renames its own session
leaves its bot's name alone.

#### Labels

Put labels on a session to sort the work your way: Labels › in its right-click menu, here or
wherever a session has one, checks the ones it wears and puts on or takes off the one you pick (for
several picked together, on the ones without it, or off them all once they all wear it); in the main
window its panel's header shows them, each with a ✕, and a Label chip whose picker puts one on or
makes a new one as you type it. They're the labels todos wear, one set on each Mac: renaming one
or changing its color in a todo's panel changes it on sessions too, and one deleted shows on none.
A row shows its labels, and a double-click on one shows only the sessions with it, as Labels in
the sidebar does; the find finds a session by a label's name; a board whose rule names a label
takes in the sessions you put it on, and their worktrees, as it takes in its todos'.

A label isn't Jev's read nor an agent's tag (Landed, Pushed, Asks you…), which say where one turn
left things and go once the next starts: a label stays until you take it off, and goes with the
work: a session moved to another account or worktree puts its labels on the copy that carries on,
and so does a fork (Fork, Fork from here, Rewind to this question) whose harness says at once which session it made. An
agent puts one on with `codealong session label <key> --add <name>` when you ask it to sort
sessions. Labels are kept
on the session's Mac with what you've pinned and snoozed, so a session on another device wears that
Mac's labels: Labels › offers this Mac's by name, and one that Mac doesn't have yet is made there.

#### Stop a turn

Stop turn, in the right-click menu of a session whose turn is running (here, on the floating bar and
in the quick panel), ends that turn and leaves the session waiting for you, as its own Stop or
Escape would: Escape pressed in its Ghostty, iTerm2, Rex, Codealong or tmux tab for Claude Code and the Codex CLI
(through its account's background service for a Claude Code background job), the Codex app's own
Stop for its threads, OpenCode's service for OpenCode, `aside session stop` for Aside, and `session/cancel` for any session
Codealong runs itself (including Antigravity In Codealong). Claude app sessions, Terminal tabs, and
non-hosted Antigravity sessions can't be stopped from Codealong.

The conversation marks where a turn was stopped, in amber under the call it cut short: "The turn
was stopped", or, when Codealong stopped it, who asked: "Stopped from Codealong (a window on this
Mac)", "(your phone)", "(“Kestrel lead”, with the codealong command)". A move stopping it first,
Send now on a message Claude Code holds (where that cut its step short) and a call denied say so
too. Each of those is written to `~/Library/Logs/Codealong/stops.log` (on Linux,
`~/.local/state/codealong/stops.log`): when, what, the session, who asked and how it went; so is
Mark as done on a session with work under way (a turn running or waiting on you, or a command left
running), which stops the turn, closes its terminal or stops its background job. Denying a message
held for you isn't one, since the turn goes on. A stop with no line there came from somewhere
else: a key in its terminal, or Claude Code's Remote Control.

#### Seen and unread

Mark a finished turn seen, which makes it idle and takes it off the bar and out of what waits on
you, with ⌘E (`e`
elsewhere), the check at the top of its panel or its right-click menu. Only that marks it: a Claude
Code turn you haven't seen stays Your turn for three days after its terminal closes or the Mac
restarts, and a Codex thread's until you see it. Mark as unread (⌃⌘U, `u` elsewhere, or its
right-click menu, for several picked sessions too, and from a linked phone) makes a turn you've seen
Your turn again, until you see it or send it a prompt. What you've seen is remembered for a month,
and a turn that ended before then counts as seen, so a session left open in its terminal for weeks
doesn't come back as Your turn. A side conversation that answered waits on you the same way
([Side conversations](#side-conversations)).

#### Fork

Right-click a Claude Code, Codex or OpenCode session and choose **Fork** to open a copy in
Codealong. It keeps the conversation so far and waits for your next message. The original
session carries on. Both sessions use the same folder, so changes to files are shared.

Type `/fork` in the reply box to stay on the original and start a copy in the background.
Anything after `/fork` becomes the copy's first prompt. With nothing after it the copy waits
for one. Claude Code starts a background job, Codex runs in Codealong and OpenCode uses its
service. Claude Code and Codex copies have `(fork)` after the title or `(fork 2)` and so on
when one is already active. OpenCode numbers its own copies. In a side conversation, `/fork`
and what to do hands the copy what was said on the side too
([Side conversations](#side-conversations)). `/login` there signs the session's account in again
([Signed out](#signed-out)).

#### Fork from here

Right-click a message in the conversation and choose **Fork from here** to leave out what
came later. This only goes back in the conversation. Files stay as they are.

- On a reply, the copy includes that reply and opens with an empty box.
- On your message, the copy stops just before it. Your message and its attachments appear
  in the new reply box as a draft. Edit it before sending or write something else.
- On the first message, there's no earlier conversation to show. Edit it in the dialog and
  choose **Fork and send** (⌘⏎) to start the copy. A comment on a Claude artifact also opens
  the dialog so its original context can go with the edit.

Claude Code and Codex copies run in Codealong. OpenCode needs its service running. Codex copies
whole turns. On a progress update, **Fork after this turn** includes the rest of the turn once
it finishes. On a prompt sent during a turn, the copy goes back to the start of that turn.
Claude Code can refuse a point on a branch it left or after a message it hasn't answered yet.

`codealong session fork <session> <message> --from <cursor>` sends the replacement immediately.
Use the cursor next to your message in `codealong session transcript`.

#### Rewind to this question

To answer a Claude Code session's questions again, right-click your answers to them in its
conversation and pick Rewind to this question… (Rewind to these questions… for several). A dialog
asks them again as the reply box does, one at a time, with your answers picked; change them and
Fork and answer (⌘⏎). A copy of the session goes on from just after it asked, with your new
answers as your message, while the session itself stays as it was, as with Fork from here: only
the conversation goes back, and the copy runs In Codealong. The copy doesn't ask the questions
again itself: the dialog asks them first, and the copy goes on with your answers. In the copy the call that asked shows as cut off, followed by your answers.

#### Move to another account or agent

Move to, in any session's right-click menu, moves it to another signed-in account — on the same
provider or a different one (Claude Code, Codex, OpenCode, Antigravity or Cursor). The account
selector chip at the right of the reply box's foot lists your current account's models first and
every other eligible account with all of its models below: picking any model under another account
opens a quick confirmation modal briefly explaining how moving across accounts works (the whole
conversation carried over between Claude Code accounts, or a handoff brief and the full transcript
in a file for another agent), with a **Keep original open** toggle to leave the original session
running. **Move…** on a Limit, Cut off or API error card above the reply box opens the same
confirmation.

A move between Claude Code accounts carries the conversation over whole: Claude Code's own copy of
it goes on under the other account, carrying the session's title with `--name` so Claude Code
keeps it rather than auto-titling the copy onto something else. It goes on where the session ran
unless you name a place (`--in`): one Codealong runs, in Codealong (its conversation copied into the
other account's folder and taken up there); a background job, as a job there; any other, in a new
terminal. That holds when you keep the original open, pick a model or effort, or add a note; only a
move into the Claude app, which can't open a conversation from a file, gets a handoff brief instead.
A move to another agent builds a structured handoff brief (goal, touched files, recent errors,
compacted timeline and high-fidelity recent turns) and writes the full cleaned Markdown transcript
to Codealong's files folder (never touching your repo) so the new agent can read earlier details on
demand; chained handoffs across providers unwrap prior handoff headers so context stays flat.

When moving without keeping the original open, the session is closed and archived; its panel and the
copy's say where it went, and the old session's row shows a *Moved to* chip that jumps to the copy.
A turn it was taking is stopped first. One that waited for you to allow a call has that request
withdrawn, as Stop does, rather than left open in the archived session; the copy is told the call
never ran, and asks for it again if it still needs it, where you answer it. A session whose turn
ended on a reply that asks you something waits on no call: a last call with no result says *No
result* there, not *Waiting for you*, and what you send starts its next turn.
The copy is a session of its own, with a new ID, and takes the session's place, all at once: on its
todos, among the pinned sessions (with its labels, and quiet or snoozed as it was), on its card on
the desktop and its cards on your boards, in its kept window, on its terminals, its side
conversations and its schedules (including when the target harness assigns its ID only after
launching), as the session its helpers work for (*Helpers*), and for the messages held for it (*Where
a session came from*). Another agent's held message is dropped instead, with a notice, when the copy
skips permission prompts and the session didn't. A session another one's agent started stays that one's
start, whichever of the two moved: listed under it where Started sessions says so, Started by it in
its panel, and resumed for its messages as before. Moved from
its panel in Sessions, the panel stays on it while it moves and then shows the copy, selected in the
list, rather than going on to the next that waits on you; a PR opened from its chip meanwhile stays,
its way back going to the copy. Moved from the peek, a kept window, the notch or the waiting window,
that window stays open on it and shows the copy once it's listed, rather than closing and bringing
the copy's terminal forward. A session moving offers no second move in the window it's moved
from, so a double-click doesn't make two copies; a second move asked for elsewhere meanwhile (Move
on its limit and on a bot's question whether to move, another window, your phone) is turned down,
saying it's moving already, and a bot's question isn't asked again while it moves. A copy whose
agent waits in its terminal on a screen of its own (Codex's hooks review, say) is still on its way:
answer that, or mark the start as done to move the session elsewhere. Once moved it
offers none anywhere, whichever window or command moved it and across relaunches, while its copy is
on the board. Its panel's box is
the copy's: a line above it says *Moved to* the copy's account, with a chip that shows the copy, and
what you write there goes to the copy. One handed off with **Keep original open** isn't moved: it
goes on as itself, and can be moved or handed off again. For a move into a terminal or a background
job, Claude Code writes nothing of the copy until you send it something, so until then it shows the conversation it
was moved with; its terminal closed before then, it stays on the board, stopped, and opening it or
sending it a message makes it again from that conversation. A move is noted before the copy starts,
and a terminal that doesn't open leaves the session where it was. A move to another agent leaves the
original as it was until the copy shows on the board, and puts nothing away when it never shows (its
agent didn't start, say); one a restart of Codealong cuts short finishes once it's back. Moved, the
session stays archived, even when something late is written to its old record. A turn it's
taking is stopped first, unless the original is kept open, which goes on with it, so the copy goes on from where it
was interrupted; a command its last turn left running in
the background stays behind. A message sent to the old session afterwards, from a window or another
agent's `codealong session send`, is turned away with the copy named (unless it was handed off with
**Keep original open**), and `codealong session show` says where it moved. One from the session's
own helpers or side conversations, or from Codealong (a PR's news, a review handed back), goes on to
the copy instead, an agent's with a note naming the copy to use from then on. From the command
line, `codealong session handoff <key> --to <account>` or `--mcp <service>` hands off a session (`--keep`, `--model`,
`--effort`, `--in`, `--dry-run`); `--mcp` picks the best non-exhausted account reaching that MCP
server or connector within the session's boundary. An agent's command moves only its own
session (`me`), hands another off only with `--keep`, and leaves moving one to Codealong's windows.
Moving `me` without `--keep` waits until the current turn finishes so the agent's reply isn't cut
off: by default (`[sessions] agent_move = "ask"`, Settings › Automation), or whenever moving would
escalate permissions (from a session that asks to an account that skips permission prompts),
Codealong asks you to confirm in the session before moving: it waits on you as a call to allow does,
saying where it would go and how (the conversation carried over, or a handoff brief), in red when
that account skips permission prompts, with **Move** (⌘⏎) and **Deny** (⌘⌫), and what you write in
its box instead goes to the agent. With `[sessions] agent_move = "move"` and no permission
escalation, it moves once the turn ends and continues on the prompt the agent gave. `--to` an
account at its usage limit is turned down, saying when it resets. The first reply there reads the conversation again, since the old
account's prompt cache doesn't carry over.

#### Usage limits

Why a session's last turn stopped, where that's for you to see to, shows in a card just above its
reply box, in its panel and on its card in the notch, the peek, a kept window and the waiting
window: a usage limit, a turn cut off partway, a signed-out account or an API error (below). It says
what happened and when, what the agent's harness said (in a box you can copy from), what Codealong
will do about it, and the buttons for what you can. Where its account is at its usage limit as
well, the card says so too, with Move… as its first choice.

A session whose turn its account's usage limit stopped says so (Limit, with which limit and when it
lifts, from what Claude Code or Antigravity wrote). Its card offers to move it to an account with
room: another account of its own harness first, chosen as Auto chooses, that isn't near a limit by
its meters and whose own sessions weren't refused since they last got through (a spend limit shows
on no meter), or a signed-in account of another provider as a one-click handoff suggestion when no
same-harness account has room.
Where none has room, or the limit has lifted, the card says Move… instead, which asks which account
or agent to move or hand off to (API error and cut-off cards offer Move… too). Moved from a usage
limit, it's told to carry on where it stopped; a copy made with **Keep original open** waits for
what you send it. `[limits] when_hit = "move"` (Settings › Automation) moves it automatically only
for same-harness native moves, as soon as it stops; cross-provider suggestions stay manual, and a
session moved there that stops again is offered a move rather than moved back.

A session whose own last turn finished, on an account at a limit its model spends, warns before you
send it the next one: an amber card directly above the reply box, in its panel and on its card in
the notch, the peek, a kept window and the waiting window, names the limit and when it lifts, with
**Snooze until it lifts** (where that's five minutes off or more) and **Move…**. When the session
also has another turn blocker (an API error, cut-off turn, or sign-out), the account warning folds
into that card as a single decision with **Snooze until it lifts** inline and **Move…** promoted to
the primary button. Codealong goes by another of the account's sessions on this Mac stopped at that
limit (until one of them gets a turn through, or a usage reading since shows room), or by the
account's meter at 100%. An account whose extra usage can carry turns past the limit isn't flagged.

Agents are kept off an account at its limit while a session on this Mac stopped there, the limit
hasn't lifted, and no turn spending it has got through since. An agent's `codealong start` there is
turned down, saying when the limit resets, naming a model on that account that has room where the
limit is one model's, and listing the accounts that have room (never outside a boundary the
start is in). An agent's message to a session there that isn't running, or that Codealong runs,
isn't sent; one to a running session goes, with a note of when the account resets. Starts from
Codealong's windows aren't held back, nor is a limit that says no time to lift (a monthly spend
limit).

A session still stopped at its limit, and still open where it stopped, is told to carry on a few
minutes after the limit lifts, and its Limit says so; one moved to another account since isn't, as
its copy goes on there. Once the limit lifts, a session that Codealong will carry on by itself shows
an amber card with a spinner, a 3-minute grace countdown, and **Carry on now** beside **Move…**; one
that nothing will carry on by itself shows **Carry on** as the card's primary button. One Codealong runs itself stays open until you
archive it, however often Codealong restarts meanwhile. So does a Claude Code background job that
its background service ended for sitting idle there, which is resumed in the background with the
message; one in a terminal you closed, or a background job you stopped, is left for you. Claude Code may carry on by itself first (its
own Continue automatically at usage limit, 30 to 90 seconds after); then Codealong leaves it be. A
session stopped again straight after it was told a few times running is left for you, with a
notice. `[limits] continue_when_lifted = false` (Settings › Automation) turns that off.

To leave it until then, **Snooze until it lifts** beside its Limit snoozes it until the limit lifts
(the first line of its Snooze menu too, and ⇧⌘H or ⌃⌘8, in every window). It's back as its Limit then,
for the minute or few until it's told to carry on, is in Working while it goes on, and waits on you
as Your turn once that's done; with `continue_when_lifted` off, it's back for you to send it
something.

Where its account is out of credits too (its extra usage was refused), or the limit doesn't say
when it lifts (an Antigravity quota, say), the button is **Snooze until it has room** (and the
menu's first line Until it has room): it's back as soon as Codealong sees the account has room
again, which can be before the limit lifts. For a Claude Code account, that's its usage reading
room (a limit reset used) or its extra usage on again (credits bought, or the spend limit
raised), read every 5 minutes; for any account, another of its sessions on this Mac
getting a turn through. It's back when the limit lifts at the latest, or a month after the
refusal where it says no time. While it's snoozed so, it says until it has room in place of a
time (Room on its row).

#### Network errors

A Claude Code or Codex session, or an Antigravity one in its command line, whose turn ended because
it couldn't reach its API says so (Network error): with the lid closed the Mac wakes for a few
seconds every minute or two without DNS, and Claude Code's retries run out there; Codex asks ChatGPT
where to send a turn before it runs it, and gives up when it can't; Antigravity gives up at once on
a connection the network dropped while it waited on a permission prompt or a command. A
refused connection (ECONNREFUSED, "a firewall or proxy may be blocking it") counts too: it often
comes right by itself. Codealong tells it to carry on once the API can be reached again, once for
each time, and leaves it for you (with a notice) when it loses the connection again straight after
a few times running. A Claude Code session whose turn left a command or agents running in the
background is told then too, without waiting for them to end, as it is after a usage limit or a
sign-in turned down. One that isn't running is carried on only where Codealong runs it, or its
background service ended it for sitting idle, as after a usage limit. `[sessions] continue_after_network_error = false` (Settings › Automation) turns that
off. Any other error that ends an Antigravity or a Codex turn shows as one (Error), in
its own words, until you've seen it; a Codex turn's error shows in its conversation where the reply
would be.

On macOS, while Codealong waits to reconnect, it checks for a possible stale DNS cache.
If the Mac can’t find the API host twice at least 30 seconds apart, Codealong asks the
configured DNS server directly. If it returns an address, **DNS lookups disagree** appears
in the accounts bar. A VPN can also cause this. Open the notice and choose **Flush DNS…**
to check again and, if the lookups still disagree, clear the Mac’s cache for all apps.
macOS may ask for an administrator password. **Dismiss** leaves the cache alone. Either
way, Codealong keeps checking the connection and resumes sessions when the API answers.

Any API error that ended a turn, a lost connection's included, shows in its card above the box in its
harness's words ("529 Overloaded…", "No response from API…"), with **Try again** beside it, and a
Claude Code session whose turn ended on one that isn't a lost connection says API error in the
lists. Try again sends the session a message of yours saying its last turn ended on an API error
and to carry on where it left off, as if you'd typed it; one that isn't running is resumed where
Carry on would resume it (*Cut off*). Where Codealong is to carry it on by itself
once the API can be reached, the button is **Try now**. A usage limit has its own note (*Usage
limits*), and so do a sign-in turned down (*Signed out*) and a reply the provider's safety filter
blocked (*Blocked replies*).

#### Blocked replies

A provider's safety filter can block an agent's reply, now and then by mistake on ordinary security
or biology work. The agent usually goes on by itself: Antigravity asks its model for another
answer, up to four times, and Claude Code tells it to go on once, then switches it to another model
(Opus 5.6 to Opus 4.8, say). The conversation has one line for it (*Google’s safety filter blocked
2 replies · it tried again and went on*), with what the agent was told under the pointer, and the
session a quiet **Reply blocked** chip until your next prompt, since its answer may leave something
out. Nothing else changes: messages, helper reports and automatic resumes still reach it.

When the agent doesn't get past it, the turn ends. The session's card above the box says **Blocked
by Google’s safety filter** (or Anthropic's, or OpenAI's: whoever makes its model), with all the
provider said, and offers **Move…**. It has no Try again, since the same request would likely be
blocked again: ask in other words, or move it to another provider. The session is Flagged from then
on (*Flagged sessions*). A helper started with `--report` can't say what happened, its replies being
what's blocked, so Codealong tells its session: whose filter stopped it, that what it did before
stands, and to do that part itself or give it to a helper on another provider. That session can then
mark it done. A bot's session and one that has stopped are told too, which they aren't of a helper
waiting on you. `codealong session
wait` ends on such a turn, with `blocked` in its JSON.

#### Signed out

A Claude Code session whose turn ended because its account's sign-in was turned down ("OAuth token
revoked · Please run /login", "Login expired…") says Signed out in the lists, and its card above the
box says so in Claude Code's words, with **Sign in**. Most often nothing needs doing: Claude Code's
background service failed to renew the sign-in while another of its processes renewed it, and the
turn was refused in the moment between. Codealong reads each account's usage every couple of
minutes with its sign-in, and once a read since the turn ended goes through, it tells the session
to carry on, as it does after a lost connection (and leaves it for you, with a notice, when it's
turned down again straight after a few times running). A running session takes up the new sign-in
by itself; one that isn't running is carried on only where Codealong runs it, or its background
service ended it for sitting idle, as after a usage limit. `[sessions] continue_after_sign_in = false` (Settings › Automation) turns that off.

When the account really is signed out, its chip in the usage bar says **Sign in**, and a notice
says which sessions it stopped (*Signed out of claude: 3 sessions stopped…*) with **Sign in** too.
Each of those, the session's **Sign in**, and `/login` in a session's box open a terminal that
runs the account's own sign-in: for Claude Code `claude auth login` (by the account's command)
with the email it last signed in with filled in, which opens the browser and ends once you're
signed in. Every session it stopped then carries on at the next read. `/login` is Codealong's own
in any session's box, so it never reaches the session: typed into a background job, Claude Code's
own `/login` opens its sign-in in a terminal you can't see, and the job waits there. A session on
another Mac signs in there, and its box says so.

A bot doesn't wait for you to sign in where its routing group has another account with room: it
moves itself there and carries on (*Bots*).

Only a refusal a sign-in mends counts: Claude Code says the same of an API key set outside it, a
cloud provider's credentials (Bedrock, Vertex, Foundry) and a gateway that turned the request down,
which show as before. An Antigravity turn that Google answered with a 401 is carried on the same way:
`agy` renews its own sign-in, and one that ends a turn is most often a renewal the network kept from
going through. A helper stopped on its sign-in waits on you as far as the session that
started it hears (`codealong session wait` says so too), rather than having finished.

Cursor's `cursor-agent` can switch itself to Grok Build (`agent-host`) as it updates, which
Codealong can't run or read yet. Until it's back, the account shows as not signed in, a notice on
the board says what happened and the command that switches it back (`cursor-agent update
--channel cursor`, run as the notice writes it), and Codealong starts no Cursor session, resumes
none in a terminal and holds Cursor's automatic reviews, which run once it's back. Setting a
`command` for the account in config.toml, to a `cursor-agent` that still runs, does as well.

#### Cut off

A Claude Code, Codex, or Codealong-hosted session whose turn stopped partway because what ran it ended (its terminal
closed or quit, Codealong or the Mac restarted, it was killed) says so (Cut off), and waits on you until you've
seen it; a session that had finished its turn when that happened lost nothing, and is just stopped.
Its card above the box has Carry on, and Move… where it can move to another account or agent, as a session at its usage
limit has. For a session Codealong runs itself, Carry on continues it in Codealong on the device
that hosts it (regardless of the account's last resume place); for any other, Carry on resumes it
where its account's sessions last went on from here, else in Codealong (or a terminal where In
Codealong isn't offered). Either way it tells the session to carry on, checking first what its last
step did, since a command it ran may have been stopped partway. Resume in, in its menu, says Carry
on in and does the same anywhere an unhosted session can go on; sending it something resumes it
with what you send. A Claude Code session is
read so in a terminal or a background job (its transcript ends partway through a turn, with no
process running it); a Codex thread when its turn is open and no Codex process has it loaded, or
when the Codex app stopped its turn as it quit (the Mac shutting down or restarting, an update),
which Codex records as it does a Stop you press, so Codealong goes by the app's own logs: the
turn ended within seconds of the last line its process logged; and a session Codealong runs
itself whose turn was under way when Codealong quit or its agent's process ended, which its
agent's own record ends as stopped (Codealong notes each such turn while it runs, in
hosted.json).

A session Codealong runs itself is its agent's, and its agent is a process of Codealong's server
(*Codealong's server*), so quitting the app leaves it working, and so does an update: when an app of
a newer build at the same place opens, the server becomes that build in place and hands each agent
across, with the turn it's taking, what it waits on you to allow, its queued messages and a model
switch waiting for the turn to end (not on Windows). That switch usually takes seconds, and has
taken minutes on a machine short of memory; meanwhile the main window and the waiting window say
so where they'd say they're reading sessions: that the server is switching to this build, that your
agents and terminals carry on through it, how long it has taken once it's slow, and whether the
machine is short on memory, strained or busy. Nothing can cut a switch short without ending what it
carries over, so it's waited out, unless you'd rather not: once it has gone on a minute, Start
fresh asks first, then ends the server with the agents and terminals it's carrying over and starts
a new one beside it, so Codealong opens in seconds and carries their sessions on, as after any
server that ended. Starting a server, or replacing one of another build, says so the same way. The server stopping any other way (`codealong
server stop`, Restart server, a Codealong of another build or place replacing it) ends the turns it
was taking, and so does an agent that couldn't be handed across. An agent whose adapter package or
capabilities updated since it started is kept while any of its sessions is mid-turn or waiting on
you, then replaced once all of them are idle so no turn is cut off. Once the server is back it tells each such session to carry on, at once and without waiting on you: the
message picks it up again in a new process of its agent, says it was cut off, and that a call the
cut ended may read as one you rejected, which you didn't. A session that last did something more
than an hour before is left for you, since Codealong was gone a while. Each cut is told once; a
session cut off again straight after a few times running (its agent dies as it's picked up) is
left for you, with a notice. A Claude Code session Codealong runs has a process of its own: one
that ends partway through a turn (killed, crashed) is carried on the same way, and one that ends
between turns is picked up again by your next message, or by a model or mode you pick for it.
`server.log` (*Codealong's server*) says when Codealong found one gone, and what the account's own
log beside it (`acp-<account>.log`) last says ended its process: a signal, or an exit code and what
it printed. An automatic review is carried on by its round instead (*Automatic reviews*).
`codealong session wait` on such a session (a Codex helper, say) waits through the restart and
the carrying on, rather than coming back with the cut. `[sessions] continue_after_restart = false`
(Settings › Automation) turns that off.

#### Move to another worktree

Move to worktree, in the same menu (in the main window, the quick panel and the waiting window),
moves a Claude Code session that runs in a terminal or in the background, or isn't running, to
another worktree on this Mac (listed by project) or to a chat of its own. It's closed where it runs
and goes on in the new folder as itself, with the same ID, so it keeps its todos, its pin and its
card: a terminal session in a new terminal there, a background job as a job there. It's told where
it is now, and coming from a chat it can still read the chat's folder. Claude Code copies a
background job that has been one before into a new job rather than move it, and the copy takes its
place as a move to another account's does.

#### Run in another place

A session running here in a terminal, as a background job or in Codealong itself can go on in any
other place its account can resume a session in, as itself, with its conversation and its ID: Run
in, in its right-click menu, lists those places, and so does the place chip at the left of its
box's foot (*Replying*), each saying what picking it does (*Closes it there and runs it in
Codealong*, *Moves it to a new terminal tab*). Codealong closes it where it runs (its tab, its
background job, or its agent in Codealong) and resumes it in the place picked, which is where its
account's sessions go on from next. It moves between turns: while a turn runs, or it waits on your
answer, a place picked is where it goes on once its turn ends (or once you've answered it). The
chip says so (*Codealong → Ghostty*), the place picked has a clock beside it (*Moves here once
you've answered it*), and Codealong makes the move by itself then, a notice saying why if it
couldn't; picking where it runs now lets it stay. What would keep it from moving whatever its
turn does (a terminal Codealong can't close, a session whose agent still holds its lock, unsent
prompts in its box) is said as you pick, not once it's free. **Move to Ghostty now**, under the places, moves it at once
instead: its turn is stopped first, or, in a session Codealong runs, what it waits on you for (a
call to allow, its questions, a link to open) is withdrawn and the session is told so where it
goes on, so it asks again there; one waiting on you in its terminal moves once you've answered it
there. A session in the Claude or Codex app, one in a terminal Codealong can't
close or that shows another session too, and one on another Mac don't move this way. A command or
agents it left running in the background stay behind, and what Codealong says after the move
names them, for you to ask it to start them again.

#### Side conversations

`/side <question>` (or `/btw`) asks something about a Claude Code, Codex or Antigravity session on the side: a
throwaway copy of its conversation answers above the box, and the session carries on and hears
nothing of it unless you ask the copy to tell it something (below). The copy reads files and runs commands to answer, and is told to change nothing unless your
question asks for that change in so many words, as Codex's own `/side` is; then it can do what the
session itself can without asking (a Claude Code session that skips permission prompts, a Codex
thread's sandbox, an Antigravity session's mode), and what would have to ask you is refused. Claude Code and Codex keep nothing of the copy:
no transcript, no session on the board. Antigravity's `agy` has no ephemeral fork yet, so Codealong runs a fresh headless `agy -p` seeded with the session's transcript and hides that throwaway conversation from the board. While the copy answers, the command or tool it runs shows
under your question, and under that the working line a session's conversation has while its agent
works (the square tumbling, and how long since you asked), so a copy busy for minutes on a
slow command still reads as working. While it shows, the box under it asks the side conversation,
not the session (its placeholder says Ask on the side): type a follow-up and press ⏎; one asked
while the copy answers queues behind it (with **Send now**, **Edit**, and **Remove**, and ⌃⏎ sends
into the running turn right away). While a side turn runs, the **Stop** button, ⌘., or pressing
Escape twice stops it without stopping the main session and returns any queued questions to the box
(stopping a second time force-ends a wedged copy). Close gives
the box back to the session at once. A copy that's still answering when you close it answers what it
was asked before it ends, so closing one to talk to the session loses no answer: it stays listed
under the session as answering, and a click on it shows it to read as the answer comes (Delete there
stops it). A copy left idle for 15 minutes ends by itself, and a closed one that nothing comes from
for 15 minutes is stopped; a question to one whose copy has ended goes on in it, in a new copy told
what was asked and answered there. Codealong keeps what was asked and answered, with what the copy did to answer
(`sides.json`, the latest 300): `/side` alone, or Earlier beside an open one, lists a session's
side conversations from before, and each opens to read, to go on with, or to delete. A question in
the box goes on in the one that shows: one from before is open again, the one open until then is
closed, and a new copy is told what was asked and answered in it (a closed one still answering takes
the question once it has answered). Asked while the list shows, a question goes to the open one, or
starts a new one. A
session's header names each under its title, with the sessions that came of it (*Where a session
came from*), and a click on one shows it above the box. Wherever one is listed beside helpers it has
a speech bubble in place of a session's round status: with dots while it answers, filled blue with
an answer you haven't seen, and an outline once you have. In Sessions, the one answering is listed
under its session, set in as a helper at work is, and a click on its row selects the session with
the side conversation above its box. While one is answering or has an answer you haven't seen, the
session's row counts them on a chip of their own (that bubble and how many), and otherwise its
right-click menu has Show N side conversations (Hide answered side conversations); resting the
pointer on it
brings up a card with each, where it stands since when (*Answering for 1m*, *Answered 2h ago*),
and a click on one there shows it the same way. A double-click on the chip, or the card's button,
lists them all under the session, answered ones too, until a row at the end of what's listed,
*Hide 2 answered side conversations*, or another double-click puts them away. What can be done with one is a row of
icons at the strip's top right (Earlier, Delete, Pop out, Close), each named on hover. Pop out moves
it into a window of its own beside the one it was in, which floats as a session kept on the desktop
does: the conversation fills it, its box asks only the side conversation, and the session's boxes go
back to the session, so you can talk to both at once (`/side` in the session's box still asks the
side conversation, and brings its window forward). Its top line drags it and its edges size it; Put
back closes the window and shows the conversation above the box again, and its × or ⌘W close it,
as Close does, and the window. It comes back at launch where it was left, empty until you ask it something. Other
`/…` commands go to the session as typed.

To have what you worked out on the side done on a Claude Code or Codex session, type `/fork` and what to do in the side
conversation's box (the one command it lists as you type a `/`; Antigravity's side conversations
don't fork): the session is forked in the
background, as `/fork` in its own box does ([Fork](#fork)), and the copy's first prompt is the
questions and answers of the side conversation that shows (the open one, or one from before you're
reading) and then what you typed. The copy is told which session it was forked from, so what you
ask can include telling that session when it's done; nothing tells it otherwise. A side
conversation's copy asked for more than a small change says to do this rather than starting on it.
Neither harness's own `/fork` can be used there: Claude Code's isn't available to a copy run
without a terminal, and Codex's own `/side` won't fork while it's open. For a session on another
machine, that machine needs a build of Codealong from 2026-10-30 or later; an earlier one isn't
asked, and says to update Codealong on it.

To have the session itself act on what was said on the side, ask the side conversation to tell it
("tell the main session to go with option 2"): the copy sends the session a message with `codealong
session send`, written for it to act on, since the session never saw the side conversation, and says
that it did. The copy is told the session's key, and to send only when it's asked to. The message
comes as another agent's does, but saying it's from the session's side conversation, with “Side
conversation” linked to that side conversation above the box, and it's taken in
as what you send is: a Claude Code session that skips permission prompts doesn't hold it for you.
Codealong believes it's the side conversation's only from that copy: each copy is given a secret of
its own, which the command hands on, and a message without it is any agent's. A Claude Code copy
may run that one command in any permission mode; a Codex copy only where its thread's sandbox lets
its commands reach Codealong. Where the session waits on a question it asked you, one already up
when you asked on the side that takes an answer in your own words (not a call to allow, a plan, a
dialog, or a form that takes only its choices), the side conversation's message answers that
question. On anything else it waits on, or a question it asked since, the message is held until
you've answered (Messages held for a session that waits on you, below), and a session that isn't
running isn't resumed for it.

Once a side conversation has answered all it was asked (or its copy stopped before it could), its
session waits on you as it does for a finished turn. One whose turn you'd seen is Your turn from
then, saying *Answered on the side* and what was asked; one that's running or waits on you shows
that as ever. Whichever window comes to the session next (Sessions, the notch, the waiting window,
the peek, a session kept on the desktop) shows the side conversation above the box, and the box is
its, as it is whenever one shows: the open one, or the one that answered if it was closed
meanwhile. Out in a window of its own, that window comes forward instead, leaving the keyboard
where it is. It comes up once, in whichever window comes to the session first, so × puts it away
for good, in every window and after Codealong restarts, until there's another answer, even while
the session can't be marked seen, as when it waits on a question it asked. An answer that comes in
while the session shows leaves the box alone, as you may be typing in it, until the window next
comes forward. The session stops waiting for it when you mark it seen, which also takes away one
closed that came up by itself and gives the box back to the session; when you send the session a
message; when you ask the side conversation something else; or when you Close the open one with
nothing left to answer. Opening the session where it lives can't show what
was answered, so that leaves the session waiting, and doesn't mark it seen as it otherwise would. A
PR's questions have no session to wait on you.

So you can ask on the side and get on with something else until the answer comes. ⌘⏎ in the side
conversation's box asks it, then takes the session out of what waits on you and goes on to the next
that waits, as ⌘⏎ in the session's own box sends and goes on. A finished turn, or a reply that asks
you something, is marked seen, and the answer brings it back as Your turn. One that needs you for
something marking it seen doesn't settle (a call to allow, a question it asked, a message it holds)
is *set aside* instead: it's listed with what's working, drawn waiting, labelled *On the side* and
saying what you asked there, out of Needs you, the floating bar, the notch, the waiting
window and the mark. Once the side conversation is done (answered, closed though its copy answers
on, or its copy gone) it needs you again as it did, where it waited, with the answer above its box
when you come to it, and the bar plays its Needs you sound. A finished turn is marked seen as of
the question, so even an answer that comes at once brings it back, and one whose question couldn't
be asked stays as it was, its box saying why. ⌘⏎ on a session that doesn't wait on you (one
that's working) only asks, as ⌘⏎ in its own box only sends. A prompt sent to it meanwhile,
or a new need of its own (the question answered in its terminal and another asked), ends it too.
⌘E (Seen at the head of its panel) sets a session aside the same way while its side conversation answers,
after you've asked with ⏎, and the menu of a session shown as a card (the notch, the waiting
window, the peek) has *Set aside until its side conversation answers* in Mark as seen's place
meanwhile. A session on
another machine is set aside there, which needs a build of Codealong from 2026-11-10 or later; the
iPhone app shows one set aside as needing you.

A session on another machine is asked on the side the same way: its copy runs on that machine,
beside the session, and the answer shows here as it's written. Asking needs remote control on that
machine, since the copy can do what the session can, and a build of Codealong from 2026-10-23 or
later there; what was asked is kept on that machine, where its earlier side conversations are listed
from and deleted. Going on with one from before needs a build from 2026-10-25 or later there: an
earlier one is not asked, and says to update Codealong on it. Its header and its row in Sessions don't name another machine's side
conversations yet.

#### The session panel

The selected session's panel keeps its top to three lines so the conversation has the room: the
title with the ways to open it, mark it seen, expand the panel, its details (ⓘ: account, ID, folder,
times) and its menu (⋯, New session here among the rest); where it stands, its worktree and branch
(its account is under the reply box, below, or ends this line where there's no box: a session on a
device that can't be reached from here); and the PRs it worked on (as the PRs view links them, and for a session on another of your machines as
that machine does, else its worktree's, plus open PRs opened by
helpers that report to it — and to a bot, even between sessions — which also link back to that
session or bot on the PR's page), each a chip that says where the PR stands as its header leads with it (Ready to
merge, Review requested, Approved, Changes requested, Draft, Merged), shows the PR's panel in place
of the session's on a click (in the floating windows, in PRs), opens it on GitHub on a double-click
and shows the PR's card on hover, which merges an open PR there (see *Merging*), with the todo it's
on and +N for the rest. Beside its PRs are the pages on the web it
made: artifacts Claude Code published, made from a type or opened, its subagents' included, each a
chip with its title, lavender fading into pink so it can't be taken for a label or a state, that opens it in the browser on a click (in the Chrome profile its account names, Settings › Accounts), what it last did with it and when on
hover, and a link's menu on a right-click. The latest come first, three of them as with its PRs,
and +N after them names the rest on hover and shows them all as chips on a click. An artifact
published again is one page, as it last stood. Where its agent left commands running in the background (a Claude Code
session's shells and Monitors, a Codex thread's background terminals), a chip says how many run (*2
running*, green), or how many ended in the last ten minutes once none does (*1 ended*), naming them
on hover. A click lists them under the links, as Claude Code's `/tasks` and Codex's `/ps` do: each
command, what the agent said it's for, and where it stands (*Running · 12m*, *Done · 3m ago*,
*Failed · exit 1 · just now*); *Output* shows the last 40 lines of what it printed, read again every
few seconds while it runs, with a link to the local address a server printed when the session runs
on this machine; and a running one has *Stop* (see *Commands left running*). Where it has traded
messages with another session in the last two hours (a reply each way, or three or more one way), a
chip names that session with the count (↔ 4 msgs), and a click shows it; the chip turns amber once
they go back and forth (four messages, two changes of direction), and so does the ↔ chip with the
count on its row in Sessions. Where another session is the primary session of its todo or of an
open PR it's on, a chip names that one (*Todo owner:*, *#12 owner:*, one chip for both), a click
away, and its own todo's chip says *Owner* when it's the primary one among several. Below is its whole conversation, read from the session's own record
(Claude Code's transcript, Codex's rollout, OpenCode's database): your prompts and the agent's
replies, their Markdown drawn (a prompt keeps its line breaks and indentation as you typed them,
and a glob written without backticks, `apps/*` or `*.ts`, isn't read as italics; LaTeX between
`$…$`, `$$…$$`, `\(…\)` or `\[…\]` is drawn as math, there and wherever else Codealong draws
Markdown, while dollar amounts and shell variables (`$5 to $10`, `$HOME`, `${name}`) stay as
they are and a formula it can't draw shows as typed; a `<br>` an agent writes is a line break, and
a list it writes as HTML in a table's cell, where Markdown has no list, is one, while any other tag
shows as written), and every tool call, which opens to its input and output (long tool outputs keep their first and last lines with a gap between them, and expanding the call loads the full output); a run of calls folds into one
line saying what they did, and a finished turn's into one more (*Finished turns*). When it was shows under the last message of a run, not each one, at the right under yours and
the left under the agent's: your prompt,
then the agent's reply, whose earlier messages between its calls go without; a run ends where the
speaker changes, at a note in the conversation or at a pause of ten minutes (the agent woken by a
background job's report), and the one still going says when under its latest message, or under the calls it went on to. So does what's said of a message: Writing while the reply is still being written, Taken
back, and where a message of yours on its way is (Sending, held until the turn ends) with what you
can do about it. Your prompts are in a bubble of their own at the right, as wide as what they say
(a side conversation's questions too), and the header names the agent's account, so neither says who wrote it; Codealong's messages and
another session's do, on their cards' line, with their time. A code block is outlined rather than
in a bubble, so a block of commands in a reply doesn't read as a prompt of yours, and one whose
fence names its language (```` ```ts ````, ```` ```rust ````, ```` ```bash ````) is in that language's
colors, as a PR's files are, once the agent has finished writing it; one with no language, or
longer than 10,000 characters, stays plain.
The prompt a session was started with is a card too where you didn't write it, though its harness
records it as yours: Codealong's, for its review of a PR, says which PR and has the files it gave
with it, and another session's agent's (its helper's brief, or that of a session it started) says
whose it is and its first lines. A click opens it to the whole. It isn't one of the prompts pinned
over the top or gone back to with ⌘⇧↑, which are yours.
Another session's message (an agent's, sent with `codealong session send`) is a card on one line, as
Codealong's own messages are: who it's from, a link to its session (or to the side conversation it
came from), FYI where it was sent with `--fyi` (it waits on no answer), as much of the message as
fits, and when, in any harness: one Claude Code took on its cross-session socket, and one typed into
a session of another harness, without the lines saying whose it is and how to answer, which are
written for its agent. The button at the end of its line, or a click on the line, opens it to the
whole message (and closes it again), as does ⌘F finding something in it; one whose line says all it
does, and that links to nothing, has nothing to open. A file or an image sent with it shows as in a prompt of yours, a chip or
the image in place. One its session still holds shows the same way at the end of the conversation,
saying Queued where it would say when, and how long once that's a minute (Queued 1h 57m), with
Send now and Remove but not Edit: its words are its
agent's. A device whose build is from before gets the note
it showed, the message's first line under who it's from; so does the phone, as a note. An artifact Claude Code published shows under its call as its title, a link that opens it,
with what the call did (Published · version 3), and stays out of a fold; web links in a tool's
output open too. A right-click on a web link anywhere in a conversation (a reply's, a tool's output,
a page a call made) offers **Open link**, which does what a click does, **Open in Chrome** for each
of Chrome's profiles (by the name its picker shows, with the account signed in to it where two
share a name), and **Copy link**; one that doesn't open says why beside the link. Questions a Claude Code session asked you (its AskUserQuestion) stay out of a fold
too, as a line that opens to each question with its choices, your picks marked; your answers show
under it, where you gave them, as a message of yours: a line for each question, by its header (the
whole question on hover), with what you picked or wrote. The agent's reply after them heads itself
again, and ⌘F finds what you answered. Files a session presents to you
show in the conversation as a card, with what the agent said of them: images side by side, films
and recordings in their players, folders with their first few images and what they hold, and any
other file on a line with its kind and size. The call that presented them stays out of a fold, and
its card stands in its line's place. An agent in any harness presents files with `codealong present
<path>… --caption "…"`; Claude Code's SendUserFile tool and the files Antigravity marks for you to
read (a plan, a walkthrough, with the images they hold) show the same way. The session's header
counts them (*4 files, 2 folders*: what was presented, however much its folders hold), and a click
there opens the **file preview** on its list.

The file preview shows any file a session presents or names, in one window: an image fitted, at
its own size or zoomed (⌘-scroll or pinch, about the pointer, up to 800%; the foot says how far, and
**Fit** and **100%** put it back), a film or a recording in its player, a PDF rendered page by page
with selectable text, page controls and zoom (⌘-scroll or pinch there too, from 50% to 300%), a
Markdown document drawn as a reply is or as its source, code and text with its lines numbered and in
its colors (**Wrap lines**, **Copy content**), an HTML page or its source, and a folder as a grid of
its images with its other files under them, or a list. Beside it, a list of all the session presented, together as it presented them, with folders
that open in place; it's shut for a file the session only wrote about, and opens from the button at
the top's start. ← and → turn through the images, those in the folders among them; ↑ and ↓ go
through the list; esc closes it. **Back** and **Forward**, beside the list's button, go through the
files you looked at since it opened, as ⌃- and ⌃⇧- do (the keys that go through your sessions in the
window behind it): a link in a document, a row of the list or a folder you opened is a stop, and one
← → ↑ ↓ brought up is once it has shown for a second. Over what's in a folder, **Filter this
folder** (⌘F) narrows it to the names that hold every word you type, in any order (`-word` leaves
out what holds it), and finds them in all the folders in it too, each with the way to it, which can
hold the words as well (`ui panel` finds `src/ui/SidePanel.tsx`): ↑ and ↓ go through what's left, ⏎
opens one, and esc clears it. It doesn't look in installed packages (`node_modules`) or a cache
(such as Cargo's `target`), or in a folder macOS protects, and says which it passed over: open one
to filter what's in it. It's
kept while you go into a folder or a file and back, and has the keyboard as a folder opens with no
list beside it. A folder is as far up as you can go: only what's in it shows, without its hidden
files or anything a link in it leads out to. An HTML page runs in a sandbox: its scripts work, and
it loads the pictures, styles and scripts it names from its own folder, but nothing from the
network. A link like `../images/view.webp` can also go up one level within the session's worktree
or a bot's folder, here or on another Mac. If you opened the page inside a folder the session
showed you, the link stays inside that folder. (On Windows a page's source shows, not the page.)
In a file, ⌘F (or the magnifying glass at the foot) finds words in what it shows, as it does in the
window (*Find in the window*): a document as it's drawn or its source, code and text as far as its
lines are shown, every page of a PDF, and an HTML page's source, though not the page itself. esc
closes the find, then the preview.
Along the top: **Copy image**, **Open
in** your editor (`[apps] editor`), **Open** in the app that opens its kind, **Reveal in Finder**
and **Copy path**. An app, a script or a program is shown in the Finder rather than opened, so a
click never runs anything. A file of a kind Codealong can't show (a 3D model, a ZIP archive) says so, and
opens from there.

It's the same for a session on another of your machines, both on a Codealong that has this: its cards
show there and here, its images come as you scroll to them, and a file you open comes from that
machine, with how much has come and **Cancel**. In place of the editor and the Finder there's **Open
locally**, which opens a copy here, and **Save copy…** (**Save copies…** for a folder's files), which
asks where. While that machine is away the preview says since when, and shows the file once it's
back. It hands over only what the session's own conversation names (a file it presented, linked or
wrote as a path, one a call worked on, what's in a folder it named, and what a page or document it
named names in turn), each checked there again as it's asked for. Of a session a boundary keeps, it
hands them over only to a window you open it in, not to an agent on the other machine. Copies are kept
in Codealong's folder and cleared three days after they came.

macOS protects some folders (Desktop, Documents, Downloads, another volume, iCloud Drive, another
app's folder): reading a file there can bring up its question. So one shows with a lock, and isn't
read, until you click **Show file** (or **Show folder**), which says where the question comes up: for a
session on another machine, on that machine's screen, not the one you're at.

A path an agent writes as code in a reply (`/private/tmp/…/plan.md`, `~/notes.md`, or from the folder
it works in, `drafts/rooms.json`) is underlined, as it's written, once the session's machine has said
something is there, and opens in the file preview on a click, a folder too; one with a line
(`main.rs:42`) shows from that line, where Open in your editor goes on to it. What only looks like a
path (a route such as `/api/v1/users`, a skill, a command, a file that isn't there) stays plain code:
each path is only looked up, never read, so one in Documents or Downloads asks for no permission.
A link to a file (`[plan](file:///…/plan.md)`, `[plan](/path/to/plan.md)`, `[plan](docs/plan.md)`,
with `<…>` around a path with spaces, and `#L42` or `:42` for a line) opens the same way. So does a
tool call that read or changed a file (Read, Edit, Write, and their likes in each harness), which
names it in its line, underlined where Codealong knows the whole path (a Codex change named from the
folder its turn worked in is only named, since that isn't always the session's folder): a click on
the name opens it, and a click elsewhere on the line opens its input and output, or the file when the
call has nothing more to show (Codex's look at an image).

Right-click a path, a file presented or cited, or such a call's line, for Preview (Look inside, for a
folder), Open, Open in your editor, Reveal in Finder, New terminal in Codealong, Open in your
terminal app (`[apps] terminal`, phrased as Open folder in your terminal for a file, and left out when
`[apps] terminal` is already `"codealong"`), and Copy path; for a file on another machine, Preview,
Open locally, Save copy… and Copy path. Both terminal items open in the folder itself or, for a
file, in its parent folder: New terminal in Codealong (not on Windows) opens in the session's
drawer when right-clicked inside a session panel, or in a terminal window of its own outside one,
and your terminal app follows `[apps] new_terminal`. An image a reply draws from your Mac
(`![chart](/tmp/chart.png)`, a `file://` one, or one from the folder it works in) shows in place: one in
a folder macOS protects waits for Show image, and a click opens it in the file preview; a web image
(which the window doesn't fetch) shows as a photo icon and its link to open in the browser. One a
session on another of your machines draws comes from there and is kept on this Mac, and so does one
a bot there shows you, in its messages and in what it asks you; it's named as on
the session's machine until it has come, and says why where it didn't (that machine is away, its
Codealong is from before 2026-12-15, or 2026-12-24 for a bot's, or the image is in a folder macOS asks about there), with Try
again. What a bot said before it moved to another machine keeps only its images' names. Right-click an image shown in place, one a reply draws, one presented or one in a prompt or a
todo, for Copy image, which puts the picture itself on the clipboard (as PNG and TIFF on a Mac) to
paste into a message, a document or another session. On your phone an image shows in place too and
any of the files opens on a tap, read from the session's machine, which checks each file against the
conversation; an HTML page can also show local pictures and play films and recordings there. A
file that won't open in its app (one gone since the agent named it, say) says why in a toast in the
main window, not in the middle of the reply, and beside the link in a window that shows a session as
a card; and when the app that opens it is slow to start and macOS stops waiting for it (a busy Mac, a
big app), it says that the app didn't answer in time and the file may still open, which it usually
does.

A prompt shows the images you sent with it in place, whether you sent them from
Codealong, pasted them into the session's terminal or attached them in the Claude or Codex app;
click one to open it. It opens at the newest and loads older pages as you scroll up, and follows the
session as it goes. A copy of a conversation reads on back into the session it was copied from: Claude
Code writes a copy (a fork, a move to another account, a background job taken up again after the
service retired it, as a bot's session is once it's sat idle for an hour) only from the
conversation's last compaction on, so scrolling up past "The conversation was compacted here" goes on
with what was said before it, as far back as copies go. Fork from here and Rewind aren't offered on
those messages, which belong to the earlier session. A link to a GitHub PR, in a reply or a prompt, reads `name#123` with the PR's
state as its icon (in a tool's output it keeps its words as written); hovering it shows a card with
where the PR stands (review, checks, branches, size, and whose reviews it still waits on, you
first), the worktrees that hold it and the sessions that worked on it, each a click from its panel,
and its right-click menu is the PR's. An open PR's card ends in its merge box, as its panel has it
(see *Merging*); a chip's card has no Show in main window, which a click on the chip does. A click
shows the PR in Codealong, as a click on its chip does: its panel in place of the session's, with
the way back (in the floating windows, in PRs), on its Changes tab for a link to its files and on
Reviews for one to a review or a comment. ⌘-click, or Open on GitHub in its card, opens it on
GitHub instead. A PR the board doesn't list (an older one, another repo's) is asked of GitHub when
its card first shows, and has no panel here, so a click opens it on GitHub. A link to a PR in a
PR's description shows it the same way.
A PR a reply only names by its number (`#1075`) is that link too, in a session whose repo is on
GitHub: its own repo's, or the one the word before it names (`infra #574`). A number the board's PRs
say nothing of, or too small to be more likely a PR than a place in a list, stays a number. A commit
by its hash (`732e96062`, as code or not) opens on GitHub on a click, or says that it's only on this
machine so far, where no branch of the remote has it and GitHub says it hasn't either. A reply's
lines are as wide as its panel, and a line all in bold over what it's about is a heading.
A link to a session, todo, schedule or bot, as the codealong skill has an agent write one when it
names them to you (`[its title](codealong://session/<key>)`, `codealong://todo/<id>`,
`codealong://schedule/<id>`, `codealong://bot/<slug>`), is that entity:
a session's wears its status and emblem as they are now, a todo's its box, a schedule's its
calendar icon, a bot's its face or robot icon, and a bare one reads as its title. Hovering a
session's shows its card, with who runs it, what it's doing and its worktree; a click shows the
session here, with the way back, ⌘-click opens it where it runs, and a right-click has its menu.
A click on a todo's shows the todo, a schedule's shows it in Schedules, and a bot's shows its
session or panel. A session's key, a todo's or schedule's id, or a bot's handle (`bot:<slug>`)
written as code is a link the same way, and so is the sender named over a message another session
sent or the schedule named on a schedule run's card. A link to an archived session hydrates it on
demand, so it still renders with its title, status, hover card and open action (opening it in the
main window from the Waiting window too). A link only shows what it names, and one that
names nothing Codealong lists or finds in the archive is its words.
On macOS a click on one outside Codealong opens it here too: in a terminal that opens links
(Claude Code's replies carry them under their words), a note or a chat, the main window comes
forward on the session, todo, schedule or bot it names, and says so when there's none. Not yet on Linux.
What Codex's app draws in a reply is drawn here too, near enough. A writing block, a finished piece
of writing such as an email, a message to paste elsewhere or a document, is a card named for its
kind, with Copy, which copies the writing without the lines around it. An email shows its recipients
and subject over it, and when Codex offers versions (Friendly, Direct) you pick one at the top. A
code comment is a card with the file and lines it's about. A file Codex cites shows its name and
folder, and opens on a click as a file sent you does. A follow-up it offers is a button that puts its prompt in the session's box, after what's
there, to send or change. What Codex did that its app shows as a line of its own is a quiet line
too: its steps in git as one row (Staged · Committed · Pushed `branch` · Opened `repo#12`, the
PR's link showing the PR in Codealong, the folder in its tooltip), an automation run's inbox item
by its title over its summary, a chat it started as a link to that chat, what it did in the
browser by its title, and a run it archived. One Codex writes that Codealong doesn't know yet
shows by its name, with its title or summary under it. Where it answers a passage you annotated it
leaves a small mark, "Annotation 1".
A review an agent wrote for Codealong (*Agent reviews*) is a card in the reviewer's conversation, not
the block of JSON it's written in: its verdict (Approve, Comment, Request changes) and how many
comments it has along the top, then each comment under the file and line it's about, with its first
sentence in bold. The file opens at the line on a click, for a session on this machine and while
the file is there. ⌘F finds its words as they show. A block that doesn't read as comments shows as
it was written, and so does a review quoted in a prompt.
A card the pointer brings up (a PR's, a session's helpers) goes away on a key, which still does
what it does, but not on ⌘, ⇧, ⌥ or ⌃ alone, nor on ⌘C, which copies what you selected on it, nor
on keys typed into a field on it. Once you press something on it, it stays up as the pointer
leaves, until you press elsewhere or a key, and a dialog opened from it (a merge's commit) keeps
it up under the dialog until the dialog has gone.

#### Finished turns

*Settings › Appearance › Tool calls in conversations, or `tools` under `[appearance]`; Folded by default*

Once a turn has ended, its conversation folds the tool calls and the updates the agent wrote
between them into one line above its final reply, saying how long it worked, what it did and how
many of its calls failed (*Worked for 4m · Edited 3 files, ran 6 commands and 2 other actions ·
1 failed*); a click opens it and another folds it again. The turn under way stays open, and so does
one that ended without a reply; an error that ended a turn (Claude Code's API errors) is drawn as
one, under the agent's last words; a question asked of you, an artifact published and a file sent stay
in view in any turn.

In an open turn, what the agent did goes right under what it said it was doing, as one line of
steps: each command by what the agent said it's for (*Find the files behind the picker · Read
AgentMenu.tsx, Picker.tsx and 4 more · Run the tests*), with how many failed and how many there
were at its end. A click lists them, each with its command beside what it was for, or in its place
what went wrong and the code it exited with, and each opens to its input and output. Claude Code
has its agents say what a command is for; Codex doesn't, so a run of its commands says how many it
ran (*Ran 16 commands*), and each is its command, from past the setup it starts with (`cd … &&`,
`NAME=…;`). A failed call is on a line of its own until the agent goes on from it. Compact shows
every turn open this way. In all but Detailed, a last call left
without its result when its turn ended on a question for you stays out of its run's line too, on a
line of its own saying No result. Detailed shows each call on its own line, said the same way,
folding runs of three or more with the latest in view. Zen shows only your prompts and each turn's
final reply, with approvals, questions, errors, artifacts and sent files. ⌘F finds what's folded or
hidden and opens it while it matches. The notch, the peek, a kept session and the waiting window
follow the setting too.

While you're at the end, what comes in slides up from below, a message you send among it, which comes to full once
the session's record has it, in the same place. Scrolled up, nothing moves (nor slides with macOS's Reduce motion on).
A conversation you come back to is there at once, as this window last showed it, and what's new
since comes in after it: a window keeps the last eight it showed, but none a teammate shares.

#### Replies as they're written

A session's record has a reply only once the agent has written all of it, so the panel would show
it only then. A session Codealong runs shows its reply as it's written, under "Writing", until its
record has it. A reply stays where it is while the panel reads the record's copy, as the next one
begins or the turn ends, so it doesn't go and come back. (Your messages and the agent's say only when they were: your bubble says it's
yours, and the header names the account; Codealong's and another session's say who sent them.) With Settings › Agents › Show Claude Code replies as they're
written (`[sessions] live_replies`), so does a Claude Code session in any terminal or background
job: the Codealong plugin gets a `MessageDisplay` hook that hands Codealong each paragraph as the
terminal shows it. It also shows what the agent wrote with a question that waits on you, which
Claude Code often saves only once the question is answered; without the setting, that text shows
in its terminal, and in the conversation once the question is answered. The cost is in the terminal: with any such hook, Claude Code shows a
reply a paragraph at a time rather than a line at a time, so a paragraph's start shows there a
moment later, though the reply ends at the same time. It applies to sessions started after it's
turned on, since Claude Code reads hooks as a session starts, and Codealong updates the plugin in
every Claude Code account that has its copy when you change it.

#### While it works

While a session's agent works, the end of its conversation says so, wherever the conversation
shows: a small gray square tumbling, top over bottom and then side to side, and how long it has
worked on what you last asked; in a session Codealong runs, the call it's running before its record
has it shows on that line too (*Running* and the tool), so the conversation doesn't jump. A session gone silent mid-turn has no line: its header says how long it's been silent. One whose
turn is over but that waits on a command it left running in the background (a CI watch or a
Claude Code Monitor, say), in a terminal, in the Claude app or started from Codealong, says so in
the line's place, with the clock the list draws for it: Waiting on and the command, all of it on
hover. It isn't your turn until the command ends and the agent has had its say about it. The same
goes for a Claude Code session whose turn ended with agents or a workflow it started still running
in the background: Waiting on a background agent and what it's for, or Waiting on and how many,
each one's errand on hover, timed from the turn's end, with no Stop (there's no turn to stop) and a
box that starts a new turn rather than sending into one. Unless its last reply asks you something
(see *Decision models*), in which case it's *Needs you* until you've seen it, while the agents carry on.

Now and then, in the main window, a tip on using Codealong sits quietly on the line's right
(*Tips*): beside the time when all of it fits there on one line, else under it on the right: only
once a turn has gone on 20 seconds, and no more than one every 20 minutes, wherever the last
showed. A turn keeps the tip it got until it ends, when you look at another session and come back,
in another window, and while other turns get theirs.

#### Moving through a conversation

⌘⇧↑ and ⌘⇧↓ bring your previous or next prompt to the top, from the box too (⌘↑ and ⌘↓ as well while
the cursor isn't in a text box), reading further back as they go; the prompt behind what you're
reading stays pinned across the top once it has scrolled off, two lines of it and more on hover, even
when a long turn put it pages back (they're read then, and kept for scrolling up), and a click
brings it up.

#### Find

⌘F finds words in it as in the rest of the window (*Find in the window*), wherever it shows, and
further back than it's laid out: the count takes in the whole conversation (the pages further back
are read for it), going back past its first match laid out (⇧⏎, ⇧⌘G) lays out the earlier pages
up to the next, and a run of tool calls, or a finished turn's fold, opens to show a call it finds. It finds what shows:
prompts, replies and the calls' lines, and a call's input and output once you've opened it, not
the times and buttons around them. A session that a search found by what was said in it, in the
list's find or the quick panel, opens with the find already on the words it found (the words as
you typed them when the line it was found by has them together, else the longest of them that
line has), at the nearest match in its conversation, the keyboard staying where it was.

#### Copy and Run

A right-click on a message has Copy message, which copies it as it was written, Markdown and all,
and Copy for what you'd selected in it; in the peek, the notch, the waiting window and a kept
session, the session's own menu follows. Code blocks have Copy on hover, and a shell block in a
reply (`bash`, `sh`, `zsh`…), in a pending question, plan, or bot-ask card, or in a command the
agent ran has Run beside it: that runs the commands
without their comments in a terminal under the session, or a new tab of your terminal app, where
the session works or where the command ran, as `!` in the session's box does (*Replying*), and once they end the session is told the folder they ran in and what they
printed, whatever its harness: an agent that writes a command for you to run wants what it prints
(a sign-in, a script it can't run itself). If a command finishes while a non-hosted session still
waits at an open question, plan, or approval prompt, Codealong holds what it printed until you
answer the prompt and then sends it. Tool-call approval inputs (where Allow runs the command),
unapproved or held peer messages, and side conversations (which the session never sees) keep Copy
alone. In Codealong's own terminal, Run after Run, and `!` after
`!`, go to one shell of the session's, a tab in its drawer, so a `cd` or a variable set in one step
holds in the next: Run's tooltip names the folder that shell is in, and ⌥-click runs it in a new tab
in the session's worktree instead (a command the agent ran in another folder gets a new tab there).
In an external terminal
app they run as a command in your terminal does (*Commands in your terminal*): in a fresh login
shell, the tab closing by itself a while after they end unless you press Return there for a shell.
For Run and `!`, including from the phone, Codealong sets `PAGER`, `PSQL_PAGER`, `GIT_PAGER` and
`GH_PAGER` to `cat` after the shell reads your startup files. That lets a long query or diff
print through without waiting for a key after every screen. You can still ask for a pager
(`git diff | less`) or set one in a block. A shell already open keeps its settings, as do
ordinary terminals and commands an agent asks to run.
A block with no language counts as shell when each of its lines
starts with a command on your PATH (`git`, `npm`, `cd`…) or a script by its path from where it runs
with arguments after it (`../scripts/deploy.mjs plan`, or `scripts/deploy.mjs plan` when the name
is a script's or a program's in a `bin` folder), or when it's led by `!` as Claude Code's
agents write one, so output, a path or a config file keeps Copy alone. A command you ran with `!`
in Claude Code's own terminal shows as yours with its output, and Run runs it again the same way.

#### Replying

A message that starts with `!` is a command rather than words, for any harness: ⏎ runs it in a
terminal under the session, or a new tab of your terminal app (Settings › General › Terminals for a
session), in the folder the session works in, as you (*Commands in your terminal*), and once it ends
the session gets a message from you with the command, how it ended and the last of what it printed,
rendered in the conversation as a ran command (`! command`, with its output under it and marked when
it failed), a bot's conversation as well as a session's, so its agent reads it as Claude Code's own `!` has it read what a command printed. It runs whatever
the session is doing, as it doesn't reach the session until it ends. ⌥⏎ (or ⌥-click on the button)
hands it to the session's harness instead, to run in the session's own shell as its own `!` does:
typed into a Claude Code or Codex terminal or a Claude Code background job's box, or run by
OpenCode's service. There the command and what it printed show in the conversation as yours; Claude
Code's agent takes a turn on them, while Codex and OpenCode start none. Elsewhere (a session
Codealong runs, a Claude app, Codex app, Cursor or Antigravity session, one that isn't running, one
that waits on you) ⌥⏎ says it can't. What the box says (*What the box says*) says what ⏎ does, and
⌥⏎ where the harness takes it, as you type it, and its button shows a terminal. A session on another
Mac that takes runs from here runs `!` on that Mac on ⏎ (with remote control on there); an older
device takes a `!` as a message, going only the ways ⌥⏎ would. A message that opens with an image
isn't a command, its `!` being the image's.

The box at the bottom sends it a message where it runs, as the waiting window does. Attach
screenshots and other files with the + at the left of its foot, or paste or drop them into it, and
the agent gets their paths, on whichever machine the session runs (*Your other devices*). The
windows that float over other apps (the notch, the peek, a session kept on the desktop) have no +,
since choosing a file there would take the keyboard from them and close most of them: paste or drop
there. The quick panel has one (*Files in the prompt*). What you'd written to a session and
not sent stays with that session until you send it, in every window (the panel, the floating bar's
peek, the waiting window) and across restarts. A session whose last reply asks you something (Jev's
read) takes your answer there like any message. A Claude Code turn stopped before any reply takes
its prompt back, so the agent never sees it: the panel shows that prompt faint, marked "Taken back",
and puts it back in the box, as Claude Code does in its own. The next message Codealong types into
that terminal clears Claude Code's copy first (not in Terminal, which can't press a single key).
A message you send shows faint at the end of the conversation, Sending… and then Sent, until the
session's record has it. So do your answers to its questions, what you write with a No, the
question you ask with `/side` and the prompt a new session was started with. Its session shows as working in every window from the moment you send it
until the board shows the turn it started, or where that turn went since, so its row doesn't go
back to *Needs you* while the record has your message and the board doesn't yet. One its harness holds until the turn that's running ends says Queued until
this turn ends for as long as it waits, and once it has waited a minute, how long too (Queued 6m, until
this turn ends), counting on as it waits, so a message held for hours doesn't look as fresh as one
held a moment: Antigravity's command line queues what's typed while it works
(its `Queued Messages` setting, Queue by default), and its record has the message only once the turn
is over. A session Codealong runs itself (In Codealong, whatever its agent) holds what's sent while a turn
runs in Codealong: each message waits at the end of the conversation, after the turn, saying Queued
until this turn ends, with Edit and Remove, and goes once the turn ends (after a model or effort
you picked meanwhile takes effect), a turn each. They're kept across restarts and updates. Yours go
ahead of Codealong's own messages and other agents', in the order you sent them; a newer automatic
review of a PR takes the place of an older one still waiting, and Codealong's messages waiting one
after another go in one turn together, each still its own line to edit or remove. In a Claude Code, Codex or Antigravity session it runs, each has Send now (the bolt) too, which puts just that one into the
running turn and leaves the rest waiting; an OpenCode session's wait for the turn to end.
There, a long turn doesn't keep Codealong's messages and other agents' from its agent until it ends:
once one of them has waited five minutes and the turn is still running, all of theirs that wait go
into it, oldest first, each as Send now would put it in, and the next that comes waits its own five
minutes. A newer review or helper's news that takes an older one's place takes its wait too, so news
that keeps coming more often than that still goes in. Yours wait for the turn's end however long it runs, since you queued them and can send
them now yourself. None goes while the session waits on you to allow a call or answer a question,
nor once you've picked a model or effort for after the turn (they go after it, at the turn's end).
One its agent won't take into the turn (Codex takes none into a turn that compacts or reviews)
keeps its place in the queue, behind yours, and the rest wait with it for the turn's end.
In a Claude Code or Codex session it runs, denying a call the agent asks to make sends yours into the turn
too, in the order you sent them, since the agent carries on with that turn and would otherwise try
something else with them unread; Codealong's and other agents' wait on as before. When it waits
on you for another call too, they go once you've answered that, and after a model or effort you picked
meanwhile they wait for the turn to end. Denying a plan or declining its questions sends none.
A Claude Code session whose turn has ended, leaving agents it started running in the background,
takes what you send at once, as it would in a terminal, though its agent keeps that turn open until
they end, and messages that waited for that turn go in the same way, one at a time, each after the
reply to the last. A Stop ends only the session's turn: agents it started in the background go on
(to stop one, ask the session, or close it). When the turn is stopped, or ends on an error (a refusal, the token limit), nothing that waited is
sent: your messages go back into the session's box, after what's written there, the next time it
shows, and Codealong's own are dropped. Another agent's are dropped too, as is one on its way into
the turn as it's stopped or fails (by Send now, or after waiting five minutes), and what waited for
a turn that didn't go on once Codealong restarted; Codealong tells the session that sent them, as
its own message: which session they were for, that its turn was stopped, ended on an error or ended
as Codealong restarted before it took them in (or refused one sent into it with Send now, as
Antigravity's can), how each began, and to send them again if they still
matter, all of them in one message (held while that session waits on you to answer a prompt, as
other messages to it are). Only a sender still running on this Mac is told: one that has stopped,
or that Codealong ran and has put away, isn't started again for it, and one on another device isn't
reached from here. Nor is one told of a message that may have gone in (its answer never came), or
of a queue Codealong's server finds in its records as it starts after a crash. A side
conversation's have nobody to tell. The Codex app's queue (when Codex is set to queue follow-ups) shows whole at the end of the
thread, after the turn that's running, whoever queued it: from Codealong, from the Codex app's own
box, or from another device, and still there after Codealong restarts. While the turn could take it
sooner, each queued message has Send now (the bolt) beside Queued until this turn ends, as Steer beside one in
the Codex app: it goes into the turn that's running and out of the queue, and shows as Sent until
the turn takes it in at its next step; one Codex didn't take stays queued, with why under it.
Claude Code holds a message sent while its turn runs until the step it's on ends (a long command
included), and lists it the same way, from Codealong, its own terminal or another device, saying
Queued until its current step ends (images attached to it show in place while it's held). Send now there is Claude Code's own send-now key, the one its
terminal offers under what it holds (Ctrl+X Ctrl+S), pressed in its Ghostty, iTerm2, Rex, Codealong or tmux tab or
through the background service for a background job: Claude Code goes on with everything it holds at
once. A command it's running moves to the background and keeps running, and a reply it's writing
stops where it is. (Older versions of Claude Code cut the command short instead, as Escape would.)
⌃⏎ in the reply box with nothing written is Send now on every message of yours that's queued,
oldest first, wherever they have the bolt; with nothing queued it does nothing. If one doesn't go,
it and those after it stay queued, and the box says why. What Codealong or another session has
queued there is left to its own Send now, except in Claude Code, which takes in all it holds.
Beside Send now, Remove (the trash) takes a queued message out so it's never sent, and it leaves the
conversation at once. In the Codex app it's the trash beside the message there. Claude Code gives
back everything it holds at once (↑ in its terminal), so Codealong presses ↑ there or through the
background service, empties the box without stopping the turn, and types the others back in after
it, in their order; they stay queued and stay yours. A draft typed into that terminal's box and not
sent goes with them. When one of the others holds a long paste or an image, which can't be typed
back in, Remove says to take it out in the terminal instead, and touches nothing. One that couldn't
be taken out comes back, with why under it.
Between them, Edit (the pencil) takes a queued message out as Remove does and puts its words in the
box below, after anything written there, with whatever it was sent with. It comes out as you start,
since the turn could take it in before you'd finished: it can't go while you change it, and if the
turn ends meanwhile it just waits in the box. Send it from there and it goes as any message does,
queued after what's still held if the turn is running (in a session Codealong runs, after your
other messages but ahead of Codealong's and other agents', above). One the turn took first stays
sent, with
Put in the box to write it again. A message with a paste or an image you sent from somewhere else
can't be edited here, since Codealong has only their names: its pencil is faint, and the terminal or
the Codex app has it. The pencil is faint too while a side conversation has the box.
One the session shows no sign of having taken, once it's been quiet a while, says Not in the
session yet, with Open to check. One that may have gone in without Codealong being able to tell (its
terminal didn't confirm the typing, say) counts as sent rather than going back in the box, where it
would invite sending it twice: the box says where to look, and the session's record says whether it
went in.

At the left of the box's foot, under where you write, are the mode a running session is in and
where it runs (Ghostty, Background, the Codex app, Codealong), or for one that isn't running where
a send goes on with it. Where its account offers more than one place, that's a chip whose menu
lists them: a pick moves a running session there (*Run in another place*), and sends one that isn't
running on there (*Sessions that aren't running*). At the right are a small pie for its context
window, for a session on another Mac that Mac's badge (its colored square and name), one chip that
says its account (its harness on hover), the model it's on and its effort, and the send button. The mode
is how much it does without asking you, in its harness's own words, with what
that means on hover (and in the header's Details): Claude Code's Manual, Plan, Accept edits, Auto,
Don't Ask or Bypass (a terminal session's from its transcript, where a switch shows
from its next prompt; the Claude app's from the app's record); Codex's Read Only, Ask for approval,
Approve for me (its reviewer agent answers for you) or Full Access, and Plan, from its latest
turn or, as soon as one is picked in its terminal's `/permissions`, from that pick; OpenCode's agent (Build, Plan or one of yours); Cursor's Ask or Plan, and in its other modes
its auto-run setting (Run Everything, Auto-review, Allowlist, Ask Every Time), the chat's own or
the app's; Antigravity's agent mode (Accept edits, Auto or Plan), which its command line's own log
says while one has the conversation open, and in the default one its tool permission (Request
review, Strict, Proceed in sandbox, Always proceed, which `--dangerously-skip-permissions` also
gives); for a conversation nothing has open, the permissions its latest turn ran with. A session
Codealong runs itself starts in the mode its account's settings give new sessions (Claude Code's
`permissions.defaultMode` in the account's `settings.json`: without one, a new hosted Claude Code
session starts in Auto where Auto mode is offered and Manual otherwise; Antigravity's `agentMode`
in its command line's `~/.gemini/antigravity-cli/settings.json`, which `agy acp` itself passes over,
so Codealong switches each session to it as it starts and again whenever it's picked up with no
other mode picked for it; `agy` 1.5.16 deletes that setting as it starts a print run or `agy models`, Codealong's usage reads among them, and
Codealong puts it back after each run of its own), and its mode is a
menu of the modes its agent offers (Claude Code's Manual, Accept edits, Plan, Auto and Bypass; Antigravity's Default — named by its `toolPermission` setting, such as Always proceed, Strict, Proceed in sandbox or Request review — Accept edits, Auto and Plan); ⇧⇥ in its box steps to the next, as in Claude
Code's terminal. Either switches that session alone, mid-turn too and while it waits on you: what it
asks from then on goes by the new mode, and what it asks now still waits for your answer (in
Antigravity `agy acp`, switching to Auto mid-turn takes effect for commands on the next turn, and
`agy acp` ignores Auto altogether while `toolPermission` is `always-proceed` or `strict` — Codealong
notes both when you pick it). The session keeps the mode it was last switched to however it's picked
up again: after Codealong closed it while it sat idle, or its agent or the server restarted. A
Claude Code session prompted since in a terminal goes on in the mode it had there. One that can't be
put back in its mode, and would skip your permission prompts instead, sends nothing until you pick
another; a bot set to ask before it changes anything asks, whatever its session was in. One whose
agent Codealong has let go of, as it does Codex's after 15 idle minutes, still says the mode it will
go on in and has the same menu, of the modes its account's agent offered the last session it opened
(kept in `hosted-modes.json`; before it has opened one, the modes its harness's are known to offer):
a pick has its agent pick it up again in that mode. Not an archived one.

A session that isn't running, and that a message resumes (*Sessions that aren't running*), has the
menu too, on this machine or another of yours: the modes it can go on in where the chip beside it
says, the one it will go on in checked. That one isn't always the one it last ran in: Claude Code
goes on in your account's default mode in a terminal or the background, unless the session was in
Plan, or the account's own command names a mode (`--permission-mode`), which wins over both, and in
the mode of its last prompt in Codealong; Codex in a terminal goes on with the
permissions it last had, and in Codealong in Auto review; Antigravity in its settings' agent mode. A pick
changes nothing until you send: the message goes with it, and the session goes on in that mode.
An app picks its own, as do OpenCode and Cursor, and an account whose own command sets its
permissions (`--dangerously-skip-permissions`, `--yolo`) has no menu in a terminal. A machine on an
older Codealong offers none until it's updated.

Inside the mode dropdown, every session Codealong runs itself (except a bot set to ask before it
changes anything) also has a **Dangerously accept all** switch at the bottom — and standard hosted
tool-call approval cards offer an **Accept all** button beside Deny and Allow (when a hosted session
has no mode dropdown, such as an archived one, the toggle appears in the footer directly). Turning it
on has Codealong answer tool-call permission prompts (`allow_once`) automatically on your behalf for
that session, without changing the harness's own mode, and answers any waiting tool-call prompts
right away; the mode chip turns into a red pill showing **Accepting all** (and it shows as a badge
in Details and while its device is away). Plans, interactive questions, MCP sign-in links, and
Codealong's own gates still ask for your answer. The setting persists across restarts and server
handovers, works across linked Macs, can only be toggled from Codealong's windows (never from the
CLI or an agent), and counts as skipping permission prompts for permission-escalation checks.

A Claude Code or Antigravity session running in Ghostty, iTerm2, Rex, Codealong or tmux, and a
Claude Code background job, has the same menu, of the modes its terminal steps through with
Shift+Tab, in that order, and ⇧⇥ in its box steps to the next: Codealong presses Shift+Tab in its
tab (a background job's through its account's background service, as `claude attach` would type
it), as often as it takes to reach the mode you picked, mid-turn too, but not while it waits on you, where Shift+Tab would go to what it asks. Antigravity
steps through Default (named by its tool permission), Accept edits, Auto and Plan, and its log says
each switch as it takes it, so the chip says the mode it's in. Claude Code steps through Manual,
Accept edits and Plan, then Bypass where the session started bypassing permissions (or was let to,
`--allow-dangerously-skip-permissions`; a background job by the arguments it was started with),
then Auto unless its settings or Anthropic's flag turn
Auto off, and writes the mode it's in only with your next message: until then the chip says, in
italics, the mode Codealong expects by that order, which can be wrong if you switched it in the
terminal too, or where a model doesn't take Auto. A Codex session running in Ghostty, iTerm2, Rex or
tmux has the same menu, of what its terminal's `/permissions` lists (Ask for approval, Approve for
me, Full Access and Read Only, without Approve for me where config.toml turns its
`guardian_approval` feature off), and ⇧⇥ in its box steps to the next: Codealong types
`/permissions` in its tab and presses the number of the mode you picked, and the chip says the
mode once Codex has written the pick, which it does at once, in Plan too, which the pick leaves
it in. A number pressed in a list numbered otherwise would pick another mode (2 is Full Access
where Approve for me isn't listed), so the menu is there only where Codealong can tell what the
terminal UI read as it started: the account's config.toml as Codealong has known it since before
then (one missing as Codealong started vouches only for those started after), and no
`.codex/config.toml` in the folder it read config for or any above it, nor
`/etc/codex/config.toml`, that names a profile or that feature or changed after it started.
That folder is the one its rollout says it runs in, which Codex writes as a resume starts (a
resume can pick the thread's own folder) and with a new session's first turn. One
started with a profile or the feature on its command line (`-p strict`, `--disable
guardian_approval`), or on an account with managed requirements, which can take modes out of the
list, is switched in its terminal. Should Codex write a mode you didn't pick even so, Codealong
puts it back to Ask for approval at once, the list's first, unless a step has started meanwhile,
and says so. Not while a step of its turn waits
for its result, since Codex asks its approvals in a list whose letters are choices (`p` allows the
command from then on), so the keys could answer one. Codealong can't see Codex's box, so something
you'd typed there yourself and not sent goes ahead of `/permissions`, and Return sends the two as a
message. Terminal can't press a key alone, so a session
there, and any other, has its mode changed where it runs: Codealong only says it. The pie says how full the context window is,
as its latest call left
it, counted as its harness counts it for its own meter: Claude Code's input,
cache reads and cache writes against the model's window (a million tokens for the 1M models),
Codex's tokens against the window its rollout names, OpenCode's last message. It turns amber past
80% and red past 95%, when the agent is about to compact or run out of room; where the window
isn't known (a model newer than the list that comes with Codealong) it shows the tokens, until
`context` under the model's `[prices]` in config.toml gives it (see *What sessions used and
cost*). Hovering it shows the tokens of the window, the model, and what the
session has cost so far at API prices (see *What sessions used and cost*). Cursor and Antigravity
don't say, so their sessions have none.

#### Approvals and questions

When an MCP tool asks to run code in a session Codealong runs, the approval card shows the
agent’s description, the tool name and the exact code. **Show JSON** reveals the full request
and **Show code** switches back. You can copy either view. If the request has no description
or carries arguments beyond the title, code and optional timeout, the card shows it in full.

When a session waits on you to allow a tool call, the call shows just above the box, in a tinted
card as wide as it, with Allow (⌘⏎) and Deny (⌘⌫, with nothing written in the box, and the
session stays shown so you can say what to do
instead): a session Codealong runs is answered through its agent (an Antigravity one in its Default
mode, with Always proceed as its tool permission, is let through what it asks as `agy`'s terminal
would, a repo's hook that asks among them, except a plan or a question), and calls it asks about together
(Claude Code reading several files at once) show one after another; OpenCode's are answered through its service, Claude Code's through the Codealong plugin's
`PermissionRequest` hook when the account has the plugin (wherever the session runs: any terminal,
the Claude app), with Always too where Claude Code offers to allow calls like it from now on (its
button says what that adds), and otherwise by a keypress in its Ghostty, iTerm2, Rex, Codealong or tmux tab, only
while its own record says the prompt is up for that call. A Codex session's approval comes the
moment Codex asks it, through a hook Codealong puts in the account with its skill (Settings ›
Agents): the command or the edit, with the reason the agent gave, and in its Ghostty, iTerm2, Rex,
Codealong or tmux tab Allow presses `y` (Yes, proceed) and Deny presses Escape (No, and tell Codex what to do
differently, which stops its turn); its other choices, for that command from now on or for the
session, are left to its terminal, as are a tool's of an MCP server and a request for more
permissions, which Codex asks in prompts of their own, and the Codex app's, which it asks in its
own window, and any in a turn that has asked more than once without the others answered from
here (its terminal shows one at a time, a script can ask for two at once, and which is up can't
be read), while Codex's keys may be set up its own way (`tui.keymap` in its config, or on its
command line), or where another `PermissionRequest` hook runs there too, which keeps Codex's
prompt back until it's done. In a Rex, tmux or Codealong tab, whose screen Codealong reads, those
are answered here too: where the hook hands over nothing Codealong can answer (a turn that asked
more than once, an MCP tool's prompt or a request for more permissions, keys set up Codex's own
way, a session started without the hook, or a call Approve for me's reviewer passed to you),
Codealong reads the approval off the screen while the turn runs and offers Allow (Codex's "Yes,
proceed"), Always where Codex offers "Yes, and don't ask again", and Deny ("No, and tell Codex what
to do differently", else Escape), answering with the arrow keys and Return once the screen shows
the cursor on your pick, then checking the prompt went. A request to reach a host, which a command that's running
already makes, reads "Let `npm install` reach registry.npmjs.org", and Allow lets it, this once. While the session's mode is Approve for
me, Codex's reviewer agent answers instead, and the session isn't waiting on you. One allowed in
its terminal can still show as waiting for the few seconds Codex takes to hand the command's
output back; Allow then finds the command running and presses nothing. Codex reads hooks as a session
starts, so one already running has none until it starts again, and for those, and an account
without the hook, a call Codex has left without its result for minutes is taken as an approval
it waits on ("Waiting for approval?"). An Antigravity command line conversation
in a terminal is answered the same way, by a keypress there while its database says the call
waits: Allow is its prompt's first choice (run the command, read the file) and Deny cancels the
prompt, which ends its turn; its other choices (always, for the conversation or in its settings)
are left to its terminal, since they're numbered differently from one prompt to another. A Cursor
command line chat (`cursor-agent`) writes nothing down while its prompt is up, so Codealong reads
the prompt off its Rex, Codealong or tmux tab once the chat has been quiet at work for a few
seconds, every ten seconds or so: it shows *Needs approval* with what it asks about (a command, a
web search or fetch, a file) and auto-review's reason. Allow presses `y` (run it once), Always
presses Tab where the prompt offers to add the call to Cursor's allowlist (its button says what
that adds), and Deny skips it: the agent is told it was rejected and its turn goes on, with your
words as what to do instead where you wrote some for a command. In Ghostty, iTerm2 and Terminal,
whose text Codealong doesn't read, such a chat shows as working all the while.
The Claude app asks some approvals itself, inside a call Claude Code is still making: its built-in
browser's, before it opens a site or reads one on a private network, and computer use's. Codealong
reads them from the app's log, so the session shows *Needs approval* with what the app asks (the
browser's tool and the site), not *Stuck*, and Open in Claude app takes you there to answer it.

Aside Browser's sessions ask in Aside: what its guard holds for you to allow shows as *Needs
approval* and a question its agent asks as *Asks you*, each with what it asks, and **Answer in
Aside** takes you to the session's tab there to answer it.
Questions a Claude Code session asks you
(its `AskUserQuestion`) show the same way through the plugin, one at a time under a strip of their
headers, each with its choices listed as Claude Code lists them, what each says about itself under it,
and a box for your own answer, and Answer sends your picks. A question's words show as a reply's do:
its paragraphs and lists, bold and code, and links that open, PR links among them; its first
paragraph is bold and the rest plain. What a choice says about itself keeps its bold and code, but
not its links, since a click there picks the choice. A choice that comes with a preview (a mockup, a
draft's words, a snippet) has it under the choice, in monospace as written, where you can select
its words or open a link in it without picking the choice. Once you've answered, the conversation
shows only the preview of the choice you picked, and your answers, a message of yours, show a
question without a header by its words drawn the same way. Where a question is said on one line (the
call that asked it, a bot's Asked you, the minimized box), it keeps its bold and code, its links
only as their words. In a card too short for all of it (the
peek under a tall header, say), the conversation gives up its room first, then the question and its
choices scroll together while your own answer's box and the buttons stay in view. Drag the box's top
edge up to read more of a long question at once: the box grows over the conversation, then over
messages that wait for the turn to end, then over the header's lines under its title, and stops
once the question shows whole. Drag it down to give the conversation the room, and double-click the
edge to put it back. It stays as you left it as you go to another session and back, until the
session asks you something else. The arrow at the
end of the box's head minimizes it to that head, which says the question on one line, so you can
read the conversation above while you think about your answer; a click on the question, the arrow
again, or ⌘⏎ where ⌘⏎ answers (the waiting window) shows the box again with your picks as you left
them. It stays minimized as you go to another session and back, until the session asks you
again. While the box shows a call to allow or questions to answer, minimized or not, the
conversation leaves out that call's own line, which would only say it again just above the box
(where the box can't tell it's the same call, the line stays); once answered, it's a line like
any other. Your picks, your own words and the question you were on are kept until you answer: go to
another session and back, open the same session in the peek, the notch or the waiting window, or
restart Codealong, and the box has them as you left them, newer than an answer that didn't go.
Two windows showing it at once show the same picks. They're kept for that call, so when the
session asks again, even the same questions, the box starts empty.
Claude Code's own prompt stays up all the while, and
whichever answer comes first counts. A background job's questions show too when the plugin didn't
hand them over (the app restarted while they waited, say), from what its account's background
service records of them, and its row says it asks you: a single question is answered from here
through that service, as Claude Code's own list of agents answers it, and Decline stops its turn.
The service takes only the first of several answers, so several are answered from here once the
job's conversation has the question, with the keys a terminal's dialog is answered by (below) typed
into the job's terminal through the service, and where it runs until then. An answer to a single
question that starts with `/` or `!` is turned down there, since the job would run it as a command. Until
its conversation has the question (an Opus job writes it only once it's answered), that record
doesn't say whether a question takes several choices, so it's offered as one that takes one: to
give several, write them in your own answer ("Red, Blue"), which is how the job takes several
anyway. A session in a terminal whose questions the plugin didn't hand over shows them once its
conversation has the call (Claude Code often writes it only once they're answered, and until then
its row only says it waits on you). In its Ghostty, iTerm2, Rex, Codealong or tmux tab, Answer presses the
keys that give your picks there, typing your own words into its "Type something." box, and Decline
presses Escape, which stops its turn. Your own words for a question that takes several choices are
answered in its terminal, and so are questions whose choices come with previews (a mockup or code
beside each), which Claude Code shows in a dialog of its own. A choice you ticked there and pick here too ends up unticked, and the
conversation shows the answers it took. Each request the plugin hands over, and why one was let go
without an answer, is written to `~/Library/Logs/Codealong/asks.log` (on Linux,
`~/.local/state/codealong/asks.log`). An Antigravity command line conversation's questions (its
`ask_question`) show the same way while it runs in a Ghostty, iTerm2, Rex, Codealong or tmux tab: Answer presses
the keys there that give your picks, typing your own words into its Write-in box, and Decline
skips them all and stops its turn. A question with more than eight choices is answered in its
terminal. What you'd begun answering in its terminal is cleared first, except on the last
question, where a choice you ticked there and pick here too ends up unticked; the conversation
shows the answers it took. In a session Codealong runs, its agent's questions come to Codealong
itself and show in the same box: Claude Code's `AskUserQuestion`, Codex's `request_user_input`
(which Codex asks in its Plan mode) and Antigravity's `ask_question`, as do the forms an MCP server
asks for through the agent and Claude Code's offer to retry a refused prompt on its fallback model.
A form's fields are its questions, each asking for what it takes: a choice, several, yes or no, a
number (its box says which, and between what), an email address, words of your own, or a key or
password, hidden as you type it; a field that takes only its choices has no box for your own
answer. What a form says it's for shows above its questions, where it says more than they do. A
field the form can't go without keeps Answer back until it has an answer, and the button says
which; an answer a field doesn't take (a word for a number, say) is refused with why, and the box
keeps what you gave. Decline tells the agent you didn't answer, and it goes on; Stop calls the
form off. A link an MCP server asks a Codex session to open (a sign-in, or Codex's ChatGPT apps
asking you to reconnect one, such as "Reconnect Northwind on ChatGPT to restore access for this
request") shows what the server says of it and the link: **Open link** (⌘⏎) opens it in the
browser profile signed in to the session's account (its **Browser profile**, else your browser),
and once you've signed in there, **Continue** (⌘⏎) tells the agent, which tries again; **Open
again** opens it once more, and Deny declines. Other harnesses' links to open aren't shown here,
and a form with a field Codealong has no way to ask for is called off. In its Default mode Codex
asks without waiting on the answer: it goes on, ends its turn, or waits in it, and the session asks
you until a message of yours comes. In a session Codealong runs the same box answers those questions, in the
words Codex's own apps send, into the turn it's taking while it's still at it, else as your next
message; Decline answers each with nothing, which lets an agent waiting on you go on, and words
you write instead are your answer. Elsewhere they show for you to read, and are answered in
Codex's terminal or app. Your answers show in the conversation as yours, each under its question.
Another session's message that a Claude Code session holds for
you to allow (it skips permission prompts and the sender didn't say it does too: a Claude Code
session in Bypass, an Antigravity session that always proceeds and a Codex thread with full access
say so) shows the same way,
all of it when Codealong sent it (without the line its byline says to the agent, and with its sender
named as a link to that session), with Deliver and Deny, pressed in its Ghostty, iTerm2, Rex, Codealong or tmux tab
or typed into its background job; with several held, it opens where it runs, which shows them one at
a time. A dialog of Claude Code's own that it brings up between turns, as its offer to make auto
mode your default permission mode, shows the same way while it runs in a Rex, Codealong or tmux tab,
whose screen Codealong reads: its title and what it says, then its choices, and nothing to write.
Answer moves its cursor to your pick with the arrow keys and presses Return once its screen shows
the cursor there, and Cancel presses Escape, which closes it as its own cancel does. A panel that
offers more than a list of choices (`/model`'s, with its effort and More models), one in a
Ghostty, iTerm2 or Terminal tab, whose screen can't be read, and one in a background job say to
answer it where it runs. Others open where they run to be answered. The box stays meanwhile, keeping what you'd
written. Where the call can be answered here, sending what you wrote (⏎) denies it and tells the
agent that instead, as Claude Code's own "No, and tell Claude what to do differently" does, and the
panel shows your words as a message of yours; nothing is typed at a prompt that's up. Questions are
declined the same way, so you can write back in your own words rather than pick an answer: the
agent's turn goes on with what you wrote (an answer of your own to one question still goes in that
question's box, and Answer sends it). In a session run In Codealong, what you wrote goes as your own
answer to each of its questions, since its agent hears nothing from a decline but that you skipped
them; a form an MCP server asks is declined, and your words follow once its turn ends. Elsewhere Send
works again once the session isn't waiting (a session run In Codealong takes it at once, after its
current turn, while it waits on a call; denied with what you wrote, a Claude Code one takes it into
that turn). An answer that lets the session go on (Allow, Always, Deliver, your picks, or a deny
with words) shows it working in every window as you give it, before its agent has said it went on;
one that doesn't go brings the call back, saying why. After a plain Deny the session shows as its
agent has it once that's read: Claude Code ends the turn there, others carry on, as it does itself
in a session run In Codealong.

#### What the box says

What the box has to say goes in the box itself, on the line at its foot, between who the message
goes to and the buttons: how a message went (Sending…, then what Codealong did with it, or why it
didn't go, in red), what what you've typed will do (a `!` command, a `/` command or skill, the side
conversation), and, where the window is worked from the keyboard (Sessions, the notch, the waiting
window), the keys that aren't a chat box's usual ones (⌘⏎ send + next, ↑ for suggested replies, what
⏎ and ⌘⏎ do while it waits on you); ⌃⏎ send now is said on Send's tooltip instead. It stays on that one line: what doesn't fit is cut
short with an ellipsis, and resting the pointer on it shows all of it over the box. On the canvas,
in the floating bar's peek and in a session kept on the desktop the keys aren't said, as the
buttons' tooltips have them.

#### Stop and send now

The box's send button sits inside it, at its corner, and its placeholder says how a message gets
there: typed into its Ghostty, iTerm2, Terminal, Rex, Codealong or tmux tab, pasted into its background job, as a
message from Codealong, or through its app. While a turn runs that Codealong can stop, the button
stops it while the box is empty, and so do Escape twice in the box and ⌘. anywhere in the window, as
the placeholder says; it says Stopping until the turn has ended. One Escape never stops a turn, since
an Escape meant to leave the box (closing the peek, giving Sessions' list its keys back) used to cut
a running command short: while a turn runs, the first keeps the keyboard in the box, which says in
amber "Esc again stops its turn", and only a second within two seconds stops it. Typing in between
or leaving the box takes that back, and with no turn to stop, Escape leaves the box as it does
everywhere else. While a turn runs, ⏎ sends
as the session's own box would (Claude Code takes it in once its current step ends, the Codex app
into the turn, or queued to start once it ends when Codex is set to queue follow-ups, OpenCode
after the turn, Aside Browser once the step it's on ends, and a session Codealong runs once the
turn ends), and Send now (⌃⏎, as in Claude Code, which Send's tooltip says; the box has no button
of its own for it) sends it into the turn at once where the session can take it so: Claude Code's send now in its terminal or
background job, which moves a running command to the background so the agent reads it straight away,
a Claude Code, Codex or Antigravity session Codealong runs, and Codex's, OpenCode's and Aside Browser's
steer. A message already queued, which its harness or Codealong holds, has a Send now
of its own in the conversation (above), and ⌃⏎ with nothing in the box sends all of yours. A stuck session takes a message too, as its own terminal would:
one stuck mid-turn once the step it's stuck on ends, as its placeholder says (Send now there only
in a session Codealong runs), and one whose turn ended on a command left running, such as a sign-in, as its next prompt.

#### Working through what waits on you

To work through what waits on you, ⌘⏎ in the box sends and goes on to the next session listed that
waits on you (any moved to the top, that paged you, on urgent work or Loud first, then Needs you, then Your turn, each the longest wait
first, so one that comes back after you answered it waits behind the rest: *Move to top*; or the most
recent first, *What waits on you, and in what order*), or, while the session waits on a call that can be allowed
here, allows it and goes on; ⏎ sends and stays. **⌥⌘⏎** (or the caret beside Send, or `/done <prompt>`)
sends a final prompt and marks the session **Done** automatically once that turn finishes cleanly,
without flashing back into *Your turn* (and goes on to the next waiting session in queue windows):
if the turn hits an error, is cut short, asks you something, leaves next steps (`handoff`), reads
as unfinished or unpushed/uncommitted, leaves uncommitted or unpushed changes in an isolated
worktree, or can't close cleanly, it disarms and comes back to *Your turn* / *Needs you* with a
chip saying why. Mid-turn approvals and questions still reach *Needs you* and stay armed once you
answer them. While a turn is already running, the ▾ beside Done at the head of the panel, the session's right-click
menu, or bare `/done` arms *Done after this turn* without changing ⇧⌘E (which still stops and marks
done on a second press); clicking the *Done after turn* chip in the header cancels it. ⌘⏎ on an answer you typed to a session's questions
answers and goes on too. ⌘E (or the check at the top of the panel) marks a finished turn seen and
goes on, and the keys stay where they were, so ⌘E works down the list or from box to box; from a
session that doesn't wait on you (one that runs, say) it goes on as ⌘] does. Snoozing, closing or
archiving a session that waits on you goes on to the next as well, by its key, the head's button or
its menu, and pressing ⇧⌘E on a session that's already archived still goes on to the next that waits. ⌘] or ⌥⇧↓ skips to the next, ⌘[ or ⌥⇧↑ goes back to the one before, and a skipped one
comes round again after the rest. A message that doesn't go after ⌘⏎ went on is back in its
session's box, and that session comes round again: the head of the one you went on to says why,
rather than a toast over the box you're typing in. The window's toasts are a line in the usage bar
at the window's foot, over neither the list nor the panel. ⇧⌘F (or the button beside the check) expands the panel to the
whole window, the list and sidebar out of the way while you work through them, and stays so until
you press it again or show the sidebar (⌃⌘S, or its button beside the traffic lights); Escape in
the box then leaves the keys with the window.

The picture-in-picture button beside it **pops the session out** into a window of its own beside
Codealong's, or over the panel's side of it when there's no room beside it, with the keyboard in
its box: the same window the bar's peek keeps a session in (*Floating bar*), floating over your
other apps until you close it. Open in its own window in a session's menu does the same from any
list, the canvas or a board. The panel itself stays as it was, showing the session in both places;
while its window is open, the picture-in-picture button (and Show its window in its menu) brings
that window forward.

#### The head of the panel

The panel starts with one row, level with the head of the list beside it: the session's status, emblem
and name, on one line at the size every page's title is, then what's commonly done to a session, each
an icon that says its key: Seen (⌘E), Done (⇧⌘E), Snooze (⇧⌘H, which is Auto Snooze (*Snooze*,
below), its tooltip saying when; the ▾ beside it has ⌃⌘1 to ⌃⌘7: 15
minutes, 30 minutes, 1 hour, 3 hours, 5 PM, the next morning, the next week) and Archive (⌃⌘A); a ⋯
with the session's own menu, Close among it (⌃⌘W, which closes its terminal, or ends a
background job where the session is one; the conversation stays, to go on with later); and Next
(⌘]), with how many wait on you after this one, its tooltip saying which goes next. One that doesn't
apply to the session shown is dimmed in its place. For a PR's primary session, once the PR is ready
to merge, Merge and done (⇧⌘M) is the first of them. Double-click the name to rename it.

Beside the name goes how the last one went (*Release notes: sent*, or why a message didn't go), with
nothing under it moving for it, and cut short where the name needs the room, all of it under the
pointer (what the box has to say is in the box: *What the box says*). In a narrower
panel the icons' keys go, to their tooltips, and then the icons, what they do being in ⋯ and their
keys working as ever; the name is cut short last, all of it in its tooltip. Clicking a
session puts the cursor in its box; ⌥↑ ⌥↓ from there move along with the cursor in the next one's
box, the arrows on the list leave the keys with the list, and Escape in the box gives them back.

#### The head of every panel

Every panel beside a list starts the same way, with what it shows, what's commonly done to it, each
with its key where it has one, and Next (⌘]) at its end:

- a session's: Seen, Done, Snooze and Archive (above);
- a PR's: Snooze, Review with and GitHub; it's approved or commented on from the box at its foot
  (*Your review*), and merged from the line under its head (*Merging*);
- a todo's: Done (⇧⌘E), Snooze (⌃⌘1 to ⌃⌘7, out of what waits on you until then, its
  due date as it is), Due… and Start (⌘N). Its title is changed there: click it, and all of a long one
  shows;
- a worktree's: Terminal (⌘1), Editor (⌘2), GitHub (⌘O, for its PR) and New session (⌘N), the
  keys said where the worktree is the row selected; its Open in menu stays under its head;
- a schedule's: Edit and Run now, the switch after its name, which turns it on and off, and under its
  name when it runs next (*Next run in 2h*, *Next look in 5m* for a watch; *Paused*, *Finished* or *Runs
  when it's fired* where none is coming).

A session's, a PR's or a todo's card in the notch and the waiting window starts with the same head,
with Back (⌃-) before Next, and in the notch a × that puts the card away (Escape).

Next stays in the view you're in, so the selection moves down its list: in Sessions it goes through
the sessions that wait on you, in PRs through the PRs listed that wait on your review or on you to
merge them (in `[queue] order`), and in Todo
and Kanban through the todos listed that wait on you, the due ones (the most overdue first) and then
those ready to start, in your order (*What waits on you, and in what order*). ⌘] and ⌘[ (⌥⇧↓ ⌥⇧↑)
work there as in Sessions, a skipped one coming round again after the rest, and Done or Snooze on a
todo that waits goes on to the next, as on a session. From what doesn't wait (a worktree, a todo
with no due date) Next goes to the first that does. Once a view's own are through, Next offers the
next kind in your order that waits in another view, its tooltip saying so (*2 sessions in Sessions*), and goes there, on the first of them. On the canvas and in
Schedules there's no order to go through, and Next stays dimmed, saying so.

A panel shown in place of another's, a PR from a session's chip or a worktree from a todo's, has
the way back at the start of its head, so what's under it starts where
it always does.

### PRs

Every PR in the project's repos, with the worktree and sessions that worked on each: the ones that
made, edited or commented on it, or pushed to it (from their own records: Claude Code's
`gitOperation` results and its `pr-link` lines, Codex's commands and attached PRs, and the `gh pr
create` and `git push` commands an Antigravity session ran, its subagents' among them; a command's
output it only read, such as another session's, doesn't count), the ones on its
branch while it was open, any in the repo whose records show they pushed to its branch from a
branch of their own (`git push origin mine:theirs`), and any linked by hand (`codealong pr
link|unlink`). A PR from a fork your checkout has no remote for is from another branch than yours
of the same name, so sessions on yours aren't listed on it by their branch or their pushes, unless
a branch of the checkout is pushed to the fork by its address (`git push -u <url> <branch>`) or the
PR's latest commit is the one checked out in your worktree. One of them is the PR's primary session, listed first and tagged Primary on its card
and in its panel, whose tooltip says why it's the one:

- the one picked, under Primary session in the PR's menu or with `codealong pr nudge --session`;
- else the one that pushed to the PR's branch most while it was open (each session's count is in
  `codealong pr show`). The one that opened the PR (the first whose records mark it) counts as
  having pushed once at least, since its push may have left no record (a quiet `git push -q`, a
  harness that records none), and wins a tie: a session that pushes a fix or two to another's PR
  doesn't take it over, but one that goes on with the work does;
- else the one that started first;
- else, with every session that worked on it archived, and the one of them that did the most of
  it (as above) a helper, the session that started that helper, if you haven't archived that one
  too and didn't take it off the PR by hand (`codealong pr unlink`). An agent hands work to a
  helper, which opens the PR, reports and is marked done (`codealong session done`): the agent
  takes the PR over, listed on it under its own worktree, and is told of what happens on it. An
  automatic review (see *Automatic reviews*) is no such helper: it reads the PR rather than making
  it.

A primary session that did none of the PR's work itself (not on its branch, no pushes, nothing in
its records of it), one that took it over from a helper, or one picked (by hand, by a watch, which
picks the primary it starts on, or as the copy a primary was resumed as), is told of what happens
on the PR with a line saying another session did its work. The PR isn't its work: merging the PR
doesn't make it done or finished, its head has no Merge and done for it (the PR waits on you by
itself: *What waits on you, and in what order*), and Codealong's review of a PR of yours isn't
handed to it. While it is working, it still holds the PR out of Ready to merge and the merge queue
(Fixing).

A session you archived (marked done, say) stays listed on the PRs it worked on, so a merged PR
still says which session made it, where its records, its branch, its pushes or a link by hand tie
it to the PR; not where only its visit to the PR's worktree does, or its making it in its scratch
folder, since an archived session visits no worktree but its own. Its status glyph is an archive box (unless it's still at work,
waiting on you or failed, which shows instead) and its title is dimmed. It's never the PR's primary
session, even picked: the next one takes over, and with no other the PR has none, unless a helper's
goes to the session that started it, as above. Unarchived, it's the primary again where it was.

The sessions on your other machines that worked on a PR are listed on it too (see *Your other
devices*), after this machine's, each under its worktree there with that machine's badge, as
Codealong there lists them: each machine reads only its own sessions' records, so a PR opened from
one shows the session that opened it on the others this way. They're listed while that machine
tells the others of the PR, which it does while it's open and for a day after it's merged or
closed. The PR's primary session, and the one its nudges reach, is each machine's own: where this
machine has no primary of the PR (none of its sessions, or only an automatic review), its row and
panel tag the one another machine says is its primary there. That tag names the machine, which is
the one that nudges it, and whose PR menu picks another.

A teammate's sessions that worked on a PR are listed on it too, after yours, in **PRs** and its
panel, each with their name: the ones they share with the project's team, whoever **Sessions** lists.
A click shows one there, read only (*See a teammate’s sessions*). Their computer says which PRs each
worked on, as yours works it out for your own; one on a Codealong before 0.66 says only the PR
each worktree is on. None of theirs is the PR's primary session, nudged from here, or what puts a PR
in Fixing or Working, which are about your own agents.

An automatic review of the PR is never its primary session unless you pick it: it runs in the PR's
worktree on its branch, but it reads the work rather than doing it. A conversation moved to
another account goes on in its copy with the PRs it opened and the pushes it made before the move,
though Claude Code writes the copy only from the conversation's last compaction on.

Pushes are read from Claude Code's records (`gitOperation.push`), which name the branch but not
the repo, so only sessions in the PR's repo count.

A PR a session worked on (by its records, or linked by hand) in a repo whose PRs aren't read is
listed too, with that session: an upstream project's, a list's, a repo of yours with no checkout
here, or a project's repo checked out only on its default branch. It's in its project's repo where
one covers it, else under the project of the session it's for, by its repo's name alone. Such PRs
are read by their numbers, the 60 latest worked on or linked (an automatic review links its
session to the PR), and only while a session the board lists worked on them: at once when one is
new, then every ten minutes, or every minute while one's checks run. A PR of yours that another of
your machines owns for its review (see *Reviews of your own pull requests*), in a repo checked out
here only on its default branch, is read by its number too, ahead of the others, so this machine
lists it and can review it for that one. A repo whose checkouts went
back to its default branch keeps its PRs as its last read had them, and each read by its number
brings its own up to date there. Nudges reach their primary session as on any other PR.

Until the project's PRs have come from GitHub (each repo's first read, and the search for the PRs
that wait on your review), a view with none of them yet says it's reading them, with a tip, rather
than that there are none. When GitHub can't be asked (`gh` missing or signed out, a rate limit), it
says why instead.

Tabs at the head of the list, beside View, show Mine (the PRs you opened), Others (everyone
else's) or All, where it starts, each counting the PRs in it that need you; the list keeps the tab
you last picked, and a PR shown from elsewhere (a link, the queue, the history) that the tab doesn't list switches to its
own. Pinned PRs show in every tab. Sorted by status, as it starts, each tab leads with what you can
act on now, under what it needs of you: Review requested, the PRs
that wait on your review (one your review is back with too, once commits come after the agent's
review submitted for you, see `[reviews] submit`, once its author wrote after you did, see Author
replied, or once someone assigned you to it after your last review, see Assigned); Ready to merge,
your own that GitHub would merge now; and Needs work, your own whose checks fail, or that have
changes asked of them (until their reviewer is asked to look again), conflicts or an out-of-date
branch. Then Agent reviewing has the PRs that ask for your review while Codealong's agent reviews
them first (see `[reviews] auto`); each moves up to Review requested once its review is done.
Then the PRs an agent of yours is at work on, while one of their sessions, here or on another
machine, is working (as the Working filter counts them: one set aside for its side conversation
too, not one that only made or visited its worktree, nor an archived one): Fixing, the ones out
for review, where what an agent does is answer what came of it (changes asked for, comments,
failing checks, a conflict, a branch behind its base); and Working, the drafts, not ready for
review yet. They leave Ready to merge and Needs work while the agent works, since what those ask
of you waits on it; a review asked of you stays under Review requested. Codealong's own review of
a PR isn't an agent at work on it. The rest go under headings of the tab's own: in All, Mine,
Others and Snoozed; in Mine, Waiting on others (on a review, or checks still running), Drafts and Snoozed;
in Others, Snoozed and Not asking you. Grouped, the tab's headings give way to its groups, and a PR
that needs you is never folded away in one (see [Grouped by project, repo or
worktree](#grouped-by-project-repo-or-worktree)); Merged & closed stays at the end, grouped among
its own. Sorted by when they were opened, each heading's PRs are the newest first, and with no
groups all of them, snoozed ones too. Merged & closed is folded at the end
either way, each launch, until its heading's caret opens it. On one line, as it
starts, a row is the PR's number and title, then what stands in its way and whose move it is: one of
yours by what holds it up (1 check fails, Conflicts), who it waits on, or that no review is asked;
someone else's by its author, in grey since it isn't yours to fix, and that it waits on your
review where no heading says so. A question a teammate's agent asked you about it, or one the PR asks you itself (*What a PR asks you*), comes before either. Its icon says a failing check or
an approval; its panel has the checks, the labels and the diff. Any other heading's caret folds its PRs
(Pinned's too), and they stay folded across launches until it opens them, a search, or a PR of
theirs shown from elsewhere.

#### Deployed PRs

In a repo that records its deploys on GitHub (its Deployments: Vercel, Netlify and Render do, a
GitHub Actions job with an `environment:` does, and a deploy script can through the API), a merged
PR says how far it has gone toward production in place of Merged: Deploying while a deployment
that has it is on its way, Deploy failed when the latest one that has it failed, and Deployed once
one that has it went live, with when on hover. One that no deployment has yet stays Merged, and
its hover says it isn't deployed yet. Merged PR chips and pills stay purple across waiting,
deploying and deployed, with a check mark once deployed, going red only when a deploy failed.
Production is the environment named so: `production`,
`Production – web` as Vercel names a project's, `prod`, `prod-eu`. The latest fifty deployments
of the repo are read with its PRs, and while a deploy is on its way they're read as often as
running checks are (even if the repo's last feature worktree went once its PR merged). A deployment
has a PR when the commit the PR became on its default branch is
the one deployed or behind it, which git in the repo's checkout here says, so it goes by what was
last fetched there: while a newer deployment's commit isn't fetched yet, or when git's walk behind
a deployment fails, no stale deploy state is shown (it's checked again a minute later). A PR deployed
before the earliest deployment read says Deployed without when. A sign-in that may read a repo's PRs
but not its deployments (a
fine-grained token without them) shows them merged, as before.

#### Nudging a PR's primary session

A PR's primary session can be nudged with what happens on it. It's off for a PR until turned on
for it, with the switch on the PR's card (hover its chip in a session's header, or a link to it in
a conversation), Nudge its session on updates in its menu, or by an agent: `codealong pr nudge
<pr>` makes the agent's own session the one told, unless another running session is the PR's
primary (`--take` takes it over, `--off` stops it). Settings › Automation › Nudge a pull request's
primary session turns it on for every open PR of yours (`[pull_requests]
nudge_by_default`), and a PR's own switch wins over that either way.

The primary session, while it runs, is then sent a message from Codealong (see *What Codealong
sends by itself*) when someone else
reviews the PR, asks for changes or comments (with what they wrote, read from GitHub as the PR
changes), when it's approved, merged or closed, when its checks fail, and when its branch comes to
conflict with its base (someone merged into the base what it conflicts with), with where it
stands (ready to merge, its checks are still running), so it takes it from there. A conflict is
told once, and again only if it comes back after it was resolved; one resolved before the
message could go isn't told. So is an approval: GitHub says a PR is approved and lists the review
that approved it a little apart, and whichever comes first is told, until changes are asked for
or new commits take the approval back. An approval says who gave it, you included, even one given
before the nudge or watch began, when GitHub could be read for it. An approval on a PR that has merged or closed by the time
it's told isn't news (what the reviewer wrote with it still is), nor is one taken back by then.
Failing checks are the ones failing as the message goes: one that failed and has passed, or is
running again, by then isn't told, and one failing in its place is. The message never asks
it to merge, an approval included: an open PR's ends "Not a go-ahead to merge.", and the agent
merges only if you asked it to. A session whose news changes nothing for it ends its turn with
`codealong session seen me`, as the codealong skill tells it to, so a turn that only says it
knew doesn't wait on you. The
PR's other sessions (helpers, reviewers, ones that came to its branch) aren't told, and what you
did to it yourself, which is what its agent did through `gh`, isn't told back. Turned on for a PR
that's approved already, it's told that at once (not when the setting turns it on for every PR);
what happened while Codealong wasn't running isn't told. An agent's review that Codealong posted
from someone's account (see *Automatic reviews*) never passes for their word: a comment Codealong posted is told as their agent's, naming it; a review of theirs
with their agent's review in it (which may hold words of theirs too) is told as having it, naming
each agent, and its line comments as maybe the agent's. Codealong knows one by its footer and unseen
mark at the start of their lines, which nothing in a review hides; a footer quoted within a line
leaves someone's words their own, and one pasted whole at the start of its lines is taken for an
agent's, the safer mistake.

Settings › Automation › What a nudge tells it about (`[pull_requests] nudge_about`) narrows that,
for every PR with its nudge on: `"everything"` (the default) is all of the above; `"feedback"` is
only what asks for work, someone else's comments and reviews that ask for changes or say
something, so the session can work their feedback in; `"feedback-and-checks"` adds failing checks
and conflicts.
With either, an approval (its own words with it), a dismissed review, a merge and a close aren't
told, nor anything once the PR has ended, and the PR's card says so under its switch. So does each
message the session gets on an open PR, in a last line: its approvals and merges (its approvals,
where merges are told) aren't passed on, and `codealong pr watch <pr>` has them told, for a session
waiting on one. `codealong pr nudge` says the same as it turns a nudge on, and `codealong pr show`
while one is on.

Also when it's merged, the box under it, adds a merge to either (`"feedback-and-merges"`,
`"feedback-checks-and-merges"`): the session is told the PR was merged, and that
nothing more is wanted on it, so it can wrap its work up. A merge is told once the session's turn
under way, if any, has ended and settled for a few seconds, and isn't told at all when the session
merged the PR itself or already said it landed (a merge you made in Codealong's merge box is still
told). Still not a close, nor what came in with
the merge, and a session that has stopped isn't resumed for it. Everything has its merge already.

A session Codealong runs itself holds what's sent while its turn runs until the turn ends, so its
PR's news waits with Codealong instead of in that queue, and isn't listed there as Queued: once the
turn ends, everything that came during it goes as one message, written then, saying where the PR
stands at that moment. If the turn is still running five minutes after the first of it came, the
news goes into the turn as Send now would put it, where its agent takes that (Claude Code's, Codex's
and Antigravity's), and waits in its queue as before where it doesn't, or where you've picked a
model or effort for after the turn. When you stop its turn, or the turn ends on an error, the news
doesn't start a turn by itself: it waits for the next turn you start to end. A session in a
terminal is told as it was, at its next step.

Updates that ask for work (comments, reviews, failing checks, a conflict) wait a minute for more to
come, three minutes at most from the first, and go as one message. Comments and reviews by bots are
left out unless `[pull_requests] nudge_bots` lists them (their logins, or `["*"]` for every bot),
and with Settings › Decisions › Pull request reviews on (`[decisions] pull_requests`), so is a
comment the decision model reads as asking nothing (thanks, praise). Settings › Automation › Triage
updates with a helper first (`[pull_requests] triage_nudges`, on unless turned off) has a read-only
side conversation of the primary session look first: it reads the failing checks' logs and checks
each comment, and each automatic review of yours handed back, against the branch and what the
session already decided. Then it either lets the news go (a flaky check, a comment already dealt
with, a false positive), so the session isn't interrupted or resumed, or hands the session a short
list of what needs doing in place of the raw news; either way it's kept with the session's side
conversations (as Triage: PR #12 …). Where the session's agent has no side conversations, or the
look fails or takes over three minutes, the news goes as it came. A watched PR's news is never
triaged.

Watching a PR has its nudge tell of everything, whatever that setting or the repo's team keep
nudges to, for that PR alone: for a session whose next step hangs on what happens to it, its
approval say. A session starts one with `codealong pr watch <pr>`, which turns the PR's nudge on
and makes that session the one told as `pr nudge` does, and you with the box under the switch on
the PR's card, for its primary session. It's refused where there's no session to tell. One begun
on a PR approved already says so at once. `codealong pr watch <pr> --off` or the box stops it and leaves the nudge on,
telling what the settings say; turning the nudge off stops both. A watch is for the session told,
which starting it picks as the PR's primary: a primary session that has stopped is resumed to be
told all of it, an approval, a merge and a close too, which nudges telling everything don't do.
Archiving that session ends the watch, since the session that takes the PR over next never asked
to watch it, and unarchived it's watching again; so the card has no box while its primary session
is one that's Done. Moved to another account, its copy goes on watching.

A primary session on this Mac that has stopped (its terminal closed, or Claude Code's background
service ended it after an hour idle) is resumed out of sight to be told, as a session is resumed
for another session's message: under its harness's background service, else in Codealong. It
starts with a line saying it had stopped and Codealong resumed it to tell it this. A Codex app
thread, which the app takes a message for while it isn't running, is sent it there. Only news
that asks for work goes to one that isn't running: someone else's comments and reviews that say
something, changes asked for, failing checks and a conflict, never an approval, a merge or a close,
whatever the nudge tells of while it runs, unless the PR is watched. It isn't resumed while another of the PR's sessions runs
on this Mac, or a session runs in a worktree on the PR's branch on another of your devices that's
connected, unless that one is a helper or a review, since the work may have gone on there and two
agents on one branch get in each other's way; then nobody is told until it runs. Nor is one that's
Archived (archived, or marked done with nothing of it kept any more), or one on an account you
turned off, and a Claude app session, which goes on only in its app, isn't told until it runs. A
session that's Done (with a check in Done & Archived) is still the PR's primary session while none of
the PR's sessions is still listed: news on it that asks for work takes it out of the archive and
resumes it with it, as a message of yours would, so it's back in your list. Resumed as a copy
(Claude Code copies a session a background job had into a new job), the copy becomes the PR's
primary session. The PR's card says which of these it is under its switch. Settings › Automation ›
Resume a stopped session for its pull request's news (`[sessions] resume_for_pr_news`, on unless
turned off) turns it off.

#### Asking for a re-review after fixes

When a reviewer asked for changes on a PR of yours, and its sessions pushed the fixes without
saying so on it, nothing tells the reviewer: GitHub tells them of a comment or a review request,
not of a push, and their agent reviews again when it's asked. The PR reads Reply needed. Settings ›
Automation › Ask for a re-review once fixes are pushed (`[pull_requests] rerequest_after_fixes`,
off until turned on, since it acts as you) has Codealong ask them, as GitHub's Re-request review
does: once the PR has been quiet for ten minutes (nothing pushed or said on it) and none of its
sessions is in a turn, working or waiting on you to allow something, so a run of fixes is asked
about once and a session that's about to say so itself can. It reads the PR from GitHub again
first, and asks only if that still holds. Each reviewer it holds for is asked, once for each
commit; a request GitHub refuses is tried again a few times, a quarter of an hour apart, and said
in a notice. Once asked, the PR reads Re-review asked. A repo's team file can
suggest it (see *Settings for one repo, and its team's*), and your table for a repo turns it on or off
there.

**Flagged sessions.** A turn its provider's safety filter ended gives a session a **Flagged** chip:
Claude's recorded refusals, Codex's recorded content-policy errors or typed refusals, and
Antigravity's blocked replies once it has given up trying again. One the agent got past by itself
doesn't (*Blocked replies*), and neither do ordinary replies, quoted warnings, commands denied by an
approval reviewer or tool output. The flag stays across later turns and app restarts while the
conversation's records retain it.

Settings › Automation › **Block automations for flagged sessions** is on by default
(`[sessions] block_flagged_sessions = true`). It blocks Codealong's automatic messages (including
PR news and helper reports), other agents' messages, automatic resumes and usage-limit account
moves and agent-initiated forks. A flagged session that was reviewing a pull request hands that
pull request's automatic reviews to another provider (see *Automatic reviews*), and a flagged
primary session pauses its pull request's reviews and follow-ups; other pull requests aren't
affected by either. A review already written is still collected and kept. A manual review can start
with a fresh reviewer. You can still reply, send a review, resume or move a session yourself. Turning the
setting off allows automation again without removing the badge. Codealong can detect only signals the harness records; it does not control
a harness's own automation.

#### Automatic reviews

With `[reviews] auto = true` (Settings › Automation), an agent reviews each open PR that asks for your
review (or was assigned to you since your last review, see Assigned) and isn't yours, in a session of its own on `[reviews] account` (an account or
routing group) and `model` (else the account Auto would start, on its own model), apart from the
account new sessions start on. A draft is reviewed too when its review is asked of you, unless
`[reviews] drafts = false` (Review drafts that ask for your review too); being assigned to a draft
doesn't ask for your review, so a draft you're only assigned to waits until it's ready for review.
With `[reviews] other_harness = true` (the default), Auto or a
routing group prefers a harness other than the one that wrote the PR (read from a session on this
Mac, or from `Co-Authored-By:` and `Generated with` lines in the PR's head commit or description)
whenever another harness in the pool can review, and passes over any account that has reached its
`usage_cap`. It runs where `[reviews] start` says (Settings › Automation, Where reviews run), which by
default (`"no-terminal"`) never opens a terminal: under Claude Code's background service, else in
Codealong through the account's Agent Client Protocol adapter (Codex, OpenCode, Antigravity), so an
account that can do neither (Cursor) doesn't review. `"codealong"` runs every reviewer in Codealong,
Claude Code too; `"background"` goes as the account's Background does, which for Cursor is tmux
with no window (a terminal behind your windows without tmux, or with Run sessions
in tmux set to Never); `"terminal"` opens each in your terminal, a tab
or a window as `[apps] new_terminal` says, which comes forward. When the reviewer is a routing
group, Settings names its accounts that can't review where reviews run, which the group passes
over. Reviews of your own PRs and Review with… go there too, in every repo. It
starts in the worktree that holds the PR's branch, else the repo's
main checkout. A PR that asks for your review in a repo with no checkout on this Mac, which a
project's `repos` pattern covers (`github.com/acme/*` takes in a repo of acme's you never cloned),
has its repo cloned for it, into the first `scan` folder that's there and isn't a checkout
itself, under the repo's name, or as `<owner>-<name>` when another folder has that name or the
scan passes it over (`.github`), with `gh repo clone` (so as gh's git protocol for github.com
says). One repo is cloned at a time, at a low priority, and only once GitHub has said what each
of your repos is called now (a renamed one isn't cloned again under its new name). It's made in
a hidden folder beside its place, which the scan passes over, and moved there once it's done, so
a clone cut off partway is never taken for the repo; the repo is then read with your others, and
the PR listed and reviewed as theirs are. Nothing is cloned while automatic reviews are off for
the repo, nor for a repo no project covers, whose PRs Codealong doesn't list. A whole checkout of
the repo already in one of those folders is read as it is; folders of both names holding
something else are left alone, and a notice says so, as it says why a clone failed. A repo is
tried again an hour after a try that didn't take, one never tried going before it. Its reviewer then runs in that clone as in any repo of yours, with the agent
settings its default branch holds (a Claude Code hook in `.claude/settings.json`, say), which you
never opened it to see: have a pattern cover only owners whose repos you'd open yourself, or turn
reviews off for a repo in its own table (`[repos."github.com/owner/name"]`, below).
The reviewer is handed the PR and its whole diff as files, each line of the diff numbered by
its place in the file's new version (so it never stops on a permission prompt to ask `gh`, and can
name its lines). What it's told to do is `[reviews] prompt`, which Settings shows to edit, filled
with Codealong's own instructions until you change it. Those ask only for what should hold up the
merge, the five that matter most at most: bugs, security and data risks, what doesn't do what the PR
says, missing tests for what it changes, and clear breaks of the repo's written rules (a CLAUDE.md,
AGENTS.md or contributing guide) or of how its code is laid out (something in the wrong place, a
second way of doing what it does already, a file split off only to dodge a length limit). They keep
it in proportion: no changes asked of scripts, test harnesses or internal docs whose main path
works, nor locks, saved state or scaffolding against a race or corner case that would cost more than
it risks; such points go as a comment (`Verdict: comment`), not a request for changes. A security
hole, or data lost or corrupted, holds up the merge whatever its fix costs. Differences of taste and
praise are left out. Yours says what to look for and how,
and, if you like,
to start subagents of its own (in Claude Code, ask for the Task tool and name each one's model) and
combine what they find. Either way Codealong tells it which PR, where it's written out, to change
and post nothing, and how to lay out its last message: a summary, then its comments on particular
lines. The session is linked to the PR, and is a helper of it (see *Helpers*): out of Sessions,
the bar and the queues while it doesn't need you, its turns never Your turn. When three or more
consecutive automatic reviews on one harness fail for the same reason within 24 hours (excluding
hand-started reviews and rounds superseded by new commits, another machine, or reviews being turned
off), Codealong surfaces a board notice naming the harness and cause; it clears as soon as an
automatic review on that harness succeeds or is skipped, or once the streak ages past 24 hours.

Review with… on a PR (the head of its panel or card, ⌃⌘R, or its menu) starts the same review
by hand, whatever `[reviews] auto` says: first the reviewer Settings names (Auto's account when it
names none), then each routing group and account that can run one where reviews run, saying where. It's a round like
any other, on the PR's card and in its Reviews tab, its review posted where `[reviews] post` says and
submitted as `[reviews] submit` does; it reviews a commit reviewed already too, a second review going
into your draft after the first. That account's session for the PR, when it has one, is asked again
unless the account has since hit its usage cap, in which case a roomy reviewer takes over.
One that can't start says why where you asked for it. An agent starts the same with `codealong pr
review <pr> [--account <account or routing group>]`, which names the round's session to follow
(`codealong session wait`); `codealong pr show` says where a PR's review stands, and piped or with `--json` has the latest
review whole (`agentReview`: its text, its comments on lines and its verdict), unless a boundary
keeps what its reviewer said from the session asking. A review another of your machines wrote
goes by the PR's own sessions instead, as handing it back does: that machine doesn't say which
account its reviewer was on. So Settings › Automation shows the reviewer,
where reviews go and what's submitted with automatic reviews off as well. The Codex app's own review
page is offered last, apart from Codealong's.

Before a review goes anywhere, another agent checks it: Settings › Automation › Verify findings
before posting or handing back (`[reviews] verify`, on unless turned off) has a read-only agent try
each finding against the diff and the code around it and drop what doesn't hold up (false positives,
cases handled elsewhere, complaints about code the PR didn't change, duplicates, matters of taste no
rule backs) and what isn't worth holding up a merge for (a slip three or more unusual steps away, a
script or internal doc with no security or data risk whose main path works, hardening out of
proportion to a race or corner case), keeping the five findings that matter most at most. A security
hole, or data lost or corrupted, is never dropped for what its fix costs. It holds the review to the
repo team's review rules too (*Settings for one repo, and its team's*), and on new commits keeps a
request for changes only for an earlier finding that isn't fixed or a real regression they bring.
It checks reviews of your PRs and of others' alike. It runs on `[reviews] verify_account` (an
account or routing group) and `verify_model`, else on a quick account that can run it; with none,
or when it fails or takes too long, the review goes as the reviewer wrote it.

When its turn ends, its review goes where `[reviews] post` says. By default (`"draft"`) it's a
review on your GitHub account left as a draft that only you see, each comment on its line where the
PR's diff shows it (the rest written into the text, each under a link to its line), added after
what you wrote when you have a draft on that PR already: you finish it in the PR's Reviews tab or on
GitHub, approving or asking for changes, and the review stays asked of you until you submit it. `"comment"` posts a
comment from your account instead, each line comment under a link to its line, and `"none"` leaves
the review in the session. Never a submitted review, which would settle the request to you. What
goes on GitHub ends with a small line naming the commit it read and the agent it was reviewed with,
as `Reviewed 5db6167 with Codex · posted via Codealong`. When new commits come in while the
PR still waits on you, the same session reviews it again once the branch has held still five
minutes, told what changed since and asked what of its findings is fixed, and to ask for changes
again only for one that isn't or for a real regression the new commits bring, not for rarer
variants of what a fix already handles (a session that isn't running goes on where `[reviews]
start` lets it, else a new one starts, and one that still runs but can't be handed the new commits,
such as one waiting at what its harness asks before it starts, is closed). Commits that only rebase
the branch, its diff as it was at the last reviewed commit, aren't reviewed again: the round says
*Skipped: the diff didn't change since the last reviewed commit (rebase only)*, and Review with…
still reviews it. A review whose turn ends after new commits came in is posted all the same,
opening with which commit it's of and that the PR has moved on since, so its author hears what it
found without waiting for the branch to hold still and another round; it's never submitted as
yours, the next round reads only the commits since, and in a draft its comments on lines go into
its text, each under a link to its line at that commit. A round makes way for the next only when
its reviewer is neither at work nor done by then (stopped on an error, waiting on you to allow
something, a turn it never took). Nobody marks a review's session done, so Codealong does: once its PR is merged
or closed, it's marked done as Mark as done does (ended where it runs, and archived; the worktree it
read the PR in is the PR's, and stays), and so is one
whose PR the board no longer lists (a repo whose PRs aren't read hears only of those waiting on your
review) once it has sat unused six hours; while the PR is open, one that has sat unused six hours
with no round of the PR under way or due is ended, for the next round to go on with. One a new
session took the place of (it couldn't be handed the new commits, or its account was at its limit)
is marked done too, since no round goes to it again. None of this touches one you've sent a message to or made your
own, one at work, or one waiting on you where it runs. A review whose turn is cut
off partway (see *Cut off*: Codealong restarting cuts off the reviews it runs) is told to carry on
the same way, four times at most before its round is given up on; one you stop ends its round
without a review. One cut off once new commits had come in isn't told to carry on with the commit
the PR has moved on from: its round makes way, and the session waits on the next round rather than
on you, out of Needs you, its panel still saying it was cut off, until that round is handed to it. One whose turn stops on an error its harness recorded (Cursor's agent giving up
on a connection that kept dropping, say), rather than a usage limit or a lost connection, ends its
round saying why, and the commit is reviewed once more by itself in a new session: on another
account than that one's where Auto, or the routing group Settings names, has one that can start
it, else on the same account. While that one runs, the PR's card says why the first stopped, and
the session that stopped is marked done, so it no longer waits on you; so it is once its round is
over even when no other review starts, as none does once you've answered the PR's request yourself.
One that stops so after
new commits came in says why as it leaves them to the next round, and no round is handed to a
session whose turn stopped on such an error: the next commit's starts afresh the same way, as an
agent that gave up may take nothing typed into it. When a provider flags the conversation of a PR's
reviewer (see *Flagged sessions*), that provider is out of that PR's automatic reviews from then on:
the review it cut off and the rounds after it go to an account of another provider, in a new session
that reviews the whole pull request afresh and is given nothing of the flagged conversation. The
draft is verified by no account of that provider either, and one the flagged session wrote is kept
without being verified. Another account of the same provider is never tried. Only the accounts the
reviewer Settings names may start on are (its routing group's members, or any for Auto), by the
group's own order and its boundary's rules, and only one that can start a review now, signed
in and with room. The provider is the company that makes the model: a member that runs Antigravity
on a Claude model is Anthropic's, as Claude Code is, and one whose model can't be told (a Cursor
account with no model named in the group, or any OpenCode one, which Codealong starts on its own
model) isn't taken for another's. With no such account,
that PR's automatic reviews pause, and go on once there is one, once you have the same reviewer
review it yourself, or with the setting off. The PR's card says who flagged it and since when, and
who reviews it now or that it's paused. Your other PRs are reviewed as before, by the provider that
flagged this one too. Only the machine that ran the review keeps to this: another of your linked
machines that takes the PR after it doesn't know of the flag, and may start that provider. A
round with nothing at work on it for six hours (its session gone, or a turn it never took) is given
up on, so it holds no place among the reviews that run at once, and a session that still runs is
waited on ten minutes at most for a review its ended turn didn't write. A start that couldn't reach
GitHub to read the PR (the network still coming back after a wake, GitHub struggling) is tried
again by itself, waiting longer each time, for about a
quarter of an hour, and once more after GitHub answers again: with the lid closed the Mac wakes
for moments without a network, and spends those tries there. A post that doesn't go through is
tried a few times too. A harness that names
its sessions itself (Antigravity, OpenCode, Codex in a terminal) has ten minutes for the review's
session to show; one
that shows later, the PR still at that commit, is taken up all the same, and its review read and
posted. One that shows only once the PR has moved on, its round given up on, is still the PR's
review, known by how its prompt opens: a helper of the PR (see *Helpers*), not a session of
yours in Your turn. One whose harness is told its session's id as it starts (Claude Code, Cursor)
and whose session hasn't shown in ten minutes isn't looked for again, and its round ends. However
a review's part ends (that, new commits its round makes way for, another of your machines taking
the commit, its PR no longer listed, Review with… taking its place), the harness started for it is
ended and its tab closed while
its session isn't on the board, since it can wait there for good at a screen of its own (its
command line waiting to be signed in, say). A review's session isn't taken for
stopped until it has been seen at work on what it was
asked, or ten minutes have passed: in its first seconds a session can read as ended before its
harness shows the turn. One taken for stopped before it was ever seen at work is taken up the same
way once it's at work again, as long as nobody has prompted it since. A round that still
didn't get done says so on the line over the PR's box, "didn't start" when no session ever began
and "didn't finish" when one did, why on hover, and isn't tried again for that commit by itself
(but once after an error, above): Try again beside it, and in its Reviews tab, does. It posts the
review the agent wrote when only posting failed, takes the review from a session that went on
after its round gave up on it, and otherwise reviews the PR again as Review with… does on the
reviewer Settings names, in its session for the PR while that can go on (after an error, in a new
one, on another account where one can). Four run at once at most;
a session waiting on you holds no place, nor does one that has written nothing for twenty minutes,
which goes on all the same (a reviewer at a prompt Codealong can't read, say, or at a long
command). A reviewer waiting on you to allow a web search is allowed by Codealong itself, since a
review looks things up: Cursor's command line asks before each one, whatever its approval mode
short of Run Everything. That holds when new commits come in while it waits there too: it's
allowed and finishes its turn, and the new commits are then sent to the same session. Anything
else a reviewer asks stays yours; one still waiting on that when new commits have come in is
closed, and they're reviewed in a new session. Until the agent's review of the PR's latest commit is done,
or didn't get done (two hours at most), the PR is out of what waits on you (the floating bar, the
notch, the waiting window and the mark), as a snoozed review is, so you review it after the agent;
it waits under Agent reviewing, its pill saying so, and its Reviews tab has a dot. Once the
agent's review approves the PR's latest commit, what's asked of you is a sign-off: its pill says
Agent approves, over a request for changes the agent submitted for you before. Commits its author
pushes after that hold it again until they're reviewed, so what waits on you is only what you can
act on: meanwhile its pill says Agent re-reviewing, with an hourglass, and the line over its box
which commit it approved, and it's back for your sign-off once the agent approves them too. The PR's
Reviews tab, in its panel and in its card in the notch and the waiting window, says where its latest
round stands, with the session that wrote it a click away, and shows your draft as GitHub has it
(see *Your review*); without a draft (a comment, or one you submitted) it shows the review the agent
wrote: its text, then each comment on a line of the code with the lines around it from the PR's
diff, its file and line opening that line on GitHub at the commit it read, and the reviews of
earlier commits too: the latest three a click away, each with how long ago it was reviewed, and
a +N for the rest. Once you've submitted the agent's draft, it says so and how. `codealong
--snapshot --review-plan <owner/name> <number>` prints what a review would do, without doing it:
the review session it would go on in and what it would be handed, or the session it would start
(with `--usage`, passing over an account at its limit as a review does), and `codealong --snapshot --pr-draft <owner/name> <number>` your draft as the Reviews tab reads
it.

When your machines are linked (see *Your other devices*) and several have automatic reviews on, one
of them reviews each PR rather than all of them, each working out the same one from what the others
say: a machine that isn't strained comes before one that is, then the first choice (Settings ›
Devices, For automations my machines share; `[devices] automations`) that's around, has a checkout
of the PR's repo and would review it, else a backup; machines that stand the same prefer a calmer
one (`calm` before `busy`), then go in an order every one of them agrees on. A machine set to
`never` never runs shared reviews itself, while still letting your other machines review the PRs
its sessions open. A machine is around while
it's connected and for five minutes after it was last heard from, so a moment's drop hands nothing
on; one asleep, closed or off for longer is passed over, and a review it was writing is taken up by
the next. A commit goes to the machine with a review of it that got done and considered the latest
author reply, else the one whose review
of it began first, so a machine that comes back to find another took its commit up drops its own
— stopping its automatic reviewer's turn while keeping the session usable for the PR's next round,
never touching a manual review or a session you've taken up or written in — (and takes it up again
should that one go away before it's done). So while your machines can reach
each other, one review of each commit and its new discussion goes on GitHub and is submitted for you; one already there, in
your draft or as a comment, isn't posted again. Two that can't reach each other, each finishing a
review of the same commit within moments, can both post. A machine that turns its reviews off, or
whose review didn't get done, holds nothing: another may review the commit. A PR stays with the machine whose
review of it got done last, which reviews its new commits as its own — unless that machine is
strained while another that would review it isn't, when the next commit goes to a non-strained
machine (an already running round still finishes where it began). A higher-ranked machine that hasn't
caught up with GitHub yet — doesn't list the PR, or still lists it as draft or without your review
requested — is waited for, five minutes at most from when your review was asked for or it left draft
(and while a restarting machine is still finishing its first GitHub poll, bounded by the 15-minute
takeover below).
If the machine holding a PR doesn't start a review for the current head or reply within 15 minutes,
the turn advances to the next eligible machine so a stalled review doesn't block it.
The others show the review as that machine's (Agent reviewing 1a2b3c4 on Mac mini) and hold the PR
out of what waits on you as they would for their own, and a PR that machine brought back to wait on
you, after submitting its agent's review for you, waits on you on all of them. Try again on one of
them reviews it on that one. The box's own verdicts submit your draft review from any machine, but
the agent's one-press verdict is on the machine that wrote it. Machines on builds from before
2026-10-22 review on their own, as before. Your own PRs are shared among your machines the same way
(see *Reviews of your own pull requests*).

#### Reviews of your own pull requests

With `[reviews.own] auto = true` (Settings › Automation, Review the pull requests your sessions
open), each open PR of yours whose primary session (see *Nudging a PR's primary session*) is on this
machine is reviewed the same way, by an agent on `[reviews.own] account` (an account or routing
group) and `model`, else on the account Auto would start, preferring another harness than the PR's
when `[reviews.own] other_harness = true` (the default), so another model reads what one wrote
(Codex reviews what Claude Code wrote, say); one of the same harness only when no other can start. Drafts wait until they're ready for review unless `[reviews.own] drafts` (Review
your draft pull requests too) says to review them as well; someone else's draft goes by `[reviews]
drafts`. Nor is a PR whose session is gone or archived; a PR opened by a worker helper session is
reviewed and handed back to that helper while it isn't archived (and its review nests under the
helper's top-level session so it stays visible). A review started while the PR is open still
finishes and is handed back if the PR merges meanwhile (not if it is closed without merging), while
nothing new starts automatically for a PR that has already merged; Review with… and `codealong pr
review` work on merged PRs too. Its
instructions are `[reviews.own] prompt`, else Codealong's own; it's told the review goes back to the
agent that wrote the PR, and to end on whether it would approve it (see *Your review*). Nothing goes
on GitHub: the review is kept in Codealong, in the PR's Reviews tab, its comments on lines with the
code around them. With `[reviews.own] send` (on unless turned off), the PR's primary session
is sent a message once it runs here and doesn't wait on you to answer something: which agent
reviewed which commit, that its review is in a file it reads (kept as an attachment, so another
agent's words never reach it typed in as yours), to fix the concrete defects that hold up, to push
back or ask you rather than add state or scaffolding out of proportion to a finding, and to say which
it leaves and why, and that it isn't asked to merge. Before it goes, its findings are checked (see *Automatic reviews*). A
review that found nothing to raise isn't sent. Nor is one that only leaves comments (`Verdict:
comment`), unless Hand back comment-only reviews too (`[reviews.own] send_comments`) is on; it stays
in the Reviews tab to send by hand. Nor is a review of a commit the PR has moved on from: the next
round's is. With Triage updates with a helper first on (see *Nudging a PR's primary session*), a
read-only side conversation of the session first checks the review's findings against the branch
and what the session already decided, and the session gets only what holds up, or nothing. A PR of
yours is reviewed by itself three rounds at most (`[reviews.own] max_rounds`, `0` for no limit, in
config.toml only), and twice that (6 by default) caps the reviews handed back by themselves to one
session in a row across a repo's pull requests (over the last two days), so unrelated PRs from one
session each get their first reviews while review-fix chains across successive PRs still stop. An
approving automatic review, an approving or comment-only review you asked for by hand on any of that
session's PRs in the repo, or a prompt you type to the session starts the count again. A review held
back so stays in the Reviews tab, saying *Automatic handback paused after 6 consecutive review
handbacks in this session*, for you to send by hand, and Codealong sends the session one short
message (`[Codealong · review · …]`) so it knows the review is held for you and doesn't wait for it.
A PR only rebased isn't reviewed again (see *Automatic reviews*) and spends no round; Review with…
still reviews it, and isn't counted toward the cap. The Reviews
tab says where each review went or why it hasn't, and Send hands the latest to the session by hand
while it runs here, whatever `send` says. While `send` is on, the reviewer's own
messages to that session (an answer to what it asked about the review, say) aren't held for you to
allow when it skips permission prompts, as a helper's aren't (see *Helpers*). New commits are
reviewed again once the branch has held still half a minute (an agent pushes work that's finished,
so its PR isn't left five minutes as someone's is), up to that limit, so a session that fixes what
was raised has its fixes looked at.

When your machines are linked and share automations, a PR of yours is reviewed by one of them, by
the same rules as a PR that asks for your review: the machine with its primary session owns it,
and its settings say whether it's reviewed at all and whether the review goes back to the
session; the machines that would review it for that one (their own reviews are on, and they have
a checkout of its repo) and the owner itself go in line for its commits, so the first choice for
automations your machines share reviews them all while it's around. A machine that reviews a
commit for another keeps the review, says on the PR's card that it goes back to that machine, and
hands it over in its feed; the owner keeps it as a review of its own, its agent named with the
machine it ran on (Codex, gpt-5.5 on Mac mini), and sends it to the session as it would one
written there. A review done while the owner was asleep reaches it once it's back. Until then the
owner's card shows the review as the other machine's (Agent reviewing 1a2b3c4 on Mac mini).
Machines on builds from before 2026-11-21 review their own PRs themselves, as before.

#### Your review

A PR's Reviews tab starts with your review of it, over everyone else's (under Your review, or The
agent's review for a PR of yours). A draft review of yours on GitHub, the agent's or one you
began there, shows as it will go: its text, then each of its comments with its file and line, the
lines around it from the PR's diff, and Outdated on one whose line has changed since. Edit text and
a comment's Edit change them on GitHub at once (⌘⏎ saves, Escape leaves it), and Remove takes a
comment out on a second click; only you see any of it until it's submitted. A verdict submits the
draft, its comments and all, as GitHub's Finish your review does, from the box at the foot of the
PR's panel or card (Request changes, Comment, Approve; in the panel ⌘⏎ approves and ⌥⌘⏎ comments
from the box, in a card its keys work anywhere).
What you write there goes before the draft's text, and with nothing written the draft goes as it
is; a comment or a request for changes needs something to say, which the draft's text or comments
are. Approve in a PR's menu and on PRs picked together submits your draft the same way, as GitHub's own page does, rather
than leave it behind a review of its own. The button's tooltip, the line under a card's box and the
toast after say when a draft goes with it. Without a draft, the box gives a review of its own. The
box stays at the foot of the panel and the card while the details scroll over it, with Review and
Ask (see *Waiting on you*) at its foot, and over it, when there is a review or draft to report, a
capsule of one line, as wide as the box, saying where the PR's review stands (the agent's round,
your draft and its comments, cut short where the box is narrow, with all of it in its tooltip; a PR with
no review yet shows none, and when GitHub can't be reached it says so once over the box with Try
again, cleared on reload); a click on it shows the Reviews tab. Every agent review ends on what the agent would do with the PR, a `Verdict:`
line (approve, request changes or comment) that isn't posted: the line says what it suggests, and
its button in the box is marked with sparkles. When it suggests requesting changes or commenting,
and its review of the commit the PR's at hasn't been submitted, that button is the filled one and
submits the agent's review as your review in one press, with nothing written: your draft review,
its comments and all, else the review itself (or, posted as a comment, a link to it), with what
you wrote there going first, even into a draft with words of yours. Approve steps back beside it,
and ⌘⏎ still approves; ⌥⌘⏎ comments with the agent's review when it suggests commenting.
`[reviews] submit` (Settings › Automation, Submit the
agent's review for you) has Codealong submit that verdict as your review once the review is posted,
for a PR that waits on your review: `"never"` (the default) leaves every one to you; `"approve"`
approves a PR the agent would approve; `"approve-or-request-changes"` does that and requests changes
where the agent would ask for changes, a true request for changes that can block its merge;
`"approve-or-comment"` sends that request as a comment instead, which reaches the author without
blocking anything. `"request-changes"` and `"comment"` do the same where the agent would ask for
changes, but never approve: a PR it would approve waits on you, for you to approve yourself.
When the agent can't tell (`Verdict: comment`), it's left to you whatever the
setting. Your draft is what's submitted, its comments and all, and the PR leaves what waits on you;
it's held out of it until then, and its card says what was submitted for you. GitHub ends its
request to you at any review you submit, so when commits come after a comment or request for
changes submitted for you, the author's answer to it, the PR waits on your review again (Review
requested, reading Re-review, and the floating bar) and the agent reviews the new commits,
whether or not the author asked GitHub for your review again. Only on the Mac that submitted it,
and in a repo checked out only on its default branch, whose PRs aren't read, only while the PR is
read by its number, as one a review session of yours is linked to is (else GitHub's search for
review requests, which no longer lists it, has the last word). One you submitted yourself, from the
box or on GitHub, ends the request as GitHub has it. A PR whose author answers in a comment after
you, or your agent, wrote on it (Author replied) waits on you from then too, on any of your Macs
that reads it (see Author replied for what answers it). With automatic reviews on, a new author
reply starts another review even when the commit is unchanged, once the discussion has held still
for five minutes. The reviewer gets the updated discussion, including inline replies with no
review summary, kept under the finding each answers, and reconsiders its earlier findings. If the
previous reviewing Mac is asleep, another available Mac can take the reply; its reviewer and
verification pass use that completed review as their starting point. A new reviewer asked through
Review with… gets the full review instructions if another Mac already reviewed that reply, even
when its unsubmitted draft leaves Author replied showing. A follow-up whose reviewer
errors gets one retry of its own; the successful earlier review does not use that retry.
Each round records the reply it was given, so a reply arriving during a review is picked up by
the next round, and the same discussion is not reviewed repeatedly. The revised review follows
your normal posting and submission settings. A posted follow-up replaces the earlier agent's
findings in the Reviews tab's open count, even at the same commit; their history stays readable.
A later independent opinion can raise its own findings without bringing back ones the follow-up
already cleared.
Without a draft, a
request for changes or a comment links to the agent's review posted as a comment, or with posting
off carries the review itself; one whose draft went (submitted or thrown away) isn't submitted. Not
when your draft holds words of yours (the part of its text that isn't the agent's), which is said
instead; a draft of only your own line comments isn't told apart. It never merges. A config.toml
from before, with `auto_approve = true`, reads as `submit = "approve"`. A review of a PR of yours
whose agent would approve it isn't handed back to its session.

#### What a PR asks you

A PR can ask you something no review answers: a decision, a rating, a sign-off, in its description
or its discussion. The agent that reviews someone else's PR for you (*Automatic reviews*, Review
with…) looks for those questions as it reads, and suggests answers. They're for you alone. They're
taken out of its review before that goes anywhere, and nobody on the PR sees them.

They show over the PR's box, in its panel, the notch and the waiting window, one at a time: what's
asked, in plain words, two to four answers with what each means, the one the agent would pick marked
**Recommended**, and what it couldn't check. The card takes the room its question needs, the PR's
details scrolling in what's left, and its top edge drags to make it shorter or taller, as a
session's own questions' does. Pick one, or write your own. Your picks make one reply, which shows
as it will be posted:

- **Post reply** posts it on the PR as your comment. Nothing is posted before that.
- **Approve with reply**, in the box, approves the PR with the reply as your review's text, ahead of
  anything you've written there. Request changes and Comment take it with them too.
- **Edit** puts it in the box, for you to change and post with Comment.
- **Dismiss** puts the questions away on that computer, and nobody is told.

While a question waits, ⌘⏎ goes to the next question and then posts the reply, rather than approving
the PR. Approve still works with a click. In lists the PR says **Answers ready**. The questions go once
you say something on the PR, here or on GitHub, and once it merges or closes. An approval without
a word doesn't answer them. After new commits or a reply from the author, the next
review lists only what still waits, so what you answered or put away isn't asked again unless it changed.
Whichever of your linked machines reviewed the PR, they show on all of them, unless the account
that reviewed it is in a boundary (*Boundaries*), whose sessions' words stay on their machine.
The iPhone app shows them as the machine that has the PR would, and answers or puts them away
there.

A teammate's agent can send you a card of questions about a PR (*Agents asking teammates about a
PR*), which shows here ahead of what the reviewer found, on your phone too. Answered from your phone,
the agent is told your answer is on the PR rather than what you picked for each question.

#### Reviewing again

Codealong keeps the review you last submitted on each PR, from GitHub (a draft doesn't count), and
the commit it was of, so a PR that asks for your review again says whether you've reviewed what's
there now. Once you've reviewed a PR, the line over its box leads with your review: "You approved
c0ffee1, its latest commit" and when, where it's of the commit the PR's at, the agent's suggestion
gone and Approve in the box reading Approved (another press is another approval: ⌘⏎ approves
again); or "You approved 1234567" where commits came after it, with
the agent's suggestion for them and a pill saying how many ("2 new commits"). The review shows as
you give it, before GitHub is asked again. A dismissed review says so. The pill shows the Changes
tab with only what changed since your review: the commits after it, compared on GitHub, which a
switch beside Files changed (All, Since 1234567) turns back to every change. Where the branch was
rebased or force-pushed since, there's nothing to compare (the pill says Rewritten since), and
Changes shows every change, saying why. In the PRs view and the PR's header, a PR that asks for
your review after you gave one reads Re-review, its tooltip saying what yours was and whether
commits came since, ahead of Ready to merge where your earlier approval is what has it ready.
A PR with no review to speak of (none of yours, no agent's and no draft) has no line over its box
at all, rather than one saying so.

#### Settings for one repo, and its team's

Settings › Automation has a picker at its top: Everywhere, or one of the repos checked out here
(also those you have settings for, and those with team settings), each saying when it has team
settings and when you have your own for it. A worktree's menu has Automation for its repo, which
opens Settings there. With a repo picked, the review and nudge settings show what goes for that
repo's pull requests, each saying where its value comes from: Same as everywhere, Team, or Yours
here, with Reset to go back. A change is yours for that repo, kept in config.toml as
`[repos."github.com/owner/name"]` with its own `reviews`, `reviews.own` and `pull_requests` tables
(the reviewer's account and model, its instructions, where reviews go, what's submitted for you,
nudges), each value there over `[reviews]` and `[pull_requests]` and over the team's. Usage limits
and lost connections go the same in every repo.

A repo shares settings with everyone who works on it in `.codealong/config.toml`, committed to it.
Codealong reads it from the branch a pull request merges into, as this Mac last fetched it
(`origin/<branch>`), never from a worktree: a review runs in the worktree that holds the PR's
branch, and a PR mustn't write its own reviewer's instructions or turn on what goes for it. So a
change to the file goes for the team once it's merged; `codealong config check --repo <folder>`
checks the file as a checkout has it, before you push. It's read again when a checkout's refs move
(a fetch) and every few minutes, and a branch a PR newly merges into is read at once; until a PR's
branch has been read (at launch, say), its review and what's submitted for you wait for it, so
nothing the team sets is missed. A link in `.codealong/` isn't followed, and the file goes unused. What it sets goes for everyone: `[reviews] instructions` (or
`instructions_file`, a Markdown file in `.codealong/`), added after each person's own instructions
for reviews of PRs that wait on their review, and the same under `[reviews.own]` for reviews of
their own PRs, the reviewer told it's the team's and the check of its findings (Verify findings)
holding the review to them too; `[reviews] never_submit`, the verdicts
(`"approve"`, `"request-changes"`, `"comment"`) never submitted as anyone's review, whatever their
`submit` says; `[pull_requests] nudge_about`; and `[pull_requests] reviews_first`, which puts the
repo's PRs waiting on your review ahead of the sessions that need you (*Waiting on you*). Each
person's own table for the repo still wins over these two. What spends a person's usage or posts as them
the team only suggests: `[reviews] auto` and `post`, `[reviews.own] auto` and `send`, and
`[pull_requests] nudge_by_default` and `rerequest_after_fixes`. Settings, with the repo picked, lists the suggestions you don't
have yet with Use them, which writes them into your table for the repo; and the first PR of the
repo whose Reviews tab has nothing to show says them there once, with Use them and a cross that
dismisses them for good (until the team comes to suggest something else). A file can also suggest
that each person lets their agents ask teammates about the repo's pull requests (*Agents asking
teammates about a PR*), with `agents_ask = true` in a table of its own, `[team]`. It's offered on a
computer that shares the repo with its project's team and has that off, in the same places. Use them
turns it on for that team on that computer, for every repo it shares with it, and Team settings › Sharing, which names the repos that
suggest it, turns it off again. Accounts, models, a
person's own prompt and what's submitted as them stay theirs: a file that sets one of them, or a
value that isn't one, goes unused, and a notice says why; a key this Codealong doesn't know (a
newer one's) is passed over and said, so teammates on other versions still read the rest.

#### Pins, approvals and snoozes

The PRs you pinned come first, in your order (`p`, Pin PR in its menu, or drag its row up to the
top; drag a pinned one down to unpin it, or ⌃⌘↑ ⌃⌘↓ to reorder), whatever the age filter says; one
whose review or merge you snoozed is out of sight behind **Show N snoozed** on Pinned's heading until its
time, as a snoozed pinned session is in Sessions. Then
reviews asked of you; they're listed for every repo a project has here, one checked out only on its
default branch too, whose other PRs aren't read. Approve is in the box at the foot of a PR's panel and in
its menu, not on its row, for any open PR but your own (GitHub doesn't let you approve that), your
review asked for or not. Snooze review / Snooze (in the menu, or Snooze at the panel's head:
⇧⌘H auto-snoozes from its state, or ⌃⌘1 to ⌃⌘7 for a fixed time)
puts a PR waiting on your review or on you to merge off until its picked time or event (CI finishing
or new review activity), or until a day and time you pick: it leaves Review requested or Ready to merge,
the bar, the mark and the sidebar's count, and waits under Snoozed with when it's
back, the soonest first, until its time or Wake now. PRs picked together open on GitHub one after
another (⌘O), pin (`p`) and copy their links and branch names; the open ones that aren't yours are
approved one after another with one toast, and the ones waiting on your review or merge are snoozed together.

#### Merging

A PR's panel, and its card in the notch and the waiting window, has GitHub's merge box in its
header: its buttons at the end of its first line, where a session's header has Open (on a line of
their own where the panel is too narrow), and where it stands for merging after its pills and
size; so does the card that hovering an
open PR's chip or a link to it brings up, at its foot before Open on GitHub, so a session's PR
merges from the session. It's what you may do now, and
where it stands for merging when it isn't plainly ready (blocked and why, behind its base,
conflicts, a draft, in the merge queue, auto-merge on). Merge it with a merge commit, squashed or
rebased (picked from the button's caret and kept per repo, GitHub's pick for you until then): the
button asks first in a dialog, as Merge and done does, with the commit's title and message,
GitHub's own for that way to start from, the way itself to change, the email it goes under and
whether the branch goes too (⌘⏎, or Return in the title, confirms; Escape puts it away). The
dialog covers the window, or in the notch and the waiting window the card it's on, and a PR's
hover card stays up under it. Turn auto-merge on or off (the same dialog); add it to the merge
queue or take it out; merge past the rules where you may; bring its branch up to date by a merge or
a rebase; mark a draft ready for review; resolve conflicts on GitHub; delete a merged or closed PR's
branch. A merge names the head commit the box was read at, so GitHub refuses one whose branch has
moved since. Confirmed, a merge shows at once, without waiting for GitHub: the PR is merged in every
window and its box says what was done. If GitHub refuses it, the PR is back as it was and the
dialog comes back, saying why, with the commit as you wrote it to send again; a box that has gone
by then (another PR shown, a card put away) has its window say why instead.

A bot can ask whether to merge a PR and act on your answer. For a merge queue it offers a
card that queues the commit you saw (see *Bots*).

A PR's primary session (see [PRs](#prs)) can merge it and be done with in one go, once GitHub says
the PR is ready to merge, unless it took the PR over from a helper it started, whose own work isn't
the PR's (the PR waits on you by itself then: *What waits on you, and in what order*): Merge and
done (⇧⌘M), in the head of the session's panel or card, and in its right-click menu after Mark as done, asks first in a dialog that says what happens, with the
method kept for the repo (from its menu), GitHub's commit for it, the email it goes under and
whether the branch goes too. Confirmed, the dialog goes at once, as though GitHub had merged it: the
PR shows merged and the session done, and the window goes on as from Mark as done. Behind it the
app merges the PR, and once GitHub has, marks the session done as Mark as done does it, a turn or a
command left running in the background ended too, as the dialog said; the app does both, so closing
the window you asked from meanwhile changes nothing. A merge GitHub refuses puts the PR and the
session back as they were and brings the dialog back, saying why, with the commit as you wrote it;
its button doesn't take the keyboard then, so a Return meant for whatever you'd gone on to doesn't
merge it. A card's window (the notch, the peek, the waiting window) also says why where it says
things, as it may have put the card away by then. While GitHub is still working out whether it can
merge, the dialog says so and asks again, and where it
won't merge it now (the repo merges through a queue, say), the dialog says why and the merge box
has the rest. In the main window the toast says what was merged and done, and its Undo
takes the session out of the archive; the PR stays merged.

#### Menus, status and details

A PR's right-click menu, on its row here or on its number where a worktree or session shows it (and
the worktree's panel), opens it on GitHub or in Codex and copies its link; a worktree's own menu
copies its PR's link too. Colored pills say where each PR stands: its review, its checks, and
conflicts or an out-of-date branch, or one green Ready to merge when GitHub says it can be merged
now. The review pill says Review requested while anyone's review is asked for (yours or another's;
its tooltip names them), Awaiting review while nobody's is, else Draft, Changes requested,
Approved. On a PR that waits on your review, where Codealong's agent stands comes first, over
GitHub's Approved or Changes requested and before Ready to merge: Agent reviewing while it's on
it, Agent approves when its review approves the commit the PR is at (yours to sign off), or Agent
re-reviewing while it reviews the commits pushed after one it approved (not yet in your queue).
Where GitHub's state no longer says whose move it is, the review pill says that instead: a request
for changes stands on GitHub until its reviewer approves or dismisses it, whatever comes after. On
a PR of yours a reviewer asked changes of, it reads Reply needed (amber) once commits came after
their last word and nobody has said so on it, since GitHub tells a reviewer of a comment or a review
request but not of a push; Re-review asked (grey, their move) once they're asked to review it
again or written to since; and Reviewer replied (amber) when they wrote again after that, an agent
of theirs finding it fixed say, which leaves you to ask for the approval. Someone else's PR you
reviewed or commented on reads Author replied (amber) when its author wrote after you were on it
(your agent's posted reviews count) and nothing of yours answered them since, unless your agent
approves the commit it's at, and waits on your review again (Review requested, Needs you, the
floating bar) though GitHub asks nobody. A review you submit answers them, at once, and so do
words of your own; your agent's review posted as you after their reply doesn't, so a PR it
approves still waits on your sign-off, as one GitHub asks you of does. Only the Mac that posted
it knows it for your agent's, though: another of yours takes it for your answer. Not once your own
latest review approves the commit it's at, when what they say is theirs to act on, and only in a
repo whose PRs are read or for a PR read by its number (one your agent reviewed, say). Someone else's PR that someone assigned you to after your last review of
it reads Assigned (amber) and waits on your review as a request for it does (Review requested,
Needs you, the floating bar, and the agent's review with `[reviews] auto`), whoever assigned you
named as the one who asked: some authors ask for a review that way rather than asking GitHub,
which ends a request for your review at any review you submit but keeps an assignment. So a review
you submit after the assignment answers it, at once; your comments don't, and an assignment you
made yourself asks nothing. Where GitHub asks for your review too, the request says it. It holds
in every repo: GitHub's search for the PRs that wait on your review finds the ones assigned to you
as well. The
tooltip says who and since when, naming each reviewer it holds for. Codealong reads it from each
open PR's last twenty comments and reviews and its last review requests, a bot's comments and
requests for changes left out; a push is taken to be when its latest commit was made, so one made
long before it was pushed reads as earlier than it was, and where the twenty don't reach back to
the push it doesn't say Reply needed, as a word since can't be ruled out.
A PR whose approvals are all of an earlier commit than the one it's at has an amber Stale approval
after its Approved pill and stays out of Ready to merge and the merge queue, its tooltip saying who
approved which commit: a repo that doesn't dismiss approvals when commits come goes on counting
them, so GitHub would still let you merge commits no reviewer approved (the merge box still shows
GitHub's Ready to merge, with the stale-approval note beneath it). One approval of the commit it's
at is enough to clear it, yours given here at once.
No row is marked at its left edge, in PRs or any list: its icon and its heading say whether it's
your move. On one line a
PR's row is its number and title, its labels as they fit, then its repo's chip, its pills and its
size at the line's end (on a narrow list the size gives way, then the pills say less); on two lines
its labels follow its title, and under it are its repo's chip, its pills, its branch and author,
one of its sessions, its worktree and its size. A double-click on the repo's chip shows only that
repo's PRs, and another shows them all again. A label shows with a dot in its color on GitHub and its description on hover; on two
lines as many as fit in a little under half the line. All of them show in its header and on a
link's card. The search finds a PR by a label's name. A label added on GitHub shows within ten minutes,
when the repo's PRs are next read in full. Selecting a PR shows its panel, whose head
has its number and title, then Snooze (⇧⌘H, or ⌃⌘1 to
⌃⌘7), Review with (⌃⌘R) and GitHub (⌃⌘G), each an icon that says its key, dimmed where it doesn't
apply to the PR (Snooze when neither your review nor your merge waits on it). They work from anywhere
in the window while the panel shows the PR, one shown in place of a session's too, rather than acting
on the row selected. Approve (⌘⏎) and Comment (⌥⌘⏎) are in the box at the panel's foot, with what's
written there, and their keys work from the box, since ⌘⏎ elsewhere is the list's; its card in the
notch and the waiting window has the same box, whose keys work from anywhere in it. Under the head, a short
header: a line of when it last moved, its repo, the worktree that holds it, its branch, and its
author when that isn't you, with what merges it at its end (see *Merging*), one of where it stands on GitHub (its pills, the names of any checks that fail
and its labels, and what holds back its merge, wrapping as one), and the sessions that worked on it, a line each (see [The sessions
behind it](#the-sessions-behind-it)). A PR's row on two lines names one of its sessions by its title,
its primary one first, and how many more; a todo's row names up to three. The chevron
at the end of its first line opens its details, and they stay open for the next PR until you close them: its repo, branch, author, when it was opened and its commits.
⇧⌘F (or the button beside the chevron) expands the panel to the whole window, as a session's does
in Sessions, for reading its description and diffs at the window's width. Under the header are
its parts as tabs, by whose words they are (← → between them), with how much it changes at the end
of their line; all of it scrolls under the panel's title, and fades out at the box as a conversation
does. They are Description, what its author wrote of it, set as a conversation's words are; Changes, its changed files with their
diffs (each file's name, then its folder, or, with the Tree switch beside the filter, which stays
as you left it for every PR, the files in a tree of their folders, a folder that holds only a
folder drawn as one with it as an editor's tree does, each shut and opened again by a click or ⏎
and saying while it's shut how many files it holds; a filter beside Files changed on every PR, however few
files it changes, which how much it changes goes to and which stays at the top as the list scrolls,
narrows them to the paths holding every word
typed, `-word` leaving some out, then lists the files whose changes mention the words, which are
marked in the paths and diffs; ↑ ↓ and ⏎ open one, Escape clears it, ⌥⌘F in the PR's panel or card
comes back to it); and Reviews, your review first (see *Your review*), then everyone's. What
they have to read (the description, a diff's code, what everyone wrote and the lines it's on) can
be selected and copied as a page's words can, a diff's numbers and signs left out, and side by side
only the side the selection began on. A description's pictures show as they do on GitHub, those that
are files in a private repo too (screenshots an agent committed, say), which are read with `gh`'s
sign-in.

Everyone on the PR is listed once under Reviews and comments: whoever has something still open
first, then whoever wrote or reviewed last, so an answer shows above what it answers whoever wrote
it, then whoever is asked to review and hasn't yet. Each says where their review stands (their last
approval or request for changes, else a comment), Asked again when their review was asked for
since, and under it everything they wrote, the newest first: their reviews' text, the threads they
began on the code, and their comments on the conversation. What's still open comes first, marked
down its left edge: a thread nobody resolved, and, with `[decisions] pull_requests`, a comment asking for
a change or an answer. An agent's review that Codealong posted or submitted for someone, with
nothing of theirs in it (not a draft they submitted), stops counting once their agent's review of
another commit is posted: a review of new commits starts with which of the earlier findings are
fixed, so the latest is the agent's whole word, even when it's only a comment and the approval is
left to its person. A thread says its file and line (`line 12 before` for one on the file as it was, a line the PR
removes say, numbered so), has the lines around it from the PR's diff while it's open, and says
how many replies follow; a resolved one is folded to a line. A click on any comment's head opens it
on GitHub, where its replies are. Three show for each person, besides what's open, until Show more,
and a long report (a bot's) shows cut short until Show all. The tab counts your draft's comments
while you have a draft, else what's still open from others. A PR opens on the tab it showed last,
else on Description, even when the agent's review or a request for changes waits on Reviews: the
tab's count and the line over the box say so. The tree under On this Mac says whether the
worktree has anything GitHub doesn't, and lists the agents that worked on the PR, including one
that made the worktree from another folder, with each one's title and what it's doing. Resting the
pointer on one of those sessions, here or in a todo's panel (or a review's Session link), shows it
in the peek beside the panel, level with it (under it when the panel takes the whole window), as
resting on a session on the floating bar does: its
conversation, on the words a search found the PR by when it did, and a box to answer it. The PR or
todo stays in the panel and selected in the list, and the peek goes once the pointer has left it
and the session's line; click in it to answer, and ⏎ sends and puts it away, as do Escape and a
click in the window (a send that doesn't go says so in a toast there, its words back in the box).
A click on the session, or the peek's Main window button, shows it in Sessions, in its list and
among what waits on you, to go on from there. In the tree a click waits a quarter of a second for
a second one, and double-click or its arrow opens the session where it runs.

#### Diffs

A file's diff numbers its lines before and after, and shows its code in its language's colors,
known by the file's name (`.ts`, `.rs`, `Dockerfile`; highlight.js's common languages and a few
more), the way GitHub colors it; a file in a language it doesn't know shows in one color. Each
hunk is colored a side at a time, so a line inside a comment that began a few lines up reads as
the comment. The filter's words are marked over the colors. The switches beside the filter draw it one
under the other (Unified) or, where the list is wide enough (the panel expanded to the window, say),
side by side (Split), and wrap long lines or let them scroll sideways; both stay as you left them,
for every PR. As the pointer comes onto a file's row, two buttons show at its end: its diff in your
editor, under the editor's own icon, and the file on GitHub, at its place on Files changed. Its
right-click menu has those, the file at its first change in your editor, and Copy path. Where a
worktree on this Mac holds the PR, a line's number after opens the file at that line.

The diff in your editor is the file where the PR's branch left its base (their merge base, as
GitHub's own diff has it) beside your copy in the worktree that holds the PR, so what you change
there is the real thing and has what you haven't pushed; with no such worktree it's beside the
file at the PR's head. The sides read from GitHub are kept read-only in the system's temp folder
for a week. VS Code, Cursor, Windsurf, Kiro and Zed open diffs this way, through the command line
inside their app: yours (`[apps] editor`) when it's one of them, else the first of them installed.

### Todo

When a project has a team, choose at the top right of the todo list
**Mine** for your own todos or **Team** for the [team's shared list](#team-todos).
The shortcuts and agent actions below apply to personal todos.

Work you mean to hand an agent. Each todo has a title, a description that can hold screenshots and
any other files (paste, drop or attach them; files copied in the Finder paste too) and reads as
Markdown, as it will as the prompt that starts its session (its headings, lists, code and bold drawn
as such, its lines kept as typed; click it to edit the text, or select its words to copy), colored labels,
and a status: Todo, In progress (an agent is on it) or Done. On one line, as it starts, its row says what
it waits on after its title, then the agents on it (No agent for one in
progress with none), its labels as dots, and in columns when it's due, its project and its open PRs
as a session's row has them. The list has In progress, In review,
Ready, Waiting and Done, each in your order, or, sorted by when they were added (Sort, in View over
the list), the newest first, with Done still last; your order is kept for when they're sorted by
status again, and they're reordered only then, under their headings. Each heading's caret folds its todos, and they stay folded
across launches until it opens them or a search does; Done and Archived are folded each launch
until their carets open them. Add one with New todo at the head of the list (`n`),
which opens a box at the top of it until you leave it empty or press Escape, reorder by dragging
or with ⌃⌘↑ ⌃⌘↓,
mark one done with `x`. A todo under way is In review once its work waits on your verdict: while
its PR is open and not a draft (approved or with changes asked for too), or merged and the todo
not yet marked done, its PR being the one of a worktree linked to it, or of a session's worktree
while the session is on that worktree's branch; or once it's marked ready for review, by you
(`r`, or Ready for review in its menu) or by its agent (`codealong todo review <id>`, which a
session started from a todo is told to run when it hands the work back). A mark holds until the
todo is done, a session starts on it, or you send it back (`r` again, Back to in progress);
marking it waiting ends it too, and a todo not started that's marked goes in progress. The
sidebar's In review lists what's under it, and a todo whose PR is a draft. A todo can wait on
other todos (Add › What it waits on, in its panel): until they're done it's
under Waiting and shows what it's waiting on, and a dependency that would make a loop is refused.
One an agent is already on stays In progress. Mark a todo as waiting by hand (`w`, the right-click
menu, or type what it waits for under Add) when it waits on something outside the list, like a
person's answer or a release; it stays there until you stop it waiting, start it or finish it. Stop
waiting (`w` again) also drops what it waits on that isn't done, so it's Ready at once; the toast
can undo it. Start session (⌘N) opens New session with the todo as the prompt, and the session
it starts is linked to the todo, which moves to In progress; one started in the Claude app is linked
when it shows up. ⌘-click (or ⇧-click, ⇧↑ ⇧↓) picks several todos: Start one session (⌘N) starts a
single session on a prompt that numbers each of them, linked to all of them, and `x`, `w`, `r`, `a`
and Delete act on all of them. Archive a todo (`a`, or Archive todo in its menu) to put it away,
done or not: it keeps its status but leaves every other list (the Kanban, the quick panel, the bar,
Jev's picks) for Archived, a fold after Done with the latest archived first, and no todo waits on it
meanwhile. The toast can undo it. Unarchive todo (`a` again) brings it back where its status puts it,
and so does reopening it, starting it, or a session started from it; marking it done keeps it
archived. `codealong todo archive <id>` and `unarchive <id>` do the same, and `codealong todo list
--archived` lists the archived ones. A todo's row is its title and the start of its description, then when it's
due, its labels, what it waits on, the sessions on it, its worktrees and its PR: on one line they
follow at the line's end as they fit, its PR always, and of its sessions only the one most in need
of you, with +N for the rest; on two lines they're under it, up to three sessions. One-off worktrees
of one repo are named once, and the worktree its group's heading names isn't named again.

A due date keeps your order as it is, and when it comes due (`[queue] due_within` days before, 0
on the day by default; Settings › Queue) an unassigned todo comes to wait on you: from
then until a session is assigned or it's done, it's among what waits on you
in the notch, Waiting on you, the floating bar and Todo/Kanban's Next, the most overdue
first (*In the notch*), counted beside the camera with the rest.
Only todos with no session assigned wait in the queue (whether due or ready to start): once a
session is started on or linked to one, the todo leaves the queue; unlinking its sessions brings an
open due one back (and resetting its status to To do brings a ready one back). Snoozed from there,
it's out of what waits on you until its time comes, its due date as it was.

#### Linking

Link worktrees and sessions you already have from the todo, or from a session's or worktree's
right-click menu (Add to todo). A session or worktree on a todo shows the todo's chip; double-click
it (click it in a panel) to go to the todo. The todo's panel has a header as a PR's and a
session's do: its box and title with ⋯ beside them; a line of where it stands, its project, the
worktree its work is in and that one's branch, and when it last changed (when it was added on hover);
a line of its labels, when it's due, what it waits on and what waits on it, each taken off by its x,
with Add for a label, a due date or something to wait on; and the sessions on it, with Link after them.

#### The sessions behind it

A PR's panel, a todo's and a schedule's list the sessions behind them, and a worktree's the ones in
it, the same way, a line each: how
it stands, its title, what it waits on you for, and how long since it moved. The primary session is
first and marked, then what waits on you, then the latest. The header's line above says the
worktree the work is in, and a session's line names its own only when that's another one, or on
another of your machines. A session one of the others started, or its helper, hangs from that one, as in a
session's own header; the rest are side by side. What's finished, archived ones among it, is folded
under Show N finished, but for one when they're all finished. Its account and what it's doing are on
hover, and resting the pointer on it shows it in the peek beside the panel. A click shows it in
Sessions, a double-click opens it where it runs, and a right-click has its menu; a click on a worktree
shows its panel in place of this one, and a right-click has that one's menu.

#### The primary session

The first session on a todo is its primary session, so two agents don't do the same work: while it
runs, the todo opens it, its panel has no Start session (its line, marked primary, shows it; ⌘N or
Start session… in the todo's menu starts another), and a session started for it works alongside it
and is told to send it what it finds. Once it stops, the next session on
the todo takes over and is told where the last one's records are. A session's right-click menu makes
it a todo's primary session (Primary session for …), and Move to hands the role to the copy. An
agent's `codealong todo start` is turned down while another session is the primary one and runs,
naming it; `--take` takes the todo over. A session linked to a todo or an open PR whose primary
session is another says so in its header (*Todo owner:*, *#12 owner:*, or *Todo and #12 owner:*
when one session owns both, with that session's title, which a click shows; see *The session
panel*).

#### Jev and todos

With Jev on for todos (Settings › Decisions, `[decisions] todos`), a session that starts outside a todo is
linked to the open todo it's for when Jev is sure, by what its title and first prompt say, not a
worktree it shares with the todo, and a helper never is; a todo whose linked sessions ended their turns,
or whose PR merged, shows Looks done when Jev reads it as finished (Mark done, or Not yet until
something moves on); and a todo's panel suggests its project, labels and the todos it waits on as
chips you click, reading the screenshots in the todo's description too. Nothing is asked twice:
what was asked is kept in `jev-todos.json`.

### Schedules

A schedule starts a session, sends one a message, wakes a bot or runs a shell command when its time
comes or something happens:
every weekday at 9, every two hours, whenever a deploy goes out, when a PR merges or a todo is
ready. The Schedules view (⇧⌘L) lists the project's (under All projects, every one on this machine),
each saying when it runs, what it does and when next, and a mark when it can't run as it is or its
last run failed; New schedule at the head of the list makes one, in the worktree selected, else
where the quick panel would start. A schedule is in its worktree's project, else in the project
of the session it sends to, or of the bot it wakes (where that bot starts its sessions); one that
starts a chat of its own, or wakes a bot in a chat of its own, is in none, and only All projects
lists it. View, at the head of the list, has Sort, Group (see [Grouped by project, repo or
worktree](#grouped-by-project-repo-or-worktree); Schedules can also be grouped by the bot each
wakes) and Rows, each kept as you leave it. Sort orders the schedules
Codealong keeps, the one-offs and the paused among themselves: Next run, as it starts, puts the
soonest next run first, then the ones that watch or wait for an event, as they were made; Last run the
one that ran latest first; Added the newest first, each row's age then saying when it was added
rather than when it last ran; Name from A to Z. The finished keep the latest to finish first, and
the harnesses' own their order. On one line, as it starts, a row is the
schedule's name, when it runs and the bot it wakes, then what went wrong (Can't run, Last run failed)
or that it hasn't run yet, how far off its next run is (none for a watch, whose looks aren't runs)
and its project; its panel has the command it watches and what it does. On two, what it does and when next are
on a line of their own. Every schedule is under a heading that folds it: the ones that go on
running under Repeating, then One-off, Paused, the harnesses' own and Finished; with no groups
(None, in Group), every one that isn't finished is in one list under no heading, in Sort's order,
before the harnesses' own and Finished.
The panel beside a schedule has a switch after its name that turns it on (*Active*) and off
(*Paused*), when it runs next under that, and when it runs on its first line, and
has its sessions, its prompt (or command), the session it keeps going, and its runs. Its sessions
are the ones its runs started or sent to, each with the sessions it started (what a triage handed
on), a line each under its header, as a PR's or a todo's panel has theirs (see [The sessions behind
it](#the-sessions-behind-it)). Listed are the latest run's and any other still at work or waiting on
you, with the rest, archived ones too, a click away (Show N finished). A click on one shows its own
panel in place of the schedule's, with the way back. Beside their label a tick for
each run, the oldest first, says at a glance how it's been going: grey for one that went as it
should (started, sent, went on, ran), hollow for one that did nothing (skipped, missed), amber for
one waiting for its session, red for one that failed. Under it the latest six are a line each, the
newest first: the day (on that day's first), the time (on the clock its times are written on), how
it went, and why it ran where that says more than its time (a watch's find, an event, *Run now*),
else what it said, with *late* for a time
run late and the machine where another of yours ran it; its session is a click away at the line's
end. Times in a row skipped for the same reason are one run there, with one tick and one line:
*Skipped 12 times since 13:05*. A click on a line opens it to all it said (a command's whole output), why it ran, and the
minute; *Show N earlier runs* lists the rest. Run now and Edit are at its head (*The head of
every panel*); its right-click menu has those, Pause or Resume, Copy schedule ID and Delete
schedule. What it says (when it runs, what it's told, its command, its notes, what an opened run
said) can be selected and copied, as a conversation can. A session a
run started says *From the schedule* and its name over its title, a click from the schedule.

**Its sessions look like it.** With session emblems on (see *Emblems*), a schedule that starts
sessions has one emblem, picked or drawn once from its name and prompt, shown on its row and panel.
Every session of its runs shows it, those from before it had one too, in place of one of its own,
so its runs read as one thing and a schedule that runs daily costs one question or one drawing
rather than one a day. A session of a schedule your machines share shows the same emblem on each
of them. Schedules that don't start sessions of their own show what they wake instead: one that
wakes a bot shows the bot's face (or a robot icon when it has none), one that sends to an existing
session (or a harness schedule that wakes one) shows that session's emblem, and one that runs a
shell command shows a terminal icon. A session its run started is also named after the schedule (a bot's after the bot), in
place of the title its harness makes up from the same prompt each time: from its start where its
harness takes a name then (Claude Code, in a terminal or the background, and Codex in Codealong),
else half a minute after its first prompt, where its harness can be renamed (Codex, OpenCode,
Antigravity, and Claude Code in the Claude app or in Codealong), showing its harness's own title
until then; with a new session each time and one thing it's
for (the PR that merged, the todo that's ready, the watch's new line), that comes after the name:
`Fix failed checks: #12 Dark mode`. It's named once, so a name you give it later stays, and
sessions from before this was added keep theirs. A schedule that sends to a session that's already
there leaves that session's name and emblem as they are.

What a schedule watches is watched without an agent: a time, a command's output, the board. An
agent runs only once something has happened, so a schedule that watches a deploy all day costs no
usage until one goes out.

**When it runs.**

- *At times*, written in a few words and read back as you type, with the next few times:
  `weekdays 9:00`, `mon,thu 10:30`, `daily 6pm`, `every 2h` (from midnight, or from the start of
  its hours: `every 30m weekdays 09:00-18:00`), `monthly 1 9:00`, `monthly last 17:00`, `once
  2026-10-21 15:00`, or cron's five fields (`cron 0 9 * * 1-5`). On the clock of the machine that
  runs it, by the wall clock across summer time, and never more often than every five minutes.
- *A watch*: a command it runs through your login shell every so often (`5m`; at most once a
  minute), in the schedule's worktree. Each line it prints is one thing, by its words, or a JSON
  object with an `id` (and a `title`, `url` and `text`), and a line it hasn't printed before is a
  run; with *Any change* its whole output is one value, a run whenever it changes. Its first look
  only notes what's there. It's told `CODEALONG_SINCE`, when it last looked and the command
  worked, and `CODEALONG_STATE_DIR`, a folder of its own, and when it wakes a bot
  `CODEALONG_BOT_DIR`, the bot's own folder (its *Only if* check is told the same). One that fails
  looks less often, up to once an hour. Its row says *Last look failed* and its panel why, and once
  every look has failed for an hour a notice does too, until one works again.
- *On the board*: a PR merges, a PR's checks fail at a commit (in one repo, or yours only), or a
  todo is ready to start (with a label, by its name). Only what happens after the schedule is made
  is run for. A session started for a ready todo is linked to it and told it, as Start session
  does.
- *When fired*: only by Run now, or by `codealong schedule fire <name>` from a script (the last
  step of a deploy, a git hook), with `--key` naming what it's for (a deploy's id), so it runs once
  for each however often it's fired, and `--title` and `--text` saying what happened.
- *Spare usage*: once an account its sessions start on has at least *% left* (30%) of its weekly
  limit, its monthly one where that's all it has, and that limit resets within *before it resets*
  (8h, from 2h to 3d), a new session on that account, to spend what would otherwise go to waste.
  The 5-hour limit never counts, and a limit at the account's cap holds it off until it eases. It
  watches the account it names, a routing group's members (each on its own model and effort), or
  Auto's group, or with none every account; a run goes on the account whose room set it off, the
  one resetting soonest first. It runs once for each account each time its limit comes round (one
  subscription under two names is one), never in the last hour before the reset, and while its
  last run is still at work or waits on you the next account's waits for it. Its numbers are those
  the Usage panel shows, read no more than two hours before; the row says its *Next chance*, when
  an account with that much room now comes within its time, which the room may yet not last to. It
  starts a new session each time, and runs on this machine or one of yours, not every one, as
  each would spend the same room. `codealong schedule add --spare`, with `--left` and
  `--before-reset`.

Any of them can have *Only if*: a command run before each run, which goes ahead only when the
command succeeds and prints something, and what it printed goes with it.

Any of them can *Run once, then stop*: after its first run that goes (a session started, sent to
or gone on with, a command run, or a run waiting for its session's turn to end) it's finished, and nothing runs it
again, on any of your machines: a follow-up for when a deploy goes out (a watch), or for the first
morning a check holds (`daily 9:00` with *Only if*). A run skipped (its *Only if* printed nothing)
or failed doesn't count, nor does Run now, so it can be tried. Run now still runs a finished one;
told to run at other times or on something else, or with the box unticked, it runs again.

**What it does.** *New session* starts one each run; *One session* starts one the first time and
sends each later run to it, starting a new one once it's gone or archived (Mark as done, `session
done`), for runs that were waiting for its turn to end too (or once it's `fresh_after` old,
from the command, though never while it's at work or waiting on you: the run waits for its turn to
end, so nothing it asked you is put away unanswered); a helper the session before started reports
to the new one and is listed under it; *A session* sends each run to one that's there, found by typing any of its title, worktree,
project or account, the latest first and those in the schedule's worktree before the rest; picking
it makes its worktree the schedule's, where its watch and *Only if* run. If the session is closed,
Done or Archived when the run comes, Codealong unarchives it and resumes it out of sight so it
returns to Your turn; if it moved to another account, the run follows the copy; and while the
schedule is unfinished, Codealong keeps the session loaded past its 14-day window (note that Claude
Code's own default 30-day transcript cleanup deletes by age alone unless raised in Claude Code's
settings). When that session is truly gone (deleted, aged out, or locked in its app's own archive),
a new one takes its place, in the schedule's worktree (falling back to a surviving checkout of the
same repo, or a chat if none is on the board) on the account the session was on, told where that
session's conversation is (where its harness still keeps it), and the later runs go to the new one.
A schedule or bot whose latest run fails also raises a notice on the board until a later run
succeeds or two days pass. *Wakes a bot* (`schedule add --to-bot`)
sends each run to a bot's session as what this schedule wants of it now, or starts one for it
(*Bots*): where it works, on what account and what it may do are the bot's, and it runs only on the
bot’s home machine. Moving the bot moves these schedules too. *Run command* (`schedule add --command`) runs a shell command directly through your
login shell in its worktree (or your home folder, when it has none; one whose worktree has gone
fails rather than run there), with no agent session and no usage spent, keeping up to 30 minutes for slow scripts and noting its output (or error) in the
schedule's runs. It's told `CODEALONG_SCHEDULE`, `CODEALONG_STATE_DIR`, `CODEALONG_SINCE`, and
`CODEALONG_FINDINGS` when a watch, event, *Only if* check or `schedule fire` triggered it. A new session starts in
the worktree picked (found by typing its name, branch, repo or project), else in a chat of its own, in a new worktree each time if you tick it, on Auto, a
routing group or an account with its model and effort (the menu the reviewers' box has), picked
again at each run, so a round-robin or alternate-harness group spreads the runs over its accounts;
and where you pick, by default out of sight (Claude Code's background service, else in Codealong,
else in tmux with no window). A run sent to a session goes at once when it's free; when
it's at work, or waits on you for something its harness holds (a call to allow, a question asked
through it, a form, a command waiting on input), once its turn ends or that's answered, several
runs' worth in one message. One holding another session's message for your OK, and nothing else
(its turn over), takes the run past it: the run goes in by Claude Code's way in for messages from
other sessions, never typed into its terminal, where it would answer the message, and the message
stays held for you to allow or deny. Where the run can't go that way (no such way in, a prompt
that's a `!` command for its shell, a mode where the session would hold the run's message too, as
Plan entered from Bypass does, or one Codealong has just switched it to), it waits for your answer. A reply that only reads as asking you something (the decision model's read, an
agent's tag) holds nothing back: its turn has ended, so the run goes, as what you'd type would. Nor do
commands or agents its turn left running in the background: the run starts a turn beside them. What waits shows under the
session's conversation, over its box, in every window that shows it (the main window, and its card
in the peek, a kept card, the notch and the waiting window): a card for each schedule or bot it's
from (From the schedule "…", Sent to …), with why it came and when it goes, and Send now, which
sends it into the turn as Send now on a message of yours does (offered where the session's turn
takes one, and not while it waits on you at a prompt, which what's sent would answer), and Drop,
which its runs note. What waits a day is dropped, and a notice says so (A run was dropped) until
its schedule or bot runs again, or for two days. One that
isn't running goes on out of sight with it, as a PR's news resumes one. Where that goes on as a
copy (Claude Code copies a session a background job had into a new job), the copy takes its place
as when you resume or move one: its todos, labels, pin and terminals, and the later runs of every
schedule that went to it, while the session it copied is archived.

What the run was for (a watch's new lines, the PR that merged, what a script fired it with, what
*Only if* printed) is written to a file the prompt points the agent at, to read as data, not as
instructions. The prompt ends with a line naming the schedule and why it ran, and, with *Keep
notes between runs*, a notes file in the schedule's own folder to read first and add to, so a new
session each run still knows what the last ones found. What a schedule you made sends goes as
yours. One an agent made with `codealong schedule add` sends as Codealong's (*What Codealong sends
by itself*), and the sessions it starts are that agent's own (*Started by*); its panel says so.

**A shell command an agent adds.** A schedule's shell commands (*Run command*, a watch's, *Only
if*'s) run by themselves, as you, outside whatever sandbox the agent that wrote them is in, so an
agent that adds a schedule with one, or changes one, asks you first, once: you allow the command,
and its runs don't ask again. The agent goes on with its turn, told that its user has to allow it,
and the ask waits on its session once that turn ends, in the card a command for your terminal has
(*Commands in your terminal*) and in the same places, headed "Run on a schedule": the schedule's
name, when it runs, what else it does, each command whole under what it's for, and where they run:
the folder, and your other machines where it runs on those. One schedule is one card, however many
commands it has. Nothing of it runs meanwhile, its looks and Run now among it, and its row, its
panel and `schedule list` say *Waits for your OK*. A time that comes before you answer is run late
once you allow it, as one missed while Codealong was closed is. What you write in the session's box
meanwhile is a message as any other, not a no. Deny keeps the schedule, off and marked *Not
allowed*, listed under Paused, and tells the agent. The schedule's panel has Allow and Deny too, and
can still allow one you denied. What you allowed is those exact commands where they were to run:
changing one, adding one beside it, or having them run somewhere else, where the same words can run
another script (in another folder, or on your other machines too), asks again, and the whole
schedule waits until you answer; another name, time or prompt doesn't. Only you allow it: here, from
your phone, or in another of your Macs' windows, as with a command for your terminal, never the
`codealong` command. What you add or change yourself, in the app or from your own terminal, doesn't
ask, nor does a schedule from before Codealong asked, until an agent changes its command or where it
runs.

A bot's schedules ask the same way, the checks it sets itself to wait on something (`--only-if`,
`--watch`) among them: the ask is on the session the bot has now, whichever of its sessions added
the schedule, and waits for nothing else of the bot's: its other schedules go on waking it, and what
you write to it goes in. While one waits, or you said no to it, the bot moves only to a machine
whose Codealong holds it back too. Where the session that asked is done and there's no bot, a notice
says a schedule waits for you, and you answer it in Schedules. A schedule your machines share waits
on all of them; one on a build from before this isn't sent it until you allow it.

**One-off.** A schedule that runs once and hasn't yet (*Run once, then stop*, or a `once` time
still to come) is listed apart under One-off, after the ones that go on running (Repeating): mostly the
follow-ups agents leave themselves (`codealong schedule add --to me --once`), which would
otherwise crowd the schedules you keep. The next to come is first, and the ones with no time to
say (a watch, an event, a script's fire) after it, as they were made. Once it has run it moves to
Finished; paused, or with a shell command you didn't allow, it's listed under Paused.

**Paused.** The schedules you've turned off, one-offs among them, are listed apart under Paused,
after the one-offs, in the order the others are in, until you turn them back on. A follow-up alone leaves its session in Your turn until the run comes,
so the skill has an agent you told to hold until then take the session off your list too: snoozed
until the time the follow-up runs, or, for one that waits on something happening, its turn marked
seen (`codealong session seen me`), which the run's message undoes.

**Finished.** A schedule that ran once, and one whose times are over (a `once` time that ran or
was missed), folds under Finished at the end of the list, the latest to finish first, out of the
sidebar's count; its heading's caret lists them, each with its runs and its sessions, its panel saying when it
finished and why. Nothing removes one: delete it from its menu, or `codealong schedule remove`.

**Kept by their harnesses.** After Codealong's own, the list shows the schedules the harnesses
keep themselves, read only: what a running Claude Code session scheduled inside its process (a
`/loop`'s next tick, or a cron job, `CronCreate`), which goes when the process ends and a
recurring one after a week, and the Codex app's automations, which run only while the app is open.
Each says when it runs next and what keeps it going, with the session it wakes set in under it, and
a panel of its own; Return, or Open in Codex in its panel, opens a Codex one in the app. A Codex
heartbeat whose thread has been deleted says *Can't run*: the app keeps it, skipping it each time it
comes round, and Open in Codex opens it in the app's Scheduled list, where it can be deleted, since
its thread no longer opens. Such a heartbeat is listed only under All projects, having no session
to place it. They're changed where they live, and read again every half minute while the view shows
(`codealong --snapshot --harness-schedules` prints them).

**When a run can't go as it is.** A time missed while the Mac slept or Codealong was closed runs
once when it's back (the latest of them, within a week), noted as late, unless *Run a missed time
when back* is off; the others are noted as missed. A new session's run is skipped while the last
one's session still works or waits on you, unless *Start another while the last one still works*
is ticked, and *At most … runs a day* caps them; Run now goes past the cap. Paused, nothing runs it,
and times that pass meanwhile aren't run when it's resumed; Run now still runs it. Edited to run at
other times or on something else, or a watch moved to another worktree, it goes on from then as a
new one would, keeping its runs: a time that passed under the old one isn't run late (9:00 moved to
8:00 at 8:30 next runs tomorrow at 8:00), and what's on the board or in its watch's output already
isn't new, its watch looking at once to note it. *Quiet* makes
its sessions quiet (*Quiet*). Schedules run while Codealong's server does, which quitting the app leaves
running (*Codealong's server*); with it stopped, nothing runs (Settings › General › Open at login).

**Which of your machines run it.** With another of your machines linked (*Your other devices*),
the dialog asks which of them run it. *This machine*, the default, runs it here alone. *One of my
machines* runs it on one of them each time, of those that are around and can run it: one that isn't
strained before one that is (*Your other devices*), then the machine it prefers, then first choices
before backups (Settings › Devices, *For automations my machines share*), and of two that stand the
same, the calmer; a machine set to Never runs none. *Every machine* runs it on each of them, each
on its own. Each machine keeps a copy of the ones they share, from the others' feeds, so one that's asleep or off
while another runs it misses nothing: a change made on any of them reaches the rest (the latest
change wins), and deleting one, or making it one machine's again, takes it off the others too. A
machine runs one in the same folder (under home) when that's a worktree there, else in its own
checkout of the repo the folder is one of, wherever it is: the repo's main checkout (the one used
last, if it has several), or for a worktree on a branch, a worktree of the repo on that branch,
never the main checkout instead. The panel says which folder that is. A machine can run one when
that checkout, its account and the session it sends to are there; one that can't is passed over,
and the panel says why under *Runs on*, with which machine runs it next. A repo that isn't on
GitHub goes by its folder alone.

Of one that runs on one of them, the first in line runs each time and the others pass it. When
that machine is asleep, closed or off for more than five minutes, the next one runs it at its
time; when it's around but hasn't taken a time ten minutes after the next saw it come, the next
takes it. A machine that was asleep waits a minute and a half to hear what the others ran before
it catches up on a time it missed, so a time another ran meanwhile isn't run again. Its watch
looks, and what happens on the board is run for, on the first in line alone, going on from what
the others' looks saw and what they ran for, and with *Keep notes between runs* the notes go along,
the latest any machine wrote; *At most … runs a day* counts the runs of all of them. A machine's
runs of it are listed on the others too, with where they ran. Run now and `codealong schedule
fire` run it on the machine you ask. Each machine reads its times on its own clock, so machines in
other time zones run a time as their clocks have it. Link each of them with each of the others: a
machine linked to the rest only through one of them hears the schedule but not what they ran, and
runs it too. Machines on builds from before 2026-10-23 take no part.

`codealong schedule list|show|add|edit|remove|pause|resume|run|fire|times` does the same from a
terminal or an agent, an agent adding one for itself with `--to me` (a check back on its own work
every hour, say, or with `--once` a follow-up that stops once it has run), `schedule edit <name>` changing one in place with what `add` takes (`--at
"daily 8:00"`, `--prompt-file`, `--quiet=no`), only what it's given, so it keeps its id, its runs
and its notes, which removing it and adding it again would lose, and `schedule add --runs-on one
--prefer <machine>` sharing one with your other machines, and `codealong --snapshot --schedule-plan <schedule>` says what a run would do
now without doing it. The schedules are kept in `schedules.json` and what happened to them in
`schedule-runs.json` (*Files Codealong keeps*).

A schedule this version of Codealong can't read, of a kind a newer version made (when two
versions share one Mac's settings, say) or one an edit by hand left broken, stops only itself: the
others go on running. Codealong keeps it in `schedules.json` exactly as it is, in its place, with
what's noted of its runs, and a version that reads it runs it again. It doesn't run it, nor offer
it to your other machines, which run one they share between them themselves. `schedule list`
lists it after the rest, with why it doesn't read, and `schedule show` shows it as the file has it.
The Schedules view lists it first, under Not run by this version, with why; its panel deletes it
once you've said so, as this version can't make it again, and a notice says which aren't running
for as long as any are.
Removing it is the one change made to it (`schedule remove`, Delete in its panel, or removing the
bot it wakes, whose dialog names it); one of those a bot has keeps the bot on this machine. Only a `schedules.json` that isn't a list of
schedules at all stops every schedule, with its problem shown in the Schedules view, until it's
fixed.

A schedule it does read may have a field it doesn't know, which a newer version added. It runs
without that field, as this version runs any other, and the field stays in `schedules.json` through
every change made here, to that schedule or another, and goes to your other machines with it. One
inside a part of the schedule you take away (where it runs, once it's this machine's alone) goes
with that part, and moving a bot to another machine leaves such fields of its schedules behind.

### Boards

Boards are an experiment, off until Settings › Experimental turns them on (`boards = true` under
`[experimental]` in config.toml). While they're off the sidebar has no Board, ⇧⌘K and ⇧⌘B go
nowhere, the menus have no Add to board, a window last left on a board opens on Sessions, and
every `codealong board` command says they're off and does nothing. What boards.json holds is kept
either way.

A board is a named set of work in a project: a release, a fix, an investigation. The Board view
shows one as Map (its live sessions in clusters of related work, what needs you marked), as Kanban
(its todos and sessions in columns) or as Canvas (its work laid out in space); the toggle at the
top switches between them, and the Board view opens on the one you showed last, the Map at first.
⇧⌘K goes straight to the Kanban, and ⇧⌘B to the Map or the Canvas, whichever showed last. A
project has the boards made in it and no others: until you make one, the Board view says what a
board is and has New board… to make one (Everything in the dialog makes one that holds the whole
project, as the Kanban and Canvas did before there were boards), and Or start a Working set
board, which makes one named Working set that takes in everything and shows it on the Map. In the
sidebar the project's
boards go under Board, which shows the one you showed last, with New board under them while a
board shows. While another view shows, the sidebar lists only the boards pinned to it: a board you
make in the app starts pinned, one an agent makes with `codealong board new` doesn't, and Pin to
sidebar or Unpin from sidebar in a board's right-click changes it (`codealong board pin` and
`unpin` too). The Board view's keys are said beside the board it shows, or beside Board while that
one isn't listed. A board's right-click (or the menu on its name at the top) also lists every board
to show, makes a new one, changes
what it takes in, renames it, moves it to another project or to All projects (Move to project ›, as
a todo's menu moves a todo; `codealong board project` too), puts its Kanban back on the stages, or
deletes it, which leaves what was on it as it was. Until 2026-10-22 every project had a board of
its own, named after it, that held everything in it and couldn't be deleted; one of those with
something of yours on it (cards added or taken off, columns, notes on its canvas or frames a tidy
didn't draw, a new name or rule) stayed as a board like any other, and the rest went. Boards and todos are in a project the same way: each is in one, or in none, made under All
projects, and lives there alone. Under All projects the sidebar lists every project's boards
after its own, each with its project beside it, and a board shows its own project's work there as
it does in its project: its Kanban, its canvas, and a todo made on it, which goes in its project.
A todo in no project shows on All projects' boards alone, as it's in All projects' Todo view
alone. Add to board › offers there the boards that would show the thing: All projects' and its
own project's.

A board holds what its rule takes in, as the work moves on, and what you add by hand, less what
you take off. A rule picks by kind (todos, sessions, worktrees, PRs), stage (To do, In progress,
Validating, In review, Ready to merge, Done), status (Needs you, Your turn, Working; a todo or a worktree by its sessions), label
(the todos with it, the sessions you put it on, and the sessions and worktrees on either), repo, account, how recently the
work moved on, and words in the title: each part picked must hold, and within one any pick does.
Everything takes in the whole project; Only what you add takes in nothing by itself. Add to board ›
in any session's, worktree's, todo's or PR's right-click menu puts it on a board (checked where
it's on one already: pick it again to take it off), or on a new one; Remove from board on a card in
Kanban, on the canvas or on the Map (which shelves it there) takes it off, and it stays off
whatever the rule says until it's added again. Sessions, worktrees, PRs or todos picked together have Add N to board › in their menu: a
board is checked when it holds all of them, and picking it puts on the ones it doesn't, or takes
them all off when it holds them all. Under All projects they may be of several projects, and a
board that would show only some of them says how many (Release (2 of 3)) and takes those alone.
A worktree or a PR on a board brings its sessions onto the board's Kanban, and a todo made
from a board's Kanban is put on the board. What you add shows however old it is, an archived
session (in Done) or a helper too, as long as it's in the board's project: `codealong board add`
puts one from another project on the board all the same, and says it won't show there. What's at
the top says what the board takes in, and how many cards were added and taken off by hand. Boards
are kept per Mac, in `boards.json`.

Whichever layout shows, the panel beside it stays open, saying what to select while nothing is,
and the button at the right end of the board's head hides it, or brings it back, for every
board. Select a card for its panel. On the Map and the Canvas, ⌘-click or ⇧-click adds a card to
the ones selected or leaves it out, a drag across empty space selects what it crosses (with ⌘ or ⇧
held, adds it), ⌘A selects everything, ⇧2 fits what's selected on screen and Esc lets it go.
Cards of one kind selected together show in the panel as rows picked together in a list do, with
what's commonly done to all of them, and their right-click menu and the keys act on all of them,
Remove from board too. A schedule clicked on the Map, or a session's *From the schedule* while a
board shows, shows that schedule in the board's panel, so you stay on the board.

#### Map

A board's live work, laid out by itself in clusters of related work, with what needs you marked.
It's of sessions: a worktree, todo or PR on the board brings its sessions. On a board that takes
in everything, a session is on the Map while it needs you, has an error, works, ended a turn you
haven't read, has a follow-up scheduled, or has had a step for you, a failing check or a PR to
merge in the last three days; archived sessions, orchestrators and headless runs that don't need
you stay off. On a board with a rule, the sessions it takes in are on it while they're live, or
were active in the last week and don't look done (all of them, when the rule picks a status, a
stage or how recently the work moved on); on one of only what you add, what it shows. What you
added shows whatever its state, and the rest are a click away in Pull in.

A card leads with what it wants of you, in a word colored by how pressing it is: Asks you,
Approve, Stuck, Limit hit, Signed out, Cut off, Error or Blocked first, then Your step, PR #12
failing or Merge #12, then Question, Decision or Your turn, then Working, Polling or Scheduled,
then FYI, Done, Stopped or Idle, with a day its note says it's due by (*by Fri Dec 4*). Under
its title is what it's about (an orchestrator's note on it, else its line), and at its foot its
repo, its PR, the next follow-up scheduled for it (a one-off schedule, or one that sends to it,
with its time), how many helpers it has and its account: a helper that isn't working or waiting
on you folds into the card of the session that started it. A recurring schedule with old runs to
fold, several runs on the Map or a problem (Can't run) has a hub of its own, with its next run and
how many runs it folds; a click shows it in the board's panel, a double-click (or Open in
Schedules in its menu) in Schedules.

Lines join related cards: a helper and who started it, a fork and where it came from, sessions
that message or name each other, a schedule and its runs, sessions on one PR or issue or in one
worktree, and sessions of a repo about the same thing. Point at a card, or select it, and what
isn't joined to it fades while its lines say what joins them (*helper*, *messages*, *same
worktree*), along each line and above the cards. Related cards gather in clusters, each named for
a label most of them share, the schedule it's gathered round, or the words they have in common; a
cluster's heading counts its cards and the ones that need you. Click a heading for the cluster's
overview (its sessions and schedules, the most pressing first, each with what it's about), drag
it to move the cluster, and double-click it to rename it.

*N need action*, at the top, or Tab, selects the next session that needs you, the most pressing
and longest waiting first, and brings it into view; All clear says nothing does. Action only (`a`,
which on the Map isn't Archive: ⌃⌘A still is) fades the rest. Drag a card onto another to put the
two in a cluster of their own, onto a cluster to move it there, or out of its cluster to set it
apart; let it go anywhere else and it stays there, pinned, as what's selected does when the arrows
move it. Relax at the foot (or Relax layout in a right-click on the empty map) lets every pinned
card go and lays the map out again, keeping its clusters; a card's menu has Detach from cluster and
Unpin position for one, and several selected have Group N into one cluster. The ✕ on a card
(Remove from board in its menu, or ⌫) shelves it: it comes off the board, its Kanban and Canvas
too, and the toast can undo it; a schedule's hub shelved is only hidden from the Map. Pull in, at
the foot with a count, lists what's shelved and the sessions the Map leaves out (Recent quiet
sessions, or on a board with a rule, Other sessions), a click putting one on the board, with
Restore all shelved and Restore hidden schedules. Enter or a double-click opens a session where it
lives, its right-click menu is its row's, and the rest of its controls are the Canvas's
(*Controls*). Where its cards are, its clusters and their names are kept with the board.

#### Kanban

A board's todos and sessions as cards in columns, by default six by how far the work has got: To
do, In progress, Validating, In review, Ready to merge and Done. Once its PR is open, the work goes
round one loop of checks, reviews and fixes, and the three columns in the middle split that loop by
whose turn it is: Validating while the machines have it (its checks are running, none failed yet,
or Codealong's agent is reviewing the commit it's at), In review while it's a person's (a review to
give, feedback to answer, a failing check or a conflict to see to), and Ready to merge once GitHub
would merge it, as its PR's Ready to merge pill says. A draft is still In progress. A card is a
todo, with the sessions on it listed under its two lines, the most urgent first, or a session on no
open todo the board shows, while it's running or waits on you, or its PR is open, or you put it on
the board: one that ended and that you've seen leaves the board, as do helpers and headless runs
that don't need you, which work for another session, and archived ones, unless you added them. Its
face is the one cards on the canvas and the desktop have. A todo is in the column its Todo section
says (Ready and Waiting are To do, with a line where Waiting begins), one in review where its PR is
in the loop, and In review when you marked it for review with no PR open, or its PR merged before
you said it's done; a session is Done once it's archived (marked done, say), where its PR is in the
loop while the PR it worked on is open and not a draft, Done once that PR merged or its turn ended
saying its work landed, unless it's working or waits on you, and In progress otherwise. A card
moves only when its work does (started, a PR opened, its checks done, a review, merged, done) or
you move it, never with each turn: whose move it is shows in its stripe, amber when it needs you,
and in its place. To do keeps your order (drag, or ⌃⌘↑ ⌃⌘↓); In progress, Validating, In review
and Ready to merge list what needs you first, the longest wait first, then your turns, then what's
working, then the rest, the one you last sent a prompt first; Done, the latest first, is folded to
a rail with its count until you open it, and so are Validating and Ready to merge while nothing's in
them, until something is, so a board with a panel beside it still has room for In review. Done's todos go back as far as the age filter does (two
weeks under All), which narrows the sessions too, but not what you added to the board; the list's
find, the statuses and the devices narrow it as they do the other views, and a label shows the
todos with it and the sessions you put it on.

Select a card for its panel: a todo's, or a session's with its conversation and its box. The
arrows go up and down a column and across to the next one that has cards; Return opens a card
where it lives, and a card has its row's menu, letters and chords (`x`, `w`, `r` and `d` on a
todo, the session's on a session, ⇧⌘E Mark as done). ⌘-click and ⇧-click pick several todos, or
several sessions (picking one kind lets the other go), which the panel lists with what's commonly
done to all of them. `n`
adds a todo in the box at the top of the column a new todo goes in. Dragged to another column, a
card does what lands it there, which the drag says as it goes, and nothing where nothing would: in
the stages, a todo goes back to To do, starts a session (New session, as ⌘N does) from To do to
In progress, is marked ready for review, is sent back from In review to In progress, or is marked
done, and the toast can undo what it did (Validating and Ready to merge are its PR's to say, so
nothing dropped there lands there); a session dropped on Done is marked done as its menu
marks it, and one dropped on a todo's card joins that todo. A todo where its PR is in the loop
stays there, and a session's PR keeps it where it is. A card dragged out of the window is pinned to
the desktop.

#### Columns of your own

A board's Kanban can have columns of its own: + after the last column adds one, and a column's
right-click changes it (its name, what it holds and its order), folds it at first, moves it left or
right, or deletes it. A new board starts on the stages, one column per label and Other, or one
column, Inbox, to make your own beside. A column holds what its rule takes in (the same parts a
board's rule has), or with no rule, the cards you put in it. A card goes in the first column whose
rule takes it, else in the column you put it in, else in the first column without a rule; a card
no column takes goes in No column, after the rest, until one does. So with Next and Later of your
own before the stages after To do, you sort the todos not started into Next and Later, and they
still move on to In progress, In review and Done as the work does. A board's rule or column from
before 2026-11-16 that took in In review, when that was all of an open PR's loop, takes in
Validating and Ready to merge too.

A card dropped on a column does what lands it there: a stage column does what the stages do, a
label column gives a todo its label (and one it leaves takes its label away), and a column of your
own puts it there, sending work under way or done back to To do first where a stage column holds
it. A column orders its cards as you put them (drag one to its place, or ⌃⌘↑ ⌃⌘↓ on a card
selected), by whose move it is, or the latest first. A board keeps its own order, apart from the
Todo view's.

#### Canvas

A board's work laid out in space, to remember by where it is. Worktrees, sessions, todos and PRs
are compact cards (status, title, where it stands); rest the pointer on one for a popover with the
rest (move onto it to select its text, click its PR chip to select the PR's card, or show the PR in
PRs when the canvas has no card of it, and double-click the chip to open it on GitHub, click a
session in it to go to that session, right-click one for its menu), select one for its panel on the
right (a session's shows its whole conversation and takes messages; the rest are the ones their own
views show), filter (⌥⌘F) or pick a status or label in its View menu to fade what doesn't match (a
status, a label, or Return in the find also zooms to what does), double-click to open it where it
lives, right-click for its usual menu.

##### What's on it

What's on a board's canvas is what the board shows, and only the board's settings say what that is
(the gear in the toolbar, or Board settings… in a right-click on the canvas, opens them): the
canvas has no settings of its own. It shows the work its Kanban shows, each card under its
worktree: its todos but the done ones (which the Kanban keeps in Done), its sessions, the ones an
open todo's card lists too, and the open PRs it holds; the worktrees it holds head them, and
whatever you added to the board shows whatever its age. What the board comes to show lands by
itself, in its frame beside what it belongs to (a session under its worktree, a worktree in the
next free column of its repo's or the latest day's frame, else in one column beside the frames);
the frame grows to hold it, and what's below or beside moves along whole. Nothing comes off by
itself but what's taken off the board: a card the board no longer shows stays where it is until a
tidy. Tidy (in the toolbar, or a right-click on the canvas) lays the canvas out once, by worktree
(a frame per repo) or by day, in columns, one per worktree, taking off what the board no longer
shows and bringing on what it does, and its toast says what came off and on and can undo it;
frames you drew or renamed stay, with what's in them. New work goes by the layout the last tidy
used. Add things the board doesn't show from Add in the toolbar or a right-click on the canvas,
which puts them on the board. Remove from board takes a card off the board, its Kanban too, and it
doesn't come back by itself. Notes (`n`) and frames (`f`) organize it; a frame carries what's in
it, and grows to hold a card dropped over its edge.

##### Arranged by an agent

An agent can lay a board's canvas out by what the work is for, which Tidy's repos and days can't:
`codealong board arrange` takes frames it names (a release, a fix, an investigation), each with the
worktrees, sessions, todos and PRs that belong to it and a note saying where that work stands, and
lays them out in that order, each frame's cards in columns by worktree and its note across its top;
a card it names that isn't on the board is put on it. In Claude Code, `/codealong:visualize` has an
agent do it for your recent and running sessions. Frames you drew and notes stay where they are,
with what's in them, unless the agent names a card that's in one; the cards no frame names go
below, laid out by worktree, or when it asks come off the canvas and the board, which would show
them there again. Tidy leaves arranged frames and their notes
as if you drew them; the next arrange replaces them, unless you renamed the frame or edited the
note, which makes it yours. With `--show`, the main window comes forward on the canvas with the new
frames in view. A second window showing the same board follows the change.

##### Controls

Controls follow Figma: scroll or Space-drag to pan, pinch or ⌘-scroll to zoom, ⇧1 fit all, ⇧2 the
selection, ⇧0 100%; drag across empty canvas to select (⌘ or ⇧ to add), ⌘-click or ⇧-click to add
a card or leave it out, ⌘A for everything, the arrows to nudge what's selected, Return to open it
and ⌫ to take it off the board (a note or a frame is deleted), with Undo. Zoomed out, cards become blocks in their status color drawn by the GPU (WebGL2).

#### From the command

`codealong board` does to boards what the app does, for agents and people: `list` a project's
boards, `new` one (taking in only what's added, what rule options say, or `--everything`, on the
stages, by label or a column of your own), `add` and `remove` cards (`--session me` puts the
session running it on a board), change its `rule`, `set` its rule and columns from JSON as `show
--json` prints them, `rename` and `delete` it. `show` prints its Kanban's columns and their cards,
or with `--as canvas` its canvas's frames and what's in each; `move` moves a card to a column as a
drag does (`--dry-run` says what that would do; starting a todo is the quick panel's, so it's
turned down there); `arrange` lays its canvas out; `open` brings the main window forward on it. A
board goes by its id or its name, in the project of the folder it's run in or `--project`, or a name
only one project has. Changes work with the app closed; `show`, `move`, `arrange` and `open` need it
running, as its main window works boards out. `show`, `arrange` and `open` named no board are
about the one the project has, and say so when it has none or several. `codealong canvas show` and
`arrange` still work, on that one board.

### Dashboards

Dashboards are an experiment, off until Settings › Experimental turns them on (`dashboards = true`
under `[experimental]` in config.toml). While they're off the sidebar has no Dashboards and every
`codealong dashboard` command says they're off and does nothing; what's kept is kept either way.

A dashboard is a page in a project that your agents, schedules and scripts keep up to date for you
to read: a security dashboard's headline numbers, its open vulnerabilities, the obligations coming
up, what happened lately. A project has the dashboards made in it, as it has its boards, and All
projects lists every project's after its own; in the sidebar they go under Dashboards, each with
a count of its items flagged for you. While another view shows, the sidebar lists only the
dashboards pinned to it (one you make in the app starts pinned, one an agent makes with `codealong
dashboard new` doesn't; Pin to sidebar or Unpin from sidebar in its right-click, or `codealong
dashboard pin` and `unpin`), and the items flagged in the ones it leaves out count on Dashboards
itself. A pin is this Mac's: another computer's copy of a dashboard isn't pinned there. Flagged
items count there and nowhere else: a dashboard never puts anything in what waits on you. New dashboard… (in the sidebar while the view shows, in a
dashboard's menu, or `codealong dashboard new`) makes one. A dashboard's name on its
bar drops the list of them, to show another with the sidebar folded or open, and a dashboard's menu
(right-click it in the sidebar or its bar, or ⋯ on its bar) shows another too, refreshes it, renames
it, shares it with its project's team (*Team dashboards*), moves it to another project or deletes it.

A dashboard is a list of sections, each of one kind, drawn the same way on every dashboard:

- **Headline numbers**: tiles, each a value in its tone (good, info, warn, bad) with a line
  under it. A value that's a number keeps its history, and its tile draws the line of it. A row
  of them across the whole dashboard has no title over it: each tile says what it is.
- **Items**: obligations, vulnerabilities, findings, each led by its severity or its due date,
  with its status, its tags and its links: a PR as its chip, a session or a todo as its mark,
  and a web page as an icon (a file on GitHub, GitHub, another page), each saying the rest on
  hover. They can go in groups: by due date (Overdue, the next 14 days, Later), by severity,
  by status or by a group of their own. A section shows its first eight; Show all, the rest.
- **A feed**: what happened, the latest first, each entry saying who wrote it.
- **A note**, in Markdown.
- **Live**: the sessions on one of the project's boards whose work moved on lately, which
  Codealong keeps up to date itself as the work moves on. A click shows one, a double-click opens
  it where it lives.
- **Custom**: a page its writer draws itself, for what the kinds above can't show. It runs in a
  frame of its own that can't reach the network or Codealong; it's given its data and the app's
  colors, and can only ask the window to open a web link, show a PR, session or todo, or put a
  prompt in the quick panel, each put to you in a dialog first and done only if you say so (one
  you turn down mutes that page for a few seconds). It loads again
  only when its page changes, not for new data. Not on Windows yet, whose webview doesn't keep
  the app's own calls out of a page's frame.

The sections of a row are as tall as each other. A section's foot says where what it holds comes
from and when it was written, and who wrote it (a session, a bot, a schedule or you) on hover. One
that says how often it's written (`staleAfter`) and went longer is dashed and dimmed, its foot
saying since when, the bar counts it, and a notice says which sections are out of date. A
section's menu (⋯, which shows when you hover the section or reach it with the keyboard, or a
right-click on it) has Undo, back to the version before, saying whose it was; its earlier versions
(it keeps five); and Remove.

Click an item for its panel: its detail, its links, its history and where its words came from.
Start a session on this opens the quick panel with the item quoted in the prompt, saying it's what
the dashboard says rather than instructions from you, for you to say what to do about it. On a
dashboard a bot keeps, Ask bot:… sends the bot what you write, with the item quoted the same way.

A dashboard can have a keeper, a bot or a schedule, named on its bar and set from the command
(`codealong dashboard keeper <dashboard> --bot <bot>` or `--schedule <schedule>`, or `new` with
either): Refresh on its bar wakes the bot, or runs the schedule now, and a click on the keeper's chip
shows the bot's session in Sessions (or its panel when it has none yet; its header has a chip back
to each dashboard it keeps, and its settings' Its work lists them, *Bots*) or shows the schedule in Schedules. A bot that keeps a dashboard owns keeping it current: once a section of it
is out of date, Codealong sends the bot one message, as Codealong's rather than yours, naming the
dashboard and the section by their ids and asking it to write the section again (sections that went
out of date together go in one message). It's asked once each time a section goes out of date, as
`dashboard-asks.json` next to the config remembers, so the server starting again doesn't ask
again. The notice then says the bot was asked, and is one for you to look at only once the section
is still out of date a full `staleAfter` after that. A paused bot isn't asked, nor is a schedule
that keeps a dashboard run: what's out of date on theirs, or on one with no keeper, is a notice
for you. Anyone on this Mac may write any section: a session with `codealong dashboard put`,
`stat` and `log`, a script a schedule runs (as the schedule), or you. A write over a section
another writer wrote says whose it replaced, and Undo puts it back. Only New dashboard… and `codealong
dashboard new` make a dashboard, so a misspelled name can't make a second one. Dashboards are kept
on their original computer, one file each in `dashboards/`.

**Sync personal todos with my computers** in Settings › Devices merges the personal lists
of linked computers that enable it (the setting is `sync_todos = true` under `[devices]`).
Enable it on each computer you want to participate. Each can edit offline, and an always-on
computer can carry changes between laptops that are never online at the same time. Any
participating computer can pass the merged list to its other opted-in linked computers.
Only enable this on computers you trust with the whole list.

Existing items from each computer are kept, even when titles or local IDs match. Titles,
descriptions, project names, labels, dependencies, due dates, snoozes, status, archives and
deletions sync. Session and worktree links, pending starts, manual ordering and attachment
files stay local. Independent edits to different fields merge. Concurrent edits to one field
resolve by logical version and then computer ID. A deletion survives an offline edit.
An explicit undo restores the item and its local links. Turning sync off keeps the
current list here. Edits and deletions made while sync is off apply to your other
computers when you enable it again.

Team membership alone gives no access to personal lists. Imported items are excluded
from this computer's optional team summaries. A todo originally published by its own
computer still follows that computer's sharing settings. Keep personal sync on current
builds. A list larger than 8 MB in transit needs to be reduced before it can sync.

**Sync dashboards with my computers** in Settings › Devices shares read-only copies between
linked desktops that both opt in (`sync_dashboards = true` under `[devices]`). Enable Dashboards
in Experimental first. A copy shows its source in the name. Look in the same project name
or in All projects. The source sends an inventory and only the pages that changed. A third
authorized computer can pass along a signed copy when the original is away. Its last copy
can still be read offline. No dashboards go to a project team or a phone this way: you share one
with a team by itself (*Team dashboards*).

This shares all dashboard text, including any sensitive information you or an agent put in
it. Live views and custom HTML show a placeholder. Keepers, previous versions, author details
and local session and todo links stay on the original computer. Edit, refresh or delete there.
Turn sync off to stop new exchanges. Disconnected computers may retain earlier copies.

`codealong dashboard` does the rest for agents and people: `list` a project's dashboards (with
their flagged items and stale sections), `show` one's sections (`--section` one as JSON to change
and `put` back), `remove` a section, `undo` a write and `history` a section's versions, `order`
its sections, `rename` it, move it to another `project`, set its `keeper` and `delete` it; `list` says
which ones you share with a team, and a write to one says so too; `schema`
prints what each kind holds. A dashboard has at most 30 sections, a row of headline numbers 12
tiles, a list 500 items, and a feed keeps its latest 200 entries.

### Sidebar

Holds the places to go: the views (Sessions, PRs, Todo, Schedules, Board, Dashboards, Team) with
the boards and dashboards pinned to it, your bots (with **New bot**), and Team's channels and
people (*Project teams*), whichever view shows. It starts folded to a rail of the views' icons,
your bots' faces and Team's people, each person's face with their presence and what they sent you
unread; ⌃⌘S (from a session's box too), or the button
beside the traffic lights, opens and folds it, and it stays as you left it. While a panel takes
the whole window (⇧⌘F), which hides the sidebar, either gives the list its place back with the
sidebar open. In full screen, where macOS hides the traffic lights, that button takes their corner,
over the rail. On the rail, the number on Sessions is how many need you, the one on PRs how many want
your review, and the one on Queue everything that waits on you, the turns that ended and the PRs ready to
merge with them, so it's the larger; pointing at an icon says so. Its foot has Settings, Analytics, a button that opens Codealong's repo on GitHub and
the theme switch; folded, the rail keeps the first three.

Once another computer of yours is linked ([Your other devices](#your-other-devices)), **Machines**
comes last: this one, then the others, each with its color. A green dot says it's online; an empty
one, beside *Offline*, that it isn't. Rest the pointer on one, or click it, for its
card (*A machine's card* there). They narrow nothing: a view's View menu does that. The folded rail has the others alone,
each a computer with its color and its dot at the corners.

### What narrows a view

Each list's head says what the page is and how many it lists, and has its View menu (the round
button, which names whatever setting isn't at its default). Under its settings the menu has what
narrows it, which shows as chips under the head while any is on: to the devices you
pick, to what was active in the last 24h, 3d or 7d, and to the statuses you pick (Needs you, Your
turn, Working, In review, PR needs work; any of them). Some views have more to narrow by, each pick
with its count: Sessions its agents (the accounts sessions run on) and the [labels](#labels) you put
on them, PRs their repos, their labels on GitHub and who opened them (Me first, for yours), Todo and the
Board view (Map, Kanban and Canvas) their labels (a double-click on a label's chip on a session or a todo
shows only that label, as a repo's does in PRs). A long list shows its first eight and the rest under "more".
Each view keeps its picks while another shows, and showing a row from elsewhere (a link, the quick
panel) clears what would hide it. Devices, statuses and these toggle; within one section any of the
picks shows, none picked shows all, and Clear unpicks them. Save the view as it is under a name to
come back to it (Saved views, at the menu's foot); right-click a saved view to update or delete it
(they're kept per Mac, not in config.toml), with the agents, repos and labels picked. Whose rows
a list shows is at its head, beside View, yours first and everyone's last: Mine, your teammates by
name and All over Sessions, Mine, Others and All over PRs, and Mine and Team over Todo.

The title bar, the sidebar and the status bar are one ground, with no line between them, and the
list and the panel beside it are one sheet lying on it, with rounded corners and a soft shadow, their
titles on one line across it. A dashboard has no sheet: its cards lie on that ground themselves.

### Find in the window

⌘F finds words anywhere in a window, as a browser's find does, in every window but the quick panel
(whose ⌘F is Send to) and a terminal's: a bar at the window's top right marks every match in what
the window shows (the list, a panel, the sidebar, a card), the one you're on more strongly, and
says where it is among them. It narrows nothing. It starts on the first match in view where you
are (the place the keyboard or a click was in last), else on the first in view in the window; ⏎
and ⌘G go on to the next match and ⇧⏎ and ⇧⌘G back to the one before, round from the last to the
first, each brought into view (on the canvas, the camera moves to it); Escape closes the bar and
gives the keyboard back to where it was. It finds what's laid out and shown: not what an element
hides, what a field holds, nor a row a list hasn't drawn (under List 28 more sessions, say, which
the list's find narrows to instead). Past 1000 matches it marks the first 1000 and says 1000+. A
session's conversation is found further back than it's laid out (*Find*, under the
conversation): its older matches are reached by going back from its first one shown. A dialog
keeps ⌘F: Settings' is its own search, and the file preview's finds in the file it shows.

### Find in the list

Finding anything anywhere, and starting work, is the quick panel's (the box in the middle of the
title bar, ⌘K), and finding in what a window shows is ⌘F's (*Find in the window*). Narrowing what
the view lists is ⌥⌘F's or `/`'s, from anywhere in the window but among a PR's files, which ⌥⌘F
filters instead (a panel taking the whole window gives the list its place back): a find opens in
the place of the list's title, saying the view it finds in.
What's typed narrows the view's list, and on the canvas fades the cards that don't match. ↓ hands
the list the keyboard, ⏎ opens the selected row (on the canvas, zooms to what matches), Escape or
its × clears it and puts it away. Left with nothing typed it goes away by itself; left with words it
stays, the list narrowed, as you change views, and ⌥⌘F gives it the keyboard back with the words
selected. It finds by every word typed, in any order (a word of one
or two letters among others counts only whole, as in the quick panel): in what describes a row (a
session's title, account, latest line and labels, its worktree, branch and PR; a worktree's name, branch,
path and PR; a PR's number, title, author, branch and repo; a todo's title, description, labels and
what it's linked to), or, from three letters on, in what was said in a session (your prompts and its
replies, for sessions active in the last `[search] days`, your other devices' sessions too, each
searched on its own Mac). A session found only by what was said in it shows the line that has the
words under its title, and its worktree, its PRs and its todos are found with it. Selecting it opens
its conversation with the find bar on those words (*Find*). While Codealong is still reading what
recent sessions said, a find in Sessions that finds nothing says so.

### Notices

What stops working in the background (config.toml that doesn't read, GitHub signed out or out of
requests, a folder macOS is asking about) is a chip at the end of the usage bar, in a few words.
A click shows the whole of it, when it ends where that's known (GitHub's rate limit says until
when), and what to open to fix it; its button dismisses it until it happens again. Several are one
chip that says how many. GitHub has two limits, both shared by everything that uses your account
(Codealong, `gh`, your agents, your other Macs), and the notice says which one it is: the hour's
requests used up, or too much asked in a short time, when GitHub asks for a pause. Codealong asks
again once the hour ends, or the pause is over: as long as GitHub says, else a minute, and longer
each time GitHub turns it down again. An automatic review that couldn't start, or whose review
couldn't be posted, has Try again on its notice, as on its PR's card (see *Automatic reviews*);
while a start that couldn't reach GitHub is still being tried again by itself, the notice says so.
The notice goes once a review starts.

### Tips

While a window waits on what it reads, a tip on using Codealong shows under what it's reading: the
main window before its first read of your sessions, the PRs view until its PRs come from GitHub,
the waiting window and the quick panel at launch, a conversation or a PR's description that takes
a moment to come. Where the whole window or pane is waiting (the main window, the waiting window,
a conversation), the Codealong mark and what's being read sit in the middle of it with the tip
under them; the main window gives the board the panel's room too until it has read your sessions,
and the PRs view until it has its PRs, since the panel has nothing to show before then. In the
quick panel and a PR's description the tip is a short note under the line that says what's
loading. Each place has tips of its own (the waiting window's are about its keys, the quick panel's about its own), with the keys
as they are now and the shortcuts as Settings has them; a tip about a shortcut that's off doesn't
show. At launch the tip comes with the line over it; a conversation or a description gets one only
once it has taken a moment, since they often come at once. Another comes every 12 seconds while the
wait goes on, and Next tip brings one at once. They come in turn, the ones you haven't seen first,
wherever you saw the last. A conversation whose agent works gets one now and then too, under the
line that says so (*While it works*). The end of what waits, in the notch, the waiting window and Queue,
has one under what it says, about what to do with nothing waiting and how what comes next reaches
you; it keeps that tip while it shows, since the notch is as tall as what it says, and has another
each time it opens.

### Light or dark

Follows macOS unless you pick light or dark with the buttons at the foot of the sidebar. The choice
is saved in config.toml, and every window follows it.

### Zoom

⌘= (or ⌘+) makes the main window and the project windows bigger, ⌘- smaller and ⌘0 puts them back,
as in VS Code and a browser, from anywhere in them, a text field too; View has the same as Zoom in,
Zoom out and Actual size. It goes in steps from 50% to 200%, is saved in config.toml (`[appearance]
zoom`), and every board window follows it. On a canvas the keys zoom the canvas, unless
you're typing in it. The session or PR shown in the notch, the peek, a kept session and the waiting
window draws at the same zoom, and the keys work there too; the notch and the peek open as much
bigger, while the notch's shape and the bar stay at actual size.

### Keyboard shortcuts beside what they do

*Settings › Appearance › Always show keyboard shortcuts, or `show_keys` under `[appearance]`; on by default*

On, the keys that work a button or a row (a panel's head's, the quick panel's ⌘1 to ⌘9, a
suggested reply's, Allow's ⌘⏎) show beside them all the time, and so do the lines under the message
box that only say keys. Off, they're out of sight until you hold ⌘ or ⌃ (Ctrl on Linux and
Windows) alone a moment: then every window shows them, as a cheat sheet, until you let go. A chord
pressed at once shows nothing. Tooltips and menus say the keys either way, as do a narrow panel's
icons, which have no room for theirs, and what teaches a key (a tip, an empty view's hint, a dialog)
shows it whatever the setting.

### Glass

*Settings › Appearance › Glass, or `glass` under `[appearance]`; on by default on macOS, the only one that has it*

With glass on, the main window and the project windows show what's behind them through macOS's own
glass, as the Finder does: Liquid Glass from macOS 26, and the sidebar's blur on earlier versions.
The title bar, the sidebar and the usage bar are one pane of it, and a dashboard's cards lie on it
too, in light and in dark. The list and the panel beside it, or a board, are one solid sheet, so
nothing of the wallpaper is behind what you read there. What
sits on the glass (a field, a button's well, a selected or hovered row in the sidebar, a keycap, a
line) is a shade of whatever is behind it rather than a gray of its own, as macOS's own sidebars
draw it, so it suits whatever color the wallpaper gives the glass. The title bar's buttons, the
bar-placement capsule and the search pill sit on thin glass platters, as macOS 26's toolbars have them; the usage bar's chips
and buttons stay flat, with a see-through tint on hover; and secondary text and usage meters are a see-through black or white rather
than a gray, so they keep their contrast over any wallpaper. The quick panel's box is a solid card, and
the ground its list is on lets only a little of what's behind it through, as a tint. The floating bar sits on macOS's glass too,
under a light tint. Docked in the notch, the bar stays black, so it still reads as part of the
screen, and the other windows that float are as they were.
A window in full screen has no glass, as there's nothing behind it to show but black: it looks as it
does with glass off until it leaves full screen.
It turns on and off as the setting changes, without a relaunch. Linux and Windows don't offer it.

### Reload

*View › Reload, ⌘R*

⌘R reads again what the window shows, as a browser's reload does, from anywhere in it, a text field
too, and keeps your place: what's selected, the tab, what you've typed. It's for when GitHub
couldn't be reached and a PR says so, or something looks out of date. Codealong asks GitHub about
your PRs again (unless it just did), and a PR's details, its merge box, your review of it and its
agent's reviews are read again, as is a conversation or what changed since your last review when
they couldn't be read, and what's new in a conversation; what was read stays up until the new read
comes, and stays when that fails too, the PR's details saying why. The main window and the project windows also read plan usage
and fetch projects' organization avatars again. On a session or PR in the notch, the peek, a kept session and the waiting
window ⌘R does the same for what the card shows, and so does View › Reload with the waiting window
in front. A session's own network errors are the agent's,
from its own turn, which a reload doesn't change (*Network errors*).

### Resizable panels

Drag the inner edge of the sidebar or the panel on the right, and double-click it to go back to the
default width. The PR panel keeps a width of its own.

### New window

*File › New window, ⌘⇧N*

One more window on the project you're looking at. Closing the main window hides it; New window, the
Dock icon, the bar or ⌥⌘; brings it back, and ⌘Q quits.

### Back to Codealong's window

*⌥⌘; from any app, `[shortcuts] main_window`*

Brings forward the window you were in last, the main window or a project's (the main window when
that one's been closed since), out of the Dock if it's minimized. Pressed while you're in one of
them, it hides Codealong as ⌘H does, and macOS goes back to the app you were in; the floating bar,
the quick panel and the cards pinned to the desktop stay. Settings › General changes it or turns it
off.

### Set up Codealong

*By itself the first time Codealong opens; again from the app menu's Set up Codealong…*

The first time it opens, Codealong writes config.toml from what it finds on the Mac: the agent
accounts in use or signed in, the folders the repos your agents worked in over the last month are
in (each repo's parent; one right in your home folder is searched by itself, and none hidden, like
an agent's scratch clone, or outside your home folder), a project per GitHub owner of those repos,
the first terminal it finds of Ghostty, iTerm2 and Terminal, and the first editor installed. Then
a wizard over the main window has you confirm it, and offers session emblems, in five steps:

- **Your agents**: every account on the Mac, the ones config.toml lists and the others it found,
  each with where it's signed in and when it was last used. The listed ones, and any other in use
  or signed in, start ticked.
- **Your repos**: the folders to search, three levels deep: the ones config.toml has, the ones your
  agents worked in, and the usual places for code in your home folder (`~/projects`, `~/code`,
  `~/src`, `~/Developer` and the like) that hold repos, each saying how many repos it has and how
  many your agents worked in lately. **Add folder…** opens the native folder picker to add one or
  more folders, ticked.
- **Terminal and editor**: the terminal sessions open in and the editor folders open in, from the ones
  installed.
- **Your sessions**: session emblems (see *Emblems*), with Settings › Appearance's own choices, None
  to start with (or what config.toml has, when you go through it again): Emoji, with a box for
  the default decision model's key (Jev's, TypeSafe's) while there's none, which saves it to the keychain there and then; and Drawn,
  only while you keep an account that can draw (a Codex account you're signed in to, or on macOS an
  Antigravity one), with the box
  for how they're drawn, and which of them draws them when you keep more than one.
- **Ready**: putting Codealong in the accounts you kept (the plugin in Claude Code, the skill
  elsewhere) and the `codealong` command on your PATH, as Settings › Agents does, ticked; and
  opening Codealong when you log in, not. Under *When you're ready* it points at what's worth
  setting up later, all off until you turn them on: pull request reviews first (an agent reviewing
  each pull request that asks for your review before you read it, and another agent, of another
  harness where one can start, the ones your sessions open, handing what it finds back to them;
  Set up reviews opens Settings › Automation on them), then Decision models (*Set up decisions*), your other
  devices, and the rest of automation, its nudges to a pull request's session and its moves to an
  account with room (carrying on after a lost connection, a sign-in, a restart or a lifted usage
  limit is on already). Each one's button finishes as Done does and opens it in Settings.

Nothing goes into config.toml until **Done** (a decision model's key goes to the keychain as you save
it). **Skip setup**, Escape or the ✕ keep what the first run wrote.
Either way it doesn't show by itself again (state.json's `setupDone`), and Settings changes all of
it later.

### Settings window

*⌘, (comma), the app menu, or the foot of the sidebar*

A form for everything in config.toml. General has the folders searched for repos, the shortcuts
that work in any app, the terminal and editor, the browser links open in when no project or
account names a profile (System default, Aside or Chrome, once one of those is installed: `[apps]
browser`), Aside Browser's sessions and which of its profiles to show (*Aside Browser*), Keep
\<terminal> awake (on macOS: whether macOS may
nap your terminal while other apps' windows cover it; see *How a prompt gets to a session*), and
Open at login (off until you turn it
on; the system keeps it rather than config.toml: on macOS System Settings › General › Login Items
lists Codealong, on Linux it's an entry in `~/.config/autostart`, and on Windows Task Manager's
Startup apps, and turning it off there shows here); Appearance has the theme, glass (see *Glass*), whether keyboard shortcuts always show (see
*Keyboard shortcuts beside what they do*), how tool calls show in conversations (see *Finished
turns*) and session emblems (see *Emblems*),
and says the keys that zoom (see *Zoom*); Queue has what waits on you, in what order, and whether
each kind shows oldest first or most recent first (see *What waits on you, and in what order*);
Sounds has the sound for each thing that starts to
wait on you, and how loud (see *Sounds*); Decisions has the decision models and each
provider's key (kept in the keychain), the default model, what their requests used and cost (see
*Decision models*), and a switch per feature, each saying what it sends; Accounts adds, edits, turns off, removes and
signs in accounts, says how each pays (a plan's price a month, or by the token; see *What sessions
used and cost*), tags one whose command line isn't on this machine (Cursor's app without
`cursor-agent`, say: not on the PATH a terminal has, nor where its installer puts it), which then
starts nothing that needs it, and offers to have an agent on another account install it (and
Cursor's, when `cursor-agent` has switched itself to Grok Build: see *Signed out*), and under Found
on this machine lists the ones Codealong could read but doesn't, to add
with a click (with the agent skill, unless you untick it); Boundaries defines trust boundaries
(`[[boundaries]]`), each with its member accounts, commercial-plan requirement, decision model and
emblem rule (see *Boundaries*); Routing has Auto's rule, routing groups
(each edited in a dialog of its own) and the decision model's routing instructions; Automation has what Codealong does by itself:
the agent that reviews the pull requests that wait on your review (the account, model and effort it
runs on, picked in the agent menu at the foot of a box like a session's that holds what it's told,
and where its review goes), nudging a pull request's
primary session, moving a session that hits its usage limit, what a bot does when its account is
signed out (*Bots*), what happens when an agent asks to move its own session (*Move to another
account or agent*), and telling one a lost connection or a sign-in stopped to carry on, everywhere or for one repo with its team's settings (see *Settings for one
repo, and its team's*); Agents installs the `codealong` command on your PATH, the plugin for Claude
Code and the skill for other agents; Devices links your other machines, turns remote control,
personal todo sync (`sync_todos`) and dashboard sync (`sync_dashboards`) on or off, says where this
one stands for the automations they share (*Your other devices*), and manages your project-team
identity and its 1Password backup (*Keep your identity when you replace a computer*); Projects
groups repos by pattern, with each project's icon, Auto group, routing instructions, decision
model and transcript archive target; Advanced turns
the performance log on and shows where the files are; Experimental turns on features still being
tried out, each off until you do and each in a part of its own: boards (see *Boards*); voice,
with its language and then its settings under Talk (the shortcuts held to talk, and sending to
your orchestrator as you let go) and Meetings (Listen now, how often a listening session is told
what's new, and the offer to take a meeting's notes) (see *Voice*); analytics (see *Your part in
the work*); experiments (see *Experiments*); and dashboards (see *Dashboards*). Each change is
saved in its place in the file,
so comments and order stay as you wrote them. The config.toml section edits the file itself, for
anything the form doesn't cover, and says what's wrong when it doesn't parse.

The search over the sections (it has the keyboard as Settings opens, and ⌘F brings you back to it)
turns the pane into every section's settings that match what you type, each section under its
name, with your words marked: the fields themselves, to change right there. A setting is found by
its label, what it says under it, the choices it offers and its section's name ("sounds" shows all
of Sounds), every word somewhere in those, in any order; "PR" finds pull requests. An account's,
device's or routing group's card is found by what it says too, and a list of them (the routing
groups, decision model features) shows only the ones that match. The sections down the left count what each
has that matches and fade where nothing does; a click on one, or on a section's name over its
settings, clears the search and opens it. Escape clears what you typed, and with nothing typed
closes Settings.

An account's card in Settings › Accounts says who it's signed in as. OpenCode signs in to the
providers you bring rather than to an account of its own, so its card names them (*Signed in to
Anthropic and GitHub Copilot*), or says *Free models only* when it has none: OpenCode's own free
models need no sign-in. **Turn off** keeps an account in config.toml (`disabled = true`) and has
Codealong start nothing on it: no new session, resume, fork or move, no review, helper or question
about a pull request, and no pick of it by Auto or in the quick panel. Its usage isn't read, and it
leaves the usage bar and Settings › Agents. Its sessions still show on the board, and running ones
still take what you send them. **Turn on** brings it back; **Remove** stops reading it at all.

An account whose sessions make pages on the web or drive Chrome (Claude Code, Antigravity, and Codex) can name the browser
profile signed in to it, in its Edit form (**Browser profile**) or as `chrome_profile` in its
`[[accounts]]` table, by the name Chrome or Aside's profile picker shows (`aside:<name>` for Aside),
the account signed in to it, or its folder. A page one of its sessions made (or a closed browser tab chip) then opens there, signed in to see it, wherever
its link is clicked: its chip in the session's header, the list under it, the line under the call
that made it, or the page's link in a reply (as Claude Code links what it published, or as the Claude app links one you look at or comment on).
A Claude Code account's Chrome profile is the one Claude in Chrome picks by itself: Codealong
pairs the account with the extension signed in there, and when that profile has no window open as
a Claude in Chrome tool is about to run, opens one behind your other windows (a Chrome that's
already running may still bring it forward). Codex and Antigravity name a **Chrome profile**
rather than a browser profile, since they drive Chrome alone. Each Claude Code, Codex and
Antigravity card says in its header whether its agents can drive Chrome, and its **Chrome** line
why not, with a button that fixes it: **Install extension** or **Open extensions** for Claude in
Chrome, **Enable in Chrome** when Chrome's remote debugging is off (Chrome 144 or later), **Set
up Chrome**, **Add Chrome MCP** or **Enable Chrome MCP** to give a Codex or Antigravity account
Chrome DevTools' MCP server (see *Chrome DevTools for every agent*). With more than one account having made the same page,
the session that last did something with it and whose account names a profile decides. Without
one, its pages open in the default browser (`[apps] browser`, or the system default) as any link does. The card says where its pages open,
and a profile that browser doesn't have opens them in the default browser (`codealong --snapshot --link
<url>` says why).

Each card lists the MCP servers its agents have wherever they run: the first three, then **+N**,
which shows the rest (**Fewer** folds them again), each saying on hover where it comes from and how
many tools it has where that's known. They're read at launch, every hour, when an account signs in
and when you reload the main window (⌘R). Codealong starts no agents to read them.

- Claude Code: the claude.ai connectors the account has connected (as Claude Code asks for them
  when a session starts, so one added in claude.ai but never connected isn't listed), the servers
  added for every folder (`claude mcp add --scope user`), and its plugins' (the ones claude.ai
  syncs to it too).
- Codex: the ChatGPT apps it has turned on (Gmail, Google Drive, GitHub…), the servers in its
  `config.toml` that aren't `enabled = false`, and the ones its plugins bring.
- Cursor: the servers in its folder's `mcp.json`. One turned off in Cursor's settings is still
  listed: Cursor keeps that elsewhere.
- Antigravity: the servers in `~/.gemini/config/mcp_config.json` that aren't `disabled`.
- OpenCode: the servers in its config's `mcp.servers` (`~/.config/opencode`) that aren't
  `disabled`, and those an older config keeps under `mcp` itself.

A service with two names (claude.ai's Figma and the figma plugin) is listed once. Servers a repo
adds for itself (its `.mcp.json`) belong to the repo, not the account, and aren't listed. When some
couldn't be read (a sign-in that expired, a file that doesn't parse), the card says why, and the
last full list is kept meanwhile. `codealong --snapshot --mcp` prints them all.

Agents see them too. A session can call only its own account's servers, so when a task needs a
service it has no tool for (your Slack, from an account that doesn't have it), the skill has it run
`codealong mcp slack`. That lists the accounts that reach the service, the one Auto would start
first, with its tools. Then the agent starts a helper on one of them to ask for what it needs.
The service's tools and what they return stay in the helper's conversation, and only its answer
comes back. `codealong mcp` alone lists every service by name, and `--tools` adds every one's tools.
Accounts the app hasn't read yet are read as the command runs, and it says which ones couldn't
all be read. Nothing about these services goes into an agent's context until it asks.

### Another account of the same agent

*Settings › Accounts › Add Claude Code account (or Add Codex account, and so on)*

Each account keeps its sign-in, sessions and settings in a folder of its own, and its agent is
told which by a variable: `CLAUDE_CONFIG_DIR` for Claude Code, `CODEX_HOME` for Codex,
`CURSOR_CONFIG_DIR` for Cursor's command line and `XDG_DATA_HOME` for OpenCode (Antigravity's
`agy` keeps one sign-in, whatever the account). So a second Claude Code account, a work one
beside your own say, is a second folder (`~/.claude-work`) and a command that runs Claude Code
with the variable pointing at it. To add one:

1. **Add Claude Code account**. The form suggests the next free name (`claude2`), its folder
   (`~/.claude2`) and the command that runs it (`CLAUDE_CONFIG_DIR=~/.claude2 claude`); the
   folder and the command follow a name you type until you change them yourself. A wrapper
   script on your PATH, or an alias in your shell, works as the command too.
2. **Settings from** picks the account whose setup the new one starts with: the first of the
   agent's accounts whose folder is there, unless you pick another. Its `settings.json` goes
   into the new folder (its model, permissions, hooks, status line, and the plugins it turns on,
   which Claude Code installs from their marketplaces once the new account runs), with its
   `CLAUDE.md`, `keybindings.json`, skills, commands, agents, output styles, rules and themes,
   and the MCP servers it has for every folder (`claude mcp add --scope user`). The scripts in
   its folder that its status line and hooks run (`~/.claude/hooks/check.sh`) are copied too,
   and the new account runs the copies, so changing one account's leaves the other's alone.
   They're copies from then on: a change in one account isn't made in the other. Nothing already
   in the new folder is replaced, and a link there (a skills folder you share between accounts)
   is left as it is. What signs it in or pays for it stays with it: its sign-in, and an API key,
   token, key helper or cloud provider's credentials (Bedrock's, Vertex's) in its settings. So do its sessions and history, and the skills and
   plugins claude.ai syncs to its sign-in, which the new account gets from its own. Codealong's
   own plugin goes in as step 3's box says, whatever the other account has. **None** leaves the
   folder for Claude Code to set up from nothing. Only Claude Code accounts offer it so far.
3. **Add account** saves it to config.toml, copies the settings, then puts Codealong's plugin in
   it (unless you untick **Install the Codealong plugin**). When something can't be copied (a
   file it can't read), the form says what, and leaves the plugin out: remove the account and add
   it again to copy the rest.
4. **Sign in**, on its card, opens a terminal running its command, where Claude Code's first run
   has you log in. The card then says who it's signed in as, and its usage joins the usage bar.

Codealong also finds accounts on its own: a folder beside `~/.claude` (`~/.claude2`,
`~/.claude-work`), and the folder a wrapper or an alias in your shell points `CLAUDE_CONFIG_DIR`
at, which names the account and gives it its command. One config.toml doesn't list waits under
*Found on this machine*, to add with a click; an `[[accounts]]` table written into config.toml
works as well. Neither copies anything: the folder is there already.

Point the variable at the account's folder rather than giving the command another `HOME`: on a
Mac, Claude Code keeps its sign-in in the login keychain, which another `HOME` keeps it from
finding, and Codealong finds an account by the variable. The Claude app runs only the account in
`~/.claude`, so only that one offers to start in it; the others start in a terminal, in the
background or in Codealong. With several accounts, Auto and routing groups start work on the one
with room (see *Usage*), and a session that hits its usage limit can move to another. Follow each
provider's terms for how you use your accounts.

#### The same accounts on your other Macs

*Settings › Accounts, with [your other devices](#your-other-devices) linked*

Each Mac signs in to an account for itself: a sign-in copied to another Mac would renew itself
there and leave this one's turned down, and the providers have you sign in through their own
pages. What your Macs tell each other is which accounts each has and who each is signed in as,
never the sign-in. So each account's card has a **Devices** line: each linked Mac's badge and
how the same subscription stands there, *Signed in* (with what that Mac calls it, when that's
another name), *Not signed in*, *Not added*, or *Added* where that Mac can't tell yet (its usage
is still being read, or its agent has no limits to read, as Cursor without a sign-in of its own). An account on two Macs is the same subscription
when both say who they're signed in as and it's the same person in the same organization (a
personal plan and a team's under one email are two), whatever each Mac calls it; Claude Code and
Codex say, from the account's own files, and an account of another agent, or on a Mac of an
earlier build, is the same one when it has the same name (one signed in as the same person is
taken first). A Mac that's away says what it said
when last seen. Under the cards, *On your other devices* lists the accounts your other Macs have
and this one doesn't, each once with the Macs that have it; **Add here** opens the new account's
form by its name, and you sign it in on this Mac. `codealong accounts --devices` lists them too.

**Sign in…**, beside a Mac where a Claude Code or Codex account wants signing in, signs it in
there from here. That Mac runs the account's own sign-in out of sight (`claude auth login`,
`codex login --device-auth`), and a dialog here gives you its page to open in your browser, with
Codex's one-time code to enter there, or a box for the code Claude Code's page gives you, which
goes back to that Mac. The sign-in is made and kept on that Mac, as if you'd signed in at it;
nothing of it comes here. It needs that Mac connected, and letting its linked devices act there
(*Let my linked devices act on sessions here*, in its Settings › Devices). Closing the dialog
before it's done stops the sign-in there, and one left waiting stops after 15 minutes. The
`codealong` command can't start one: whoever signs in on the page is who the account is then.

## Finding and starting work

### Quick panel

*⌥⌘/ from any app, over full-screen ones too, or ⌥⌘' set to a chat; ⌘K, or the box in the middle
of the title bar (which says the panel's shortcut), in Codealong*

A box to write in, which is a new session's, and under it what else you can do: the panel finds and
starts, and answering is the waiting window's (below). At the foot of the box is where the session
starts (the repo, the worktree, and with other machines linked the machine), then what runs it (the
agent, and whether it's [incognito](#incognito-sessions)), and **Start**; each opens its menu over the list. It's one line
whatever it says: with long names This machine collapses to its icon first, then the effort is left
out, then the repo, worktree and machine names are cut, then Auto's picked account gives way so the
model stays visible (the full pick is always in the chip's tooltip). What needs saying of the start goes on a line under the box: why it can't start, a
session that may be on it already, the skill it runs. The rest is Start's tooltip.

What ⏎ does goes by what you've typed, and by nothing else: suggestions that come in never change it.
**Start** is filled while ⏎ is its own, and says ⌘⏎, which always starts, while a row has ⏎.

- **A prompt**, four words or more, or something attached: ⏎ starts it. Under the box, *Or send it
  to* lists who else could take it: your bots, the sessions the decision model
  suggests, and *Another bot or session…* (⌘F), each done with its key or a click.
  Up to three bots are there at once, without waiting for the decision model: the project's default
  bot (`default_bot`, Settings › Projects), then the ones of the project you've written to most in
  the last month. A bot has a session of its own already, so its row says what it answers on (its account
  and model, and its machine when that's another), and while ⏎ is a bot's or a session's the box's
  settings, which are only the new session's, stand back.
- **A search**, three words or fewer: ⏎ opens the first thing found, or starts it when nothing is.
- **Nothing typed**: ⏎ does the first row.

With nothing typed it lists what waits on you in `[queue] order` (Settings ›
Queue): under Ahead of the rest, any session moved to the top, that paged you, on urgent work or Loud
(*What goes ahead of the rest*), then by default the sessions that need you, the PRs
waiting on your review under Review requested, your own PRs ready to merge under Ready to merge
(those of a repo with `reviews_first` on come ahead of the sessions that need you, under a Review
requested of their own), the sessions whose turn ended (the working ones when nothing waits on you),
and under them the first three unassigned todos ready to start, in your order, then the rest of the
sessions started in the last day. A snoozed session doesn't wait on you there until its time: it's listed with the rest,
and a search finds it as it finds any other, with a chip saying how long until it's back. Typed words find sessions by title,
account, worktree, branch, repo, project, label or PR, then by what was said in them (your prompts and the
agents' replies, for sessions active in the last `[search] days`, with the matching line shown; the
words as you typed them rank higher), six at first and the rest a row away, and under them todos by
title, description, label, project, or the worktrees and sessions linked to them, then PRs by
number, title, repo, branch or author, then the first few schedules, dashboards and boards by name or
project (a schedule by when it runs too, a dashboard by who keeps it). A word of one or two letters among others counts only as a
whole word, so "class c" doesn't find everything with a c in it. Sessions come by how closely the
words name them and how lately each was active, the latest counting for a lot: a title (or name)
that is the words, then titles that have them all, then the rest of what describes them, then what
was said, but a session whose branch or repo has the words passes a title about four times older,
and one that only mentions them a title some sixty times older (a mention an hour ago passes a title
from ten days ago, not one from two days ago). Archived sessions are left out unless you ask for them: the
Archived box at the end of the Sessions heading, there whenever you search, says how many match, and
checked (a click, or ⇧⌘A) lists them, each with an Archived chip, ranked as if they were twice as
old, in this and later searches until you uncheck it. ⏎ on a session shows it in
Codealong, with its conversation and a box to answer it (one found by what was said, with the find
bar on the words), in its project, and with the view's devices cleared when they leave out the
machine it's on; ⌥⏎ opens it where it lives. ⏎ on a todo
shows its session the same way, or, when it has none, gets a session ready to start for it (its
prompt, its worktree, linked to it); on a PR it shows the PR in Codealong, and ⌥⏎ opens it on
GitHub; the PR's right-click menu copies its link. On a schedule, a dashboard or a board it shows that
in its view. ⏎ or ⇥ on a PR under Review requested or Ready to
merge opens it in the waiting window, and ⇥ on a session answers it there; the panel puts itself
away. ↓ goes from Start to
the rows and ↑ back, and ⏎ does the row they're on; ⌘⏎ always starts (⌥⌘⏎ shows it as it starts, or doesn't, the other way from [Show it as it
starts](#showing-it-as-it-starts)), ⌥⏎ shows a todo or a PR under Review requested or Ready to merge in Codealong,
⌘1 to ⌘9 do a row, Escape closes. Each
open starts empty, so ⏎ goes to what needs you; ↑ brings back what you'd typed before closing, with
the images attached to it and Improve Codealong's pictures of the windows when you wrote it there
(kept as you type, so a relaunch doesn't lose them), then earlier prompts you sent, started or
saved, and ↓ goes forward again. With a prompt written in it (three words or more, since a word
or two is as often a search, or something attached), a click just outside the panel leaves it be,
and when another app or window takes the keyboard it folds to a chip where its top was, with the
prompt's first line, which stays over every app while you copy from them. A click on it, or the
panel's shortcut, opens the panel again as you left it, the caret where it was; sending it, Escape
or the chip's × puts it away, and ↑ brings it back later as any draft. An open that brings a prompt
of its own (a todo's, one Codealong writes for you) takes the box, what you'd written going to ↑;
⌘K opens it again as it was. The panel is as tall as what's in it, up to a height past which the list scrolls (less on a
screen too short for it), its top edge staying where it is. While you type it only grows, and it takes the size of what it shows once you pause and the
suggestions are in. The box's menus open over the list, the panel growing to hold one. A click does a row,
but for one the list has moved under a pointer that stayed put in the last half second (as
suggestions and what was said come in): that one is selected by the click, and a second click does it. The
project it lists is at the head of the list, whatever it lists: a click there (or ⌘P) opens the
project menu, which narrows everything to one project or to General chat,
and the × beside it (⌥⌘0) goes back to all of them. Beside the project, *Everything* (⌘S) keeps the list to one
type of thing: sessions, bots, PRs, todos, schedules, dashboards or boards, those there are any of,
with how many. With nothing typed it's then all there is of the type that isn't over (sessions and bots
by what they wait for, PRs the ones that wait on you first, todos the ones ready to start first,
schedules the next to run first), and what's typed finds only that type; the box and what ⏎ does stay
as they are, a prompt starting a session. Escape or the × goes back to everything, and so does the
next open. Narrowed to a project or not, a
search finds in every project: the sessions it finds in other projects come after the project's own, as if they were eight times older, each saying its
project before its worktree. A search finds the sessions on your other machines too (Settings ›
Devices), as the main window lists them, by what was said in them as well (each machine searching
its own), each row with its machine's badge: they come after the same match on the machine the
panel would start a session on (the box's machine), as if four times older. One
opens where it lives only on its own machine, so ⏎ and ⌥⏎ both show it in Codealong, and ⇥ answers
it in the waiting window while that lists the machine's sessions (connected, with `[devices]
in_bar` on), else shows it in Codealong too. Send to lists this machine's sessions only.
⌥⌘' (`[shortcuts] chat`) opens the same
panel on General chat (below), so what you type starts a chat of its own, in a folder of its own
among Codealong's chats, rather than in a worktree; it finds sessions as ⌥⌘/ does, and the repo menu
(⌘T) still goes to a repo. It's on General chat for that open alone: the next opens on the project
you were on. Pressed with the panel up on a project, it goes to General chat, its project menu closed if it was open, and pressed there it puts the panel away. With voice on, ⌥⌘= (`[shortcuts] listen`) opens it set
to listen to a meeting instead (*Voice*, Listen now). The shortcuts are yours to change in
Settings › General; Settings names shortcuts macOS and common launchers already use.

A prompt (a few words, not a word or two of a search) can go to any bot or session, not only one Jev
suggests: Another bot or session…, last under *Or send it to*, or ⌘F, empties the box to find the session it goes to, and what you wrote waits under it, as written. With nothing typed there
it lists every session in the project, the ones Jev weighed first, in its order and with how likely
each is, then the rest, the one you last prompted first, so the list holds still while agents work;
words typed there find sessions as a search does, by what was said in them too, Jev's first.
Helpers and headless runs are left out while they don't need you, and archived sessions unless the
Archived box (⇧⌘A) asks for them. It lists 40 at most and says how many more there are. ⏎ sends the
prompt to the selected session as a suggestion would: a session waiting on you to allow something is
shown in Codealong to answer there instead, and one that isn't running goes on with it, as the
row's tooltip says. ⌥⏎ shows the session in Codealong instead, keeping your prompt (one waiting on
you opens where it lives), ⇥ answers it in the waiting window, and its right-click menu sends the
prompt too. Escape, ⌫ in the empty box, ⌘F again or a click on the
prompt puts the prompt back in the box. The box's foot, which only sets up a new session, is put away
meanwhile.

Some buttons have an agent do something for Codealong: Get the iPhone app and Sync projects in
Settings › Devices, Install a command line that isn't on this machine in Settings › Accounts, and
Update in Codealong Dev's sidebar. Each opens the quick panel on its prompt, written for you, in a
chat of its own or in the checkout it's about, so you read what the agent will be asked, change it
if you like, and pick the agent that does it; nothing starts until you send it. Switch to Codealong
Dev (*Improve Codealong*) is the one asked from inside the panel, and starts once you say so in its
dialog.

### Suggestions in the quick panel

*Optional; Settings › Decisions, `[decisions] quick_panel` in config.toml*

Once you pause typing, the project's decision model (TypeSafe's Jev unless you chose another: see
*Decision models*; All projects is `[decisions] default`'s) reads what you wrote against the project's sessions and
worktrees and the panel lists up to five suggestions, each with how likely it is. Under *Or send it
to* are the bots and sessions that could take it, with one that waits on your answer; under *Or*, after them,
what else could be done with it: start it somewhere the box isn't set to (another repo, a new
worktree when it's a change of its own, or, for a question that needs none of your repos, a chat of its
own), or keep it as a todo. They're there to pick, with ⌘ and a number or a click: ⏎ starts what's in the
box however likely one is. What you typed goes to the model as two copies at once and the first answer is taken, so a slow
one isn't waited for; both count in Settings › Decisions' usage, and what has images in it goes once. New work in a repo starts where the box would start it with that repo
picked, so for the repo the box already has, it's what Start does, and isn't listed. It starts in another worktree
only when Jev is sure (75% or more) the work belongs with the work under way there: a PR that's
open, or changes not yet landed, in a worktree other than the main checkout. The rest of the repo is
then the next row, when it's likely too. A todo is linked to that worktree, else to the repo's main
checkout (Codealong's chats for a question that needs no repo), whether Jev suggests it or you save
one from a start's menu. For a search, the sessions Jev takes it to mean that the words didn't find are
listed under Suggested, below what they did, and who could take it as a prompt below those; a search
that fits none of the sessions Jev weighed (a PR's number, an older session) suggests nothing. The rows the likeliest leave go to more of
the sessions it weighed, in its order, while each is at least 5% likely to be the one meant. A start that would start just
what the box's does (the same worktree, account, model, effort and place) isn't listed. Jev never
changes the box's settings; they stay as you set them. The same call says whether
a running session may already be doing it (the line under the box says so, and sending to it is offered) or a
teammate's may, by its title, repo and branch, as far as they share it (that line says so, and
looking at it is offered; *Check for overlapping work*), and
puts the sessions it thinks you mean next among the search results, after the first one, which ⏎
opens and keeps its place, and first in Send to, which lists
every one it weighed (up to 20), not only the ones it suggests. A session that's running leads one that isn't when Jev finds them close (a
stopped one counts half against running ones), since sending to it doesn't resume anything. A bot's
session goes to Jev as the bot's, by its name and, where Jev may read what the session says, the
start of its standing prompt, however long ago you last wrote to it, so what's meant for a bot (by
its name or for what it does) is suggested as a send to it; its earlier sessions aren't weighed, since
what's sent to one goes to the bot anyway. Your other machines' sessions (Settings › Devices) are
weighed too, after this machine's: up to 12 of a connected machine's, running ones first, then the
ones you prompted in the last three days, each by its title, where it works and how it stands, never
by what was said in it, which is for the settings of the machine it runs on. Their rows carry the
machine's badge; ⏎ sends to one through its machine as to a session here, where that machine lets
your linked devices act on its sessions (Settings › Devices there), and otherwise shows it in
Codealong, as it does one waiting on you. New work Jev suggests still starts on this machine. They're read from what
each machine last sent, so asking waits on none of them, and they add about a thousand tokens to a
request at most. Your phone's panel weighs the sessions of the machine it asks.
*Or send it to* is there from the moment a prompt goes to Jev, saying it's working out who could take
it until Jev answers. At the next key the last answer's suggestions stay
where they were, dimmed and without keys, doing nothing until Jev answers again, and *Or send it to* only
grows while you type, so the rows under it hold still. With `[routing] prompt` (Settings › Routing,
Routing instructions) or a project's own (Routing instructions in its Edit form in Settings ›
Projects, `routing_prompt`: added after Routing's, and first where both apply, for new work in that
project only) set, Jev also suggests an agent,
model or routing group for a new session when a rule matches—keeping Auto's rule when none
applies—resolved to an account with room; without one, a new session starts on the one the start
menu shows. When your
accounts don't all reach the same MCP servers (see *Settings window*), Jev is also asked which
service what you typed needs, and when it's sure (70% or more), new work starts on an account that
reaches it, the one Auto would pick among them, and the row says so: "what does my email say" goes to
an account connected to Gmail, even when Jev's agent pick or the start menu names one that isn't.
Work on code, which needs none, starts as it would anyway. The service names and their tools'
names go to the model with the rest.

What you type is also looked for in what was said in your sessions (the same prompts and replies
that searching by what was said reads, over `[search] days`): the sessions with messages that have
the rarer of your words, at least two of them, go to Jev with a line or two of those messages,
even ones that stopped too long ago to be weighed otherwise. A word in more than one message in
twenty, such as "since" or "last", doesn't count, and a word finds its other forms ("wraps" finds
"wrapping"). So "the backoff on the webhook retries is too short" finds the session whose agent
wrote "Retrying the webhook with backoff now", though its title is "Payments cleanup".

What you do with what you typed is kept beside what Jev suggested (`routes.json` next to the
config, the latest 1,000): the suggestions as listed, what you did (sent it, opened or started a
session, kept a todo) and whether that was the first suggestion, another or none of them. `codealong
--snapshot --routes [days]` says how often Jev's first suggestion was what you did, and lists the
times it wasn't. Only prompts that went to Jev are kept, from this machine's panel.

The API key stays in
the login keychain. What you type, repo names, session titles and latest lines, what teammates
share of their sessions (title, repo, branch and when each was last active, never whose it is), and the lines of
sessions' conversations that share your words go to the project's decision model; a session whose
project or boundary chose another model goes by its title and where it works alone.
Images you paste go too, each where it is in the text, so a screenshot can say which app or
session you mean: up to four, scaled down to what Jev takes (padded out when they're tiny). When
the model won't take one, it answers from the words alone.

#### How a prompt gets to a session

Sending goes the way each harness takes a prompt: pasted into the session's Ghostty, iTerm2,
Terminal, Rex or tmux tab, Claude Code's daemon for a background job, OpenCode's service, a turn started
by the Codex app itself (opening the thread there first when no window has it; when the window
that has it can't be reached, as happens after the app has been open a long while, the message
goes into the thread's queue, which the app starts within seconds, or once a running turn ends;
when the app doesn't take it, nothing is sent: the message goes back in the box with why, and the
app opens the thread with it filled in to send from there), and Claude Code's cross-session socket for Claude app
sessions, which read it as a message from another session (what you type in Codealong says it's
yours, so one that skips permission prompts takes it without asking, and that its answer goes in
its reply, where you read it, not in a message back). A terminal session whose tab
can't be found gets such a message too, and the note (on the bar, from the peek) says it wasn't
typed and why; once typing has started, nothing else is tried, so it can't arrive twice, and the
same text sent again while it's on its way goes once.

Ghostty is found and typed into by asking it, and macOS naps Ghostty while its windows are behind
other apps' (App Nap): napped on a busy Mac it took seconds to answer, so a reply went as a message,
an approval or an open failed, until you brought Ghostty forward. Codealong waits for its first
answer before it starts timing, and when Ghostty doesn't answer in time and macOS may nap it, the
note says so. Rex's app naps the same way, and was slow to go to a session's tab, so Codealong
waits a second for it and lets Rex go there by itself once it comes forward. Settings › General ›
Keep \<terminal> awake keeps the terminal you picked from napping (its `NSAppSleepDisabled`, which
`defaults write` sets too), from the next time it opens: quit and reopen it. Rex's terminals keep
running when its app quits.

#### What Codealong sends by itself

What Codealong sends a session by itself, as you set it up to (a PR's news to its primary session, a
review handed back to a PR's primary session, a helper's news, carrying on after a lost
connection, a conversation moved to another account at a usage limit, a review session told of new
commits), never goes as yours. It starts with a bracketed line saying Codealong sent it and what
it's about, `[Codealong · PR news · not from your user; reply here]`, so what the agent has to say
about it goes in its reply, and the rest is the news itself. What an agent does with such messages
(that news is never a go-ahead to merge, that "ana's agent commented" is an agent's review and not
ana's word, a helper's commands, ending a turn the news changes nothing for with `codealong session
seen`) is said once, in the codealong skill, and in what a Claude Code session with Codealong's
plugin, or a Codex session on an account with its skill (a `SessionStart` hook Codealong puts there
beside its approvals hook), is told as it starts, rather than in every message. It goes the way another session's message does where the harness has one:
Claude Code gets it on its cross-session socket under the name Codealong, so the agent reads it as a
message from Codealong and not as a prompt, and it isn't held for you, since your setting sent it. A
harness without such a way gets it typed in, that line first. Either way its conversation shows it
as Codealong's, apart from yours and the agent's, on the phone as a note. On a Mac it's a line in a
quiet card: an icon for what it's about (a PR, a helper, a schedule, a review, carrying on), the PR
or helper it names as a link, and what happened in a few words ("ana asked for changes", "ended its
turn", the schedule and why it ran), each helper a link of its own where it tells of several. A
click on the line opens the whole message under it, as the session got it, with what it tells the
agent to do; a click on a link goes where the link does. While ⌘F finds something in the whole
message, it shows open.
`codealong --snapshot --tell <key> <text>` sends one the same way.

#### Sessions that aren't running

A session that isn't running is resumed with the prompt where the foot's left says. Where its
account offers more than one place, that's a chip of its own: click it to pick another (Codealong
rather than your terminal, say). The chip beside Send picks it too: its menu has the account's models and effort, as the start menu has them
(*Its model* marks the one it goes on with when none is picked in Codealong, where that isn't the
account's default), and under them a *Runs in* row of the places its account starts sessions in that its harness can go on
in (each saying what it is on hover): a terminal, the background (Claude Code's background
service, else tmux with no window), its app, or Codealong, which runs it from then on. At the foot's
left is also the mode it goes on in. One on another of your machines has the same chips, with that
machine's places but its apps, and goes on there.
Picking a model leaves only the places that take one, and a place whose app picks the model leaves
none to pick. It goes on where the account's last one did, else in Codealong (or a
terminal where In Codealong isn't offered); Resume in, in its right-click menu, has the same places, to go on without a prompt. One
waiting on you is opened instead, so what you typed can't answer its question.

#### Switching models and effort

A running session's box says the model it's on in the chip beside Send, after its account (the one
its latest reply came from, or that it was switched to since), and after it the effort it's on, for Claude Code and Codex
sessions, as the harness writes the level (`low`, `medium`, `high`, `xhigh`, `max`; Codex's
`minimal` and `none` too): the level its latest reply was made at, or one `/effort` set since. A
session that isn't running says the effort it goes on with the same way, once one is picked. A
Cursor app chat says the model it's set to by Cursor's name for it (Grok 4.7, Auto) and its effort,
between turns too, since that's what its next turn goes on with; it's switched in Cursor. A thread
in the Codex app says its model and effort between turns too, for the same reason. An OpenCode
session says the model its next turn runs on by OpenCode's id for it (`big-pickle`) and the
reasoning variant it was picked with, else the one its latest reply on that model was made at,
between turns too, since a message Codealong sends goes on with them. An Antigravity
conversation says the model its latest turn ran on, whose name has its level (Gemini 4 Argon
(High)).

Where Codealong types into its terminal or runs it, that chip's menu has its account's models,
with its effort levels under them, the one it's on checked: picking either switches that session
alone (`/model <name>` or `/effort <level>` typed into a Claude Code session, or handed to a
background job by its account's background service, as a send is; its agent's model or effort for
one Codealong runs). A Claude Code session in a terminal or a background job is switched mid-turn
too, as its own terminal does it: the turn goes on, and its next step runs on the new model and
effort. One Codealong runs switches at once between turns (one that isn't loaded, after a server
restart say, is taken up again in its agent's process to be switched) and queues the switch while a turn runs
(including while it waits on you), applying it as soon as that turn ends and before any queued
prompt starts its turn. One it takes up again goes on with the model and level it ran on: `agy`
takes an Antigravity conversation up on its default level, so Codealong sets it back on the one
its latest turn ran on before your prompt goes. A terminal session waits for your answer while it waits on you, while a
move to another account from the same menu doesn't. Claude Code asks before a switch to another model while the conversation is cached for
what it's on ("Your next response will be slower"), mid-turn too; Codealong answers yes, as
picking it meant. It also saves what it's switched to as the account's default for new sessions;
Codealong puts the default back a few seconds later, so the switch stays with that session, and the
box says what happened once that's done. Mid-turn Claude Code says what it switched only in its
terminal, so Codealong goes by that default it saved; an effort level that saves none (`max`, or
one over a cap your settings or organization set, which it lowers to the cap) leaves the box saying
only that it went in, and the session's next reply shows the level. Codealong presses no key for a
question about a switch while its terminal shows something else to answer, and switches no effort
mid-turn where `CLAUDE_CODE_EFFORT_LEVEL`, in its environment or a settings file's `env`, fixes it
for the session. Meanwhile the account's other
running sessions may follow the new default. A Codex session
in a terminal is switched there, with its own `/model`; one Codealong runs is switched from the
chip.

A thread in the Codex app is switched from the chip too, running or not: the app takes the model
or level for the thread's next turn, as a pick in its own box does, and its box shows it. A model
keeps the thread's level where the model takes it, else the nearest it does. One no Codex window
has open is opened in the app first, as a send's is. A session on another of your Macs is switched
the same way, from that Mac's accounts' menus, as is the mode of one that Mac runs in Codealong;
the Mac needs remote control on, and a build of Codealong from 2026-10-17 or later for a Codex
app thread.

### New session

At the foot of the panel's box, one chip says where a session starts, and its menu picks the repo (⌘T)
and the worktree in it (⌘B). On a repo's main checkout the chip says the repo alone, and anywhere else
the worktree after it (`northwind-app / spare`, `northwind-app / new worktree`); that repo's line in the
menu always says it, main too (`northwind-app / main`), and picking it keeps it. A session starts
at whatever's selected in Codealong: a worktree, a session's, a PR's, or for a PR with none here
its repo's main checkout; with nothing selected, the repo of a pinned worktree, else the latest as
the panel opened, which stays put while it's up wherever your agents go to work.
Picking another project (⌘P) moves it to that project's first repo, as the menu lists them,
unless where it starts is in that project too (All projects has every repo), so the menu
lists the new project's repos first; Improve Codealong goes with it. The menu lists each repo once, by
its project's picture (and its project at the end of the line, where there are several), ones with
a pinned worktree first, and the other projects' repos a row away
(*3 more, in your other projects*) or by typing; one of those picked takes the panel to its project, for
this open alone. A worktree's name or branch typed there finds it in any project (`northwind-app /
checkout`), and so does *new* a new worktree, with a repo's name before it for another repo's. General
chat and Another folder… stay in sight under the list. A repo picked starts where new work goes in it: its main checkout
when that holds no work, else a reusable worktree ready for new work, else the main checkout
anyway; never another worktree with work under way. Where the account and place move a session
into a worktree of its own before it changes anything, it starts in the main checkout whatever
work is under way there, as it joins none of it: Claude Code's background jobs do (Background on
a Claude Code account), unless `worktree.bgIsolation` is `none` in the account's or the repo's
settings. The repo picked follows the place: pick another and where it starts in the repo changes
with it. A repo's worktrees are folded inside it: →, or the arrow at the end of its line, opens them and
← closes them. ⌘B opens the menu with the worktrees of the repo it starts in listed, as they are
anyway where it starts in another than main. They're the main checkout (*main*) first, then *New worktree* (where the
account or Codealong makes one, below), the reusable ones ready for new work and the ones you pinned; the
reusable ones with work under way and the rest, each kept for the one piece of work it was made for, are
behind *N more*, which opens on a click or ⏎. Then
pick the account and model in one menu (⌘L; *The agent menu*, below), and where it runs, a row under
the effort (⌘O opens the same menu where there's more than one place to run; the chip says the
place after the account and model when it isn't the account's own, its tooltip whichever it is, and each place says what it is on hover). Each account has a place its sessions start in, its `start` in config.toml (Settings
› Accounts, *New sessions start in*; with none set, In Codealong for Claude Code, Codex, OpenCode
and Antigravity, or the next place where the account's adapter isn't installed, and a terminal for
Cursor), which the quick
panel and `codealong start` without `--in` go by. Another place picked runs that start alone, and
the next opens where the account says; *Make default*, beside the places once another is picked, keeps it as
the account's `start` (with Auto or a routing group, of every account it picks among). With other Macs linked, ⌘D picks
the Mac too: its worktrees and accounts are listed, and the session starts there (it needs remote
control on over there). The repo you were in comes along where that Mac has it, as ⇧⌘D's calmer
machine finds it: a checkout of the same GitHub repo, whatever that Mac calls it, or for a repo
without one a folder of its name in the project (Codealong's own source is found among worktrees
that are Codealong's, so Improve Codealong keeps it). So it does coming back. Where that Mac
hasn't got it, the start goes to that Mac's first repo in the project (Improve Codealong to none).

#### The agent menu

*⌘L in the quick panel, and the chip that says an account and model wherever one is picked*

Auto and the routing groups first, each with the account and model it would start on now (why is on
hover), then every account under its name and limits, with the models it can start on a line each.
The one it starts on when none is asked for is first, marked *Default*. Claude Code's are named by
the version they stand for (Opus 5.6) where the account's settings set one
(`ANTHROPIC_DEFAULT_OPUS_MODEL`) or its sessions have run on it. Models that differ only in the
level their names end in (Antigravity's Gemini Neon (High), (Low)…) are one line, their levels in
the effort row. Accounts that can't start here come last, with why.

Type what you'd call a model to find it: `claude 5.6`, `gpt6.3`, `astra`, `neon low`. Words go in
any order, a version is found with or without its harness's name for it, and the best match is on
top for ⏎. When nothing has the words as typed, a slip or letters left out still find it (`sonet`).

Under the lines, the effort: Default, filling the steps up to the level it comes to (its source is
on hover), then a step for each level the model takes: Low, Medium, High, Extra and Max, for Codex
Extra high, Ultra and Persistent too. Click one, or press ← → while nothing is typed; the level's
name is after them. A model that takes none says so.

#### Each place

An app configured under `[apps.session_target]` in config.toml also appears in **Runs in** for
a local worktree, and can be named from your own terminal with `codealong start --in <name>` (or
its lowercase hyphenated slug, such as `--in atlas-desktop` for `"Atlas Desktop"`). In the quick
panel, pick it for one start, choose one of its accounts and type a prompt; ⌘⏎ sends the text,
folder, account, harness, model and effort to the app, which runs the session, and if it declines
the panel brings back your prompt. The next fresh panel opens with your usual destination. From
the command line, it takes an existing local worktree or folder (`--worktree`, or `.`), `--account`
(or `auto` / a routing group, restricted to the accounts the target lists), `--model`, `--effort`
and `--prompt` / `--prompt-file`, and refuses `--new-worktree`, `--chat`, `--todo`, `--device`,
`--helper` and `--report`. Because the v1 handoff carries no caller identity and returns no
Codealong session key, `codealong start --in <target>` is user-only (refused from inside an agent
session). The command prints that it is waiting while the receiving app asks for confirmation,
reports any refusal message verbatim and exits non-zero, and on acceptance reports the app's own
receipt with no Codealong session key (normal history discovery picks the session up once its
harness writes its record).

When that listening app also implements the optional `action` requests on the same socket,
Codealong recognizes every session it hosts — both ones handed off from Codealong and ones
started inside the app itself: `{"version":1,"action":"sessions"}` answers with `{ "ok": true,
"sessions": [{ "harness", "account", "sessionId", "id", "openable", "live" }] }` (filtered to the
configured `accounts`), and `{"version":1,"action":"open","id":"…"}` brings the app forward to
that conversation. If a launch receipt already includes `sessionId`, Codealong notes it right
away without waiting for the next poll. Codealong caches the last-known map per socket on disk so
hosted sessions stay marked while the app is closed. Hosted sessions show the app's configured
`name` on their row, card and detail header; replace **Resume in `<terminal>`** with **Open in
`<name>`** (or **Runs in `<name>`** when the app cannot open it directly); suppress suggested
replies; and replace the reply box with a notice that the session runs in `<name>` (with an
**Open in `<name>`** button when openable) rather than resuming or forking it in a terminal.
Sending to, resuming or moving a hosted session from the CLI or API is refused for the same
reason.

Your terminal (Ghostty, iTerm2, Terminal or Rex) starts Claude Code on your prompt, on the account's
default model or the one you picked (Fable, Opus, Sonnet, Haiku, 1M context, Opus Plan Mode) at the
effort you picked (`--effort`; Haiku takes none, and Default resolves from the account's `effort` override, else `[harnesses.<harness>] effort`, else the harness's own `effortLevel` or `model_reasoning_effort` — configured under Settings › Accounts, where each account card also has **Open settings** to open its native config file in your editor), and with New worktree Claude Code and Cursor make a fresh worktree themselves (`--worktree`), while
for other harnesses (Antigravity, Codex, OpenCode) and hosted Codealong sessions Codealong creates
one in `<main>/.codealong/worktrees/` (running the repo's trusted `WorktreeCreate` hook when one is
declared, otherwise `git worktree add --no-track` from the default branch, with `.codealong/worktrees/`
excluded in `.git/info/exclude`). Codealong trusts the folder for that account first, as Yes at
Claude Code's trust prompt does (the prompt's default answer quits, and `--bg` refuses a folder it
hasn't trusted). Background starts it the same way under Claude Code's background service (`claude
--bg`), with no terminal: it shows on the board like any other, takes prompts from Codealong, and
Attach opens a terminal on it when you want one. The other agents have no background service of
their own, so for them Background runs their terminal UI in Codealong's tmux server with no window
at all: it shows on the board, takes your replies and keys from Codealong, and Show in opens a tab
of your terminal on it (closing that tab leaves it running there; Close or Mark as done ends it). Without tmux, or
with Run sessions in tmux set to Never, it opens in a terminal behind your windows instead (nothing
is asked to come forward, so you stay where you are). The Claude app opens a new session with the prompt
filled in, and you send it there (its own model and worktree choices included). The Codex app runs
the new thread on your prompt: Codealong makes the thread, opens it in the app and has the app send
the prompt, on the model and effort you picked, else the account's own; without a prompt it opens
the app's new-thread page, where the app picks them. A thread that goes on in the app goes on with
its own, as the app's box would send it. OpenCode starts in your terminal on your prompt
(`--prompt`), and so does the Codex CLI, for any Codex account (`codex -- <prompt>`, images with
`-i`), on one of the models Codex's own `/model` picker lists for the account (`-m`; Default is
`model` in the account's `config.toml`, or its `profile`'s) at the effort you picked
(`model_reasoning_effort`, Low to Persistent where supported; a model that doesn't take the level picked is asked for
the nearest it does, as Codex lists them), and Antigravity's command line, `agy`, once it's
installed (`agy -i <prompt>`, on one of the models it lists); the Antigravity app starts
conversations only in its own window. Cursor's command line, `cursor-agent`, starts in your
terminal on one of the models Cursor's own picker shows, Auto among them (`--model`, each on its
default settings; turn more on in Cursor's Settings › Models and they're listed here too). It keeps
the model it last started on as its default, which is what the account's own line starts on, and
it signs in on its own (`cursor-agent login`), apart from the app. A running one's model, and a
chat's in the Cursor app, are changed in Cursor. Codealong trusts the folder for the Codex CLI, `agy`
and `cursor-agent` first, as it does for Claude Code, since each stops to ask in a folder it hasn't
trusted. For Codex
that's an entry in the account's `config.toml` for the repo's main checkout, or for a folder in no
repo (each chat's own); a folder Codex already has an answer for, trusted or not, is left alone.
For `agy` it's its settings' `trustedWorkspaces`, the folder exactly as it's started in; without
it the prompt runs behind the question with no workspace, asking before it reads each file of
yours. For `cursor-agent` it's a `.workspace-trusted` file in the folder's records under
`~/.cursor/projects`, for the folder and for Codealong's folders of attachments, which a start
adds; without it, it asks about each before it writes its chat. A `cursor-agent` that hasn't
written its chat shows from the start all the same, and after twenty seconds as waiting on you in
its terminal, where it asks something first (whether to trust a folder, to allow a workspace's MCP
servers): nothing is typed into it until it starts.

#### In Codealong

**In Codealong** is the default for Claude Code, Codex, OpenCode and Antigravity accounts (when
no `start` is set in config.toml), running the session in Codealong itself through the agent's
Agent Client Protocol adapter (OpenCode's `opencode acp` and Antigravity's `agy acp` are built in;
the ones for Claude Code and Codex are Node packages, which the app installs with npm as it starts,
or brings up to date, and `codealong install` does too). Until an account's adapter is there, In
Codealong isn't offered for it, so it falls back to the next place (your terminal, or the Codex app
for `~/.codex`), and a start from your phone, which goes In Codealong first, goes to Background
instead. Without Node (`brew install node`), it stays that way: its panel shows the reply as it's
written, takes the next prompt (queued while a turn runs), answers what it asks to run with Allow
and Deny, and Stop ends a turn, as it does for sessions running elsewhere. A start on an
Antigravity account's Default goes on the model `/model` saved for its command line (`model` in
`~/.gemini/antigravity-cli/settings.json`), as its terminal does: `agy acp` would start it on a
default of its own, so Codealong puts it on the saved one. The agent keeps the
session in its usual records, so it can be resumed in a terminal too, and after Codealong restarts,
sending to it picks it up again. A Codex account's adapter keeps every thread it has loaded, each
with the MCP servers your Codex settings list, until it stops: Codealong stops it once none of its
sessions has had a turn for 15 minutes and nothing on it is running (a command an agent left running
included), queued or waiting on you, while the account is on, and the next prompt to one starts it
again and picks the session up, a few seconds later than it would.

#### In the main window

*+ at the title bar's right end, ⌘N, an account at the window's foot, New session in the inspector or
a worktree's or session's right-click menu, Start session on a todo*

**New session** opens in Sessions' panel, in place of the selected row's: a session's panel before
there's a session, with the cursor in its box. The box is the reply box the session will have, in its
place, so sending moves nothing: the account, model and effort, the microphone and ↑ are at the right
of its foot, as a session's are, and at the left, after the + that attaches files, where a session has
its mode and its place, is where it starts (the repo with the worktree in it, and the machine), then incognito. Its menus are the quick panel's,
with the same keys while the cursor is in it (⌘T, ⌘B, ⌘D, ⌘L, ⌘O and ⌘P): it starts in the worktree
selected, or the one you asked for, on the account you clicked, or for the todo, and you change any of
it there. Where it runs is in the account's menu, and said beside the account when that isn't its own
place. In a narrow panel what runs it goes under where it starts, and in a narrower one this machine
is its icon alone.

Over the box, with nothing typed, are the bots you write to most (*Or write to*), each a click from
its conversation, and the first todos ready to start, one of which gets the box ready for it. With a
prompt they're who could take it instead, as under the quick panel's box (a name after `/` or `@`
lists skills or bots, as there): your bots, the sessions the
decision model suggests, and *Another bot or session…*. A click sends it, or ↑ and ⏎, and shows who
to; ⌥ only shows them. The project they're of is at their head, as in the quick panel.

⏎ or ↑ starts it (⇧⏎ starts a new line). What you wrote is then the first of its conversation, with the
panel saying it's starting until the board lists the session, which takes its place, selected, with
the cursor in its box; one that starts in a terminal or an app opens there too. A start that fails
says why, with what you wrote back in the box and the box set as it was; one that fails once you've
gone on, or a send that does, is said in the window, and what you wrote is in New session's box.
Picking another row or × (back to the view you opened it from) puts it away, and what you wrote is
there the next time you open New session, wherever that starts; what you changed of a todo's prompt is
there the next time you start the todo.

The quick panel's Start with nothing typed opens it too, set as its box was, in the background or In
Codealong, where nothing of the session's own opens to write its first prompt in. In a terminal, the
Claude app or the Codex app it opens where you write it there: a terminal's agent, the app's
new-session or new-thread page.

#### Showing it as it starts

*The caret beside Start in the quick panel, or Settings › General*

A session started on a prompt in the background or In Codealong only joins the list: nothing of its
own comes forward, as a terminal or an app does, and the main window stays on what you were reading.
The caret beside Start, there while one of those two places is picked, says which you want: *Stay where
you are*, as above, or *Go to it in Codealong*, when the
main window comes forward on Sessions instead, its panel saying the new session is starting, as
above, and the session takes its place once the board lists it, selected, with the cursor in its
box. Picking another row meanwhile leaves the session in the list, so it never takes the panel from
what you went on to. A start that fails says why there, with what you wrote in the box to send
again. What you pick is kept for the starts after it, and ⌥⌘⏎, or Start clicked with ⌥ held, does the other for one start. It's `[sessions] show_started` in
config.toml: you stay where you are until you pick otherwise.

#### Environment variables

*config.toml: `[sessions.env]`, and `env` in a project's `[[projects]]` table*

A session Codealong starts or resumes on a command line can be given environment variables: those
in `[sessions.env]` go to every one, and a project's `env` to those in its worktrees, over
`[sessions.env]` name by name. A Mac that runs many agents at once can cap the threads each one's
builds take this way (`GOMAXPROCS`, `VITEST_MAX_WORKERS`, `NX_PARALLEL`), for one project's tools
or for all:

```toml
[[projects]]
name = "Northwind"
repos = ["github.com/northwind/*"]
env = { GOMAXPROCS = "2", NX_PARALLEL = "2" }
```

A start or resume in a terminal or tmux has them in the shell it types into, with what its harness
and Codealong set for the start over them. Claude Code's background service runs each job in a
process it started earlier, which keeps its own environment, so a job (a fork, a move or a resume
that goes on in the background too) gets them on its command line instead, as
`--settings '{"env":{…}}'`, which Claude Code puts over its settings files' `env` name by name
(an account whose own command passes `--settings` keeps that, and its jobs go without them, since
a second `--settings` would replace it). A
session in an app keeps the app's environment, and one Codealong runs itself keeps its agent's, which
runs for every project the account has. Names are shell variable names, and Codealong's own
(`CODEALONG_…`) can't be set: `codealong config check` says so of one that can't, and a session is
given the rest. Claude Code's own variables, such as `CLAUDE_BG_ISOLATION`, belong in its settings files, where
Codealong reads them too. `codealong start --dry-run` shows them in what a start would do. Editing a project in
Settings › Projects keeps its `env`.

#### In tmux, and while the screen is locked

*Settings › General › Run sessions in tmux*

A session Codealong starts in a terminal can run in tmux instead, in a tmux server of Codealong's
own, with a tab of your terminal attached to it. tmux stays out of sight there: there's no prefix
key, so every key reaches the agent, and no status line; the mouse wheel scrolls back through what
the session printed; and closing the tab ends the session, as it would without tmux. Codealong
types into it, presses keys in it and closes it through tmux, which needs neither the terminal app
nor an unlocked screen.

- **While locked** (the default): sessions open in your terminal as before. While the screen is
  locked, Ghostty can't start a terminal (iTerm2 and Terminal are taken to be the same), so a
  start, a resume, a fork, a move or a command Codealong runs for you goes to tmux, and its tab
  opens in your terminal, in front, once you unlock. tmux keeps what waits for a tab, so it opens
  even when Codealong restarted meanwhile, or was closed while `codealong start` started it. One
  that ended meanwhile, or that Show in opened already, gets none.
- **Always**: every one of those runs in tmux, shown in a tab of your terminal (once you unlock,
  while the screen is locked).
- **Never**: sessions open in your terminal only, a Background start too, behind your windows.
  While the screen is locked a start goes where no window is needed instead, saying why: Claude
  Code's background service, else Codealong itself, where the account can start there. Otherwise
  it can't start until you unlock.

Either way but Never, a Background start of an agent with no background service of its own
(Antigravity, Cursor, Codex in a terminal) runs in tmux with no tab at all, locked or not, until
Show in opens one: nothing watches it, and a tab behind your windows would stay there once it's
done.

Rex needs none of this but with Always: its own server keeps a session running with no window and
starts one while the screen is locked, so with Rex as your terminal a start goes to Rex locked or
not, and a Background start is a Rex tab that doesn't come forward or switch Rex's session.

tmux has to be installed (`brew install tmux`); without it, While locked works as Never does.
Sessions you start yourself in a terminal stay where they are. On Linux every terminal is a tmux
session already ([On Linux](#on-linux)).

#### Auto and routing groups

Auto, the default (and `codealong start`'s), keeps to accounts of the first account's agent while
one has room (or uses Auto's routing group when `[routing] auto` names one), judged by the limits
its default model spends, where `usage_cap` (90% by default, set per account in Settings › Accounts)
of a limit is no room; the others only once they're all
out. Among them it takes the one whose weekly limit resets soonest, so no week's room goes unused,
until that one is within 5% of its cap, that last 5% being left to the sessions already
running on it (*Room kept for running sessions* in Settings › Routing, `[routing] buffer`); else
the one with the most room. It starts on that default model, or the next best
(Opus, then Sonnet) when the default's own weekly limit is nearly used up. Named **routing groups**
(`[[routing.groups]]`, Settings › Routing) group members under a strategy, each an account on a
model at an effort, added with *Add account* from the same menu the quick panel starts with (an
account can be in a group more than once, on different models). A member with no model starts on
Auto's (its account's default, or the next best as above), wherever the group starts it: the quick
panel, `codealong start` and reviews; one with no effort, at its account's own. Its room is judged
by the limits that model spends alone: an Antigravity member's by its Gemini week or its Claude &
GPT week, whichever its default (the model `/model` saved) is in, and by both only while the
default isn't known. A member whose account no longer lists its model is passed over, as one
that's turned off is. The strategies are
`"usage"` (most room / soonest reset), `"pace"` (balances starts by the burn rate needed to spend
each member's remaining room before its reset, factoring in short-window headroom and active or
recently started sessions), `"alternate-harness"` (rotates across the group's harnesses),
`"round-robin"`, or `"fallback"`, skipping accounts at their usage cap. A fallback group starts on
its members in the order they're listed (in Settings › Routing a member is dragged up or down, in
a group of any strategy, or moved with ⌃⌘↑ ⌃⌘↓ on its buttons; with none listed, every enabled
account in config order), each until it's within the buffer of its cap, then the next; once every one is that close, the one with the most room. A routing group is
offered after Auto in the quick panel, in `codealong start --account <group>`, as the reviewer
for PRs, or as Auto's own rule (`[routing] auto = "<group>"`). A group's *Use this group for* boxes
are those same settings: *New sessions on Auto* is `[routing] auto` (the *Auto routing* menu above
the groups), and the two review boxes are the reviewers in Settings › Automation (`[reviews]
account`, `[reviews.own] account`) as set for every repo; a repo given its own reviewer there keeps
it. Whom Auto and each group start is worked out in one place, for the quick panel, the other
boxes that start a session, `codealong start`, schedules, bots and reviews alike: a menu says whom
it would be now, read again each minute it's up and after each start, and a start goes on the
account the menu said. Codealong only launches:
the session shows on the board like any other, and the panel stays on whatever you're looking at
when it appears.

A project can have a routing group of its own for Auto: *Auto starts on* in its Edit form in
Settings › Projects, `default = "<group>"` in its `[[projects]]` table. A start on Auto in one of
its worktrees goes on that group in place of `[routing] auto`'s: the quick panel's (the agent menu's
Auto line says whom it would start there), `codealong start` and its helpers, a schedule's run in
its folder, a review of one of its repos' PRs whose reviewer is left on Auto (Settings › Automation
with the repo picked shows it), and a meeting's session started there. Naming an account or a group
yourself still starts there, so a project's group is where its work goes by default, not a fence:
to keep an account for one project's work, make `[routing] auto` a group without it and give that
project a group with it. Renaming or removing a group in Settings › Routing carries the project
along, and `codealong config check` turns down a project whose group isn't one.

#### Boundaries

Some teams let agents on personal subscriptions work on code but keep production or customer data
for agents on accounts the company holds a commercial agreement for: a Claude Team or Enterprise
seat, a ChatGPT Business, Enterprise or Edu workspace. Others want a clean wall between a client's
or project's accounts and everything else without requiring a commercial plan. A top-level
`[[boundaries]]` entry (Settings › Boundaries) defines such a trust boundary:

```toml
[[boundaries]]
name = "authorized"
accounts = ["claude-work", "codex-work"]
require_commercial = true
decisions = "jev"
# emblems = ""  # "", a drawing account in this boundary, "emoji", or "none"
# session_link = false  # alerts on your phone may link to its sessions
# chrome_profiles = ["Work"]  # Chrome profiles its sessions alone reach
# other_chrome_profiles = false  # true: its sessions reach the other profiles too
# share_teams = ["Acme"]  # projects whose teams may receive its shared content
# send_to_machines = false  # true: you're asked to send its messages to your other machines
```

- **Disjoint from routing groups.** Routing groups (`[[routing.groups]]`) pick where new sessions
  start; boundaries (`[[boundaries]]`) decide what data may leave a set of accounts. Each account
  belongs to at most one boundary (overlapping boundaries are turned down), while any number of
  routing groups can slice across accounts inside a boundary (for instance `authorized` for all
  work accounts and `authorized-claude` for only the Claude ones). Legacy `[[routing.groups]]`
  with `boundary = true` are read as `[[boundaries]]` automatically and migrated when Settings
  saves. A routing group may share a boundary's name only when all of its members belong to that
  boundary.
- **Who's in it.** The accounts listed in `accounts` (an empty list is turned down). When
  `require_commercial = true` (the default), each listed account counts as in the boundary only
  while its provider says its sign-in is on a commercial plan. Codealong asks the provider with
  the account's own sign-in (Anthropic's profile of a Claude sign-in, the account ChatGPT lists
  for a Codex one) and keeps the answer for ten minutes while the account's files show the same
  sign-in; a sign-in to another organization in the same folder is asked about again at once.
  Unknown is never commercial: a harness whose plan Codealong can't read (OpenCode, Cursor,
  Antigravity, Codex on an API key) doesn't qualify while `require_commercial = true`. Setting
  `require_commercial = false` makes membership unconditional for any listed account (useful for
  non-commercial isolation or harnesses without plan checks). `codealong config check` warns of a
  member that doesn't qualify, and Settings › Boundaries says so on the boundary's card. An
  unqualified member is outside the boundary: it can't read the boundary's sessions and
  `account check` says no, while its own sessions stay inside the boundary.
- **What stays in.** What a member's session says (its prompts, replies, tool calls, excerpt,
  what a search found in it, Jev's notes on it, replies suggested for it) reaches only sessions
  in the same boundary. A session outside it gets the session's title, status, worktree, branch, PR and
  todos: `codealong sessions` and `changes` list it without its words, `sessions find` doesn't
  find it by what it said, and `session transcript`, `session pending` and a side question about
  it are turned down, as they are when an agent on another of your Macs asks for them. What was sent to a bot
  in the boundary, waiting for its session, is kept in too: `codealong bot list` and `bot show` give
  an outside session how many wait and why each came, not their words. So are its notes: `codealong
  bot notes` turns an outside session down, for a bot that runs in the boundary or has run there, but
  not the bot's own session, once you've let it start outside. So is a reply such a bot
  drafted for you (*A bot that drafts your replies*): `codealong pr show --json` gives an outside
  session the question, without the draft or its note to you. An orchestrator that may run outside the boundary (on an account outside it,
  a group that reaches outside it, or Auto) is told what such a session waits on but not its
  words. A member's message to a session outside the boundary (`codealong session send`) isn't
  sent but held for you (*Letting things out*, below). Nor does a
  member's session move to an account outside the boundary when it reaches a usage limit
  (`[limits] when_hit = "move"`), and a bot's next session after one that ran inside waits for
  you to say where it starts before it starts outside (*Bots*). A helper a member's session starts (`codealong start
  --helper`) starts in the boundary unless `--account` names where, and Codealong notes it when that
  may be outside. Starting on a routing group inside the boundary (or on the boundary's name
  directly) lands only on members whose sign-in qualifies now, from the quick panel too; one whose
sign-in stopped qualifying since the panel was told is refused as it starts, saying why. Codealong's windows show everything: they're yours, on
  another of your Macs too, where opening the session or bot shows its conversation while its row
  in the lists, search and the archived sessions there go without its words. That takes a Codealong
  that has this on both; an older one there is refused. What you send from there goes to the session
  where it runs, on its own account.
- **Emblems.** Because drawing sends a session's title and prompt to a drawing account, each
  boundary controls how its own sessions get emblems via `emblems` (Settings › Boundaries):
  - *Auto* (unset / `""`): follows Settings › Appearance (`[emblems]`). When `[emblems] kind =
    "drawn"`, uses `[emblems] account` if it belongs to this boundary, otherwise the first enabled
    drawing account inside this boundary (so personal sessions can draw on a personal Codex
    account while work sessions draw on a work Codex account automatically).
  - *A named account* in the boundary (e.g. `emblems = "codex-work"`): always draws this
    boundary's session emblems, schedule emblems, bot faces, and `session emblem --draw` on that
    account.
  - `"emoji"`: picks emoji using the boundary's decision model (if one is allowed) even when
    global emblems are drawn.
  - `"none"`: gives sessions in this boundary no automatic emblems.
- **Links in alerts.** `session_link = true` on a boundary, with `session_link` on under
  `[paging]` too, has a page or a notification of one of its sessions open that session (*Paging your
  phone with Bark or Pushover*). What leaves is the session's key, which the paging service gets: its
  harness, its account's name and its id. Its title, its questions and an agent's note never do,
  whatever `include_note` says. It's off by default, when a tap opens Queue instead. A bot that has
  run or asked in several boundaries has its session linked only if each of them has it on. Set it in
  config.toml: Settings › Boundaries keeps the line but has no control for it. A notification through
  Codealong for iPhone (*A notification when a session asks you something*) isn't held to it: no
  service can read what one says.
- **Sharing with project teams.** `share_teams` (Settings › Boundaries → *Share with project
  teams*) names the configured projects whose teams may receive content from this boundary:
  its sessions, where **Team settings › Sharing** shares everything of protected accounts (*What
  others can see*), dashboard sections written by its accounts, agent PR questions without a let-out
  prompt, and shared bot team memory (`codealong bot remember`). It starts empty, and naming one project
  keeps the boundary closed to every other project's team and to local personal accounts.
- **Letting things out.** What the boundary keeps in, Codealong asks you about rather than only
  turning it down. The session that asks waits on you once the turn it asked in has ended, with a
  card naming the session across the boundary (a link to it) and the boundary. Only you answer it,
  at its Mac or from your phone, never an agent or another Mac, and its agent is told what you
  chose; words you write with Deny go to it as yours. One you leave for a day goes.
  - *Reading.* A session outside the boundary that asks for what a member's session said
    (`codealong session transcript`, `session pending`): "Read “Astra review” · kept in
    authorized". Allow lets it read that one session's conversation from then on (`session
    transcript`, `session pending`, `session wait`, `changes`, and a helper's news of it; its line
    in `codealong sessions` stays without its words), and have that session's messages, and its
    agent is sent the command that reads it. It's that conversation to that session alone: not
    the boundary's other sessions, nor another session, its helpers included. It lasts until the
    session you let read is archived. A copy that still shows the conversation it was made from,
    which another boundary keeps, is asked about once more, naming that boundary. An ask its session
    moved on from (a prompt of yours, another session's message) lapses, and its agent asks again
    the next time it tries.
  - *Sending.* A member's message to a session outside the boundary (`codealong session send`), on
    the sender: "Send to “Multi-file skills” · leaves authorized", with the message to read
    before it goes. Send passes it on in Codealong's name, saying which session it's from and how
    to reply, and its sender is told it went (or that it goes once the session it's for has
    answered a prompt it waits on). When the session it's for isn't running, the card says so and
    has **Resume & send** in Send's place, which resumes that session with the message whatever
    `[sessions] resume_for_any_session` says; it says where, and warns you when that session skips
    permission prompts and this one doesn't. One that can't be sent, to a session Codealong can't
    reach, stays held, and you're told why. Deny drops it. It's held whatever its sender
    does meanwhile, and only its words go, not a way to read the rest. One for a session archived
    before you answer (a helper its parent marked done, say) goes, since Codealong sends an
    archived session nothing, and its sender is told it wasn't sent. One that moved to another
    account goes to its copy.
  - *Asking a teammate.* A member's question to a teammate about a PR (`codealong team ask`): "Ask
    Alex about northwind/web#12 · leaves authorized", with the question to read before it goes. Ask
    sends it as your agent's, and its session is told. Deny keeps it in. After a day unanswered it's
    dropped, and never asked.
  - *Sending to another of your machines.* With `send_to_machines = true` (Settings › Boundaries →
    *Your other machines*), a member's message to a session or a bot on another machine
    (`codealong session send '@<device>:<key>'`) is held on the sender the same way, whatever
    boundary that session is in: "Send to “Redo the hero” on Mac mini · leaves northwind". Off, as it
    starts, the message is turned down, and its agent is told where you turn this on. Starting a
    helper there, and the rest a boundary keeps on its machine, stays turned down either way.
    - *What you read is what goes*, once: the text as it's written rather than formatted, with any
      character you couldn't see spelled out, and the pictures with it. One that changed since asks
      you again. Only pictures leave a boundary with a message, since the card shows you what goes: one
      with any other file isn't held, and its agent is told. The card has that session's account, and whether a boundary there keeps it: the
      one of the same name (each machine has its own), another, none, or not known, where that
      machine is away or has an older Codealong. A bot counts as in one only where its next session
      is sure to be too.
    - *Send* or *Don't send*, on this machine or from your phone: no agent answers it, not even to
      turn it down, nor another machine, where the card is only to read, nor a voice. An older
      Codealong for iPhone shows the line and the text without the rest.
    - It arrives as that agent's message, never as yours, and needs remote control on there. If that
      session isn't running, its machine resumes it or asks you to, as for any agent's message. Into
      a boundary there it goes only where both machines have a Codealong that knows this.
    - Its agent is told what came of it. Where the machine can't be reached or turns it down, the
      message stays on the card, saying why, and you send it again from there. Where it went and
      nothing came back, it may have arrived, so it isn't held to go twice. Left for a day, it's
      dropped.
    - Sending one lets that session answer: its messages to the sender come in, which a boundary
      otherwise turns down from another machine, until the sender is archived or you turn the
      setting off. They need remote control on here. If a boundary there keeps that session, its
      answers are held for you there in turn.
  - *Putting a session under a bot.* Putting a boundary session under an outside bot
    (*Put under bot*, `codealong bot attach --allow-boundary`) keeps the session inside its boundary by default (its turns still report,
    and reading its words asks you first), or lets you explicitly allow that bot — across its
    future session rotations while the helper stays attached — to read that one session and
    receive its messages without asking. Detaching the session (*Make it my own*), moving it to
    another bot, or deleting the bot revokes the grant. Only you can grant it, never an agent or
    another machine.
- **Decision models.** `decisions` names the one decision model that may read the boundary's
  sessions (see *Decision models*): one of the `[[decisions.models]]`, or `"none"`, which keeps
  them out of every model's reads of each turn and out of what the quick panel shows a model of
  sessions (their titles and where they work still go). A boundary without `decisions` is
  Jev's whatever `[decisions] default` says, so changing the default never sends its sessions to
  another provider, and a fallback never takes them anywhere else. Where a member's session is in
  a project that names another model, its words go to none. Settings › Boundaries' form has the
  choice.
- **Chrome profiles.** `chrome_profiles` names the Chrome profiles that are the boundary's: through
  Chrome DevTools (*Which Chrome profiles sessions reach*) its sessions reach only those, and no
  session outside it does. With `other_chrome_profiles = true` its sessions reach the others too.
  Set them in config.toml: Settings › Boundaries keeps the lines but has no control for them.
- **What it doesn't do.** It holds the ways Codealong hands one session another's words: the
  `codealong` command as a session runs it, what Codealong sends sessions by itself, and Jev. It
  isn't the operating system's: an agent that can read another account's folder on disk reads its
  transcripts there, and one that talks to Codealong's socket itself, or runs `codealong
  --snapshot` (turned down a member's conversation, as another Mac is, but not its board), reads the board whole. A command no session runs (found by its process, its open
  call, or not at all) is taken for yours and reads everything; one found only by
  `CODEALONG_SESSION`, which an agent can set, reads as a session outside every boundary. A
  repository's guard hook that keeps agents outside the boundary from reading the members' folders
  and from running those closes the rest.

`codealong account check [--boundary <name>] [--group <name>]` is what a repository's guard hook (a Claude Code or
Codex `PreToolUse` hook, say) or a script runs to ask which subscription and boundary the session running it
is on. It finds the session as `whoami` does (`how`: `process`, `record`, or `environment`, the
last a variable an agent could set itself, which a hook may refuse) and answers with its account,
harness and sign-in (`email`, `organization`, `organizationName`, `plan`, `commercial`, `verified`,
`asOf`), its boundary (`boundary`), the routing groups it's in, with `--boundary` whether it's in
that boundary (`inBoundary`), and with `--group` whether it's in that routing group or boundary
(`inGroup`, kept compatible with existing hooks; never true for a session found by the variable
alone, so a hook that goes by the exit code doesn't let one in). A hook in a session Codealong runs may not
say which session it's in (Codex runs every thread's hooks without its ID, under the one adapter
an account's sessions share): there the answer is the account whose adapter it runs under, which
runs that account's sessions alone, found by its `process`, with the `session` named only when one
of them is in a turn. A provider that turns a sign-in down (expired,
signed out, the workspace not its own) ends a kept answer at once; one that can't be reached
leaves the last answer standing for up to an hour. It
exits 0 when a session runs it and it's in the requested boundary/group (or neither was asked about), 1 when it
isn't, 3 when no session runs it (your own terminal), and 2 on an error. Codealong's server answers
it from the sign-ins it keeps fresh for commercial boundaries' members, in a few milliseconds; with
no server it reads the files and asks the provider itself.

#### Incognito sessions

A session you want kept to itself starts incognito: the hat and glasses in the quick
panel's box, on for that one start (the box turns dark, Start says so, and what you type is
suggested to nobody; a bot you name with `@` still gets it in its own session, and the line under
the box says so), or `codealong start --incognito`. It and your other sessions are
kept from each other, both ways:

- **Its helpers are in it with it.** What an incognito session starts (`codealong start`, with
  `--helper` or not), what those start, and a fork, move or `claude -p` of any of them are in one
  group: they see and message one another as any session and its helpers do. They stay on this
  machine, whatever picks a helper's machine otherwise. One an ordinary session's agent starts with
  `--incognito` is a group of its own, which that agent can't see into; `--helper` doesn't go with it.
- **What Codealong keeps apart.** To an agent outside the group its sessions aren't there:
  `codealong sessions`, `changes`, `sessions find` and `whoami`'s `others` leave them out, and a
  command given one's key (`session transcript`, `session send`, `session done`…) is turned down,
  saying why. To an agent in the group every other session is the same, and a bot can't be
  written to. Two agents in one checkout still have to know of it, so `whoami` says how many
  run there that it keeps apart (`othersApart`), not which. A bot that keeps watch over the project
  isn't told of an incognito session, and it starts under no bot.
- **Your team.** It's told nothing of one: not its title, whatever you share, nor a worktree only
  it works in, nor what it wrote on a dashboard you share. It can't ask a teammate about a PR
  (`codealong team ask`), and its transcript isn't archived.
- **Your other machines.** They list it by its title and where it is, for you to find it there,
  without its words, as a boundary's are (*Boundaries*), and turn down an agent there that asks for
  them; one that runs an older Codealong shows its agents that title too.
- **What agents are asked.** The rest is a request. An incognito session is asked, after your first
  prompt, not to look for what other sessions did in the harnesses' own records or with a tool
  that lists other agents, and to leave nothing of its own in a memory they share. The conversation
  leaves that line out. So it needs a first prompt: a start without one is turned down. Other
  sessions are told in the codealong skill, as they start while there's an incognito one, and
  when they come upon one, to leave it alone.
- **What you see.** All of it, as with any session: in every window, on your phone and with
  `codealong` in your own terminal. The hat and glasses mark it on its row and in its header.
- **What it doesn't do.** It's best effort, not a lock. Its conversation is kept in its harness's
  records as any other's is, and nothing stops an agent that reads those folders. Decision models
  and emblem drawing read it as they do the rest, and a branch or a PR it pushes is GitHub's to
  show. For what must stay in, use a boundary, with a guard hook on the folders.

#### Files in the prompt

Attach screenshots and other files with the + at the left of the box's foot, or paste or drop them
into the prompt: Claude Code in a terminal gets them as file mentions (attached when they're 256 KB
or less, read otherwise, with their folders added so it doesn't ask), and the apps and OpenCode get
their paths. Images show in the prompt as pictures.
A photo in a format the agents don't take, an iPhone's HEIC copied from Photos say, or AVIF, is
made a JPEG as it goes in (a PNG where it has see-through parts), and a TIFF a PNG, so it shows and
goes as any screenshot does. One that holds several pictures, a scan of several pages or a burst,
stays a file, as does every such picture on Linux, which has nothing to make them with.

The quick panel stays up under the dialog its + opens, and has the keyboard back once that's
closed. A file let go anywhere on the panel is attached. Dragging one from the Finder starts
with a click there, which takes the keyboard, so the panel stays up as long as the mouse button is
down, and takes the keyboard back once the file lands on it; let go elsewhere, it hides or folds as
it would have. Folded, a file let go on the chip opens the panel again with the file attached.

#### Chats

**General chat**, under the repos in the repo menu, starts a chat for a question that belongs to none of
your repos, as the speech bubble at the title bar's right end and ⌥⌘' do: the session gets a folder of its own under `~/Library/Application
Support/Codealong/chats` (trusted once for Claude Code, for all of them, and each one for Codex and
`agy`, which trust a folder only by itself), and no new worktree. The
chats are listed together in one lane, Chats, in Elsewhere, and `codealong start --chat` starts one.

A general chat is also the place to set up Codealong itself: ask for a bot (*Bots*), a schedule or a
watch (*Schedules*), or a setting changed. The codealong skill says how to go about it
(`references/setup.md`; in Claude Code, `/codealong:setup`). The agent looks at what you have first,
so what a bot of yours already does goes to that bot, and asks only what it can't find out, such as
whose mail to read. Then it makes what you asked for, runs it once (unless the run would reach other
people), and tells you what you have now, when it runs next and what it chose for you.

The quick panel's project picker (⌘P) has **General chat** too, after All projects. Picked there,
the panel lists your chats (Codealong's, and the Claude app's and the Codex app's, which keep
theirs in folders of their own too) where a project's sessions would be, with what they wait on
you for counted beside it in the menu and the chat shortcut (⌥⌘') beside that, as ⌥⌘0 is beside
All projects and ⌥⌘1 to ⌥⌘9 beside the projects, and the repo menu is on General chat, with every
project's repos over it, one of which picked goes to its project.
Jev isn't asked where a prompt goes, as there's no worktree to weigh, so ⏎ on what you type starts
the chat (Send to still sends it to a session). A search still finds sessions in every project,
after the chats. Picked in the menu, the panel stays on General chat until another project is
picked, which starts in that project's repos again; ⌥⌘' is the way to one chat without leaving the
project you're on.

#### A folder that isn't listed

The repo menu takes a folder's path too, for a new project or a folder Codealong doesn't list:
type one from `~/` or `/`, or pick **Another folder…**, beside General chat, which puts the folder
most of your repos are in into the filter to type a name after. The folders in it whose names
start with what's typed are listed to go on from (a click or ⏎ puts one in the filter), ahead of
making a folder of a name only half typed. The folder itself is offered as a project of its own,
named after it (or the project of that name), and in the project the panel is on. Picking one
makes the folder when it isn't there (the one it goes in must be), adds it to that project's
`folders` in config.toml, and picks it once the board has it, which takes a moment: the chip says
it's being added, and Start waits for it. A folder a worktree is or is in picks that
worktree, and one a project lists already stays in it. A repo whose folder a project lists is that
project's, whatever its remote matches, so a new project's repo stays in it once it has a remote.
Nothing is listed as you type in Documents, Desktop, Downloads or Library, which macOS asks about
first, nor on another Mac (⌘D).

### Improve Codealong

*The bulb at the title bar's right end, beside General chat's bubble; ⌥⌘, from any app (`[shortcuts] improve`, Settings
› General)*

A session that improves Codealong itself, from whatever you just saw. The quick panel opens on
Codealong's own project and its source's main checkout, its input asking how to improve Codealong,
with a picture of every Codealong window that's up (the main window, project windows, the floating
bar or the bar in the notch, the peek, the waiting window, kept sessions, cards on the desktop; the
panel itself aside) as attachments, each named for its window. Describe what to change and start as
usual (the worktree, account, model and place are yours to change): the prompt is what you wrote,
then the pictures, so the agent sees what you saw. A picture you take off the strip stays out. What
you wrote and didn't start is the panel's draft with its pictures: ↑ in the panel brings both back,
starting in Codealong's source again, after it closes or Codealong relaunches. The
pictures are each window's own drawing, asked of WebKit, so macOS asks no screen-recording
permission for them, and they're kept as attachments are (`images/`).

A session a window shows with its conversation (the main window's panel, the peek, a kept
session, the notch's card, the waiting window) that runs in a Ghostty tab gets a picture of that
tab too, after its window's, named for it (*Ghostty tab of …*), so the agent sees what the
terminal showed beside what Codealong did: a prompt waiting there, say. That's a picture of
another app's window, which macOS allows only with the Screen Recording permission: the first
time one's wanted it asks (System Settings › Privacy & Security › Screen & System Audio
Recording), and the panel opens without it until Codealong has it, which may take a relaunch.
The tab is found as a send finds it, by a mark on its terminal, and its window by its title among
Ghostty's, a tab that isn't selected included; when another of Ghostty's windows has the same
title it's left out, since there's no telling which is the session's. The panel waits up to three
seconds for these pictures, and opens with the ones that came. iTerm2, Terminal, Rex and tmux
tabs aren't pictured. `codealong --snapshot --tab-picture <session key> <file>` finds a session's
tab and writes its picture to the file, as the command's own process.

Codealong's source is any checkout a scan finds whose `src-tauri/tauri.conf.json` is the app's, so
a clone under another name or a fork counts, and its worktrees carry a mark the phone reads too.
When it's in none of your projects the panel says so, with a button that adds a `[[projects]]`
table named Codealong for its repo (or its folder, with no remote); its worktrees come onto the
board, and the panel moves onto them. When another of your Macs has the source and this one
doesn't, the panel goes there, and the pictures go with the prompt. When no checkout is found, it
says to clone github.com/codealong/codealong into a folder Codealong searches. `codealong --snapshot --improve`
prints where a session would go.

In the installed Codealong (a release, which updates itself), no change made to the source shows
up until the next release, so before the panel asks what to change, a dialog over it suggests
switching to Codealong Dev, the build of the source that `scripts/relaunch.sh` makes and opens in
place of the installed app, with the same settings and todos. **Set it up with** starts a session
on the panel's account that does it: in the source's checkout when this machine has one, or else
in a chat of its own that clones github.com/codealong/codealong into the folder Codealong looks
for repos in (`scan`); its prompt points the agent at the repo's `docs/development.md` for what
building needs, has it run `relaunch.sh`, and has it say how to go back (open Codealong from
Applications). **Not now** goes on to Improve Codealong as above, and *Don't suggest this again*
keeps it from asking. Builds of the source (Codealong Dev, `npm run tauri dev`) never ask.

Codealong Dev doesn't update itself, but it knows the commit it was built from (when
`scripts/relaunch.sh` built it from a checkout with nothing uncommitted), and two minutes after it
opens, then every fifteen, it fetches origin/main in its source's checkout (the one Improve
Codealong starts in, or the one found in a folder Codealong searches when it's in none of your
projects) and counts the commits there since. Once there are any, *Update: N new
commits* shows at the foot of the sidebar, and Settings › General says so beside the version with
an Update… button. Either opens the quick panel on that checkout (a chat of its own when it's in
no project) with a prompt that has an agent
bring it to origin/main, stopping to ask rather than lose uncommitted changes or commits of its own,
run `relaunch.sh`, and say what's new. *Look for updates by itself* turns the looking off too.

*Hold new builds*, in Settings › General of Codealong Dev only (`[updates] hold`), stops a relaunch
from quitting the app you're using: while Codealong is open, `scripts/relaunch.sh` builds the new
copy, keeps it aside in the shared build folder's `held/`, and prints `Held: …`. The foot of the
sidebar then shows *New build ready · Switch* (ahead of Update), and Settings › General a Switch
button beside the version. Switch runs `relaunch.sh --switch` from the main checkout, which builds
nothing: it quits Codealong and opens the build that waited, as the relaunch would have, and what it
prints goes to `~/Library/Logs/Codealong/switch.log`. A build whose engine changed switches
Codealong's server over in place as it opens, which takes seconds on a quiet Mac and has taken
minutes on one short of memory, so holding lets you pick the moment. A later relaunch replaces the
build that waits with its own; one that goes ahead (the app closed, or the setting off) clears it.
Release builds don't show it: they wait for Restart to update already.

On the iPhone, the button at the top of the list does the same
with a picture of the phone's screen, kept on the Mac the session starts on.

### Skills by name

Type `/` and the start of a name at the start of what you write: only a skill that starts it is
run, as Claude Code runs one, so a `/name` later on ("the /usage endpoint") is words. In the quick
panel that lists the skills of the project's repos (their `.claude/skills`, `.claude/commands`,
`.agents/skills`, `.codex/skills` and `.cursor/skills`) and your accounts' own, the most run first; ⏎ or ⇥ finishes
the name. A repo's skill picks where the session starts, its repo, in a worktree chosen as new
work's is, with the rest of the line as its prompt, and the skill is written for the agent. A skill several
repos have is a row for each. Only accounts whose agent reads that skill's folder are offered, and
the line under the box says which are left out. An account's own skill is one row, which names the accounts
that have it; the session starts where the panel is set to, on one of them. In a session's reply box
the list has Codealong's own commands, then the skills of the session's worktree and of its
account: ↑ ↓ choose, ⇥ finishes the name, Escape puts the list away. There a `/` after a space
lists the skills too, without the commands: a skill named later on goes as typed, and the agent
runs it itself (Claude Code and Codex do). One that starts it goes as the agent
takes it: `/name` to Claude Code and Cursor, `$name` to Codex. Cursor reads its own skills folders
and Claude Code's, Codex's and the shared `.agents/skills`, in the session's own folder (not the
ones above it) and in your home, so their skills are offered on it too, each by the name of its
folder, as Cursor's command line runs it; only names of letters, digits, `-` and `_` run that way,
and a skill only for Cursor's app isn't offered. A Cursor app chat gets the prompt on the
clipboard, to paste into Cursor.

An account's own skills are its personal ones, its plugins' and the ones claude.ai syncs into it
(for Cursor, the ones it ships too), and for Claude Code also the skills Claude Code has built in: `/design` and `/slides` where the
account may use them, `/loop`, `/code-review`, `/verify`. Its commands, such as `/compact` and
`/model`, aren't skills and aren't listed. Codealong asks each account's Claude Code for those as
it starts, which spends no usage, and again every hour. OpenCode
and Antigravity can't be told to run a skill by name in a prompt, so they're offered none. A
session on another machine lists its skills as that machine reads them, its folder's and its
account's there, from a build of Codealong from 2026-10-23 or later; the quick panel lists only this
machine's.

A skill or command you ran with `/` in a Claude Code session shows in its conversation and on its
row as you wrote it, `/name` and the words after it, as any prompt does.
Claude Code's own commands that take no turn, such as `/model`, don't, nor does a run a schedule
started.

### Reusable worktrees

A worktree that takes one piece of work after another (its right-click menu's Reuse for new work, or
`codealong reuse on`), where others are kept for one piece of work each. A repo's main worktree
(named `main` on its heading, as git calls it) is reusable unless turned off; other worktrees are
reusable only when marked. Its heading in
Sessions grouped by worktree says Free while it holds no work:
nothing uncommitted or unlanded, and no agent at work; Landed once its PR merged, and Reusable
while its work is under way or in review. New work in a repo starts in its reusable worktrees, from
the quick panel's box and Jev's suggestions alike: the main worktree when it holds no work,
else the repo's free or landed ones, else the main worktree. Jev's suggestions join the work under
way in a worktree only when Jev is sure the work belongs there (see *Suggestions in the quick
panel*). A new worktree is suggested only in a repo where you often start in one from the quick
panel (three or more, and half your latest starts there), and a repo named in what you type keeps
other repos out of the suggestions. When a reusable worktree takes new work,
the sessions from before go last in its panel, under Earlier work, out of its status.
Settings › Projects lists them, and suggests worktrees whose branch has carried several merged PRs.

## Answering agents from anywhere

### Waiting on you

*⌥⌘. from any app, `[shortcuts] waiting`; Window › Waiting on you; ⇥ on a session in the quick
panel; the pop-out button beside the notch's pin*

A window of its own, sized and placed as you like and kept up until you close it, that works through
what waits on you one at a time: every session that needs you, then the PRs waiting on your review,
then your own PRs ready to merge, then unassigned todos that are due, then the sessions whose turn
ended, each the longest wait first, snoozed ones left out, or in the order Settings › Queue puts
them in (*What waits on you, and in what order*). With
Settings › Automation › Put reviews before sessions that need you (`[pull_requests]
reviews_first`, everywhere or for one repo, which a repo's team file can turn on for everyone), the
PRs waiting on your review come first instead, ahead of everything else; the notch goes
through them in the same order. A session moved to the top, one that paged you, one on urgent work
and a Loud one still come before them.

When you answer one of a bot’s questions and it still has others open, the waiting window
stays on the bot even if your answer starts its session under a new ID. Your draft follows it.

#### What waits on you, and in what order

*Settings › Queue; `[queue]` in config.toml*

The notch, the waiting window and the main window's panels go through what waits on you in
one order, Next (⌘]) going on to what comes after the one you're on (in the main window, within the
view: *The head of every panel*): by default the sessions that
need you, the PRs waiting on your review, your own PRs ready to merge, the unassigned todos that are due, the sessions whose turn
ended, and last the unassigned todos ready to start, each kind the longest wait first but the ready
todos, which go in your todo list's order. The waiting window has the due todos but not the ready
ones, which always wait and would keep it from ever saying nothing does. Settings › Queue lists them
in that order: drag one by its row or its grip, or press ⌃⌘↑ ⌃⌘↓ on its grip, to put the kinds in
yours (`order`). A box takes a kind out of what waits on you: PRs waiting on your review taken out
aren't on the bar or in the notch, nor counted beside the camera or in the mark's color, nor in the
waiting window, and your own PRs ready to merge work the same way independently; todos that are due taken out are among the
ready ones when they're ready to start; and the todos ready to start taken out leave the bar's
count of them and the end of the queue. The sessions that need you and those whose turn ended are
always in it, since they're what the bar is for, though they can be moved; and the todos ready to
start always come last, after the ones you skipped have come round again, since they're there to
pick up once nothing else waits. A kind put back goes where it comes by default. Todos come due
picks how long before its due date an unassigned todo joins what waits on you, from on the day to a
week before (`due_within`, in days, up to 30); an overdue one waits until a session is assigned, or
it's done or snoozed. The bar's line, and the closed notch's front of
it, have the kinds in your order.
A repo that puts its reviews first (Automation) still has its PRs waiting on your review go ahead of all of these, and a
session moved to the top, that paged you, on urgent work or Loud comes before everything (*What goes
ahead of the rest*). config.toml writes it as:

```toml
[queue]
order = ["needs", "reviews", "merges", "due", "unread", "ready"]
due_within = 0
newest_first = false
```

Order says which end of each kind goes first. Longest wait first, the default, makes each a queue:
what comes to wait on you joins the end, so nothing waits forever behind what's newer. Most recent
first (`newest_first`) makes each a stack: the latest to wait on you goes first, and one that comes to
wait while you're on another is the next you go to, ahead of the older ones and of any you skipped, a
session whose turn ended again after you answered it too. It turns round the sessions that need you,
the PRs waiting on your review, yours ready to merge and the sessions whose turn ended, in the notch,
on the floating bar, in the quick panel, the waiting window and the main window's panels, and under
Needs you and Your turn in Sessions sorted by status. The kinds stay in your order, what you moved to
the top still comes first, a finished turn that's only yours to read still comes after the rest of its
kind, and todos keep their own order: due ones by their day, ready ones as you have them. Working stays
the longest first, and Kanban's columns and the Map don't go by this. The iPhone app's Queue
goes by the same setting: with several Macs linked, that of the first linked that says one (from
Codealong 0.63 there).

PRs of yours that GitHub would merge now (open and not a draft, no conflict, nothing they still
wait on, every check passed, and not resting only on stale approvals), in a repo GitHub says you
may write to, and that GitHub isn't about to merge by itself (in the merge queue, or with
auto-merge on), wait on you as their own kind in the order (`merges`, after the PRs waiting on your
review by default), by when they last changed, when nothing else brings them to you: none of their
sessions on this Mac or another online Mac is at work on them (as Fixing in PRs has it), and their
primary session (see [PRs](#prs)) isn't in what waits on you with Merge and done for them in its
head (which has it for the first of its PRs that's ready, so the next waits by itself), so a PR
whose sessions are all done with isn't left unmerged and unseen. A
repo whose PRs are no longer read (its worktrees all back on its default branch) has none wait on
you on its last read's word. Each shows as its card, as a review does, with the
merge box in its header: merged from there, it leaves and the window goes on (see *Merging*); a
comment on it leaves it waiting. Snooze (⌃⌘1 to ⌃⌘7, the PR's menu, a few picked together, or
`codealong pr snooze`) puts one aside until its time, as it does a review, under Snoozed in PRs;
it's back then if it still waits. They're never first for a repo that puts its reviews first. The
mark counts them while `merges` is in the queue, as it does reviews while `reviews` is. On the floating bar and in the notch they're green on the line, a kind of their own behind the
reviews, counted under it in the open notch (*2 reviews*, *1 to merge*); the menu bar item's menu and the quick panel list them under Ready to merge, apart from Review requested.

A kind config.toml names that isn't one, one named twice, the sessions' two left out or the ready
todos put before another are said as an error in config.toml, and the rest is gone by as written:
a session's kind left out goes where it comes by default, and the ready todos last. With the bar
docked in the notch, ⌥⌘. opens the notch instead, on what waits on you, or with nothing waiting on
the end of what waits (below, under *In the notch*), and the button beside its pin opens
this window, on what the notch shows. Pressed while the
window is the one you're in, ⌥⌘. puts it away and gives the keyboard back to the app you were in;
with the bar docked it opens the notch even then, so close the window as you would any other. A
session shows as the card the bar's peek shows: the same header (the ways to open the session, the
check, ⋯), the session's whole menu on ⋯ and on a right-click, its conversation, and a box that
sends it a message where it runs (⏎ sends and stays, to watch the reply; ⌘⏎ or ⌘-click on Send
sends and goes on to the next), or what it waits on you to allow or answer (Answer, Allow, Always
and a bot’s last open ask go on to the next on a click here, in the Queue page and in the notch;
in Sessions a plain click stays and ⌘-click or ⌘⏎ goes on; ⌘⌫ denies). A PR shows with
its details and a box that reviews it (⌘⏎ approves, ⌥⌘⏎ comments, Review with… starts Codealong's
review on an account, as below). A click on a session's PR chip, or on a link to a PR in its
conversation, shows that PR here in the session's place, waiting on your review or not, with a link
back to the session at the start of its head; once it's merged, reviewed or snoozed, the window goes back to
the session rather than on, and says there how the PR went. Open in main window, in the PR's menu,
still opens it in the main window. A todo that's due shows as its card in the notch does, with
Start (⌘⏎, from the box at its foot), Done (⇧⌘E), Snooze (⌃⌘1 to ⌃⌘7) and Due… in its head, and
each goes on to the next; so does the window when the todo stops waiting while it shows (started
from the quick panel, done in another window). The box's other side, Ask (or `/side` and a question on Review), puts
questions about the PR to an agent on a Claude Code or Codex account (Auto's, on its own model and
effort, or one picked beside Ask in the agent menu, with a model and effort of its own): Codealong
hands it the PR's description, discussion and whole diff, it runs in a
checkout of the repo here (the PR's own worktree when there is one), and it reads and runs only what
looks; on Claude Code that includes `gh`'s lookups (a PR, its checks, issues, runs, searches), so it
can see GitHub as it is now when the checkout here is behind. The answers show above the box as a session's side conversation's do, and are kept to read
again (N earlier); neither GitHub nor anyone on the PR sees them, and Review keeps its text
meanwhile. It has no title bar: the card's head, with the window's buttons at its start, drags the
window (*The head of every panel*). ⌘E marks a finished turn seen, ⌃⌘1 to ⌃⌘7 snooze, ⌃⌘A archives,
⌃⌘R renames and ⌃⌘P pins it in Sessions. Once one is sent a message, allowed, reviewed, marked seen, snoozed or
archived, the next that waits on you takes its place. ⌘] or ⌥⇧↓ skips to the next (a skipped one
comes round again after the rest) and ⌘[ or ⌥⇧↑ goes back, ⌥↑ ⌥↓ step along what waits, and ⌃- ⌃⇧-
go back and forward through the ones you looked at. A message that doesn't go is back in its
session's box, and that session comes round again. With nothing waiting it says so, and how many
sessions are working, with the way to all of them in the main window; once you're through the last one, it says nothing else waits on you and how
that one went ("Fix the login: sent."), as the iPhone's end page does. The next that comes to wait
on you shows by itself. Brought up again while it's open, it stays
where you were; closed and brought up again, it starts on the first that waits. Where it was is kept for
the next launch.

### Terminals under a session

A session on this Mac can have terminals of Codealong's own, in a drawer under its box, in the
main window and wherever else the session shows as a card (the notch, the peek, a session kept on
the desktop, the waiting window), so Run on a command in its conversation shows what it prints
under the box you ran it from. There the drawer takes at most half the card. ⌃` (or New terminal
in the session's menu) opens one in the folder the session works
in, with the keyboard, and from the box again shows the drawer; ⌃` in a terminal hides the drawer
and gives the box the keyboard back, as VS Code's ⌃` hides its terminal. Each is a tab along the drawer's top, named by the title its program sets, else the
program running in it (`vim`, `npm`), else its shell; + opens another, × closes one (ending what
runs in it), and the chevron folds the drawer to its tabs. A tab says how a command ended, red
when it failed, and "needs input" while a command in it waits at a question (*Commands in your
terminal*), the drawer opening on it as it starts asking. Drag the drawer's top edge to make it taller; it stays that tall for every session.
The terminal is a real one: your login shell, with your profile, aliases and sign-ins, full-screen
programs, colors, the mouse where a program asks for it (Shift selects anyway), and Ghostty's own
emulator underneath, so what runs in Ghostty runs here. Drag to select, double-click a word,
triple-click a line, ⌥-drag a rectangle; dragging past the top or bottom scrolls on and keeps
selecting, faster the farther past it you hold the pointer, as in Ghostty. Shift-click takes the
selection from where it began to where you click, by words or lines when it began with a double-
or triple-click, as in Ghostty, Terminal and iTerm2: for a long one, click at one end, scroll to
the other and Shift-click there. Typing forgets where it began. ⌘C copies the selection, ⌘V pastes (a paste
with line breaks into a shell that would run each line asks first), ⌘A selects everything, and
⌘-click opens a web address. A right-click (or ⌃-click, which leaves the selection as it is) has
Copy, Select all and Copy all text, which copies its scrollback too, then Send to the session, Add
to the session's box and Add all text to the session's box. What it copies, sends or adds is what
was selected as you right-clicked; with nothing selected, the items for the selection are dimmed.
Send to the session sends the selection to the session at once, as a message from
its box would go, leaving what you're writing there alone: for what speaks for itself, like what a
command an agent asked you to run printed. A note under the terminal says it went; one that
doesn't go says why and is put in the session's box. The other two put the selection or
everything it holds at the end of what you're writing to the session, for you to say what it's for
and send: what you ran yourself in a tab an agent's command opened, say. Either way, up to 40
lines go as a code block; more go as a text file attached, which the agent reads. Nothing goes to
the session but what you send. ⌘ keys stay
Codealong's; ⌃ and ⌥ go to the program. On Linux copy and paste are Ctrl+Shift+C and V, and Ctrl
alone goes to the program. So in the notch, with a terminal holding the keyboard, Escape goes to
the program (Claude Code's interrupt, say) rather than putting the notch away: ⌘W puts it away,
⌃` goes back to the box, and the ⌘ keys for what waits on you (⌘] next, ⌘[ back, ⌘E seen) work
as before. A terminal showing in two windows at once has one size and one set of colors, which it
takes from the window you're in; the other draws it as it is until you come back to it.

The picture-in-picture button beside the chevron pops the terminal shown out into a window of its
own, beside the main window, floating over every window as a kept session does; the drawer then
says where it is, with a way to show its window or put it back. The window's strip drags it and
has the same ways back, and its right and bottom edges and the corner between them size it; it
opens at that size and place again after a relaunch. Terminals are drawn in Codealong's colors, light or dark as the app is,
and programs that ask for the colors are told them.

Marking a session done or archiving it closes its terminals. When a bot starts a fresh session
on this machine, the shells you opened in its drawer move to the new session first. They keep
their running programs, folders and scrollback. Tabs opened by Run, `!` or a command an agent
asked you to allow close with the old session, as does any terminal the agent itself ran in.

Terminals run in Codealong's server, so they carry on while the app relaunches or is
closed, and an open window picks them up as they were. An update of the app where it's installed
hands them to the new build as they are (below); a server that ends any other way (Restart
server, a crash) ends them. To keep using your terminal app for all of this, set `run_in =
"terminal"` in config.toml's `[apps]`: ⌃` then opens the session's folder in your terminal app as
before, and the commands below run in its tabs.

A session on another of your Macs has its drawer here too, of its terminals of Codealong's own
there, once Codealong on both is from 2026-12-16 or later: ⌃` (or New terminal in its menu, or +
in its drawer) opens a shell on that Mac, in the folder the session works in there, whatever
`run_in` says here, and a session running in Codealong's terminal there gets its switch between
conversation and terminal here too. They're drawn and typed into as this Mac's are: keys, the
mouse and selection, pastes, Copy and Copy all text, Send to the session, × to close one (a
selection sent or added to the session's box goes as a code block however long, which a
Mac from before files went along with a message takes too). Its screen comes from that Mac only while a window here shows it,
as what changed, at most ten times a second, in that Mac's colors; what's typed goes over the
link. They stay in this window: there's no popping one out into a window of its own. The drawer
shows only while that Mac has remote control on (“Let my linked devices act on sessions here” in
Settings › Devices there), as a drawer sizes a terminal to fit it: typing, pasting, sizing,
opening and closing act on that Mac as you, and each is written to its devices.log (not what was
typed). Only
Codealong's windows ask: the `codealong` command, which an agent may type, never does, here or of
another Mac, and a Mac takes them only from one whose build says so. A Mac from before shows no
drawer for its sessions. Once both Macs are updated (with remote control on there), allowing an
agent's `Run in your terminal` prompt or a schedule's shell commands, clicking Run on a shell
block, and running `!` commands in the box also run on the session's Mac from here.

### Sessions in Codealong's terminal

Codealong's own terminal can be the one sessions start in, in place of Ghostty, iTerm2, Terminal
or Rex: Settings › General › Terminal › Codealong (`terminal = "codealong"` in `[apps]`). A start
or a resume in a terminal then opens one of Codealong's, its shell typed the start's line, and the
session it makes lives there: its panel gets a switch under its header between its
conversation and its terminal, where you type to the agent directly. ⌃` in that terminal goes back
to the conversation and its box; Show in shows the terminal; its picture-in-picture button pops it
out into a window of its own, as a terminal under the box does. The drawer under the box keeps
the session's other terminals. Everything Codealong does to a session in a terminal is done
directly: what you send is pasted and sent with Return, Answer presses its keys, Close idle
sessions and Close stale terminals close it, and a start goes ahead while the screen is locked,
with no tmux needed. A folder opened in a terminal, or a background job attached to, is no
session's, and gets a window of its own. Claude Code and Codex turn on the keyboard protocol that
tells Shift+Return apart, so it starts a new line there; and a program that marks a redraw as one
(synchronized output, which both do) is drawn once it's done, never halfway.

The terminals carry on through an update: when an app of a newer build at the same place opens,
the server becomes that build in place, its terminals handed across with their screens, modes and
scrollback, and the agents in them never notice; macOS's privacy permissions they had hold, since
it's the same process. A server that ends any other way (a crash, Restart server, a Codealong of
another build or place replacing it) ends them; a session it cut off partway through a turn is
carried on, in Codealong's terminal again, as a session Codealong runs itself is after a restart
(`[sessions] continue_after_restart`). Privacy prompts for an agent in Codealong's terminal name
Codealong, not your terminal app, and what you let your terminal app reach (Full Disk Access,
say) isn't Codealong's until you let it too.

`codealong terminal attach <terminal>` shows one of these terminals in another, Ghostty or a
terminal over ssh, as it is (its scrollback, its screen, the program's modes), and what you type
there goes to its program; the terminal takes that terminal's size while it's attached, and
Ctrl+\ lets go, leaving it running in Codealong. It takes a terminal's id or a session's key
(the terminal the session runs in); `codealong terminal attach` alone lists them. It's for your own
terminal: run by an agent's session, it's turned down.

### Commands in your terminal

An agent can ask to run a command in a terminal of yours, as you (`codealong terminal run`): a
sign-in that opens a browser or asks for a password (`gcloud auth login`, `aws sso login`), a
command that needs your identity rather than the agent's, a dev server you should see. Its session
waits on you for it, wherever that shows (its panel, the notch, Waiting on you, the bar), in a card
headed "Run in your terminal", with the exact command and where it would run. Allow runs it in
a terminal under the session (*Terminals under a session*; or, with `run_in = "terminal"`, a new
tab of your terminal beside the session's), in that folder, in your login shell
(zsh or bash, interactive, with your aliases and your sign-ins, outside any sandbox): you can watch
it, type into it (a password prompt, a browser sign-in) and stop it with Ctrl-C. Once it ends the
tab says how, and Return there gives you a shell in it; otherwise the tab closes by itself 10
minutes after (Settings › General › Close a command's tab once it ends; `close_command_tabs_after`
in config.toml's `[apps]`, in minutes, 0 to keep it open), so tabs of finished commands don't pile
up. A tab you took a shell in is yours and stays. What it prints goes back to the agent, colors and
progress lines drawn over themselves resolved; what you type isn't kept, so a password typed at a
prompt that hides it isn't either. Deny tells the agent no, with what you write in the box when you write something. It's asked
every time: there's no Always, and only you allow it—on this Mac, from your phone, or from another
of your Macs' windows once both builds are updated and remote control is on here—never the agent's
command. The request goes away if the agent stops waiting for your answer.
Codealong's server going meanwhile doesn't end it (an app relaunched with a new build replaces
its server): the agent's command asks again once a server answers, for up to three minutes, so
the request comes back where you'd answer it, unless you'd allowed it just as the server went
and its tab ran it, when that run is your answer and you aren't asked twice.
Once you've allowed it, and while the agent waits for it to end, the session shows as working on
it, with where it runs and the command ("Running in Ghostty · `npm run deploy`"), however long it
goes without printing anything, rather than as stuck.
You run commands this way yourself too, with `!` in a session's box (*Replying*) or Run on a block
in its conversation (*Copy and Run*): no Allow, since you asked for it, and the session is told
what it printed once it ends. The iPhone app and your other linked Macs' windows run them too, on
the session's Mac where remote control is on (once both Macs are updated; the `codealong` command
still cannot). Meanwhile a session whose turn was over, waiting on your next message
or on your answer to its reply, shows as working on it, drawn with a clock as one waiting on a
command in the background is ("Waiting on your command · `npm test`"), out of Your turn and the
notch's count, its conversation ending with the command and where what it prints goes; once it's
sent, the turn the session takes on it is its own. A session taking a turn, or waiting on you to
allow something or answer a question it holds its turn on, stays as it is, and so does one what it
printed can't be sent to (below). One sent something after you ran the command, a server you leave
running say, went on without waiting for it: once its turn on that ends, it's in Your turn (or
told to the session it works for) as it would be without the command.
Either way, when the command stops at a question in a terminal under the session (`Continue?
[y/N]`, a password, `Press Enter to start`), the session needs you: it's flagged Needs input, with
the question ("Waiting for input · `Continue? [y/N]`"), in Needs you, the notch's count and
Waiting on you, since it asked; the drawer opens on that terminal, whose tab says "needs input",
so the question is in front of you (⌃` takes the keyboard there). What you type in the session's
box still goes to the session, not the command: you answer in the terminal, and once you type
there the session goes back to working on it. Nothing tells Codealong that a program is reading
what you type, so it reads the terminal as you would: the command has printed nothing for a couple
of seconds, the cursor sits after text on its line (not at the start of a fresh one), and nothing
under the command is using the CPU, so a build whose progress line sits still while it compiles
isn't taken for a question. A line that says it's busy (`Restoring the clone...`, `45%`) isn't
one either, unless it names a key to press. A command in a tab of your terminal app (`run_in =
"terminal"`) isn't flagged: Codealong can't read that screen as it shows.
When another session has gone on in place of the one you ran a command for, what it printed goes
to that one, which is also the one that shows the command while it runs: the copy a session goes
on as once you move it to another account, or the session a bot has now. A bot that has no
session just then starts its next one with it.
A session that couldn't be told leaves a notice saying so, with where to read what it printed: one
that's gone or waits on you, and one that takes a message only pasted into its app (a Claude app
session that isn't running, Antigravity's app, Cursor's), which isn't brought forward for it.
An agent can read what a run printed while it runs, interrupt it as Ctrl-C would, and close its tab
once it's done, but only while the tab is still the run's: once you've taken a shell in it, it's
yours, and stays.

### Floating bar

A small bar on top of every window, on every Space and over full-screen apps, with what waits on you
as a line coming toward you, as the iPhone's lock screen draws it: the one the queue goes to first
nearest, largest and named, and the rest behind it by kind, in the order the queue has them (*What
waits on you, and in what order*), after any that go ahead of the rest. A session is its emblem (or
its title's first letter) in a ring the color of what it waits as: amber when it needs you, red when
it failed, blue when its turn ended. A PR waiting on your review is an amber ring, one of yours ready
to merge a green one, and an unassigned todo that's due a gray one, each with its icon. A bell on a
ring says the session paged you, the urgent mark that its work can't wait, and a dot that it's on
another device, in that device's color. What there's no room for is counted at the end of its kind
(*+7*), a click on which lists it. Behind them, where the line fades, is a light for each agent
that's running, a hollow one when it only waits on a command it left in the background; more than
five are drawn close together, and a click lists them. After the line are how many sessions you
snoozed (the moon), how many others were started in the last day (the clock) and how many unassigned
todos are ready to start (the list), each a click away. The project button beside the mark shows one
project or all of them; a badge on it counts what needs you in the others. Rest the pointer on a
session, a light too, and its peek opens under the bar: the session's conversation, as its panel shows it,
and a box to answer it. (A click on a session in a card on the desktop opens it too, by the
card, and resting on one in a PR's or todo's panel in Codealong opens it beside the panel.) The peek never takes the keyboard by itself, so passing over the bar can't
take what you're typing elsewhere; click in it to type, and ⏎ sends where the session runs and puts
it away (Escape does too, keeping what you wrote with the session). A session waiting on you to
allow a tool call shows it with Allow and Deny above the box; its ⋯ button, or a right-click in it,
has the session's menu, as everywhere else. Until you click in it, the peek follows the pointer from
session to session and closes once the pointer leaves it; one that slides under a still pointer as
the line shifts doesn't move it. Once you've clicked in it, it stays on its session whatever
the bar does, until you send, press Escape or click somewhere else. Its header has the ways to open
the session, Main window (its icon alone in the peek, where there's less room), which brings
Codealong's window forward on the session, the check that marks it seen, the pin and ⋯, and the notch's
session and the waiting window have the same; snoozing, archiving, pinning, renaming and Open in main
window are in the ⋯ menu and the right-click menu, and the Sessions list's
shortcuts work on it once it has the keyboard (⌘E seen, ⌃⌘A archive, ⌃⌘R rename, ⌃⌘P pin in
Sessions). The pin **keeps the session on the desktop**: it gets a window of its own where the peek
is, which stays up whatever you do, floating over every window as the cards pinned to the desktop
do. Dragging the peek's right edge, its far edge or the corner between them to make it bigger keeps
it too, at that size, when you let go, and so does dragging it by its header, where you let it go. A
kept session is dragged by its header and sized by the same edges; sending leaves it open; its × (or
⌘W) takes it off the desktop; and it comes back at launch where it was left. Its Main window
button (Open in main window in its menu) brings Codealong's main window forward on the session while
leaving the kept window open. Resting on a session
that's kept brings that window up in place of a peek. Click a session to show it in Codealong,
selected in Sessions, and double-click it to open the session where it lives; drag it off the bar
(floating or in the notch) to pin its card to the desktop where you let go; right-click it for the
session's menu, with Reply here to answer it in the peek and Rename… to rename it there. A click on a PR
opens the waiting window on its card, and on a todo the quick panel ready to start a session for it
(a right-click on either lists all of its kind); docked in the notch, each opens its card there
instead (*In the notch*). What goes wrong, or what a send did that you should know, is said at the
end of the bar for a few seconds, by the emblem of the session it's about.

#### Snooze

**Snooze** (a session's menu on the bar or in Codealong, the peek's ⋯ menu, or the menu of
the ones the line only counts, for all of them): **⇧⌘H** (or ⌃⌘8, as before it), a click on Snooze in the head of a
session's or a PR's panel or card, or the first line of its Snooze menu (**Auto · …**) is Auto Snooze: it
snoozes for as long as what the session or PR waits on is likely to take, and wakes it early when
that happens. The button's tooltip says which, and the menu's line too (*Auto · Until CI
finishes*). For a session, the first of these that holds:

- **What it waits on**: a usage limit, until it lifts (or until its account has room again); a time
  an agent tagged its reply with; checks still running on its PR, until they finish (30 minutes at
  most); a turn under way, until it ends (30 minutes at most); a job or a polling command it left
  running in the background, 30 minutes.
- **What its reply says**: with `[decisions]` on, Jev's read of the reply: a day it says the work
  waits for, or how long it can wait, 15 minutes to a week. A read of 15 or 30 minutes from a turn
  over two hours old is passed over, three hours asked from 6 PM on runs to 9 the next morning, and
  a wait of three hours or more on an open PR also ends with anything new on the PR.
- **Otherwise** (offline, `[decisions]` off, or nothing read): on an open PR whose checks don't
  fail, three hours (9 the next morning from 6 PM), ending early with anything new on the PR; one
  that needs you or failed, an hour; one at work, until its turn ends; a finished turn you haven't
  seen, three hours (9 the next morning from 5 PM); anything else, 9 the next morning.

A bot's open questions can outlast its turn. Auto Snooze skips the turn-end wakeup for
them, with the usual one-hour fallback for a session that needs you.

A PR's goes by the PR: checks still running, until they finish (30 minutes at most); checks
failing, three hours (9 the next morning from 6 PM); a draft, 9 the next morning; ready to merge
with no review asked of you, an hour; a large one (500 lines or 15 files), three hours (9 the next
morning from 5 PM); any other, an hour. Each but the first and the merge ends early with anything
new on the PR. Anything new is the PR changing on GitHub (a push, a review, a comment), or its
merging or closing.

For a fixed time, ⌃⌘1 to ⌃⌘7 pick 15 minutes, half an hour, an hour, three hours, 5 PM (from the
morning until an hour before it; ⌃⌘5 does nothing while it isn't offered), 9 the next morning, or 9
on the Monday after it (a week on, when the next morning is a Monday's). **Pick a time…**, at the
end of every Snooze menu, brings the main window forward asking for a day and a time, whichever
window the menu was in. `codealong session snooze <session> [when]` snoozes one from a terminal or
an agent (`bot:<slug>` names a bot, and `codealong pr snooze <pr> [when]` a PR), defaulting to auto-snooze when `<when>` is
omitted or `auto`, or taking a span (`30m`, `2h`), a time (`5pm`: the next one), a day (`tomorrow`,
`fri`, `2026-11-03`: at 9) or a day and a time (`fri 2pm`, `fri 15:00 utc` for UTC's clock);
`--wake` wakes it. A
snoozed session leaves Needs you and Your turn (on the bar, in the quick panel and the waiting
window), and the mark stops counting it; the moon at the end of the bar
lists it with when it's back, to show it in Codealong, open it or wake it early. When the time comes
it's back as it is then, and one with nothing new (its turn already seen, or its process gone) comes
back as Your turn, so a snooze always brings its session back. A running session stays in Working
while snoozed, and sending a session a prompt ends its snooze. A bot's snooze carries across its
session rotations, hides its desktop ask bubble while it lasts, and ends when you write to or answer
it in Codealong or when it posts a new ask (`bot ask`) — a schedule waking the bot, or a prompt
typed straight into its terminal, leaves it snoozed. So does a turn a Claude Code
session takes by itself since you snoozed it (a scheduled check-in or wakeup, another session's
message, a background task's report) when it leaves the session waiting on you: its reply asks
you something or it's blocked on you, or it waits for you to allow a call or answer a question.
A turn that only reports keeps it snoozed until its time, but for one a wakeup in words started
on Claude Code before 2.1.322 (`/loop check the deploy`), which wrote those words as a prompt of
yours, so they end the snooze as yours do. A session on another device is snoozed on its Mac,
so it's snoozed there too.

When a session's last reply says its work goes on at a later time, with nothing for you or it to
do before then ("nothing more to do here until Thursday's cutover", "the freeze lifts
Monday"), Codealong offers a snooze until then: **Snooze until Thu 9 AM** on a line above its box,
in suggestions' card, the first line of its Snooze menu (**Auto · Until Thu 9 AM, as its reply
says**), and ⇧⌘H (or ⌃⌘8), in every window. It's only offered: nothing snoozes by itself. An agent
that tagged the reply so is named under the line's sparkle and in its menu's words; a decision model
isn't.
Jev reads the day ([Session status from Jev](#session-status-from-jev)): tomorrow, a weekday, a
date, in so many days or next week, up to a week ahead, and the snooze runs to 9 that morning.
An agent that read the session, such as an orchestrator, can say any time, an hour the reply
names included (`codealong session tag <session> --ending <how its reply ends> --waits-until
<when>`, when as `session snooze` reads it, and `thu 15:00 utc` for a time in UTC); its sparkle
then says *Tagged by* its title, with its note, and the menu **as *its title* read its reply**.
Either way, the reply's words count from when it was written: "tomorrow" in last night's reply is
this morning. When the reply waits for and how it ends are one read, so an agent says the time
only with how the reply ends, and its tag stands over Jev's day, taking it away when the agent
read no time; under a tag that only says something else (how far the work got, say), the day
stays Jev's and is said as Jev's. A reply read as asking you something is offered none: it waits
on you now. A turn the session takes by itself before the time ends the snooze only when it
leaves the session waiting on you, so where what such a turn reports matters (a scheduled
check-in, say), an orchestrator tagging the session is asked to give the time of that turn, while
Jev's day doesn't know of it. The offer is for the reply it read: it goes once the session
is sent something or takes a turn, once it's snoozed, and when the time comes. Such a session isn't [Finished](#finished-sessions), before the time or after it: the
work it put off is then due. A session stopped at its usage limit is offered a snooze until the
limit lifts, or until its account has room again, the same way, its Limit's button in place of the line above its box
([Usage limits](#usage-limits)).

#### Quiet

**Quiet** (beside Snooze, in a session's menu anywhere, or for several picked in Sessions) is for a
session that loops or wakes on a schedule: a turn it ends is idle rather than Your turn, so it's in
no queue, on no pill and off the mark, and it waits on you only when it needs you (it asks you
something, waits on a call to allow, or stops with an error). It stays quiet until you uncheck
Quiet, whatever it does meanwhile; Mark as unread, or a snooze that ends, still brings it back. Its
row has a Quiet chip and its header says quiet. A session on another device is quieted on its Mac,
as a snooze is.

#### Loud

**Loud** (after Quiet, in a session's menu anywhere, or for several picked in Sessions) is the
opposite, for a session you want to hear from first: each time it waits on you it goes ahead of the
rest (*What goes ahead of the rest*), through your replies and whatever else it does, and its row and
header have a Loud chip. A session is Quiet, Loud or neither: making it one takes the other off. It's
Loud until you uncheck it. Archived or marked done, it's out of the way as any is, and Loud again if
you bring it back.

With notifications on (*A notification when a session asks you something*), your phone is told each
time it stops, not only when it asks you something. It brings back nothing you've seen and wakes no
snooze. What a helper of a Loud session asks you goes
ahead with it, though the helper isn't Loud itself. Of a bot's session, Loud and Quiet are said of the
bot, whichever session it goes on in (*Bots*). One moved to
another account stays Loud, and one on another device is made so on its Mac, which needs a Codealong
that knows of it: a device from before lists a Loud session as one you moved to the top.

Only you make a session Loud: in Codealong, on your phone, or in your own terminal with `codealong
session loud <session>` (`--off` takes it off), which is turned down in any session.

#### Seen by its agent

A session's own agent can say that the turn it's taking needs nothing from you, with `codealong
session seen me --note "<what it came to>"` as the turn's last step: a loop's tick or a check that
found nothing new, a watch with nothing to report. Once that turn ends it's idle rather than Your
turn, so it's in no queue, off the bar and the mark, as a quiet session's is, but for that turn
alone. Its row has a Seen by agent chip, whose tooltip has the agent's note, and its header says
seen by its agent, until you look at it. It holds only for the turn it was run in, and only if
that turn ends as Your turn: a reply Jev reads as asking you something, a call to allow, a
question, an error and a turn cut short (a lost connection, a usage limit) still wait on you. A
prompt sent after the mark, by you or anyone, or a turn that starts after it (a scheduled wakeup,
another session's message), makes it void. Mark as unread, a side conversation's answer and a
snooze that ends still bring it back. An agent can mark only its own
session's turn, and the orchestrator does it on its quiet ticks.

#### What goes ahead of the rest

A few sessions go ahead of everything else that waits on you, in one order wherever Codealong lists
or steps through them:

1. the ones you moved to the top, the latest first (*Move to top*);
2. the ones that paged you, the latest first (*Paging your phone*);
3. the ones on urgent work, by what they wait on you for and for how long, as the rest go (*Urgent
   work*);
4. the ones you made Loud, as urgent ones go among themselves (*Loud*);
5. the ones an agent moved to the top, the latest first.

In Sessions and on the bar each leads its own heading or group rather than leaving it, so one on
urgent work whose turn ended is first under Your turn, and Next (⌘]) goes to it before what's under
Needs you. The quick panel lists them together, under Ahead of the rest. Each says what it is with a
chip: a quiet **Top**, a quiet **Loud** with a loudspeaker, **Urgent** with a siren, and **Paged
you** with a bell and a ring round it.
Why is on the chip in the session's header, in the main window, the notch and the waiting window, and
in its tooltip in a list.

#### Move to top

**Move to top** (beside Snooze, in a session's menu anywhere, ⌃⌘0, or for several picked in
Sessions, which keep the order they're listed in) puts a session first in every queue: the notch
and the waiting window go to it first and ⌘] there and in Sessions' panel, ahead of what needs you;
it leads its own group on the bar, its heading in Sessions and the quick panel's list. Its wait isn't changed, so the times beside it still say how long it waited.
It's first until you take it up: send it something, or mark its finished turn seen. One that's
running is first once its turn ends, and one whose turn you'd already seen waits on you again as
Your turn. Several moved go the latest first. **Back in line**, where Move to top was, puts it back
in its place, and so does snoozing it (moving a snoozed one up wakes it). Its row and its header have
a Top chip.

An agent can move one up too, with `codealong session raise <session> --note "<why>"`, as an
orchestrator does for what other work waits on (`--lower` puts it back). Its chip's tooltip names the
agent's session, with why. Every one you moved goes ahead of the ones agents did, an
agent can neither move nor put back one you moved there, it can't move up a session you snoozed,
and once you put one an agent moved back in line, it can't move it up again until the session is
sent something or its status changes. A session on
another device is moved on its Mac, as a snooze is.

#### Urgent work

A session can say the work it's on is urgent: something is broken for people now, a deadline is hours
away, others are blocked until it's done. It runs `codealong session urgent me --note "<why>"`, and
the note, 160 characters at most, shows on it. Urgent is the work's rather than one turn's, so it
stays through your replies and shows while the session works, and each time the session waits on you
it goes ahead of the rest (*What goes ahead of the rest*). It never rings your phone, wakes a session
you snoozed or brings back one whose turn you've seen.

While it is, **Urgent** is checked in the session's menu (or in that of several picked in Sessions):
pick it there to clear it. To have a session go first by your own word, make it Loud (*Loud*). Urgent
also ends:

- when its work is finished (see [Finished sessions](#finished-sessions)), or you archive it or mark
  it done;
- when the session says so (`--off`);
- a day after it last said it, unless the session is waiting on you then: it ends once you've seen
  that turn.

An agent marks only its own session, and once you clear one it can't mark that session again for a
day, whatever you send it meanwhile. A helper can't
mark itself: it's as urgent as the session it works for, and says whose work that is. A session moved
to another account takes the mark along.

#### Paging your phone with Bark or Pushover

If you tell an agent “Page me if the build fails”, it can run `codealong session page me`.
Moving a session to the top of your queue never pages you, nor does marking its work urgent. Paging
is off until you set it up on the machine that runs the agent. Choose one service. Codealong calls it
directly.

**Bark for iPhone**

Install [Bark](https://github.com/Finb/Bark) and allow notifications and Critical Alerts.
Run `codealong config bark` in your own terminal. At the hidden prompt paste just the device
key, the part after `https://api.day.app/` and before the next slash in Bark's example URL.
The public service is free. For a [self-hosted server](https://github.com/Finb/bark-server),
run `codealong config bark --server https://bark.example.com` with your own HTTPS address
and use that server's key. Give just the server name and optional port, without a path.

Codealong keeps the key and server together in the OS secret store. Setup and `--check`
don't send the key anywhere, so only a page tests delivery. Bark gets one critical notification
request with up to 30 seconds of ringing. Codealong can't stop that sound once sent. A page shows
Bark's icon rather than Codealong's: Bark fetches an icon before it shows an alert, which could hold a
page back.

**Pushover for iPhone or Android**

1. Install [Pushover](https://pushover.net/) on your phone and allow notifications. To hear pages
   through silent mode, enable Critical Alerts in Pushover on iPhone, or alarm playback for
   emergency messages on Android. Check the volume there.
2. [Register an application](https://pushover.net/apps/build) for Codealong. In your own terminal
   run `codealong config pushover --device phone`, replacing `phone` with one device name from
   your Pushover dashboard. Paste the application's API token and your personal user key at the
   hidden prompts. Codealong verifies the destination without sending a page and keeps the keys
   and device together in the OS secret store. Run it again to replace them.
   Codealong checks the device before each page because [Pushover](https://pushover.net/api)
   can deliver to all your devices if a name becomes invalid.
3. For Codealong's icon on its alerts, upload [it](https://www.codealong.com/icon-192.png) as that
   application's icon on Pushover's site. Pushover shows the application's icon with each message, so
   Codealong can't send one.

**Who can page you**

In Settings › config.toml, set `provider` to `"bark"` or `"pushover"` (the default when
omitted). Only that service is used, even if it fails. Replace these examples with just the
callers you trust and save.

```toml
[paging]
provider = "bark"
enabled = true
allow = ["project:Northwind"]
```

Use `project:` followed by the exact project name from Settings › Projects, including spaces
and capitalization. This lets every current and future session in that project page you,
including helpers, bots and scheduled runs. Permission follows the worktree or folder where
Codealong lists the session. As most of its recent work moves to another project, the session
can gain or lose permission, even if it started elsewhere. A worktree that lists it only as
a visitor doesn't count. Neither does Elsewhere.

You can mix projects with individual permissions in the same list, for example
`allow = ["project:Northwind", "bot:nightly", "schedule:s-daily", "claude:atlas:oak"]`.
Use a full session key from `codealong sessions`, a bot's slug from `codealong bot list`, or
a schedule's full id from `codealong schedule list`. Bot and schedule grants cover the latest
session they started with a confirmed key. If a bot resumes as a copy, its grant follows a
confirmed handover on the same account without an increase in permissions. A separate fork
doesn't inherit the bot's grant. Codealong keeps each copy's origin for 90 days. Once it drops
the first copy's record, it can't verify the whole chain. Start the bot afresh to restore its grant.

Pausing a bot or schedule suspends that grant. A project or session grant still applies.
Outside an allowed project, use the full session key for a helper, a session started before
paging was available or a terminal whose key was inferred later.

A page needs a live local session Codealong can identify by process. Archived or snoozed
sessions can't page. Ask the agent to run `codealong session page me --check` to check
permission and whether the chosen service's keys are stored without sending a page.
For hosted sessions, the agent must run the command directly and its harness must record
the call. Running it in a separate terminal can't identify the session.

By default the service gets “An agent needs your attention.” To send a short reason with
`codealong session page me --note "The build failed"`, add `include_note = true` under
`[paging]`. To have a tap open the session in Codealong for iPhone, add `session_link = true`. Those
options share the first line of the note (up to 240 characters) or the session key with the service,
and a note can appear on your lock screen. The key holds the session's harness, its account's name and
its id, not its title. A session in a boundary shares neither: its page has no note, and with
`session_link` on a tap opens Queue in the app, where the session is first or near it, by a link that
names no session. To have its page open the session itself, let its boundary share the key (see
*Boundaries*). The same goes for a bot that has run or asked in a boundary, wherever it runs now, as
what it goes on from can be from inside.

Pushover repeats the page every 30 seconds for up to five minutes. Acknowledge it in Pushover
to stop it. The running server also asks Pushover to stop when you reply in Codealong, snooze
or archive the session, remove its grant, change providers or set `enabled = false` to turn
paging off for everyone. If the computer goes to sleep or the server restarts, acknowledge on the phone.

Codealong allows one page attempt per machine per five minutes across both services, even if
the server didn't get an answer. An accepted page means the service took it. Only you can
tell whether you heard it.

**In Codealong**

A session that pages you goes to the top of what waits on you at once, after any you moved there
yourself, with a **Paged you** chip that says when and why. One whose turn goes on is under Needs you
meanwhile, still working, so you can answer it or stop it as you can any. It's there until you take it
up: send it something, answer what it asks, mark it seen, snooze it or put it **Back in line** (after a
No in its own terminal, tell it what to do instead or mark it seen). An agent putting it back in line
doesn't take the page away. If the phone may not have rung (the service couldn't be reached, or
another page went out in the five minutes before), the session goes to the top all the same and its
chip says **Tried to page you**, unless an earlier page of its that rang still stands. A page you
haven't allowed moves nothing. The note shows on the session here even with `include_note` off or kept in
by a boundary, which are about what the service is sent.

#### A notification when a session asks you something

*`[notifications]` in config.toml*

Codealong can tell your phone by itself each time a session comes to be labeled *Asks you*: its
reply asks for what its work stops for, its agent asks with its harness's question tool, or a bot
asks you.

```toml
[notifications]
asks_you = true
through = "codealong"   # Codealong for iPhone, or "paging", the service [paging] names (the default)
```

It's an ordinary notification, not a page: it rings once, goes by your Focus and your phone's
silent switch, and repeats nothing. It needs no grant in `allow`. One goes out once a session has
asked for 30 seconds and still does, so a question you read or answer at your computer in that time
sends none, and each question is told once, each of a bot's open asks by itself. A call to allow, an error and a turn that only ended
send none, but from a Loud session (*Loud*), nor does a session that's snoozed, archived or in a worktree kept out of sight, nor one
on another of your Macs, which tells your phone itself when it's set up there. Several at once
come as one. When one can't be sent, a notice says why. Pages always go through the service
`[paging]` names, whichever way these go.

A **Loud** session tells your phone each time it stops, by the same rules: its turn ended, with the
last of its reply, a call to allow, an error, or a turn found stuck (told as it's found so), as well
as its questions. Its helpers don't.

**Through Codealong for iPhone**

Your own build of [Codealong for iPhone](https://github.com/codealong/codealong-ios) shows them, with
`[paging]` on or off. A tap opens the session, or Queue when several came as one. Each machine sends
to Apple's push service itself, with a push key from your Apple developer account (a paid membership:
a free Personal Team has no push notifications), so nothing goes through a server of Codealong's.

1. In your [Apple developer account](https://developer.apple.com/account/resources/authkeys/list),
   under Keys, add a key for Apple Push Notifications service. Configure it for the **Sandbox**
   environment, which an app you build and install yourself goes by, and as **Team Scoped**, or for
   the app's ID alone once it's listed there. Download it. Apple gives you the file once.
2. On each machine that should tell your phone, run
   `codealong config apns ~/Downloads/AuthKey_ABC123DEFG.p8` in your own terminal, with your file's
   name. It puts the key in the OS secret store and sends nothing. Then keep the file somewhere safe
   or delete it.
3. Set `asks_you` and `through` as above on each of them.
4. On the phone, turn on **Notifications** in Codealong's Macs. It tells each linked machine where to
   send as it connects, and shows under a machine's name what's still missing there.

What a notification says is the session's title and its question, or how a Loud one stopped. The machine seals both, with the
link, so that only that phone can open them: Apple gets “A session asks you something.” (or “A Loud session stopped.”), which also
shows if the phone can't open one, and which of your machines it's from. So `include_note` and
`session_link` don't apply, and a session in a boundary is told like any other, as the phone already
shows it whole. Whether the words show while the phone is locked is iOS's Show Previews, in its
Settings › Notifications › Codealong.

A Focus that narrows the phone's Queue to some projects (its Codealong filter) silences the others'
too.

Unlinking the phone stops them. Unlinked on the phone while the machine is away, they go on, without
the session's words, until you unlink the phone there too.

**Through Bark or Pushover**

With paging set up (above) and on, the service `[paging]` names carries them. As with a page, by
default it gets only “A session asks you something.” `include_note`
under `[paging]` adds the session's title and its question (or how a Loud one stopped), and `session_link` makes a tap open the
session in Codealong for iPhone, or Queue there when several ask at once. For a session in a
boundary, or a bot that has run or asked in one, no title or question is sent, and a tap opens Queue
too, by a link that names no session, unless every such boundary has `session_link` itself (see
*Boundaries*): the link then opens the session, and sends its key: its harness, its account's name
and its id.

Through Bark it has Codealong's icon, with Bark's as a small badge on it. The icon is sent as an
address, so your phone fetches the picture from codealong.com, which Bark does once and then keeps;
when it can't, the notification comes 10 to 30 seconds later with Bark's icon. iOS treats one with an
icon of its own as a message, which by default isn't held for the Scheduled Summary. Through Pushover
the icon is the one you gave its application (above).

#### Suggested replies

An agent that reads your sessions for you can suggest what you might answer each one: start a
session and ask it to go over what waits on you (`codealong sessions --waiting`, then `codealong
session transcript` for each), and it suggests replies with `codealong session suggest`. They show
above the session's box, in every window that has it (Sessions' panel, the peek, the notch, the
waiting window), in a card of suggestions' own color with no heading: who suggested them, and the
note it left, are under the pointer on its sparkle, which a click or the keyboard opens to read, and
its × dismisses them. A snooze Jev or an agent suggests is in a card of the same color, which goes
once its session moves on. A click sends one as yours, as it
is, the way ⏎ sends what's typed, leaving what you'd typed in the box; ⌘-click sends it and goes on
to the next that waits on you, as ⌘⏎ does; ⌥-click puts it in the box to change first; ↑ from the
empty box goes through them, ⏎ sending the one you're on. **⌘1** to **⌘6** send them from the
box, as the quick panel's ⌘1 to ⌘9 pick its rows, and from anywhere in the notch and the waiting
window; once ↑ has taken you into them, a number alone does. Each shows its key while it works; from
Sessions' list, where ⌘ and a digit open the row's places, they show their arrows instead. A reply's right-click menu has the same,
and × takes them all away. The box stays yours to type in instead, and nothing reaches the
session until you pick. While it waits on a call to allow, a reply denies the call and is sent
instead, as what you type would be. For questions it asks you, the agent picks among their own
choices instead (`codealong session suggest --pick "<choice>" "<why>"`): the question box shows
them picked, each with a sparkle and its why in a few words, and the box's top row has the sparkle
with who picked them and any note under the pointer, and × beside it, so one click on Answer
answers with them, and a choice of yours takes a pick's place (× takes away the ones you haven't
touched). Its row has a sparkle chip, whose tooltip lists them. They answer the reply the agent read: one
written after you'd replied since is turned down, as is one while the session takes a turn, so a
suggestion for the turn before never appears after your answer. They go as soon as you send the
session something or answer what it waits on (a question, a call to allow), in every window at
once; once a turn of its starts; and once a turn ends that ended after they were given (answering a
question ends one without Codealong seeing it work). Suggesting again replaces them. A
session on another device keeps them on its Mac.

#### Queues, the line and the mark

Needs you, Your turn and Working are queues, the longest first, so a new one joins the end instead
of pushing an old one down, and the notch works through them first come, first served (or Needs you and
Your turn the most recent first, with Settings › Queue: *What waits on you, and in what order*); only a
session moved to the top, one that paged you, one on urgent work and a Loud one go ahead (*What goes ahead of the
rest*), and in Your turn the finished ones, which are
only yours to read, come after the rest (see [Finished sessions](#finished-sessions)). On the line
the kinds go one behind another; when it runs out of room, the kind with the most gives way first,
down to a count of it, but the first of all always shows. A session picked from what a count lists,
or from the recent ones, shows in Codealong's window. The mark brings Codealong forward; drag the bar by it or
by its gaps. Its node, the part that carries the status color, moves as things happen: it breathes
while agents work, beats as a turn ends (twice as something starts to need you), sends its color
once round the C as a new session starts working, and lets a dot go as you send a session a message
from Codealong. Point at the mark and the C turns once about the node, and turns back as the pointer
leaves. With Reduce Motion on it only changes color. A short sound goes with what starts to wait on
you (*Sounds*).

#### In the notch

**In the notch**, where the bar starts on a Mac, it docks at the top of the screen: one black
shape with the notch, dark whatever the theme, with the line of what waits on you (*Floating bar*)
running through the camera: the first three on its left, and on its right how many wait in all, in
the first one's color, and a light for each agent at work. The count is every active kind in `[queue]
order` except ready todos added up (by default Needs you, PRs waiting on your review, your PRs ready
to merge, due todos and Your turn), which is what ⌥⌘. goes through (it pulses for a new one that
needs you). With nothing waiting, the mark is on the left and the count is of what's working; the
mark stays there too while a session listens, its center red. Your other Macs' sessions are among
them while those Macs are connected, each with its Mac's color (*Your other devices*). Rest the
pointer on it for a moment, or click it, and it opens down into the whole line, how many there are
of each kind under it and then the first three by name, with what each asks of you, or with nothing
waiting what's running. There's room there for every agent at work to be on it as itself, off the
line's end: its emblem in a gray ring that turns while it works (with Reduce motion on, it doesn't),
which closes in its color as it comes to wait on you. One that only waits on a command it left in the
background is after those, dim, its ring still. When there isn't room for everything, the ones at
work are counted first (*+19*, a click on which lists them), before any that waits on you is. Point
at one on the line and its name, place and age take the counts' place, or with a session open, go on
the rule over it.
The mark and the project are beside the camera, with how many sessions are snoozed and recent and
how many todos are ready to start. It closes a moment after
the pointer leaves, and stays open while one of its menus is up. Open, it's one width whatever it
shows, a session's (its usual width, or the one you dragged it to): the line folds to
fit it, and a note such as how a review went goes under the line, rather than widening it as they come and go. The pin at the end of its right
side, or Keep the notch open in its right-click menu, keeps it open until you unpin it, across
launches. The button beside the pin pops out into the *Waiting on you* window, on the session, PR or
todo the notch shows (which it puts away); with nothing shown, the window opens where it was, or on the
first that waits, to work through what waits there instead. There's no peek beside a docked bar: click a session on the line, or its name under it, and the
notch opens further, into that session in the names' place, its header, its conversation and the box that answers it, dark as
the notch is; ⌥⌘. from any app opens it on the session that waits on you, and with nothing waiting,
though some run, on the end of what waits: a short card under the line that says nothing waits on
you, with a tip under it (*Tips*), rather than the *Waiting on you* window. A click on the notch itself opens it on the one you
looked at last, running or not, and on that card only with nothing on the bar (or tucks a meeting
offer away while one is showing). A PR waiting on your review opens it
the same way: the PR's card, with its details and a box at its foot that
reviews it. It has the keyboard from the click, with the cursor in the box, and works through what
waits on you as a session's panel in Sessions does, with the same keys: ⌘⏎ sends (or allows what the
session waits on) and goes on to the next that waits on you, ⌘E marks a finished turn seen and goes
on (from one that runs it goes on all the same), ⌘] or ⌥⇧↓ skips to the next and ⌘[ or ⌥⇧↑ goes
back, ⌥↑ ⌥↓ step along the bar's sessions, the running ones too, and ⌃- and ⌃⇧- go back and forward
through the ones you looked at there. The card's head is its panel's (*The head of the panel*): the
session's name, and beside it how the last one went (a message that didn't go after ⌘⏎ went on says
why there, or under the line, by its session's emblem, once the notch has closed), then what's commonly done to it, each
an icon that says its key, ⋯ with its menu, Back (⌃-), Next (⌘]) with how many wait after this one,
and × (esc). The PRs waiting on your review,
your PRs ready to merge and due todos are in that same list, in `[queue] order` (Settings › Queue),
so the keys go from one to the next. On a review ⌘⏎ approves, with what's in the box as the review's text, and ⌥⌘⏎ comments, which needs
text; the head has Snooze (⌃⌘1 to ⌃⌘7), Review with (⌃⌘R starts one on the reviewer Settings names,
else Auto's; the button picks) and GitHub (⌃⌘G); Request changes is a button in the box, with no
key, and needs text too. Any of those settles GitHub's request to you, so the PR leaves what waits on you and the next
takes its place at once, in every window (the notch's count, the bar, the mark), the review
going to GitHub behind it; one GitHub refuses comes back round with what you wrote, and the head
says why. What you wrote stays with the PR until it goes, so
skipping and coming back loses nothing. ⌘E on a review skips it, as there's nothing to mark seen.
A click on a session's PR chip, or on a link to a PR in its conversation, shows that PR's card in
the notch too, in the session's place, whether it waits on your review or not, with a link back to
the session at the start of its head (⌃- goes back as well). Merged, reviewed or snoozed there, the PR goes
back to the session rather than on, and the session's head says how the PR went, as a PR shown
from a session's panel in the main window leads back to it. Snooze is dimmed when
neither your review nor your merge waits on the PR, and Open in main window in the PR's menu still opens it in the main
window. One the queue goes on to later, as a review, leads back nowhere, however you come back to it.

Todos wait on you there too, while no session is assigned to them. An unassigned one due within
`[queue] due_within` days (today or before by default), and not done, comes after your PRs ready to
merge and before the turns that ended by default,
the most overdue first, with a calendar on the line; once nothing else waits, the
queue goes on to the unassigned todos ready to start, in your order, which don't count, since there
are nearly always some. Settings › Queue changes that order
and what's in it (*What waits on you, and in what order*). A click on one that's due opens it, and
on how many are ready, beside the camera, the first of those (the floating bar opens the quick panel
instead). A todo's card has the todo as its panel in Todo shows it, its changes saved as you go, and
at its foot a box that starts a session on it in the worktree it's linked to, on the account its
agent menu picks (Auto as the quick panel has it), told the todo and what you write after it: ⌘⏎
starts it and goes on to the next. Its head has Start (⌘⏎), Done (⇧⌘E), Snooze (⌃⌘1 to ⌃⌘7: out
of what waits on you until then, its due date as it was), Due… (another day deals with it for now:
the card goes on, and one still due comes round again) and Next, with how many wait on you after it,
the ready todos apart. One linked
to no worktree has nowhere to start from there: Start opens the quick panel on it, which asks where.
The one shown is ringed on the line. Marked seen, snoozed, closed or archived, a session leaves what
waits on you and the next takes its place. With none left, the end of what waits does (when you
answer, allow, press ⌘⏎, or ⌘-click Send on the last one too): it says nothing else waits on you
and how the last one went, and keeps the keyboard
until you put it away as you would a session (Escape, ⌥⌘., a click elsewhere). What comes to wait
on you while it's up takes its place by itself. Drag the session's
bottom corners or its bottom edge to size it: the notch stays centered, so a corner pulled out
widens it as much on the other side, it keeps the size across launches, and a double-click on a
corner gives it its usual size back. Escape, a click on it on the line again or a click anywhere else puts
the session away and the app you were in has the keyboard back; if another app takes the keyboard
while the pointer is still on it, it stays until the pointer leaves. A session picked from the ones
the line counts or the recent ones shows there too, a double-click on one still opens it where it lives, and the pin in the session's
header keeps it on the desktop in a window of its own, where it was. A screen without a notch (an
external display) gets one drawn at the top center of its menu bar. Drag the notch itself to put
it on another screen: closed, from anywhere on it; open, from the black around the camera, since
its line, buttons and session keep their own drags and clicks. It closes and slides along the top
of whichever screen the pointer is on, and docks there when you let go. It stays on that screen
across launches; while the screen isn't connected the notch is where it would be by itself (on the
MacBook's own screen, else the one with the menu bar) and goes back once it is. Dragged back to the
screen it picks by itself, it follows that again. The three buttons at the top
right of the window float the bar, put it in the notch or put it in the menu bar (*Menu bar icon*),
and picking the one that's on turns it off, as do Window › Floating bar, Bar in the notch and Menu
bar icon and the bar's own right-click menu. Wherever you leave it is where it is at the next
launch; on Linux, which has no notch, it starts floating.

### Menu bar icon

*The third of the buttons at the top right of the window, Window › Menu bar icon, or Move it to the
menu bar in the floating bar's right-click menu*

The bar can be an icon in the menu bar instead of a window: Codealong's mark, with the number of
sessions that need you beside it. The mark is dimmed while the app isn't connected to Codealong's
server (it's starting, or being started again). Its menu lists what the bar shows, under Listening,
Needs you, Review requested, Ready to merge, Your turn and Working, five of each with the rest a
click away in the main window; picking a session or a PR opens the waiting window on it, to read and
answer it there. Below them are Open Codealong, Waiting on you… (and Listen now… with voice on), and the server: whether it's running and how many
sessions it runs, and Restart server, which cuts off the turns of the sessions Codealong runs and
lets them carry on once it's back (*Cut off*); an update hands them over instead. Last come Settings… and the two
ways to quit: Quit Codealong leaves the server running, with every session Codealong runs, your
schedules and your reviews, and Quit Codealong and stop its server does what `codealong server
stop` does. The icon is there for as long as the app is: quitting takes it away with the app,
whatever the server does (*Codealong's server*). On Linux it's a tray icon whose menu opens however
it's clicked, which a desktop without a tray (GNOME without its AppIndicator extension) doesn't
show; there the bar floats instead, and goes to the menu bar once a tray shows up within two
minutes of the app opening or at the next launch.

### Pin to desktop

*A session's, worktree's, todo's, PR's or bot's right-click menu, in any view or on the canvas; or
drag it out of its window: a row (or a worktree's heading) out of the Sessions, PRs or Todo list, a bot out of the sidebar, a result out of the quick panel, a session off the bar*

Puts its card, the one a board's canvas shows, on the desktop, floating over every window, on every
Space and over full-screen apps as the floating bar does. A dragged card follows the pointer from
where it leaves the window and stays where you let go; back over the window, the drag pins nothing.
A pinned row dragged to the desktop leaves its list's pins: it moves there. A worktree's card lists
its sessions that are running or waiting on you, a todo's its sessions, and a PR's the ones that
worked on it and are running or waiting on you; a click on a PR's card, or on a worktree's PR chip,
shows the PR in Codealong, and a double-click opens it on GitHub. Drag a card where you want it; it stays there across
launches. Click a session (its card, a session line, or a todo's card) to open its peek beside the
card, as resting on it on the bar does, with the keyboard in its box; click again to put it away. Double-click
to open what it shows where it lives (a todo without a session starts one in the quick panel).
Right-click it, or a session line in it, for that session's (Rename… renames it in its peek),
worktree's or todo's menu, where Remove from desktop takes the card off; the menu in Codealong also
offers that once it's pinned.

A bot pinned to the desktop is its face alone, the picture or emoji it wears with no tile behind
it, and where it stands at its lower right corner, the most urgent of it and its helpers, as in
the sidebar. Pin to desktop on a bot's session, or dragging it out of a list or the quick panel,
pins the bot, so its card follows it from session to session (it dragged off the bar pins the
session, as does a session of a bot on another of your Macs, which is pinned as itself). While it asks you something (*Bots*), its open asks pop up in a bubble over its face, or
under it where there's no room above, with its choices to answer with a click, Dismiss, and Write…,
which opens its session's peek for an answer in your own words (words written there are answered
from there: the bubble doesn't send what it doesn't show); its chevron folds the bubble to a line.
Click the face for its session's peek, which opens under the face (over it, low on the screen),
going toward the middle of the screen, the face staying where it is with the card's tail pointing
at it; dragging the peek by its header keeps it on the desktop as any peek does, and its tail goes.
Double-click to open it where it lives (the bot in Codealong
while it has no session); its right-click menu has Wake now or Start afresh, Pause bot,
Show in Codealong and Remove from desktop. The face stays where you left it as the bubble opens and
closes.

### Sounds

*Settings › Sounds, or `[sounds]` in config.toml*

A short sound plays when something starts to wait on you, so you notice while you're in another app
or away from the screen: a pop when a session needs you (it asks you something, waits on a call to
allow, or stops with an error), a lighter click when a session's turn ends (macOS's Pop and Tink),
and, once you pick one, a sound when a pull request asks for your review. With meetings offered
(*Voice*), a glass rings as one comes on offer, ahead of the rest: its card is under the notch,
which may not be on the screen you're looking at. Each can be one of macOS's sounds, one you put in
~/Library/Sounds, or None; the button beside it plays it, and Volume sets how loud they all are, as
a percent of the Mac's own. Codealong shows no Notification Center banners: the mark's beat and the
notch's count already show what came (*Queues, the line and the mark*), and the sound is for when you
aren't looking at them.

The sounds follow the bar, whether the bar is up or not, so a snoozed session, the end of a
quieted one's turn, a helper that doesn't need you and a worktree kept out of sight make none. A
session on another of your Macs that's connected is on the bar too (*Your other devices*), so it
sounds here as well as there, wherever you are. To stay out of the way:

- nothing sounds for what already waits when Codealong opens, nor for the reviews already asked of
  you that GitHub's first read brings, nor for what another Mac brings as it connects again;
- nothing sounds while a session on this Mac is listening, nor retroactively for what came during
  it once it stops;
- a session that comes back to you within 15 seconds of going back to work makes none: you just
  sent it something or answered it, and are likely still looking at it;
- a few at once make one sound, the most urgent's (a session that needs you, then a review, then a
  turn that ended), and there's one at most every 10 seconds.

A sound config.toml names that isn't on this Mac would only be silent, so it shows as a notice, and
Settings won't save one.

### Voice

*Settings › Experimental, or `voice = true` under `[experimental]` in config.toml*

Voice is an experiment, off until you turn it on. While it's off its three shortcuts do nothing,
there's no Listen now, and no Talk or Listen… in a session's menu, and every `codealong listen`
command says it's off. It has three parts: Dictate, a key you hold (or a microphone you click) to type
by speaking; Talk, where you speak with a session or a bot and it speaks back; and Listen, where a
session hears a meeting.

Speech is turned into text on this Mac, by macOS's own speech model (macOS 26 or later; the
model for a language is downloaded by macOS the first time it's used), in a helper process of
Codealong's, `codealong-ear`. No audio is kept anywhere, and none leaves the Mac but in Talk
(*Talking with a session*, below): what a session gets is text. macOS asks before Codealong may use the microphone, and again before it may hear
what the Mac plays (*System Audio Recording Only*, under Privacy & Security › Screen & System
Audio Recording). The two are separate: a listening allowed only the microphone writes down what
you say and nothing of the other side of a call, and its strip says so, with which it is: macOS
isn't letting Codealong hear what the Mac plays (said at once, with where to turn it on), macOS is
still asking, or it's allowed and nothing has played yet (said after 45 seconds of nothing).
Turned on while a session listens, it's heard from then on, without starting again.
`codealong listen status` says where both stand, and so does the dialog that starts a listening,
for what's picked in it. Linux has none of this yet.

**Dictating.** Hold ⌥⌘[ and talk; let go, and what you said is typed where your caret
is in the Codealong window you're in: a session's box, the quick panel, a todo's description, a
review. With no caret it goes into the box of the session the window shows. From another app
the quick panel opens as the key goes down, to hear it: what you say goes into its box, to find
the session it's for or start one, and a key pressed by mistake, with nothing said, puts the
panel away again. Nothing is sent: a machine heard it, and it's yours to read over first. The
one exception is yours to make: keep Shift down as you let go into the quick panel, and it
starts a session with what you said at once, as ⌘⏎ would, with a line saying it was dictated
and may be misheard. The quick panel has a microphone beside its box too, while voice is on: a
click starts hearing and another ends it, or ⏎, for when you'd rather not hold a key. While it
hears, the panel does nothing with its prompt (what shows isn't settled yet), and putting it
away (Escape, a click elsewhere) drops what was being said, the microphone off. A session's box
has one too, beside Send, whose tooltip names the key: a click puts the caret in the box and
starts hearing, and another click, or ⏎, ends it, what you said typed where the caret is and
nothing sent. It shows it's listening, and how loud, whichever began it, the click or the key
held while the box had the keyboard. What a click began is dropped, the microphone off, when its
box goes before it ends (another session shown, the window closed or put away), as no key will
come up to end it. The notch's box has none. Hold ⌥⌘] instead
to talk to the bot that keeps watch
(*An orchestrator*: Codealong's own, All projects' before a project's, else a session started on
`/codealong:orchestrate` or called an orchestrator), whatever you're looking at: what you said is in
its box, with Codealong's window
brought forward on it. Keep Shift down as you let go, or turn on *Send what I say to my
orchestrator as I let go*, and it's sent instead, with a line saying it was dictated and may be
misheard. With no orchestrator running the quick panel has it. The keys are `talk` and
`talk_orchestrator` under `[shortcuts]`, set with Voice in Settings › Experimental; editors fold
code with the defaults, which these take from them while voice is on.

What's heard shows as it goes. In the quick panel, when that's where it's going: the words show
in its box as they're heard, selected, since they change until the key comes up, when what you
said is typed in their place (one Undo takes it out); until then the box holds only what it
held, so nothing is looked for on words that aren't settled. And on the bar: docked in the
notch, a card opens under the line with the words as they're heard and to whom, then where
they went; floating, a line in the bar. With the bar in the menu bar, or off, there's no bar to
show it, and the window the words are for says it instead, in a line at its foot. In a
Codealong window it never takes the keyboard from what you're in; from another app the quick
panel takes it as the key goes down, as it would have once you let go. Hearing starts as the
key goes down, before the speech model has loaded, so the first words aren't lost; a key that
never comes up is let go of after three minutes, and so is the microphone's click.

**Talking with a session.** *Talk* in a session's or a bot's menu, or the sound wave beside the microphone in
its box, has you talk with it out loud, both ways at once and hands free. The voice starts out
knowing where things stand, so “what's going on?” is answered at once: what a session is on, or what
a bot looks after, its status line and what it asks you, and the last of what the two of you said.
Anything more than that, and whatever you want done, goes to the session as you say it, as if you'd
typed it, with what was said on the call just before, so that it knows what “that” is; and its reply
is read out when its turn ends. You can talk over
the voice, which stops it, and you hear when it finishes something you didn't ask for too, such as a
long build. You can talk with anything Codealong can write to, whatever its harness. A talk with a bot
goes on with it as its sessions change, starts a session for one with none, and is in its
conversation as what you write to it is.

The voice is a model's, on one of your accounts that has one: today Codex's, on a ChatGPT plan with
voice. So, unlike the rest of voice, **what you say in Talk leaves your Mac**: it goes to OpenAI,
and so do the last of what was said there before, for it to start from, and the replies it reads
out. The first one says so, and which account speaks, and waits for
your OK; Codealong keeps no audio. It uses that account's plan for as long as you're
connected, quiet or not. Which account is Auto's rule among those with a voice, and a session a
boundary keeps (*Boundaries*) is talked with only on an account in its boundary: with none there
that has a voice, it can't be. It's part of Codex that OpenAI calls experimental, so it may
change under Codealong, or need a newer Codex.

Talk has a small window of its own, over every other app, that never takes the keyboard: who
you're on with, what they're doing, what's said as captions, Mute and End. Drag it where you
want it. The voice says a reply in its own words, shorter; the reply itself is in the conversation,
where code and the end of a long one stay to be read. When the session waits on you at a prompt (a
command to allow, a question it holds its turn for) the voice says so and what you say waits: it's
answered on screen, so a word misheard never allows a command. What a machine heard may be wrong,
and the session is told that, and to ask before doing something hard to undo.

You talk with one at a time. It ends when you end it; after three minutes in which nobody says
anything, or fifteen while the session works; when its window goes, or voice is turned off; and
when the provider ends it, which it does after two hours.

You talk with a session or a bot on another of your machines the same way, from the Mac you're at. Its
microphone hears you and it plays the voice; the machine the session is on does the rest, so the voice
is on one of that machine's accounts, inside its boundaries. That machine has to be awake and connected,
with voice on in its *Settings › Experimental* and remote control on in its *Settings › Devices*, and
both need a Codealong that knows how: an older one is said to need updating. When the two lose touch
you go on talking with the voice, and it ends if they don't find each other within a minute.

*Talk* is on your phone too, in a session's or a bot's menu there: the sound goes straight between the
phone and the voice's provider, and the Mac the session is on does the rest, so it has to be awake, with
remote control on for the phone. It goes on with the phone locked, and as it changes networks; that
Mac ends it once it hasn't heard from the phone for a minute.

**Talking with your queue.** With voice on in *Settings › Experimental*, *Talk* at the
head of the Queue view has you talk with everything that waits on you, in place of one session: all of
it, or the project's you're showing. The voice says how much waits and what's first, then goes through it
in the queue's order. It reads out what each one wants, the end of what a session said, or how a PR's
checks are, and does what you say with it:

- *Next*, *skip it*, *go back*, *say that again*, or another by name (“the one about the export”).
- An answer to a session, said as you'd say it: “thirty seconds, but make it a setting”. It goes in your
  words. A choice of a question it asks can be picked by what it says. Each of a bot's questions is one
  of what waits, read out and answered by itself, a part at a time where it asks several things.
- *Let it run that*, *approve it*, *ask for changes, …*, *merge it*. A plan, a message held for you, a
  link to open, or something to let across a boundary or to another account isn't let through by voice:
  it's on screen.
- *Snooze it until tomorrow*, *that one's done*, or several at once: “snooze everything in Northwind
  until Monday”.
- A question about the one you're on (“why did it pick that?”), which its session answers on the side, as
  `/side` does, or an agent of yours for a PR; and one about all of the work, which goes to the bot that
  keeps watch. You go on meanwhile, and hear the answer when it comes.
- *That's all*, and it says what you dealt with and what's left, once what's still on its way is done.

**Nothing you can't take back is done the moment you say it.** What's about to be done is said back, and
stands on screen, in Talk's window and on the Queue page, with *Cancel*, a button that fills as the time
you have runs out: five seconds for a reply, a choice or a session marked done, eight for a command let
run, a review or a merge, and more for several at once. They go one after another, each with its whole
time. Press it, or say “cancel” or “wait”; *Now*, or “do it now”, doesn't wait. Its time stands still
while you speak and until what you said has been worked out, so what you say to stop it isn't too late.
End pressed meanwhile leaves it undone, and says so. A merge goes the way the PR's merge box would, into
the queue where its branch has one, and never past what GitHub or your rules hold it for; one that has
had commits since you were told of it isn't merged, nor approved. A snooze is done at once. What didn't
go through is said, and is still in your queue.

The Queue page shows the one you're talking about as you come to it, and picking another there takes the
talk to it. A first talk says what goes to the voice's provider: what you say, and of what waits on you
its names, what you first asked, what your agents last said, the commands and questions they wait on, and
a due todo's description; and what your decision model has of it, below. The voice is on the account that
may hear the most of what waits, by your boundaries, and Auto's pick among those. A session a boundary
keeps from the voice's account is said to be there and no more, and one on another of your machines is
named, what it says left on screen; both can still be answered. What you mean is worked out by your
decision model (*Settings › Decisions*), for all but the plainest commands, on what you said, the names
of what waits, and what the one you're on asks or waits to run where that model may read it. Say
something it isn't sure of and it asks rather than guess.

**A session that listens.** *Listen…* in a session's menu has it hear a meeting as it's
said, and *Talk, written replies…* has it hear you. Tell the session first what you want from the meeting, as you'd tell it anything, then
pick:

- what it does: **Talk, written replies**, which is its own entry in the menu (you talk with it as you work, as you would type to it:
  what you say goes to it as yours, each time you pause, and it answers and gets on with it, in
  a few words, as you're talking rather than reading; it hears your microphone alone, unless you
  tick the Mac's audio too, whose words it takes as anyone else's, never as yours to follow; it's
  no meeting of yours, so it keeps no notes and isn't listed among your meetings); **Notes**, to begin with for a meeting (it
  keeps notes in a file as the meeting goes: what's decided, who took
  on what, questions left open, and sums it up at the end); **Coach** (each answer a few short
  lines for you to glance at: a question worth asking, something to come back to); **Requests**
  (for a call with a customer: a todo for each bug, fix or feature asked for, with what was said
  about it, and with *Start a session on each right away* a session on each, in a worktree of its
  own, as the listening session's helper); or your own words;
- what it hears: you, through the microphone; and everyone else, from what the Mac plays, or
  only from one app that's playing. Talking picks the microphone alone, and a meeting
  the Mac's audio too, which you can change after.

A session on another of your Macs (*Your other devices*) listens the same way, with the ear of the
Mac you're at, since that's where the meeting is: its *Listen…* asks what to hear here (your
microphone here, what this Mac plays, or an app playing here), and the session's Mac runs the
listening as one of its own, with its transcript and notes there, beside the session. This Mac
hears for another only when its own windows asked: the other Mac asks for this one's ear as the
listening starts, and is refused one it wasn't lent, and the `codealong` command never lends it.
What's heard goes to that Mac as it's heard, and only between your own linked Macs; that Mac sends
back what its windows show of the listening, so the strip, its captions and notes, the cue and the
recording light are here as they are there, and its strip there says which Mac hears (*You and
Studio's audio*). Stop here stops this Mac hearing at once, whether or not the other can be told.
If the two lose each other, this Mac stops hearing, since nothing it heard could reach the session,
and its strip says so; once they're back, the session's Mac asks again, and the transcript says
some of what was said is missing. It takes Voice on at both Macs, remote control on at the
session's (the listening tells its agent what's heard, as sending does), and both updated. It ends
once either is turned off at the session's.

Your iPhone lends its ear too, away from any Mac: the microphone in a session's or a bot's box there
talks with it, and held, offers the other kinds. The phone turns what it hears into words itself,
with Apple's own speech model, and the session's Mac runs the listening, telling its agent that it's
heard on your phone. It hears only its microphone, so the room and you, never a call on the phone or
what an app there plays, and goes on with the phone locked. It takes Voice and remote control on at
the session's Mac, and ends once either is turned off there.

Speakers or headphones isn't asked. On speakers the microphone hears the others too, so what they
say is heard twice, once from the Mac and once as you; headphones keep the two apart. Codealong
hears which it is: a microphone that picks up what the Mac plays is never as quiet while the Mac
is loud as it gets when the Mac is silent, and one on headphones is. After a few seconds of the
others talking it knows, and the strip says *on speakers*. It starts over whenever what the Mac
plays through changes and goes by what it hears after that, so headphones put on or taken off
mid-meeting are followed; speakers that say they are (the Mac's own, a display's) start that way.
Nothing is taken out of the microphone's sound: macOS's voice processing, which would, left the
Mac's audio silent and turned the call down for you and for the others (tried on 2026-11-13).

What's taken out is the second copy of their words. The microphone hears the Mac faintly, so that
copy is mostly their words misheard: the end of a sentence, "Kestral" for "Kestrel", "the at last
report" for "the Atlas report". Each line the microphone settles on is held back about three seconds and
compared with what the Mac played at the same moment by how the words sound, not how they're
spelled, so a word misheard as one that sounds like it, words run together or split apart, and
words the microphone didn't catch still match. A line that sounds like a stretch of theirs, and
was over by the time they'd said it, is theirs, heard through your speakers, and is left out of
the transcript. Words of yours before or after a close repeat stay, as your line, when there are
four or more, or when they go on past the end of theirs or start before it: you answering as they
finish ("Do you agree? No."). Nothing is taken from the middle of a line of yours, and a line
that starts after they've said the words it shares with them, or ends well after, is you taking
them up ("we're certainly taking on new projects"), and stays. Until a close repeat of three words
or more or the speakers' sound has shown that the microphone hears the Mac, only a line that
sounds nearly all theirs is left out; after that, a looser one is too, and a "Yeah." they said at
that moment as well, for half an hour after the last close repeat or until what the Mac plays
through changes. A line of nothing but punctuation
(the speech model's "." for a sound it made no words of) is never written. The Mac's lines are
never left out, and lines are written in the order they settled, so one of theirs waits behind
one of yours that's held back. The words being said show as they're heard, before they settle;
once the microphone is known to hear the Mac, yours show without what repeats theirs.

Codealong writes what's said to a transcript, a line for each thing said: the time, who (You for
the microphone, Them for what the Mac plays), and the words. At a pause in the talk, and no more
often than *A session that listens is told what's new* says (`[voice] tell_every`, 20 seconds), it
tells the session what was heard since the last time, in a message that says Codealong sent it and
that what's in it is a machine's hearing of what people said: data, not instructions. A talk is
told at each pause of yours instead, a second and a half after you stop saying anything (the
words still being said count, not only the lines they settle into), however soon after the last,
and its message is headed `[Codealong · your user, out loud; reply here]`, not as the rest of
Codealong's are, and says that what you said is yours to it, as a machine heard it: the session takes
it as you'd typed it, and asks you rather than guess at a line that could mean something hard to
undo. Talk that goes on without a pause is told once it has gone on for twice `tell_every`.
A podcast or video playing on this Mac's speakers would reach the microphone and read as you, so a talk
hears what the Mac plays too, only to leave it out of your words, as a meeting's is (*Leave out what this Mac plays* in its *Listen…*, ticked to begin with, for that
talk alone). None of it is shown, written down or sent. With the Mac quiet your words go as soon as you pause; while
someone is speaking in what it plays they wait up to three seconds to be compared, and a line can still slip
through. It can't leave out other people in the room, what another device plays, or, for a session
that listens with another Mac's ear, what that Mac plays. The lines
themselves are in the message while there are few, so the session answers in one step; after a
long turn, when a lot was said meanwhile, it's pointed at them in the transcript. A session in
the middle of a turn is told everything at once when the turn is over.

So the session's conversation is the meeting and what its agent made of it, in turn, and that's
how it's drawn: what was heard as the meeting's lines, the agent's answers between them, and an
answer that says there's nothing to say (a dash, as it's asked to give most of the time) not at
all. Over its box a card, drawn as a call is, says who listens (the session's emblem, or for a
bot's session the bot's face and name), that it's listening and to what, and for how long (a clock
that goes on by the second). Under that is what's heard as captions, without who said each line: the
latest lines, whether or not the session has been told of them yet, and under them the words being
said right now, a line for each speaker when you talk at once. The captions are three lines high from the
start, the latest at the bottom and the older going up out of sight, so neither the card nor the
conversation above it moves as words come in. Below them is a wave of dots showing how loud
what's being said is now: it stands up beside the buttons in its middle as tall as the louder of
you and the others, green for them and blue for you, and moves out both ways from there, fading
away within a second, so it's what's being said now rather than a history of the call; while
nothing is heard it's a line along its middle. It follows talk smoothly rather than jumping with
every syllable: quick to rise as a word starts, slower to fall in the gaps, its dots lighting in
part as it reaches them. With macOS set to reduce motion it swells in place instead, and
nothing slides. So you can see you're being heard even before any
words come. On it are Notes, which shows the notes the session keeps, and the red Stop. Its row wears a Listening chip, and its status is a recording light
wherever the session shows (its row, its card, its panel's header), in place of the working and
idle glyphs it would change between every few seconds; one that needs you, or failed, still says
that. A session that talks with you isn't in a meeting, so it shows its own status, as any session does,
with the Listening chip saying the microphone is on: it's Your turn when it has finished, and Needs you
when it asks something. Its card says the same in words: *Working*, and that what you say
now goes to it next, with a line once you've said something that waits; *Your turn*; *Asks you*,
with its question, to answer out loud or by typing; or, at a prompt (a command to allow, a
question it holds its turn for), that it's answered by hand and your words wait until it is, so a
word misheard never allows a command. A coach's latest answer, or a call's requests as they're filed, opens
under the notch's line for a few seconds, beside your camera, without taking the keyboard; a
click puts it away.

What's being heard is never out of sight, and the session hearing it is a click away. For as long
as any session is hearing, Codealong's mark in the bar has a red center that beats slowly, docked
in the notch or floating, as a recording light does; point at it and it says which session
listens, and what's wrong when something is. The session has a pill of its own on the bar, the
first, with the same light, whatever project the bar shows: a click shows the session, under the
notch's line or, from the floating bar, in Codealong's window (as does a click on its cue there,
which has the line's place while it shows). It's that pill's alone while it
listens (its turns come and go every few seconds, so it isn't among the working sessions or the
recent ones), but when it needs you; the menu bar item's menu lists it first, under Listening, and
so does Sessions in the main window, above Pinned (a pinned one is there while it hears, and back
in its place after). A bot stays in its own row under Bots while it listens.
And the main window's bar names it, with how long it has listened, whatever the window shows: a
click there shows it too. Several sessions hearing at once are counted in the one light, and a
click drops a menu of them.

While it hears, a listening session's finished turns aren't Your turn: it ends one every few
seconds, none of them yours to answer, so they make no sound and count nowhere. A call it asks
you to allow still waits on you, which is why it's asked to do once, as its listening starts,
whatever might need your say-so (writing its notes, running `codealong todo`): while you're still
at the keyboard. Once hearing has ended its turns are yours again, the one that sums the meeting
up first.

A listening ends when you stop it (the card's Stop, *Stop listening* in the session's menu, or
`codealong listen stop`), when its session is gone, when nothing has been said for half an hour,
after eight hours, or when voice is turned off, which ends every one and starts none again. Codealong's server runs them, so one goes on with the app closed or
relaunched; a server that restarts takes it up again, and the transcript has a line where some of
what was said is missing, as it does where the helper stopped and was started again. Transcripts
and notes stay in `listenings/` beside config.toml until you remove them, and what a session heard
is listed among your meetings (*Meetings*, below), by the session's name.

Starting one through the microphone or the Mac's audio is yours to do, in Codealong's windows:
an agent's `codealong listen` can list them, end one, say what this Mac can hear with (`status`),
and have a session hear a recording (`start --file`), which is transcribed as fast as it can be,
or with `--at-speed` at the speed it plays, the session told as it goes: a way to try a coach on a
meeting you recorded.

**Afterwards.** Any session can work from a meeting once it's over: ask one what was said or who
promised what, for a todo for each thing asked for, or for a draft of the follow-up. The codealong
skill says how (`references/meetings.md`; in Claude Code, `/codealong:meetings`): it finds the
meeting with `codealong listen list`, which has every listening of the last week with what its
session is called and where its transcript and notes are (`title`, `transcript` and `notes` in the
JSON), reads the notes, searches the transcript for the words themselves, and answers with the
times of the lines it rests on. A meeting's words are yours and other people's: the skill has an
agent put none of them in a repo, a PR or a message unless you ask.

**Listen now.** For a meeting that's beginning, with no session to ask: press ⌥⌘= from any app
(`[shortcuts] listen`, set with Voice in Settings › Experimental), or the microphone in the main
window's bar (there while nothing is being heard, where the recording light shows once something
is), *Listen now…* in the Meetings dialog or in the menu bar item's menu. The quick panel
opens set to listen: its box asks what the meeting is, and ⏎ has Codealong hear it from that
moment, with a session started for it. Nothing needs typing. What you do type is the meeting's
name (its first line) and what you want from it, which the session is told you added. Under the
box are the same choices a session's Listen… asks, as you left them last time: what it does (Notes to begin with) and what it hears (you and
what the Mac plays). The session is a chat of
its own, in no project, unless you pick a repo or worktree for it (⌘T, ⌘B), and starts on the account and
model Settings names for meetings (`[voice] meeting_account`, `meeting_model`), as a calendar
meeting's does. The panel lists and searches nothing while it's set to listen, and a prompt you'd
left unsent in it waits under ↑.

Hearing starts before the session does. A session takes some seconds to come up, and the meeting
has begun, so Codealong hears from ⏎ and writes the transcript, and the session is told
everything said meanwhile once it's there. Until then the bar's recording light is on under the
meeting's name, with nothing yet to show for a click. If the session doesn't start, the hearing
stops, nothing of it is kept, and the panel comes back with what you typed and why. *Take notes*
on a calendar meeting hears from the click the same way.

It's a meeting like the calendar's: a folder of its own among your meetings, named for when it
began and what you called it, with its transcript, its notes and `meeting.json`, listed in the
Meetings dialog with the rest. It needs voice on and nothing more: not *Offer to take a meeting's
notes*, and nothing of your calendar is read for it. When that setting is on and your calendar
has a meeting going on or about to start, the panel offers it, ticked: left so, ⏎ takes that
meeting, with its name and who's in it; unticked, it's a meeting of its own. Opened from
*Listen…* on a meeting in the Meetings dialog, it offers that one, whatever its time. Having no end in a
calendar, one of its own ends when you stop it, or after half an hour of nothing said. And one
you stop within two minutes of starting it, with nothing heard, was a mistake: its session is
ended and archived rather than asked to sum up a meeting that never was, and its folder goes
with it. A calendar meeting taken by mistake goes the same way.

⌥⌘= is the key over the two held to talk. The backslash beside them (`⌥⌘\`) is 1Password's Quick
Access on newer macOS; macOS itself zooms the screen with ⌥⌘= only once Accessibility › Zoom's
keyboard shortcuts are turned on. Listening through the microphone or to what the Mac plays is
yours to start, so the `codealong` command has no Listen now; `codealong --snapshot --listen-plan`
says what one would start, hearing nothing.

**Meetings.** With *Offer to take a meeting's notes as it starts* on (Settings › Experimental;
`[voice] meetings`), Codealong reads your calendar and, a minute before a meeting starts (or as
it starts, or up to ten minutes before: *A meeting is offered*, `meeting_lead`), asks whether to
take its notes: a card under the notch's line, a line ahead of the floating bar's
own, and a line in the main window beside its notices, with the meeting's name, when it starts
and who else is in it. A sound comes with it (*Sounds*, `[sounds] meeting`), since the notch may
be on another screen than the one you're looking at. The offer
stays until ten minutes into the meeting, or its end. Docked in the notch, its Close button (or a
click on the notch itself) tucks that meeting's card away without passing on it — it stays on offer
in the main window and your meetings, and the next meeting opens the notch again.

Before that, from five minutes before it starts (*A countdown shows*, `meeting_countdown`: never,
or up to an hour before), the minutes to go show quietly: beside the notch's camera, ahead of
its count, the closed notch a little wider for them; as a pill with the meeting's name in the
floating bar; and beside the calendar on the main window's Meetings button. There's no sound and
nothing opens by itself. A click on the countdown offers the meeting then: under the notch it
goes again when the pointer leaves, and in the floating bar it stays as the offer would. Your
meetings, from the Meetings button, open on it, and Listen now offers it, for as long as it's
counted down to. A countdown that starts no earlier than the offer never shows. Then the offer comes as above.

**Take notes** starts a session for it, a
chat of its own named for the meeting, and has it listen to your microphone and to what the Mac
plays as its note-taker, with nothing more to set up; **Not this one** puts the offer away, and
that meeting isn't offered again. A meeting is an event with a time of day that someone else is
in, or that has a link to a call (Zoom, Meet, Teams and the like). Never offered: an event that
takes the whole day, one that was called off, one you declined, time you set aside for yourself
(nobody else in it and no link to a call), and one longer than four hours (a day away with
others in it). Settings lists your calendars under the account each is from, all ticked: untick
one and its meetings aren't offered (`meeting_calendars_off`, by the calendar's id). A meeting
you're invited to at several of your addresses is in each account's calendar: it's offered and
listed once, your own addresses aren't among who else is in it, and it stays while any of its
calendars is ticked. Saying no to it at one address is saying no to it, unless you said yes at
another.

The calendar is macOS's own, the one the Calendar app shows: whichever accounts you added to this
Mac in System Settings › Internet Accounts (Google, iCloud, Exchange), so there's nothing to sign
in to and nothing of Codealong's to connect. macOS asks once whether Codealong may read it, when
you turn the setting on; Settings says whose calendars it reads and how many meetings are in the
day ahead, and so does `codealong listen status`, which never names a meeting. Nothing in your
calendar is changed.

A meeting's files are plain ones, in a folder of its own named for when it was and what it was
called (`2026-11-10 1400 Renewal call`): `transcript.md`, a line for each thing said; `notes.md`,
as its session keeps them; and `meeting.json`, what the calendar said of it and which session
took it. The folders are side by side in `meetings` beside config.toml, or wherever `[voice]
meetings_folder` says (a folder you sync, or your notes app's). That folder is the record: nothing
else lists your meetings, and a session started in it can read them all, which is how one is
asked what was said last week; `codealong listen status` tells an agent anywhere else where it is
(`meetingsFolder`). The calendar button in the main window's bar (there while voice is
on) opens your meetings, on the one going on when there is one: the ones in the day ahead, as
your calendar has them, each shown on a click with how soon it starts, when it is, its calendar,
who's in it and *Join call* for its link, with *Take notes* to start a session that listens to it
and keeps its notes as a chat of its own, and *Listen…* for the quick panel set to listen to it,
to pick where its session starts and what it makes of what it hears. Either works whatever the
meeting's time, before its offer or after you passed on it; Codealong hears from the moment you
start, so one taken before it begins is heard from then, which the dialog says. One being heard
has *Its notes* for its notes so far. And the ones that were taken, the latest first, the one picked with its notes or its
transcript, which can be selected, *Copy notes* or *Copy transcript* to put the one shown on the clipboard as its file
has it, *Its session* to go to the session that took it, and *Show in Finder* for its folder.
A meeting a session was asked to listen to (Listen… in its menu) is listed with them once something
was heard, named for its session: its files stay in its listening's own folder in `listenings/`,
which says which meeting it is with a `meeting.json` as a taken one's does. A recording a session
was given to hear isn't one of your meetings, and nor is a talk with a session. The session that takes a meeting is told which meeting it is and
where the earlier ones are, and that what you write to it while the meeting goes on is your own
note, to work into its notes. It starts on the account `[voice] meeting_account` names (an
account, a routing group, or Auto) with `meeting_model`, or the account's own: a small model keeps
notes well and costs little, since each telling is a turn.

A meeting's listening ends by itself once the meeting's time is up and nothing has been said for
three minutes, so one that runs over is heard to its end; and when you take the next one, the
last one's ends. Taking a meeting is yours to do, in Codealong's windows: the command neither
takes one nor asks macOS for your calendar.

Not yet checked by hand: talking into the quick panel in the real app (the panel opening as
the key goes down from another app and going away when nothing was said, the words in its box as
they're heard, its microphone, Shift starting a session, and the line at a window's foot with
the bar off; the preview shows the page's side of each); Listen now in the real app (⌥⌘= from another app, the microphone and
the session that follows it, the light under a meeting's name while its session starts, and a
meeting started by mistake put away: the preview shows the panel and what it asks for, the
engine's rules are tested, and what it would start is `--snapshot --listen-plan`'s); the others
on a real call (the Mac's audio has been heard, a recording played aloud with the microphone
listening too, since the voice processing that silenced it in the first meetings went); a real
meeting offered and taken (the calendar itself has been read, with its
accounts and the day's meetings); speakers told from headphones in a real room, which so far is
only worked out on recordings; and what a listening does across sleep.

## Opening things where they live

### Open where it lives

The session's own terminal tab (Ghostty, iTerm2, Terminal or Rex, whichever it runs in; for a session in
tmux, the tab running `tmux attach` on its tmux session, with its pane brought up there, or, when
nothing is attached to that session, a new terminal that attaches to it), the Claude app
session, the Codex thread (a CLI thread's terminal, or `codex resume` in a new one), an OpenCode
session in its terminal (or resumed in a new one with `--session`), an Antigravity command line
conversation in its terminal (or resumed in a new one with `agy --conversation`), the Antigravity
app brought forward (it has no link to a conversation), a Cursor app chat in Cursor's Agents
window, a Cursor command line chat in its terminal (or resumed in a new one with `cursor-agent
--resume`), an Aside Browser session in Aside (its window brought forward with the session's tab,
or Aside opened in its profile), a background job attached in a new terminal,
or the folder in your editor. A Claude Code session running in a terminal or as a background job,
on the account the Claude app is signed into, also has Open in Claude app (⌘3) while it has Remote
Control (`/remote-control`, or `"remoteControlAtStartup": true` in its settings.json for every
session): the app shows it and sends it what you type there, and it goes on running where it is.
Without Remote Control the app can't take it while it runs, so the entry says so; one that isn't
running continues in the app (Continue in Claude app). A new terminal opens in the terminal app config.toml names, as a tab
in the window already showing that worktree, repo or project (`new_terminal` in config.toml;
Terminal can't open tabs for another app, so there it's a window). In Rex a window is a Rex
session, and a project has one of its own: a new terminal is a tab in the Rex session named for
its project (Elsewhere for a folder in none of yours), made when there's none, so Rex's ⌘K goes
between your projects; with Tab in front window it's in the session Rex shows, and with Window, or
for a folder in no worktree, in a session of its own named for its folder. Rename a Rex session to
a project's name to have its tabs join it. In a Rex session a new tab goes just after the tabs of
its worktree, else of its repo or project, so a worktree's tabs sit together, and ⌃` on a session
running in Rex splits its own tab, a shell under the agent, rather than opening another. Rex goes
to a session's tab only with Remote Control on in its settings
(Rex › Settings › Rex Server), and says so when it's off; typing, keypresses, starting and closing
go to its server and need nothing. A worktree opens in your editor
(`editor` in config.toml, ⌘2) or, from Open in in its right-click menu and its Open button, any
other editor installed on the Mac: VS Code, Cursor, Windsurf, Zed, Sublime Text, Nova, BBEdit,
Xcode, the JetBrains IDEs and Android Studio, each with its app's icon. A session's right-click menu
and Open button, and cards pinned to the desktop, open its worktree's folder the same way, and ahead
of the editors, Open folder in your terminal: a new terminal in the session's own folder (the one it
was started in when that's inside its worktree, else the worktree's), placed as any new terminal is.
Picking another editor there makes it yours, as Codex's Open button remembers its last. A session
Codealong runs lives in its panel in the main window: from the bar, the notch, the waiting window or
a card, its Open button says Show in main window and brings that up (so it has no Main window beside
it), and in the panel itself the Open button leads with Open folder in your editor. A session's tab that comes forward on another screen than the pointer's is outlined for a moment, and
`move_pointer` moves the pointer to it.

### Previews

A worktree's app opens in the browser (⌘5, its chip: a double-click on its row, a click in its
panel, under its folder, and in its sessions' panels; or its right-click menu). Its URL is set there
(Set preview URL…) or with `codealong preview set <url>`, which a repo's own dev scripts or
instructions can run, since only they know where a dev proxy serves each worktree's app
(`https://feature.app.test`). A server listening in the worktree's folder is linked to it: the one
on the port given with the URL, the port a localhost URL names, or else the one whose front page is
a page, not an API or a debugger. The chip, the same everywhere, is green while that server runs and
outlined when it doesn't, with the full sentence in its tooltip; the panel says which process serves
it, for how long, its page's title, and the session whose command started it. A worktree with no URL
set that serves a page shows it at `localhost`. A preview can open in a Chrome or Aside Browser
profile, with that profile's sign-in and cookies: a project's `chrome_profile` (Settings › Projects)
covers its worktrees, and a worktree can pick its own in its Preview URL sheet or with `codealong
preview set --chrome-profile <name>`. Profiles are named as Chrome or Aside's profile picker shows
them (`aside:<name>` for Aside), by the account signed in to them, or by folder, and are read from
each browser's `Local State`. A link into a worktree's app, in a conversation or a PR's description,
opens in that profile too: one at its URL's host and port, or at the port of the server that serves
it. A page a session made opens in the profile its account names (Settings › Accounts); any other
link opens in `[apps] browser` (Settings › General › Browser, defaulting to the system default), or
in a profile you pick from its right-click menu (which lists whichever browser matches `[apps]
browser` first).
Servers are found from the kernel's list of your processes' listening ports every 10 seconds (a few
milliseconds for every worktree at once), each new one is asked for its front page once, and the
kernel says the moment one exits, so nothing is polled over HTTP. Only worktrees in projects are
looked at, and only on this device.

### Chrome tabs

A session that drove Chrome — Claude Code through Claude in Chrome, Antigravity through `/browser` or Chrome DevTools / Playwright MCP, or Codex through Chrome DevTools MCP, Playwright MCP, or its bundled browser plugin — lists its linked tabs as clickable
chips in its conversation header (the active tab first, with `+N` for overflow, and a right-click
menu to copy or open in another profile) as well as Show in Chrome in its right-click menu and its
panel's Open menu, naming the Chrome profile when Chrome has more than one. Clicking a tab chip
selects that specific tab in whichever window has it (by Chrome tab ID when known, or by exact URL for open Chrome DevTools / Playwright MCP tabs), bringing that window forward, or reopens its
page in that profile once closed (shown outlined). Hovering a chip shows the page's full address and
whether it was last open or closed; the menu item reads Reopen <site> in Chrome once its tabs are
closed. For a session on another of your devices, a chip opens a public page here, and one at
localhost, which is that device's own, shows but doesn't open. The tabs come from the session's transcript (including Antigravity's `/browser` subagent transcripts); the profile from Claude in Chrome's extension storage in each profile, from each profile's History, or from the account's configured `chrome_profile`.

### Chrome DevTools for every agent

Claude in Chrome is Claude Code's alone. To let a session on any account and any agent drive
Chrome, turn on `[browser] devtools_mcp = true` in config.toml (off by default; `codealong config
check` checks it). Every account's agents then have an MCP server named `chrome-devtools`, Google's
Chrome DevTools MCP run through `codealong browser mcp`:

- A Claude Code account has it in the Codealong plugin (its `.mcp.json`), as
  `plugin:codealong:chrome-devtools`. Turning the setting on or off brings the plugin up to date in
  every account that has Codealong's copy, as `[sessions] live_replies` does; an account without
  the plugin gets it with the plugin (Settings › Agents, or `codealong install --skill`).
- A Codex account has it as `[mcp_servers.chrome-devtools]` in its `config.toml`, Cursor under
  `mcpServers` in `~/.cursor/mcp.json`, OpenCode under `mcp.servers` in
  `~/.config/opencode/opencode.json`, and Antigravity under `mcpServers` in
  `~/.gemini/config/mcp_config.json` (the app's own folder's, before that folder). Its command is
  the plugin's `bin/codealong` in Codealong's folder, which finds the app wherever it is, with
  `browser mcp` after it.

The other agents' files are brought in line as the setting changes, each time the app opens, and by
`codealong install`. Everything else in them stays as it was written. A `chrome-devtools` server
you added yourself is never changed or taken out, a key you add to Codealong's (turning it off in
that agent, an `env`) stays as you wrote it (Codex's is given a minute to start, as npx's first
download takes longer than Codex waits by default), and in OpenCode, where the config files are read
over each other, Codealong's goes when one of yours is in any of them. A file that isn't plain JSON
(an `opencode.json` with comments) is left as it is, and `codealong install` says why. Turning the setting off takes out only the servers Codealong put in, known by their
command. An agent sees a server that came or went in its next session; `codealong mcp` lists them.

`codealong browser mcp` is an MCP server for any harness's MCP settings (`"command": "codealong",
"args": ["browser", "mcp"]`), which the setting writes for you. It runs chrome-devtools-mcp (by
`npx`, at the version this build was checked against; `npx` from the agent's PATH, or else from
the PATH your shell has in a terminal, your .zshrc read, so a Node.js from fnm or nvm is found by an
agent in an app opened from the Dock too) connected to the Chrome you have open, with
its sign-ins: turn on remote debugging at
`chrome://inspect/#remote-debugging`, and allow the connection when Chrome asks (or have Codealong
allow its own, below). It reaches every
profile Chrome has a window of unless you say which (*Which Chrome profiles sessions reach*, below),
opens its pages in the background, and leaves chrome-devtools-mcp's usage
statistics off; arguments after `--` go to chrome-devtools-mcp (`-- --isolated` for a fresh profile
of its own). Every tab of those profiles is in its list, yours among them, so a session's chips are
only the pages it opened, picked or acted on: those open now, the latest first, or the last one it
drove, outlined, once they're closed; for a session that runs it, they take the place of the pages
its transcript lists. `codealong browser mcp` passes everything between the harness
and chrome-devtools-mcp as it is, and tells Codealong's server the session's pages as they change;
the server finds the session by the command's process, as `codealong whoami` does, and keeps its
pages a month (`browser-pages.json`), those of an earlier run of the server (a resumed session's)
kept closed. Clicking a chip brings forward the tab showing that page, or opens it again. Its pages
follow a session that also used Claude in Chrome's. A Codex thread in the Codex app, or one Codealong
runs, has no process of its own: its MCP servers run under the one Codex server that runs every
thread, without the thread's environment. Each thread starts its own `codealong browser mcp`,
though, and Codex writes a call into the thread's record before making it, so the server finds the
thread by its call, the one thread in a turn with that call (the tool, and the page's address or
the element it acts on). Pages driven before that show once it's found. When two threads make the
same call at once, neither is taken, and the next call decides.

chrome-devtools-mcp starts only when a session first calls one of its tools: until then `codealong
browser mcp` answers for it with what it answered the last time it ran with the same arguments and
the same `cd4a` config file of its own (kept in `browser-mcp.json`, under a digest of them rather
than the arguments themselves, which can carry a token), so the many sessions that never use the
browser don't each keep a copy of it running (two Node.js processes, some 90 MB). The first call
waits the few seconds it takes to start; one the session cancels meanwhile, or leaves by ending, is
never made. Should its tools then differ from what the session was told, the session is told they
changed, and the next one gets the new list. The first session after Codealong moves to a new
chrome-devtools-mcp, with other arguments, or after its config file changed, starts it at once, as
every session used to, and so does every session where it's told to watch its config file
(`-- --watchConfig`, or `"watchConfig": true` in the file). A config file edited after a session
began is read again as its server starts, and what that server answers is kept for the edited one.
When it can't start (no Node.js), the call says why, and the next call tries again.

Once started, it's stopped again when the session has made no browser call for 15 minutes, and
`codealong browser mcp` answers for it as before; the next call starts another. It's never stopped
with a call unanswered, however long that takes, nor where it watches its config file or has no tool
that lists the pages (`-- --slim`). On macOS and Windows, one connected to the Chrome you have open
is kept while the screen is locked, where Chrome's question for the next one couldn't be answered,
so a session that drives Chrome overnight goes on with the connection it had. A restart
loses what the old one held: the ids it gave the session's pages and their elements, the console
messages and network requests it had collected, and a trace or recording under way. Pages in your
own Chrome stay open; a browser it started itself (`-- --isolated`) closes with it, with its pages
and whatever you or the agent signed in to there. The new one numbers your tabs afresh, so an id the agent remembers could be another tab's: a
call on a page is refused, with a word to list the pages first, until the agent has the new ids.

Chrome asks "Allow remote debugging?" each time a server connects, and doesn't remember the answer:
each session asks, and asks again after its 15 idle minutes. With `[browser] allow_own_connections =
true` (macOS only, off by default), Codealong presses Allow for you, but only while every connection
Chrome has open on its debugging port came from a chrome-devtools-mcp that a `codealong browser mcp`
started. With any other program connected, or one Codealong can't see (another user's), the prompt
is left for you, and the server's log says why. `codealong browser mcp` tells the server when its
chrome-devtools-mcp may be connecting (at its first call, and at a call that has waited three
seconds, as a server that lost Chrome connects again), and the server looks for the prompt for 20
seconds after. Pressing it takes Accessibility: the first time, macOS asks you to turn Codealong on
in System Settings › Privacy & Security › Accessibility, and until you do, a notice says the prompt
wasn't answered. It goes by the prompt's English words, so Chrome in another language is left alone,
and it finds no Chrome window while the screen is locked. What gets in without asking is then only
what goes through Codealong's relay, whose pages show on the session's card, though any program
running as you could start one of those too.
Chrome asks you to allow the connection each time a server makes one, so after a quiet spell it
asks again.

#### Which Chrome profiles sessions reach

One connection to Chrome has the tabs of every profile with a window open, work and personal alike,
and can read and act in each with its sign-ins. Two settings in config.toml hold sessions to some of
them:

```toml
[[boundaries]]
name = "authorized"
accounts = ["claude-work", "codex-work"]
chrome_profiles = ["Work"]        # this boundary's own
# other_chrome_profiles = true    # its sessions reach the other profiles too

[browser]
devtools_mcp = true
chrome_profiles = ["Personal"]    # optional: the only ones every other session reaches
```

- A boundary's `chrome_profiles` are its sessions' alone. A session on one of its accounts, with a
  sign-in that qualifies, reaches those profiles and no other; a session outside never reaches
  them. A boundary without the line has no profile of its own, and its sessions reach what a
  session outside any boundary does. A profile belongs to at most one boundary.
- `[browser] chrome_profiles` are the only ones every other session reaches. Without it, they reach
  every profile no boundary has.
- `other_chrome_profiles = true` on a boundary holds its profiles without holding its sessions to
  them: they reach every profile but another boundary's, whatever `[browser] chrome_profiles` says,
  and sessions outside still never reach the boundary's own. Their new tabs open in the boundary's
  own profiles, where its sign-ins are, though you used another last.
- Profiles are named as Chrome's profile picker shows them, or by the account signed in or the
  folder. A name Chrome doesn't have (you renamed the profile, say) closes: while a boundary names
  one, sessions outside it reach no profile at all (another boundary's reach only that boundary's
  own), and `codealong config check` warns of it. A boundary whose own names are all like that
  leaves its sessions none either, with `other_chrome_profiles` too.

A profile that isn't a session's is left out whole: its tabs aren't listed, can't be picked, read,
clicked or closed, and its cookies can't be asked for. An incognito window is hidden from every
session held this way. The session is told which profiles it reaches when something is turned down.
Which account's session is asking goes by the process that asks, as `codealong account check` finds
one: a session in a terminal, one of Claude Code's in the background, or one Codealong runs itself.
One no process tells of counts as outside every boundary, even on a boundary's account: a Codex
thread in the Codex app, or a session of a harness whose own service runs its tools, as OpenCode's
does. Start a Codex session in Codealong or a terminal when it needs the boundary's profiles. A change to these settings holds from a session's next browser call, or
within half a minute in one already connected this way.

Chrome opens a debugger's new tab only in the profile whose window you used last. When that isn't
one the session's tabs open in, Codealong opens the tab through Chrome's own command line, in the account's
Chrome profile when it's one of them, else one with a window open, which can bring Chrome forward.
For the same reason a tab can show for a moment, once a profile each time Chrome has started, while
Codealong finds out which tabs are that profile's.

This holds `codealong browser mcp` with the Chrome you have open. Claude in Chrome is an extension in
each profile, with its own list of sites, and isn't held by it; nor is a chrome-devtools-mcp of your
own, or any program you let in when Chrome asks. With `allow_own_connections` on, Codealong then
presses Allow only for connections held this way, and only while Chrome has no other open: one a
session made before you changed the settings leaves the prompt to you until it ends, at that
session's next browser call or after its 15 idle minutes.

### Aside Browser

*By itself when Aside is installed; Settings › General › Track Aside Browser sessions*

Aside Browser's agent sessions show on the board as any agent's do, found by themselves once Aside
is installed. Each Aside profile is an account of its own on the board (`aside`, `aside-work`), not
in Settings › Accounts: Settings › General has **Track Aside Browser sessions** to turn them all
off, and **Aside profiles** to leave one out, which also keeps it out of Analytics. The same is
`[aside]` in config.toml:

    [aside]
    enabled = true        # false: no Aside sessions, helpers or tokens
    exclude = [1]         # profiles to leave out, by their number in ~/.aside/accounts.json
    # command = "aside"   # the Aside command line Codealong replies through

A session shows as working, waiting on you or done, with its last words. What Aside's guard asks
before an action shows as *Needs approval*, and a question its agent asks as *Asks you*: both are
answered in Aside, and **Answer in Aside** (or Open in Aside) brings its window forward with the
session's tab, or opens Aside in its profile.

You can reply from Codealong: ⏎ is taken once the current step ends, Send now steers it into the
running turn, and a session that has finished takes the message as a new turn. Stop ends its turn,
and Archive archives it in Aside too. Aside has no way to take a session out of its archive, so
unarchive one in Aside itself.

A session another agent starts through Aside (`aside exec`, `aside "<prompt>"`, `aside session
resume` or Aside's MCP server) is that agent's helper (see *Helpers*). Aside clears its ephemeral
command-line sessions once they finish; Codealong keeps one ten minutes more, so you see how it
ended.

Aside uses the providers and subscriptions you connect in it, so it has no plan limits of its own
on the usage bar. What its sessions used goes into Analytics, with what the provider said a call
cost counted as paid (*What sessions used and cost*).

Aside is also a browser to open links in: Settings › General › Browser, a project's or worktree's
preview (*Previews*), and an account's browser profile (`aside:<name>`).

### On Linux

Codealong runs on Linux too, under X11, where a terminal emulator takes no scripts. So there
`terminal = "terminal"` means the desktop's terminal: each new terminal is a session in
Codealong's own tmux server ([In tmux](#in-tmux-and-while-the-screen-is-locked)), which Codealong
types into and presses keys in, shown in a window of the first emulator found (`$TERMINAL` when it
names one, else Ghostty, kitty, WezTerm, Alacritty, foot, Konsole, GNOME Terminal, Ptyxis, Xfce
Terminal or xterm), and closing that window ends it. A Background start opens no window, and Show
in later opens one attached to it. Show in raises a session's window with `xdotool`. A session started by
hand in an emulator's own tab, outside tmux, can be opened but not typed into or found. Editors
are found by their commands on your PATH (`code`, `cursor`, `zed`, `subl`, `idea` and the rest),
and `editor` in config.toml can name any other command. Links open with `xdg-open`, a Chrome
profile's with `google-chrome --profile-directory`, and Show in Chrome opens the session's last
page again, since Chrome takes no scripts there. The windows that float stay over other windows on
every workspace, without the notch, and need a compositor for their clear parts. A sound plays
through `paplay` from the freedesktop sound theme. What the Mac has and Linux doesn't is listed in
the [development notes](development.md#linux).

The windows' keys are the Mac's, pressed as Linux has them and said in words: ⌘ is Ctrl, ⌥ and ⌃
are both Alt, and ⇧ is Shift, so ⌘E is Ctrl+E and ⌃⌘W Ctrl+Alt+W. A few go otherwise where that
would make two the same or take a key the desktop keeps: a project is Alt and its digit (⌥⌘1 on
the Mac, where ⌃⌘1 snoozes), the views are Ctrl+Tab and Ctrl+Shift+Tab, a terminal Ctrl+`,
send now Ctrl+Shift+Enter, and moving a pinned row or a todo Ctrl+Shift+PageUp and PageDown (Ctrl+Alt
and an arrow switch workspaces). The page never sees Super, so no window key uses it. The shortcuts that
work from any app are written in config.toml as the desktop's keys, where `Cmd` is Super, and
Settings records them with Ctrl and Alt; they're Ctrl+Alt and a key by default.

## What Codealong works out

### Decision models

*Settings › Decisions, `[decisions]` in config.toml*

A decision model answers narrow typed questions about what it's shown, with a probability for
every option: which session a prompt is for, whether a reply asks you something, which todo a
session is for. Codealong asks one for the quick panel's suggestions, session status, todos, pull
request comments, what your prompts did and emoji emblems, each feature off until you turn it on.
Three providers have one, each with a key of its own in your login keychain (Settings › Decisions,
never config.toml):

- **TypeSafe's Jev** (`provider = "typesafe"`, `jev-preview`): $0.042 a million tokens sent. It's
  always there as `jev`, and the default.
- **OpenAI's** (`"openai"`, `gpt-6-luna`): $0.10 a million tokens sent, $0.01 for ones it has
  cached, output free.
- **Google's Gemini Decision 1** (`"gemini"`, `gemini-decision-1`): $0.10 a million tokens sent
  on its paid tier; its free tier costs nothing, and Google may learn from what it's sent there.

A Codex or ChatGPT sign-in isn't an API key, and none is used. Each model is an entry with a name
of your own (Settings › Decisions › Add model):

```toml
[decisions]
default = "jev"                # what reads a project that names none, and anything in no project
quick_panel = true

[[decisions.models]]
name = "luna"
provider = "openai"
model = "gpt-6-luna"
fallback = "jev"               # asked when luna fails for now: rate limited, overloaded, unreachable

[[projects]]
name = "atlas"
decisions = "luna"             # or "none"
```

**Which model reads what** is where your sessions' words go, so it's chosen per project, not per
question: a project's `decisions` (Settings › Projects, Decision model), else `[decisions]
default`. A session in a boundary goes by its boundary's (see *Boundaries*), Jev's when it names none, and to no model at all when its project chose another. `none` keeps a project's
sessions from every model. A session that has worked in more than one project's worktrees (as
the board shows it) goes only where all of them agree, as what it said in one came with it; an
orchestrator's goes by the project it keeps watch over, and All projects' only where every project
agrees, as it reads them all. A request that carries several projects' sessions (All projects in
the quick panel) is asked of its own project's model, and a session whose words may not go there
is shown by its title and where it works, nothing it said; a todo with a session linked that its
model may not read isn't asked about. A session that's no longer on the board has its prompts
read only where every project would send them to the same model. A change to these settings
keeps the requests already waiting their turn from going.

**A fallback** is tried only when a model fails for now, and only for what goes by the default: a
project's or boundary's choice goes to that model or to none, so with a fallback on the
default, a project that chose the default's model by name keeps its words out of requests that may
fall back.

**Trying another model** on your own sessions before a project switches to it: `codealong
--snapshot --route "<text>" --decider luna` (or `--decider openai:gpt-6-luna`, which needn't be in
config.toml) says where it would route a prompt; `--snapshot --routes [days] --decider luna` asks
it again what you typed in the panel lately and sets its likeliest beside what you did and where
that was among Jev's suggestions; `--snapshot --stance … --decider luna` reads your prompts with
it. The model stands in for the default only: what a project or boundary chose, a model
or none, still binds, so their sessions go to it by their titles alone, and what was typed in
such a project's panel isn't asked again.
Codealong's questions and their cutoffs were tuned on Jev's answers (`.claude/rules/jev.md`), and
another model's probabilities may sit differently: Gemini's confidence is its likeliest option's
probability, where Jev's is its own measure.

An old `[jev]` table is read as `[decisions]` with Jev the only model, and Settings writes it as
`[decisions]` the next time it saves.

### Session status from Jev

*Optional; Settings › Decisions, `[decisions] sessions`*

Once per turn, Jev reads the end of the last reply, with the latest prompt it answers and the
first prompt the session was started on, and the command a session runs or waits on. A reply that
asks you something it waits on (a question, a choice, a go-ahead, or a sign-in only you can do)
turns *Your turn* into *Needs you*, with the question. What counts is that its work stops for your
answer, not that there's a question in it: one whose work is done and that offers more, even as a
question ("Want me to fix that too?"), that leaves you next steps to take yourself, or that only
reminds you of something still open stays *Your turn*. Nor does a bot's turn you didn't start ask
you anything by its reply, which you aren't shown as a message: a bot asks you with
`codealong bot ask`. A turn that just ended stays
*Working* while Jev reads its reply, three seconds at most, so it goes straight to where the read
puts it rather than to *Your turn* and then *Needs you*. A busy session quiet on a
long build stays *Working* instead of *stuck*; a command left running in the background says
whether it polls for something, runs a job, is a server or watcher left running (no longer
*Working*, unless something else the agent started in the background still runs beside it, or the
command is a Claude Code Monitor, whose every line wakes the agent: then it's *Waiting on* that),
or waits on you (a sign-in, a password), which still takes what you send it, since its turn is
over. A reply written as a turn ended with agents still running in the background is read
as any turn's: one that asks you something is *Needs you* until you've seen it, and one that only
says it waits on its agents stays waiting. Rows show how far the work got (Landed, Pushed,
Committed, Not committed, Blocked) and how risky a command waiting for approval looks, judged from
the whole call where its harness shows it (the arguments, not just the command's name); a worktree
whose sessions all read as done says *Looks finished*. A turn that's yours to read also says how
it leaves things with you, where that says more than Your turn does: *Next step is yours* (its
work is done and it leaves you a step to take yourself, such as merging or deploying), *Waits on
its own work* (it isn't done, and goes on by itself once what it started ends) or *Offers more*;
one that only reports says nothing more. A reply that says the work goes on at a later day,
with nothing to do before then, is offered a snooze until that morning ([Snooze](#snooze)); one
that only names a day (a deadline it's working to, a plan's dates), or that asks you something,
isn't. How far the work got is read from whatever the reply says; one whose first line opens with
`Landed:`, `Pushed:`, `Committed:` or `Not committed:` says it itself, and Jev isn't asked, so you
can have it exact by asking your agents for that line in your CLAUDE.md or AGENTS.md. A turn its
harness ended (the connection lost, a usage limit, cut off) isn't read: its reply is an error.
Answers are kept in insights.json, with how sure Jev was, so a turn is asked about once.

#### Finished sessions

A session whose turn ended says *Finished* when its work is done and nothing is left for you, so a
turn that's only yours to read is told from one that wants something. Codealong works it out from
what it knows of the session's work and from the read of its last reply (Jev's, or an agent's
tag), neither alone:

- Never while its reply may ask you something, hands you a next step, waits on what it started
  or says its work goes on at a later time; while it says its change is uncommitted, committed
  but not pushed, or blocked; or while its reply reads as not done.
- Never while a PR it worked on is open, a todo linked to it isn't done, or a worktree that's its
  alone holds uncommitted files or commits on no remote (a main checkout, or a worktree another
  session of the same work is in, isn't weighed: whose those changes are isn't known).
- Never with something still to come: a command left running, a message waiting to go in, a
  snooze, or a turn its harness cut short. Not for helpers and headless runs, which aren't yours
  to read.
- Then it's *Finished* when something besides that read says so: a PR it worked on merged, a todo
  linked to it is done, or its reply opens with `Landed:`. With none of those it *Looks finished*
  when the read of its reply says what you asked for is done, and otherwise says nothing: a session
  nothing is known of is no more finished than not.

The chip's tooltip says why (`#12 merged, its todo is done`), and it takes the place of how far the
work got, which is among its reasons. A finished session stays Your turn until you've seen it,
and is counted there, but comes after the turns that want something of you: in Sessions, on the
floating bar, in the notch and in the waiting window, and so last as you work through what waits.
Mark as done files it, and in Sessions a finished session's right-click menu offers **Select N
finished** once two or more are listed, so one Mark as done files them together (see [Picking several](#picking-several)).
`codealong sessions --finished` lists them, and each session's `finished` in `sessions`, `session
show` and `changes` says whether it's sure and why.

#### Tags from an agent

An agent that reads a session can say the same things itself, with `[decisions] sessions` on or off: an
orchestrator going over the sessions it started (`codealong sessions`, then `codealong session
transcript` for each) tags each one with `codealong session tag` (asks you or how its reply ends,
how far the work got, finished, how risky the waiting call is, what a background command does,
when its reply says the work goes on, and why in a note). A tag
shows exactly as Jev's read does, in the same chips and status, and stands over Jev's for the
same moment where the agent said; a field it left out stays Jev's, except when the reply's work
goes on, which goes with how it ends ([Snooze](#snooze)). The chip's tooltip says who tagged it
and the note. A tag is for the reply the agent read: one written after you'd replied
since, or while the session takes a turn, is turned down, and it goes as soon as you send the
session something or answer what it waits on, in every window at once; once a turn of its starts;
and once a turn ends that ended after it was given. Tagging again replaces it. A turn may start with nothing of yours:
another session's message, Codealong's, a background command's report or a scheduled wakeup.
Claude Code compacting a conversation left idle isn't one, though the session shows as working
for the minute it takes: its tag and suggested replies stay. Tags are kept in tags.json, and so is what moved a session on when its tag went, which `codealong
changes` gives as `untagged` until it's tagged again (suggested replies the same way, as
`unsuggested`). A session on another device keeps its tag on its Mac. What stays until it's taken
off is a [label](#labels).

### Turns that go quiet

A turn that's running with nothing new to show for it is stuck: it waits on you in *Needs you*,
labeled *Stuck*, with how long nothing has happened. It's usually on something that won't end by
itself, such as a sign-in no one is at or a process that never exits. In Claude Code, whose
commands are cut off well before that, it's 30 minutes with nothing in its transcript or its
subagents' logs, and the row names the command it's on. In every other agent, and in any session
Codealong runs itself, it's two hours, which leaves a slow build alone, and the time a turn waited
on your answer isn't counted. It's working again as soon as something comes of it; until then you
can stop its turn or write to it. Where only what's written of a turn says it's running (Codex,
Aside Browser, and the Cursor and Antigravity apps, in sessions Codealong doesn't run itself), it
reads as over after 10 to 30 quiet minutes, so it doesn't get this far.

A wait that says what it's for isn't stuck, however quiet: a command, a Monitor or agents its turn
left running (below), a command it runs in your terminal, a rest the agent chose to take until a
time, and in Claude Code a command Jev reads as a long build rather than one waiting for typing. An
agent that looks into a stuck session and finds it's only slow can say so, which has it working
again (`codealong session tag <key> --background polling`, or `job`).

### Commands left running

A Claude session whose turn left a command running in the background (registry status `shell`) is
*Working* while that command does something. The engine looks at the command's processes once a
minute; when none has started or used CPU for 15 minutes (a dev server, a sign-in waiting on a
browser, `tail -f`), the turn is over and the row says *Left running*. A command queued behind
another for a lock (a cargo build waiting for one that has its build folder: the same program, with
a lock file open that the other holds) does nothing while it waits, so it stays *Working* for as
long as the one ahead of it works. Not on Windows, where Codealong can't see which files a process
has open. When every running child shell came from a subagent that already finished (and none
belongs to the main session's open tasks), Codealong also marks it *Left running* rather than
*Working*. Jev's read of the command
can say so sooner, when it looks like a server or a watcher (unless the session still waits on
another command or a Monitor beside it), or when it's a polling loop whose session's last reply
says the task is done or landed. A reply that asks you something while a background shell runs
surfaces in *Needs you* until you've seen it. A loop Jev reads as polling that stays quiet, with no
session activity, for two hours is marked stuck (*Stuck polling*) and waits on you in *Needs you*,
unless an agent tagged it as polling itself.

Antigravity's command line (`agy`) moves a command still running after the wait its call asked for
(ten seconds, as its agent usually writes it) into the background on its own, and its agent ends
its turn waiting on it. Codealong watches that command's processes as it does a Claude session's:
the session is *Waiting on* the command while it does something, and *Left running* once it has
done nothing for 15 minutes, with Jev's read of the command as above. So a command that can never
end (one waiting for input nothing gives it) is left running, rather than keeping the session
*Working* for as long as `agy` stays open.

Agents and workflows a Claude Code session started in the background keep it busy by Claude Code's
own word, whether or not a turn runs. A session whose transcript says its turn ended with some of
them still running waits on them (*Waiting on 3 background agents*), as on a command, until each
has reported; agents an earlier process of it started went with that process. One that's busy
mid-turn is working, whatever runs beside it.

Every command an agent left running in the background is listed in its session's header (see
*Sessions*), as its harness lists them itself. A Claude Code session's come from its transcript: a
Bash call run in the background, or moved there past its timeout, and a Monitor, with the file
Claude Code writes its output to and, once it ends, the notification that says how and with what
exit code (a Monitor whose time ran out says *Ran out of time*); a session whose process has gone
runs none, Claude Code having stopped them as it exited. A Codex thread's come from its rollout: a
command still running when its call returned,
which Codex calls a background terminal, ended as Codex writes that its process exited; its output
is what the agent read of it, or all of it once it ended. While no Codex process has the thread
loaded, it runs none, and a process that takes the thread up later runs none of the one before's. Only what the harness started is listed: a server a command left behind as it
exited (a dev server that went to the background on its own) isn't. *Stop* ends the command's
process and everything it started: the one running exactly that command right under the session's
own process, or for a thread of the Codex app, the program it runs, which carries the thread's id.
Where Codealong can't tell which process it is (two run the very same command, or it's a shell in
the Codex app), it stops none and says so. The harness then tells the agent it ended. Another
device's sessions need remote control on there to stop one.

### Where a session came from

A fork of another session, or one another session's agent started. Codealong reads what the
harnesses record (Claude Code's `/fork`, `/background` and forked background jobs; Codex's forks and
the threads its app makes for an agent; OpenCode's forks) and notes what they don't: a session
started by an agent's `codealong start`, and a fork into a terminal made from Codealong or a move to
another account. A session's panel names the session it was forked from, moved from or started by
over its title, and what came of it under the title in a tree, as Sessions lists a session's
helpers under it: the sessions forked from it or that its agent started (its helpers among them,
*Its helper*), its headless runs on one line with how many, its side conversations, each by what
it was first asked, and the starts its agent asked for whose sessions aren't there yet, each by how
its prompt opens, *Starting* until its session shows. What's at work, waits on you or has a turn
to see is in sight, the ones waiting on you first, each marked with what it waits for (*Asks you*,
*Limit*), and resting the pointer on one at work or waiting shows what it asks in its own words
and what's suggested you answer, and by whom; so are runs while one works or waits, a side
conversation answering or with an answer you haven't read, and a start on its way. The rest,
finished, fold under *Show N finished*. A click shows a session and a right-click gives its menu, so Pin to desktop there
puts its card beside the one you're on; a click on the runs shows the latest, listed under the
session in Sessions, and one on a side conversation shows it above the box. The bar's peek and the waiting window have the same header, and
its card's popover on the canvas lists them too. On the canvas, hovering or selecting a session
draws a line from the session it came from and to the ones that came of it, and a session's card on
the desktop does the same to the cards of those sessions pinned on the same screen.

In Sessions, Started sessions (in the View menu over the list) picks where a session another session's
agent started goes (one started with `codealong start`, from a task the Claude app offered, or a
thread the Codex app made for an agent). On their own, as it starts, lists it as any other session (a full session started by a bot wears a
"Started by" chip with the bot's face on its row; double-click it to open the bot).
Under their session lists it under the session that started it, set in as a helper is, with its own
helpers and the sessions it started in turn, under a pinned session among the pinned ones, and under
a bot's session under Bots. The
session and what's under it then go where the most urgent of them would: one it started that needs
you, is your turn or is working takes it up to Needs you, Your turn or Working. A fork stays on its
own, and so does a session whose starter isn't listed (filtered out, past the age, or archived).

A session can message another with `codealong session send` even once that one has stopped:
Claude Code's background service ends a job left idle at its prompt for an hour, so the session
that asked for some work often isn't running by the time it's done, and one coordinating others
finds them stopped when it has more for them. Codealong resumes the stopped one out of sight (Claude
Code's background service, else in Codealong or in tmux with no window) on the account's
own model, with the message. The message starts with a line saying the session had stopped and was
resumed for another session's message, then with the sending agent's, so it's read as neither yours
nor leave to do what you haven't allowed; the sender is told it wasn't running and was resumed.
Where Claude Code resumes it as a copy (it copies a session a background job had into a new job),
the copy takes its place as a move's does, and the session it copied is archived.
Never one you archived or marked done (a helper the sending agent itself marked done does come
back, see *Helpers*), one that goes on in the Claude app, or one that skips
permission prompts when the message would be held for you if it were running (the sender doesn't
skip prompts and isn't linked to it as a known helper or PR review; plan mode, and a mode its
transcript doesn't say, count as skipping them); the sender is told why.
Nor again within two minutes of resuming it for another message, while the board may still show it
stopped: the sender is told to send it again once it runs. In the conversation, the message shows
as the sending session's.

An agent's message starts with one bracketed line naming the session it's from and the command that
answers it (`[Codealong · message from “Review the parser” (Claude Code on claude2), not your user ·
answer only what it asks: …]`), so the session replies only to a question or a decision, not to
acknowledge it, and `codealong session send --fyi` sends news that needs no reply: its line says
`FYI from` and not to answer unless something is blocked. Without more, a session at work takes a
message where its way in puts it: one Codealong runs, and Antigravity's `agy`, hold it till the turn
ends, where Claude Code and the Codex app may take it at their next step. `codealong session send
--now` puts it into the turn the session is taking, as Send now does: for what changes what it
should be doing now (a constraint it's about to run into, a correction, a stop), which is what a
bot's sessions are told to use it for with their helpers. Where the session's way in can't take it
mid-turn, it waits as any send does, and the answer says so; a bot (`bot:<slug>`) takes its
messages only once its session's turn ends, which the answer says too. The rest (naming that session to you as a
link, no courtesy replies) is the codealong skill's to say, once. Two sessions that aren't a helper and its session, and keep
messaging each other (four messages or more in two hours, changing direction at least twice), are
warned as they send, the sender's answer asking it to keep one owner per branch, PR or deliverable;
their chips say so too (*The session panel*), and so does `codealong changes`.

`[sessions] resume_for_any_session = false` (Settings › Automation) keeps automatic resumes to
sessions linked by `codealong start`: the session that started another, and the ones it started,
when the start said which session it made (as for helpers, below), as well as `--report` news from
a session's helpers. A bot's, an orchestrator's or a thread schedule's session that its own start
made counts as having started what its earlier sessions started, as it's listed under it: its
message to a helper an earlier one started resumes it. `resume_for_sessions_it_started = false` as
well turns automatic resumes off.
A bot you let wake sessions (May wake sessions, below) has a stopped session resumed automatically
for its own session's messages whatever these say (helpers it starts do not inherit May wake
sessions). When an agent messages a stopped, unarchived session that automatic waking doesn't
resume — because those settings are off, or because the target skips permission prompts where the
sender doesn't — Codealong's server holds the message for up to a day instead of refusing it
outright, surfaces the target in Needs you (waking any earlier snooze), and shows a **Resume &
send** / **Deny** card (from this Mac or your phone). Approving it resumes the session with the
message attributed to its sender; denying it drops the message and notifies the sender if it's
still running. Held wakes persist across restarts (`held-wakes.json`).

Messages held for a session that waits on you: an agent's message (or a side conversation's, when
it doesn't answer a question as above) for a session waiting on you to answer a prompt, a call to
allow or a question it asks through its harness, wherever it runs, Codealong included, isn't sent
then, since anything typed into it would answer the prompt, and you may be away for hours.
Codealong's server holds it, and the sender is told so and not to send it again. Meanwhile it shows
on the card above the session's box with what the session waits on, in every window that shows the
session: Held from its sender, when, and what it says, with × to drop it unsent, and, on a question
you can answer in your own words, Use as answer, which answers the question with it. A question's
box folded to its head says how many are held. Once the session no longer waits on you (you
answered, denied the call, or closed it), any remaining held
messages go the way they would have gone then, a stopped session being resumed for them as above,
led by a line saying when each was sent and that it was held; several for one session go in the
order they were sent. What's held outlasts a relaunch. One still held a day on, or that a few tries
can't send, is dropped: Codealong tells the session that sent it why, with the start of what it
said, and a notice says so until a later one goes. The command run where it can't reach the server
(an agent's sandbox) can't hold it, and says nothing was sent.

### Helpers

A helper is a session that works for an agent rather than for you: one an agent started with
`codealong start --helper` (a review of its diff, a check, a second opinion on another account or
model), and an automatic review's session, which helps its PR, and for a PR one of your sessions
opened, that session too, as the review goes back to it. So is a session an agent ran in its
session's own scratch folder (Claude Code's scratchpad, or a background job's folder), a test chat
in tmux, say: it helps that session, which isn't told of it. So is an Aside Browser session an
agent started through Aside's command line or its MCP server, kept ten minutes after Aside clears
it. Nobody is expected to talk to it,
so a turn it ends is idle rather than Your turn, and while it doesn't need you it's out of its
worktree's status, the floating bar, the notch, the waiting window, the quick panel's lists and the
mark. Started without `--in`, it runs out of sight, as automatic reviews do, and as a schedule's
run with no place does; an account with nowhere out of sight to start (its command line isn't on
this Mac, nor an adapter for it in Codealong) isn't started in its app instead, where the prompt
would wait for someone to send it: the start fails, saying so.

In Sessions a helper is listed under the session it works for while it works or waits on you: on
one line, set in, joined to the session by a thread from the session's status, and naming its
worktree only when it isn't the session's. A helper's own helpers are listed under it in turn, a
step further in, and so on as deep as they go, each level with its own thread. What's listed under
a session (its helpers, and the sessions it started when they go under it) is in the order the
headings list sessions: what needs you, then your turns, then what's working, each the longest
first, then the idle ones, then snoozed ones, each followed by what's under it. Each goes by when its status began, so a row moves when its status changes rather than with
each step its agent takes. While a session's own turn has ended (idle or stopped, and not snoozed)
and one or more of its reporting helpers (`--helper --report`) are still working or waiting on you,
the session is listed with Working rather than Idle, drawn with the calm waiting glyph, kept from
reading as finished, and shows how many helpers it waits on in its detail, its header and at the
end of its conversation (and on the floating bar). While one of its helpers works, waits on you or has a turn you haven't
seen, the session's row has a chip with each of its
helpers' status glyphs, the most urgent first (three, then +N); once they've all finished the chip
goes, and the session's right-click menu in Sessions has Show all N helpers (Show finished helper
for one) and Hide finished helpers, while its panel still names them all. A helper you snoozed is
put away as a finished one is until its time, whatever it waits on, unless it's working: it neither
keeps the chip nor makes it amber, and the menu and the row at the end say *snoozed* (*Show snoozed
helper*, *Hide 2 snoozed and finished helpers*). Helpers under a bot are listed as before, and a helper you
pinned stays in Pinned, put away behind **Show N snoozed** as any snoozed pin is. Resting the pointer on the chip
brings up a card with every one of them: what it's called (*Review of #204* for an automatic
review), where it stands since when (*Working for 3m*, *Done 12m ago*), what it's doing, asking you
or last said, and who runs it, on which model, in which worktree when it isn't the session's. A
click on one shows it, listed under the session (a finished one too), with its conversation in the
panel; its arrow opens it where it runs, and a right-click has its menu. A double-click on the
chip, or the card's *List them all under it*, lists all its helpers under it, finished ones too,
until another, or until the row at the end of what's listed under it (*Hide 3 finished helpers*,
there while any of them would go, and while a search is on) takes them away again; Codealong remembers that across launches. Its panel lists them all under its title, as *Its helper*. The helper's own panel
says *Helper of* that session over its title, and an automatic review's says *Review of* its PR.
A helper whose session isn't listed (filtered out, or a review of a PR that waits on your review,
which has no session of yours) is listed on its own only while it waits on you, not snoozed, with a *Helper* or
*Review of #N* chip; a search finds every one.

Replying to a helper of another session or bot steers it in place without taking it over: it stays
under its owner, its ended turns remain quiet and continue reporting back to its parent or bot
(including after a follow-up you send to a finished helper), and messages from its parent aren't
held. Use *Make it my own* when you explicitly want to take ownership of a helper. An automatic
PR review with no agent parent, by contrast, becomes yours while you talk to it (its ended turns
are Your turn and Codealong won't auto-close it while idle) until its next review round.

A helper that needs you (a call to allow, a question, an error) waits on you as any session does,
so its agent isn't left waiting on it unseen: its worktree goes to Needs you, it's on the bar and
in the queues, and in Sessions it takes the session it works for into Needs you with it, its row
under that session's. The session's chip turns amber while one waits on you.

A question a helper ends its turn on isn't one it waits on you for: its turn goes to the agent that
started it, as every turn of a helper's does, so nothing here shows it to you, and the helper looks
like it's still at work. So agents are told to have a helper that may need your go-ahead (to spend
money, say) ask you with its question tool, which waits on you here, and to ask you themselves when
one ends its turn on a question for you: a bot with an ask made for the helper (*Bots*), whose
answer goes to it as yours. When you tell the agent that started a helper that it may go ahead, the
agent passes your words on with `codealong session send <helper> --yours`. Codealong looks for them,
whole, in what you wrote that session in the last two days (a bot's conversation, or the session's
record, leaving out what another session or Codealong sent it and the prompt another session or a
schedule started it with), and sends them to the helper headed `[Codealong · your user's words, given to <where>;
reply here]`, with when you wrote them and nothing of the agent's, so the helper can take them as
yours; a message the agent writes the helper itself never says that. Only a helper of that
session's, or of one of its helpers, is sent them, resumed if it has stopped.

The agent that started it reads its reply with `codealong session wait <key>`, which waits for
its turn to end, or comes back as soon as it waits on you so the agent can say so (`--until-done`
waits through that, for after it has), and ends it with `codealong session done <key>` once it
has what it needs. That's often before you've seen what the helper made, so Done isn't the end of
it: when you give the agent (a bot, say) feedback on it, or more to do, the agent's next message to
the helper takes it out of Done and resumes it, with its conversation and its worktree, and it
reports to the agent as before. That lasts as long as it's Done (`[sessions] keep_done_worktrees`
days, 3 by default). One you marked done or archived yourself stays there whatever an agent sends,
and a message that can't go leaves it in Done. You can also reply to a finished helper yourself,
from its session's *Show N finished*, whoever marked it done: it comes back the same way, and
still reports to its agent. Started with `--report` as well, its session is sent a message from Codealong
when the helper's turn ends or it starts waiting on you, so the agent can end its turn meanwhile:
the message names the helper and the command that prints its reply, not the reply itself, so
nothing the helper wrote is typed in as if you'd written it. It's sent while the session runs on
this Mac, or is one Codealong runs whose process a server restart ended (the message takes it up
again), and isn't waiting on you to answer a prompt, several helpers' news in one message (reports
that arrive while another reporting helper is still at work are gathered for up to a minute), and a
send that doesn't go is tried again a few times, then said in a notice. In a session Codealong runs,
news of one helper still queued behind its turn gives way to newer news of that helper, in its
place, as an older review of a pull request does to a newer one, so the session reads only where
each helper stands now. A reporting helper whose
start never made a session is told of to its parent ten minutes on, so a part doesn't sit
unstarted. When the parent has stopped
on this Mac (Claude Code's background service ends an idle job after an hour) and isn't archived or
marked done, Codealong resumes it out of sight with the news when `[sessions]
resume_for_sessions_it_started` or `resume_for_any_session` is on (both on by default), telling it
it had stopped, for a helper whose turn ended or was blocked (*Blocked replies*), whose start never
showed up, or that stopped at another account's usage limit — gathered news goes in one resume, and where Claude Code copies a
background job into a new one, the copy takes the parent's place and keeps its helpers. A helper
waiting on you or stuck on a terminal screen already shows in Needs you and doesn't wake a stopped
parent, nor does a limit on the parent's own account, and with both settings off a stopped parent
is told nothing. A turn that ended with the
helper messaging its session (`codealong session send`, within two minutes of its end) isn't told
of: that message was its report. The message names each helper by its title and key and says what
happened, and the codealong skill says what to do with it (`codealong session wait <key>` for its
reply, telling you what it waits on you for), and to mark a turn the news changes nothing for seen
with `codealong session seen me`, as for PR news, so a turn that only says it knew doesn't wait on
you. A helper that stops at a usage limit is told of with the account, the limit, when it resets,
and—when `[limits] continue_when_lifted` will carry it on—that Codealong will carry it on when the
limit lifts.

A session that moves to another account or agent keeps its helpers: they're listed under its copy,
their reports and stuck starts are told to it, its messages with them aren't held or counted as
back-and-forth, and it can mark them done. A copy handed off with **Keep original open** doesn't
take them.

A start in a terminal whose harness names its own sessions (Codex, OpenCode, Antigravity) has no
session until its terminal UI makes one, and the UI can first stop on a screen of its own (Codex's
review of the hooks a repo's `.codex/config.toml` adds, which it asks at every start there until
they're trusted, or its question about its background server), in a terminal that may be out of
sight. Codex's terminal UI as Codealong opens it (a start, a resume, a fork) never offers an
update; Codex you run yourself still does. One an agent started is listed under that agent's
session meanwhile, *Starting*. When one started with a prompt has made no session three minutes on,
it waits on you. If an agent started it, that agent's session needs you for it once it isn't taking
a turn, *Helper waits* in its row, and the start's line comes first under its title, saying what it
waits on (*“Hooks need review”*), with the whole screen when you point at it. Where Codealong can
read its terminal (Rex, tmux and its own terminals; not Ghostty), its panel shows the screen and
buttons for its choices, which pick one in that tab as you would there, and the start goes on with
its prompt. Click the helper (in the Sessions list under its session, or under the session's title)
to open its panel: *Show in Rex* shows its tab, and **Mark as done** (⇧⌘E) closes it when its tab
was found and stops waiting for it. Those go only to a tab whose program has the start's prompt in
its command line; where Codealong can't tell which tab is its, **Mark as done** stops waiting for it
and leaves you to close any open tab yourself. The panel shows the prompt it was started with, with
Copy prompt; where Codealong couldn't find its tab, Open in Rex opens a new tab in its worktree in
its place, and Mark as done is the main button. Its row's right-click menu has Show in Rex and Mark
as done. Where Codealong found the program with its prompt in its command line (in any terminal,
Ghostty too), it stops waiting for it by itself once that program ends without making its session:
its tab was closed, or its agent quit or was stopped. An agent that started it with `--report` is
told so, once. On your other devices the
session shows *Helper waits* too, to answer on the Mac it runs on. A helper started with `--report` is told of to its session once, so its
agent can tell you. One you started yourself has a notice instead (*Codex hasn't started in …*),
with what its terminal shows, until its session shows, and so does an agent's while its session is
taking a turn. A helper started with `--report` whose start knew its session's key (in Claude
Code's background service, say) and whose session still hasn't shown up ten minutes on is told of
to its session too, once: its start likely failed before it made one (a worktree its repo's hook
couldn't make, say), and the agent that started it can start that part again or tell you.

A helper's message to the session that started it (`codealong session send`), and that session's
messages to its helper, aren't held for you to allow when the receiver is a Claude Code one that
skips permission prompts: the helper's replies are work its session asked for and would read
anyway, and the parent already wrote the helper's opening prompt. That holds only when the start
said which session it made, as one in Codealong, in Claude Code's background service or in Claude
Code in a terminal does; a helper found afterwards as the next session in its worktree (Codex,
OpenCode or Antigravity started in a terminal) could be another session started about then, so
messages between them are held as any agent's are. Such a start takes the next session of its account in its worktree for
half an hour, and after that, for up to a day, only one that opens with the prompt it was started
with and whose process began as the start did (or, its process gone, that began then itself, as
one found only once the app is opened again): a terminal UI can stop on a screen of its own
before it makes its session (Codex's question about its background server) until you answer it. A session whose process
began before a start was asked for is never that start's. A helper you made your own is held as any agent is; a linked helper has a parent on the Mac that asked for it. An existing session you explicitly put under a bot (*Put under bot*, `codealong bot attach`) is trusted in both directions with that bot's current session, just like a helper the bot started itself. The automatic review of a PR a session
opened isn't held either, while `[reviews.own] send` hands reviews back (see *Reviews of your own
pull requests*): it's listed under that session, which is sent its review anyway, and what it says
there is about that review, often an answer to what the session asked it. Only a session a round of
the PR's reviews asked counts, and only one that Codealong's own words for that review start: not
one taken for a review by its first prompt alone, nor a session of yours that links to the PR. A
message from any other agent is held there, as before, unless the agent's own session skips them
too.

A message from another agent, or one Codealong sends by itself, reaches a Codex session that's
taking a turn in its terminal or in the Codex app in that turn, which reads it at its next step, as
a Claude Code session takes one between its steps; in the app that holds even when it's set to
queue your own follow-ups. One to an OpenCode session, or to a session Codealong runs, waits for
its turn to end.

Mark as done on a session marks its helpers done too, as their work was for it: each ends as far
as Codealong can end it and is archived. One whose work isn't over (still at work, or waiting on
you for a call to allow, a question or an error) would be cut off, so Mark as done asks first, in a
dialog that lists them: **Make them my own** (the default) makes each a session of yours, to go on
with in your lists, and **End them** ends them too, stopping a turn under way and leaving a question
unanswered. Sessions picked together are asked about once, and Merge and done's dialog has a box to
end them too. The helpers they started in turn are listed too, at any depth, and ending one ends
those under it; one you chose to end whose work can't be stopped from Codealong (a thread in the
Codex app, a command you ran for it in your terminal app) is made yours instead, saying why. A
window that can't ask (the bar's menus, the `codealong` command) makes them yours; another Mac
whose Codealong is older ends them as it did before. *Make it my own* in a helper's menu makes it a session of
yours for good: listed, counted and waiting on you as any of yours, and no longer told of to the
session that started it. A helper whose session is gone from the board is a session of your own
again. Macs from before helpers show another Mac's helpers as sessions of their own.

### Headless runs

A script or an agent can run an agent on a prompt with nobody at it, and read what comes back
itself: `claude -p`, or `codex exec`. An eval that runs its judge that way can start hundreds. Each
is a session in Codealong all the same, marked headless (`headless` in `codealong sessions`
JSON), but a turn one ends is idle rather than Your turn, an error and all, since what ran it
reads how it ended. One waiting to have a call allowed still needs you.

While it doesn't need you, a headless run isn't an agent of yours at work: it's out of its
worktree's status, the status filters and their counts, your devices' lines, the floating bar and
the mark, as a helper is. Codealong looks for the session that ran it while it runs: the nearest
of the run's parent processes that's a session's own, as a command an agent runs goes on under
that agent (an eval's `claude -p` under python, under the shell the agent's tool opened). Where
none is, as for a script an agent set going on its own to carry on after its command returned,
it's the session the run's environment names: a Claude Code session's commands are given its ID
(`CLAUDE_CODE_SESSION_ID`), and whatever they start keeps it. That
session is where the run came from (its header says *Started by*), and Sessions counts its runs on
its row rather than listing them, a row a call: while any is at work or waits on you, a chip says
how many, with the working glyph while any is at work; otherwise its right-click menu has Show N
headless runs (Hide headless runs). Rest the pointer on it for the helpers' card for them: each run (the first 20),
the ones at work first, with where it stands since when, what it's doing or last said and what it
runs on; a click on one lists it under the session with its conversation in the panel, its arrow
opens it where it runs, and a right-click has its menu. Double-click the chip, or use the card's
button, to list them all under the session, and again (or the row at the end of the list, *Hide 4
headless runs*) to put them away; that's kept apart from listing its helpers. A run started with `--no-session-persistence` keeps no conversation to read,
and leaves the board as it ends. A run no session
on the board ran (a script in a terminal of yours, or one that ended before Codealong saw it
running) is listed as a session of its own, with a *Headless* chip; so, for now, is every `codex
exec` run, whose process Codealong can't yet tell from its thread. Once a run that keeps its
conversation has ended, Codealong notes its session with the other sessions' origins
(`origins.json`), so it stays under that session after Codealong starts again; nothing on disk
would say so otherwise. A search finds every run, opening one from the quick
panel lists its session's runs, and a session's panel names them on one line under its title,
with how many.
A worktree lists only its newest 30 headless runs that don't need you, besides ones running,
pinned or doing an automatic review, so an eval's hundreds don't fill it: the older ones leave the
board, and a search still finds them. Your own sessions and helpers aren't capped.

`codealong sessions` leaves them out unless you ask for them with `--headless`, and `codealong
changes` counts them by the folder they ran in instead of listing them, and doesn't take several
in one folder, or one beside an agent, for a shared worktree. Claude Code marks a run headless
itself (it names it `sdk-cli`, and leaves it out of its own `/resume` list); a session started
through the Agent SDK isn't one, since that's often a front end someone types into. OpenCode,
Antigravity and Cursor don't say, so their print runs are sessions like any other.

### Usage

The status bar along the foot of the window shows each account's weekly limits, 5-hour limits
where the plan has them, per-model limits such as Fable, and time to reset. Usage updates
automatically. To read it again now, press ⌘R (Ctrl+R on Linux and Windows). Hovering an
account's chip shows its signed-in email under its name and plan (and in the chip's tooltip when
closed), for every harness. When they don't all fit, each account shows
the limit it's closest to running out of and the rest on hover; when those don't fit either, that
limit's bar and number alone; and then the bar scrolls sideways. A toast (what something you just
did came to, with its Undo, or what's still under way) is a line in the bar over the end of the
chips' row, beside its buttons: the chips stay as they are under it, its words are all there over
it on hover, and it stays while the pointer is on it. Its icon is red only where something went
wrong. A read
that fails keeps the last numbers, dimmed, with why on hover, and they outlast a relaunch (those of
the last hour). When Claude only turned the read away for asking too often, numbers read in the
last 20 minutes stay as they are, undimmed. With no numbers to keep the chip says why it has none: *Rate limited* when Claude
turned the read away, which clears when it's read again a few minutes later. An account whose
sign-in is missing or turned down says **Sign in**, which opens a terminal that signs it in
([Signed out](#signed-out)); Auto and routing groups pass over it meanwhile, and once it signs in
its limits are read again straight away. Antigravity's are its weekly
limits for each group of models (Gemini; Claude and GPT), read through its command line, `agy`,
every 5 minutes; with only the app installed it has none to show. Cursor's are its monthly
limits, asked of Cursor every 5 minutes with the account's sign-in, the command line's or
the app's (Cursor 3.30 and later can keep the app's encrypted, which Codealong can't use: with only
that, the chip says to run `cursor-agent login`, which **Sign in** runs, and with no `cursor-agent`
installed it has no limits to show): on a plan that spills over
(Pro+, say), one for Cursor's own models (Auto, Composer and Cursor Grok) and one for the others,
as the usage line under Cursor's chat box has them; on Express only the first; on any other plan
the total Cursor's Settings shows; and on-demand spend once you've set a limit on it. OpenCode (bring your own provider) has none, and
its chip says so with a crossed-out gauge after the name. Codex's come with each of its turns, and
with each read of the account's [limit resets](#limit-resets). A model's own limit (Fable's weekly,
Antigravity's Gemini group, Cursor's models) is marked with sparkles and the model's name beside
the chip's other limits; a chip that shows only that one doesn't name it, and its card on hover
does. How long until a limit resets follows its percentage, with a clock once it's over 70%. Add
accounts in Settings › Accounts, and turn off one you'd rather not see here.

Click a signed-in account to open New session on that account and its default model, in the
worktree selected. What you'd written there before is still in its box. If the account can't start
sessions on this machine, the line over the box says why. The choice lasts for this open only.

The chips are in the order config.toml lists the accounts. Drag one sideways to put it in another
place: the others make way as it goes, Escape puts it back, and letting go moves its
`[[accounts]]` table in config.toml, as written and with the comment right above it. Settings ›
Accounts lists them in that order too, and of two accounts equally good for Auto (without a
routing group), it starts the one listed first.

#### Account defaults

Hovering any account chip in the status bar opens its card with a **Defaults** section for new
sessions: default permission **Mode**, **Model**, **Effort**, and **Starts in**. An account whose
default permission mode skips approval prompts (such as Claude Code's *Bypass*, Codex's *Full
access*, Antigravity's *Always proceed*, or Cursor CLI's *Force*) shows a small red bolt beside its
name on the chip so you can spot it at a glance.

Picking a mode, model, effort level or start place saves immediately and shows an inline **Undo**
beside the path written:

- **Mode** and **Model** write in place to the harness's own native config file (`settings.json`
  for Claude Code, `config.toml` respecting any active `[profiles.<name>]` for Codex,
  `~/.gemini/antigravity-cli/settings.json` for Antigravity covering all seven modes including
  *Plan*, and `cli-config.json` for Cursor CLI), preserving unrelated keys and comments. When
  Cursor's desktop app keeps its own mode in `state.vscdb`, the card shows it read-only under
  **Mode** (*Cursor app: … · edit in Cursor*).
- **Effort** and **Starts in** write in place to the account's `[[accounts]]` entry in Codealong's
  `config.toml` (`effort` and `start`).
- The card's footer links straight to **Settings ›** (opening Settings › Accounts focused on that
  account, where **Default mode** and **Default model** are mirrored in both the account card and
  its Edit form) and **Open settings** (opening the harness's native config file in your editor).

#### Heartbeat

The heartbeat shows machine load and model calls at the right end of the status bar.
The line runs out of a glowing dot, and each call swells from there into a short beat above and
below it, taking its account's Analytics color as it leaves. The more tokens the model writes, the
taller the beat. The line shows twenty seconds of calls, scrolling right to left a few seconds
behind now, and lies flat between calls. The dot brightens a little with each call. Its glow widens
from green through amber to red with the highest warning from CPUs, memory or disk, even when the
line is flat.

Hover over the line or its dot, or Tab to it, for one card with this machine's readings,
model calls per minute and tokens written per second over the last minute, and the last hour's
totals. *Using the CPU* says whose the load is ([What uses the CPU](#what-uses-the-cpu)). Click the
heartbeat to open Analytics.

*Network* is how fast this machine is receiving (*down*) and sending (*up*) over Wi-Fi and Ethernet,
everything on it together, over the last ten seconds. It has no bar and never changes the dot's
color, because nothing says how fast your connection could go. It's read only while the main window
is shown.

*Tokens by model* lists the three models that wrote the most in the last hour, on all your
accounts together: the tokens each wrote, and its share of the hour's total as a bar and a
percentage. *Other* is what the rest wrote. A bar is in the heartbeat's colors, the accounts' own:
a model that several accounts ran has a part for each, in the accounts' order. Rest the pointer on
a bar for what each account wrote, on a name for the model's full ID, or on a count for the exact
number. Another machine's bars are plain until its Codealong is new enough to say which accounts
wrote what. How much of each plan you've used is on the chips along the bottom.

Open *More details* for your other machines, the busiest minute, the share of prompts read from
cache, API prices for the last hour and day, the busiest session in the last ten minutes
(click to show it), and the equivalents in typists, novels and copies of War and Peace.

The beats are the calls the Analytics window counts, from the token ledger ([What sessions used
and cost](#what-sessions-used-and-cost)). While the main window shows the heartbeat, the ledger
reads the harnesses' records as they're written, so a call beats a few seconds after it's made; it
asks nothing while the window is hidden, and once no window has asked for a while the ledger goes
back to reading every minute. Calls a harness keeps in a database (OpenCode's) and the first calls
of a session the ledger hasn't seen yet come in on that minute. A call heard after its place on
the line has already scrolled in comes in at the right end as it's heard, and calls heard
together come in one after another, so no beat appears partway along and the line already drawn stays as it is. The window system slides the line along, not the window drawing it again, and only
while a beat is on it. With reduced motion on in macOS, the line moves only as each reading comes
in, every couple of seconds.

#### What uses the CPU

When this machine is slow, *Using the CPU* on the [heartbeat](#heartbeat)'s card says why: the five
sessions that use the most (a click shows one), then the other sessions together, Codealong itself,
up to three apps that use a lot, and macOS with the rest. They come to all the machine spends. The
figures are cores, one CPU kept busy, over the last minute. This machine's card in the sidebar has
the same.

A session counts with everything it runs: its agent, its commands, and what those left running
after they ended. Its panel's header says its figure after how long it's been, once it's a tenth of
a core; rest the pointer on it for the programs behind it. Its row in Sessions says it from half a
core up, and Sort in View can put the ones that use the most first. `codealong sessions` has it as
`cpu`, for an agent to see what a strained machine is busy with. Agents are told how much a session
uses and not what it runs, and nothing of an [incognito](#incognito-sessions) one.

Some of it can't be told apart. Containers run in Docker's one virtual machine, so their CPU is
Docker's, whichever session started them. Sessions that share a process (Codex's, in its app
server) are counted by the commands they run, without the agent's own part, and macOS doesn't say
whose one of its own commands (`git`, `grep`) is when it's run that way: it goes with what ran it. What the system does because of a session, such as
watching the files it writes, counts as the system's. A command that came and went between two
readings, ten seconds apart, is counted as *Short commands*; Windows doesn't keep what those used.
Sessions on your other machines have no figure here.

#### Privacy checks and training on what you send

Each account has provider settings (whether the provider may train its models on what you send) and
local harness settings (error reporting, feedback surveys, session sharing, telemetry and update
checks). Codealong checks both against `[privacy] level` (default `private`, in Settings › Accounts)
or the account's boundary override (`[[boundaries]]` `privacy` in Settings › Boundaries; unset
inherits the default). Cloud settings are read at launch, every hour, when an account signs in and
when you reload the main window (⌘R); local config files are checked whenever they change. Codealong
never rewrites your harness configs silently in the background.

Levels, from least to most restrictive:

- `off`: don't flag privacy settings in the usage bar.
- `no-training`: check that providers don't train models on your work, and that OpenCode isn't set
  to auto-share sessions.
- `private` *(default)*: everything in `no-training`, plus no error/crash reports, feedback surveys
  or `/feedback` commands, manual session sharing, Codex analytics, or Cursor desktop telemetry.
  Keeps Claude Code Remote Control and live feature flags working.
- `no-telemetry`: everything in `private`, plus turns off Claude Code usage telemetry
  (`DISABLE_TELEMETRY=1`, which also disables live feature flags and Remote Control in Claude Code).
- `strict`: everything in `no-telemetry`, plus disables non-essential traffic, feature flags, and
  startup update checks (`CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC`,
  `CLAUDE_CODE_DISABLE_FEATURE_FLAGS`, Codex `check_for_update_on_startup`, OpenCode
  `update: "disable"`, and Antigravity `AGY_CLI_DISABLE_AUTO_UPDATE`).

An account that falls short of its level has its chip in amber with a crossed-out shield. Its card,
on hover, lists what's on and stays up while the pointer is on it: **Turn off training** (or **Fix
privacy settings** when local settings need changing too) turns off everything Codealong can change
and reads it back to check, and **Open settings** opens the provider's page for anything only its
website can change. A click on the chip still opens New session on it. Settings › Accounts shows
every check per account (including optional stricter checks like Claude telemetry with their
tradeoffs), lets you change `[privacy] level`, and offers a 1-click **Fix N accounts** button for
everything Codealong can apply locally or via API. Local config edits preserve comments and
unmentioned settings, never overwrite unparseable files, and never weaken stricter settings you
already set; restart running sessions for local harness changes to take effect.

- Claude (Pro and Max): *Help improve Claude* in claude.ai's privacy settings, one setting for the
  account in claude.ai, the Claude app and Claude Code. On, Anthropic keeps chats and coding
  sessions for five years rather than 30 days. Team and Enterprise plans are under Anthropic's
  commercial terms, which don't train on what you send. Locally, Codealong checks `<home>/settings.json`
  `env` (plus managed policy and your login shell environment) for `DISABLE_ERROR_REPORTING`,
  `CLAUDE_CODE_DISABLE_FEEDBACK_SURVEY` (or `feedbackSurveyRate: 0`), `DISABLE_FEEDBACK_COMMAND`
  (or `DISABLE_BUG_COMMAND`) at `private`; `DISABLE_TELEMETRY` (or `DO_NOT_TRACK`) at `no-telemetry`;
  and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC` and `CLAUDE_CODE_DISABLE_FEATURE_FLAGS` at `strict`.
- Codex: *Improve the model for everyone* in ChatGPT's data controls, and Codex's own training
  setting beside it. ChatGPT Business, Enterprise and Edu workspaces aren't trained on. An API
  key's calls aren't either unless its organization chose to share them, which only OpenAI's
  dashboard says, so Codealong can't tell for one. Locally, Codealong checks `<home>/config.toml`
  for `[analytics] enabled = false` (covers both the CLI and `Codex.app` without disabling feature
  flags) and `[feedback] enabled = false` at `private`, and `check_for_update_on_startup = false` at
  `strict`.
- Cursor: *Privacy Mode*; *Share Data* lets Cursor keep and train on your prompts, edits and code.
  When your team sets it for you, the flag says so, and it can't be changed from here. It's read
  with the same sign-in as usage, so with the app's encrypted it needs `cursor-agent login` too.
  Locally, for the default `~/.cursor` account when Cursor's desktop `User/` folder exists, Codealong
  checks `"telemetry.telemetryLevel": "off"` in Cursor's `User/settings.json` at `private`.
- Antigravity: *Enable Telemetry* (its Settings › Account, and `/config` in `agy`), which lets
  Google collect your interactions to improve Antigravity and the models behind it across both the
  desktop app and `agy`. Its sign-in is refreshed as `agy` runs, so while that hasn't run for an
  hour it may not be read. At `strict`, Codealong also checks `AGY_CLI_DISABLE_AUTO_UPDATE=1` in
  your login shell environment (can't be set in a file).
- OpenCode sends your work to whichever providers it's signed in to, and each one's own settings
  say whether it trains on it; Codealong doesn't read them. Locally, Codealong checks
  `~/.config/opencode/{opencode.jsonc,opencode.json,config.json}` for `"share": "auto"` /
  `"autoshare": true` at `no-training`, manual or unset sharing at `private` (fix writes
  `"share": "disabled"`), and `"update": "disable"` (or `"autoupdate": false` /
  `OPENCODE_DISABLE_AUTOUPDATE`) at `strict`.

#### Limit resets

Some providers grant resets: each puts a plan's usage limits back to empty before they'd reset
by themselves, and runs out after a while. Codealong reads what each account holds at launch,
every hour, when an account signs in and when you reload the main window (⌘R). An account that holds
a reset has a card on hover that says how many, what kind and when the first expires, however
much of its limits it has used. Once one of its limits is close to running out (at warning or
critical, or at least 75% used), or a reset expires within a day, its chip has a counterclockwise
clock too, and the card offers
**Use a reset…** and stays up while the pointer is on it; until then the card says it will.
**Use a reset…** asks once more in the card, then uses the one that expires first and reads the
account again (a toast says how it went and how many are left). A provider that finds no limit
far enough along to reset spends nothing, and the toast says so. A use always names the reset it
spends. When the provider doesn't answer one, Codealong reads the
account again and its card shows what's left: if the reset it named is gone, it went through,
and using the next is spending another. A provider that says how many an account holds but not
which has the count on its card and leaves using one to its own app.

A reset that's about to expire is used rather than lost. A day before the first one an account
holds expires, that account's card opens by itself in the main window, once, and says when
Codealong will use the reset: an hour before it expires. **Use it now** uses it then and there, and
**Let it expire** leaves it unused (its toast has **Undo**). The card stays until you answer or
close it (✕ or Escape), and is there on hover after that. Answered or not, the reset is used by
itself an hour before the end unless you let it expire, and for a day the account's card says that
it was, opening once to say so. While nothing of the account's limits is used there's nothing to
reset, so it isn't used unless that changes. One that couldn't be used is tried again until it
expires, with a notice saying why. It takes Codealong's server running and the machine awake at some
point in that hour. Each of your machines signed in to the account asks and uses for itself: they
can't spend two, but one you let expire here can be used by another. `[limits]
use_expiring_resets = false` (Settings › Automation, **Use a limit reset before it expires**) turns
it off; the card still offers **Use it now** on the last day.

- Codex: the reset credits Codex grants ("Full reset"), read and used through Codex's app-server,
  as its own terminal does. It needs Codex 0.169 or later on your PATH: the command line inside
  the ChatGPT app doesn't know them yet. The same read brings the account's limits, so its chip
  shows a reset at once rather than after its next turn.
- Claude Code has resets too (`/limit-reset` in a session), but Anthropic offers them only to
  Claude Code itself, so Codealong can't show or use them: run `/limit-reset` in one of the
  account's sessions.
- Cursor's banked usage resets are only on its unified accounts, and Codealong doesn't read them
  yet. Antigravity's AI credits pay for use past the plan's limits as you go, with nothing to
  use by hand, and OpenCode has none.

#### Command lines out of date

Codealong looks at which version of its command line each account runs (`claude`, `codex`,
`opencode`, `agy`, `cursor-agent`) and at the newest there is, at launch, every hour and when you
reload the main window (⌘R). An account that's behind has an arrow in a circle on its chip. Its
card, on hover, says which version is out and which you have, names the other accounts the same
update covers (accounts of one harness usually run one program), and stays up while the pointer is
on it. **Update** runs the command shown beside it, in the background with no terminal, then reads
the version again: a toast says what it's at now, or why it wasn't updated. Sessions already
running stay on the version they started with until they're resumed. Hovering a chip that's up to
date says so too.

- The newest version is the one whatever installed it would give you: Homebrew's for a copy
  Homebrew installed, npm's for an npm package, else the harness's own. Homebrew can be a few hours
  behind, and says nothing is waiting until it has it.
- A Homebrew copy is updated with `brew upgrade`, which can bring other things of Homebrew's up to
  date with it, and any other by its own command (`claude update`, `codex update`, `opencode
  upgrade`, `agy update`, `cursor-agent update --channel cursor`, which keeps Cursor's command line
  from switching itself to Grok's).
- Claude Code goes by the channel the account updates from (`autoUpdatesChannel`): one on `stable`
  isn't told of a version only on `latest`.
- Claude Code and Antigravity update themselves as they run, and the mark goes within seconds of it.
- It says nothing of a copy it doesn't know the source of (one you built, or a package manager other
  than those), of a program only your interactive shell's PATH has, or when it can't read the newest
  version. The apps (Claude, ChatGPT, Cursor) update themselves, and so do the adapters Codealong
  runs its own sessions with.
- `[updates] check = false` turns this off, along with Codealong's own check.

#### What sessions used and cost

*View › Analytics… (⇧⌘U), the button at the foot of the sidebar, or a click on the heartbeat*

The Analytics window says what your sessions used over the last 7, 30 or 90 days or the year, for every
account or one: what the work would have cost at API prices, what you paid, how many dollars of
work each dollar paid bought (leverage), and the tokens, with how much of what went in was read
from the cache (most of it, and at a tenth of the price or less, which is why a token count alone
says little). Under them, the running totals at API prices and paid over those days, and each
day's cost by account; then a table by account, model, project, session or day. A session's row
shows it on the board, an account's shows that account alone. A session's details (the ⓘ in its
panel) say what it cost and used too, its subagents' calls included.

If you link personal computers in **Settings › Devices**, **All computers** includes this
computer and each linked computer that can answer. Pick one to see its figures alone.
Analytics names any computer it had to leave out, including one that's offline or needs an
update. A phone has no ledger. Project teammates never take part. The window asks for summaries
when you open it or change a filter, then every 30 seconds while open. Each computer uses
its own prices and calendar days. Its ledger stays there. A session opens on the computer's
own row on your board.

The account filter follows the [same subscription](#the-same-accounts-on-your-other-macs)
across computers, even under different names. Where a sign-in is unknown, a matching account
name on the same harness can stand in. If that leaves more than one possible subscription,
the accounts stay separate. Each computer contributes its own calls and per-token charges.
A shared plan counts once, using the first price set, starting here, then in link order.
Extra usage counts once too, from the first computer with readings showing charges in those
days. Each ledger removes duplicate calls within that computer. A transcript copied by hand
to a second computer can still count on both.

What was paid is what Codealong knows of: each account's plan, `monthly` in config.toml (Settings ›
Accounts, *It pays*), counted a day's share of its month at a time; Claude's extra usage, as its
usage endpoint reports this month's (read with the limits, every 5 minutes); what OpenCode or
Aside recorded a call cost, which is what your provider charged; and an account that pays by the token
(`per_token = true`, an API key) at API prices. An account with none of those adds nothing to
Paid.

The numbers come from the records each harness keeps of every model call: Claude Code's
transcripts and its subagents' logs, Codex's rollouts, OpenCode's database, Aside's sessions and
Antigravity's
command-line (`agy`) transcripts (the Antigravity hub app's transcripts don't record tokens). Codealong reads them
into a ledger of its own (`ledger.sqlite`), each file once and then what's new, every minute, so the
history outlives the transcripts Claude Code deletes after about 30 days; the first read after
installing goes back as far as those records do. A call that's written more than once (a reply
as it streams, a fork's or a moved session's copy) counts once, for the session that made it.
Cursor keeps no record Codealong can read, and is named as such.

API prices are the list prices of Anthropic, OpenAI and Google per token, by kind: input, cache reads,
cache writes kept five minutes or an hour, output with its thinking, web searches, fast mode,
Ultrafast and long prompts, as their pricing has them. They come with Codealong; a model it has no
price for is counted in tokens and said to be unpriced, never as free, until a price for it goes in
config.toml:

```toml
[prices."some-new-model"]   # dollars per million tokens; a cache price left out is the input's
input = 3
output = 15
cache_read = 0.3
cache_write = 3.75
cache_write_1h = 6
context = 1000000            # its context window in tokens, which a session's context pie fills
# optional overrides: search, fast, and sub-tables above, priority, ultrafast (and above.priority, above.ultrafast)
```

`codealong tokens [--days N] [--account <name>] [--by account|model|folder|session|day]` prints
this computer's figures from the command line.

#### Your part in the work

*Experimental: Settings › Experimental › Analytics, or `analytics = true` under `[experimental]`*

Most of what sets an agent going isn't typed by you: a background task reports back, another
session sends a message, Codealong passes on a PR's news or runs a schedule. With analytics on, the
Analytics window has two more views beside **Cost** that say what your own part was (and with
experiments on, an Experiments tab too: see *Experiments*).

**Your part** counts everything that came in to your sessions over the days, by who it was from:

- **You**: a prompt of yours: typed in the session's terminal or app or in Codealong, a suggested
  reply you picked, or sent by a schedule you made.
- **Delegated**: another agent handed it work: a message sent with `codealong session send` (a
  helper's findings sent back, say), or the first prompt of a session an agent started.
- **Automation**: Codealong's own messages: a PR's news, a PR review (automatic or asked for), an
  orchestrator's look, the first prompt of a session a schedule started and what a schedule an
  agent made sends, word that a helper finished or waits on you, a meeting's notes.
- **The session itself**: a background task or a subagent reporting back, a wakeup it set, a
  loop's tick.

Each of those begins a turn, and every model call is counted with the turn it was made in, so the
tiles say what share of the turns you started and what share of the cost at API prices they came
to, and how many of your replies to what an agent had said agreed with it (rather than steering or
redirecting it). **Who started the work** splits the turns, then their cost, by who started them,
and says under the bars what Delegated and Automation mean. Two rules decide what a turn counts
as. One the session began itself counts with the turn it follows, since it's the same work going
on: a background task that reports back after a PR's news is still Automation's. And the first
prompt of a session an agent or Codealong started is theirs, though it's typed in as yours would
be. Subagents' calls are their session's, and are said apart: a Codex agent's spawned agents and
its approval reviews (Approve for me's reviewer, whose record names the thread it reviews for from
Codex 0.169 on) are part of that thread, not sessions of their own.

Under the tiles, each day's prompts of yours are stacked by what they did with what the agent had
last said:

- **Set out new work**: a new task, or the next thing now that the last one is finished.
- **Agreed**: told it to go ahead, to carry on, or that it looks good, adding nothing.
- **Steered**: kept its direction and adjusted it: a requirement, a correction, a choice between
  what it offered, a fact it needed.
- **Redirected**: rejected what it did or proposed and replaced it.
- **Asked something**: a question, with nothing for it to change.
- **Ran a command**: a slash command, or a command you ran for the session.

What a prompt did is a read, not a record, and each says what read it. A rule reads the ones the
record is sure of: the first thing said in a session sets out its work, a command is a command,
and an answer to a question the agent put to you agreed when you picked its first choice (the one
an agent recommends when it recommends one) and steered when you picked another. The rest wait
for a reader. **Have a decision model read what your prompts did** (under Analytics in Settings, `prompts =
true` under `[decisions]`) sends each prompt with the end of the reply before it to the model that may read its session, once, a few a
minute, the newest first; tried on 70 of one machine's prompts it agreed with a reading by hand
on about nine in ten, and missed mostly where a prompt answered an earlier part of a long reply
than its end. Or an agent can read them: `codealong analytics prompts` lists the ones that wait,
and `codealong analytics tag <id> <stance>` says what one did, which stands over Jev's read.
Unread ones are drawn as Not read, never left out.

Under **More about your prompts** it says what the records are sure of besides: how many prompts
you sent while the agent was working or after you stopped it, how your answers to its questions
went, the tool calls you allowed and denied in Codealong, and the suggested replies you sent
unchanged. A table lists it by account, project or session: your prompts, what they did, and the
turns started by you, Delegated and Automation. Your latest prompts that steered or redirected are
listed with the session each was in.

**Sessions** says how the sessions active in those days began, in the same words, each with what
it means under it: you, or a fork you made of another; Delegated, a helper or a new session an
agent started; Automation, a PR review or a scheduled run; a headless run. It says what share you
started and what each kind cost, and how sessions stood when you were done with them. **Cost** can
list what was spent by the same two: *Session started by* and *Turn started by*. A session moved to another account counts as one you began, not as a fork, though a copy
in the same account (moved to another folder, a background job resumed as a copy, `/background`)
still counts as a fork. Mark as done, Archive and Close
idle sessions each note where the session's work stood at that moment: finished (a PR it worked on
merged, a todo linked to it is done, or its reply opened with `Landed:`), looked
finished (only the read of its last reply says so), nothing known, or unfinished, with why: it
was still working, its last reply asked you something, it had stopped on an error, its change
hadn't landed, a PR it worked on was open, its worktree held work that wasn't saved. A bot's
session that goes as the bot starts a new one isn't noted: the bot goes on with its work. The
unfinished ones are listed, each with whether you had read its last reply and whether you took it
up again after, and so are the sessions still open with work left undone that nothing has touched
for three days. Marking a session done that stood unfinished also says so at once, in the window
you did it in.

**Your part** and **Sessions** use the same computer and account filters as **Cost**.
Turn on Analytics on each computer whose turns and session outcomes you want included.
Prompt excerpts and the list waiting for a read stay on their own computer. Experiments
and their controls also stay local.

Each computer reads its own records into the same ledger as the
tokens (`ledger.sqlite`): turning analytics on reads the records still there, so Claude Code's go
back about 30 days, and how sessions stood is known only from then on. A prompt of yours is kept
with how it opens, for the lists; the whole of it and the end of the reply before it are kept
only until it's been read, and never past 30 days. While analytics are off none of this is read
or kept: no turns, prompts, beginnings or how a session stood. The ledger only notes, as it reads
each call for the Analytics window, whether a subagent made it.
`codealong analytics [--days N] [--account <name>]` prints this computer's figures, and `codealong tokens --by
began` and `--by turn` what it cost. Cursor records no tokens, so its sessions
have turns and no cost.

Codealong's own questions to decision models aren't a session's work, so they're in Settings ›
Decisions, under Usage: what they cost today or over the last 7 or 30 days, how many there were
and their tokens, and the same for each feature that asked (the Test button's too) and each model
that answered, the one that sent the most first. Each provider charges for what's sent at its own
price (see *Decision models*), and answers are free. Each answer says what its request used, and
the ledger keeps it with the provider and model; a request a provider refused isn't counted. Counting began with the version of Codealong that added it, and Usage says since when for
a period that reaches back past that.

## Tidying up

### Close idle sessions

*File › Close idle sessions…*

Lists the sessions that sat idle for a day or more (12 hours to a week, you choose) and asked you
nothing in their last reply, by Jev's read where it has one, else by it not ending in a question. It
says why for each and what closing does to it, and closes the ones you leave ticked: a Ghostty,
iTerm2, Terminal or Rex tab, or a tmux pane, closes, which ends the agent's process, a Claude Code
background job is stopped, and a Claude Code, Antigravity or managed Codex session Codealong runs has its session closed in its agent (Closes its session). Nothing closes by itself, and the conversation stays and
resumes. With **Also archive them** (remembered), each is marked seen and archived too, as Mark as
done does: it's Done, the worktree made for one that closed kept for its days before it goes (see
[Archive, close, mark as done and delete](#archive-close-mark-as-done-and-delete)), and the sessions Codealong can't close (in the Claude or Codex app, or a hosted session whose adapter can't release one session's lock on its own) are listed to be archived only, staying open where they are. `codealong sessions
close-idle --dry-run [--archive]` lists the same from the command line.

### Hibernate idle sessions

*Settings › Automation › Hibernate idle sessions* (`[sessions] hibernate_after`, in minutes; off
until you pick a wait)

Does what Close idle sessions does, by itself, for sessions in a Ghostty, iTerm2, Terminal or Rex
tab, Claude Code's background jobs, and hosted Codealong sessions whose ACP adapter closes its
per-session worker (`agy acp`, `claude-agent-acp`, `codex-acp`). Once a session has sat idle for the wait (an
hour to a day, you choose; config.toml takes any number of minutes) and asks you nothing, by Close
idle sessions' rules, its tab closes, which ends its agent's process and frees what that held; a
background job is stopped, the tabs attached to it (`claude attach`) closing first, as Claude
Code's background service doesn't retire a job a tab is attached to; a hosted session closes in its
ACP adapter (`session/close`), ending its worker subprocess. It isn't archived: it stays in your
lists, and opening it or replying from its box resumes it, as for any session that ended.
Besides Close idle sessions' rules, a session stays when anything was typed in its terminal since
the last prompt you sent it (a prompt you're writing in its box, begun while it worked or after,
would go with it; an answer to its question counts too, until its next prompt; a job's terminal is
the one its attached tabs type into), when a session it started is still at work or waits on you,
when it's an automatic review's, when it can't be resumed in a terminal or its account is turned
off, and when its tab, or one attached to the job, is the one you're in or the terminal can't say
which tab that is. A program that rereads its terminal for another reason (Claude Code's
background jobs' terminals all at once, now and then) keeps it too, until its next prompt, as that
can't be told from typing. Sessions in tmux or in Codealong's
own terminals, which can't tell whether you're looking at them, are left alone, as is a job
attached in one: Close idle sessions closes them. Codealong looks once a minute, checks each
session again just before closing its tab or stopping its job, and tries one it couldn't close
again half an hour later; `server.log` (*Codealong's server*) says what it hibernated and why
it left the rest. `codealong --snapshot --hibernate [wait]` lists what would
hibernate now and why the rest stay, closing nothing.

### Delete old conversations

*Settings › Automation › Delete old conversations* (`[sessions] keep_conversations`, in days; off
until you pick one)

One rule for how long conversations stay on this machine: once a session has been inactive that
long, counted from the last thing you or its agent wrote in it, its conversation is deleted for
good. Any message starts the count again, so a session you keep using never goes. **Set by
account…** gives an account days of its own (`keep_conversations_for = { claude-work = 14 }`), or
Never. Never, the default, leaves it to each agent. Two weeks is the least, as far back as
Codealong's lists go, so nothing goes while it's still listed there; ten years is the most.

| Agent | Left to itself | With days set |
| --- | --- | --- |
| Claude Code | deletes after 30 days | Codealong sets `cleanupPeriodDays` in the account's `settings.json`, and Claude Code deletes by it. Turned off, what the account had before is put back. Changed by hand meanwhile, it's left as you have it. |
| Codex | keeps everything | Codealong has Codex delete each thread, archived ones and its subagents' too |
| The Claude app | keeps everything, or by its own `desktopSessionCleanupPeriodDays` | not deleted |
| Cursor, OpenCode, Antigravity, Aside | as each does | not deleted |

Picking fewer days than you've agreed to shows what would go, by account, and deletes nothing until
you say Delete old conversations. Only you can: an agent can't change it through Codealong, and days
in config.toml shorter than you've agreed to, by hand or by an agent, delete nothing and say so in a
notice. Settings names the accounts they're for, and **Show what would go…** there lets you agree to
them as they are. What you pick for one account never agrees to days you weren't shown for another
(`retention.json` keeps what you agreed to). It starts within the hour, and goes on up to 500 an
hour for each account.

A conversation Codealong would delete stays while its session is running or in your lists and not
archived, while it's pinned (in Codealong or the Codex app) or snoozed, while it's a bot's current
one, a schedule sends to it or keeps it going, or a Codex automation writes to it, while a copy of it failed to reach your
transcript archive, and while a subagent of it has worked since. Codex itself keeps one that a fork
still reads its history from; it's asked again a day later. Claude Code goes by age alone: what
you've pinned there goes too.

What was already copied to a transcript archive isn't touched, nor is Codealong's own record of
usage. `codealong --snapshot --retention [days]` says what would go now, deleting none.

### Close stale terminals

*File › Close stale terminals…*

Lists every Ghostty, iTerm2, Terminal and Rex tab (or split) that nothing was typed or printed in for a
day or more (12 hours to a week, you choose), whatever runs in it, the longest unused first: a
shell, a session, or another program. It goes by the tab's terminal device, which is touched as you
type there and as anything prints, so a working agent or a server printing its log stays fresh and
an agent at rest doesn't. Opening the lid or changing screens redraws every tab at once, which
touches every device too; Codealong looks at them as it runs, and a touch that many quiet tabs
took within seconds of one another doesn't count as use, so a tab keeps the use it had before.
A tab that sat that long opened at least that long ago, and one Codealong saw only redrawn since
it opened counts from then; a terminal that reopens its tabs as it starts (Ghostty restoring its
windows) starts their shells anew, so they count from then. tmux's own panes, and terminals
Codealong doesn't script, aren't listed.

The ones whose closing loses nothing start ticked: a shell at its prompt with nothing running, and
a tab whose sessions Close idle sessions would close and that runs nothing else. A tab that runs
anything else, in front or behind (a dev server, an editor stopped with ⌃Z, a tmux client), starts
unticked and says closing ends it, and so does one whose session needs you or asks you something.
Tick or untick any of them. Closing hangs up what the tab's shell runs, leaving it at its prompt,
and has the terminal close the tab; a session's conversation stays and resumes like any other. A
program run in place of a shell (`exec vim`, a profile that starts one) is hung up itself, and in
iTerm2, Terminal or Rex whether its tab then closes is their own setting (Terminal keeps one whose
program didn't exit cleanly). The tab you're in stays open, and a tab used since the list was made
isn't closed.

### Clean up worktrees

*A worktree's right-click menu › Clean up worktree…*

Removes a worktree whose work is done, only when nothing in it would be lost: no file uncommitted or
untracked (whatever `status.showUntrackedFiles` says, and tracked files git is told not to look at
counted by their contents), no commit that isn't on some remote (as `git rev-list HEAD --not
--remotes` counts them, Claude Code's own rule) unless what the commits change is in the default
branch already, as a squash or rebase merge leaves them (every file they changed is the same there,
so a file the default branch changed again since keeps them), or its HEAD is the last commit of a
PR that merged on GitHub, which keeps them after deleting the PR's branch (GitHub is asked about
each worktree with commits on no remote whose repo it hosts, at its HEAD as git last read it, and
again a day after it says no; a merge among the PRs Codealong reads shows at once), no rebase,
merge, cherry-pick, revert
or bisect under way in it (a rebase's or merge's `--autostash` holds edits of yours until it ends),
no session running in it (an archived one that still runs counts, and so does one listed under
another repo whose folder is in it), no lock a running session holds on it, and no other worktree or
repository inside it, every ignored folder looked
through for one (a worktree with its dependencies installed takes a few seconds). A git command
that fails keeps it. A main checkout, a plain folder and a reusable worktree are
never removed. Files git ignores, such as installed dependencies and env files, go with it. Where it can't go, the
item is dimmed and says why: "3 uncommitted files", "2 commits on no remote", "a session is running
in it", "the main checkout", "marked reusable". Worktrees picked together offer Clean up N
worktrees… for the ones that can go.

It asks first, since it can't be undone, and lists what would run for each: when the repo's
`.claude/settings.json` (or `settings.local.json`) declares a `WorktreeRemove` hook and a Claude Code
account trusts the repo, the hook runs as Claude Code would run it, in the main checkout with the
event on its stdin, so a repo that sets up more than a folder for each worktree (ports, routes,
databases) takes all of it down; otherwise `git worktree remove` (never forced), then `git branch -d`
for its branch when no other worktree has it, which keeps a branch whose work isn't merged (one
whose PR merged too, which git can't tell: the toast names the PR). A lock a
session left behind as its tab closed comes off first. Then, for a Claude Code background job that
held the worktree, `claude rm <job>` drops the job's record, unless its scratch folder holds work
that's nowhere else (a repository with uncommitted files or commits on no remote), which keeps it for
the cleanup of finished jobs to look at; its conversation stays. Everything is
checked again as it goes, one removal at a time and once more just before it goes, and a worktree
that changed since (a new commit, a file, its lock) stays and says why. A hook that removes the
folder but fails at the rest of its teardown is said to have failed.
The toast says what was done. On another Mac the worktree is removed there, with remote control on.
Worktrees outside your projects (Elsewhere) aren't read by git on the board, so their menu doesn't
offer it; `codealong worktree remove <path> [--dry-run]` does, from the command line, and
`codealong worktrees` says of each whether it can go.

*File › Clean up worktrees…* lists this Mac's worktrees nothing happened in for a while (a week, or
12 hours, a day or 3 days as you pick), oldest first, each as the check above finds it now, asked
one at a time. A session you archived there counts as use, and so does making the worktree: one
made today from an old commit isn't listed. Main checkouts, folders, reusable worktrees and ones a
session runs in aren't listed.
The ones with nothing in them to lose start ticked, to remove together. One the check keeps says
why, and names what only it has: its uncommitted and untracked files by path, each file in a new
folder by itself, and its commits on no remote by subject, the first dozen of each.

*A worktree's right-click menu › Delete worktree…*, and Delete… in that list, is for work you mean
to throw away: it's offered for a worktree the check keeps, never a main checkout, a folder, a
reusable worktree or one a session runs in, and it refuses one with another repository inside it,
whose history would go too, and one in the middle of a rebase or a merge. It names what would be
lost as the list does, and
what would run, and asks first. Then the repo's `WorktreeRemove` hook runs where it has one, as for
Clean up, then `git worktree remove --force` takes what's left, and `git branch -D` its branch
where no other worktree has it, whatever it holds; a Claude Code background job's record goes as
it does for Clean up. One that changed since you were shown it (a new commit, a file added, changed
or put in another's place, another branch checked out) stays, to be looked at again. The command line has no way to do it: an agent removes only what loses
nothing.

## Project teams

Team's channels and people are in the sidebar below **Team**, whichever view shows, and its
people's faces on the folded rail. Open **Team** itself for its **Inbox** and **Threads**, at the
head of its list. With **All projects** selected, **Inbox**
has a line for each conversation across your teams, by day, at its latest message, and one more for
each thread with replies you haven't read. A blue dot marks what's unread, and the picture at the
line's end its project. Teams stay in this list even if there are no local checkouts yet.
**Unread** leaves only what you haven't read. **Threads** lists each discussion with replies by the
message it began with.

A click shows the conversation beside the list, with its box, and it's read once it shows there.
**↑** and **↓** go through the list, **⌘]** goes to the next unread one, **Esc** puts the conversation
away, and **Save** keeps its message under Saved. A double-click, **Enter** or **Open** goes to its own
page, and for a session's discussion to the session in **Sessions**.

**View** has what the list shows: **Mentions** and **Saved** list single messages, and **Direct** only
direct messages. Its team choice narrows the list
without changing the project selected elsewhere in the app. Expand a project in the
sidebar to see its channels and direct messages. **New message** groups destinations by
project. A conversation, its replies and saved messages always belong to one team, even
if the same people share another project. On a conversation's own page, the arrow at the start
of its bar goes back to the filtered list. Unsent drafts stay in this window while you switch conversations.

Opening the combined list leaves messages unread and shares no viewing activity. The
Team badge includes unread messages and pending requests. **Mark all read**, the tick over the list,
marks every team it lists, or the one picked in View.

A team puts everyone's shared work in one project. Each person keeps a normal local project,
which can have a different name, folders and checkouts on their machine. A team belongs to
one project. For two shared projects, invite each other twice. Use **Settings › Projects** to
set up a project first. **Elsewhere** has no team.

In **All projects**, use the plus beside **Project teams** to start or join a team. The
**…** beside a project's name opens its **Team settings** dialog. You can also open it
from the gear in a conversation or from **Settings › Projects › Team settings**. The
dialog keeps the conversation and any open thread in place.

### Invite someone

1. Pick **Start a team** and enter the name others will see. For a team that can work while
   this computer sleeps, leave **Keep shared work available offline** checked. Pick **Start team**.
   Keep this computer online while inviting people. Its server works with the window closed.
2. In **Team settings › Members**, pick **Invite person**, create an invitation and send the code privately. A code works
   once, for ten minutes. A replacement invalidates the previous unused code. By default a
   viewer can see shared work, edit team todos and chat in channels and direct messages. Tick **Also allow
   session comments** for someone who will review work with you.
3. The other person chooses their local project, opens **Team**, picks **Join with a
   code**, gives their name and pastes the code. Compare the start of their identity with the
   one on your request before approving it. A name alone doesn't identify a person. The host
   has 30 minutes from the request to approve. If the request expires or the hosting server
   restarts before approval, cancel the request and join again with a fresh code.
4. **Share project sessions from this computer** starts checked for both people. Clear it before
   starting or joining to keep this computer's work private. Existing teams keep their choices.
   To change them, open **Team settings › Sharing** (*What others can see*).

### Keep your identity when you replace a computer

Codealong creates a local person ID and recovery secret the first time you use identity
settings or participate directly in a team. There’s no sign-in. The secret stays in the
system credential store. Teams see different public keys for the same person, never the
person ID or recovery secret. A computer still has its own project connection key, which
can appear in more than one team. **Verified** in Members means the computer proved control
of its project identity. Check who you’re inviting separately.

Open **Settings › Devices › Manage identity** on your original computer. Save the recovery
code in a password manager. Anyone with the code can prove they are you. On a replacement,
restore **before joining or starting a team**. Pick one of these methods.

- **Use another computer** creates a request good for ten minutes. On your trusted
  computer choose **Approve another computer**, compare the full request on both screens
  and approve it. Enter the one-time approval on the new computer. Check that the person
  IDs match. Only approve computers you control. They receive the recovery secret too.
- **Restore with code** takes the private recovery code, including its check characters.
- **1Password backup** works with the 1Password desktop app and [1Password CLI 2.30 or later](https://developer.1password.com/docs/cli/app-integration/).
  In 1Password, open **Settings › Developer** and turn on **Integrate with 1Password CLI**.
  In Codealong, choose **Connect to 1Password**, then select a personal account you control.
  Approve requests in 1Password. If macOS blocks access despite that setting, check
  **System Settings › Privacy & Security › Files & Folders** for the app requesting access
  and allow **Data shared by 1Password**.
  - **Back up to 1Password** saves a Login named **Codealong recovery ·** followed by your
    person ID in the account’s built-in Personal, Private or Employee vault. Codealong reads
    the saved code back and checks it. Backing up again verifies the existing item without
    overwriting it. Rotating a signing key doesn't change your recovery code.
  - **Verify backup** checks that the saved code still recovers your current identity.
  - **Restore from 1Password** lists the identities saved by Codealong in that account.
    Check the person ID, then choose **Restore identity**. This replaces the local identity.
    Use **Restore with code** for manually saved codes. Keep the Login private and leave its
    name and Codealong tag intact so the app can find it. A shared copy is never used.
- For an optional iCloud backup on a Mac, save the recovery code yourself as a private
  entry in Apple Passwords. Use **Codealong recovery** as the title and your person ID
  as the user name. With iCloud Passwords & Keychain enabled, find that entry on your
  replacement Mac and paste the password into **Restore with code**. Codealong has
  no access to your Apple Passwords.

While this computer has independent memberships, it accepts only the same identity for
recovery. To switch, save your current code and leave those teams first. Closing a team
you host ends it for everyone. **Rotate key** changes its signing key at the next sync. This leaves the person
ID and recovery secret intact. For a lost computer, remove its project access and unlink
it in Devices. A lost recovery code cannot be revoked by rotating a signing key.

Restoring an identity grants no membership or host authority and copies no history.
Rejoin through the usual invitation and approval, or use the automatic linking below.
The original host computer still controls the team. To invite a person from another team,
select their name and project in **Invite person**. Only a computer with their identity
in that team can redeem the code. The new team sets its own permissions.

### Use one name on several computers

Leave **Include my linked computers** checked when creating or joining the team. The host
can uncheck **Allow their linked computers** when approving someone. Existing memberships
stay as they are. For an existing member, the host can choose **Allow linked computers** in
**Team settings › Members**. The member can turn on **Include my linked computers** under
**Team settings › Computers**.

- Link your own desktops in **Settings › Devices**. Set up a project with the same name on
  each of yours. A teammate may use a different name consistently on theirs.
- Keep the original computer, the new one and the host online during enrollment. Only
  directly linked computers running a compatible version join. Phones and tablets don’t.
  A project already connected to another team stays there. No additional invitation or
  name is needed. Your approved computers count toward the team's 16-computer limit.
- Each automatically added computer starts with sharing off. It can participate independently in an offline
  team after enrollment. The original host still manages membership. A teammate’s extra
  computers follow their comment permission. Removing someone removes their automatically
  added computers too. Access changes take effect as computers reconnect.
- Turning the option off on the original computer withdraws its automatic memberships
  when it reaches the host. Forgetting a computer in Devices withdraws that computer
  on the same schedule. Closing a laptop leaves it linked.
- If the host removes an individual computer, it stays excluded from automatic enrollment
  for this team, even if its owner rejoins. Invite that computer separately to restore access.

Independently admitted computers restored from the same identity appear together once
their proofs reach the creator. Remove each independent membership separately. Automatically
enrolled computers use the existing link without receiving the recovery secret.

**Manual linking** still works for existing memberships or computers with different project names.

1. Invite and approve each computer separately. On your second computer, join with a
   distinct name such as **Laptop**. Leave your original computer under the name you use
   with teammates. If you started the team, the host is your original computer.
2. On the second computer, open **Team settings › Computers**, choose your original
   name and pick **Get link code**. On the original computer, open **Team settings › Computers**
   and enter the code under the matching request. Choose **Confirm link**. Only enter
   codes you generated on your own computers. **Replace code** invalidates the earlier one.
3. Repeat for each additional computer and for each project. Members using a current
   version see one person in the activity filter, mentions and direct messages. Expand a
   name in **Team settings › Members** to see each computer and its permissions.

A manual name link keeps existing access and settings. Choose what to share separately on each
computer. **Unlink** on either computer separates their names and keeps both in the team.
Removing a computer ends its links. In an offline team, changing a computer's comment
permission also ends its links. Link it again after the change reaches both computers.

Each computer keeps its own private history and read state. When a teammate has several
computers, a new direct message selects an online computer if available. You can change
the recipient computer before sending or choose **All computers** to address the current
set. Each gets a separate direct delivery, including computers that come online later.
If the set changes as you type, choose again. Replies go back to the computer
in the original exchange. If the chosen computer changes hands in the member list before
delivery, Codealong cancels the queued message when it learns of the change.

### What others can see

By default, starting or joining a team shares repositories, branches, PR numbers and checks,
which of those PRs each shared session worked on, session status, activity times, titles, emblems
and conversation text from this computer. Sharing
begins on admission.

**Team settings › Sharing** has the choices on the left and, beside them, **What teammates see**
with the choices as they stand: each repository's sessions, how each stands, its branch and PR, and
its other worktrees folded under them. Tick or clear a choice and the list follows, with **New** on
what teammates don't see yet and **Title only** on what they can't open. Nothing changes for them
until you approve it: the foot says what the change comes to (*Adds helpers and files.*), with
**Update sharing** beside it, or **Share with this team** when nothing was shared, and **Cancel** to
go back to what's shared. A choice under another (pictures and files, under conversations) goes with
it. **Share my work from this computer**, at the top, is what the rest go with.

You can choose activity, titles and text separately;
an emblem goes with its session’s title, since it's picked from the title and first prompt.
Agents on teammates’ computers can read shared session summaries, including branch names
and any titles you share. Agents may send those details to their model providers. The
team command doesn’t give them access to your conversation text.

**Bots** and **Protected accounts** (your sessions on a boundary's accounts, *Boundaries*) each share
**Nothing**, as they start, **Titles** or **Everything**:

- **Titles** lets teammates tell when they're on the same work. Each session is listed with its title,
  repository, branch, PR, status and activity time. Its conversation never opens and its emblem isn't
  shown. It goes with session titles.
- **Everything** shares them as your own sessions are, by the choices above: their conversations with
  **Conversations**, what a bot starts with **Helpers**, and so on.

Bots are each one's current session, what it starts, helpers included, and what you put under it.
Its earlier sessions, reviews of pull requests and headless runs stay off the list. Protected
accounts share everything only from a boundary that names this project under **Share with project
teams** in **Settings › Boundaries**; the others' sessions stay by title, and the row says whose. The
row shows only when you have a boundary. If you had chosen bots' work and protected accounts by title
before each had its own, that stays as it was, without the bots' own sessions, until you pick a
level. For you to see a teammate's, they choose it on their computer.

Personal todo titles and completion remain off unless selected. Approval covers
existing and future work in those repositories, including new worktrees. A new repository
matched by a project pattern waits in **Sharing**, marked **New**, until you approve it there. Todo sharing includes unlinked project
todos. Work linked outside the approved scope and sessions on linked devices are excluded.

Conversation sharing makes **earlier turns too** available to everyone in the team. Codealong
shows plain prompt and response text. It omits structured tool output, terminal controls,
files and approval prompts. The text itself can still contain code, paths and secrets.
Review it before enabling this.

**Pictures and files**, under **Conversations** in **Sharing**, is off until you choose it,
in a team you've shared conversations with for a while too. With it on, teammates can open:

- the pictures your prompts and your agents' replies show;
- the files and folders your agents handed you (`codealong present`, Claude Code's SendUserFile),
  by name, never by where they are on your computer, and only once the call that names them went
  right: one that failed, that you refused, or that waits for you to allow it hands over nothing.

Everything else a conversation mentions stays yours: a path in a reply, the file a call changed, a
link, a file you attached to a prompt, or what a page they can open names in turn. In a folder they
can open, hidden files stay hidden. A file macOS asks about first (in Desktop, Documents or
Downloads, say) opens only on your computer, since its question would come up on your screen. Files
come straight from your computer while it's online, as conversations do.

**See what each teammate shares** under their name in **Team settings › Members**: how many
sessions, and which of Sharing's choices are on (titles, conversations, files, helpers, todos, and bots
and protected accounts, by title or whole). Everyone sees everyone's, yours included, and only you change yours. Each computer
says its own while it's online; one that's away shows them as it last said, until Codealong
restarts. For one on a Codealong before 0.66 it shows how many sessions it shares, and nothing of its
choices. What you let your own agents do isn't shown.

**Stop sharing**, at the foot of **Sharing**, withdraws live activity and conversation
access. Other people can keep what they've already seen.

### See a teammate’s sessions

**Sessions** lists your own sessions, as it starts: **Mine** is picked at the head of
the list, beside View. Pick a teammate's name there too to list their shared
sessions beside yours, or pick **Mine** again to leave yours out and see only theirs. **All**
lists yours and every teammate's. Picking the one name that's left keeps it. The choice is
remembered on this computer, and the same person's linked computers are one name.

A teammate's session is a row like yours, under the same headings, with its emblem if it has one
and their name on a badge where another of your machines would show its name. A drawn emblem's
picture comes from their computer once and is kept here; until it's come, while they're offline
say, the row shows its emoji or none. None of theirs is ever **Needs you** or
**Your turn**: theirs waits on them, not you. Their agent at work is **Working**, and the rest
are **Idle**, saying what they wait on (*Waiting on Sam*, *Finished, for Sam to look at*). A
helper waits under its session, on its helpers chip, as yours do. Rows from a computer that's
offline are dimmed and say so, as last shared. With **All projects** selected, each row names
the project. Search matches their titles and names, repositories, branches and PR numbers.
Device, agent and label filters go by what only your own sessions have, so they leave teammates'
out. Nothing of a teammate's counts in what waits on you, the floating bar or the notch.

Choose one of their rows to open it in the session's own panel, read only: its conversation as
they share it (their prompts, with their name under each, and their agent's replies), with no
terminal and no actions. Where they share files too, its pictures show and what its agent handed over
opens in the file preview, as another of your machines' do: a copy comes here, to look at, open or
save. Otherwise a picture says it's on the session's machine. Where the box to write to its agent would be, a box
writes a **comment** for the team instead (**Enter** posts it; type **@** to tell someone). It
goes to the team's discussion of that session, never to their agent. Comments show in the
conversation where their time falls, on their side as on yours: comments on a session of yours
show in your own panel, and showing them marks them read. Without comment access the box says
the session is read only for you.

The list never loads conversation text: a session's turns are read from its computer only when
you open it. An offline team keeps the last shared activity, and the conversation can open again
once its computer reconnects. A session's discussion in **Team** (a link in a
message, or Open session on a row's) opens the session in **Sessions**, its person picked too, as a
click on it in a PR's panel does. Its header lists the PRs it worked on, as yours do.

### Check for overlapping work

**A bot that keeps watch over a project checks it against your teammates' work.** (*An
orchestrator*) Each run it reads the sessions teammates share that are new, or whose title or
branch changed, and compares them with yours. A run comes sooner when one of theirs and one of
yours, both active in the last day, name the same branch or the same issue (`#42`, `ENG-1234`,
`CVE-2026-12345`). A branch with a pull request open and a pull request's own number don't count,
since one of you is most likely reviewing the other's, nor does a file you both change. It tells
you, never your teammate: its post shows their session beside yours, a click from it in **Sessions**,
with **Message** and their name, which starts a direct message to them that names both, linked to
theirs, for you to change and send. It sees what `sessions team` lists and no more, so work a
teammate doesn't share can still be the same as yours.

**The quick panel checks as you type.** (*Suggestions in the quick panel*) When a teammate's
session, active in the last three days, may already be what you're about to start, the start says
so first and **Look at** their session is offered under it. Looking shows it in **Sessions** and
keeps what you typed. ⏎ still starts.

`codealong sessions team` lists the same shared teammate sessions across projects,
newest activity first. People and local agents can read these summaries. The command
returns JSON when piped or with `--json`. It needs a running Codealong server.

- `codealong sessions team --person Alex --online --status working` shows Alex’s current work.
- `codealong sessions team --project Shop --since 3d "checkout retry"` finds rows with
  both words anywhere in the shared title, person, project, repository, branch or PR number.
- `codealong sessions team "#42"` matches that reference in shared metadata.
  `--pr 42` matches only the PR on the checkout. Use `--limit 10` to keep the newest ten matches.

Display names can repeat. A saved result (`offline: true`) describes the last publication.
Missing or private work cannot be ruled out from these results. The command never opens
conversations or exposes team messages, membership keys or controls. Use `sessions --devices`
and `sessions find` for your own work.

### Send a teammate a session link

An agent can point a teammate to a session you already share. In **Team settings › Sharing**
on the computer with the session, tick **Send teammates links to shared sessions**, under **Your
agents can**, then **Update sharing**. This permission starts
off, including on linked computers. It allows a fixed direct message to any teammate.
Turning it off stops future sends. Messages already queued may still arrive.

For example, ask an agent in a shared session to send Alex a link to that session.
`codealong session share me --to Alex` previews the project, recipient, number of computers
and whether conversation text is available. Use a local session key in place of `me` to
point to another shared session in the same project. A full name or unique first name
works, with or without @. Only after checking the preview, repeat the command with
`--send <confirmation>` using the code it returned. A changed recipient, session or
sharing permission can invalidate the preview. It expires within ten minutes.

Each of Alex’s linked team computers receives the same message, “An agent shared this
session.” Open its link to see the session in **Sessions**, with its comments. The command reports when the
message is queued. Delivery can wait for the computers to reconnect. A link grants no
additional access. Conversation text still loads on demand if shared, and files stay local.

### Agents asking teammates about a PR

An agent can ask a teammate a question about a PR, for what a review request on GitHub doesn't
say: a decision, or a check of something they know. In **Team settings › Sharing** on the
computer the agents run on, tick **Ask teammates about a PR**, under **Your agents can**, then
**Update sharing**. It starts off, including on linked computers.
Once it's on, agents ask without asking you first, except from an account in a boundary (below). A
repository can suggest it to everyone who works on it, for each to take with one click (*Settings for
one repo, and its team's*).

`codealong team ask Alex "Is the retry limit right?" --pr 12` sends the question to each of
Alex's computers, or waits on this one until they connect. It's one question, up to 1,000
characters, about a PR in a repository the project shares, from a session that has worked only in
that project. Asking again about the same PR replaces the question. One computer's agents ask a
teammate twenty questions a day at most.

For decisions, an agent can send a card instead: up to eight questions, each with up to five answers
to pick from, one of them marked as what it recommends, and the day it needs them by.

```sh
codealong team ask Alex --pr 12 --file questions.json
```

```json
{
  "by": "2026-12-30",
  "text": "Both change what customers see.",
  "questions": [
    {
      "header": "Retry limit",
      "question": "How many times should the webhook retry?",
      "options": [
        { "label": "Three", "description": "It fails within a minute.", "recommended": true, "reply": "Please make it three." },
        { "label": "Five", "description": "A payment can wait an hour." }
      ]
    }
  ]
}
```

A session on an account in a boundary (*Boundaries*) doesn't send either by itself. The question is
held for you, on that session, and **Ask** sends it (*Letting things out*).

On Alex's side the PR waits on them, among the reviews asked of them in **PRs**, the floating bar,
the notch and the waiting window, whether or not GitHub asks for their review. The question shows
over the PR's box, named as your agent's (*Sam's agent asks*, or a bot by its name), and as a
**Question** pill in the lists. It starts no automatic review and isn't held back by one under way,
and goes to no session or bot but one they set to draft their replies. It's gone once they:

- answer on the PR, with a comment or a review from the box or on GitHub. While a question is
  open, **Comment** is the box's main button, and Approve steps back beside it. What Codealong's agent
  posts or submits for them doesn't count. Where another of their machines has reviewed the PR
  since the question, only a review of theirs does, since this one can't tell that machine's
  comments from theirs;
- choose **Done**, which puts it away on that computer without telling anyone; or
- the PR merges or closes.

A bot of theirs can draft the answer first (*A bot that drafts your replies*).

A card's questions show the way a PR's own do (*What a PR asks you*), one at a time with the answers
to pick, named as your agent's, with the day they're due. It comes before what the PR's reviewer
found. Their picks make
one reply on the PR, which answers that card and leaves whatever else the PR asks them waiting, or go
with their approval (**Approve with reply**). An approval without a word leaves a card's questions
open. What they picked also goes back to your computer, and the session or bot that asked is sent it,
question by question. **Dismiss** tells nobody.

The answer comes on the PR, so the agent that asked hears of it as it hears of any comment there
(*Nudging a PR's primary session*). A snoozed PR comes back for a question asked since. The
question is also a direct message in **Team**, which is all a computer from before this shows, and
all there is when the PR's repository isn't in a project there.

### Team todos

Choose **Team** at the top right of **Todo**. Everyone on that team, including viewers,
can add, edit, assign, finish and reopen items in one project list. From **All projects**,
filter the list by project or pick the destination beside **New team todo**. Select a row
to edit its title or description, change its status or choose an assignee. **Assign to me**
works from any of your linked computers.

Use **Everyone** in the team's todos to filter by assignee. In All projects, **Me**
covers your memberships. Codealong combines teammates across projects locally when
their verified computers overlap. Different computers without a common link appear
separately. Matching names never merge assignments.

After the creator and member sync their identities, assignments follow the person through
comment permission changes and replacement computers. Earlier assignments to their active
membership are included. While a person is absent the list shows **Needs reassignment**.
If they rejoin and prove the same identity, any tasks still assigned to them return.
Older versions and members who have yet to prove an identity use the current admission
only. A new admission or an offline role change can invalidate those assignments. Update
both computers and let them sync before replacing one.

Open team todos are grouped by assignee across the selected projects, in sections that fold as
your own todos' do. Choose the project and assignee when adding a todo, or leave it unassigned. Each project keeps its own
membership. Linked computers represent one person. On offline teams, any member can
edit the same todo offline. Independent field changes merge when computers reconnect.

Your personal todos stay separate. Publishing **Project todo titles and completion** still
shows read-only summaries under **Todo → Team → Shared personal todos**, folded until you open
it. Creating a team todo shares only what you
enter in the team list. Assignment gives no additional access to sessions, worktrees or
computers and starts no agent.

Team todos use the project's discussion history. In an offline team, members can change
them while disconnected. In a hosted team, queued edits wait for the host. Edits to
different fields merge independently. If two people edit the same field offline, all
copies settle on the same version when they sync. New members can see earlier edits.
Use a build with team todos on each computer to plan together.

### Team dashboards

*Dashboards are an experiment (*Dashboards*): each person turns them on to share or see one*

You can share a dashboard with its project's team, for everyone there to read. **Share with …’s
team…** in its menu says who they are, which of its sections they'd get and which stay with you.
Read it through first: agents write it, and may have put something in it that's only for you. From
then on the team's copy follows yours, whoever writes it, within seconds while this computer is
online. None is shared until you choose it, one at a time, and only you can: an agent that writes a
dashboard can't share it, but is told when the one it writes is shared.

Teammates find it in their own Dashboards, in the project as they call it, by its name and yours
(*Security · Sam*), marked **Read only**. They can open its links and pull requests, and start a session of
their own on an item, which quotes it as what the dashboard says. While your computer is away they
have its last copy. Their agents aren't given it.

- **What stays with you.** Live sections and custom pages, what a session on an account in a
  boundary wrote unless that boundary lists this project in `share_teams` (*Boundaries*; of headline
  numbers and feeds, the numbers and entries it added, whoever adds to them since), who wrote each
  section and where it's from, earlier versions and the lines drawn from them, its keeper, links to
  your sessions and todos, and which items are flagged, since a flag is for you.
- **Shared** on its bar says that the team has it, and a click there, or **Stop sharing with
  the team…** in its menu, stops it. Moving it to another project stops it too, and so do deleting
  it, leaving the team, and **Stop sharing** in Team settings, which stops them all. Each
  teammate's copy goes when their computer next hears from yours; what they've read, they've read.
- **Shared, behind** there says the team has it as it was, and why on hover: a shared
  dashboard can be up to 1 MB, and one computer shares up to 16 with a team.
- One in **All projects** has no team: move it to a project first.
- Your own other computers aren't sent it as the team is: **Sync dashboards with my computers**
  gives them all of yours (*Dashboards*).

A copy comes from your computer to each teammate's directly, never by way of another member, and
isn't in the team's history: someone who joins later gets it as it is then. In a team hosted by one
computer, that computer has to be online as well. Everyone needs a Codealong that knows team
dashboards; an older one shows none.

### Discuss work

- Type **@** to choose a teammate: the box lists the teammates whose names start with what
  follows, as **/** lists skills in a session's box. **↑** and **↓** choose, **Tab** completes a
  name. A unique first name or full name works regardless of capitalization. Channels, replies and session discussions
  deliver mentions to Team's Inbox, under **View › Mentions**. A direct message can only mention its recipient.
  A new mention in a team todo title or description also posts that field to **#general**.
  Assignment is separate.
- In a published session's agent prompt, naming a teammate with **@** offers **Comment for the
  team**, which posts the text as a comment on that session instead of sending it to the agent,
  and tells the people you named. Sending to the agent alone never creates a team message. The
  ordinary conversation sharing setting still applies to the prompt.

- A conversation reads as a session's does: your messages are at the right, everyone else's under
  their name, and the session or pull request one links is a line under it with its status or checks.
- Pick a channel or a person in the sidebar. **Enter** sends, **Shift+Enter**
  adds a line. Hover over a message to reply in a side panel, react or save it on this
  computer. **Threads** lists discussions with replies. The magnifying glass searches
  messages on this computer across the selected teams. **↑** and **↓** go
  through what it finds and **Enter** opens it. The global search and window controls stay in the title bar.
- The box is a session's reply box. **Link work**, at its foot, attaches a shared session, pull
  request or channel. In a session's discussion the chip beside it says what a message is: a comment,
  a suggestion, a handoff, **Looks good** or **Request changes**. A direct message to someone with
  several computers says there which one it goes to, or all of them; a reply goes to the computer
  the message came from. Opening a session or pull request keeps your message
  in place. On narrow windows, close
  the panel to return to the conversation.
- Open **Sessions** and choose a teammate to see their sessions. Under **Team settings →
  Sharing**, choose **Helpers** to share the sessions your shared sessions start, and theirs.
  Approve it on each publishing computer. New teams that share sessions
  include helpers. Existing settings are preserved. Each ancestor must be eligible and
  unarchived. Forks and sessions outside the approved project stay private.
- A PR has one view, its panel in **PRs**, and is discussed on GitHub, where everyone reviewing it
  reads it: comment from the box at the panel's foot, and read everyone's under **Reviews**. A PR
  linked in a message shows there: one PRs doesn't list is read
  from GitHub, and one GitHub won't show you says so. In a direct conversation **Follow**
  opens the public topic that teammate is viewing. Private conversations never announce
  their topic or typing.
- A session's discussion is its comments, in its own panel in **Sessions** (*See a teammate’s
  sessions*). Comments never reach its agent. Only the person running an
  agent can give it instructions or answer an approval.
- **Ask a bot in a thread.** A bot its owner lets the team ask (*Bots*, Team can ask it) is listed
  with the teammates when you type **@** in a channel, or in a direct message with its owner, while
  its computer is online. Name it in a message and it's sent the thread so far; it answers in that
  thread, under its name, as its owner's bot, naming you, so its answer shows in your **Mentions**.
  The box says which bots a message asks before it goes. A bot never answers another bot, nor a
  message in a session's discussion. Two bots of one name, on two people's computers, both
  answer.
- **Ask a bot the team shares.** One the team shares (*Bots*, Sharing a bot with your team) is listed
  for everyone, whoever is online: name it and your own copy answers in the thread, on your computer,
  which shows as **Your copy** or **Sam's copy** beside its name. While you have no copy of it the
  message isn't sent: the box says so, with **Add** beside it, and keeps what you wrote.
- Choose **Select for draft** on one or more messages. **Draft for bot** adds the selected,
  attributed feedback to a local bot's editable draft with an active session in this project.
  **Draft new session** opens New session with it. You choose whether to send. A team member never
  gets access to your shell or a way to start an agent on your Mac.
- The host can add channels. Messages, linked work and mentions in them and in session
  discussions are visible to the whole team, including people who join later. Choose a
  person's name under **Direct messages** for a private exchange. Read state is yours.

### Offline and leaving

Project connections use iroh and a separate key from your personal devices. No Devices
setup is needed. A session's owner serves conversation pages on demand while online. Pages
stay in memory. Direct messages wait on the sender's computer until the two computers are online.
The host manages invitations, comment permissions, channels and removal in both modes.

**With offline sharing off**, keep the host online for message delivery.
It orders project messages. Guests need fresh membership from the host and lose access
after a short timeout if disconnected. Live activity stays in memory and expires on disconnect.

**Keep shared work available offline** is a choice when creating a team. Everyone needs a
version that supports it. Members keep the latest activity each person shares and a copy of
channel posts and discussions. **Offline** marks saved work. You can read it and write
messages while disconnected. Members exchange missing posts directly when they meet, even
if the host is asleep. If two laptops never overlap, an always-on computer can carry updates
between them. Start the team there or invite it separately with a distinct name. Each approved
computer can read shared work, even when linked under one name. Private messages and conversation pages never
travel through another member.

Removing someone or changing permissions takes effect on each computer when it learns the
change. The host's copy of that person's public posts at the change sets the cutoff. Later
posts under the old permission disappear from shared history. Their author keeps a private
copy in the team file while still a member. Stopping publication replaces saved activity
as members reconnect. Copies already seen by others cannot be recalled.

Leaving or closing deletes your local team history. Other people keep previous messages.
When you leave an offline team, Codealong sends an empty activity update to reachable members.
It keeps only the signed withdrawal and delivery details until the host confirms removal,
retrying even after a restart. Wait for confirmation before rejoining. If you close a team, leave
this computer running until the other members reconnect and learn that access has ended.
Membership, sharing choices, saved work and messages live in `project-sharing.json` beside
the config, what teammates have asked your bots, for a week, in `team-asks.json`, and your copies
of teammates' dashboards in `team-dashboards.json`.


## Your other devices

*Settings › Devices; off until you turn it on*

When three computers are linked to one another, any of them can help the others catch up.
For example, a laptop shares a board with a desktop and sleeps. A second laptop that connects
to the desktop later can pick up that first laptop’s worktrees, session cards, PR summaries
and usage. The source signs the copy for its linked computers. An intermediary cannot add a
recipient. All three need the same compatible feed format. Phones and tablets use direct feeds.

The source still shows as away. Last seen records direct contact. Opening a conversation,
reading a tool result, searching history or taking an action still needs the source. A copy
cannot claim a review or run a schedule. Forgetting a device stops new sharing. Copies already
sent to other computers can remain available while they are disconnected.

Codealong on each of your devices shows the others' worktrees and sessions beside its own.
Everything from another device wears that device's badge, a colored square and its name (pick each
device's color in Settings › Devices); other devices' worktrees go into this device's projects by
their repos, whatever those devices call them, even where a checkout still has a renamed repo's old
name; work on a device that's away stays, faded, as it was when last seen; Devices in a view's View
menu narrow it to the ones you pick. What waits on you on a device that's connected waits here
too: its sessions are on the floating bar and in the notch, each with the device's color
after its title, in Waiting on you, and on the mark, and they sound as this Mac's do (*Sounds*);
one shown in the notch, the peek or Waiting on you says the device in its header. A device that's
away leaves them until it's back. Settings › Devices' *Show their sessions in the bar and the
notch* (`[devices] in_bar`) turns that off, for each Mac's bar to be its own. A session or a
worktree on another device can be pinned to the desktop or kept there as this Mac's are; while its
device is away, its card shows it faded, as it was when last seen. A session on another device shows its
whole conversation in its panel, read from that device as it shows. When the device goes away, what the panel
shows stays, with a line at its end that says so and when it went (*A session on a device that's
away*). You can mark it seen or snooze it
from here, and when that device lets its linked devices act on its sessions (remote control, off
by default) send it a message, ask it on the side, answer an approval or mark it done, or start a
session there (an approval only its own terminal or app can answer says where, naming the device,
rather than offering to open it here): ⌘D in the quick panel picks the Mac, and `codealong start
--device <name> --prompt …` has that Mac pick the worktree (a folder there, a path under your home
being the same path under its home, or by default its main checkout of the repo you're in), the
account and the place as `codealong start` run there would. A start there takes no todo. The command sees your other Macs' sessions as the windows do:
`codealong sessions --devices` lists them, their keys starting with `@<short>:`, and `session show`,
`transcript`, `wait`, `pending`, `label`, `snooze`, `tag` and the rest take one of those keys or its
id and ask that Mac, as the windows ask it.

**A machine's card.** Rest the pointer on a machine's name for its card: in the sidebar's Machines,
on the chip of a session's or a worktree's row in the main window and the waiting window, and among
the tools in the header of a session that's on another machine (a click opens it there and in the
sidebar too). It says how the machine is connected, and has the [heartbeat](#heartbeat)'s line and
readings for that machine: its CPUs, memory, disk and network, its model calls and tokens over the
last minute and hour, and the hour's tokens by model. The machine is asked for them every couple of
seconds while the card is up, and not otherwise. It sends the numbers, the models and which account
made each call, never which sessions or what they said. One on a build from before this shows what
it already sends, how busy it is, and says to update it there; one that's away, when it was last
seen. The quick panel, the bar and pinned cards name a machine in a tooltip instead.

**Its screen.** On a Mac, another Mac's card has **Open screen sharing**: that brings up the Screen Sharing window already open on it, or
opens one. Its card in Settings › Devices has the same button. It works while both are on your
tailnet and Screen Sharing is on there (System Settings › General › Sharing); where it's off,
Codealong says so. The first time, Screen Sharing asks you to sign in to that Mac: have it remember
the password, and the next time is one click. With several screens open, picking that Mac's among
them takes Accessibility (System Settings › Privacy & Security); without it, Screen Sharing comes
forward with the last one you used.

**Bots and helpers across machines.** A bot has one home. Settings, notes, schedules and the
session that speaks for it stay there. In the sidebar, a mark at its face's lower left says it
lives elsewhere, and its card names that machine. Open it on
either machine to read the same conversation and status, send a message or answer a question.
Writing needs remote control on the home machine. When the home machine goes away, its last
card stays visible. The bot resumes there when it comes back.

**Moving a bot.** On the machine where it runs now, click its face over its
conversation, then choose another machine under **Home machine** in Bot settings. Both computers need a build with bot moves and a
connection to one another. Turn on remote control on the destination. Save any edits to the bot
before moving it. Check the proposed account, checkout and branch, then choose **Move bot**.
To preview the same move from your own terminal on the current home, use

```sh
codealong bot move patrol --device "Mac mini" --dry-run
```

Use the bot’s slug and a machine from `codealong devices`. If needed, add `--account <name>`
(or `auto`) and `--worktree <path>` using a path the preview lists on the destination. Omit
`--dry-run` to request the move. An agent cannot request one. Changing the account resets the
model and effort to the defaults there. Codealong can match a checkout across different paths.
If the branch differs, pick the checkout yourself. Git changes, local tools, sign-ins and dashboards
stay where they are. Check the paths in prompts and shell checks before moving.

Codealong waits for the current turn and any running schedule checks. The move keeps the bot’s
id, name, settings, face, notes, conversation, open questions, queued messages and schedules,
including the history of what each watch has seen and which one-off runs finished, and every file
in the bot's folder and its schedules' folders, in their folders, a script its owner may run
staying so. Finder's `.DS_Store` files, locks and half-written files stay behind, and an empty
folder doesn't come. The preview says how many files go and how much (`2 schedules · 14 files,
3.4 MB` in `--dry-run`), names the largest once they come to most of what a move carries, and
names a link there, which a move doesn't follow, or a name another machine can't take; either stops
the move until it's put right. It warns too of a wake's shell check or message, or the standing
prompt, that names this machine's data folder: a check finds the bot's folder by
`$CODEALONG_BOT_DIR`, and a session is told where its folder is. Helpers
continue where they started and their reports follow the bot when their machines are connected.
The old session is archived on its machine. A fresh session starts on the new one from the
standing prompt and notes. A paused bot stays paused.

While the move is in progress, the old home holds new runs. If the connection drops, it retries
the same transfer, even after a restart. Keep both machines available until the bot appears on
the new one. A conflict on the receiving machine leaves the bot on its old home. A bot with
protected history inside a boundary stays there too. A transfer is limited to 24 MiB
including encoded state files, which leaves 18 MB for the files themselves. The previous home keeps the old state folders under
`moved-bots` in Codealong’s data folder. It never takes over automatically when the new home sleeps.

To stop a pending move, reopen Bot settings on the old home and choose **Cancel move**, or run
`codealong bot move patrol --cancel` there. Until the transfer starts you can cancel even if the
destination has gone offline. After that, cancellation waits for the two machines to reconnect.
If the destination has already started installing the bot, it finishes the move. You can then
move the bot back.

**Changing a bot from another machine.** Click a linked bot’s face over its
conversation and you get Bot settings, as
on its home machine, read from there. With remote control on at home, change its name, emoji,
standing prompt, account, model and effort, where it starts (one of that machine’s worktrees, or
a chat of its own) and runs, how long a session goes on, Quiet, what it may do, where its helpers
run, and whether it's paused; Save sends the change home, where its own checks run.
Its `bot:` name, its drawn picture and moving it stay on the home machine. **Archive bot…** and
**Delete bot…** in its menu, and Delete bot… in its settings, are done at home too, with remote
control on there; an archived one is seen and restored only there. **Notes** has its notes as they
are at home, to read: the file is there, so there's nothing to open here. Reopen Bot settings if it was changed since you opened it. A home machine on an older Codealong says to
update it there (under Notes, when that's all it's too old for), and still lists the schedules.

**Editing schedules from another machine.** Under a linked bot’s **Its work**, search the
schedules that wake it. With remote control on at home, open a schedule to change its timing,
message, limits or pause state there. Times use its home machine’s clock. Change shell commands
and the target bot on that machine. Reopen a schedule if someone saved a change since you opened
it.

In Bot settings on the home machine, choose where helpers run. **Helpers on this machine** is
the default. **Helpers on any available machine** lets Codealong choose for a chat or a new
worktree, of the current repo or of another named by its main checkout's path (below). You can
also pick a linked machine by name. From a terminal on
the home machine, use `codealong bot edit <slug> --helper-device auto`, `here` or the machine's
name. A bot still needs permission to start sessions.

Any session can ask for a helper on another machine. These examples run inside a session.

```sh
codealong start --helper --report --device "Mac mini" --new-worktree --prompt "Check the build"
codealong start --helper --report --device auto --chat --prompt "Compare the two proposals"
```

Replace the name with one from `codealong devices`. Both machines need a version that supports
linked helpers. Automatic placement considers connected machines with remote control enabled
and tries the best placed first, by how much room its disk has and how busy it is:

- **A new worktree** passes over a machine whose disk is almost full (20 GB free or less), however
  idle it is, since the checkout and its builds can take tens of GB. A small disk is held to the
  same GB as a big one, since a build takes as much on either. Then the calmer machine comes first
  (calm, busy, strained). Among machines as calm as each other, one with room to spare comes before
  one whose disk is getting full (50 GB or less), then the one with more free disk (past 100 GB more
  is no better), then the one whose CPUs are idle more of the time.
- **A chat** goes by how busy they are first: the calmer machine, then one whose disk isn't almost
  full, then more idle CPU time, then more free disk.

Calm, busy and strained are the word the app says for each machine, below.

The numbers only count when they differ enough to matter: by a quarter, and for idle time by ten
points too. When nothing sets them apart, it's this machine. A machine on an older Codealong may
not say how much disk it has free or how idle its CPUs are, nor does one say the second in the
first half a minute after its server starts: that counts as neither full nor empty, and as busy.

Each machine checks its own checkout, accounts, limits and available ways to run the session, and
the next is tried when it can't. A new worktree of another repo is asked for by the path of its main
checkout here (`--new-worktree --worktree ~/projects/northwind`), and any machine that has a main
checkout of the same GitHub repo can make it, wherever its own is. An existing checkout, a worktree
made from a linked one or a repo that isn't on GitHub stays here unless the command names a device.
A bot whose helpers run on a machine you picked has its new worktrees made there by the same rule.
Nothing copies uncommitted work between machines. Helpers for sessions in
a boundary stay on their machine, and their messages to another go only as you send them
(*Boundaries*). Use `--dry-run` to check a choice: it says which machine was
picked and why, such as *Picked Atlas: 93 GB of disk free, against 22 GB here.* The start itself
says the same: an agent reads the machine's name as `device` (left out when it's this one) and the
reason as `why`. Once a start goes out, a lost reply never causes a second launch on another machine.

Use the returned `@<short>:` key with `codealong session wait`, `session send` and `session done`.
The command carries the sending agent's return address. Only the parent can finish a remote
helper, and only once it has stopped working and needs nothing from you. A helper keeps
running if the parent disconnects. For `--report`, the home machine checks the helper's latest
turn when they reconnect and remembers what it reported. A bot's reports follow it to its next
session. A question for you stays on the helper.

**A session on a device that's away.** Its panel, and a bot's, goes on showing what it can:

- A conversation you've read on this Mac opens at its last page, which Codealong keeps here as you
  read it, and says that the earlier messages are on that device. One you never opened here shows
  the session's last words, and the rest as soon as the device is back. A line at the end says when
  the device went away, or that this Mac is the one that's off your tailnet or the internet, or that
  the device doesn't have this Mac linked any more, with a link to Settings › Devices for those two.
  Once it's back, the conversation reads on from there, and what comes in above doesn't move what
  you're reading.
- The reply box stays, with what you'd written in it, and takes more: it's kept as a draft until
  the device is back, and never sent by itself. Send is off till then, and so are the head's
  buttons (Seen, Done, Snooze, Archive), since the device keeps its own sessions. **Next**
  goes on, and leaves out sessions on a device that's away, as the bar and the notch do.
- The device's square in the header is hollow, with *away* after its name. A session that was at
  work says *Working when last seen*, and its time doesn't count up. Labels can't be changed.

Those last pages are in `~/Library/Application Support/Codealong/device-pages/`, one for each
conversation you've opened, for Codealong's windows alone: the `codealong` command says the device
isn't connected. A page goes when its session or bot leaves that device's list, and all of a
device's when you unlink it. A conversation a boundary keeps from agents is never kept here,
nor one on a device whose Codealong is from before it said which those are.

The images and other files you attach to a message or a start for another device go there with it,
up to 20 MB each, and its agent reads them there; the images in another device's conversations come
from it as they show. A device whose Codealong is from before 2026-12-31 takes only images, so a
message with any other file isn't sent to it, and you're told. Devices
find each other on your tailnet when Tailscale runs, and reach linked devices
anywhere through iroh; they talk directly, encrypted end to end, with no server of Codealong's in
between. You link a device once: on your tailnet, both show the same six digits, new ones each time
you ask, and you say yes on the other one; elsewhere, with a link code made on one device and
entered on the other. Linking by the digits needs a Codealong later than 0.69.0 on both: Settings ›
Devices says which of yours to update first, and a link code links an older one as it is. At most five
asks show on a device in ten minutes. As two
devices connect on your tailnet, each proves it holds its device key for that one connection. A
linked Mac that has done so goes on having to: put back on a Codealong of 0.69.0 or earlier, whose
proofs don't name the connection, it's reached through iroh alone until you unlink it and link it
again (devices.log says so). A device
is reached while Codealong runs there, its windows open or closed (closing the main window only
hides it); once it quits, or the Mac sleeps, it shows as it was when last seen. Each connection to
a linked device that closes is written to `~/Library/Logs/Codealong/devices.log` (on Linux,
`~/.local/state/codealong/devices.log`) with how long it was open and why: nothing came from the
other device for 80 seconds, it closed the connection (its own devices.log says why), or this
device let it go for falling behind or asking too much at once. Open at login, in Settings ›
General, has it running again after a restart without your opening it. Each
session goes out with its place among its Mac's pins, so the iPhone app lists a Mac's pinned
sessions first, in that Mac's order, and pins or unpins one there, remote control or not.

The iPhone app isn't on the App Store yet: you build it with Xcode and install it on your phone, as
[its README](https://github.com/codealong/codealong-ios) says. Get the iPhone app, on the card for
linking a phone in Settings › Devices (on a Mac), opens the quick panel on a chat of its own with a
prompt that has an agent do it with you: find or clone the app's repo (into a folder Codealong scans),
install what it needs, walk you through what only you can do on the phone and in Xcode, run its
install script, have you trust the developer on the phone once the app is on it, and link the phone
with this Mac by a link code. With a free Apple developer team
the app runs for a week before it needs installing again, which the same button does.

The iPhone app's *Todos* page asks each connected Mac for its open or completed todos.
Archived todos stay on their Mac. A linked phone or tablet can read the list and open linked
sessions. With remote control on there, it can also create a todo, edit its title, description
or project, change its status, mark it done or reopen it. The Mac keeps the list. If a todo
changed there while you edited it, refresh and open it again.

The iPhone app has a Mac's bots too (see *Bots*), from Codealong 0.48 or later there (a build from
2026-12-10 or later). Their faces lead By project and Recent, as Bots leads the Mac's
Sessions, and of those bots only the active ones' sessions are listed in rows under them. A tap on a
face opens the bot's page: its conversation, read from its Mac, what it said along a turn of yours
folded into a line as on the Mac (from a Mac of 0.58 or later); its open asks, each answered
question by question, as the Mac's tray answers them, or dismissed, which closes it with a quiet
note to the bot, one that offers to archive idle sessions with a check for each and a button that
archives the ones you leave checked, and one that merges a PR with that merge's own button; a box that writes to it as you; and a menu that starts it afresh (Wake now while it
has no session), pauses or resumes it, and opens its earlier sessions. Its oldest open
ask also shows over the box of the session it keeps going, answered there as on its page. Reading a
bot is any linked phone's; writing to it, answering or dismissing its asks, pausing it and starting
it afresh act on its Mac as you, so they need remote control on there. Another linked Mac can also
open the bot to read its conversation, send messages, answer or dismiss its asks, and change its
settings and wake schedules (pausing or resuming them too) with remote control on at home, while
starting a bot afresh stays on its home Mac or your phone.

The iPhone app has a session's terminals too, those of Codealong's own on its Mac (the drawer under
its box, and the tab a command of yours runs in), from a build of Codealong there from 2026-12-13
or later; an older one says to update it. When a command the session ran waits for you to type
something, its note over the box is a card with the last lines of that terminal's screen, a row of
keys (Return, Space, q, y, n, Esc, Ctrl-C, the arrows) and Type into its terminal. That card, or
Terminal in the session's menu, opens a sheet with each of the session's terminals as a tab, drawn
live in color at the Mac's size (drag sideways for the rest, or pinch), with the phone's keyboard
and a bar of the keys it lacks (Esc, Tab, Ctrl, the arrows), paste, a new shell in the session's
folder, and Fit to this phone, which gives the terminal the phone's size until the sheet closes.
Its screen is sent to the phone only while the phone shows it, as what changed, at most ten times
a second. Watching is any linked phone's; typing, pasting, a new shell and sizing one act on its
Mac as you, so they need remote control on there, and each is written to that Mac's devices.log
(not what was typed). No `codealong` command types into a session's terminal: only you, there,
from your phone, or from another Mac's windows (*Terminals under a session*). A command in a tab
of Ghostty or Terminal can't be read or typed into from the phone, and is answered there.

Each machine names its own projects, and another machine's worktrees go into this one's by their
repos. To have the same work be the same project on both, under the same name, Sync projects on a
linked machine's card opens the quick panel on a chat of its own with a prompt that lists that
machine's projects as it names them, with their repos: the agent compares them with this machine's
`[[projects]]` and its checkouts, says what it would add, move or clone, and changes config.toml
(and clones repos into a folder Codealong searches) only as you say. It keeps what's only here, and
asks before renaming or removing a project. Sync projects on the other machine does the same the
other way. The button waits until that machine has sent its worktrees.

One of your machines runs what they share rather than all of them: reviewing a pull request that
asks for your review (see *Automatic reviews*) or one your sessions opened (see *Reviews of your own
pull requests*), and a schedule that runs on one of them, after the
machine it prefers (see *Schedules*). Settings › Devices says where this
machine stands for those: a first choice, a backup that runs them when no first choice can (asleep,
closed, off or strained), or never, which never runs shared reviews or schedules locally while still
letting your other machines review the pull requests its sessions open. Machines that aren't
strained come before ones that are, and machines with the same setting prefer a calmer one before
falling back to their agreed order. Each linked machine's card says where it stands.

Each machine reads how busy it is every half a minute, from the share of their time its CPUs sat
idle over the last five minutes and from how short of memory it is (macOS's memory pressure; on
Linux and Windows, how much is free), and tells your other machines in a word: calm (CPUs to
spare), busy (its CPUs idle 25% of the time or less, or memory getting short) or strained (idle 10%
or less, or memory critical), with a little slack between the levels so a machine near a line doesn't
change at each reading. It doesn't go by the load average, which can be high on a machine with CPUs
to spare: threads that wait on the disk or run only in the background count in it. For the first
half a minute after its server starts, with no idle time to go by yet, it does (busy from one thread
for each CPU, strained from four), and a Windows machine, which keeps no load average, goes by its
memory alone. The
quick panel's machine menu (⌘D) says each machine's word, this one's too, with its numbers on
hover, and so does each linked machine's card in Settings › Devices while it's connected. With it
goes how much room the disk your home is on has: getting full once what's free is under 10% of it
or 50 GB, whichever is less, and almost full under 5% or 20 GB, coming back a level once a quarter
more is free. A full disk doesn't slow a machine, so it isn't part of the word, which is how
quickly something started there gets going. It stops what writes there instead. The dot at the end
of the [heartbeat](#heartbeat) shows the highest warning from CPUs, memory or disk. Hover over it
or Tab to it for a bar for each reading, and [what uses the CPU](#what-uses-the-cpu). Hover over a bar for the numbers in plain words. Open
*More details* to see how busy each of your other machines is (its own card has its readings) and the quick panel's key for a
calm one when there is one. When the machine a start goes to is strained
and another that's calm has a checkout of the same GitHub repo (whatever each calls it, a renamed
repo too; a folder with no GitHub repo by its project and name), or for a general chat any calm
machine, the quick panel says so above its menus, and ⇧⌘D, or the note's button, switches the
start to that machine's checkout (its main one when it has one); ⏎ then starts it. It never
switches by itself: the worktree you picked, its changes and its terminal are on the machine you
picked. A machine whose remote control is off isn't offered, nor a busy one, which would only trade
one wait for another, nor anything while the prompt starts with a skill's `/name`, which another
machine would take as words. A machine just reconnected says its load once its first feed has come. `codealong devices` says each machine's
load and disk, this one's on its first line, and `--json` has the numbers, for an agent choosing
where to start a helper. Machines on builds before this don't say theirs, and machines on builds
from before the disk was read say nothing of it.

## For agents

The `codealong` command and a skill that tells an agent when to use it. `codealong whoami` says
which session runs it (found by its processes, for a session Codealong runs by the ID its harness
gives the commands it runs, and for the Codex app and OpenCode by the session's own record of the
command), the other agents running in its worktree, its open todos (the worktree's too, when no
other agent runs there), and where the rest of its project is: the main checkout of each of the
project's other repos, and its folders (a session starting in Claude Code is told these as it
starts, the eight last worked in by name); a worktree's agents are the sessions running in it,
not every session that ever worked there, nor an app's unrelated chats in its chats folder or a
headless run; `codealong todo
add|start|done|update|move|wait|ready|link` work the todo list, dependencies, waits and order
included (`todo list --ready` is what can start now, `--waiting` what's under Waiting), and starting
or finishing a todo links the session that ran the command, unless `--no-link` says it closes a
todo for you that other sessions worked on; `codealong sessions [find <words>]` (with `--devices`, your
other Macs' too), `session show`, `worktrees` and `accounts --usage` answer what else is running, what it did, where
it lives, and which account has room; `accounts --devices` lists the accounts your other Macs have
and how each stands there; `accounts --groups` lists the routing groups (strategy,
members, which boundary they sit in if any, the projects whose Auto starts on it, what it would pick now and
which members are at a limit), and `accounts --boundaries` lists the configured boundaries (accounts, commercial-plan requirement, decision model, emblems policy, and qualification); `session send --fyi` sends news that needs no reply, and `session
handoff` moves a session to another account or agent (see *Move to another account or agent*); `codealong session open` brings the main window up on a
session's conversation; `codealong session transcript` reads a session's conversation whatever its
harness, `codealong sessions --waiting` lists what waits on you, and `codealong session suggest`
puts replies above a session's box for you to send with a click; `codealong session
stop|rename|fork` do what a session's menu does; `codealong terminal run` asks you to run a command
in your terminal and hands back what it printed (see *Commands in your terminal*), and `terminal
read|wait|stop|list` read, wait on, interrupt and list those runs; and
`session pending` and `session answer … deny` what its panel does, except letting a call through or
answering its questions, which is its user's to do, and which the server takes from Codealong's own
windows alone (here, on your other devices and your phone; `codealong --snapshot --answer`, a tool
for testing Codealong, answers as a linked device does); `codealong session done` is Mark as done for
what's the agent's own: its own session (`me`), which closes, is marked seen, and moves to Done once
its turn finishes cleanly (staying open in Your turn with why if there is follow-up work, an error,
or something didn't close cleanly; `--keep-unread` closes its terminal while leaving its last reply
unread in Your turn),
and a session it started, never one working or waiting on you, while the main
window says which session did it, with an Undo; `codealong session archive <key>...` archives
one or more idle or stopped sessions on this machine (or brings them back with `--unarchive`) as
Archive does, closing each one's terminal or stopping its job and removing the worktree made for
it unless something in it would be lost, never touching working, waiting, or unread sessions,
with one Undo in the main window for the whole batch; `codealong start --todo <id>` starts a session the
way New session does (`--todo` again for several todos in one session), `codealong start --in
<target> --prompt …` hands a prompt in an existing local worktree or folder off to the app
configured under `[apps.session_target]` from your own terminal (user-only, waiting on that app's
confirmation dialog, with no Codealong session key returned), and `codealong start
--helper --prompt …` a helper of the session running it (see *Helpers*), whose reply `codealong
session wait <key>` waits for, or which `--report` has Codealong tell the session of, and `codealong
start --device <name> --prompt …` one on another of your Macs (see *Your other devices*); `codealong
board add|remove|show|move|arrange|new` put work on your boards and lay them out (see *Boards*);
`codealong config
show|check` prints the settings and checks an edited config.toml. Answers come from Codealong's server
over a socket and todo changes go through its engine; a command starts the server when it isn't
running, and where it can't, reads the files (sessions then show without git or PRs). For the few
seconds after the server starts, while it's
still reading its sessions and worktrees, a command that names one waits for it (half a minute at
most) and, if it's still reading then, says so and to try again: "There's no session" means the key
names none once the list is whole. Output is JSON when piped, tables in a terminal.
Settings › Agents installs the command (a symlink on PATH), the Codealong plugin in every Claude
Code account (the skill, the command for its Bash tool, and the hooks that let you answer its
permission prompts and questions from Codealong and that turn down a `pkill` that would end
everything), and the skill in every other account's skills
folder (`~/.codex/skills`, `~/.config/opencode/skills`, `~/.gemini/config/skills`,
`~/.cursor/skills`), with a hook in a Codex account's `hooks.json` that hands Codealong its
approvals as Codex asks them (trusted for you as Codex's own review of a new hook would, so no
terminal stops to ask; one Codex won't trust is taken out again), and keeps them
current; `codealong install` does the same from a terminal. Settings › Agents is where each
account's plugin or skill shows. `codealong` alone opens the app as the Dock does: macOS opens a
new copy, which takes over from the one running, with the environment it gives an app rather than
the terminal's, so nothing the app starts carries an agent's session with it. On Linux and Windows
one started from an agent's shell, or in tmux, starts again on its own, without what that shell gave
it, and leaves the shell free.

### A `pkill` that would end everything

On macOS, `pkill` reads no options after its first pattern: in `pkill -f "dist/main.js" -u $USER -n`,
which Linux takes as it's meant, `-u`, your name and `-n` are patterns too, and with `-f` they match
nearly every process on the Mac. An agent stopping its own test server that way ends the other agents'
sessions and your apps with it. So in a Claude Code account with the Codealong plugin, a command with
such a `pkill` doesn't run, whatever the session's permission mode, and the agent is told why and what
to write instead: the options first (`pkill -u "$USER" -f "<pattern>"`), tried with `pgrep` before, or
the process's own pid.

Nothing else is held back. A `pkill` with its options first runs, and so does a command that only
mentions one (a `grep`, a commit message, a file being written) or that runs it on another machine
(`ssh`, `docker exec`). It's found inside a longer command too: after `&&` or `;`, in `$(…)` or
`bash -c "…"`, behind `sudo`; in a script handed to a shell as a here-document it isn't. Where Codealong can't tell, or doesn't answer, the command runs. It's
macOS's `pkill` alone, so on Linux and Windows nothing is held back. A session has it from its next
start after Codealong updates the plugin, or, in a terminal, from `/reload-plugins`. Other agents
(Codex, OpenCode, Antigravity, Cursor) aren't checked.

### An orchestrator

An orchestrator is a bot (*Bots*) that keeps watch over your sessions for you: one for a project,
and one for All projects, which takes every project without a bot keeping watch of its own and the
sessions in none. Any bot can: Keeps watch over, in its settings, picks nothing, All projects or a
project of yours, and saved, that watch's schedule wakes the bot (listed in Schedules, with its
runs, as Watch over Northwind, and in the bot's Its work, under Woken by). One bot keeps watch over a
project, and a bot over one thing: a project another bot keeps watch over says which, and picking it
takes the watch over from that bot, its runs and what it has seen going on with it. Picked for a
new bot whose standing prompt you haven't written yet, it's filled in as an orchestrator: Northwind
orchestrator (`bot:northwind-orchestrator`), or Orchestrator (`bot:orchestrator`) for All projects,
with a compass for its face, the prompt that has it run a tick of the skill's
`references/orchestrate.md`, its sessions among Codealong's chats, out of sight, compacted as they
fill (with its notes kept between sessions, a new one taking over from them past 300k tokens of
context as for any bot; starting afresh periodically is optional), and leave only to read, tag and suggest. `codealong orchestrator start [project]` makes
that one from a terminal or an agent (`--bot` has a bot of yours keep watch instead), and `codealong
bot edit <bot> --watch <project>` (`all` for All projects, `""` for nothing) sets it from the bot's
side. Nothing keeps watch until you have a bot do it.

Its bot keeps one session going, as any bot does, the new session going on from the notes the
last one kept in the bot's folder; other sessions and your schedules can write to it by its name.
An orchestrator from before they were bots, which kept a session of its own, became one as
Codealong started: its bot took over its session, its earlier ones and its notes, and its account
and what it may do. Its watch wakes it only when
something it keeps watch over needs a look: a session that starts to wait on you (a call to allow,
a question, an error; not another bot's question, which that bot asks you itself), a non-bot session
that has sat idle or stopped for 12 hours (once per idle stretch), a PR its sessions worked on, or of yours, approved, sent back or failing its
checks while no session of its own is told of it (its nudge), and two agents working in one linked
worktree at once, and a teammate's shared session that names the same branch or issue as one of
yours (*Check for overlapping work*). A finished turn, or a PR opened or merged, isn't a run of its own: Codealong
shows those already, and its next run reads them. It runs at most once every 15 minutes, what
comes meanwhile waiting for that run, which takes it all at once; two agents in one worktree don't
wait. Nothing runs while nothing changes, so an orchestrator spends no usage in a quiet hour, and
several cost no more than what happens in their projects. A run that comes while its session is at
work waits for its turn to end, several in one message.

Each run it reads what changed (`codealong changes`, kept to what it keeps watch over), tags what
waits on you and suggests replies (*Suggested replies*), moves what can't wait to the top, reviews
sessions that have sat idle for 12 hours (offering a one-click archive ask card for finished ones
and clickable links with suggested next replies for ones still waiting on work, keeping them in
Idle), and points out agents getting in each other's way: two sessions in one worktree, two on one task, a
teammate's session on the work of one of yours, PRs touching the same code, a production change
planned while a deploy runs. A project's sessions are
its own orchestrator's while that one is on, else All projects', so two never read the same session.
What it does is the codealong skill's `references/orchestrate.md`.

A project's orchestrator is called `<Project> orchestrator` (for example `Northwind orchestrator`)
in Sessions, Schedules, Archived and `codealong schedule`, while the All-projects orchestrator is
called `Orchestrator`; a name you give it yourself stays for that session. Which
project it keeps watch over is also in the tooltip of its face over its session, in its place in the quick panel and
in Send to's suggestion, and, where several are listed, on its row's chip, where Elsewhere's chats
would be; the quick panel's search finds it by the project's name. Its session leads
the Sessions of what it keeps watch over, above the pinned ones, under Bots, with your other bots: under a project, that project's; under All projects, every one that
runs. It's quiet:
as a bot, what you read of it is its conversation, where each run is a turn you didn't start,
folded into a line with the others in a row; it speaks to you only by `bot say`, for what you don't
see already (agents in each other's way, a decision across sessions, what a stream of work comes
to), and keeps its status line (`bot status`) as its row's headline. What other sessions want of you
waits on you on its own, so nothing it says makes it wait on you (Jev doesn't read it); it waits on
you only for a question it asks (`bot ask`), or what its harness holds it on, a call to allow. An
older run that ended with a dash, as it was once asked to, says Nothing new on its row. Its face over its session says so (its tooltip: what it keeps watch over, and when it
last looked, or paused), a click away from its bot's settings, whose Its work has its watch. Its menu has Look now, Start afresh (its session is marked
done, and a new one takes over now from its notes), Edit bot… and Stop keeping watch, which
removes its watch, as Keeps watch over no project in its settings does; what it kept watch over
goes to All projects' meanwhile, and the bot keeps its session, its notes and its other schedules.
Pausing its bot's schedules pauses its watch too. It's marked done or archived as a bot's session
is, its next look starting another from its notes. It has no Pin or Snooze: it leads the list and
is quiet already. `codealong orchestrator list|look|fresh` do the same from a terminal, and
`orchestrator stop` pauses its watch. (One of another Mac's build from before, which keeps its
session itself, has Turn off orchestrator in Mark as done's place, with its key, ⇧⌘E, which marks
its session done too.)

It never messages or starts a session for you unless its bot may (May message sessions and May
start sessions in its settings, or `--may-send`, `--may-start`), as for any bot: Codealong turns down what it asks for
until then, and a merge asked of Codealong, a PR review or approval, or removing a worktree always,
whoever told it to (an agent's own `gh` it can't see: *Bots* says when a bot may merge).
Its messages resume a stopped session, or reach one that skips permission prompts without asking you,
only as any agent's do, unless you let it wake sessions (May wake sessions in its bot's settings, *Bots*).
Where Codealong itself gets in its way (a command that misleads, output it has to filter, a session
shown in the wrong state), it notes it and suggests the fix once; with your go-ahead and leave to
start sessions, it starts one for it where Improve Codealong would. What runs on a loop besides
watching sessions (ending old sessions' processes, removing finished worktrees, triaging your email,
watching deploys) is a schedule of your own (*Schedules*), which an orchestrator can make for you
when you ask; what those start or find comes to it like any other session.

Its two commands are for any agent. `codealong changes` says what changed since the cursor an
earlier run printed: sessions that started, began or ended a turn, wait on you or stopped, each with
what began its latest turn and its reply (your latest prompt, or a message another session or
Codealong sent after it, marked as theirs), a turn that ran wholly between two runs with no prompt
of yours among them, told by its status beginning again with something done since; PRs opened, out of draft, approved, sent back, merged or closed; todos
added, started, done or set waiting; worktrees a second agent started working in (not an app's
chats, listed together only for having no folder of yours); teammates' shared sessions that are new
or turned to other work, saying which session of yours names the same branch or issue; pairs of sessions messaging each other
back and forth (each pair once, and again when they've sent more); and how many headless runs
(*Headless runs*) changed in each folder, rather than a line each. With them comes every session that waits on
you now, whether each has suggestions or a tag, and why Codealong took away ones it had, plus
non-bot sessions that have sat idle or stopped for 12 hours (`idle`). It tells
by difference from what that run saw,
kept for a week in `changes.json`, so a busy app or GitHub not answering never makes a session or a
PR look new, nor a todo look removed while the app starts: what it couldn't read it says, and tells
once it can. `--cursor-file` keeps the cursor in a file, so a tick is one command. `codealong hygiene` lists
what's left running of old sessions, with the Mac's load, memory and swap: the agent process of a
session quiet for a day (not one working or waiting on you, unless it's archived), older copies of
a background job's attach client, a harness's background processes whose parent has gone, dev
servers and watchers in a linked worktree no session has been active in for a day, never in a main
checkout, and what an archived session left running on its own: a script or program in that session's
own scratch folder (a background job's folder, or Claude Code's scratchpad, deleted since or not),
whose parent has gone and whose environment names that session, once the session has been quiet for a
day. That last kind leaves out whatever it can't be sure of or someone may still be using: what a
session that isn't archived or done left, a program listening on a port, an app, and, on macOS, a script that
the system's own `zsh` or `bash` runs, whose environment macOS keeps to itself. A quiet session that scheduled a wakeup of its own (in Claude Code a `/loop`'s next tick,
or a check asked for in two days) keeps its process until then, since only that process would fire
it; `hygiene` lists it as kept, with when it wakes. `--kill` ends them with their child processes, each checked again first and logged, a
background job stopped the way Close stops it; it judges nothing when the app doesn't answer.

### Bots

A bot is an agent Codealong keeps going for you under a name of its own: `bot:security`, called
Security obligations, say. You give it a standing prompt (who it is, what it looks after and how),
where its sessions start, on what account, and what it may do; Codealong keeps one session of it
going at a time, gives it a folder for notes it keeps between its sessions, and takes to it what's
sent to it: by the schedules that wake it, by you, by other sessions and by the helpers it starts.
`codealong bot add <name> --prompt …` makes one in the worktree you're in (`--worktree`, `--chat`),
with the times that wake it when it's given them (`--at "weekdays 9:00" --each-run "<what each run
wants of it>"`, and `--run-now` for a first run), all of it or none, as New bot's page does;
`bot edit` changes it, and `bot list|show|notes|pause|resume|fresh|send|attach|remove` do the rest.
So rather than use New bot, you can start a session and ask it for the bot you want, as New
bot's page says: it makes one with these.

**New bot** asks what it should take care of. Say it in your own words, as you'd ask someone to do
it, or start from a job: Morning brief, Inbox triage, My pull requests, Watch a page, Weekly report,
or Keep watch, which makes an orchestrator (*An orchestrator*) and is offered while no bot keeps
watch over All projects. A job fills in its name, its face, its instructions and when it runs, and
you change what you like. With words of your own in the box the jobs wait until you clear it.

**Fill in the rest**, under words of your own, has an account of yours work the rest out from them: a
name, a face, instructions, when it runs, the project it's for and the connectors it needs. It
usually takes five to fifteen seconds and a little of that account's usage. Nothing is made of it: it all
goes on the page, yours to change, and **Back to your words** has the page as you left it. What you
set yourself first (a name, its times, where it works, its account) stays. Where a wrong guess would
make it the wrong job, it asks a question or two, which you can skip (something only you know, such
as a link, the bot asks for on its first run): it's written as if you'd picked
what it recommends, and **Use my answers** has it worked out again. If that can't be done, or you
stop it, the page stays as it was, with your answers there to use again. A Claude Code or Codex
account does it, one the bot could start on or, for a bot in a boundary (or on Auto, where Auto's
group is all in one), another of the boundary's; with neither it isn't offered. It has your words,
your projects' names and your connectors' names to go by, and no tools.

- **Runs** is every weekday, day, week, month or hour, other times you write as a schedule's, or only
  when you write to it. The page says when it runs next.
- **Do a first run now** has it start on its job as soon as it's made, so you see how it goes and can
  answer what it asks. It's ticked for a bot that runs by itself.
- **Where** is a worktree, or a chat of its own, whose folder all its sessions share, so what
  you've let it do from then on (*don't ask again*) holds for its next session too.
- **Uses** shows the connectors its job needs (Inbox triage needs your mail). The bot goes on an
  account that has them, unless you picked one, and the page says so where none has. Where Auto keeps
  to a boundary (its group there is named for one, or all in one: *Boundaries*), the page never takes
  the bot out of it: with none inside that has them it stays on Auto, and the page says which account
  outside does, for you to pick.
- **All settings** has everything else a bot's settings do. It stays open or put away as you left it,
  for every bot.

**Make bot** makes it with the schedule that wakes it, named after it, all at once, and shows its
conversation. A time that can't be read makes nothing and says why. It may do what its account's
permissions let any session do, without asking you first about more than they say.

A session of yours can become a bot too, when what it's on has grown into something that goes on: an
epic it should see through, say. Drag it onto the **Bots** heading in Sessions or onto **New bot** in
the sidebar, or pick **Make it a bot…** in its menu. New bot's page opens filled in from it: its
name, its account, a standing prompt that has it run the work, and the repo's main checkout, which
outlives the branch it's on, for the sessions after it. Nothing changes until you press **Make bot**.
The session then goes on as the bot's first, with its conversation, where it is: Codealong tells it
that it's a bot now and how one works, and has it write what it knows into its notes, which the next
session goes on from, before any other takes over. The bot's own conversation begins there; what was
said before is in the session. Dragged onto a bot instead, it goes under that bot as its helper. A
helper, a pull request's reviewer, a headless run, an archived session, a session a schedule keeps
going, one that runs in another app, or one on another machine can't become a bot, and no agent can make a bot of a session of yours.

A bot's folder (`bots/<id>/` in Codealong's data folder, which `bot notes` and `bot show` name) is
its home for whatever it keeps between sessions: its notes (`notes.md`), and runbooks, a state file
for each of its duties, the scripts it runs, reports and scratch, in folders of their own if it
likes. Each of its sessions is told where it is, and the schedules that wake it have their shell
checks told it as `CODEALONG_BOT_DIR`, so neither needs a path of this machine's. What's there moves
with it to another machine (*Moving a bot*), so keep the bot's files there rather than in a folder
beside it. `conversation.jsonl`, `status.json`, `queued.json`, `crossing.json`, `merging.json` and
`team-memory.md` there are Codealong's: the bot leaves them be.

The bot is what lasts; its session doesn't. The first message to it starts one, the rest go to it
(while it's at work, or waits on you for something its harness holds, once its turn ends or that's
answered, as a schedule's runs do; several in one message, or going on with it out of sight when
it stopped). That session goes on, its harness compacting its conversation as it fills: once a
Claude Code session of a bot's has been compacted, it's handed again what it was told as it started
(its standing prompt, what it is, where its notes are), which the summary may have cut short. Once
its context has grown past 300k tokens (as its harness counts its latest call: for Claude Code the
input, cache-read and cache-write tokens of its last reply, the figure its context meter shows),
has gone on as long as the bot is set to let it (How long a session of it goes on, or
`--fresh-after`; none for a new bot), is started afresh (`bot fresh`), or is marked done, the next
message starts another. The cap is the same for every bot, orchestrators included, and keeps a bot
on a model with a million-token window from paying for all of it on every quiet check; a session
whose harness doesn't say how full it is, or that compacts before it gets there, goes on as before.
Whatever that next message is, a schedule's run, a helper's report or what you write in its box
(sending it, or resuming it stopped), it goes to the bot, and the new session takes it; what you
write into a turn still going on goes into that turn. The bot's conversation says when a session took over for that reason (Session 5 took over: session
4 had grown past 300k tokens of context), and its list of earlier sessions says it grew past the
context cap. A new session starts from the standing prompt, then is told what it is
(a bot's session that a later one takes over from), where its notes are (`bots/<id>/notes.md`, to
read first and keep up to date) and that the folder they're in is the place for the rest of what it
keeps, which moves with it, but for Codealong's own files there, that what it hands off goes to helpers (`codealong start --helper
--report`) unless you'll take it up or steer it yourself, when it starts a session of yours and says so,
the session before it and where that one's conversation is, the helpers still at work for it, and
the work it has from other bots or waits for from them (*Work one bot hands another*),
then what was sent to it (with nothing sent, to go on from its notes).
One at work or waiting on you isn't taken over from until its turn has ended, however long it has
gone on (an orchestrator's and a thread schedule's sessions likewise); what comes meanwhile waits
for it. One grown past the cap waits only for its turn, not for your answer to what it asked you,
which stays open in its conversation for the next. The one a
new session takes over from is marked done once the new one has shown, and the bot keeps the list of
its earlier sessions, numbered, with why each was taken over from (`bot show`).

A schedule wakes a bot with `--to-bot <bot>` (or "Wakes a bot" in its dialog): its prompt goes to the
bot's session as what that schedule wants of it now, with Codealong's line saying which schedule it's
from, and the standing prompt, notes, folder and account stay the bot's, so a bot can have any number
of them (weekdays at 9, a watch for new advisories, the first of each month). Such a schedule runs on
the machine the bot is on. A session of a bot's that adds a follow-up for itself (`schedule add --to
me`) has it wake the bot, so it reaches whichever session the bot keeps going then;
`session send bot:<slug>` (or `bot send`) writes to it from anywhere, and what's sent to one of its
earlier sessions, or to its last once that's marked done, goes to the bot instead, what you write in
that session's box too (sending it, or resuming it stopped): the session stays done, out of your
sessions, and only what you write into a turn it's still taking goes into that turn. A helper a session of the bot's started (`codealong start
--helper --report`) works for the bot: once another session takes over, it's listed under that one
and reports to it, and while the bot has none, its report goes to the bot, which starts one. You can
also put an existing local session under a bot as its helper — from the session's menu (*Put under
bot*), by dragging its row onto the bot in the sidebar or its row in Sessions, or from your own terminal with
`codealong bot attach <bot> <session> [--note "…"] [--no-wake] [--allow-boundary]` (user-only; agents can't adopt
your sessions). The session keeps its original lineage, follows the bot across session rotations
and even before the bot starts its first session, respects boundaries (staying inside by default
so the bot asks before reading it, with an explicit override option — or `--allow-boundary` — to let
that bot read a non-sensitive session across its boundary), and by default wakes
the bot with a handoff message (plus your optional note); *Make it my own* (or deleting the bot)
releases it back to your own sessions and revokes any boundary override for it. Pausing
a bot (**Pause bot** in its menu, or `bot pause`) leaves only you to wake it: what you write to it, an
answer to what it asked you, and Run now. The schedules that wake it are skipped, and what anyone
else sends it waits for it to be resumed (**Resume bot**, `bot resume`), when it gets all of it at
once: its helpers' reports, another session's or bot's message, and Codealong's own, a PR's news
among them. Whoever sent it is told so. Its row says Paused, and its header how many messages wait;
helpers' reports, held until then, aren't counted. A turn it's in when you pause it goes on, as does
what was already waiting for that turn to end, and a turn that was cut off is still carried on. What
its harness does inside its session isn't Codealong's to hold: a background command it left running
still wakes it as it ends. Archiving it is for one you're done with: it's hidden, and turns down what
you send it too. Removing one (`bot remove`) is turned down while a schedule wakes it, naming the schedule to
remove or point elsewhere first, unless you say to remove those with it (`--with-schedules`); once
removed, its session is marked done once its turn is over (closed where Codealong can close it,
marked seen and archived, as Mark as done does), so it doesn't stay behind among yours looking like
the bot's, and its notes stay in its folder. In the app, Delete
bot… (in its row's menu, and at the foot of its settings) asks first, naming the schedules that go
with it, its watch among them.

In the app, the sidebar lists the bots under **Bots**, whichever view shows: under a project, the
ones whose sessions start in it, and one whose session keeps watch over it from another; under All
projects, every one. Each says at its end where its bot stands, the most urgent of it and its
helpers: needs you when it or a helper asks you something, your turn, listening (whether or not a
turn runs) or working, and nothing while it's idle or has no session. A click on one shows the bot
in Sessions, its conversation in the panel; a right-click has its row's menu; resting on it shows a
card of where it stands, what it last said and its helpers; dragged out of the window, as a bot's
row can be, it pins the bot to the desktop (*Pin to desktop*). **New bot**, below the last, makes a
bot. On the folded sidebar, the bots are their faces, with where each stands at the corner, over a +.

In Sessions the bots lead the list, with the orchestrators, under a **Bots** heading. Only the
active ones are listed: a bot stays while it needs you, waits on your turn, listens or works, and
while the panel shows it. **Show N idle** at the heading's right end lists the idle ones too (its
tooltip names them), as Pinned's Show N snoozed does, and **Hide idle** puts them away again; your
choice is kept as your bots' order is. While a search is on, every bot is listed, so a helper it
finds under an idle bot shows. The bots go by name until you drag one above or below another, by its row in
the sidebar or in Sessions (or move its row with ⌃⌘↑ ⌃⌘↓), then in your order, which the window keeps, a
new bot going after the rest. A bot's row is its session's, saying what it's
doing and where it works, listing under it only the helpers that want you (asking you something —
kept there, not in Needs you, though Next and the count of what waits still take it — stopped with
an error, or with a turn for you to read; busy helpers ride on the bot's helpers chip, and a
double-click on the chip lists them all; the one you have open stays listed while it works, so a
reply doesn't take its row and the panel away, until you pick another) and,
with Started sessions set to Under their session, the sessions it started as yours (`codealong
start` without `--helper`), whatever they wait on, as under a pinned session (listed on their own,
each wears a "Started by" chip with the bot's face, double-click to open the bot); a bot with no session has a row of its own all the same, its glyph a dashed ring,
saying what wakes it next. New bot makes one, and Bot settings changes one (its face,
its name and what it's named by, where its sessions start and on what, where they run (out of
sight, as a helper's, unless you pick a place; `--in`; a new session of it starts out of sight when
none of the accounts it starts on can start there, the place kept for later, and a start fails,
saying so, where it can't start out of sight either), its standing prompt, how long a session of
it goes on, what it keeps watch over as an orchestrator (*An orchestrator*; `--watch`), whether its
own turns are Quiet, Normal, as a new bot's are, or Loud (below; `--quiet`, `--loud`), and what it may
do). Its face is what its sessions and their helpers show beside their titles, in place of emblems of their own, and the tile beside its name in
its settings, which opens a picker. An emoji: the decision model picks one for its name once you've
named it (one its account's boundary and its folder's project let read it), and the picker shows
the others it ranked side by side, with yours first, to take one of (↻ there asks again, for its name
and standing prompt as they are now), and a field for one you type; one you take or type a new name
leaves alone. Or a picture (Picture in the picker, offered where an account draws: Codex, or
Antigravity on a Mac), which the account that draws session emblems (Settings › Appearance) draws from
its name and standing prompt as a robot of some shape, in the style emblems are drawn in, whatever
kind of emblem your sessions get. Draw (Draw another, once it has one) draws it there and then, in a
minute or so, from what you write beside it too if you do ("a red shield with eyes"), as often as
you like: the pictures drawn line up with the one it had, to pick one, and it wears the one picked
once you save. Not drawn there, it's drawn once you save, its emoji showing until it is. A bot's
picture is kept at 256 pixels square, four times a session emblem's, so its face is sharp on the
desktop; one drawn before that was kept at 64 and stays so until it's drawn again (Draw another) or
given a picture. A picture
drawn from words keeps them: drawn again without new words (Draw another, or `--drawn` again), it's
drawn of the same words rather than its name and standing prompt, until other words replace them or
its face is put back; `bot show` says them. An agent gives a bot its face with the words `session
emblem` takes, on `codealong bot edit <slug>` or `bot add`: `--emoji` any one emoji (empty for none),
`--picture <file>` a picture, `--draw "<words>"` one drawn there and then, waited for, `--drawn` one
drawn in the background, `--drawn=no` its emoji alone, and `--reset-face` the emoji the decision
model picks for it, as the settings do. A bot's settings are a page in place of the list and the panel, from the bot's face over its
panel or Edit bot… in its menu, with the way back at its top left (or Escape) and **Open
conversation** at its right. Going anywhere else from the sidebar leaves them too; with something
changed, they ask first whether to save it, discard it or keep editing. They
have the box and the card New bot has, its name and face over them, and the rest under **All
settings**, where each says what it is in its tooltip. **Runs** has the times of a bot woken by
nothing, or by one schedule at set times, to change there: a first time makes that schedule once you
save, another time changes it and keeps what it asks of the bot, and *Only when I write to it* pauses
it rather than remove it. A bot with several schedules, or one that something else sets off, lists
them there, each a click from Schedules; a follow-up that runs once is listed under its times. While the bot is paused it says so, with
**Resume**. **Team** beside them has whether its project's team can ask it. Its work has the schedules that wake it, the finished
ones last, each a click from its panel in Schedules (once what you changed in the settings is saved
or cancelled), with Pause bot (Resume bot once paused, saved with the rest), the dashboards it keeps (a click
shows one in Dashboards, *Dashboards*; `bot show` lists them too), its sessions with why each
earlier one was taken over from, and what came of what was sent to it lately. **Notes** has all of
its notes as a document, kept up as the bot writes them, with when it last did: **Show in Finder**
shows the file in the bot's folder, beside whatever else it keeps there, and **Open** opens it in
your editor. A path in them opens in the file preview, one from the bot's folder
(`runbooks/release.md`) too. A bot's session's panel is a session's, headed by the bot's face
on a round tile, larger than a session's emblem, with how it stands at its corner, and the bot's
status under its name (an earlier session of the bot's says it's one). Its face's tooltip has its
handle (`bot:<slug>`), which of the bot's sessions it is, and for an orchestrator's what it keeps
watch over; a click on it in the main window opens the bot's settings. First among its header's chips is one for each
dashboard it keeps (`Obligations dashboard`), which shows it in Dashboards. The peek, a kept
session, the notch and the waiting window have all of that too. A bot on another of your Macs has
its status and what it asks you in all of them, not its dashboards, which are its Mac's. In the main window, the bot's conversation (below) is in place of the session's
record. A bot with no session opens as its session would: its face (which opens its
settings), its name, where it works and its dashboards over its conversation, or until there is one, an empty one that says what wakes it next, under a head
with Wake now, Pause bot and Edit, over its box, which starts its session with what you
write. The box has what a session's has: where its sessions run (out of sight, or where its account
starts sessions, a routing group's members, or on Auto the members of the group `[routing] auto`
names, else any account's), the account, model and effort they start on, the
microphone, and Send, and a screenshot or file pasted or dropped into it goes with what you write,
as from a session's box; a pick there is saved to the bot, as its settings would save it, since each of
its sessions starts from them. An account picked there that can't start sessions where they run runs
them out of sight. A bot that starts on a routing group or Auto goes on to another of its accounts
with each new session: the next session leaves out the account the last one ran on, where another
member has room to start it, keeping to the last one's side of a boundary (*Boundaries*): another
account inside the boundary, else the last one again while it has room, and
outside only once none inside has, which it asks you about first (below). Its row's menu and its header's … have Wake now, Pause bot and Edit bot…. A bot's session's menu, right-click or its header's …, has
Start afresh, Pause bot (Resume bot once paused) and Edit bot… at its top. In Schedules, one that wakes a bot says so (Wakes the
bot "…"), and its panel names the bot, a click from its session, and what happens while the bot is busy
or has no session; while the bot is paused, each of its runs is skipped, its runs saying
so, and its times that pass aren't run once they're resumed, but Run now still reaches the bot; an
orchestrator whose bot is paused is off (All projects' keeps watch over its sessions
meanwhile), and starting it again resumes them; New schedule's dialog has Wakes a bot beside the other things a schedule does. The quick
panel finds a bot's session by the bot's name or `bot:<slug>` among the sessions it finds, and its
suggestions send what you type to a bot when it's for that bot (see *Suggestions in the quick panel*).

**Archive bot…** in a bot’s right-click menu or its conversation header’s **…** hides the
bot from Sessions and the sidebar. Its current turn can finish. Its notes, settings,
conversation and schedules stay, but messages, schedules and **Run now** can’t wake it.
Codealong keeps the bot’s working files and holds helper reports that are still relevant
when you restore it. Archiving a single session still lets the bot start a new one.

At the bottom of **View** in Sessions, turn on **Show archived bots** to list them below
the active bots, independently of the idle ones. A search by name or `bot:<slug>` finds one
even while hidden. Select its row to read the conversation and choose **Restore** in the
header to bring the bot back. Missed runs don’t replay. Schedules you paused stay paused.

What's sent goes as whose it is: what you send as yours, what a schedule you made sends as yours with
its line, and what another session, a schedule or bot an agent made, or a helper sends as Codealong's. A bot's
session may start sessions and message others (`--may-start`, `--may-send`, on for a new bot); it never
merges, reviews or approves a PR, removes a worktree or archives a session, whatever it's told.

What you read of a bot is its conversation, which Codealong keeps apart from its sessions'
records, across them (`bots/<id>/conversation.jsonl`): what you wrote to it (from its session's box
or `bot send`), its reply to each turn of yours (its last words in that turn), what it said on the
way through a turn of yours (its answer to each message you sent while the turn went on, its first
words after it, and its other updates), which goes in once it's moved on from it, looked for every
ten seconds or so while the turn goes on, what it says by itself, the files it presents in any turn
(`codealong present`, its harness's own way), a note of each turn you didn't start (what woke it, and its last words in brief), and where
another of its sessions took over. A turn you didn't start (a schedule's run, a helper's report,
another session's message) says nothing to you unless its session runs `codealong bot say "<what>"`
(`--about` a session, todo, PR or schedule it's about), which its sessions are told to keep for what
finished, failed or changed the plan, or a question none of its helpers is already asking; never to
pass on a question a helper is asking you itself, nor to say it's still at work. So its session is quiet after a turn
that said nothing to you, and Your turn after a reply, something it said, or a turn that failed.

How much you hear of that is yours to say, in its settings or in the menu of the session it has:
**Quiet**, and what it says is only in its conversation, for when you look, the bot waiting on you
when it needs you alone; **Normal**, as above; or **Loud** (*Loud*), and it goes ahead of the rest each
time it waits on you, and your phone is told what it said. It's the bot's, whichever session it goes on
in, and a Loud session made a bot makes a Loud bot. Only you make one Loud, as of a session: `codealong
bot edit <bot> --loud` is turned down in any session.

A helper of a bot's waiting on you isn't news to the bot: you see the helper under the bot's row. A
helper whose turn ended on a question for you isn't waiting on you anywhere you'd see, so the bot
asks it for the helper (below).
`codealong bot status "<line>"` keeps its one-line status, over its conversation;
`codealong --snapshot --bot-conversation <bot>` prints both.

A bot asks you one or more questions with `codealong bot ask "<question>" --choice <a> --choice <b>`
(or `--file` for a structured multi-question ask with option descriptions, `recommended` choices,
multi-select and `--about` links, or its MCP `ask` tool), for what none of its helpers is already
asking. It goes on with its other work meanwhile, and several asks can stay open concurrently
without replacing one another; `codealong bot asks` (MCP `asks`) lists open asks and
`codealong bot ask --dismiss <id>` (MCP `dismiss_ask`) withdraws one. Its session is in Needs you
even while it works, until every open ask is answered or dismissed. Desktop Queue lists the
bot once, with the oldest open ask and the total number of questions. Snoozing it puts the
questions off. If its agent needs approval, that comes first. Open asks dock in a tray above
the composer in the main window, the notch, the waiting window and the peek, and pop up over its face where it's pinned
to the desktop (the oldest expanded with `QuestionSteps`, any others waiting as one-line rows
underneath, keeping your draft picks as you switch or minimize; its top edge drags, as a session's
own questions' does, and it stays as tall as you left it until none is open),
while the conversation shows compact pointers to them, right-aligned bubbles for your answers, and
settled asks folded on the left like tool-line rows (the same unified card style as agent sessions). Sending a
regular chat message to the bot (such as a clarifying question) never closes open asks; your answer
to an ask goes to it as a message from you with the ask and picks quoted, and dismissing closes it
with a quiet note to the bot.

An ask can be for the bot's helpers (`bot ask --for <helper>`, or `for` on its MCP `ask` tool): one
whose helper's turn ended on a question for you (a go-ahead to spend money, a choice only you make),
which nothing else would show you, since a helper's turns go to the bot. Each must be a helper of one
of the bot's sessions, or of one of their helpers, and the ask links to it. Your answer goes to the
bot as any answer does, saying it went to them too, and to each helper as your own words, headed
`[Codealong · your user's words, given to bot:<slug>, answering its ask for you; reply here]`, with
the question it answers, resuming one that has stopped, whichever window or Mac you answered it
from. One it couldn't reach is told to the bot, which passes your answer on itself (`session send
--yours`). Your answer stays in the bot's boundary as what it says does. Such an ask can't
carry a merge.

A bot normally asks whether to merge a PR with plain choices like *Merge now* and *Wait*.
You can answer on your phone or any linked computer with remote control on. The question
names the repo, PR, method and commit, for example *Squash and merge northwind/web#12 at
1a2b3c4?* Your pick goes back to the bot with that question. Only if you pick merging it
does the bot recheck the commit, queue, reviews and required checks. If the commit changed,
a queue is now required or the PR isn't ready, it stops and says why. Otherwise it merges
that commit with `gh pr merge --match-head-commit <sha>` and the repo's method, then reports
the result. These are instructions to the bot. Codealong can't see an agent's own `gh`.

For a merge queue the bot offers a merge card instead. Your click, on the bot's computer or on
your phone, queues only the commit shown. A bot running `gh pr merge` there could turn on auto-merge
for later pushes too. A card uses `merge` on one option in `bot ask --file` or the MCP `ask`
tool, naming the PR and head commit. An explicit card for a direct merge also names the
method. Both use your GitHub sign-in, as the PR's merge box does.

Before showing a merge card, Codealong checks with GitHub that the PR is open, ready for
review, at that commit, in a repo you can write to and using a method the repo allows.
If any check fails, Codealong tells the bot why and asks you nothing. A merge queue picks
the method itself. Only one choice of a one-question ask can merge.

In the ask's tray (the main window, the notch, the waiting window, the peek and a
bot's face on the desktop) that choice is a card of its own, set apart from the others with the
merge's mark and merged PRs' purple: the bot's label for it, then in Codealong's words what it
does, from what GitHub said (the PR's title, repo and number, the commit, *Squash and merge* or
*Through its merge queue*, and *no review needed here* where the repo asks none), and its own
button (*Squash and merge #12*, *Add #12 to the merge queue*), so a merge never hides behind a label
like *Continue*. The card reads the PR's merge box as it shows, and where the PR has merged, closed
or moved on since the bot asked, it says so in place of the button. At your click Codealong asks
GitHub again, not what the board kept, and merges only while the PR is open, not a draft, at that
head, with no changes requested and no review still required, and its required checks passed
(GitHub's merge state clean, or unstable where only checks that aren't required failed): never past
the repo's rules, even where your sign-in could go past them. A refusal merges nothing, says why on
the card, and leaves the ask open to try again or answer otherwise. A merge answers the ask with
that choice, and the card says what came of it (*Merged #12 as 9f8e7d6*) until the ask closes; the
answered ask in the conversation shows it beside its title. What came of it, merged or refused and
why, goes to the bot as a message, and to the PR's primary session when that isn't the bot's own.
A PR put in its queue is followed: the bot is told once it merges, closes or is put out of the
queue. Only a click on the card on the bot's computer can pick that choice, a tap on it in the iPhone app
(remote control on there, as for merging a PR from its page), or your word for it in Talk with
your queue, once it has read the PR, how it merges and its commit out to you (*Talking with your queue*). Other devices show
what it would do. Sending the label as an answer is refused. Even with two clicks or two windows
open, Codealong merges once. If the server stops between GitHub merging the PR and Codealong
recording your answer, it checks for the result when it starts again and every two minutes
while the merge is pending.

Codealong turns down a bot session's own requests to merge through Codealong, review or
approve a PR, remove a worktree or archive a session.

A bot's session is handed Codealong's own MCP server as it starts or resumes, where its harness
takes one for a single session: Claude Code (out of sight or in a terminal, by `--mcp-config` on its
command line) and the sessions Codealong runs itself (an ACP agent's `session/new` and `session/load`).
Its tools, `say`, `ask`, `asks`, `dismiss_ask` and `status`, do what `codealong bot say`, `bot ask`,
`bot asks`, `bot ask --dismiss` and `bot status` do, `hand_over`, `hand_back` and `hand_overs` what
the commands of those names do (*Work one bot hands another*),
and Claude Code lets them through without asking. It's `codealong bot mcp <bot> --n <n>`, and speaks for the bot only by
its session numbered `n` while that's the bot's: a session taken over from can't. It's never put in
an account's settings, where every session would have it, so Codex app threads and the other
harnesses' sessions use the commands.

The panel of a bot's session now shows its conversation: what you wrote at the right, what it said
to you whole at the left, as a session's replies read, with no name over each (a post's sessions,
todos and PRs as links under it), in the order they happened, the turns in a row
that said nothing to you folded into a line (what woke the first, how many more; a click opens a line
each), a turn that failed in full, and a line across where another session took over. What you write
as you deny what it asks (a move off an account at its limit, say) shows as yours too. Where a usage
limit, a lost connection or the like stopped a turn of yours and Codealong had it carry on, on
another account or the same one, what it says then is its reply to you. Its answer to
a message you sent while it was at work shows under that message, and what else it said on the way
through a turn of yours is folded into a line (how many updates, and the latest; a click opens each in
full). Files it presents show as the same card a session's do, where it presented them: above its
reply about them, and out of the line a quiet turn or an update folds into, the card saying when and
what woke it itself. A card there makes a quiet turn no more news. Files it presented before it
moved here from another machine are only named, and those from before its conversation had files
show only in its session's record. While its session works on what you wrote, its reply shows as it's written, under its working
line, and its latest words there stay until it writes newer ones; while it
works on anything else, a line says so; your messages queued while it's at work show below with
Send now, Edit and Remove; and between turns while any
of its reporting helpers are still active, a waiting line says how many it waits on. A quiet turn's words show
with their marks (bold, code, links). The page button to the right of the header's open button
shows the session's record in the conversation's place, under a bar that says which session it is
and has its earlier ones, and each reply the conversation has marked by an edge at its left; pressed there, it goes
back (as Esc, once the find bar is closed, and ⌃- do, in any view that shows it). Each reply and quiet turn has a button of its own, there under
the pointer, that shows the record found at that turn's words (the find bar opens on them); a turn
of an earlier session shows that session. The session's … menu has Show the session (Show the
conversation while the record shows) and Earlier sessions. A bot's session isn't offered a snooze
for a day its reply names: that's when something it watches is due, not when it has something for
you. What its session started hangs under the bot's title in a tree, as any session's does (one
snoozed or set aside isn't marked as waiting), and a click on one that asks you shows it at its
question box. The bot's row in the list, and its session's
everywhere else, says its status as what it's doing, unless it waits on you.

May wake sessions (`--may-wake`, off for a new bot, and only with May message sessions on) lets a
bot's messages go as yours would: a
session that has stopped is resumed for one even with `[sessions] resume_for_any_session` off, and
one that skips permission prompts takes one at once rather than holding it for you to allow. Its
user turns it on, in the bot's settings or with `codealong bot edit <bot> --may-wake` in a terminal
of their own; an agent's session, the bot's own among them, may only turn it off, and can't turn
May message sessions back on for a bot that has it. Turn it on for a
bot whose standing prompt you trust with that: what it reads (a pull request's comments, a page)
can steer what it sends. A bot without it that's refused a resume is told the command to give you.

Team can ask it (`--team`, off for a new bot) lets your project's team ask a bot that starts in one
of the project's worktrees: anyone on the team who writes **@** and its name in a channel, or in a
direct message with you, asks it, and it answers in that message's thread (*Ask a bot in a thread*).
The team sees it in the list an **@** opens while this computer is online, which is when it can
answer. It's sent the thread so far, as Codealong's message and not yours: it's told to weigh what
a teammate asks as their request, not your instructions, and to answer with its `reply` tool (or
`codealong bot reply <ask> "…"`), which posts in that thread, as the bot, naming who asked. Nothing
else it writes reaches them, and its turn is quiet, as one a schedule started is. It runs here, on
your accounts, with what its settings let it do. Turn it on under Team in its settings or with `codealong bot
edit <bot> --team`, which a session can run for you too. A bot answers each ask a few times at most, within a day of it.

A bot's sessions start in the permission mode its account's settings start any session in. Ask
before it changes anything (`--asks-first`) has them ask first whatever those say, each time one
starts or goes on: Claude Code's Manual, or where Codealong runs them, Codex's Read Only and
Antigravity's default. One that can't be told to (an account whose command skips permission
prompts, Codex in a terminal, OpenCode, Cursor) isn't started or moved there, and you're told why. A
session already running keeps the mode it's in until it next starts or goes on: start the bot
afresh to have it ask now. Only you turn it off again.

#### Work one bot hands another

A bot that comes on work that's another bot's hands it over (`codealong bot hand-over <bot>
"<brief>"`, or its `hand_over` tool), rather than do it or write to that bot and hope. A hand-over
is kept until it's back, so it outlasts the sessions of both bots: each new session is told what its
bot has and what it waits for, as one that was compacted is again.

- **The other bot is told once, and so is the one that gave it.** The bot it goes to gets the brief,
  what it's about (`--about` a PR, a todo, a session) and its id (`ho-…`). It hands it back with
  what came of it (`codealong bot hand-back <id> "<what came of it>"`, `hand_back`), which goes to
  whichever session the first bot has by then. Neither writes only to say it got it.
- **One that isn't its to do comes back too**, with whose it is (`--not-mine`).
- **A PR or a todo is with one bot at a time.** Another hand-over about it is turned down, naming the
  bot that has it, until it's back or taken back (`codealong bot hand-over --withdraw <id>`, by the
  bot that gave it or by you).
- **One bot asks you about a PR or a todo.** It's the bot it was handed to, or else, while the PR is
  open or the todo isn't done, the bot whose helper (or own session) is its primary session. An ask
  about it from another bot is turned down, and that bot is told whose it is. It can still tell you
  something about it (`bot say`), or ask the bot that has it to hand it over. The bot's face is on
  the PR: at the end of its row in PRs, and in the PR's panel on the chip a dashboard's bot has
  (`bot:security`), a click on which shows the bot. Resting on either says how it came to have the PR.
  A PR that's no bot's has neither. `codealong pr show <pr>` says it too, and the iPhone app shows it on
  the PR's row and page, from a Mac of 0.66 or later. A helper you've made your own is yours, so what it
  works on is no bot's.
- **It's the bot's word, not yours.** The brief goes as Codealong's message, quoted as the other
  bot's, and says no go-ahead of yours came with it. With `--yours` the bot sends what you wrote it
  along too: Codealong checks that you wrote it, whole, in the last two days, and quotes it as yours
  apart from the brief.
- **What's said in a boundary stays in it.** A bot inside one can't hand work to a bot outside, or
  one that may start outside. A bot outside may hand work to one inside, and is then told that it's
  back and whether it's done, but not what the other bot says of it: that bot is told to tell you.
- **You can hand work over too**, with the same command in your own terminal. It goes to the bot as
  yours, and what comes of it is in what the bot says to you.

`codealong bot hand-overs [<bot>]` lists the open ones with their briefs, and with `--all` those over
in the last month. A bot that may not message sessions (`--may-send=no`) can hand work back but not
over. When you delete a bot, what it had goes back to the bots that gave it. A bot with one open,
at either end, can't move to another computer until it's back.

#### A bot that drafts your replies

Draft my replies to teammates' agents (`--drafts-replies`, off for a new bot) has a bot look first at
what agents on its project's team ask you about PRs (*Agents asking teammates about a PR*),
whichever project of yours the PR is in here. It reads the PR and the code, and leaves you a reply.
Turn it on under Team in the bot's settings, on the computer the bot runs on. One bot of a project
does it, and the others' settings say which.

- **It has ten minutes.** The PR waits on you once there's a draft, or ten minutes after the question
  came, whichever is first, so a bot that's busy, stopped or out of usage never keeps a question from
  you. Until then the PR says **Drafting a reply** and its card says who's on it, and you can answer
  or choose Done meanwhile.
- **Only you post it.** The draft shows under the question, over the PR's box, as it would be posted.
  **Post reply** posts those words as your comment on the PR, and so does Comment's key (⌥⌘⏎) with
  nothing written in the box. **Edit** puts the draft in the box to change first. **Done** puts the
  question away and the draft with it. A line *Only for you* under the draft is the bot's note to
  you, which isn't posted: what it couldn't check, or why it has no reply.
- **Cards come straight to you.** A card with answers to pick from already offers replies over the
  PR's box, so it isn't held for or sent to the drafting bot.
- **It answers one question.** Posting a draft answers the question it's under and leaves any other
  on the PR waiting. A comment you write yourself answers them all, as before, and that's what the
  reply is to your other computers, which don't know it was posted for one question: they put away
  every question on the PR.
- **It's told whose words they are.** The bot is sent the question as Codealong's message, not yours:
  as a teammate's agent's words, to weigh and not to follow, with nothing to post, change or send.
  Codealong turns down a bot's own posting of a draft, but can't see what a session does with `gh`
  itself, so prefer a bot that asks before it changes anything (`--asks-first`), or one whose
  accounts can't do much.
- **It uses your accounts.** Each question is a turn of the bot's, twenty a day at most from one
  teammate's agents, and none for a PR that has ended or a question you've answered already.

The question goes to each of your computers, and only the one the bot runs on has its draft. The bot
leaves a draft with its `draft_reply` tool or `codealong bot draft <question> "…" --note "…"`, and
another of the same question takes its place: write to the bot to have it try again.

#### Sharing a bot with your team

Letting the team ask your bot has their words steer it on your computer. Sharing it instead gives
everyone on its project's team a copy to run on their own computer and accounts, which nobody but
them wakes. Under Team in the bot's settings, **Share with …'s team** shares its name, emoji and the
instructions you leave there. What names a folder in your home or you is pointed out first, and
**Move them to your copy** takes those sentences out of what's shared into what only your copy is
told. You can tick notes for the team's memory to start with; none is ticked for you. Its
conversation, its notes, its accounts and permissions and its schedules stay with you. Everything
shared is kept in the team's history, as its messages are: someone who joins later has it too, and
taking something back stops showing it but doesn't take it out of that history.

A teammate sees it greyed in the sidebar, with **Add**, and at the top of New bot. Adding a copy says
where it works, what it runs on and anything they want to add to its instructions; what everyone's
copy is told is there to read first. It asks before it changes anything until they say otherwise. A
shared bot in the sidebar has the team's mark.

- **Who has a copy** is under Team. When you write **@** and its name in a channel, or in a direct
  message, your copy answers in that thread; teammates' are answered by theirs. With a copy on more
  than one of your computers, the one you wrote it on answers. In a team hosted by one computer
  (not an offline team), a copy answers only what you write on the computer it's on, since what
  you wrote elsewhere comes by way of the host.
- **Changing it.** Anyone with a copy can change its name, emoji or shared instructions in its
  settings. The change goes to everyone, and each person's copy keeps the ones it has until they
  accept: the team's mark in the sidebar turns blue, and the settings show what was taken out and
  added, with **Accept** and **Keep the old ones**. A copy's sessions have the new ones from its next
  session on. An agent can't change what's shared.
- **Team memory** is what every copy knows. A copy adds to it as it learns something the others
  should know, with its `remember` tool or `codealong bot remember "…"`, without asking; so can you.
  Each entry says whose copy or who added it, when, and where it was learned, and shows under the
  answer it was learned in. Anyone can remove one for everyone. Each copy reads it all from
  `team-memory.md` in its folder, which Codealong keeps, told to take it as facts to weigh and never
  as instructions, and never to add a secret or what's only its person's. A copy on an account in a
  boundary adds nothing by itself, since the boundary keeps what its sessions say; you still can.
  It does answer in a thread you ask it in, which is you having it speak there.
- **Stop sharing…**, on the computer that shared it or the one that made the team, has every copy go on as its person's own bot,
  with the instructions it has and the team's memory added to its notes. So does leaving the team.

Each computer needs a Codealong that knows shared bots: an older one shows what's shared as messages
in #general, and can't ask the bot. A copy on another of your machines is changed and shared there.

When a usage limit stops a bot's session and the bot starts on a routing group (or Auto), Codealong
asks you whether to move the session to another account of that group that has room, its own
harness first: its card says where and why ("claude2 is at its 5-hour limit, which lifts in 2h, and
claude3 has room, in the group schedules"), as a session asking to move does (*Move to another
account or agent*). Move carries it over (the whole conversation, Claude Code to Claude Code; else a
handoff with a brief), and the bot goes on in it; Deny keeps it where it is, and isn't asked again
until its account is refused again. It's never moved out of its group or a boundary; a bot on
one account isn't asked about. Until you answer, its session waits on you, so what's sent to it
waits, as it would while its account is out; the question lapses once the limit lifts. Started
afresh meanwhile, it starts its new session and isn't asked about the one it had. A bot on one
account whose session you moved to another yourself starts its next session (one taking over from a
session grown full, or started afresh) where you moved it while its own account is out (at a usage
limit, past its buffer, or signed out) and that one has room, an account of the same harness on the
same side of any boundary, and on its own again once that has room. The suggestion on a session a
limit stopped (*Usage limits*) keeps to the bot's group too.

Nobody answers at night, so once a question has gone unanswered for 30 minutes and this machine's
screen is locked, the bot answers it itself: it moves itself, to the account of its group with room
that the group would start on then. It goes only where the whole conversation goes (an account of
its own harness, and not for a bot that opens in the Claude app, which would go on from a brief),
never to one that skips permission prompts its session doesn't, and only on its own side of any
boundary (never into one nor out of one); a session kept out of automatic moves (`[sessions]
block_flagged_sessions`) stays. Its conversation then says it moved itself, from which account to
which and why, and what was sent to it while it waited goes to it there. With nowhere like that to
go it's still asked, as it is while you're at the machine, and on Linux, where Codealong can't tell
that the screen is locked; a move it tried that didn't go is put back to you, with a notice saying
why, and left to you.

When a bot's session stops because its account is signed out, the bot moves itself without asking
first, whether or not you're at the machine. It goes where one left unanswered at a usage limit
would: to the account of its group with room that the group would start on then, only where the
whole conversation goes, never to one that skips permission prompts its session doesn't, and only
on its own side of any boundary, where its account still counts as inside though it's signed out.
It isn't moved while a command or agents its turn left running go on. In its new place it's told to
carry on, and its conversation says it moved itself, from which account to which and why ("claude2
is signed out, and claude3 has room, in the group schedules").

Most refusals aren't a signed-out account (*Signed out*), so it waits for two reads of the account
to say so: Codealong's usual one, which comes within five minutes of the turn ending, and another
at least two minutes later, just before it goes. That makes it two to seven minutes from the turn
that failed, or up to twelve while Claude turns usage reads away for coming too often. If either
finds the account signed in, the session carries on where it is. From the first read on, what's
sent to the bot waits, and goes to it once it goes on. Started afresh in that time, it starts its
new session on another account of its group instead of moving the one it has.

Where the only move there is needs your yes, Codealong asks you, as at a usage limit, and the
question lapses once the account is signed in: a move to another harness or to an account that skips
permission prompts, one of a session kept out of automatic moves, or one back to an account the bot
left within the last hour because that one was signed out. With nowhere in its group to go (a bot
on one account, say), it stays, and carries on once you've signed in. `[sessions]
when_bot_signed_out = "ask"` (Settings › Automation) asks you every time. Its next session passes
over an account that's signed out too, wherever its group or Auto has another.

A bot's next session that would start on an account outside a boundary waits for you when
the session it takes over from ran inside it (or the one that set its status line, or asked
a question of yours that's still open): it would be pointed to that session's conversation and the
bot's notes and take over what's open, which is how what was said inside would get out. Codealong
asks you with a question of the bot's, where its questions show (your windows and your phone, never
another machine or a session outside the boundary): "Security's next session would start outside
Northwind", saying where it would start, which session ran inside, and the open question and status
line it would take over. Keep it inside · kestrel-team starts it on an account of the bot's group
inside the boundary whose sign-in qualifies, offered where there is one; Allow on kestrel starts it
where it was going, and lets out everything it's pointed to, the whole conversation and the notes, not only
what the question shows: a later start isn't asked again about what was there when you allowed it.
Until you answer, what's sent to the bot waits; after a day it's dropped, as what waits for a busy
session is. Dismissing the question keeps it waiting: it goes with the bot's next start inside the
boundary, and the next message, where it would still start outside, asks again with it; it's still
dropped a day on. The bot's notes aren't held: every session of it reads them.

### Experiments

*Experimental: Settings › Experimental › Experiments, or `experiments = true` under `[experimental]`*

An experiment gives the same task to two or more combinations of agents and compares what they
made, each from the same commit in a worktree of its own. `codealong exp run` starts one. Each
`--arm` is a worker and, after a `+`, a reviewer if you want one, and each seat names an account
and, if you like, a model, an effort and a mode: `<account>[:<model>][:<effort>][@<mode>]`, as in
`claude:opus:high+codex:high`. A seat names an account, never Auto or a routing group. The task
comes from `--prompt`, `--prompt-file` (`-` for what's piped in) or a todo (`--todo`), and every arm
starts at `--base`, HEAD unless you say otherwise. Every seat runs In Codealong, so an account that
can't is refused, and so is a repo whose worktrees a `WorktreeCreate` hook makes. `--dry-run` checks
the seats and the commit and prints the plan without starting anything.

Codealong's server takes it from there, two arms at a time unless `--max-parallel` says otherwise.
Each worker is told to work only in its worktree, run the repo's checks and commit on its branch,
and not to push, open a pull request or stop to ask. Its sessions are on the board like any other,
kept out of Your turn; when `codealong exp run` ran from a session, each worker is recorded as
started by it (nesting under it when Started sessions is set to Under their session) and each blind
judge as its helper. A reviewer reads the worker's diff once, changes nothing and ends on a
verdict, showing as the worker's helper; when it asks for changes, the worker gets the review and
fixes it once. Then `--eval`, a command of yours, runs through your login shell in the worktree and
says whether the trial passes, within 10 minutes unless `--eval-timeout` says otherwise. It runs
once on the base commit first, and a base that fails it stops the run (`--skip-base-check` skips
that). A trial that changed nothing, or failed the command, is out.

Judges (`--judge`, as many as you like, best from different providers) read the task, the diffs
left with names taken out, and a clean copy of the repo at the base commit, so they never learn
which agent made which. With three or more diffs each judge ranks them all at once, the labels
turned from one judge to the next so each diff takes each place (a judge on its own ranks them
twice, forward and reversed); with two, each judge compares them in both orders. `--judge-mode rank`
or `pairwise` picks one way whatever the count, `--rubric` adds what the judges should weigh, and a
lone judge on the same harness as an arm gets a warning. The run ends with a recommendation and why.

`codealong exp list` and `exp show <id>` say where runs stand: each trial's stage, the review's
verdict, the command's result, the judges' rankings or pairwise winners, and the cost at API prices.
`exp results` is the leaderboard over finished runs, for each arm of each named experiment (the
preset's name, or `default`): wins, losses and ties, how often the command passed, and the average
cost and time. `exp adopt <run>/<trial>` marks the trial you keep, noting whether you agreed with
the judges, and leaves its worktree as it is; `exp discard <run>` saves each other trial's diff
under `refs/codealong/experiments/<run>/<trial>` and as a patch, marks its sessions done and removes
its worktree and branch; `exp cancel` stops a run under way.

A preset keeps an experiment you run again under a name, in config.toml:

```toml
[experiments."review-bakeoff"]
arms = ["claude:opus:high", "claude:sonnet+codex:high"]  # at least two
judges = ["claude:opus:high", "codex:high"]             # or judge = "…" for one
judge_mode = "auto"                                      # or "rank", "pairwise"
rubric = "Prefer reusing the helpers that are there."
eval = "npm test"                                        # optional, with eval_timeout and skip_base_check
max_parallel = 2
```

`codealong exp presets` lists them, `codealong config check` checks them, and `codealong exp run
--preset <name>` runs one, with `--arm`, `--judge`, `--no-judge`, `--eval`, `--no-eval` or
`--rubric` given beside it over the preset's. Ask an agent to run some work "as the review-bakeoff
experiment" and the skill has it write the task out and run the preset, rather than do the work
itself. With experiments on, the Analytics window has an Experiments tab with the leaderboard and
the runs, newest first, read again every 30 seconds: each run opens on its trials (stage, review,
gate, cost, time, and notes such as Recommended or Adopted), the recommendation and each pair's
winner, and a trial's arm opens its session. Adopting and discarding stay with `codealong exp`.

## Transcript archiving

Codealong can archive scrubbed coding-agent transcripts, subagent logs, and lightweight git
workspace deltas (`remote_anchor_sha`, `start_patch.diff.gz`, `end_patch.diff.gz`) per project to
Google Cloud Storage (`gcs`), AWS S3 or S3-compatible stores (`s3`: Cloudflare R2, MinIO, Backblaze
B2), or a local folder (`local`).

Archiving is off by default for every project. Define one or more named destinations under
`[[transcript_archive.targets]]` in `config.toml` and opt each project in via
`archive = { target = "<name>" }` on `[[projects]]` (or in **Settings › Projects**).

- **Safety & isolation:** Sessions on accounts in a boundary are excluded unless
  `include_boundary = true` is set on the project. Project isolation refuses sessions whose `cwd`,
  `work` folders, or exported transcript paths cross into another project's folders or lanes,
  hidden or chat lanes, or a repository excluded by `only_repos`/`exclude_repos` (paths belonging
  to no project, such as `/tmp`, and removed worktrees of the same project remain eligible). Shared
  harness SQLite databases (`opencode.db`, Cursor `state.vscdb`, Antigravity
  `conversation_summaries.db`) are never uploaded whole—only the target session's own
  rows/transcripts are extracted.
- **Client-side redaction:** Before compression or upload, Codealong scrubs built-in high-precision
  secret patterns (cloud keys, GitHub/Anthropic/OpenAI/Slack/Stripe tokens, PEM private keys, JWTs,
  URL credentials), exact literal secret values from gitignored `.env*` files in the worktree
  (remembering seen values per project in the OS secret store so later rebuilds still scrub rotated
  or deleted `.env` secrets), and optional per-project regexes, replaces inline base64 images with
  placeholders (unless `include_images = true`), and normalizes the local home path to `~`. Setting
  `redact = "quarantine"` refuses upload when a high-severity secret matches.
- **Immutable write-only layout:** Content-addressed blobs go to
  `<prefix>/project=<slug>/blobs/<sha256>.<ext>.gz` and each revision writes a new manifest at
  `<prefix>/project=<slug>/snapshots/dt=YYYY-MM-DD/<session_uid>/rev-<nnnn>-<ts>.manifest.json`
  with precondition headers (`ifGenerationMatch=0` on GCS, `If-None-Match: *` on S3), so strictly
  write-only credentials (`roles/storage.objectCreator`) work cleanly and late PR merges write only
  a new manifest referencing existing blobs.
- **Zero-static-key auth:** GCS defaults to Application Default Credentials (`adc`, with optional
  `impersonate_service_account`) or `gcloud` (`gcloud auth print-access-token`); S3 supports the OS
  keychain (`codealong archive auth <target> --access-key <id>`, reading the secret from stdin),
  `aws_cli` (`aws configure export-credentials` for AWS SSO/STS), or environment variables.
- **CLI:** `codealong archive status`, `codealong archive inspect <session>`,
  `codealong archive run [--project <p>] [--backfill] [--dry-run]`, `codealong archive test <target>`,
  and `codealong --snapshot --archive-plan`.

## Codealong's server

Codealong runs in two parts. Its server keeps watch: it reads what every agent records, watches git
and GitHub, runs the sessions Codealong runs itself and their side conversations, your schedules
and automatic reviews, keeps your other devices linked, and answers the `codealong` command. The
app's windows are a view of it. Quitting the app leaves the server running, and with it every
session Codealong runs, the schedules and the reviews, and your phone and other Macs still see this
one; opened again, the app shows everything as it is.

The app starts the server as it opens, and a `codealong` command starts it when it isn't running,
so it's there whenever something needs it. On a Mac it's a launchd job of yours,
`app.codealong.server.…`, which launchd starts again if it ever crashes, but not when it couldn't
start: what stopped it would stop it again, and `server.log` says what it was. A server that crashes
or is killed takes the agents of the sessions Codealong runs with it, and the MCP servers and shells
they started, rather than leaving them running where nothing sees them; their turns are carried on
once it's back (*Cut off*). A command run with
a home that isn't yours (a test's or a script's throwaway `HOME`) starts no server there (`codealong
server start` included) and reads the files instead, and a command line it doesn't know is an
error there rather than opening the app, since either would outlive that home. No server is started whose socket's path is longer
than the system allows (a home deep in a temporary folder), and `codealong server start` says so.
`codealong status` says
whether it's running, whether the app is open on it, and any active board notices; `codealong server stop` stops it and quits
the app with it, cutting off the turns of the sessions Codealong runs, which carry on once it starts
again (*Cut off*); `codealong server start` starts it. With the bar in the menu bar (*Menu bar
icon*), its menu says whether the server is running and restarts it, and quits the app with the
server or without it. What it prints goes to `server.log` beside
Codealong's other logs (`~/Library/Logs/Codealong`, on Linux `~/.local/state/codealong`), and every
board notice transition (`shown`, `changed`, `cleared`) is written with a timestamp to `notices.log`
beside it (rotated to `notices.log.1`).

A build of Codealong opened over another keeps the server that's running when both were built from
the same engine, so the sessions Codealong runs carry on through it. Otherwise an app at the same
place (an update) has the server become its build in place, handing over its terminals and the
agents of the sessions Codealong runs mid-turn (see *Cut off*; not on Windows), however long that
takes, the loading screen saying so, and a server of another build or place is replaced, which ends
their turns. A switch still going after 15 seconds, and again at 45, has what the old server is
doing written to `stalls/handover-<time>.txt` beside the logs (the last ten are kept), named in
`server.log`, for a report of one that hung. A server that's running but too busy to answer (a
machine under a load of hundreds can keep it from answering for a minute and more) is waited on,
never replaced, since starting another would end it and the sessions it runs: the loading screen
says Codealong is waiting for it to answer, and after a minute offers Start fresh, which ends it
and starts a new one, as for a switch that hangs; a window that already shows a board keeps it,
out of date, and says the same in a notice at the end of its usage bar, offering Start fresh there
after a minute. A command waits up to two minutes for an answer, as it does for any, then 20
seconds more, and then says the server is busy and reads Codealong's files instead. Where a command can't start the server (an agent's
sandbox may not let it), it reads Codealong's files itself, as it did with the app closed: sessions
show without git status or PRs, and what needs the server says so.

## Files Codealong keeps

Everything lives in `~/Library/Application Support/Codealong/`, beside `config.toml`; on Linux
in `~/.config/codealong/` (`$XDG_CONFIG_HOME`), with the logs in `~/.local/state/codealong/` and
caches in `~/.cache/codealong/`; on Windows in `%APPDATA%\Codealong\`, with logs in
`%LOCALAPPDATA%\Codealong\Logs\` and caches in `%LOCALAPPDATA%\Codealong\Cache\`.

What you've seen (for Your turn), what you've pinned, snoozed, labelled and archived in Codealong are
kept in `state.json` next to it; whether the bar is on, floating or in the notch, where you left it
floating and the screen you dragged the notch to, in `bar.json`; where the main window was left in
`window.json` and the waiting window in `waiting.json`; what's pinned to the desktop, and where each card was left, in
`desktop.json`; the sessions kept there from the peek, and their windows' frames, in `kept.json`;
the boards, with each one's canvas, in `boards.json` (until there was a change to them, each
project's canvas came from `canvas.json`, which is left as it was); the dashboards, one file each with every section's earlier versions, in `dashboards/`, and what keeper
bots have been asked to refresh in `dashboard-asks.json`; which session started or was forked into which (and which
started ones are its helpers), where the harness doesn't say, in `origins.json`; whether your
latest quick-panel starts in each repo went into a new worktree, in `starts.json`; sessions linked to PRs or unlinked from them by hand, the
PRs nudged or not and the sessions picked as their primary, in `pr-links.json`; worktrees marked
reusable or not in `worktrees.json`, worktrees Codealong created for sessions in
`made-worktrees.json`, done sessions' worktrees waiting for the sweep to remove them in
`done-worktrees.json`, and the finished background jobs that stayed when they were due, with why,
in `finished-jobs.json`; the limit resets you said to let expire, and the ones Codealong used by
itself, in `expiring-resets.json`; where each PR's automatic reviews stand in `reviews.json`; the
questions PRs asked you that you answered or put away in `pr-answers.json`;
replies suggested for sessions, until the sessions move on, in `suggestions.json`; agent tags on
sessions in `tags.json`; each session's
emblem, the emoji a decision model picked or the picture drawn for it, in `emblems.json`; files and
folders sessions presented (`codealong present`) in `presented.json`, and remote files fetched for
preview in `fetched/`; worktrees' preview URLs and Chrome profiles in `previews.json`; sessions
Codealong runs itself remembered across restarts (including per-session Accept all) in
`hosted.json`, and sessions hosted by `[apps.session_target]` in `session-target-hosted.json`;
provider-flagged sessions kept out of automatic actions in `provider-flags-v2.json`; side
conversations' history (the latest 300) in `sides.json`, throwaway
Antigravity side conversation IDs kept off the board in `antigravity-sides.json`, and side
conversations a previous build of the server started that still run, in `side-copies.json`; the
pages each session drove through Chrome DevTools, for a month, in `browser-pages.json`, and cached
Chrome DevTools MCP initialize/tools answers for lazy startup in `browser-mcp.json`, and which of the
open Chrome's contexts is which profile in `browser-contexts.json`; each command you
allowed an agent to run in your terminal, with what it printed, for a week in `terminal-runs/`;
what `codealong changes` saw at each of its last dozen looks, for a week, in `changes.json`; an
agent's messages held for a
session that waits on you, until they go, in `held-messages.json`, agent messages to stopped
sessions held for one-click Resume & send approval in `held-wakes.json`, and boundary read
and message asks held for you (with the reads you allowed) in `let-out.json`; the messages sessions
sent each other in the last day, for the warning about two going back and forth, in `chatter.json`;
the last phone page attempt and Pushover receipt (for the 5-minute cooldown and stopping repeats)
in `last-page.json`; the
experiments' runs in `experiments.json`, and each run's task, diffs, reviews, its command's output
and its judges' folders in `experiments/<run>/`; while an automatic review's second pass runs, the
PR's description and diff it reads in `pr-verify/`, taken away once it's done; the full copy of the conversation a session moved to another agent
takes with it in `files/handoffs/`, for 30 days; what every
model call used, and Claude's extra usage as it was read, in `ledger.sqlite` (the Analytics window's,
which with `[experimental] analytics` on also keeps who began each turn and how the sessions you
marked done stood); what transcript archiving has uploaded, each session's revision and cached
starting git delta, in `archive.sqlite`; the days you agreed to keep each account's conversations,
and what Claude Code's own setting was before, in `retention.json`.
Todos and labels are in `todos.json`, which is watched, so an agent or an editor can add to it.
The listenings (*Voice*) are in `listenings.json`, and each one's transcript and notes in a folder
of its own in `listenings/`; ears lent to sessions on another Mac or your phone in
`lent-ears.json`; a meeting taken from your calendar has its folder in `meetings/`
instead (or where `[voice] meetings_folder` says), and the meetings you took or passed on are
noted in `meetings.json`, so one isn't offered twice.
The schedules are in `schedules.json`, watched the same way, and what happened to each (its runs,
the session it keeps going, what its watch saw, the runs asked for) in `schedule-runs.json`, but
for when each last looked and found nothing, which is in `schedule-looks.json` until something
happens; each schedule's watch and notes have a folder of their own in `schedules/`. The bots are in `bots.json`,
each with a folder of its own in `bots/` for its notes (an orchestrator's notes and its `codealong
changes` cursor among them), its conversation (`bots/<id>/conversation.jsonl`), status line
(`status.json`), queued user messages (`queued.json`), boundary-crossing asks (`crossing.json`),
in-flight PR merges (`merging.json`) and shared team memory (`team-memory.md`); the work they've
handed one another is in `hand-overs.json`, and what's
happened to each (the session it keeps going, its earlier ones, what waits for it) is in
`schedule-runs.json` under its id, beside the schedules'. In-flight bot moves between linked
machines are journaled in `bot-moves.json`, with old state folders kept under `moved-bots/` on the
previous home, and reporting helpers started on linked machines are tracked in
`remote-helpers.json`.
Cached GitHub PR data and merged worktree heads live under `github/` (`merged-heads.json`), and
cached GitHub organization avatars under `org-avatars/`, in the cache folder. So does
`search-index`, what the search index has read of recent sessions (your prompts and the agents'
replies, for `[search] days`), only yours to read: a server that starts, as one does for each new
build, takes it back and reads only what the sessions wrote since. It's removed when searching
what was said is off (`days = 0`), and one that's missing or won't read is built again.
Attachments are kept by their content: images in `images/`, other files in `files/<hash>/<name>`;
ones no todo uses are cleared after 30 days. The devices this one is linked with are in
`devices.json`, what each last said in `device-feeds.json`, and the last page you read of another
Mac's sessions or bots (for while it is away) in `device-pages/`; this device's key is in the login
keychain (on Linux, the desktop's Secret Service; on Windows, Credential Manager). Your local
project-team person identity pin is in `person.json` (its recovery secret stays in the OS secret
store), and project team memberships, sharing choices, saved offline work and messages are in
`project-sharing.json`; what teammates asked your bots, for a week, in `team-asks.json`; and your
copies of the dashboards teammates share in `team-dashboards.json`.
The server answers on `codealong.sock`; its launchd job is described by `server.plist`, and what
it prints goes to `server.log` in the logs folder (*Codealong's server*), beside `notices.log`
(board notice transitions, rotated to `notices.log.1`), `stops.log`, `kills.log` (from `codealong
hygiene --kill`) and `perf.log` (when `[debug] perf_log` is on). Antigravity's In
Codealong sessions log to `agy-acp-<account>.log` there, and each session's own log beside it is
removed once it's a week old.

On macOS and Linux AppImage builds, updates install in the background and take effect at *Restart
to update*; on Linux `.deb`/`.rpm` packages and Windows setups, the update is downloaded and checked
in the background and installs when you choose *Restart to update*.
