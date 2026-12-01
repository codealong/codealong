// Right-click menus for what Codealong lists (sessions, worktrees, PRs, todos), each built in one
// place so it reads the same wherever it's right-clicked: the main window's lists and panels, the
// floating bar's pills, the peek, the quick panel's rows, cards on the desktop. A window says
// what it can do (`SessionCan` and the others), and an item shows when the window can do it and
// the thing allows it, always in the same order. What works the same from every window (mark
// seen, snooze, quiet, close, mark done, archive, fork, move, pin to the desktop, copy) is done here, and
// says how it went through the window's `Report`: a toast in the main window, a note on the bar.
// Merge and done…, for a PR's primary session once the PR is ready to merge, asks first in the
// window's own dialog (ui/MergeDone.tsx), which merges it and has the engine mark the session
// done; what happens once it's confirmed (the window going on, saying how it went, the dialog
// back where GitHub refuses the merge) is here.

import { useEffect, useState } from 'react';
import { chromeProfiles, closeSession, desktopPins, expandAttachments, forkSession, getAccounts, inPreview, moveSession, moveSessionTo, onDesktopPins, openInChrome, openUrl, ownSessions, pinToDesktop, resumeSession, sessionCancel, sessionWindow, signIn, stopListening, switchSessionPlace, setPrNudge, setPrPrimary, setReusable, showQuick, unpinFromDesktop, type MergeDone, type MoveOptions, NONE_CHOSEN, type HelpersChosen } from './api';
import { moveSubmenuLabel, moveTargetsFor, type MoveFollow, type MoveTarget } from './handoff';
import { archiveAhead, asideAhead, doneAhead, labelAhead, quietAhead, raiseAhead, seenAhead, sendAhead, sentWorthSaying, snoozeAhead, unreadAhead } from './ahead';
import { copyText } from './clipboard';
import { showContextMenu, type MenuAction, type MenuGroup, type MenuImage, type MenuSpec } from './contextMenu';
import { shortOf } from './devices';
import { dueChoices } from './due';
import { count } from './format';
import { folderMenu, openInMenu, opensInEditor, terminalTarget, type AppIcons, type Apps } from './editors';
import { EDITS, HARNESS_WORD, MOVES_FOLDERS, renames } from './harness';
import { chromeLabel, openLabel } from './open';
import { asideable, closable, endedOnApiError, endedSignedOut, exitsItsOwnWay, seenable, stoppable, unfinished, unreadable, waitsInBackground } from './lanes';
import { chordPressed, QUEUE_CHORDS, type Key } from './queue';
import { AUTO_SNOOZE_CHORD, autoSnooze, autoSnoozeIn, reviewsSnoozeMenu, SNOOZE_CHORDS, snoozeChordIndex, snoozeChorded as timeChorded, snoozeMenu, type AutoSnooze } from './snooze';
import { rememberResumed, resumeAccount, resumedIn } from './start';
import { switchPlacesFor } from './switchPlace';
import { accountOf, startAccountsNow } from './startAccounts';
import { reviewChange, STATUSES, STATUS_WORD, todosPrompt, waitingChange, type TodoOp } from './todos';
import type { AccountInfo, ChromeProfile, DesktopPinned, Label, Lane, PathKind, Pr, PrItem, Profile, Schedule, Session, StartAccount, StartPlace, Started, Todo } from './types';
import { held as modsHeld } from './platform';
export { chordKeys, chordSigns } from './platform';
import type { MergeForm } from './merge';
import { mayApprove, prReady } from './prStatus';
import { errorText, type Report } from './report';
import { askToListen, voiceNow } from './listening';
import { orchestratorActions } from './orchestrators';

/** The editors installed here and their icons, for Open folder in and Open in. */
export interface Editors {
  apps: Apps;
  icons: AppIcons;
}

// The accounts in config.toml, for Move to: a menu is built at once, so they're read ahead, as a
// window loads this, and again as a session's actions are built for its menu or its panel (a
// minute apart at most), for the next to have an account added or signed in since.
let accounts: AccountInfo[] = [];
let accountsRead = -Infinity;

function readAccounts(): void {
  if (Date.now() - accountsRead < 60_000) return;
  accountsRead = Date.now();
  getAccounts().then(
    (list) => (accounts = list),
    () => {},
  );
}

readAccounts();

/** Groups of items, with a line between the ones that have any. */
function sections(...groups: MenuSpec[]): MenuSpec {
  return groups.filter((g) => g.length > 0).flatMap((g, i): MenuSpec => (i === 0 ? g : ['separator', ...g]));
}

function copyItem(label: string, text: string | null | undefined, what: string, report: Report): MenuAction | undefined {
  if (!text) return undefined;
  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => report.info(`Copied the ${what}.`),
      () => report.error(`Couldn't copy the ${what}.`),
    );
  return { label, run: () => void copy() };
}

/** Pin to desktop, or Remove from desktop once it's there: a card over every window (desktop.rs). */
export function desktopItem(ref: DesktopPinned['ref'], key: string, pinned: ReadonlySet<string>, report: Report): MenuAction {
  const on = pinned.has(`${ref}:${key}`);
  const act = () => (on ? unpinFromDesktop({ ref, key }) : pinToDesktop({ ref, key }));
  return { label: on ? 'Remove from desktop' : 'Pin to desktop', run: () => void act().catch((e: unknown) => report.error(errorText(e))) };
}

/** What's pinned to the desktop, as `ref:key`, kept up to date, for Pin to desktop in a
 *  window's menus. */
export function useDesktopPins(): ReadonlySet<string> {
  const [pins, setPins] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => {
    const take = (list: DesktopPinned[]) => setPins(new Set(list.map((p) => `${p.ref}:${p.key}`)));
    void desktopPins().then(take);
    return onDesktopPins(take);
  }, []);
  return pins;
}

/** Opens a worktree's PR on GitHub. */
function prItem(lane: Lane, report: Report): MenuAction | undefined {
  const pr = lane.pr;
  return pr ? { label: `Open PR #${pr.number} on GitHub`, run: () => void openUrl(pr.url).catch((e: unknown) => report.error(errorText(e))) } : undefined;
}

/** Reuse for new work, checked while the worktree takes one piece of work after another: new work
 *  in a repo starts in its reusable worktrees (quick.ts `startLaneIn`), from the quick panel's
 *  start row and Jev's suggestions alike. Only a repo's worktree in one of your projects
 *  can be (board::can_reuse), and only this device's is marked here. */
function reuseItem(lane: Lane, report: Report): MenuAction | undefined {
  if (lane.device || lane.project === 'Elsewhere' || lane.origin === 'folder') return undefined;
  const on = lane.reuse != null;
  return { label: 'Reuse for new work', checked: on, run: () => void setReusable(lane.id, !on).catch((e: unknown) => report.error(errorText(e))) };
}

/** Clean up worktree…, where the window has a dialog to confirm it in (`cleanUp`): enabled for
 *  the ones that can go with nothing in them lost (board.rs `cleanup`), else shown dimmed with
 *  why. Not shown for a worktree whose git isn't read yet, nor one on a Mac whose Codealong
 *  doesn't say. */
export function cleanUpItem(lanes: Lane[], cleanUp: ((lanes: Lane[]) => void) | undefined): MenuAction | undefined {
  const known = lanes.filter((l) => l.cleanup);
  if (!cleanUp || known.length === 0) return undefined;
  const ok = known.filter((l) => l.cleanup?.ok);
  if (ok.length > 0) return { label: lanes.length === 1 ? 'Clean up worktree…' : `Clean up ${count(ok.length, 'worktree')}…`, run: () => cleanUp(ok) };
  const why = lanes.length === 1 ? known[0].cleanup?.why : 'none can go';
  return { label: `${lanes.length === 1 ? 'Clean up worktree' : 'Clean up worktrees'} (${why})`, enabled: false, run: () => {} };
}

/** New session here…: the quick panel on the worktree, from any window. The panel starts
 *  sessions on this device, so another device's worktree needs a window that says otherwise. */
function newSessionItem(lane: Lane, run: (() => void) | undefined): MenuAction | undefined {
  if (!run && shortOf(lane.id)) return undefined;
  return { label: 'New session here…', run: run ?? (() => void showQuick({ laneId: lane.id, project: lane.project })) };
}

/** How a session, or a PR waiting on your review, left the list of what waits on you: the strip
 *  says it on the one gone on to (queue.ts `wentWords`). */
export type Left = 'marked seen' | 'set aside' | 'snoozed' | 'quieted' | 'closed' | 'done' | 'archived' | 'approved' | 'commented on' | 'changes requested' | 'review started' | 'merged' | 'started' | 'rescheduled';

export interface SessionCan {
  report: Report;
  /** Its open side conversation is answering, where the window hears of it (side.ts
   *  `useSideAnswering`): one that needs you for something marking it seen doesn't settle is set
   *  aside in Mark as seen's place, by its key (`aside`). */
  answering?: boolean;
  /** Opens one of its worktree's targets: the session where it lives, the folder in an editor. */
  open: (lane: Lane, target: string) => void;
  /** The terminal app's name, for Open in Ghostty where the worktree doesn't name the target. */
  terminal: string;
  /** Starts the menu with the session's name and worktree, where what was clicked doesn't say
   *  (a pill on the bar). */
  heading?: boolean;
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  /** Puts it back in the main window from the window it's kept in, which closes (kept.rs): in
   *  place of `reveal`, as the main window's panel leaves a kept session to its window. */
  putBack?: () => void;
  /** The sessions kept in windows of their own (kept.ts), for Open in its own window, which pops
   *  it out of the main window (kept.rs `pop_session`), or Show its window once it's out. Without
   *  it there's no such item. */
  windows?: ReadonlySet<string>;
  /** Answers it where this window does: the peek from the bar, the waiting window from the others. */
  reply?: () => void;
  editors?: Editors;
  /** New session here…, when it's more than the quick panel on the worktree. */
  newSession?: () => void;
  /** A terminal of Codealong's own under the session (terminals.ts `showTerminal`), where the
   *  window shows one and `[apps] run_in` keeps them in Codealong: it takes ⌃` from Open in your
   *  terminal app, which stays in the folder's menu. `has` says it has one already. */
  ownTerminal?: { run: () => void; has: boolean };
  /** Add to todo and Remove from todo, where the todos are (the main window). */
  todos?: MenuSpec;
  /** Asks for a new name, where this window asks (a sheet, the peek, the waiting window). */
  rename?: () => void;
  /** The board's worktrees, for Move to worktree, where the window has the board. */
  worktrees?: Lane[];
  /** Pins it to this window's own list (the main window's Pinned). */
  pin?: MenuAction;
  /** What's on the desktop, as `ref:key`, for Pin to desktop. Without it there's no such item. */
  desktop?: ReadonlySet<string>;
  /** Archives or unarchives it, where that does more (an undo in the main window). */
  archive?: (archived: boolean) => void;
  /** Says what Mark as done did with a way back, where the window has one (the main window's
   *  Undo, which unarchives it). Elsewhere the session leaving the list says it was done, and
   *  `report` says only what didn't go as asked: a terminal left open, say. */
  undoDone?: (message: string) => void;
  /** It left the list it was picked from, and how: the peek goes away, the waiting window's queue
   *  and the notch's go on to the next. */
  left?: (done: Left) => void;
  /** It left (`left`), but what it left for didn't happen after all: Merge and done's merge was
   *  refused. It comes round again where the window goes through what waits, the window back on
   *  it where it shows nothing else, and the window says `why` where it isn't null (null: the
   *  dialog, back in front of you, says it). Without it, `report` says why. */
  failed?: (why: string | null) => void;
  /** It's moving, and `copy` resolves to the copy's key when known immediately, `{ kind: 'origin' }`
   *  when the move succeeded asynchronously (matched on the board by `origin.key`), or `null` when
   *  it moved as itself or failed. The window keeps it open meanwhile and then switches to the copy
   *  in place (Sessions, Peek, Kept, Notch, Waiting). Without this, a session that leaves a copy
   *  has left the list, as an archived one has. Edit from here says the same of its copy. */
  moving?: (copy: Promise<MoveFollow>) => void;
  /** Add to board, and Remove from board on the board it's on, where the window has boards. */
  boards?: MenuSpec;
  /** Toggle items in Sessions to show or hide finished helpers, headless runs and answered side
   *  conversations under a session's row (rowSignal.ts `relatedMenuItems`). */
  related?: MenuSpec;
  /** The labels todos wear, for Labels, where the window has them. Without them it offers only
   *  the ones the session wears, to take off. */
  labels?: readonly Label[];
  /** The board's PRs, and this window's dialog that asks before Merge and done… merges a PR
   *  and marks its primary session done (ui/MergeDone.tsx). Without it there's no such item.
   *  `ask` opens the dialog, and says whether it's surely in front of you: the main window's is,
   *  over whatever it shows, unless another dialog was up; a card's may have gone on or been put
   *  away since you asked, so a refused merge it brings back is said where the window says things
   *  too. */
  mergeDone?: { prs: readonly PrItem[]; ask: (ask: MergeDoneAsk) => boolean };
  /** This window's dialog that asks, as a session is marked done, what becomes of its helpers
   *  whose work isn't over (ui/DoneHelpers.tsx), and the worktrees it finds them in. Without it
   *  they're made sessions of your own without asking, as the engine does when it isn't told
   *  (actions.rs `finish_helpers`). */
  doneHelpers?: DoneHelpersCan;
  /** Shows the main window's keys beside the actions they run (`KEYS`), or its chords (`CHORDS`)
   *  where letters alone do nothing (Sessions). */
  keys?: boolean | 'chords';
}

/** Where a `SessionCan` is made, and what each place passes of it. Every capability but `report`,
 *  `open` and `terminal` is optional, so one a window leaves out compiles and its menu item is
 *  quietly gone there: each place writes its own `satisfies CanIn<…>`, which holds it to its
 *  list here both ways, and menus.test.ts says which windows pass each capability. A card's
 *  menu is its window's part and the card's (`card`): the window's part for the session shown,
 *  or its part for another one the card's header names (the waiting window's is the same for
 *  both). The waiting window's menu for a session a PR's or a todo's card names, or a
 *  conversation there links, is its part and `waitingNamed`. */
export const SESSION_CAN = {
  /** The main window's lists and panels (mainCan.ts). */
  main: ['report', 'keys', 'open', 'terminal', 'editors', 'newSession', 'ownTerminal', 'todos', 'pin', 'desktop', 'windows', 'rename', 'worktrees', 'archive', 'undoDone', 'left', 'failed', 'mergeDone', 'doneHelpers', 'moving', 'boards', 'related', 'labels'],
  /** A row of the quick panel (ui/Quick.tsx). */
  quick: ['doneHelpers', 'report', 'open', 'terminal', 'reveal', 'reply', 'rename', 'labels', 'worktrees', 'editors', 'desktop'],
  /** A pill on the floating bar (ui/Bar.tsx). */
  bar: ['report', 'open', 'terminal', 'heading', 'reveal', 'reply', 'rename', 'editors', 'desktop', 'left'],
  /** A card on the desktop, and a session's line on one (ui/DesktopPin.tsx). */
  desktop: ['report', 'open', 'terminal', 'reveal', 'reply', 'rename', 'editors', 'desktop'],
  /** A session linked in a conversation the peek or the notch shows (ui/cardHost.ts). The waiting
   *  window's links have its own menu (`waitingNamed`). */
  link: ['report', 'open', 'terminal', 'reveal', 'editors', 'desktop', 'left', 'labels'],
  /** A session a PR's card names in the notch (ui/NotchReview.tsx), and one a todo's does
   *  (ui/NotchTodo.tsx). */
  notchReview: ['report', 'open', 'terminal', 'reveal', 'editors', 'desktop'],
  notchTodo: ['report', 'open', 'terminal', 'reveal', 'editors', 'desktop'],
  /** What a session's card adds to its window's part, in every window that shows one
   *  (ui/SessionCard.tsx). */
  card: ['terminal', 'editors', 'desktop', 'pin', 'mergeDone', 'doneHelpers', 'labels', 'answering', 'ownTerminal', 'keys'],
  /** The windows' parts for the card they show: the waiting window's (ui/Waiting.tsx), the
   *  notch's (ui/NotchSession.tsx) and the peek's (ui/Peek.tsx). */
  waiting: ['report', 'open', 'reveal', 'reply', 'rename', 'left', 'failed', 'moving', 'worktrees'],
  notch: ['report', 'open', 'reveal', 'rename', 'left', 'failed', 'moving'],
  peek: ['report', 'open', 'reveal', 'putBack', 'rename', 'left', 'moving'],
  /** The notch's part, and the peek's, for another session their card's header names (one it
   *  came from, or that came of it): it shows in Codealong, and what's done to it leaves the
   *  window on the session it shows. */
  notchNamed: ['report', 'open', 'reveal'],
  peekNamed: ['report', 'open', 'reveal'],
  /** What the waiting window adds to its part for a session a PR's or a todo's card names, or a
   *  conversation shown there links. */
  waitingNamed: ['terminal', 'editors', 'desktop', 'labels', 'doneHelpers'],
} as const satisfies Record<string, readonly (keyof SessionCan)[]>;

/** A place a `SessionCan` is made (`SESSION_CAN`). */
export type CanPlace = keyof typeof SESSION_CAN;

/** What the place `P` passes of a `SessionCan`: each capability on its list and no other. One may
 *  still be missing for a session (a window that has no board yet has no worktrees to move it
 *  to), which the place says by passing undefined. */
export type CanIn<P extends CanPlace> = { [K in (typeof SESSION_CAN)[P][number]]-?: SessionCan[K] };

/** A window's part in asking what becomes of helpers as their session is marked done
 *  (`SessionCan.doneHelpers`): the board's worktrees, and its dialog. */
export interface DoneHelpersCan {
  lanes: readonly Lane[];
  ask: (ask: DoneHelpersAsk) => void;
}

/** What the dialog asks about: the sessions being marked done, their helpers whose work isn't
 *  over, and what comes of the answer (`end`: those helpers end with them, their work stopped;
 *  else they're made sessions of your own). Cancelled, nothing is done. */
export interface DoneHelpersAsk {
  sessions: Session[];
  helpers: Session[];
  then: (end: boolean) => void;
}

/** The helpers of the sessions `keys` names whose work isn't over (lanes.ts `unfinished`), in
 *  `lanes`, at any depth (the helpers those started too), each once (not where it visits) and
 *  not one marked done with them: at work, or waiting on you. Mark as done asks about these,
 *  and about no others: a helper whose work is over ends with its session, as the review it did
 *  is done. Ending one ends those under it, so each is shown (`helpersChosen`). The engine sorts
 *  them so (actions.rs `finish_helpers`). */
export function unfinishedHelpers(lanes: readonly Lane[], keys: readonly string[]): Session[] {
  const all = lanes.flatMap((l) => l.sessions).filter((h) => !h.visitor && !h.archived);
  const seen = new Set(keys);
  const parents = [...keys];
  const out: Session[] = [];
  for (let parent = parents.shift(); parent !== undefined; parent = parents.shift()) {
    for (const h of all) {
      if (h.helper?.parent !== parent || seen.has(h.key)) continue;
      seen.add(h.key);
      if (unfinished(h)) out.push(h);
      parents.push(h.key);
    }
  }
  return out;
}

/** Marks done as `go` does, once a window has asked what becomes of the helpers of `sessions`
 *  whose work isn't over, where there are any and the window has its dialog (`doneHelpers`):
 *  with the keys of those you chose to end, so the engine ends those and no others, one that
 *  came since the dialog showed among them. */
function askingOfHelpers(sessions: Session[], doneHelpers: DoneHelpersCan | undefined, go: (helpers: HelpersChosen) => void) {
  const helpers = doneHelpers ? unfinishedHelpers(doneHelpers.lanes, sessions.map((s) => s.key)) : [];
  if (doneHelpers && helpers.length > 0) return doneHelpers.ask({ sessions, helpers, then: (end) => go(helpersChosen(doneHelpers.lanes, helpers, end)) });
  go(NONE_CHOSEN);
}

/** The helpers shown, chosen to make your own, or to end (`end`), and with them the helpers
 *  they started in turn, at any depth: their work was for those, and the engine would otherwise
 *  make the unfinished ones yours as they end. */
export function helpersChosen(lanes: readonly Lane[], helpers: readonly Session[], end: boolean): HelpersChosen {
  const keys = helpers.map((h) => h.key);
  if (!end) return { end: [], keep: keys };
  const all = lanes.flatMap((l) => l.sessions).filter((h) => !h.visitor && !h.archived);
  for (let i = 0; i < keys.length; i++) {
    for (const h of all) if (h.helper?.parent === keys[i] && !keys.includes(h.key)) keys.push(h.key);
  }
  return { end: keys, keep: [] };
}

/** What a window's Merge and done… dialog asks about: the session, the PR it's the primary
 *  session of, and what comes of it once confirmed. */
export interface MergeDoneAsk {
  lane: Lane;
  session: Session;
  pr: PrItem;
  /** Brought back after GitHub refused the merge: the commit as it was written, and why. */
  refused?: { commit: MergeForm; why: string };
  /** Its helpers whose work isn't over (`unfinishedHelpers`), where the window can find them:
   *  the dialog offers to end them too, as Mark as done asks (`doneHelpers`), and `choose` says
   *  what that names (`helpersChosen`). */
  helpers?: Session[];
  choose?: (end: boolean) => HelpersChosen;
  /** Confirmed, and the dialog has gone: `merging` merges the PR and has the engine mark the
   *  session done with it (ahead.ts `mergeDoneAhead`), `merged` what to say once it has, the
   *  commit as written for the dialog to come back with where GitHub refuses it. */
  then: (merging: Promise<MergeDone>, merged: string, commit: MergeForm) => void;
}

/** The PR that Merge and done… merges for `s`: the first it's the primary session of (board.rs
 *  `pr_primary`, the one told of what happens on it) that GitHub says is ready to merge. None for
 *  an archived session, which is done with already, nor for one that took a PR over from a helper
 *  it started (`takenOver`), picked since or not: its own work isn't the PR's, so merging that PR
 *  doesn't make it done, and the PR waits on you by itself (`waitsToMerge`). The engine goes by the
 *  same (board.rs `merge_waits`). */
export function mergesWith(prs: readonly PrItem[], s: Pick<Session, 'key' | 'archived'>): PrItem | undefined {
  return s.archived ? undefined : prs.find((p) => p.primary === s.key && !p.takenOver && prReady(p));
}

/** A session's actions by name, each once: the menu lays them out (`sessionMenu`), a header
 *  shows a few as buttons (SessionHeader.tsx), and the main window's keys run some (`KEYS`). An
 *  action is missing when the window can't do it or the session doesn't allow it, so the rule for
 *  when each applies is here and nowhere else. */
export interface SessionActions {
  /** For an orchestrator's session (orchestrators.ts `orchestratorActions`): it looks now, or its
   *  session starts afresh from its notes. Turning it off is its `done`. */
  look?: MenuAction;
  fresh?: MenuAction;
  /** Where it lives: missing for one on another device, which opens on its own Mac. */
  open?: MenuAction;
  /** A session on this Mac that isn't running: each place its account's sessions go on in, on
   *  the account's own model (its box picks another). */
  resume?: MenuGroup;
  /** Moves a running or Codealong-hosted session to another place (terminal, Codealong, etc.). */
  runIn?: MenuGroup;
  /** A new terminal in its folder, on this Mac (⌃`): `ownTerminal` where the session has terminals
   *  of Codealong's own, else the terminal app's, which the menu has as the first of `folder`. */
  terminal?: MenuAction;
  folder?: MenuAction | MenuGroup;
  /** Its terminal of Codealong's own, in the drawer under it: shown, or a new one (⌃`). */
  ownTerminal?: MenuAction;
  pr?: MenuAction;
  chrome?: MenuAction;
  /** Open in main window, or from the window it's kept in, Put back in main window. */
  reveal?: MenuAction;
  /** Open in its own window, out of the main window's panel, or Show its window once it's out. */
  window?: MenuAction;
  reply?: MenuAction;
  newSession?: MenuAction;
  fork?: MenuAction;
  /** Edit from here: a copy goes on from just before your prompt at `cursor`, `prompt` (your
   *  edit) in its place (start.rs `fork_from`); the session stays as it was. A prompt's own menu
   *  offers it (SessionThread.tsx), and its dialog asks for the edit (EditFrom.tsx). */
  edit?: (cursor: number, prompt: string) => void;
  move?: MenuAction | MenuGroup;
  /** To another worktree on this Mac, or a chat of its own, as itself. */
  moveFolder?: MenuGroup;
  /** The move a usage limit's stop suggests: to the account with room (`Session.limit`). */
  moveOn?: MenuAction;
  /** The accounts `move` goes to, for a window that asks which first (MoveAccount.tsx). */
  moveAccounts?: AccountMoves;
  /** A turn that was cut off goes on where its account's last session did, told to carry on
   *  (`Session.cutOff`, start.rs `CARRY_ON`). */
  carryOn?: MenuAction;
  /** A turn an API error ended goes again: the session is sent `TRY_AGAIN` as if you'd typed it
   *  (`Session.apiError`). Try now where Codealong carries it on by itself once its API can be
   *  reached (`ConnectionLost.continues`). */
  tryAgain?: MenuAction;
  /** Opens a terminal that signs its account in (`signInTo`), for a turn its account's sign-in was
   *  turned down for (`Session.signedOut`), on this Mac. */
  signIn?: MenuAction;
  stop?: MenuAction;
  /** Listen…, which asks what to listen to and what for, or Stop listening while it hears
   *  (listen.rs): for a session on this Mac, while voice is turned on. */
  listen?: MenuAction;
  rename?: MenuAction;
  seen?: MenuAction;
  /** Set aside until its side conversation answers, for one that needs you for something marking
   *  it seen doesn't settle (lanes.ts `asideable`): what ⌘E does while one answers, in Mark as
   *  seen's place (`SessionCan.answering`). */
  aside?: MenuAction;
  /** ⌘⏎ in its side conversation's box (SessionReply.tsx): asks with `ask`, which says whether
   *  the copy took the question, and takes the session out of what waits on you until the side
   *  conversation answers. A finished turn, or a reply that asks you something, goes on as Mark as
   *  seen does, and is asked `seen`: the engine marks it seen as of the question once the copy has
   *  it, so its answer brings it back however late the mark is taken (board.rs
   *  `apply_side_answer`, actions.rs `side_ask`), and one the copy didn't take stays Your turn.
   *  One that needs you for something else is set aside once the copy has the question, which the
   *  engine holds it for (`aside_holds`). Any other is only asked, as ⌘⏎ in its own box only
   *  sends. */
  askAside: (ask: (seen: boolean) => Promise<boolean>) => void;
  /** Your turn again, until it's seen or prompted: for one whose turn you've seen. */
  unread?: MenuAction;
  pin?: MenuAction;
  desktop?: MenuAction;
  /** Move to top, or Back in line once it's there: every queue goes to it first until you take
   *  it up (board.rs `apply_raise`). */
  raise?: MenuAction;
  snooze?: MenuGroup;
  /** The auto-snooze choice for this session (snooze.ts `autoSnooze`), shown on its split Snooze button. */
  autoSnooze?: AutoSnooze;
  /** Snoozes an unsnoozed session until a specific time (e.g. when its account's limit lifts). */
  snoozeUntil?: (until: number) => void;
  /** Quiet, checked while it is: its turns don't wait on you, only what needs you does, until
   *  it's unchecked (board.rs `apply_quiet`). */
  quiet?: MenuAction;
  /** A helper (Session.helper) made a session of your own, for good: listed and waiting on you
   *  as any of yours. */
  own?: MenuAction;
  /** Its labels: each one checked while it wears it (`labelsMenu`). */
  labels?: MenuGroup;
  /** Puts labels on it and takes others off, by name (ahead.ts `labelAhead`), from the labels
   *  todos wear: its header's chips and their picker (SessionHeader.tsx `SessionLabels`). Missing
   *  where the window doesn't have the labels. */
  relabel?: { labels: readonly Label[]; run: (add: Label[], remove: string[]) => void };
  close?: MenuAction;
  /** Done with it: it ends as far as Codealong can end it, and is marked seen and archived. */
  done?: MenuAction;
  /** Merge #N and done…: it's the primary session of a PR that's ready to merge (`mergesWith`).
   *  The window's dialog asks first and merges it, and then the engine marks it done as Mark as
   *  done does, work under way ended too, since the dialog said it would be. */
  mergeDone?: MenuAction;
  /** None for an orchestrator's session, which is turned off instead (`done`). */
  archive?: MenuAction;
  copyId: MenuAction;
  copyResume?: MenuAction;
}

/** Where a session can move or hand off to under another account (same harness or another provider). */
export interface AccountMoves {
  /** The other accounts, signed in and on (same harness first, then other providers). */
  to: string[];
  /** Each target account with its harness and whether it takes the native lossless fast path. */
  targets: MoveTarget[];
  /** The one a usage limit's stop has room on (`moveOn`). */
  suggested: string | null;
  /** The copy is told to carry on where a usage limit stopped it (actions.rs `move_session`). */
  goesOn: boolean;
  run: (to: string, opts?: MoveOptions) => void;
}

/** What Try again sends a session whose turn an API error ended, as yours (`tryAgain`): it says
 *  why, whether or not the harness hands its agent the error. */
export const TRY_AGAIN = 'Your last turn ended on an API error. Try again, carrying on where you left off.';

/** Opens a terminal on this Mac that signs `account` in, with its harness's own sign-in (engine/handle.rs
 *  `sign_in`), and says so. The usage bar's chip, a signed-out session's Sign in and `/login` in
 *  its box all go this way. */
export function signInTo(account: string): Promise<string> {
  return signIn(account).then(() => `Signing in to ${account} in your terminal.`);
}

export function sessionActions(lane: Lane, s: Session, can: SessionCan): SessionActions {
  readAccounts();
  const { report } = can;
  const here = !shortOf(s.key);
  const busy = <T>(label: string, work: Promise<T>) => (report.busy ? report.busy(label, work) : work);
  const said = (label: string, work: Promise<string | null | undefined | void>) =>
    busy(label, work)
      .then((words) => words && report.info(words))
      .catch((e: unknown) => report.error(errorText(e)));
  const settle = (done: Left) => (act: Promise<unknown>) => {
    can.left?.(done);
    act.catch((e: unknown) => report.error(errorText(e)));
  };
  const fork = () =>
    busy(`Forking ${s.title}…`, forkSession(s.key))
      .then((started) => {
        if (started?.message) report.info(started.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  // A window that follows the session shows the copy once it's listed, as it does a moved one's.
  const edit = (cursor: number, prompt: string) => {
    const copy: Promise<MoveFollow> = busy(`Forking ${s.title}…`, forkSession(s.key, { prompt, from: cursor })).then((started) => {
      if (started?.message) report.info(started.message);
      return started?.key ? { kind: 'key', key: started.key } : null;
    });
    can.moving?.(copy.catch(() => null));
    copy.catch((e: unknown) => report.error(errorText(e)));
  };
  // A session that moves out is archived, and the copy that goes on in its place is what a window
  // that follows it shows (`moving`), either by exact key or asynchronously by `origin.key`;
  // elsewhere, it has left the list. `leaves` says whether it goes even when the move names no
  // copy upfront. Moving, it offers no other move (`movedHere`).
  const moved = (label: string, work: () => Promise<Started | null>, leaves: boolean) => {
    if (movedHere.has(s.key)) return;
    movedHere.add(s.key);
    const copy: Promise<MoveFollow> = busy(label, work()).then((started) => {
      const key = started?.key && started.key !== s.key ? started.key : null;
      if (!key && !leaves) movedHere.delete(s.key);
      if ((leaves || key) && !can.moving) can.left?.('archived');
      if (started?.message) report.info(started.message);
      return key ? { kind: 'key', key } : leaves ? { kind: 'origin' } : null;
    });
    can.moving?.(copy.catch(() => null));
    copy.catch((e: unknown) => {
      movedHere.delete(s.key);
      report.error(errorText(e));
    });
  };
  // One that moved already goes on as its copy, which the engine says (`Session.movedTo`) from
  // whichever window or command moved it, and across relaunches; `movedHere` covers the moment
  // between the click and the board that says so.
  const movable = here && !movedHere.has(s.key) && !s.visitor && !s.movedTo;
  // Any signed-in, enabled account on this Mac can receive a move or cross-provider handoff.
  const moveTargets = movable ? moveTargetsFor(s, accounts) : [];
  const moveTo = moveTargets.map((t) => t.account);
  const move = (to: string, opts?: MoveOptions) => {
    if (opts?.keep) {
      void busy(`Handing off ${s.title} to ${to}…`, moveSession(s.key, to, opts))
        .then((started) => {
          if (started?.message) report.info(started.message);
        })
        .catch((e: unknown) => report.error(errorText(e)));
      return;
    }
    moved(`Moving ${s.title} to ${to}…`, () => (opts ? moveSession(s.key, to, opts) : moveSession(s.key, to)), true);
  };
  const moveItem = (to: string, label: string): MenuAction => ({ label, run: () => move(to) });
  // Another folder: it's closed where it runs and goes on there as itself, so it stays on the
  // lists it's on, unless its harness copied it.
  const moveFolder = (to: Lane) => moved(`Moving ${s.title} to ${to.startsChats ? 'a chat of its own' : to.callsign}…`, () => moveSessionTo(s.key, to.id), false);
  // One that isn't running goes on where its account's sessions can (start.rs `resume`), as its
  // box offers, where there's more than the terminal Open resumes it in.
  const resumeTo = here && !s.live && !s.hosted && s.surface === 'cli' ? resumePlaces(s) : [];
  const cutOff = s.cutOff != null && s.status !== 'working';
  const carryTo = carriesOnIn(s);
  const tryAgain = () => {
    const to = goesOnIn(s);
    if (to) rememberResumed(s.account, to.place);
    const resume = to && { place: to.place, model: null, effort: null };
    return said(`Trying ${s.title} again…`, sendAhead(s, TRY_AGAIN, { resume }).then((sent) => (sentWorthSaying(sent) ? sent.message : null)));
  };
  const resume = (to: StartAccount['places'][number]) =>
    busy(`Resuming ${s.title}…`, resumeSession(s.key, { place: to.place, model: null, effort: null }))
      .then((sent) => {
        rememberResumed(s.account, to.place);
        report.info(sent.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  const placeSwitch = here ? switchPlacesFor(s, accountOf(startAccountsNow(), s)) : null;
  const runInTo = placeSwitch ? placeSwitch.places.filter((p) => p.place !== placeSwitch.current) : [];
  const runIn = (to: StartAccount['places'][number]) =>
    busy(`Moving ${s.title} to ${to.label}…`, switchSessionPlace(s.key, to.place))
      .then((sent) => {
        rememberResumed(s.account, to.place);
        report.info(sent.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  // Only a session Codealong can close and open again in a terminal moves: not an app's, nor one
  // Codealong runs itself.
  const movesFolders = movable && !!s.resumeCommand && MOVES_FOLDERS.includes(s.harness) && s.surface === 'cli' && !s.hosted && !s.visitor;
  // A session a usage limit stopped is told to go on where it moves (actions.rs), so it says so.
  const goesOn = s.limit && s.status !== 'working' ? ' and go on' : '';
  const suggested = s.limit?.moveTo && moveTo.includes(s.limit.moveTo) && goesOn ? s.limit.moveTo : null;
  const archive = can.archive ?? ((archived: boolean) => (archived ? settle('archived')(archiveAhead(s.key, true)) : void archiveAhead(s.key, false).catch((e: unknown) => report.error(errorText(e)))));
  // Work under way holds it, and Mark as done again soon after ends that too. A session that's
  // working is held here; one that left a command or agents running in the background, by the
  // engine, which says which.
  const holds = (why: string) => {
    holding.set(s.key, Date.now());
    report.info(`${why} ${DONE_AGAIN}`);
  };
  const done = () => {
    const stop = held(s.key, Date.now());
    if (!stop && s.status === 'working' && !waitsInBackground(s)) return holds(`“${s.title}” is still working.`);
    askingOfHelpers([s], can.doneHelpers, (endHelpers) => {
      can.left?.('done');
      busy(`Wrapping up ${s.title}…`, doneAhead(s.key, stop, undefined, endHelpers))
        .then((r) => {
          if (!r.done) holds(r.message);
          else if (can.undoDone) can.undoDone(r.message);
          else if (r.noted) report.info(r.message);
        })
        .catch((e: unknown) => report.error(errorText(e)));
    });
  };
  // Merged from the window's dialog and marked done with it, ahead of GitHub: the session has left
  // as the dialog goes, and the window goes on, as from Mark as done. How it went is said as Mark
  // as done says it, so a floating window says only what didn't go as asked. A merge GitHub
  // refuses brings the dialog back with the commit as it was written and why (MergeDone.tsx
  // `useMergeDone` says where), the session as it was and round again (`failed`); where the
  // dialog isn't surely in front of you, the window says why too.
  const askMerge = (pr: PrItem, refused?: MergeDoneAsk['refused']): boolean => {
    const lanes = can.doneHelpers?.lanes ?? [];
    const helpers = unfinishedHelpers(lanes, [s.key]);
    return can.mergeDone?.ask({ lane, session: s, pr, refused, helpers, choose: (end) => helpersChosen(lanes, helpers, end), then: afterMerge(pr) }) ?? false;
  };
  const afterMerge = (pr: PrItem) => (merging: Promise<MergeDone>, merged: string, commit: MergeForm) => {
    can.left?.('done');
    merging.then(
      (d) => {
        const said = d.note ?? merged;
        const r = d.done;
        if (!r?.done) return report.error(`${said} ${r?.message ?? d.doneError ?? ''}`.trim());
        const message = `${said} ${r.message}`;
        if (can.undoDone) can.undoDone(message);
        else if (r.noted || d.note != null) report.info(message);
      },
      (e: unknown) => {
        const why = errorText(e);
        const inFront = askMerge(pr, { commit, why });
        const words = inFront ? null : `${why} “${s.title}” isn’t done.`;
        if (can.failed) can.failed(words);
        else if (words) report.error(words);
      },
    );
  };
  const merges = can.mergeDone && mergesWith(can.mergeDone.prs, s);
  const aside = asideable(s) ? { label: 'Set aside until its side conversation answers', run: () => settle('set aside')(asideAhead([s.key])) } : undefined;
  // An orchestrator's own (orchestrators.ts), on the Mac it runs on, where its schedule is: another
  // machine's is turned off there, and isn't marked done or archived from here either, which would
  // only have its next look start another.
  const orchestrating = s.visitor || lane.device ? {} : orchestratorActions(s, report);
  const turnOff = orchestrating.turnOff && { ...orchestrating.turnOff, run: () => (can.left?.('done'), orchestrating.turnOff?.run()) };
  const askAside = (ask: (seen: boolean) => Promise<boolean>) => {
    if (aside) return void ask(false).then((asked) => asked && aside.run());
    if (!seenable(s)) return void ask(false);
    can.left?.('marked seen');
    // Seen at once here; not asked, it's back as it was and comes round again, its box or the
    // window having said why.
    void seenAhead([s.key], () => ask(true).then((asked) => (asked ? null : Promise.reject(new Error('Not asked'))))).catch(() => can.failed?.(null));
  };
  const ownTerminal = can.ownTerminal && { label: can.ownTerminal.has ? 'Show terminal' : 'New terminal', run: can.ownTerminal.run };
  const now = Date.now();
  const auto = s.archived || s.orchestrator ? undefined : autoSnooze(s, lane.pr, now);
  return {
    // One on another device opens on its own Mac (peerfeed.rs `shareable`): Open in main window reads it.
    open: s.openTarget ? { label: openLabel(lane, s, can.terminal), run: () => can.open(lane, s.openTarget) } : undefined,
    resume: resumeTo.length > 1 ? { label: cutOff ? 'Carry on in' : 'Resume in', items: resumeTo.map((to) => ({ label: to.label, run: () => void resume(to) })) } : undefined,
    runIn: runInTo.length > 0 ? { label: 'Run in', items: runInTo.map((to) => ({ label: to.label, enabled: !placeSwitch?.busy, run: () => void runIn(to) })) } : undefined,
    terminal: ownTerminal ?? (opensInEditor(lane) ? { label: `Open folder in ${can.terminal}`, run: () => can.open(lane, terminalTarget(s.key)) } : undefined),
    folder: can.editors && opensInEditor(lane) ? item(folderMenu(can.editors.apps, can.editors.icons, (id) => can.open(lane, id), { name: can.terminal, key: s.key, accelerator: can.keys && !ownTerminal ? CHORDS.terminal : undefined })) : undefined,
    ownTerminal,
    pr: prItem(lane, report),
    // Its tab in Chrome, in whichever profile's window has it; Chrome here, so not for a session
    // on another device.
    chrome: here && s.chrome ? { label: chromeLabel(s.chrome), run: () => can.open(lane, `s|${s.key}|chrome`) } : undefined,
    reveal: can.putBack ? { label: 'Put back in main window', run: can.putBack } : can.reveal && { label: 'Open in main window', run: can.reveal },
    // The window the peek's Keep makes, beside the window asking: it takes the keyboard, so you go
    // on there.
    window: can.windows ? { label: can.windows.has(s.key) ? 'Show its window' : 'Open in its own window', run: () => void sessionWindow(s.key, true).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    reply: can.reply && { label: 'Reply here', run: can.reply },
    newSession: newSessionItem(lane, can.newSession),
    // Forks open in a terminal, where only sessions that resume in one can go.
    fork: s.resumeCommand ? { label: 'Fork in terminal', run: () => void fork() } : undefined,
    edit: EDITS.includes(s.harness) ? edit : undefined,
    move:
      moveTargets.length > 1
        ? { label: `Move${goesOn} to`, items: moveTargets.map((t) => moveItem(t.account, moveSubmenuLabel(t, s.harness, suggested))) }
        : moveTargets.length === 1
          ? moveItem(moveTargets[0].account, `Move to ${moveSubmenuLabel(moveTargets[0], s.harness, null)}${goesOn}`)
          : undefined,
    moveFolder: movesFolders ? folderMoves(lane, can.worktrees ?? [], (to) => void moveFolder(to)) : undefined,
    moveOn: suggested ? moveItem(suggested, `Move to ${suggested} and go on`) : undefined,
    moveAccounts: moveTargets.length > 0 ? { to: moveTo, targets: moveTargets, suggested, goesOn: !!goesOn, run: move } : undefined,
    carryOn: carryTo ? { label: 'Carry on', run: () => void resume(carryTo) } : undefined,
    // Sent as the box sends it, shown in the conversation at once; what happened is said only
    // where it's news (opened to paste, say). One that isn't running goes on where Carry on would
    // take it.
    tryAgain: endedOnApiError(s) && !s.archived ? { label: s.connectionLost?.continues ? 'Try now' : 'Try again', run: () => void tryAgain() } : undefined,
    // Its account is on this Mac only when it is.
    signIn: here && endedSignedOut(s) ? { label: 'Sign in', run: () => void said(`Signing in to ${s.account}…`, signInTo(s.account)) } : undefined,
    // The session carries on, waiting for you.
    stop: stoppable(s) ? { label: 'Stop turn', run: () => void said(`Stopping ${s.title}…`, sessionCancel(s.key)) } : undefined,
    listen: listenItem(lane, s, report),
    rename: can.rename && renames(s) ? { label: 'Rename…', run: can.rename } : undefined,
    seen: seenable(s) ? { label: 'Mark as seen', run: () => settle('marked seen')(seenAhead([s.key])) } : can.answering ? aside : undefined,
    aside,
    askAside,
    // It joins what waits on you rather than leaving it, so a window working through that stays.
    unread: unreadable(s) ? { label: 'Mark as unread', run: () => void unreadAhead([s.key]).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    // An orchestrator's session leads Sessions on its own, and is quiet unless it asks you
    // something: pinning or snoozing it would change nothing.
    pin: s.archived || s.orchestrator ? undefined : can.pin,
    desktop: !s.archived && can.desktop ? desktopItem('session', s.key, can.desktop, report) : undefined,
    // Kept on the Mac it runs on, so it's first on every device. It joins the top of what waits
    // on you rather than leaving it, so a window working through that stays.
    raise: s.archived ? undefined : { label: s.raised ? 'Back in line' : 'Move to top', run: () => void raiseAhead([s.key], !s.raised).catch((e: unknown) => report.error(errorText(e))) },
    // On the Mac it runs on, which keeps it, so it's snoozed on every device. Auto snooze is
    // offered first on ⇧⌘H, followed by the manual times.
    snooze: auto ? snoozeMenu([s.key], now, { until: s.snoozedUntil, forRoom: s.snoozedForRoom, wake: s.snoozedWake, auto, onDone: settle('snoozed'), chords: !!can.keys }) : undefined,
    autoSnooze: auto,
    snoozeUntil: s.archived || s.orchestrator || s.snoozedUntil ? undefined : (until: number) => settle('snoozed')(snoozeAhead([s.key], until)),
    // Kept on the Mac it runs on too. Quieted, a turn that ended leaves what waits on you, and a
    // window working through that goes on; one that needs you stays.
    quiet: s.archived
      ? undefined
      : {
          label: 'Quiet',
          checked: !!s.quiet,
          run: () => {
            const act = quietAhead([s.key], !s.quiet);
            if (!s.quiet && s.status === 'unread') settle('quieted')(act);
            else act.catch((e: unknown) => report.error(errorText(e)));
          },
        },
    // Kept on the Mac it runs on too, with that Mac's labels.
    labels: s.visitor ? undefined : labelsMenu([s], can.labels ?? [], report),
    relabel: s.visitor || !can.labels ? undefined : { labels: can.labels, run: (add, remove) => void labelAhead([s.key], add, remove).catch((e: unknown) => report.error(errorText(e))) },
    // Kept on the Mac it runs on too, for good: its agent can still read it and send to it.
    own: s.helper && !s.archived ? { label: 'Make it my own', run: () => void said(`Making ${s.title} your own…`, ownSessions([s.key]).then(() => `“${s.title}” is a session of your own now.`)) } : undefined,
    // Closed, it's done with for now, as one marked seen is: a window working through what
    // waits on you goes on.
    close: closable(s)
      ? {
          label: s.attachCommand ? 'End background job' : 'Close terminal',
          run: () => {
            can.left?.('closed');
            void said(`Closing ${s.title}…`, closeSession(s.key));
          },
        }
      : undefined,
    // On any Mac: one that won't close it (it has remote control off, or an older Codealong)
    // still marks it seen and archives it (actions.rs `done_anyway`). An archived one is done
    // with already.
    // An orchestrator's is turned off instead (orchestrators.ts `orchestratorActions`), and isn't
    // archived by hand: either would only have its next look start another.
    done: s.archived || (s.orchestrator && lane.device) ? undefined : (turnOff ?? { label: 'Mark as done', run: done }),
    mergeDone: merges ? { label: `Merge #${merges.number} and done…`, run: () => void askMerge(merges) } : undefined,
    archive: s.orchestrator && !s.archived ? undefined : { label: s.archived ? 'Unarchive' : s.harness === 'codex' ? 'Archive in Codex' : 'Archive', run: () => archive(!s.archived) },
    copyId: copyItem('Copy session ID', s.id, 'session ID', report) as MenuAction,
    copyResume: copyItem('Copy resume command', s.resumeCommand, 'resume command', report),
    look: orchestrating.look,
    fresh: orchestrating.fresh,
  };
}

/** What Mark as done does to `s`, for the tooltip of a button that runs it: for an orchestrator's
 *  session, turning the orchestrator off. */
export function doneTitle(s: Session): string {
  if (s.orchestrator) return 'Turn off the orchestrator: it stops keeping watch, and its session is marked done. Its notes are kept for when it’s started again.';
  return `Mark as done: ${whatDoneDoes(s)}`;
}

/** What Mark as done does to `s` (idle.rs `ending`), as the rest of a sentence: Merge and done…
 *  says it too. A session holding a worktree its harness made for it exits its harness's way,
 *  which removes the worktree or asks you about it; while that can't be, its tab closes and the
 *  worktree stays. */
export function whatDoneDoes(s: Session): string {
  const plain = 'it closes where Codealong can close it, and is marked seen and archived';
  if (!s.ownWorktree) return plain;
  const harness = HARNESS_WORD[s.harness];
  const worktree = s.ownWorktree.split('/').filter(Boolean).pop() ?? s.ownWorktree;
  if (exitsItsOwnWay(s)) {
    return `${harness} exits it, removing the worktree it made for it (${worktree}), or asking in its terminal whether to keep it if anything there would be lost. It’s marked seen and archived`;
  }
  // A background job stops, and Codealong removes its worktree after (the engine's cleanup.rs).
  if (s.attachCommand != null && s.live) {
    return `its background job stops, and the worktree ${harness} made for it (${worktree}) goes too unless something there would be lost: uncommitted files, or commits on no remote. It’s marked seen and archived`;
  }
  // A worktree Codealong made (not Claude's own `-w`): goes once the session ends, stays while a
  // hosted session stays loaded.
  if (s.harness !== 'claude' || s.ownWorktree.includes('/.codealong/worktrees/')) {
    if (s.live && !closable(s)) {
      return `${plain}. Its worktree (${worktree}) stays while it runs`;
    }
    return `${plain}, and its worktree (${worktree}) goes too unless something there would be lost: uncommitted files, or commits on no remote`;
  }
  return `${plain}. While it’s busy or waiting on you, its terminal just closes and the worktree ${harness} made for it (${worktree}) stays`;
}

/** How long after Mark as done was held by work under way another ends that too. */
export const DONE_HOLD_MS = 15_000;
const DONE_AGAIN = 'Mark it done again to end that too.';
const DONE_AGAIN_MANY = 'Mark them done again to end that too.';
/** Sessions Mark as done was held on, by key, with when: each window's own. */
const holding = new Map<string, number>();
/** Sessions moved from this window, by key, from the click on, unless the move fails or the
 *  session goes on as itself: one moved out goes on as its copy, and a second move would make a
 *  second copy beside it (start.rs `move_to`). Each window's own. */
const movedHere = new Set<string>();

/** Whether Mark as done on `key` now ends work under way too: it was held on it a moment ago.
 *  Asking uses the hold up. */
function held(key: string, now: number): boolean {
  const at = holding.get(key);
  holding.delete(key);
  return at !== undefined && now - at <= DONE_HOLD_MS;
}

/** Where Carry on resumes a session, as its box would with no place picked (start.ts
 *  `resumeChoice`): where its account's sessions last went on from here, else in Codealong when
 *  offered, else a terminal, else the first place there is. */
export function carryOnIn(places: StartAccount['places'], last: StartPlace | undefined): StartAccount['places'][number] {
  return places.find((p) => p.place === last) ?? places.find((p) => p.place === 'codealong') ?? places.find((p) => p.place === 'terminal') ?? places[0];
}

/** Where Carry on resumes `s`, for one of this Mac's whose turn was cut off and that isn't
 *  running; undefined for any other. Resumed with nothing to say, it's told to carry on (start.rs
 *  `resume`). */
function carriesOnIn(s: Session): StartAccount['places'][number] | undefined {
  return s.cutOff == null || s.status === 'working' ? undefined : goesOnIn(s);
}

/** Where `s`, one of this Mac's that isn't running, goes on when it's resumed on something: one of
 *  its harness's app there, the rest where its box would resume it. Undefined for any other, which
 *  a send reaches where it is. */
function goesOnIn(s: Session): StartAccount['places'][number] | undefined {
  if (shortOf(s.key) || s.live || s.hosted) return undefined;
  if (s.surface === 'app') return resumePlaces(s).find((p) => p.place === 'claude-app' || p.place === 'codex-app');
  const places = s.surface === 'cli' ? resumePlaces(s) : [];
  return places.length > 0 ? carryOnIn(places, resumedIn(s.account)) : undefined;
}

/** Where a session of this Mac's that isn't running can go on: its account's places for that. */
function resumePlaces(s: Pick<Session, 'account' | 'harness'>): StartAccount['places'] {
  const a = accountOf(startAccountsNow(), s);
  return a ? resumeAccount(a).places : [];
}

/** Move to worktree: this Mac's worktrees other than `from`, a submenu for each project (the
 *  session's own first, then in the board's order), each repo's main checkout first and then the
 *  latest, and last a chat of its own, unless it's a chat already. Undefined when there's
 *  nowhere to go. */
export function folderMoves(from: Lane, worktrees: Lane[], run: (to: Lane) => void): MenuGroup | undefined {
  const mine = worktrees.filter((l) => !l.device && l.id !== from.id);
  const projects = [...new Set(mine.filter((l) => l.project !== 'Elsewhere').map((l) => l.project))].sort((a, b) => Number(b === from.project) - Number(a === from.project));
  const entry = (l: Lane): MenuAction => ({ label: l.origin === 'main' ? `${l.callsign} (main checkout)` : l.callsign, run: () => run(l) });
  const projectMenu = (project: string): MenuGroup => {
    const lanes = mine.filter((l) => l.project === project);
    const repos = [...new Set(lanes.map((l) => l.repo))];
    const byRepo = repos.map((repo): MenuSpec => {
      const list = lanes.filter((l) => l.repo === repo).sort((a, b) => Number(b.origin === 'main') - Number(a.origin === 'main') || b.lastActivity - a.lastActivity);
      // A heading says which repo, where the project has more than one.
      return [...(repos.length > 1 ? [{ label: repo, enabled: false, run: () => {} }] : []), ...list.map(entry)];
    });
    return { label: project, items: sections(...byRepo) };
  };
  const chat = from.startsChats ? undefined : mine.find((l) => l.startsChats);
  const items = sections(projects.map(projectMenu), chat ? [{ label: 'A chat of its own', run: () => run(chat) }] : []);
  return items.length > 0 ? { label: 'Move to worktree', items } : undefined;
}

/** The order of a session's menu, in groups with a line between: opening it (where it lives,
 *  its folder, its PR, its tabs in Chrome), showing or answering it in Codealong and starting from it; the window's
 *  todos, its boards and its labels; what it is to you (its turn, its name, seen, pinned, snoozed, quiet, closed, archived);
 *  copying it. */
const SESSION_MENU = [
  ['heading'],
  // An orchestrator's own (orchestrators.ts): first, since they're what its session is for. Its
  // Turn off is in Mark as done's place, with its key.
  ['look', 'fresh'],
  ['open', 'resume', 'runIn', 'folder', 'ownTerminal', 'pr', 'chrome', 'reveal', 'window', 'reply', 'newSession', 'fork', 'move', 'moveFolder'],
  ['todos', 'boards', 'labels', 'related'],
  ['stop', 'listen', 'rename', 'seen', 'unread', 'pin', 'desktop', 'raise', 'snooze', 'quiet', 'own', 'close', 'done', 'mergeDone', 'archive'],
  ['copyId', 'copyResume'],
] as const;

/** A session's Listen…, or Stop listening while it hears: for one of this Mac's that isn't put
 *  away or some session's helper, while voice is turned on (listening.ts, from the board). A
 *  session listens on the Mac it runs on, so another device's has neither. */
function listenItem(lane: Lane, s: Session, report: Report): MenuAction | undefined {
  const voice = voiceNow();
  if (voice.listenings[s.key]) return { label: 'Stop listening', run: () => void stopListening(s.key).catch((e: unknown) => report.error(errorText(e))) };
  if (!voice.on || s.archived || s.visitor || s.helper || lane.device) return undefined;
  return { label: 'Listen…', run: () => askToListen({ key: s.key, title: s.title, laneId: lane.id }) };
}

/** A session's menu, as every window has it. */
export function sessionMenu(lane: Lane, s: Session, can: SessionCan): MenuSpec {
  const extras = {
    heading: can.heading ? [{ label: `${s.title} · ${lane.callsign}`, enabled: false, run: () => {} }] : [],
    todos: can.todos ?? [],
    boards: s.visitor ? [] : (can.boards ?? []),
    related: s.visitor ? [] : (can.related ?? []),
  };
  return laidOut(SESSION_MENU, sessionActions(lane, s, can), extras, can.keys);
}

/** What a window can do to several sessions picked together (the main window's Sessions), as
 *  `SessionCan` says it for one. */
export interface SessionsCan {
  report: Report;
  /** Pins them to this window's own list, or unpins them. */
  pin?: MenuAction;
  /** Archives these or takes them out of the archive, where that does more (an undo). */
  archive?: (keys: string[], archived: boolean) => void;
  /** Says what Mark as done did with a way back, where the window has one: the ones done. */
  undoDone?: (keys: string[], message: string) => void;
  /** These left the list they were picked from, or what waits on you, and how. */
  left?: (done: Left, keys: string[]) => void;
  /** Add them to a board, where the window has boards. */
  boards?: MenuSpec;
  /** The labels todos wear, for Labels, as one session's menu has them (`SessionCan.labels`). */
  labels?: readonly Label[];
  /** What becomes of their helpers whose work isn't over, asked once for them all, as one
   *  session's Mark as done asks it (`SessionCan.doneHelpers`). */
  doneHelpers?: DoneHelpersCan;
  keys?: boolean | 'chords';
}

/** What can be done to several sessions at once, by the names `SessionActions` gives them, so
 *  the same keys run them (`keyed`). Each acts on the ones it applies to by `sessionActions`'s
 *  rules for one, says how many in its label, and is missing when it applies to none. */
export interface SessionsActions {
  /** Each whose turn was cut off goes on where Carry on would take it alone, one after another. */
  carryOn?: MenuAction;
  stop?: MenuAction;
  seen?: MenuAction;
  unread?: MenuAction;
  pin?: MenuAction;
  /** Moves them to the top, in the order they're listed; puts them back in line while every one
   *  of them is there already. */
  raise?: MenuAction;
  snooze?: MenuGroup;
  /** Checked while every one of them is quiet, which it makes heard again; else it quiets them. */
  quiet?: MenuAction;
  /** Each label checked while every one of them wears it, which takes it off them all; else it
   *  puts it on the ones without it (`labelsMenu`). */
  labels?: MenuGroup;
  close?: MenuAction;
  done?: MenuAction;
  archive?: MenuAction;
  copyId?: MenuAction;
  /** How many of them each takes. */
  takes: Record<'carryOn' | 'stop' | 'seen' | 'unread' | 'snooze' | 'close' | 'done' | 'archive', number>;
}

/** Their titles, as a sentence lists them. */
function titles(list: Session[]): string {
  const said = list.map((s) => `“${s.title}”`);
  return said.length > 1 ? `${said.slice(0, -1).join(', ')} and ${said[said.length - 1]}` : (said[0] ?? '');
}

/** Does `work` to each in turn (with where it is in `list`), each once the one before is done:
 *  closing a terminal or typing into one goes through the terminal app, which takes one at a
 *  time. Says how each went. */
async function oneByOne<T>(list: Session[], work: (s: Session, i: number) => Promise<T>): Promise<{ s: Session; ok?: T; error?: string }[]> {
  const out: { s: Session; ok?: T; error?: string }[] = [];
  for (const [i, s] of list.entries()) {
    try {
      out.push({ s, ok: await work(s, i) });
    } catch (e) {
      out.push({ s, error: errorText(e) });
    }
  }
  return out;
}

/** What went wrong with some of them, after what went right: `Closed 2 sessions. Couldn't close
 *  “Fix login”: why.` */
function howItWent(right: string, verb: string, out: { s: Session; error?: string }[]): { words: string; wrong: boolean } {
  const wrong = out.filter((o) => o.error).map((o) => `Couldn’t ${verb} “${o.s.title}”: ${(o.error ?? '').replace(/\.$/, '')}.`);
  return { words: [right, ...wrong].filter(Boolean).join(' '), wrong: wrong.length > 0 };
}

export function sessionsActions(picked: { lane: Lane; session: Session }[], can: SessionsCan): SessionsActions {
  const { report } = can;
  const busy = <T>(label: string, work: Promise<T>) => (report.busy ? report.busy(label, work) : work);
  // Each one's own actions say whether one applies to it, so the rules stay `sessionActions`'s.
  const own = picked.map(({ lane, session }) => ({ s: session, a: sessionActions(lane, session, { report, open: () => {}, terminal: '' }) }));
  const those = (name: keyof SessionActions) => own.filter((x) => x.a[name]).map((x) => x.s);
  const keysOf = (list: Session[]) => list.map((s) => s.key);
  const all = own.map((x) => x.s);
  const [stop, seen, unread, raise, snooze, quiet, close, doneOrOff] = (['stop', 'seen', 'unread', 'raise', 'snooze', 'quiet', 'close', 'done'] as const).map(those);
  // An orchestrator's session picked with others is turned off from its own menu alone, never
  // marked done with them.
  const done = doneOrOff.filter((s) => !s.orchestrator);
  const allQuiet = quiet.length > 0 && quiet.every((s) => s.quiet);
  const allRaised = raise.length > 0 && raise.every((s) => s.raised);
  const carryOn = all.flatMap((s) => {
    const to = carriesOnIn(s);
    return to ? [{ s, to }] : [];
  });
  const toArchive = all.filter((s) => !s.archived && !s.orchestrator);
  const archive = can.archive ?? ((keys: string[], archived: boolean) => void Promise.all(keys.map((k) => archiveAhead(k, archived))).catch((e: unknown) => report.error(errorText(e))));
  const say = (said: { words: string; wrong: boolean }) => said.words && (said.wrong ? report.error(said.words) : report.info(said.words));
  // Work under way holds those it's in, as it holds one: the rest are done, and Mark as done
  // again soon after ends the work too.
  const doneAll = () => {
    const now = Date.now();
    const going = done.map((s) => ({ s, stop: held(s.key, now) }));
    const working = going.filter((g) => !g.stop && g.s.status === 'working').map((g) => g.s);
    for (const s of working) holding.set(s.key, now);
    const asked = going.filter((g) => !working.includes(g.s));
    const still = working.length > 0 ? `${titles(working)} ${working.length === 1 ? 'is' : 'are'} still working.` : '';
    if (asked.length === 0) return report.info(`${still} ${working.length === 1 ? DONE_AGAIN : DONE_AGAIN_MANY}`);
    askingOfHelpers(asked.map((g) => g.s), can.doneHelpers, (endHelpers) => doneThese(asked, working, still, endHelpers));
  };
  const doneThese = (asked: { s: Session; stop: boolean }[], working: Session[], still: string, endHelpers: HelpersChosen) => {
    can.left?.('done', asked.map((g) => g.s.key));
    // They all show as done at once, and the engine ends them one after another.
    let before: Promise<unknown> | undefined;
    const answers = asked.map(({ s, stop }) => {
      const answer = doneAhead(s.key, stop, before, endHelpers);
      before = answer;
      return answer.then(
        (ok) => ({ s, ok }),
        (e: unknown) => ({ s, ok: undefined, error: errorText(e) }),
      );
    });
    void busy(`Wrapping up ${count(asked.length, 'session')}…`, Promise.all(answers)).then((out) => {
      const finished = out.filter((o) => o.ok?.done);
      const heldBack = out.filter((o) => o.ok && !o.ok.done);
      for (const o of heldBack) holding.set(o.s.key, Date.now());
      const waits = working.length + heldBack.length;
      const words = [
        finished.length > 0 ? `Done with ${count(finished.length, 'session')}.` : '',
        ...finished.filter((o) => o.ok?.noted).map((o) => o.ok?.message ?? ''),
        still,
        ...heldBack.map((o) => o.ok?.message ?? ''),
        waits > 0 ? (waits === 1 ? DONE_AGAIN : DONE_AGAIN_MANY) : '',
      ];
      const said = howItWent(words.filter(Boolean).join(' '), 'end', out);
      if (finished.length > 0 && can.undoDone) can.undoDone(keysOf(finished.map((o) => o.s)), said.words);
      else say(said);
    });
  };
  // Each opens where it goes on, as Close closes a terminal, so they go one after another.
  const carryOnAll = () =>
    void busy(
      `Carrying on ${count(carryOn.length, 'session')}…`,
      oneByOne(
        carryOn.map((c) => c.s),
        (s, i) =>
          resumeSession(s.key, { place: carryOn[i].to.place, model: null, effort: null }).then((sent) => {
            rememberResumed(s.account, carryOn[i].to.place);
            return sent;
          }),
      ),
    ).then((out) => {
      // One its app only opened, with the prompt to paste there (claude/app.rs `InApp`), isn't
      // going on yet: its own words say what's left to do.
      const went = out.filter((o) => o.ok && !o.ok.opened).length;
      const opened = out.flatMap((o) => (o.ok?.opened ? [o.ok.message] : []));
      say(howItWent([went > 0 ? `Resumed ${count(went, 'session')} to carry on.` : '', ...opened].filter(Boolean).join(' '), 'carry on', out));
    });
  return {
    carryOn: carryOn.length > 0 ? { label: `Carry on ${count(carryOn.length, 'session')}`, run: carryOnAll } : undefined,
    stop:
      stop.length > 0
        ? { label: `Stop ${count(stop.length, 'turn')}`, run: () => void busy(`Stopping ${count(stop.length, 'turn')}…`, oneByOne(stop, (s) => sessionCancel(s.key))).then((out) => say(howItWent('', 'stop', out))) }
        : undefined,
    seen:
      seen.length > 0
        ? {
            label: `Mark ${count(seen.length, 'session')} as seen`,
            run: () => {
              can.left?.('marked seen', keysOf(seen));
              seenAhead(keysOf(seen)).catch((e: unknown) => report.error(errorText(e)));
            },
          }
        : undefined,
    unread: unread.length > 0 ? { label: `Mark ${count(unread.length, 'session')} as unread`, run: () => void unreadAhead(keysOf(unread)).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    pin: toArchive.length > 0 ? can.pin : undefined,
    // Wake now wakes them all, where any is snoozed. Auto snooze snoozes each by its own duration.
    snooze:
      snooze.length > 0
        ? (() => {
            const now = Date.now();
            const onDone = (act: Promise<void>) => {
              can.left?.('snoozed', keysOf(snooze));
              act.catch((e: unknown) => report.error(errorText(e)));
            };
            const menu = snoozeMenu(keysOf(snooze), now, { label: `Snooze ${count(snooze.length, 'session')}`, until: Math.max(0, ...snooze.map((s) => s.snoozedUntil ?? 0)) || null, onDone, chords: !!can.keys });
            const pairs = picked.filter((p) => !p.session.archived && !p.session.orchestrator);
            const runAuto = () => onDone(Promise.all(pairs.map((p) => { const a = autoSnooze(p.session, p.lane.pr, now); return snoozeAhead([p.session.key], a.until, false, a.wake === 'room', a.wake); })).then(() => undefined));
            const autoItem = { label: `Auto · Snooze ${count(pairs.length, 'session')}`, run: runAuto, chord: AUTO_SNOOZE_CHORD, auto: true, ...(can.keys ? { accelerator: AUTO_SNOOZE_CHORD } : {}) };
            menu.items.unshift(autoItem, 'separator');
            return menu;
          })()
        : undefined,
    // Moved together, they keep the order they're listed in: the latest moved is first (lanes.ts
    // `byRaise`), so they're moved last to first.
    raise:
      raise.length > 0
        ? {
            label: allRaised ? `Put ${count(raise.length, 'session')} back in line` : `Move ${count(raise.length, 'session')} to top`,
            run: () => {
              const keys = keysOf(allRaised ? raise : raise.filter((s) => !s.raised)).reverse();
              void keys.reduce((done, key) => done.then(() => raiseAhead([key], !allRaised)), Promise.resolve()).catch((e: unknown) => report.error(errorText(e)));
            },
          }
        : undefined,
    quiet:
      quiet.length > 0
        ? {
            label: `Quiet ${count(quiet.length, 'session')}`,
            checked: allQuiet,
            run: () => {
              const leaving = allQuiet ? [] : quiet.filter((s) => !s.quiet && s.status === 'unread');
              if (leaving.length > 0) can.left?.('quieted', keysOf(leaving));
              quietAhead(keysOf(quiet), !allQuiet).catch((e: unknown) => report.error(errorText(e)));
            },
          }
        : undefined,
    close:
      close.length > 0
        ? {
            label: `Close ${count(close.length, 'session')}`,
            run: () => {
              can.left?.('closed', keysOf(close));
              void busy(`Closing ${count(close.length, 'session')}…`, oneByOne(close, (s) => closeSession(s.key))).then((out) => {
                const closed = out.filter((o) => !o.error).length;
                say(howItWent(closed > 0 ? `Closed ${count(closed, 'session')}.` : '', 'close', out));
              });
            },
          }
        : undefined,
    done: done.length > 0 ? { label: `Mark ${count(done.length, 'session')} as done`, run: doneAll } : undefined,
    // Any not archived yet are archived; when all are, they come out of it.
    archive:
      toArchive.length > 0
        ? {
            label: `Archive ${count(toArchive.length, 'session')}`,
            run: () => {
              can.left?.('archived', keysOf(toArchive));
              archive(keysOf(toArchive), true);
            },
          }
        : all.length > 0
          ? { label: `Unarchive ${count(all.length, 'session')}`, run: () => archive(keysOf(all), false) }
          : undefined,
    labels: labelsMenu(
      all.filter((s) => !s.visitor),
      can.labels ?? [],
      report,
    ),
    copyId: copyItem('Copy session IDs', all.map((s) => s.id).join(' '), 'session IDs', report),
    takes: { carryOn: carryOn.length, stop: stop.length, seen: seen.length, unread: unread.length, snooze: snooze.length, close: close.length, done: done.length, archive: toArchive.length || all.length },
  };
}

/** The order of the menu of several sessions picked together: carrying on the ones cut off, the
 *  boards and labels, what they are to you, then copying them. Opening them, and what's done to one at a time
 *  (rename, move, fork), aren't. */
const SESSIONS_MENU = [
  ['carryOn'],
  ['boards', 'labels'],
  ['stop', 'seen', 'unread', 'pin', 'raise', 'snooze', 'quiet', 'close', 'done', 'archive'],
  ['copyId'],
] as const;

/** The menu of several sessions picked together. */
export function sessionsMenu(picked: { lane: Lane; session: Session }[], can: SessionsCan): MenuSpec {
  return laidOut(SESSIONS_MENU, sessionsActions(picked, can), { boards: can.boards ?? [] }, can.keys);
}

/** What a window can do to several worktrees picked together (the main window's Worktrees). */
export interface LanesCan {
  report: Report;
  /** Pins them to this window's own list, or unpins them. */
  pin?: MenuAction;
  /** Asks to remove the ones that can go, where the window has a dialog for it. */
  cleanUp?: (lanes: Lane[]) => void;
  /** Add them to a board, where the window has boards. */
  boards?: MenuSpec;
  keys?: boolean | 'chords';
}

/** What can be done to several worktrees at once, by the names a worktree's or a session's keys
 *  go by (`keyed`: E marks seen, P pins): marking their sessions seen, as E does on a worktree,
 *  and what a worktree's menu does that makes sense for several. */
export interface LanesActions {
  seen?: MenuAction;
  reuse?: MenuAction;
  cleanUp?: MenuAction;
  pin?: MenuAction;
  copyPath?: MenuAction;
  copyBranch?: MenuAction;
  /** How many of their sessions Mark as seen takes. */
  takes: Record<'seen', number>;
}

export function lanesActions(lanes: Lane[], can: LanesCan): LanesActions {
  const { report } = can;
  const seen = lanes.flatMap((l) => l.sessions.filter((s) => !s.visitor && seenable(s)).map((s) => s.key));
  // Only the worktrees that can be reused take it, as one's menu offers it.
  const reusable = lanes.filter((l) => reuseItem(l, report));
  const reused = reusable.length > 0 && reusable.every((l) => l.reuse != null);
  const setReuse = () => void Promise.all(reusable.map((l) => setReusable(l.id, !reused))).catch((e: unknown) => report.error(errorText(e)));
  const lines = (list: (string | null | undefined)[]) => list.filter((x): x is string => !!x).join('\n');
  return {
    seen: seen.length > 0 ? { label: `Mark ${count(seen.length, 'session')} as seen`, run: () => void seenAhead(seen).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    reuse: reusable.length > 0 ? { label: 'Reuse for new work', checked: reused, run: setReuse } : undefined,
    cleanUp: cleanUpItem(lanes, can.cleanUp),
    pin: can.pin,
    copyPath: copyItem(lanes.length === 1 ? 'Copy path' : 'Copy paths', lines(lanes.map((l) => l.path)), 'worktree paths', report),
    copyBranch: copyItem(lanes.length === 1 ? 'Copy branch name' : 'Copy branch names', lines(lanes.map((l) => l.branch)), 'branch names', report),
    takes: { seen: seen.length },
  };
}

/** The order of the menu of several worktrees picked together, as one worktree's menu has them. */
const LANES_MENU = [['seen'], ['boards'], ['reuse', 'cleanUp'], ['pin'], ['copyPath', 'copyBranch']] as const;

/** The menu of several worktrees picked together. */
export function lanesMenu(lanes: Lane[], can: LanesCan): MenuSpec {
  return laidOut(LANES_MENU, lanesActions(lanes, can), { boards: can.boards ?? [] }, can.keys);
}

/** What a window can do to several PRs picked together (the main window's PRs). */
export interface PrsCan {
  report: Report;
  /** Approves these, each as you, one after another: the ones you may (prStatus.ts `mayApprove`). */
  approve?: (prs: PrItem[]) => void;
  /** Pins them to this window's own list, or unpins them. */
  pin?: MenuAction;
  /** Add them to a board, where the window has boards. */
  boards?: MenuSpec;
  keys?: boolean | 'chords';
}

/** What can be done to several PRs at once, by the names a row's keys go by (`keyed`: P pins
 *  them), each saying how many where it takes only some. */
export interface PrsActions {
  github?: MenuAction;
  approve?: MenuAction;
  snooze?: MenuGroup;
  pin?: MenuAction;
  copyLink?: MenuAction;
  copyBranch?: MenuAction;
  /** How many of them each takes. */
  takes: Record<'approve' | 'snooze', number>;
}

/** Whether you're asked to review it, or it waits on you to merge it, and it's still open: what
 *  Snooze takes. */
function asksYourReview(p: PrItem): boolean {
  return (p.reviewRequested || !!p.waitsToMerge) && p.state !== 'merged' && p.state !== 'closed';
}

export function prsActions(prs: PrItem[], can: PrsCan): PrsActions {
  const { report } = can;
  const asked = prs.filter(asksYourReview);
  const approvable = prs.filter(mayApprove);
  const n = (list: unknown[]) => count(list.length, 'PR');
  // One after another, so they open in the list's order.
  const openAll = () => void prs.reduce<Promise<unknown>>((before, p) => before.then(() => openUrl(p.url)), Promise.resolve()).catch((e: unknown) => report.error(errorText(e)));
  const lines = (list: (string | null | undefined)[]) => list.filter((x): x is string => !!x).join('\n');
  return {
    github: prs.length > 0 ? { label: `Open ${n(prs)} on GitHub`, run: openAll } : undefined,
    approve: can.approve && approvable.length > 0 ? { label: `Approve ${n(approvable)}`, run: () => can.approve?.(approvable) } : undefined,
    snooze: asked.length > 0 ? reviewsSnoozeMenu(asked, Date.now(), (act) => void act.catch((e: unknown) => report.error(errorText(e))), !!can.keys) : undefined,
    pin: can.pin,
    copyLink: copyItem(prs.length === 1 ? 'Copy link' : 'Copy links', lines(prs.map((p) => p.url)), 'PR links', report),
    copyBranch: copyItem(prs.length === 1 ? 'Copy branch name' : 'Copy branch names', lines(prs.map((p) => p.head)), 'branch names', report),
    takes: { approve: approvable.length, snooze: asked.length },
  };
}

/** The order of the menu of several PRs picked together, as one PR's menu has them. */
const PRS_MENU = [['github'], ['approve', 'snooze'], ['pin'], ['boards'], ['copyLink', 'copyBranch']] as const;

/** The menu of several PRs picked together. */
export function prsMenu(prs: PrItem[], can: PrsCan): MenuSpec {
  return laidOut(PRS_MENU, prsActions(prs, can), { boards: can.boards ?? [] }, can.keys);
}

export interface LaneCan {
  report: Report;
  /** Opens one of its targets: its terminal, an editor, Finder, its app in the browser. */
  open: (lane: Lane, target: string) => void;
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  editors?: Editors;
  /** New session here…, when it's more than the quick panel on the worktree. */
  newSession?: () => void;
  /** Set preview URL…, where there's a dialog for it. */
  setPreview?: () => void;
  /** Settings › Automation with the worktree's repo picked, where Settings is. */
  automation?: (repo: string) => void;
  /** Add to todo and Remove from todo, where the todos are. */
  todos?: MenuSpec;
  /** Asks to remove it, where the window has a dialog for it (the main window). */
  cleanUp?: (lanes: Lane[]) => void;
  /** Pins it to this window's own list. */
  pin?: MenuAction;
  /** What's on the desktop, as `ref:key`, for Pin to desktop. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** Shows the main window's keys beside the actions they run: letters (`KEYS`), or chords
   *  (`CHORDS`) where letters alone do nothing, as in Sessions. */
  keys?: boolean | 'chords';
}

/** A worktree's actions by name, as `SessionActions` are a session's. */
export interface LaneActions {
  open?: MenuAction;
  /** A new terminal in it, on this Mac (⌃`). */
  terminal?: MenuAction;
  editor?: MenuAction;
  openIn?: MenuGroup;
  finder?: MenuAction;
  preview?: MenuAction;
  pr?: MenuAction;
  reveal?: MenuAction;
  newSession?: MenuAction;
  setPreview?: MenuAction;
  automation?: MenuAction;
  reuse?: MenuAction;
  cleanUp?: MenuAction;
  pin?: MenuAction;
  desktop?: MenuAction;
  copyPath?: MenuAction;
  copyBranch?: MenuAction;
  copyPr?: MenuAction;
  copyPreview?: MenuAction;
}

export function laneActions(lane: Lane, can: LaneCan): LaneActions {
  const { report } = can;
  const target = (id: string | null | undefined, label?: string) => {
    const t = lane.targets.find((x) => x.id === id);
    return id && t ? { label: label ?? t.label, enabled: !t.disabled, run: () => can.open(lane, id) } : undefined;
  };
  // The default open first, whatever it is; the others where they aren't it.
  const other = (id: string) => (id === lane.defaultTarget ? undefined : target(id));
  const main = lane.defaultTarget;
  // A new terminal here, after the default open, or as it where it's the default (no sessions).
  const terminal = lane.device ? undefined : target('l|terminal');
  return {
    open: main && !(terminal && main === 'l|terminal') ? { label: lane.targets.find((t) => t.id === main)?.label ?? 'Open', run: () => can.open(lane, main) } : undefined,
    terminal,
    // Open in <yours>, then the other editors installed here.
    editor: other('l|editor'),
    openIn: can.editors && opensInEditor(lane) ? (item(openInMenu(can.editors.apps, can.editors.icons, (id) => can.open(lane, id))) as MenuGroup | undefined) : undefined,
    finder: other('l|finder'),
    preview: other('l|preview'),
    pr: prItem(lane, report),
    reveal: can.reveal && { label: 'Open in main window', run: can.reveal },
    newSession: newSessionItem(lane, can.newSession),
    setPreview: can.setPreview && !lane.device ? { label: lane.preview?.set ? 'Change preview URL…' : 'Set preview URL…', run: can.setPreview } : undefined,
    automation: can.automation && lane.repoSlug && !lane.device ? { label: `Automation for ${lane.repoSlug}…`, run: () => can.automation?.(lane.repoSlug ?? '') } : undefined,
    reuse: reuseItem(lane, report),
    cleanUp: cleanUpItem([lane], can.cleanUp),
    pin: can.pin,
    desktop: can.desktop ? desktopItem('worktree', lane.id, can.desktop, report) : undefined,
    copyPath: copyItem('Copy path', lane.path, 'worktree path', report),
    copyBranch: copyItem('Copy branch name', lane.branch, 'branch name', report),
    copyPr: copyItem('Copy PR link', lane.pr?.url, 'PR link', report),
    copyPreview: copyItem('Copy preview URL', lane.preview?.url, 'preview URL', report),
  };
}

/** The order of a worktree's menu: opening it, its PR, showing it and starting in it; the
 *  window's todos; whether it's reused, and cleaning it up; pins; copying its path, branch and
 *  links. */
const LANE_MENU = [
  ['open', 'terminal', 'editor', 'openIn', 'finder', 'preview', 'pr', 'reveal', 'newSession', 'setPreview', 'automation'],
  ['todos', 'boards'],
  ['reuse', 'cleanUp'],
  ['pin', 'desktop'],
  ['copyPath', 'copyBranch', 'copyPr', 'copyPreview'],
] as const;

/** A worktree's menu, as every window has it. */
export function laneMenu(lane: Lane, can: LaneCan): MenuSpec {
  return laidOut(LANE_MENU, laneActions(lane, can), { todos: can.todos ?? [], boards: can.boards ?? [] }, can.keys);
}

export interface FileCan {
  report: Report;
  /** Your editor (`[apps] editor`), which Open in names. */
  editor: Profile;
  /** Opens a rendered preview inside Codealong, for Markdown files that offer one. */
  preview?: () => void;
  /** In the app that opens its kind, as a double-click in the Finder (launch.rs `open_file`). */
  open: () => void;
  /** In your editor, at the path's line where it gave one. */
  edit: () => void;
  reveal: () => void;
}

/** A file's menu, wherever a conversation names one (Markdown.tsx `PathCode`, `FileLink`). A
 *  folder has no Open: opening one shows it in the Finder, as Reveal does. */
export function fileMenu(path: string, kind: PathKind, can: FileCan): MenuSpec {
  const preview: MenuSpec = kind === 'file' && can.preview ? [{ label: 'Preview', run: can.preview }] : [];
  const open: MenuSpec = kind === 'file' ? [{ label: 'Open', run: can.open }] : [];
  const copy = copyItem('Copy path', path, 'path', can.report);
  return sections([...preview, ...open, { label: `Open in ${can.editor.name}`, run: can.edit }, { label: 'Reveal in Finder', run: can.reveal }], copy ? [copy] : []);
}

/** A web link's menu, wherever a window shows one (Markdown.tsx `Link`, a session's pages in its
 *  header): Open link does what a click does (engine/open.rs `open_link`: a worktree's app in its
 *  preview's Chrome profile, a page a session made in its account's), then an item for each of
 *  Chrome's profiles, then the link copied. A profile is named as Chrome's picker names it, with
 *  the account signed in to it where two share a name. */
export function linkMenu(url: string, profiles: ChromeProfile[], can: { report: Report }): MenuSpec {
  const tried = (work: Promise<void>) => void work.catch((e: unknown) => can.report.error(errorText(e)));
  const shared = (p: ChromeProfile) => profiles.filter((o) => o.name.toLowerCase() === p.name.toLowerCase()).length > 1;
  const named = (p: ChromeProfile) => (shared(p) ? `${p.name} · ${p.email ?? p.dir}` : p.name);
  const chrome: MenuAction[] = profiles.map((p) => ({ label: profiles.length === 1 ? 'Open in Chrome' : `Open in Chrome (${named(p)})`, run: () => tried(openInChrome(url, p)) }));
  const copy = copyItem('Copy link', url, 'link', can.report);
  return sections([{ label: 'Open link', run: () => tried(openUrl(url)) }], chrome, copy ? [copy] : []);
}

/** Shows a web link's menu (`linkMenu`) for a right-click on it, once Chrome's profiles are read.
 *  Profiles that can't be read leave their items out: the link still opens and copies. */
export function showLinkMenu(url: string, report: Report): void {
  void chromeProfiles()
    .catch(() => [])
    .then((profiles) => showContextMenu(linkMenu(url, profiles, { report })));
}

/** A repo's heading isn't a row the keyboard selects, so its menu shows no keys. */
export interface RepoCan {
  report: Report;
}

/** The order of a repo's menu, where Sessions groups sessions by repo: its page on GitHub, and
 *  its name copied. */
const REPO_MENU = [['github'], ['copyName']] as const;

/** A repo's menu, on its heading in Sessions grouped by repo. `slug` is its name on GitHub, where
 *  it has one. */
export function repoMenu(repo: { name: string; slug: string | null }, can: RepoCan): MenuSpec {
  const { slug } = repo;
  const github = slug ? { label: 'Open on GitHub', run: () => void openUrl(`https://github.com/${slug}`).catch((e: unknown) => can.report.error(errorText(e))) } : undefined;
  return laidOut(REPO_MENU, { github, copyName: copyItem('Copy repo name', slug ?? repo.name, 'repo name', can.report) }, {});
}

/** ⌃` opens a new terminal in the folder of what a window shows, as it opens VS Code's terminal:
 *  the same chord in every view, from a text field too. */
export const TERMINAL_CHORD = 'Ctrl+`';
/** The main window's keys for actions, shown beside them in its menus: a letter, or the terminal's
 *  chord, which is the same everywhere. */
export const KEYS: Partial<Record<keyof SessionActions | keyof LaneActions, string>> = { seen: 'E', unread: 'U', pin: 'P', archive: 'A', rename: 'R', terminal: TERMINAL_CHORD, ownTerminal: TERMINAL_CHORD };
/** The same actions' chords, which work in every view and from Sessions' box, where letters alone
 *  do nothing: ⌘E marks seen (and goes on, where a window works through what waits on you: it's
 *  the queue's key, queue.ts), ⇧⌘E marks done, beside it, ⇧⌘M asks to merge the PR and mark it
 *  done (Merge and done…), ⌃⌘0 moves a session to the top, beside ⌃⌘1 to ⌃⌘7's snoozes and ⌃⌘8's
 *  to the time its reply suggests, and ⌃⌘ and the letter runs the rest. Closing a session's terminal,
 *  marking it done, which closes it too, and merging have a chord and no letter of their own:
 *  they're not ones to press by mistake. */
export const CHORDS: typeof KEYS = { seen: QUEUE_CHORDS.seen[0], done: 'Shift+Cmd+E', mergeDone: 'Shift+Cmd+M', snooze: AUTO_SNOOZE_CHORD, unread: 'Ctrl+Cmd+U', pin: 'Ctrl+Cmd+P', raise: 'Ctrl+Cmd+0', archive: 'Ctrl+Cmd+A', rename: 'Ctrl+Cmd+R', close: 'Ctrl+Cmd+W', terminal: TERMINAL_CHORD, ownTerminal: TERMINAL_CHORD };
/** The keys that send the replies suggested for a session (SuggestedReplies.tsx), the first to
 *  the sixth, as the quick panel's ⌘1 to ⌘9 do its rows: from the session's box or the list of
 *  them, and from anywhere in a window whose keyboard works through what waits on you (the notch,
 *  the waiting window). Each reply shows its key while it works, and its menu too. From the main
 *  window's list, ⌘ and a digit still open the selected row's places (mainKeys.ts); a box takes
 *  no ⌘ and a digit of its own. As many as `codealong session suggest` takes (suggestions.rs
 *  `MOST`). */
export const SUGGESTION_CHORDS = ['Cmd+1', 'Cmd+2', 'Cmd+3', 'Cmd+4', 'Cmd+5', 'Cmd+6'] as const;

/** A session reply box's chords (SessionReply.tsx, QuestionList.tsx, EditFrom.tsx): ⌘⏎ sends or
 *  answers, ⌃⏎ sends now into a running turn, ⌥⏎ hands a `!` command to the session's shell,
 *  ⌘. stops a running turn, and ⌘⌫ denies a waiting call when nothing is typed. */
export const REPLY_CHORDS = { send: 'Cmd+Enter', sendNow: 'Ctrl+Enter', queue: 'Alt+Enter', stop: 'Cmd+.', deny: 'Cmd+Backspace' } as const;

/** ⌥⌘0 to ⌥⌘9 switch projects, in the main window and the quick panel alike. */
export const PROJECT_CHORDS = ['Alt+Cmd+0', 'Alt+Cmd+1', 'Alt+Cmd+2', 'Alt+Cmd+3', 'Alt+Cmd+4', 'Alt+Cmd+5', 'Alt+Cmd+6', 'Alt+Cmd+7', 'Alt+Cmd+8', 'Alt+Cmd+9'] as const;

/** The project digit pressed by `PROJECT_CHORDS` (0–9), or null. */
export function projectChordDigit(e: Key): number | null {
  const index = PROJECT_CHORDS.findIndex((chord) => chordPressed(chord, e));
  return index >= 0 ? index : null;
}

/** Which suggested reply a key sends (its place in the list), or none for any other key. */
export function suggestionChord(e: Key): number | null {
  const index = SUGGESTION_CHORDS.findIndex((chord) => chordPressed(chord, e));
  return index >= 0 ? index : null;
}

// Snoozing has a chord for each of its times, ⌃⌘1 to ⌃⌘7 (snooze.ts `SNOOZE_CHORDS`), and ⌃⌘8 for
// the time suggested for a session (`SUGGESTED_CHORD`), which its menu shows beside them. The
// keys for getting from one session to the next are queue.ts `QUEUE_CHORDS`, written the same
// way.
const CTRL_CMD = 'Ctrl+Cmd+';

declare global {
  interface Window {
    /** The chords, in a preview (scripts/preview.sh), whose checks hold the menus to them. */
    __CODEALONG_CHORDS__?: { session: typeof CHORDS; snooze: readonly string[] };
  }
}
// A browser check reads them here rather than keeping a copy, which goes stale as a key is added.
if (inPreview) window.__CODEALONG_CHORDS__ = { session: CHORDS, snooze: SNOOZE_CHORDS };

/** Whether ⌃⌘ with this key is one of the chords: an action's letter, or a snooze's digit. */
export function chordLetter(key: string): boolean {
  return Object.values(CHORDS).includes(CTRL_CMD + key.toUpperCase()) || snoozeChordIndex(key) >= 0;
}

/** The time ⌃⌘ with a digit snoozes a session, or your review of a PR, to (snooze.ts
 *  `SNOOZE_CHORDS`), as its Snooze menu has it now; none for one that can't be snoozed, or a key
 *  that isn't one of them. */
function snoozeChorded(actions: SessionActions | SessionsActions | LaneActions | LanesActions | PrActions | PrsActions, key: string): MenuAction | null {
  const snooze = 'snooze' in actions ? actions.snooze : undefined;
  return snooze ? timeChorded(snooze, key) : null;
}

/** The action a key runs among a session's or worktree's (or several sessions'), by the key as
 *  typed, when it applies to them now: the letter alone (`KEYS`), or with `chord` the letter
 *  pressed with ⌃⌘ (`CHORDS`). */
export function keyed(actions: SessionActions | SessionsActions | LaneActions | LanesActions | PrsActions, key: string, chord = false): { id: string; action: MenuAction } | null {
  const snooze = chord ? snoozeChorded(actions, key) : null;
  if (snooze) return { id: 'snooze', action: snooze };
  const letter = key.toUpperCase();
  const id = chord ? Object.keys(CHORDS).find((name) => CHORDS[name as keyof typeof CHORDS] === CTRL_CMD + letter) : Object.keys(KEYS).find((name) => KEYS[name as keyof typeof KEYS] === letter);
  const it = id ? (actions as Record<string, Item | undefined>)[id] : undefined;
  return id && it && !('items' in it) ? { id, action: it } : null;
}

/** The action a chord runs among a session's (`CHORDS`), when it applies to the session now:
 *  for the windows that show one session with a box to answer it, where letters are typed. */
export function chorded(actions: SessionActions, e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): MenuAction | null {
  const snooze = modsHeld(e, 'Ctrl', 'Cmd') ? snoozeChorded(actions, e.key) : null;
  if (snooze) return snooze;
  const id = Object.keys(CHORDS).find((name) => chordPressed(CHORDS[name as keyof typeof CHORDS] ?? '', e));
  if (id === 'snooze') return autoSnoozeIn(actions.snooze);
  const it = id ? (actions as unknown as Record<string, Item | undefined>)[id] : undefined;
  return it && !('items' in it) ? it : null;
}

type Item = MenuAction | MenuGroup;

/** What a window that shows a PR waiting on your review as a card (PrCard.tsx) can do to it, by
 *  name, each once: the strip over its header shows them as buttons that say their keys, the
 *  chords run them (`PR_CHORDS`, `prChorded`), and its menu lays them out. One is missing when the
 *  window can't do it or the PR doesn't take it (approving a PR that doesn't ask for your review). */
export interface PrActions {
  /** Approves it, with what's in the box as the review's text. */
  approve?: MenuAction;
  /** Comments on it with what's in the box, which must say something. */
  comment?: MenuAction;
  /** Asks for changes, with what's in the box, which must say something. */
  changes?: MenuAction;
  /** Review with…'s choices, the Auto one first where there's a choice (review.ts). */
  review?: MenuGroup;
  /** Snooze review's times (snooze.ts `reviewSnoozeMenu`). */
  snooze?: MenuGroup;
  /** The auto-snooze choice for this PR (`snooze.ts` `autoPrSnooze`), shown on its split Snooze button. */
  autoSnooze?: AutoSnooze;
  github: MenuAction;
}

/** A PR card's chords, written as `CHORDS` are. ⌘⏎ approves and goes on, as it sends a session's
 *  message and goes on; ⌥⌘⏎ comments; ⌃⌘R starts a review (Rename on a session, which a PR has
 *  no name for); ⌃⌘G opens it on GitHub. Asking for changes has no chord: it's not one to press
 *  by mistake. Snoozing has ⌃⌘1 to ⌃⌘7, as a session's does. */
export const PR_CHORDS: Partial<Record<keyof PrActions, string>> = { approve: 'Cmd+Enter', comment: 'Alt+Cmd+Enter', snooze: AUTO_SNOOZE_CHORD, review: 'Ctrl+Cmd+R', github: 'Ctrl+Cmd+G' };

/** Which of a PR card's actions a key is the chord of (`PR_CHORDS`, and the snooze digits),
 *  whether or not it applies to the PR now. */
export function prChordOf(e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): keyof PrActions | null {
  if (modsHeld(e, 'Ctrl', 'Cmd') && snoozeChordIndex(e.key) >= 0) return 'snooze';
  return (Object.keys(PR_CHORDS) as (keyof PrActions)[]).find((n) => chordPressed(PR_CHORDS[n] ?? '', e)) ?? null;
}

/** The action a chord runs among a PR card's (`PR_CHORDS`, and the snooze digits), when it
 *  applies to the PR now. Review with runs its first choice; ⇧⌘H runs Auto snooze. */
export function prChorded(actions: PrActions, e: Pick<KeyboardEvent, 'key' | 'code' | 'metaKey' | 'ctrlKey' | 'altKey' | 'shiftKey'>): MenuAction | null {
  const name = prChordOf(e);
  if (name === 'snooze') return modsHeld(e, 'Ctrl', 'Cmd') ? snoozeChorded(actions, e.key) : autoSnoozeIn(actions.snooze);
  const it = name ? actions[name] : undefined;
  if (!it) return null;
  if ('items' in it) {
    const first = it.items.find((x) => x !== 'separator' && !('items' in x));
    return first && first !== 'separator' && !('items' in first) ? first : null;
  }
  return 'run' in it ? it : null;
}

/** A menu from a layout: each group's actions that are there (or the window's extras in their
 *  places), a line between groups that have any, and with `keys` each action's key beside it. */
function laidOut<A extends object>(layout: readonly (readonly string[])[], actions: A, extras: Record<string, MenuSpec>, keys?: boolean | 'chords'): MenuSpec {
  const byName = actions as Record<string, Item | undefined>;
  const group = (names: readonly string[]): MenuSpec =>
    names.flatMap((name): MenuSpec => {
      if (name in extras) return extras[name];
      const it = byName[name];
      if (!it) return [];
      const key = keys ? (keys === 'chords' ? CHORDS : KEYS)[name as keyof typeof KEYS] : undefined;
      return [key && !('items' in it) ? { ...it, accelerator: key } : it];
    });
  return sections(...layout.map(group));
}

/** An item that may not be there, as a list of it or of nothing. */
function some<T>(x: T | undefined): T[] {
  return x ? [x] : [];
}

/** The one item a helper that returns a list of none or one gave. */
function item<T extends MenuSpec[number]>(spec: T[]): Exclude<T, 'separator'> | undefined {
  const [first] = spec;
  return first === 'separator' ? undefined : (first as Exclude<T, 'separator'>);
}

export interface PrCan {
  report: Report;
  /** Opens it on GitHub, where that does more (the quick panel closes first). */
  open?: () => void;
  /** Opens the session that last worked on it, where it lives. */
  session?: { lane: Lane; session: Session; open: () => void };
  /** Review with…'s choices: the Codex app, or a session on a review prompt. */
  review?: MenuAction[];
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  /** Approves it, where you may: it's open and it isn't yours (prStatus.ts `mayApprove`). */
  approve?: () => void;
  /** Snooze review (snooze.ts `reviewSnoozeMenu`), when it waits on your review, or Snooze, when
   *  it waits on you to merge it. */
  snooze?: MenuGroup;
  /** Shows the worktree it's checked out in. */
  showLane?: { lane: Lane; run: () => void };
  /** Pin PR or Unpin PR, where PRs are listed (the main window). */
  pin?: MenuAction;
  /** What's on the desktop, as `ref:key`, for Pin to desktop: for a PR the board lists, which
   *  has a key. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** The board's lanes, for Primary session's choices: the PR's sessions in them. */
  lanes?: readonly Lane[];
}

/** Nudge its session on updates, checked while it's on: for a PR the board lists, which has a
 *  key, while it's open. Each PR's own, off until turned on unless `[pull_requests]
 *  nudge_by_default` turns it on for yours; only its primary session is told (nudges.rs). */
function nudgeItem(pr: { key?: string; state?: Pr['state']; nudge?: boolean }, report: Report): MenuAction | undefined {
  const { key, state } = pr;
  if (!key || !state || state === 'merged' || state === 'closed') return undefined;
  const on = !!pr.nudge;
  return { label: 'Nudge its session on updates', checked: on, run: () => void setPrNudge(key, !on).catch((e: unknown) => report.error(errorText(e))) };
}

/** Primary session: an open PR's sessions on this Mac, its primary one checked, when it has more
 *  than one that can be (board.rs `pr_primary`: not an archived one). The one picked is the one a nudge tells, as `codealong pr
 *  nudge --session` makes it, and stays so until another is. */
function primaryItem(pr: { key?: string; state?: Pr['state']; primary?: string; sessions?: PrItem['sessions'] }, lanes: readonly Lane[] | undefined, report: Report): MenuGroup | undefined {
  const { key, state } = pr;
  if (!key || !lanes || !state || state === 'merged' || state === 'closed') return undefined;
  const sessions = (pr.sessions ?? []).flatMap((x) => lanes.find((l) => l.id === x.lane && !l.device)?.sessions.find((s) => s.key === x.key && !s.archived) ?? []);
  if (sessions.length < 2) return undefined;
  const pick = (s: Session) => void setPrPrimary(key, s.key).catch((e: unknown) => report.error(errorText(e)));
  return { label: 'Primary session', items: sessions.map((s) => ({ label: `${s.title} · ${s.account}`, checked: s.key === pr.primary, run: () => pick(s) })) };
}

/** A PR's menu: opening it, its session, reviewing it, showing it; approving it, snoozing your
 *  review, having its sessions told of what happens on it and which one; pinning it; its worktree
 *  and copying its link and branch. */
export function prMenu(pr: Pick<Pr, 'url' | 'number'> & { head?: string | null; key?: string; state?: Pr['state']; nudge?: boolean; primary?: string; sessions?: PrItem['sessions'] }, can: PrCan): MenuSpec {
  const { report } = can;
  const s = can.session;
  return sections(
    [
      { label: 'Open on GitHub', run: can.open ?? (() => void openUrl(pr.url).catch((e: unknown) => report.error(errorText(e)))) },
      ...(s ? [{ label: s.session.live ? 'Open its session' : 'Open its latest session', run: s.open }] : []),
      ...(can.review ? [{ label: 'Review with', items: can.review }] : []),
      ...(can.reveal ? [{ label: 'Open in main window', run: can.reveal }] : []),
    ],
    [...(can.approve ? [{ label: `Approve #${pr.number}`, run: can.approve }] : []), ...some(can.snooze), ...some(nudgeItem(pr, report)), ...some(primaryItem(pr, can.lanes, report))],
    [...some(can.pin), ...(can.desktop && pr.key ? [desktopItem('pr', pr.key, can.desktop, report)] : [])],
    can.boards ?? [],
    [
      ...(can.showLane ? [{ label: `Show worktree ${can.showLane.lane.callsign}`, run: can.showLane.run }] : []),
      ...some(copyItem('Copy link', pr.url, 'PR link', report)),
      ...some(copyItem('Copy branch name', pr.head, 'branch name', report)),
    ],
  );
}

/** One way to open a PR's changed file in an editor: the editor's name and icon, and the run. */
export interface FileOpen {
  editor: string;
  icon?: MenuImage;
  run: () => void;
}

/** What a window can do with a PR's changed file. */
export interface PrFileCan {
  report: Report;
  /** As a diff, where an editor of yours opens one (the board's `apps.diffEditor`). */
  diff?: FileOpen;
  /** At its first change, in your editor, where a worktree on this Mac holds the PR. */
  file?: FileOpen & { line: number | null };
  github: () => void;
}

/** A PR's changed file's menu (PrFiles.tsx): opening it as a diff or at its first change in your
 *  editor, on GitHub, and copying its path. */
export function prFileMenu(path: string, can: PrFileCan): MenuSpec {
  const { diff, file } = can;
  return sections(
    [
      ...(diff ? [{ label: `Open diff in ${diff.editor}`, icon: diff.icon, run: diff.run }] : []),
      ...(file ? [{ label: file.line ? `Open in ${file.editor} at line ${file.line}` : `Open in ${file.editor}`, icon: file.icon, run: file.run }] : []),
      { label: 'Open on GitHub', run: can.github },
    ],
    some(copyItem('Copy path', path, 'path', can.report)),
  );
}

/** How a window changes todos, for the items that do: status, waiting, due date, labels and
 *  project. An item shows only where the window has what it needs. */
export interface TodoEdit {
  /** Runs a change: through the main window's store, which shows it at once, or straight to the
   *  engine (`todoOp`), whose board shows it. */
  run: (op: TodoOp) => void;
  /** Every todo, for Mark as waiting and Stop waiting: what a todo waits on is other todos. */
  todos?: Todo[];
  /** The labels to put on a todo or take off, for Labels. */
  labels?: Label[];
  /** The projects a todo can be in, for Move to project. */
  projects?: string[];
  /** Pick a date…: the todo panel's date picker. */
  pickDate?: (t: Todo) => void;
  /** Says what stopping waits changed, with the changes that put it back (the main window's
   *  undo). Without it, the window's report says it. */
  stopped?: (said: string, undo: TodoOp[]) => void;
}

/** Mark as waiting or Stop waiting (`waitingChange`), from a menu or a key. */
export function toggleWaiting(ts: Todo[], edit: TodoEdit, report: Report) {
  const w = edit.todos && waitingChange(ts, edit.todos);
  if (!w) return;
  for (const op of w.ops) edit.run(op);
  if (w.said) {
    if (edit.stopped) edit.stopped(w.said, w.undo);
    else report.info(w.said);
  }
}

/** Todo, In progress and Done, the one they're all at checked. */
function statusItems(ts: Todo[], edit: TodoEdit): MenuSpec {
  return STATUSES.map((st) => ({ label: STATUS_WORD[st], checked: ts.every((t) => t.status === st), run: () => ts.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { status: st } })) }));
}

function waitingItems(ts: Todo[], edit: TodoEdit, report: Report): MenuSpec {
  const w = edit.todos && waitingChange(ts, edit.todos);
  return w ? [{ label: w.label, run: () => toggleWaiting(ts, edit, report) }] : [];
}

/** Ready for review, or Back to in progress (`reviewChange`). */
function reviewItems(ts: Todo[], edit: TodoEdit): MenuSpec {
  const r = reviewChange(ts);
  return r ? [{ label: r.label, run: () => r.ops.forEach((op) => edit.run(op)) }] : [];
}

/** The Due date submenu: the days `dueChoices` offers, any day in the panel's picker (for one
 *  todo), and taking it off. A day is checked when every todo is due then. The todo card's strip
 *  has it as Due… (TodoCard.tsx). */
export function dueItem(ts: Todo[], edit: TodoEdit): MenuGroup {
  const set = (due: string | null) => ts.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { due } }));
  const same = ts.every((t) => t.due === ts[0].due) ? ts[0].due : null;
  const pick = edit.pickDate;
  return {
    label: 'Due date',
    items: [
      ...dueChoices(Date.now()).map((c) => ({ label: c.label, checked: same === c.due, run: () => set(c.due) })),
      ...(ts.length === 1 && pick ? [{ label: 'Pick a date…', run: () => pick(ts[0]) }] : []),
      ...(ts.some((t) => t.due) ? ['separator' as const, { label: ts.length === 1 ? 'Remove due date' : 'Remove due dates', run: () => set(null) }] : []),
    ],
  };
}

/** A session's Labels, or several's: each label, checked where every one of them wears it, which
 *  takes it off them all, else puts it on the ones without it. A label goes by its name, since a
 *  session on another device wears that Mac's labels (actions.rs `label`), and the ones they wear
 *  that `labels` doesn't name come after. None when there's no label to offer: the session's
 *  header makes the first (SessionHeader.tsx `SessionLabels`). */
export function labelsMenu(ss: readonly Session[], labels: readonly Label[], report: Report): MenuGroup | undefined {
  const same = (a: Label, b: Label) => a.name.toLowerCase() === b.name.toLowerCase();
  const worn = ss.flatMap((s) => s.labels ?? []);
  const offered = [...labels, ...worn.filter((w, i) => !labels.some((l) => same(l, w)) && worn.findIndex((x) => same(x, w)) === i)];
  if (ss.length === 0 || offered.length === 0) return undefined;
  const keys = ss.map((s) => s.key);
  const items = offered.map((l) => {
    const all = ss.every((s) => (s.labels ?? []).some((x) => same(x, l)));
    return { label: l.name, checked: all, run: () => void labelAhead(keys, all ? [] : [l], all ? [l.name] : []).catch((e: unknown) => report.error(errorText(e))) };
  });
  return { label: 'Labels', items };
}

/** Labels: each one, checked where the todo wears it, putting it on or taking it off. */
function labelsItems(t: Todo, edit: TodoEdit): MenuSpec {
  const labels = edit.labels;
  if (!labels) return [];
  const items = labels.map((l) => ({
    label: l.name,
    checked: t.labels.includes(l.id),
    run: () => edit.run({ op: 'update', id: t.id, patch: { labels: t.labels.includes(l.id) ? t.labels.filter((x) => x !== l.id) : [...t.labels, l.id] } }),
  }));
  return [{ label: 'Labels', items }];
}

/** Move to project: the projects, the one it's in checked. */
function projectItems(t: Todo, edit: TodoEdit): MenuSpec {
  const projects = edit.projects;
  if (!projects) return [];
  return [{ label: 'Move to project', items: projects.map((p) => ({ label: p, checked: t.project === p, run: () => edit.run({ op: 'update', id: t.id, patch: { project: p } }) })) }];
}

/** Archive todo, or Unarchive todo once it's archived; for several, any not archived are archived,
 *  and when all are they come out of it. `archive` does it where that does more (the main
 *  window's undo), else `edit`. */
function archiveItems(ts: Todo[], edit: TodoEdit | undefined, archive: ((archived: boolean) => void) | undefined): MenuSpec {
  const on = ts.some((t) => !t.archivedAt);
  const changing = ts.filter((t) => !t.archivedAt === on);
  const run = archive ?? (edit && ((archived: boolean) => changing.forEach((t) => edit.run({ op: 'update', id: t.id, patch: { archived } }))));
  if (!run) return [];
  const what = ts.length === 1 ? 'todo' : count(changing.length, 'todo');
  return [{ label: `${on ? 'Archive' : 'Unarchive'} ${what}`, run: () => run(on) }];
}

/** Copy as prompt: the prompt the todos would start a session with, attachments as their paths. */
function copyPromptItem(ts: Todo[], report: Report): MenuAction {
  const what = ts.length > 1 ? 'todos as a prompt' : 'todo as a prompt';
  // The clipboard's handed the prompt while the click is handled, before it's read (clipboard.ts).
  const copy = () =>
    copyText(expandAttachments(todosPrompt(ts))).then(
      () => report.info(`Copied the ${what}.`),
      (e: unknown) => report.error(errorText(e)),
    );
  return { label: 'Copy as prompt', run: () => void copy() };
}

export interface TodoCan {
  report: Report;
  /** Start session…: the quick panel on its prompt. */
  start: () => void;
  /** Its session, the running one else the latest, to open where it lives. */
  session?: { lane: Lane; session: Session; open: () => void };
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
  /** Changing its status, waiting, due date, labels and project, as far as the window can. */
  edit?: TodoEdit;
  /** What's on the desktop, as `ref:key`, for Pin to desktop. */
  desktop?: ReadonlySet<string>;
  /** Add to board, and Remove from board on the board it's on. */
  boards?: MenuSpec;
  /** Archive todo and Unarchive todo, where that does more (the main window's undo); else `edit`
   *  does it. */
  archive?: (archived: boolean) => void;
  /** Delete todo, where it can be put back (the main window's undo). */
  remove?: () => void;
}

/** A todo's menu: starting a session for it, opening its session, showing it; its status,
 *  waiting, review, due date, labels and project; pinning it; copying it; archiving it; deleting
 *  it. */
export function todoMenu(t: Todo, can: TodoCan): MenuSpec {
  const { report, edit } = can;
  const s = can.session;
  return sections(
    [
      { label: 'Start session…', run: can.start },
      ...(s ? [{ label: `Open ${s.session.account}: ${s.session.title.slice(0, 48)}`, run: s.open }] : []),
      ...(can.reveal ? [{ label: 'Open in main window', run: can.reveal }] : []),
    ],
    edit ? [...statusItems([t], edit), ...waitingItems([t], edit, report), ...reviewItems([t], edit), 'separator', dueItem([t], edit), ...labelsItems(t, edit), ...projectItems(t, edit)] : [],
    can.desktop ? [desktopItem('todo', t.id, can.desktop, report)] : [],
    can.boards ?? [],
    [copyPromptItem([t], report), ...some(copyItem('Copy todo ID', t.id, 'todo ID', report))],
    [...archiveItems([t], edit, can.archive), ...(can.remove ? [{ label: 'Delete todo', run: can.remove }] : [])],
  );
}

/** The menu of several todos picked together: one session for them all; their status, waiting,
 *  review and due date; the boards; copying them; archiving them; deleting them. */
export function todosMenu(ts: Todo[], can: Pick<TodoCan, 'report' | 'start' | 'edit' | 'boards' | 'archive' | 'remove'>): MenuSpec {
  const { report, edit } = can;
  return sections(
    [{ label: `Start one session for ${ts.length} todos…`, run: can.start }],
    edit ? [...statusItems(ts, edit), ...waitingItems(ts, edit, report), ...reviewItems(ts, edit), dueItem(ts, edit)] : [],
    can.boards ?? [],
    [copyPromptItem(ts, report), ...some(copyItem('Copy todo IDs', ts.map((t) => t.id).join(' '), 'todo IDs', report))],
    [...archiveItems(ts, edit, can.archive), ...(can.remove ? [{ label: `Delete ${ts.length} todos`, run: can.remove }] : [])],
  );
}

export interface ScheduleCan {
  report: Report;
  /** Run now: as its time coming would, paused or not. */
  run: () => void;
  /** Edit…: the dialog that changes it. */
  edit: () => void;
  pause: (paused: boolean) => void;
  remove: () => void;
}

/** A schedule's menu, in its row and on its panel's ⋯: running it now, changing it, pausing or
 *  resuming it, copying its id for `codealong schedule`, deleting it. */
export function scheduleMenu(s: Pick<Schedule, 'id' | 'name' | 'paused'>, can: ScheduleCan): MenuSpec {
  return sections(
    [
      { label: 'Run now', run: can.run },
      { label: 'Edit…', run: can.edit },
      { label: s.paused ? 'Resume' : 'Pause', run: () => can.pause(!s.paused) },
    ],
    [...some(copyItem('Copy schedule ID', s.id, 'schedule ID', can.report))],
    [{ label: 'Delete schedule', run: can.remove }],
  );
}

/** The todo panel's ⋯ menu: what the panel has no control for. */
export function todoPanelMenu(t: Todo, can: Pick<TodoCan, 'report' | 'edit' | 'archive' | 'remove'>): MenuSpec {
  const { report, edit } = can;
  return sections(
    [...(edit ? projectItems(t, edit) : []), copyPromptItem([t], report), ...some(copyItem('Copy todo ID', t.id, 'todo ID', report))],
    [...archiveItems([t], edit, can.archive), ...(can.remove ? [{ label: 'Delete todo', run: can.remove }] : [])],
  );
}
