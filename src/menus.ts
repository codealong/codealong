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

import { botOp, closeSession, forkConversation, forkSession, getAccounts, moveSession, moveSessionTo, moveSessionWhenFree, ownSessions, openCall, resumeSession, sessionCancel, sessionWindow, setSessionDoneAfter, showMain, signIn, stopListening, switchSessionPlace, type MergeDone, type MoveOptions, type HelpersChosen } from './api';
import { moveSubmenuLabel, moveTargetsFor, type MoveFollow, type MoveTarget } from './handoff';
import { archiveAhead, asideAhead, doneAhead, labelAhead, loudAhead, quietAhead, raiseAhead, seenAhead, sendAhead, sentWorthSaying, snoozeAhead, unreadAhead, urgentAhead } from './ahead';
import type { MenuAction, MenuGroup, MenuSpec } from './contextMenu';
import { shortOf } from './devices';
import { addToDraft } from './drafts';
import { agoPhrase, count } from './format';
import { folderMenu, opensInEditor, terminalTarget } from './editors';
import { DELETES, EDITS, MOVES_FOLDERS, renames } from './harness';
import { chromeLabel, openLabel } from './open';
import { asideable, canBeLoud, closable, endedOnApiError, endedSignedOut, helpsAnAgent, madeQuiet, seenable, stoppable, unreadable, waitsOnYou } from './lanes';
import { AUTO_SNOOZE_CHORD, autoSnooze, snoozeMenu, type AutoSnooze } from './snooze';
import { rememberResumed, resumeAccount, resumedIn } from './start';
import { switchPlacesFor } from './switchPlace';
import { accountOf, startAccountsNow } from './startAccounts';
import { BOT_PREFIX, canBecomeBot, isStandIn, underBotMenu } from './bots';
import type { AccountInfo, BotItem, ForkPoint, Label, Lane, PrItem, SchedulePastSession, Session, StartAccount, StartPlace, Started } from './types';
import { botAddress, botViewOf, showBotConversation, showBotSession } from './botConversation';
export { chordKeys, chordSigns } from './platform';
import type { MergeForm } from './merge';
import { prReady } from './prStatus';
import { outOfLine } from './raised';
import { errorText, type Report } from './report';
import { askToListen, voiceNow } from './listening';
import { keptByOrchestrator, orchestratorActions } from './orchestrators';
import { revealWords, copyItem, type Editors, item, laidOut, type Left, newSessionItem, prItem, sections, sessionDesktopItem } from './menus/shared';
import { CHORDS } from './menus/chords';
import { labelsMenu } from './menus/entities';
import { again, askingOfHelpers, doneTitle, finishSession, held, heldByWork, helpersChosen, hold, reusesItsOwn, unfinishedHelpers, type DoneHelpersCan } from './menus/done';

export * from './menus/shared';
export * from './menus/chords';
export * from './menus/entities';
export * from './menus/done';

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

export interface SessionCan {
  report: Report;
  /** Its open side conversation is answering, where the window hears of it (side.ts
   *  `useSideAnswering`): one that needs you for something marking it seen doesn't settle is set
   *  aside in Mark as seen's place, by its key (`aside`). */
  answering?: boolean;
  /** Opens one of its worktree's targets: the session where it lives, the folder in an editor. */
  open: (lane: Lane, target: string) => void;
  /** Opens the settings of the bot whose session it is, by the bot's id, where the window has
   *  them (the main window's Bot dialog, botDialog.ts). */
  archiveBot?: (id: string) => void;
  editBot?: (id: string) => void;
  /** Asks whether to delete it (botDialog.ts `openBotDelete`). */
  deleteBot?: (id: string) => void;
  /** Asks whether to delete a session for good (sessionDelete.ts `openSessionDelete`). */
  deleteSession?: (s: Session) => void;
  /** Puts an existing session under a bot as its helper (botDialog.ts `openBotAttach`). */
  /** Makes a bot of a session of yours (botDialog.ts `openBotOf`). */
  makeBot?: () => void;
  attachBot?: { bots: readonly BotItem[]; run: (botId: string) => void };
  /** The earlier sessions of the bot whose session it is that the window can show, and what shows
   *  one, where the window shows a bot's conversation in its session's panel (the main window):
   *  its menu has Show the session there, and Earlier sessions. */
  botSessions?: (id: string) => { past: SchedulePastSession[]; show: (key: string) => void } | undefined;
  /** The terminal app's name, for Open in Ghostty where the worktree doesn't name the target. */
  terminal: string;
  /** Starts the menu with the session's name and worktree, where what was clicked doesn't say
   *  (a pill on the bar). */
  heading?: boolean;
  /** Shows it in the main window, from the other windows. */
  reveal?: () => void;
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
   *  window shows one and `[apps] run_in` keeps them in Codealong, or on the session's own Mac
   *  for one on another that shows them here: it takes ⌃` from Open in your terminal app, which
   *  stays in the folder's menu. `has` says it has one already. */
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
   *  has left the list, as an archived one has. A fork follows its copy even from a different row. */
  moving?: (copy: Promise<MoveFollow>, reason?: 'fork') => void;
  /** Add to board, and Remove from board on the board it's on, where the window has boards. */
  boards?: MenuSpec;
  /** Toggle items in Sessions to show or hide finished helpers, headless runs and answered side
   *  conversations under a session's row (rowSignal.ts `relatedMenuItems`). */
  related?: MenuSpec;
  /** Selects every finished session listed in Sessions together, on a finished session's menu
   *  when there are two or more (`mainCan.ts`). */
  selectFinished?: MenuAction;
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
  main: ['report', 'keys', 'open', 'terminal', 'editors', 'newSession', 'ownTerminal', 'todos', 'pin', 'desktop', 'windows', 'rename', 'worktrees', 'archive', 'undoDone', 'left', 'failed', 'mergeDone', 'doneHelpers', 'moving', 'boards', 'related', 'selectFinished', 'labels', 'archiveBot', 'editBot', 'deleteBot', 'deleteSession', 'attachBot', 'makeBot', 'botSessions'],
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
  /** The windows' parts for the card they show: the waiting window's (ui/WaitingWork.tsx), the
   *  notch's (ui/NotchSession.tsx) and the peek's (ui/Peek.tsx). */
  waiting: ['report', 'open', 'reveal', 'reply', 'rename', 'left', 'failed', 'moving', 'worktrees'],
  notch: ['report', 'open', 'reveal', 'rename', 'left', 'failed', 'moving'],
  peek: ['report', 'open', 'reveal', 'rename', 'left', 'moving'],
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

/** What a window's Merge and done… dialog asks about: the session, the PR it's the primary
 *  session of, whether you reuse its worktree (`holdsReusable`), and what comes of it once confirmed. */
export interface MergeDoneAsk {
  lane: Lane;
  session: Session;
  reusable: boolean;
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
   *  session starts afresh from its notes, or it's turned off, which for a session it keeps going
   *  itself is its `done`. */
  look?: MenuAction;
  fresh?: MenuAction;
  turnOff?: MenuAction;
  /** For a bot's session, now or before: its bot's settings (`SessionCan.editBot`), and deleting
   *  the bot, for its session now (`SessionCan.deleteBot`). */
  archiveBot?: MenuAction;
  editBot?: MenuAction;
  deleteBot?: MenuAction;
  /** For a bot's session now, whose panel shows its bot's conversation: its record instead, or
   *  the conversation again, and its earlier sessions (`SessionCan.botSessions`). */
  showSession?: MenuAction;
  earlierSessions?: MenuGroup;
  /** Where it lives: missing for one on another device, which opens on its own Mac. */
  open?: MenuAction;
  /** A session on this Mac that isn't running: each place its account's sessions go on in, on
   *  the account's own model (its box picks another). */
  resume?: MenuGroup;
  /** Moves a running or Codealong-hosted session to another place (terminal, Codealong, etc.). */
  runIn?: MenuGroup;
  /** A new terminal in its folder (⌃`): `ownTerminal` where the session has terminals of
   *  Codealong's own (on its Mac, for one on another), else the terminal app's here, which the menu
   *  has as the first of `folder`. */
  terminal?: MenuAction;
  folder?: MenuAction | MenuGroup;
  /** Its terminal of Codealong's own, in the drawer under it: shown, or a new one (⌃`). */
  ownTerminal?: MenuAction;
  pr?: MenuAction;
  chrome?: MenuAction;
  reveal?: MenuAction;
  /** Open in its own window, out of the main window's panel, or Show its window once it's out. */
  window?: MenuAction;
  reply?: MenuAction;
  newSession?: MenuAction;
  fork?: MenuAction;
  /** Opens a copy, putting the original prompt in its draft for a cut before it. */
  forkAt?: (point: ForkPoint, text?: string) => void;
  /** Sends a replacement when rewinding an answer or restoring a comment's context. */
  edit?: (cursor: number, prompt: string) => void;
  move?: MenuAction | MenuGroup;
  /** To another worktree on this Mac, or a chat of its own, as itself. */
  moveFolder?: MenuGroup;
  /** The move a usage limit's stop suggests: to the account with room (`Session.limit`). */
  moveOn?: MenuAction;
  /** The accounts `move` goes to, for a window that asks which first (MoveAccount.tsx). */
  moveAccounts?: AccountMoves;
  /** Follows a confirmed move in place once its copy appears on the board (SessionApproval.tsx). */
  followMove?: (copy: Promise<MoveFollow>) => void;
  /** A turn that was cut off goes on where it lives (a Codealong-hosted session) or where its
   *  account's last session did, told to carry on (`Session.cutOff`, start.rs `CARRY_ON`). */
  carryOn?: MenuAction;
  /** A turn a usage limit stopped goes on once the limit lifts: the session is sent
   *  `CARRY_ON_LIMIT` as if you'd typed it, resuming where Carry on would take one that isn't
   *  running. Carry on now while Codealong carries it on by itself (`SessionLimit.continues`). */
  carryOnLimit?: MenuAction;
  /** A turn an API error ended goes again: the session is sent `TRY_AGAIN` as if you'd typed it
   *  (`Session.apiError`). Try now where Codealong carries it on by itself once its API can be
   *  reached (`ConnectionLost.continues`). */
  tryAgain?: MenuAction;
  /** Opens a terminal that signs its account in (`signInTo`), for a turn its account's sign-in was
   *  turned down for (`Session.signedOut`), on this Mac. */
  signIn?: MenuAction;
  stop?: MenuAction;
  /** Calls it, to talk with it out loud hands free (the engine's call.rs): for a session on this
   *  Mac, while voice is turned on. */
  call?: MenuAction;
  /** Talk, its replies in writing (listen.rs `Role::Talk`), where Listen… is offered. */
  write?: MenuAction;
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
   *  it up (board.rs `apply_raise`). Back in line for one that paged you too. */
  raise?: MenuAction;
  /** Urgent, checked, while its agent says its work is (or you did, before Loud took its place): it
   *  goes ahead of the rest every time it waits on you, until its work is finished or you clear it
   *  here. */
  urgent?: MenuAction;
  snooze?: MenuGroup;
  /** The auto-snooze choice for this session (snooze.ts `autoSnooze`), shown on its split Snooze button. */
  autoSnooze?: AutoSnooze;
  /** Snoozes an unsnoozed session until a specific time (e.g. when its account's limit lifts). */
  snoozeUntil?: (until: number) => void;
  /** Quiet, checked while it is: its turns don't wait on you, only what needs you does, until
   *  it's unchecked (board.rs `apply_quiet`). */
  quiet?: MenuAction;
  /** Loud, checked while it is, the opposite of Quiet: it goes ahead of the rest every time it waits
   *  on you, until it's unchecked (board.rs `apply_raise`). */
  loud?: MenuAction;
  /** A helper (Session.helper) made a session of your own, for good: listed and waiting on you
   *  as any of yours. */
  own?: MenuAction;
  /** Puts an existing local session under a bot as its helper (`underBotMenu`). */
  underBot?: MenuAction | MenuGroup;
  /** Makes it a bot, going on as its first session (`canBecomeBot`). */
  makeBot?: MenuAction;
  /** Its labels: each one checked while it wears it (`labelsMenu`). */
  labels?: MenuGroup;
  /** Puts labels on it and takes others off, by name (ahead.ts `labelAhead`), from the labels
   *  todos wear: its header's chips and their picker (SessionHeader.tsx `SessionLabels`). Missing
   *  where the window doesn't have the labels. */
  relabel?: { labels: readonly Label[]; run: (add: Label[], remove: string[]) => void };
  close?: MenuAction;
  /** Done with it: it ends as far as Codealong can end it, and is marked seen and archived. */
  done?: MenuAction;
  /** What that does to it, for the tooltip of a button that runs it (`doneTitle`). */
  doneSays?: string;
  /** Arms or disarms marking it done automatically once its current turn finishes cleanly. */
  doneAfter?: MenuAction;
  /** Merge #N and done…: it's the primary session of a PR that's ready to merge (`mergesWith`).
   *  The window's dialog asks first and merges it, and then the engine marks it done as Mark as
   *  done does, work under way ended too, since the dialog said it would be. */
  mergeDone?: MenuAction;
  /** None for an orchestrator's session, which is turned off instead (`done`). */
  archive?: MenuAction;
  /** Delete…: asks first, then deletes it for good (`deletable`). */
  delete?: MenuAction;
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

/** What Carry on sends a session whose turn stopped at a usage limit that has since lifted
 *  (`carryOnLimit`): matches `reconnect::Why::Limit::message`, so the conversation reads it back
 *  as `Carry on · limit lifted` (reconnect.rs `glance`). */
export const CARRY_ON_LIMIT = "Your last turn stopped at your account's usage limit, which has lifted. Carry on where you left off.";

function carryOnLimitAction(
  s: Session,
  said: (label: string, work: Promise<string | null | undefined | void>) => Promise<unknown>,
): MenuAction | undefined {
  if (!s.limit || s.limit.resetsAt == null || s.status === 'working' || s.archived || s.movedTo || s.hostApp) return undefined;
  return {
    label: s.limit.continues ? 'Carry on now' : 'Carry on',
    run: () => {
      const to = goesOnIn(s);
      if (to) rememberResumed(s.account, to.place);
      const resume = to && { place: to.place, model: null, effort: null };
      void said(`Carrying ${s.title} on…`, sendAhead(s, CARRY_ON_LIMIT, { resume }).then((sent) => (sentWorthSaying(sent) ? sent.message : null)));
    },
  };
}

/** Opens a terminal on this Mac that signs `account` in, with its harness's own sign-in (engine/handle.rs
 *  `sign_in`), and says so. The usage bar's chip, a signed-out session's Sign in and `/login` in
 *  its box all go this way. */
export function signInTo(account: string): Promise<string> {
  return signIn(account).then(() => `Signing in to ${account} in your terminal.`);
}

/** Whether Delete… is offered for `s`: one on this device, of a harness that can delete it for good
 *  (harness.ts `DELETES`), not one in the Claude app, which keeps its own, nor a bot's or an
 *  orchestrator's own session, which goes as its bot or orchestrator does. */
export function deletable(lane: Pick<Lane, 'device'>, s: Session): boolean {
  if (lane.device || s.visitor || !DELETES.includes(s.harness)) return false;
  if (s.harness === 'claude' && s.surface === 'app') return false;
  return !s.bot?.current && !keptByOrchestrator(s);
}

function forkActions(s: Session, can: SessionCan): Pick<SessionActions, 'fork' | 'forkAt' | 'edit'> {
  if (!EDITS.includes(s.harness)) return {};
  const { report } = can;
  // Keep drafts in the window. Sending one to the engine would start a turn on the
  // unedited prompt, and writing it before the copy has a key risks changing the original.
  const follow = (work: Promise<Started | null>, draft?: string) => {
    const startedCopy = report.busy ? report.busy(`Forking ${s.title}…`, work) : work;
    const copy: Promise<MoveFollow> = startedCopy.then((started) => {
      if (started?.message) report.info(started.message);
      if (!started?.key || started.key === s.key) throw new Error('The session didn’t return a new copy.');
      if (draft) addToDraft(started.key, draft);
      if (!can.moving) void showMain({ kind: 'fork', key: started.key }).catch((e: unknown) => report.error(errorText(e)));
      return { kind: 'key', key: started.key };
    });
    can.moving?.(copy.catch(() => null), 'fork');
    copy.catch((e: unknown) => report.error(errorText(e)));
  };
  const forkAt = (point: ForkPoint, text?: string) =>
    follow(forkConversation(s.key, point, point.kind === 'first' ? text : undefined), point.kind === 'before' ? text : undefined);
  const edit = (cursor: number, prompt: string) => follow(forkSession(s.key, { prompt, from: cursor }));
  return { fork: { label: 'Fork', run: () => forkAt({ kind: 'latest' }) }, forkAt, edit };
}

export function sessionActions(lane: Lane, s: Session, can: SessionCan): SessionActions {
  // A teammate's session is theirs: nothing Codealong does to a session reaches it, so no key or
  // button acts on it (teammates.ts).
  if (lane.teammate) return { askAside: () => {}, copyId: { label: 'Copy session ID', enabled: false, run: () => {} } };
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
  const movable = here && !movedHere.has(s.key) && !s.visitor && !s.movedTo && !s.hostApp;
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
  const resumeTo = here && !s.live && !s.hosted && !s.hostApp && s.surface === 'cli' ? resumePlaces(s) : [];
  const cutOff = s.cutOff != null && s.status !== 'working';
  const carryHow = carriesOn(s);
  const tryAgain = () => {
    const to = goesOnIn(s);
    if (to) rememberResumed(s.account, to.place);
    const resume = to && { place: to.place, model: null, effort: null };
    return said(`Trying ${s.title} again…`, sendAhead(s, TRY_AGAIN, { resume }).then((sent) => (sentWorthSaying(sent) ? sent.message : null)));
  };
  const resumeAt = (place: StartPlace, remember: boolean) =>
    busy(`Resuming ${s.title}…`, resumeSession(s.key, { place, model: null, effort: null }))
      .then((sent) => {
        if (remember) rememberResumed(s.account, place);
        report.info(sent.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  const resume = (to: StartAccount['places'][number]) => resumeAt(to.place, true);
  const placeSwitch = here ? switchPlacesFor(s, accountOf(startAccountsNow(), s)) : null;
  const runInTo = placeSwitch ? placeSwitch.places.filter((p) => p.place !== placeSwitch.current) : [];
  // Busy, it moves once it's free (placemove.rs), as Runs in in its box moves it.
  const runIn = (to: StartAccount['places'][number]) =>
    (placeSwitch?.busy ? moveSessionWhenFree(s.key, to.place) : busy(`Moving ${s.title} to ${to.label}…`, switchSessionPlace(s.key, to.place)))
      .then((sent) => {
        rememberResumed(s.account, to.place);
        report.info(sent.message);
      })
      .catch((e: unknown) => report.error(errorText(e)));
  // Only a session Codealong can close and open again in a terminal moves: not an app's, nor one
  // Codealong runs itself.
  const movesFolders = movable && !!s.resumeCommand && MOVES_FOLDERS.includes(s.harness) && s.surface === 'cli' && !s.hosted && !s.hostApp && !s.visitor;
  // A session a usage limit stopped is told to go on where it moves (actions.rs), so it says so.
  const goesOn = s.limit && s.status !== 'working' ? ' and go on' : '';
  const suggested = s.limit?.moveTo && moveTo.includes(s.limit.moveTo) && goesOn ? s.limit.moveTo : null;
  // Archive ends it as Mark as done does (`finishSession`); this takes it out of the archive.
  const unarchive = can.archive ? () => can.archive?.(false) : () => void archiveAhead(s.key, false).catch((e: unknown) => report.error(errorText(e)));
  const done = () => finishSession(s, can);
  const reusable = reusesItsOwn(lane, s, can.doneHelpers);
  // Merged from the window's dialog and marked done with it, ahead of GitHub: the session has left
  // as the dialog goes, and the window goes on, as from Mark as done. How it went is said as Mark
  // as done says it, so a floating window says only what didn't go as asked. A merge GitHub
  // refuses brings the dialog back with the commit as it was written and why (MergeDone.tsx
  // `useMergeDone` says where), the session as it was and round again (`failed`); where the
  // dialog isn't surely in front of you, the window says why too.
  const askMerge = (pr: PrItem, refused?: MergeDoneAsk['refused']): boolean => {
    const lanes = can.doneHelpers?.lanes ?? [];
    const helpers = unfinishedHelpers(lanes, [s.key]);
    return can.mergeDone?.ask({ lane, session: s, pr, refused, reusable, helpers, choose: (end) => helpersChosen(lanes, helpers, end), then: afterMerge(pr) }) ?? false;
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
  // A bot's session starts afresh as its bot's: a new one takes over from its notes (bots.ts).
  const botFresh = !s.visitor && !lane.device && s.bot?.current && !s.archived ? { label: 'Start afresh', run: () => void botOp({ op: 'fresh', id: s.bot!.id }).then(() => report.info(`A new session takes over for ${s.bot?.name}, going on from its notes.`), (e: unknown) => report.error(errorText(e))) } : undefined;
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
  const auto = s.archived || keptByOrchestrator(s) || isStandIn(s) ? undefined : autoSnooze(s, lane.pr, now);
  return {
    // One on another device opens on its own Mac (peerfeed.rs `shareable`): Open in main window reads it.
    open: s.openTarget && !(s.hostApp && !s.hostApp.openable) ? { label: openLabel(lane, s, can.terminal), run: () => can.open(lane, s.openTarget) } : undefined,
    resume: resumeTo.length > 1 ? { label: cutOff ? 'Carry on in' : 'Resume in', items: resumeTo.map((to) => ({ label: to.label, run: () => void resume(to) })) } : undefined,
    runIn: runInTo.length > 0 ? { label: 'Run in', items: runInTo.map((to) => ({ label: to.label, checked: placeSwitch?.moving ? to.place === placeSwitch.moving : undefined, run: () => void runIn(to) })) } : undefined,
    terminal: ownTerminal ?? (opensInEditor(lane) ? { label: `Open folder in ${can.terminal}`, run: () => can.open(lane, terminalTarget(s.key)) } : undefined),
    folder: can.editors && opensInEditor(lane) ? item(folderMenu(can.editors.apps, can.editors.icons, (id) => can.open(lane, id), { name: can.terminal, key: s.key, accelerator: can.keys && !ownTerminal ? CHORDS.terminal : undefined })) : undefined,
    ownTerminal,
    pr: prItem(lane, report),
    // Its tab in Chrome, in whichever profile's window has it; Chrome here, so not for a session
    // on another device.
    chrome: here && s.chrome ? { label: chromeLabel(s.chrome), run: () => can.open(lane, `s|${s.key}|chrome`) } : undefined,
    reveal: can.reveal && { label: revealWords('Sessions'), run: can.reveal },
    // The window the peek's Keep makes, beside the window asking: it takes the keyboard, so you go
    // on there.
    window: can.windows ? { label: can.windows.has(s.key) ? 'Show its window' : 'Open in its own window', run: () => void sessionWindow(s.key, true).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    reply: can.reply && { label: 'Reply here', run: can.reply },
    newSession: newSessionItem(lane, can.newSession),
    ...forkActions(s, can),
    move:
      moveTargets.length > 1
        ? { label: `Move${goesOn} to`, items: moveTargets.map((t) => moveItem(t.account, moveSubmenuLabel(t, s.harness, suggested))) }
        : moveTargets.length === 1
          ? moveItem(moveTargets[0].account, `Move to ${moveSubmenuLabel(moveTargets[0], s.harness, null)}${goesOn}`)
          : undefined,
    moveFolder: movesFolders ? folderMoves(lane, can.worktrees ?? [], (to) => void moveFolder(to)) : undefined,
    moveOn: suggested ? moveItem(suggested, `Move to ${suggested} and go on`) : undefined,
    moveAccounts: moveTargets.length > 0 ? { to: moveTo, targets: moveTargets, suggested, goesOn: !!goesOn, run: move } : undefined,
    followMove: can.moving,
    carryOn: carryHow
      ? {
          label: 'Carry on',
          run: () => void resumeAt(carryHow.place, carryHow.remember),
        }
      : undefined,
    carryOnLimit: carryOnLimitAction(s, said),
    // Sent as the box sends it, shown in the conversation at once; what happened is said only
    // where it's news (opened to paste, say). One that isn't running goes on where Carry on would
    // take it.
    tryAgain: endedOnApiError(s) && !s.archived && !s.hostApp ? { label: s.connectionLost?.continues ? 'Try now' : 'Try again', run: () => void tryAgain() } : undefined,
    // Its account is on this Mac only when it is.
    signIn: here && endedSignedOut(s) ? { label: 'Sign in', run: () => void said(`Signing in to ${s.account}…`, signInTo(s.account)) } : undefined,
    // The session carries on, waiting for you.
    stop: stoppable(s) ? { label: 'Stop turn', run: () => void said(`Stopping ${s.title}…`, sessionCancel(s.key)) } : undefined,
    call: callItem(s, report),
    write: talkInWritingItem(lane, s),
    listen: listenItem(lane, s, report),
    rename: can.rename && (renames(s) || (s.bot?.current && !s.archived)) ? { label: 'Rename…', run: can.rename } : undefined,
    seen: seenable(s) ? { label: 'Mark as seen', run: () => settle('marked seen')(seenAhead([s.key])) } : can.answering ? aside : undefined,
    aside,
    askAside,
    // It joins what waits on you rather than leaving it, so a window working through that stays.
    unread: unreadable(s) ? { label: 'Mark as unread', run: () => void unreadAhead([s.key]).catch((e: unknown) => report.error(errorText(e))) } : undefined,
    // An orchestrator's session leads Sessions on its own: pinning it would change nothing.
    pin: s.archived || s.orchestrator ? undefined : can.pin,
    desktop: !s.archived && can.desktop ? sessionDesktopItem(s, can.desktop, report) : undefined,
    // Kept on the Mac it runs on, so it's first on every device. It joins the top of what waits
    // on you rather than leaving it, so a window working through that stays.
    raise: s.archived ? undefined : { label: outOfLine(s) ? 'Back in line' : 'Move to top', run: () => void raiseAhead([s.key], !outOfLine(s)).catch((e: unknown) => report.error(errorText(e))) },
    // A helper goes by the session it works for (board.rs `share_ahead`).
    urgent: s.urgent && !s.archived && !helpsAnAgent(s) ? urgentItem([s], 'Urgent', report) : undefined,
    // On the Mac it runs on, which keeps it, so it's snoozed on every device. Auto snooze is
    // offered first on ⇧⌘H, followed by the manual times.
    snooze: auto ? snoozeMenu([s.key], now, { until: s.snoozedUntil, forRoom: s.snoozedForRoom, wake: s.snoozedWake, auto, onDone: settle('snoozed'), chords: !!can.keys }) : undefined,
    autoSnooze: auto,
    snoozeUntil: s.archived || keptByOrchestrator(s) || isStandIn(s) || s.snoozedUntil ? undefined : (until: number) => settle('snoozed')(snoozeAhead([s.key], until)),
    // Kept on the Mac it runs on too. Quieted, a turn that ended leaves what waits on you, and a
    // window working through that goes on; one that needs you stays.
    quiet: s.archived
      ? undefined
      : {
          label: 'Quiet',
          checked: madeQuiet(s),
          run: () => {
            const quiet = !madeQuiet(s);
            const act = quietAhead([s.key], quiet);
            if (quiet && s.status === 'unread') settle('quieted')(act);
            else act.catch((e: unknown) => report.error(errorText(e)));
          },
        },
    loud: canBeLoud(s) ? loudItem([s], 'Loud', report) : undefined,
    // Kept on the Mac it runs on too, with that Mac's labels.
    labels: s.visitor ? undefined : labelsMenu([s], can.labels ?? [], report),
    relabel: s.visitor || !can.labels ? undefined : { labels: can.labels, run: (add, remove) => void labelAhead([s.key], add, remove).catch((e: unknown) => report.error(errorText(e))) },
    // Kept on the Mac it runs on too, for good: its agent can still read it and send to it.
    own: s.helper && !s.archived ? { label: 'Make it my own', run: () => void said(`Making ${s.title} your own…`, ownSessions([s.key]).then(() => `“${s.title}” is a session of your own now.`)) } : undefined,
    underBot: underBotMenu(lane, s, can.attachBot),
    makeBot: can.makeBot && canBecomeBot(lane, s) ? { label: 'Make it a bot…', run: can.makeBot } : undefined,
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
    // One an orchestrator keeps going itself is turned off instead (orchestrators.ts
    // `keptByOrchestrator`), and isn't archived by hand: either would only have its next look start
    // another. Its bot's is marked done as any bot's is.
    done: s.archived || (s.orchestrator && lane.device) ? undefined : ((keptByOrchestrator(s) && turnOff) || { label: 'Mark as done', run: done }),
    doneSays: doneTitle(s, reusable),
    doneAfter: doneAfterAction(s, report),
    mergeDone: merges ? { label: `Merge #${merges.number} and done…`, run: () => void askMerge(merges) } : undefined,
    archive: keptByOrchestrator(s) && !s.archived ? undefined : { label: s.archived ? 'Unarchive' : s.harness === 'codex' ? 'Archive in Codex' : 'Archive', run: () => (s.archived ? unarchive() : finishSession(s, can, true)) },
    delete: can.deleteSession && deletable(lane, s) ? { label: 'Delete…', run: () => can.deleteSession?.(s) } : undefined,
    copyId: copyItem('Copy session ID', s.id, 'session ID', report) as MenuAction,
    copyResume: copyItem('Copy resume command', s.resumeCommand, 'resume command', report),
    look: orchestrating.look,
    fresh: orchestrating.fresh ?? botFresh,
    turnOff: keptByOrchestrator(s) ? undefined : orchestrating.turnOff,
    ...botViews(lane, s, can),
    archiveBot: s.bot?.current && !s.archived && !s.visitor && can.archiveBot ? { label: 'Archive bot…', run: () => can.archiveBot?.(s.bot!.id) } : undefined,
    editBot: s.bot && !s.visitor && can.editBot ? { label: 'Edit bot…', run: () => can.editBot?.(s.bot!.id) } : undefined,
    deleteBot: s.bot?.current && !s.visitor && can.deleteBot ? { label: 'Delete bot…', run: () => can.deleteBot?.(s.bot!.id) } : undefined,
  };
}

/** Arms or disarms marking `s` done once its current turn finishes without follow-up work:
 *  offered while it's working (or waiting on mid-turn prompts/background work/queued follow-ups)
 *  or already armed, never for archived sessions, bots, or orchestrators. */
function doneAfterAction(s: Session, report: Report): MenuAction | undefined {
  if (s.archived || s.visitor || s.bot?.current || s.orchestrator) return undefined;
  const busy = s.status === 'working' || waitsOnYou(s) || !!s.background || !!s.running || (s.agents?.length ?? 0) > 0 || !!s.waitingHelpers || (s.queued?.length ?? 0) > 0 || s.queuedAt != null;
  if (!s.doneAfter && !busy) return undefined;
  return {
    label: s.doneAfter ? 'Cancel done after turn' : 'Done after this turn',
    checked: !!s.doneAfter,
    run: () =>
      void setSessionDoneAfter(s.key, !s.doneAfter).then(
        (words) => words && report.info(words),
        (e: unknown) => report.error(errorText(e)),
      ),
  };
}

/** Show the session (or the conversation again) and Earlier sessions, for a bot's session now,
 *  whose panel shows its bot's conversation (botConversation.ts). */
function botViews(lane: Lane, s: Session, can: SessionCan): { showSession?: MenuAction; earlierSessions?: MenuGroup } {
  const sessions = s.bot?.current && !s.visitor && !lane.device ? can.botSessions?.(s.bot.id) : undefined;
  if (!sessions) return {};
  const showSession = botViewOf(s.key).session ? { label: 'Show the conversation', run: () => showBotConversation(s.key) } : { label: 'Show the session', run: () => showBotSession(s.key) };
  const now = Date.now();
  const past = sessions.past.slice(0, 12).map((p) => ({ label: `Session ${p.n} · ended ${agoPhrase(p.to, now)}`, run: () => sessions.show(p.key) }));
  return { showSession, earlierSessions: past.length > 0 ? { label: 'Earlier sessions', items: past } : undefined };
}

/** Sessions moved from this window, by key, from the click on, unless the move fails or the
 *  session goes on as itself: one moved out goes on as its copy, and a second move would make a
 *  second copy beside it (start.rs `move_to`). Each window's own. */
const movedHere = new Set<string>();

/** Where Carry on resumes a session, as its box would with no place picked (start.ts
 *  `resumeChoice`): where its account's sessions last went on from here, else in Codealong when
 *  offered, else a terminal, else the first place there is. */
export function carryOnIn(places: StartAccount['places'], last: StartPlace | undefined): StartAccount['places'][number] {
  return places.find((p) => p.place === last) ?? places.find((p) => p.place === 'codealong') ?? places.find((p) => p.place === 'terminal') ?? places[0];
}

type CarryOn = { place: StartPlace; remember: boolean };

/** Where Carry on resumes `s`, for a session whose turn was cut off and that isn't running:
 *  a Codealong-hosted session continues in Codealong on the host device without changing where
 *  the account's unhosted sessions resume; one of this Mac's others goes on where `goesOnIn`
 *  resumes it. Both call `resumeSession` with no prompt so the host claims the cut and sends
 *  `start::CARRY_ON` once. Undefined for any other. */
function carriesOn(s: Session): CarryOn | undefined {
  if (s.cutOff == null || s.status === 'working' || s.live || s.movedTo || s.hostApp) return undefined;
  if (s.hosted) return { place: 'codealong', remember: false };
  const to = goesOnIn(s);
  return to ? { place: to.place, remember: true } : undefined;
}

/** Where `s`, one of this Mac's that isn't running, goes on when it's resumed on something: one of
 *  its harness's app there, the rest where its box would resume it. Undefined for any other, which
 *  a send reaches where it is. */
function goesOnIn(s: Session): StartAccount['places'][number] | undefined {
  if (shortOf(s.key) || s.live || s.hosted || s.hostApp) return undefined;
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
  // An orchestrator's own (orchestrators.ts), and a bot's: first, since they're what its session is
  // for. For a session an orchestrator keeps going itself, Turn off is in Mark as done's place,
  // with its key.
  ['look', 'showSession', 'earlierSessions', 'fresh', 'turnOff', 'archiveBot', 'editBot', 'deleteBot'],
  ['open', 'resume', 'runIn', 'folder', 'ownTerminal', 'pr', 'chrome', 'reveal', 'window', 'reply', 'newSession', 'fork', 'move', 'moveFolder'],
  ['todos', 'boards', 'labels', 'related'],
  ['stop', 'call', 'write', 'listen', 'rename', 'seen', 'unread', 'pin', 'desktop', 'raise', 'urgent', 'snooze', 'quiet', 'loud', 'own', 'underBot', 'makeBot', 'close', 'done', 'mergeDone', 'doneAfter', 'archive', 'selectFinished'],
  ['copyId', 'copyResume'],
  ['delete'],
] as const;

/** Who a call to a session, or to the bot whose stand-in it is, is asked for by, where it can be
 *  called: one that isn't a teammate's, some session's helper, moved away, or a bot's archived
 *  session, while voice is turned on. Any other archived session is unarchived as the call starts.
 *  One on another of your Macs is called through that Mac, which says so when it can't be. */
export function callee(s: Pick<Session, 'key' | 'archived' | 'visitor' | 'helper' | 'movedTo' | 'bot'>): string | null {
  if (!voiceNow().on || s.visitor || s.helper || s.movedTo || (s.archived && s.bot)) return null;
  return isStandIn(s) ? botAddress(s.key.slice(BOT_PREFIX.length)) : s.key;
}

/** Calls a session, or the bot whose stand-in it is, in the call window. */
export function callItem(s: Parameters<typeof callee>[0], report: Pick<Report, 'error'>): MenuAction | undefined {
  const who = callee(s);
  if (!who) return undefined;
  return { label: 'Talk', run: () => void openCall(who).catch((e: unknown) => report.error(errorText(e))) };
}

/** A session's Listen…, or Stop listening while it hears: for one that isn't a teammate's, some
 *  session's helper, moved away, or a bot's archived session, while voice is turned on
 *  (listening.ts, from the board). Any other archived session is unarchived as it starts
 *  listening. One on another of your Macs listens with this Mac's ear, where you are (the
 *  engine's farear.rs): the board here lists its listening under its key too, so it shows as
 *  hearing, and Stop listening stops this Mac hearing at once. */
function listenItem(lane: Lane, s: Session, report: Report): MenuAction | undefined {
  const voice = voiceNow();
  if (voice.listenings[s.key]) return { label: 'Stop listening', run: () => void stopListening(s.key).catch((e: unknown) => report.error(errorText(e))) };
  if (!canHear(s)) return undefined;
  return { label: 'Listen…', run: () => askToListen({ key: s.key, title: s.title, laneId: lane.id }) };
}

/** Whether a session can be asked to hear you or a meeting. */
const canHear = (s: Session) => voiceNow().on && !s.visitor && !s.helper && !s.movedTo && !(s.archived && s.bot);

/** Talk whose replies stay in writing: a listening of what you say, turned into text on this Mac
 *  (listening.ts `ROLES`' talk). While the session hears, its menu has Stop listening alone. */
function talkInWritingItem(lane: Lane, s: Session): MenuAction | undefined {
  if (!canHear(s) || voiceNow().listenings[s.key]) return undefined;
  return { label: 'Talk, written replies…', run: () => askToListen({ key: s.key, title: s.title, laneId: lane.id, talk: true }) };
}

/** A session's menu, as every window has it. */
export function sessionMenu(lane: Lane, s: Session, can: SessionCan, from?: 'message'): MenuSpec {
  if (lane.teammate) return teammateMenu(lane.teammate.name, s, can);
  const extras = {
    heading: can.heading ? [{ label: `${s.title} · ${lane.callsign}`, enabled: false, run: () => {} }] : [],
    todos: can.todos ?? [],
    boards: s.visitor ? [] : (can.boards ?? []),
    related: s.visitor ? [] : (can.related ?? []),
    selectFinished: s.visitor || !can.selectFinished ? [] : [can.selectFinished],
  };
  const actions = sessionActions(lane, s, can);
  // A card appends the session menu below the message's own fork point.
  if (from === 'message') delete actions.fork;
  return laidOut(SESSION_MENU, actions, extras, can.keys);
}

/** A teammate's session's menu: whose it is, and its title to copy. What's said about it goes in
 *  its panel's box, for the team. */
function teammateMenu(name: string, s: Session, can: SessionCan): MenuSpec {
  return [{ label: `${name}’s, shared with the team`, enabled: false, run: () => {} }, 'separator', copyItem('Copy title', s.title, 'title', can.report) as MenuAction];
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

/** That the work of `list` is urgent, which picking it clears: whether it is is its agent's to say. */
function urgentItem(list: Session[], label: string, report: Report): MenuAction {
  return {
    label,
    checked: true,
    run: () =>
      void urgentAhead(
        list.map((s) => s.key),
        false,
      ).catch((e: unknown) => report.error(errorText(e))),
  };
}

/** Whether `list` is Loud, checked while all of it is: picked, they're all made so, or none is. */
function loudItem(list: Session[], label: string, report: Report): MenuAction {
  const all = list.every((s) => s.loud);
  const mark = list.filter((s) => !s.loud !== all).map((s) => s.key);
  return { label, checked: all, run: () => void loudAhead(mark, !all).catch((e: unknown) => report.error(errorText(e))) };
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
  /** Checked, for those of them whose work is urgent, which it clears. */
  urgent?: MenuAction;
  snooze?: MenuGroup;
  /** Checked while every one of them is quiet, which it makes heard again; else it quiets them. */
  quiet?: MenuAction;
  /** Checked while every one of them is Loud, which it takes off them; else it makes them so. */
  loud?: MenuAction;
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
  const [stop, seen, unread, raise, urgent, snooze, quiet, loud, close, doneOrOff] = (['stop', 'seen', 'unread', 'raise', 'urgent', 'snooze', 'quiet', 'loud', 'close', 'done'] as const).map(those);
  // An orchestrator's session it keeps going itself, picked with others, is turned off from its
  // own menu alone, never marked done with them.
  const done = doneOrOff.filter((s) => !keptByOrchestrator(s));
  const allQuiet = quiet.length > 0 && quiet.every(madeQuiet);
  const allRaised = raise.length > 0 && raise.every(outOfLine);
  const carryOn = all.flatMap((s) => {
    const how = carriesOn(s);
    return how ? [{ s, how }] : [];
  });
  const toArchive = all.filter((s) => !s.archived && !keptByOrchestrator(s));
  // Archive ends them as Mark as done does (`finishAll`); this takes them out of the archive.
  const unarchive = (keys: string[]) => (can.archive ? can.archive(keys, false) : void Promise.all(keys.map((k) => archiveAhead(k, false))).catch((e: unknown) => report.error(errorText(e))));
  const say = (said: { words: string; wrong: boolean }) => said.words && (said.wrong ? report.error(said.words) : report.info(said.words));
  // Mark as done and Archive end them alike, as they end one (menus/done.ts `finishSession`): work
  // under way, stuck or not, holds those it's in, which stay picked, the rest go, and the same
  // again soon after ends the work too.
  const finishAll = (list: Session[], cleanUp: boolean) => {
    const now = Date.now();
    const going = list.map((s) => ({ s, stop: held(s.key, cleanUp, now) }));
    const { kept, still } = heldByWork(going.filter((g) => !g.stop).map((g) => g.s));
    for (const s of kept) hold(s.key, cleanUp, now);
    const asked = going.filter((g) => !kept.includes(g.s));
    if (asked.length === 0) return report.info(`${still} ${again(kept.length, cleanUp)}`);
    askingOfHelpers(asked.map((g) => g.s), can.doneHelpers, (endHelpers) => finishThese(asked, kept.length, still, endHelpers, cleanUp));
  };
  const finishThese = (asked: { s: Session; stop: boolean }[], kept: number, still: string, endHelpers: HelpersChosen, cleanUp: boolean) => {
    can.left?.(cleanUp ? 'archived' : 'done', asked.map((g) => g.s.key));
    // They all show as done at once, and the engine ends them one after another.
    let before: Promise<unknown> | undefined;
    const answers = asked.map(({ s, stop }) => {
      const answer = doneAhead(s.key, stop, before, endHelpers, cleanUp);
      before = answer;
      return answer.then(
        (ok) => ({ s, ok }),
        (e: unknown) => ({ s, ok: undefined, error: errorText(e) }),
      );
    });
    void busy(`${cleanUp ? 'Archiving' : 'Wrapping up'} ${count(asked.length, 'session')}…`, Promise.all(answers)).then((out) => {
      const finished = out.filter((o) => o.ok?.done);
      const heldBack = out.filter((o) => o.ok && !o.ok.done);
      for (const o of heldBack) hold(o.s.key, cleanUp, Date.now());
      const waits = kept + heldBack.length;
      const words = [
        finished.length > 0 ? `${cleanUp ? 'Archived' : 'Done with'} ${count(finished.length, 'session')}.` : '',
        ...finished.filter((o) => o.ok?.noted).map((o) => o.ok?.message ?? ''),
        still,
        ...heldBack.map((o) => o.ok?.message ?? ''),
        waits > 0 ? again(waits, cleanUp) : '',
      ];
      const said = howItWent(words.filter(Boolean).join(' '), cleanUp ? 'archive' : 'end', out);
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
          resumeSession(s.key, { place: carryOn[i].how.place, model: null, effort: null }).then((sent) => {
            if (carryOn[i].how.remember) rememberResumed(s.account, carryOn[i].how.place);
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
            const pairs = picked.filter((p) => !p.session.archived && !keptByOrchestrator(p.session) && !isStandIn(p.session));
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
              const keys = keysOf(allRaised ? raise : raise.filter((s) => !outOfLine(s))).reverse();
              void keys.reduce((done, key) => done.then(() => raiseAhead([key], !allRaised)), Promise.resolve()).catch((e: unknown) => report.error(errorText(e)));
            },
          }
        : undefined,
    urgent: urgent.length > 0 ? urgentItem(urgent, `Urgent for ${count(urgent.length, 'session')}`, report) : undefined,
    quiet:
      quiet.length > 0
        ? {
            label: `Quiet ${count(quiet.length, 'session')}`,
            checked: allQuiet,
            run: () => {
              const leaving = allQuiet ? [] : quiet.filter((s) => !madeQuiet(s) && s.status === 'unread');
              if (leaving.length > 0) can.left?.('quieted', keysOf(leaving));
              quietAhead(keysOf(quiet), !allQuiet).catch((e: unknown) => report.error(errorText(e)));
            },
          }
        : undefined,
    loud: loud.length > 0 ? loudItem(loud, `Loud for ${count(loud.length, 'session')}`, report) : undefined,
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
    done: done.length > 0 ? { label: `Mark ${count(done.length, 'session')} as done`, run: () => finishAll(done, false) } : undefined,
    // Any not archived yet are archived, ended as Mark as done ends them; when all are, they come
    // out of it.
    archive:
      toArchive.length > 0
        ? { label: `Archive ${count(toArchive.length, 'session')}`, run: () => finishAll(toArchive, true) }
        : all.length > 0
          ? { label: `Unarchive ${count(all.length, 'session')}`, run: () => unarchive(keysOf(all)) }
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
  ['stop', 'seen', 'unread', 'pin', 'raise', 'urgent', 'snooze', 'quiet', 'loud', 'close', 'done', 'archive'],
  ['copyId'],
] as const;

/** The menu of several sessions picked together. */
export function sessionsMenu(picked: { lane: Lane; session: Session }[], can: SessionsCan): MenuSpec {
  return laidOut(SESSIONS_MENU, sessionsActions(picked, can), { boards: can.boards ?? [] }, can.keys);
}
