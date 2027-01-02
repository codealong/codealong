// Tips on using Codealong, shown where a window has nothing to show yet but that it's reading
// (ui/Tip.tsx): the main window's board before the engine's first scan, a conversation being
// read, the waiting window and the quick panel before the board comes, a PR's description on its
// way from GitHub, the PRs view before its PRs come; at the end of what waits on you, in the notch,
// the waiting window and Queue, with nothing to deal with (ui/QueueEnd.tsx); and now and then under
// a conversation whose agent is working, while you wait on it (ui/Working.tsx). This is the one list
// of them. A window asks
// for the tips of its place, and they come round in this order, the ones never shown first, then
// the one shown longest ago, wherever it showed: so the list's order is what someone new sees
// first.
//
// A tip says its keys through the tables the windows run on (menus.ts `CHORDS`, queue.ts
// `QUEUE_CHORDS`, snooze.ts `SNOOZE_CHORDS`, menus.ts `PR_CHORDS` and `REPLY_CHORDS`), so it
// follows them, and a shortcut that works in every app as config.toml sets it, so a tip about one
// that's off doesn't show. The words go stale when what they describe changes: change the
// tip here with it. Like all UI copy, a tip is sentence case and plain words, one or two short
// sentences (tips.test.ts holds the length).

import { VIEW_CHORDS } from './mainKeys';
import { CHORDS, PR_CHORDS, REPLY_CHORDS, SUGGESTION_CHORDS } from './menus';
import { QUEUE_CHORDS } from './queue';
import { shortcutKeys, shortcutLabel } from './quick';
import { SNOOZE_CHORDS } from './snooze';

/** Where a tip can show: the main window's board, a session's conversation, the waiting window,
 *  the quick panel, a PR's panel and the PRs view, the end of what waits on you (the notch's,
 *  the waiting window's and Queue's, with nothing waiting), and the end of a conversation while its
 *  agent works. */
export type TipPlace = 'board' | 'session' | 'waiting' | 'quick' | 'pr' | 'end' | 'working';

/** The shortcuts that work in every app, which config.toml sets (`[shortcuts]`), as config.toml
 *  writes them (`Option+Cmd+/`); empty or missing when off or not working. */
export interface TipShortcuts {
  quick?: string;
  chat?: string;
  waiting?: string;
  improve?: string;
  main?: string;
}

/** A tip's words: text; a key or chord as the chord tables write them (`Shift+Cmd+E`); one of the
 *  shortcuts config.toml sets; or a command or a name, set as code. */
export type TipPart = string | { chord: string } | { shortcut: keyof TipShortcuts } | { code: string };

export interface Tip {
  /** Kept in storage to remember which tips have shown: never reused for another tip. */
  id: string;
  places: readonly TipPlace[];
  says: TipPart[];
}

/** Writes a tip's words as a template: what's put in it is a key, a shortcut or code. */
function says(text: TemplateStringsArray, ...put: Exclude<TipPart, string>[]): TipPart[] {
  const out: TipPart[] = [];
  text.forEach((t, i) => {
    if (t) out.push(t);
    if (i < put.length) out.push(put[i]);
  });
  return out;
}
/** A chord from a table; a missing one is caught by tips.test.ts. */
const key = (chord: string | undefined) => ({ chord: chord ?? '' });
const code = (text: string) => ({ code: text });
const QUICK = { shortcut: 'quick' } as const;
const CHAT = { shortcut: 'chat' } as const;
const WAITING = { shortcut: 'waiting' } as const;
const IMPROVE = { shortcut: 'improve' } as const;
const MAIN = { shortcut: 'main' } as const;

/** Every place, for the tests. */
export const TIP_PLACES: readonly TipPlace[] = ['board', 'session', 'waiting', 'quick', 'pr', 'end', 'working'];
const BOARD: readonly TipPlace[] = ['board'];
/** In a conversation: while it's read, and while its agent works. */
const CONVERSATION: readonly TipPlace[] = ['session', 'working'];
const QUICK_PANEL: readonly TipPlace[] = ['quick'];
const SESSION_KEYS: readonly TipPlace[] = ['board', 'session', 'waiting'];

export const TIPS: readonly Tip[] = [
  { id: 'quick-panel', places: ['board', 'session', 'waiting', 'pr', 'end', 'working'], says: says`${QUICK} opens the quick panel from any app: type a few words to find a session, or a prompt to start one.` },
  { id: 'chat-shortcut', places: ['board', 'session', 'waiting', 'pr', 'end', 'working'], says: says`${CHAT} opens the quick panel on General chat, in no project: for a question that needs no repo.` },
  { id: 'improve', places: ['board', 'session', 'waiting', 'pr', 'end'], says: says`${IMPROVE} starts a session that improves Codealong itself, with pictures of its windows as they are: describe what to change.` },
  { id: 'waiting-window', places: ['board', 'session', 'quick', 'pr', 'working'], says: says`${WAITING} goes through what waits on you, one at a time, from any app.` },
  { id: 'main-window', places: ['board', 'session', 'waiting', 'quick', 'pr', 'end'], says: says`${MAIN} brings Codealong's window to the front from any app, and hides Codealong when you're in it.` },
  { id: 'queue-view', places: BOARD, says: says`${key(VIEW_CHORDS.queue)} shows Queue: the sessions, PRs and todos that wait on you in one list, with the one you're on beside it, ready to answer or review.` },
  { id: 'right-click', places: BOARD, says: says`Right-click a session, worktree, PR or todo for everything it can do, each action with its keys beside it.` },
  { id: 'view-letters', places: BOARD, says: says`${key(VIEW_CHORDS.queue)} Queue, ${key(VIEW_CHORDS.sessions)} Sessions, ${key(VIEW_CHORDS.prs)} PRs, ${key(VIEW_CHORDS.todo)} Todo and ${key(VIEW_CHORDS.schedules)} Schedules go straight to a view, from a text field too.` },
  { id: 'group-by', places: BOARD, says: says`View, over most lists, sorts rows and groups them by project, repo or worktree, and each worktree says its branch, PR and diff.` },
  { id: 'list-filter', places: BOARD, says: says`${key('Alt+Cmd+F')} or ${key('/')} narrows the view's list to the rows that match what you type. ${key('Cmd+F')} finds words in the whole window, hiding nothing.` },
  { id: 'mark-done', places: SESSION_KEYS, says: says`${key(CHORDS.done)} marks a session done: it's closed where it runs, and the worktree made for it is kept a few days by default, so it can come back as it was.` },
  { id: 'archive', places: SESSION_KEYS, says: says`${key(CHORDS.archive)} archives a session: it's closed like one marked done, but the worktree made for it goes at once, unless that would lose work.` },
  { id: 'finished', places: BOARD, says: says`A session whose work is done, with nothing left for you, says Finished. Right-click a finished session to select them all and mark done at once.` },
  { id: 'mark-seen', places: SESSION_KEYS, says: says`${key(CHORDS.seen)} marks a finished turn seen, which takes it off the bar and out of what waits on you.` },
  { id: 'snooze', places: SESSION_KEYS, says: says`${key(SNOOZE_CHORDS[0])} to ${key(SNOOZE_CHORDS[SNOOZE_CHORDS.length - 1])} snooze a session for one of the Snooze menu's times. It comes back when the time is up.` },
  // Not `snooze-suggested`, which told of ⌃⌘8's snooze until a later time a reply named: whoever saw
  // that sees this as new.
  { id: 'auto-snooze', places: [...SESSION_KEYS, 'pr'], says: says`${key(CHORDS.snooze)} snoozes a session or PR by what it waits on: until its checks finish, its turn ends or its limit lifts, else for a time that suits.` },
  { id: 'bar-peek', places: ['board', 'session', 'working'], says: says`Click a session on the notch's line, or rest the pointer on one in the floating bar, to read and answer it without leaving your app.` },
  { id: 'history', places: SESSION_KEYS, says: says`${key(QUEUE_CHORDS.historyBack[0])} goes back to what you looked at before, a session, a PR or a todo say, and ${key(QUEUE_CHORDS.historyForward[0])} goes forward again.` },
  { id: 'terminal', places: ['board', 'session'], says: says`${key(CHORDS.terminal)} opens a terminal in the folder of what's shown, as VS Code does: for a session, in a drawer under its box by default.` },
  { id: 'queue-next', places: [...SESSION_KEYS, 'working'], says: says`${key(QUEUE_CHORDS.next[0])} skips to what waits on you next, and ${key(QUEUE_CHORDS.back[0])} goes back.` },
  { id: 'pin', places: BOARD, says: says`${key(CHORDS.pin)} pins a session to the top of Sessions. Drag the pinned ones into the order you want.` },
  { id: 'picks', places: BOARD, says: says`${key('Cmd')}-click or ${key('Shift')}-click picks several rows, and ${key('Cmd+A')} every row: the panel then acts on all of them at once.` },
  { id: 'desktop', places: BOARD, says: says`Drag a row out of the window to pin its card to the desktop, where it floats over every app.` },
  { id: 'pop-out', places: ['board', 'working'], says: says`The picture-in-picture button in a session's header pops it out into a window of its own, which floats over your other apps.` },
  { id: 'pr-chip', places: BOARD, says: says`A click on a PR's chip in a session's header shows the PR in its place, with a way back. On a row, point at the PR icon to see where it stands.` },
  { id: 'send-now', places: CONVERSATION, says: says`${key(REPLY_CHORDS.sendNow)} sends your message into the turn a session is taking, where its agent can take it. With nothing written, it sends what you have queued.` },
  { id: 'send-done', places: ['session', 'waiting', 'working'], says: says`${key(REPLY_CHORDS.sendDone)} sends a last prompt and marks the session done once its turn ends, unless that leaves something for you to answer or finish.` },
  { id: 'side', places: ['session', 'waiting', 'working'], says: says`${code('/side')} and a question asks a throwaway copy of a Claude, Codex or Antigravity session. It carries on, unaware unless you ask the copy to tell it.` },
  { id: 'bang', places: ['session', 'waiting'], says: says`A message that starts with ${code('!')} runs in a terminal under the session, which is told what it printed. ${key('Alt+Enter')} runs it in the session's own shell instead.` },
  { id: 'slash', places: CONVERSATION, says: says`Type ${code('/')} in a session's box for Codealong's commands and the skills its agent can run.` },
  { id: 'switch-place', places: ['session', 'waiting'], says: says`Click where a session runs, at the left of its box's foot, to move it, conversation and all: into Codealong, say. A busy one moves once its turn ends.` },
  { id: 'find', places: CONVERSATION, says: says`${key('Cmd+F')} finds words anywhere in the window, a session's whole conversation among it, from its first prompt on.` },
  { id: 'prompts', places: CONVERSATION, says: says`${key('Cmd+Shift+Up')} and ${key('Cmd+Shift+Down')} bring your previous or next prompt to the top of the conversation.` },
  { id: 'copy-message', places: CONVERSATION, says: says`Right-click a message in a conversation to copy it as it was written, Markdown and all.` },
  { id: 'edit-from', places: CONVERSATION, says: says`Right-click a prompt or reply to fork the conversation from there. The original stays as it is.` },
  { id: 'turn-folds', places: CONVERSATION, says: says`A finished turn folds its tool calls into one “Worked for 2m” line. Settings › Appearance can show more of them, or only the replies.` },
  // Not `tool-files`, which told of a click on a tool call's file opening it in its app: whoever saw
  // that sees this as new.
  { id: 'file-preview', places: CONVERSATION, says: says`Click a file a session names or hands you to preview it in Codealong: a picture, a page, code, a folder. Right-click it for your editor or its path.` },
  { id: 'context', places: CONVERSATION, says: says`The pie beside Send in a session's box says how full its context window is. Point at it for the tokens and, on this machine, what it has cost.` },
  { id: 'fork', places: CONVERSATION, says: says`${code('/fork')} in a session's box copies its conversation into a new session, and you stay where you are.` },
  { id: 'quiet', places: ['board', 'session', 'end', 'working'], says: says`A session that loops or wakes on a schedule can be made Quiet from its right-click menu: it comes to you only when it needs you.` },
  { id: 'loud', places: ['board', 'session', 'end'], says: says`A session you want to hear from first can be made Loud from its right-click menu: it goes ahead of the rest each time it waits on you.` },
  { id: 'handoff', places: ['board', 'session'], says: says`Move to, in a session's right-click menu, carries it on in another account, even another agent's: a Claude Code session in Codex, say.` },
  { id: 'move-account', places: ['board', 'session'], says: says`A session its account's limit stopped offers to go on in an account with room. Settings › Automation can move a Claude Code one by itself.` },
  { id: 'carry-on', places: ['board', 'session'], says: says`A session cut off partway, by its terminal closing or the machine restarting, says Cut off. Carry on resumes it where it stopped.` },
  { id: 'raise', places: [...SESSION_KEYS, 'end'], says: says`${key(CHORDS.raise)} moves a session to the top of what waits on you: the notch and the waiting window go to it first until you take it up.` },
  { id: 'unread', places: [...SESSION_KEYS, 'end'], says: says`${key(CHORDS.unread)} marks a turn you've seen unread, so it waits on you again until you see it or send it a prompt.` },
  { id: 'merge-done', places: SESSION_KEYS, says: says`${key(CHORDS.mergeDone)} on a PR's primary session, once the PR is ready to merge, asks to merge it and then marks the session done.` },
  { id: 'rename', places: SESSION_KEYS, says: says`Double-click a session's name over its conversation, or press ${key(CHORDS.rename)}, to rename it where its harness keeps names, so it shows there too.` },
  { id: 'helpers', places: BOARD, says: says`Sessions an agent starts to help it, a review on another model say, show under its row in Sessions. Its helpers chip says how each is doing.` },
  { id: 'suggested', places: ['session', 'waiting', 'end'], says: says`Suggested replies from an orchestrator or another agent show over each box: ${key(SUGGESTION_CHORDS[0])} to ${key(SUGGESTION_CHORDS[SUGGESTION_CHORDS.length - 1])} send them.` },
  { id: 'waiting-send', places: ['waiting'], says: says`${key('Enter')} sends and stays to watch the reply; ${key('Cmd+Enter')} sends and goes on to the next.` },
  { id: 'waiting-allow', places: ['waiting'], says: says`When a session asks to run something, ${key('Cmd+Enter')} allows it and ${key('Cmd+Backspace')} denies it.` },
  { id: 'pr-approve', places: ['waiting', 'pr'], says: says`On a PR's card, or in its review box, ${key(PR_CHORDS.approve)} approves it and ${key(PR_CHORDS.comment)} comments, with what's written there.` },
  { id: 'pr-ask', places: ['waiting', 'pr'], says: says`Ask, beside Review in a PR's box, puts questions about it to an agent that reads the whole diff. No one on GitHub sees them.` },
  { id: 'review-with', places: ['pr', 'waiting'], says: says`Review with, in a PR's menu or ${key(PR_CHORDS.review)} on its panel or card, has an agent review it now, whatever Settings › Automation says.` },
  { id: 'pr-files', places: ['pr'], says: says`${key('Alt+Cmd+F')} filters a PR's files: words keep the ones that mention them, and ${code('-word')} leaves some out.` },
  { id: 'pr-diffs', places: ['pr'], says: says`A PR's diffs show unified or side by side, and a file's editor button opens its diff in your editor, beside your copy when a worktree has it.` },
  { id: 'pr-merge', places: ['pr'], says: says`A PR's merge box has GitHub's choices: how to merge, auto-merge and the merge queue.` },
  { id: 'auto-review', places: ['pr', 'waiting'], says: says`Settings › Automation can have an agent review each PR that waits on your review. By default its review is a draft only you see.` },
  { id: 'own-review', places: ['pr', 'session'], says: says`Settings › Automation can have an agent on another model review the PRs your sessions open, and hand its review back to each one’s primary session.` },
  { id: 'pr-draft', places: ['pr', 'waiting'], says: says`A PR's Reviews tab shows your draft review as it will go, over everyone's. Edit or remove its comments there, then Approve or Comment to submit it.` },
  { id: 'pr-nudge', places: ['pr', 'session'], says: says`Nudge its session on updates, in a PR's menu, tells its primary session of reviews, failing checks and conflicts.` },
  { id: 'done-comes-back', places: ['pr', 'session'], says: says`Mark a PR's session done while it's in review: with its nudge on, a review or failing check that asks for work brings it back, until it's Archived.` },
  { id: 'team-settings', places: ['pr'], says: says`A repo's ${code('.codealong/config.toml')} shares its review and nudge settings with everyone who works on it, once merged.` },
  { id: 'pr-links', places: ['session', 'pr', 'working'], says: says`Point at a PR linked in a conversation to see where it stands: its review, checks and the sessions that worked on it.` },
  { id: 'quick-tab', places: QUICK_PANEL, says: says`${key('Tab')} on a session answers it in the waiting window; ${key('Alt+Enter')} opens it where it runs.` },
  { id: 'quick-start', places: QUICK_PANEL, says: says`${key('Cmd+Enter')} always starts a new session, with what you typed as its prompt.` },
  { id: 'quick-bot', places: QUICK_PANEL, says: says`Start a prompt with ${code('@')} and a bot's name to hand it to that bot, rather than start a new session.` },
  { id: 'show-started', places: QUICK_PANEL, says: says`The caret beside Start says whether Codealong's window comes up on a session as it starts, and ${key('Alt+Cmd+Enter')} does the other for one start.` },
  { id: 'quick-repo', places: QUICK_PANEL, says: says`${key('Cmd+T')} picks the repo a new session starts in, and ${key('Cmd+B')} the worktree in it: New worktree makes one for it.` },
  { id: 'incognito', places: ['board', 'quick'], says: says`The hat and glasses in a new session's box start it incognito: Codealong keeps it apart from your other sessions, your bots and your team.` },
  { id: 'quick-recall', places: QUICK_PANEL, says: says`${key('Up')} brings back what you typed before closing, then the prompts you sent before that.` },
  { id: 'quick-rows', places: QUICK_PANEL, says: says`${key('Cmd+1')} to ${key('Cmd+9')} do a row without going to it. ${key('Cmd+P')} narrows the list to one project, and ${key('Cmd+S')} to one type of thing: PRs or bots, say.` },
  { id: 'todos', places: ['board', 'quick', 'end'], says: says`A todo is work you mean to hand an agent. ${key('Enter')} on one in the quick panel gets a session ready for it.` },
  { id: 'todo-due', places: ['board', 'waiting', 'end'], says: says`A todo waits on you in the notch and the waiting window from the day it's due until a session takes it on: ${key('Cmd+Enter')} on its card starts one.` },
  { id: 'projects', places: BOARD, says: says`${key('Cmd+P')} switches project, ${key('Alt+Cmd+1')} to ${key('Alt+Cmd+9')} go straight to one, and ${key('Alt+Cmd+0')} shows them all.` },
  { id: 'team', places: BOARD, says: says`Team, in the sidebar, shares a project with teammates: each other's sessions, a todo list and channels. Start a team there, or join with a code.` },
  { id: 'new-window', places: BOARD, says: says`${key('Shift+Cmd+N')} opens another window on the project, with a view of its own.` },
  { id: 'saved-views', places: BOARD, says: says`Narrow a view with the filters in its View menu, then save it there under a name to come back to.` },
  { id: 'sidebar', places: BOARD, says: says`${key('Ctrl+Cmd+S')} opens the sidebar, with your bots, Team's channels and people and your other machines, and folds it back to a rail of icons and faces.` },
  { id: 'labels', places: BOARD, says: says`Labels, in a session's right-click menu, puts on it the labels todos wear. Double-click one on a row to see only the sessions with it.` },
  // Not `canvas`, which told of Canvas as a view of its own: whoever saw that sees this as new.
  { id: 'boards', places: BOARD, says: says`Boards, in Settings › Experimental, lay your work out on a map of what's related, in Kanban columns, or on a canvas you arrange.` },
  { id: 'preview', places: BOARD, says: says`Set preview URL…, in a worktree's right-click menu, gives it a globe that opens its app, green while its server runs.` },
  { id: 'clean-up', places: BOARD, says: says`Clean up worktree…, in a worktree's right-click menu, removes it only where nothing in it would be lost, and says why not.` },
  { id: 'ask-setup', places: ['board', 'quick', 'end'], says: says`Ask an agent for a bot, a schedule or a change to Codealong's settings, in a general chat say, and it sets that up for you.` },
  { id: 'schedules', places: ['board', 'end'], says: says`${key(VIEW_CHORDS.schedules)} shows Schedules: each starts a session, messages one or runs a command when its time comes or something happens, a deploy say.` },
  { id: 'spare-usage', places: ['board', 'end'], says: says`A schedule set to Spare usage runs when an account has much of its weekly limit left shortly before it resets, to use what would go to waste.` },
  { id: 'bots', places: ['board', 'end'], says: says`New bot, in the sidebar, keeps an agent going under a name, with notes, woken by schedules or what you send it. Drop a session there to make it one.` },
  { id: 'bot-helper', places: BOARD, says: says`Drag a session onto a bot, in the sidebar or Sessions, to make it the bot's helper: it reports to the bot, not you, until you pick Make it my own.` },
  { id: 'bot-desktop', places: BOARD, says: says`Drag a bot out of the sidebar to keep its face on the desktop. What it asks you pops up over it, to answer with a click.` },
  { id: 'close-stale', places: BOARD, says: says`File › Close stale terminals… lists the terminal tabs nothing was typed or printed in for a day or more, to close the ones you pick.` },
  { id: 'clean-up-worktrees', places: BOARD, says: says`File › Clean up worktrees… lists the worktrees unused for a week, to remove the ones with nothing to lose, naming what the rest hold.` },
  { id: 'close-idle', places: BOARD, says: says`File › Close idle sessions… closes the ones that sat idle for a day or more. Each conversation is kept, to resume.` },
  { id: 'usage', places: BOARD, says: says`Point at an account at the bottom of the window to see its limits and when they reset. Click it to start a session on it.` },
  { id: 'usage-window', places: BOARD, says: says`${key('Shift+Cmd+U')} opens Analytics. You can also click the heartbeat to compare what you paid with what your sessions would cost at API prices.` },
  { id: 'heartbeat', places: BOARD, says: says`The line at the end of the status bar beats with each model call. Its dot turns amber, then red, as this machine's CPUs, memory or disk run short.` },
  { id: 'queue-order', places: ['board', 'waiting', 'end'], says: says`Settings › Queue chooses which PRs and todos wait on you, in what order, and whether the longest wait or the most recent goes first.` },
  { id: 'sounds', places: ['board', 'end'], says: says`Settings › Sounds picks the sound for a session that needs you, a turn that ends and a review asked of you, or None.` },
  // Not `emblems`, the icons on colors these replaced: whoever saw that tip sees these as new.
  { id: 'emblem-kinds', places: BOARD, says: says`Session emblems, in Settings › Appearance, give each session an emoji a model picks or a picture an agent draws, so the ones side by side read apart.` },
  { id: 'emblem-prompt', places: ['board', 'working'], says: says`Drawn emblems follow a prompt of yours in Settings › Appearance: “Pixel art on a 16 by 16 grid”, say.` },
  { id: 'devices', places: BOARD, says: says`Link your other machines in Settings › Devices, and their sessions show here beside yours.` },
  { id: 'chrome-setup', places: BOARD, says: says`Agents can use the Chrome you have open. Settings › Accounts says what a Claude Code, Codex or Antigravity account needs for it, and helps set it up.` },
  { id: 'zoom', places: BOARD, says: says`${key('Cmd+=')} and ${key('Cmd+-')} make the windows bigger or smaller, and ${key('Cmd+0')} puts them back.` },
  { id: 'agents', places: ['board', 'session'], says: says`Agents can run the ${code('codealong')} command to list todos, message other sessions and start work.` },
  { id: 'terminal-run', places: ['board', 'session'], says: says`An agent can ask to run a command in your terminal, as you: a sign-in, say. Allow runs it under the session, and what it prints goes back.` },
  // Not `orchestrate`, which told of /codealong:orchestrate: whoever saw that sees this as new.
  { id: 'orchestrator', places: ['board', 'session', 'end', 'working'], says: says`A bot can keep watch over a project for you, woken when sessions or PRs there need a look. Pick the project under All settings, in its settings.` },
];

/** Whether a tip can show: a shortcut it names must be on and readable. */
export function tipShows(tip: Tip, shortcuts: TipShortcuts): boolean {
  return tip.says.every((p) => typeof p === 'string' || !('shortcut' in p) || shortcutLabel(shortcuts[p.shortcut]) !== null);
}

/** The tip to show at `place`: the first never shown, else the one shown longest ago. `shown` is
 *  the tips' ids, the latest shown last. None when the place has no tip that can show. */
export function nextTip(place: TipPlace, shown: readonly string[], shortcuts: TipShortcuts, tips: readonly Tip[] = TIPS): Tip | null {
  const here = tips.filter((t) => t.places.includes(place) && tipShows(t, shortcuts));
  const fresh = here.find((t) => !shown.includes(t.id));
  if (fresh) return fresh;
  let oldest: Tip | null = null;
  for (const t of here) if (!oldest || shown.indexOf(t.id) < shown.indexOf(oldest.id)) oldest = t;
  return oldest;
}

/** `shown` with `id` shown now: moved to the end, and only the ids of tips that still exist. */
export function shownNow(shown: readonly string[], id: string, tips: readonly Tip[] = TIPS): string[] {
  return [...shown.filter((x) => x !== id && tips.some((t) => t.id === x)), id];
}

/** A shortcut config.toml sets, as the keys a cap each: `Option+Cmd+/` is ⌥ ⌘ /. */
export function shortcutCaps(text: string | undefined): string[] {
  return shortcutKeys(text) ?? [];
}
