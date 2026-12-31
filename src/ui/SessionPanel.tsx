// A session with its conversation, wherever it's shown: where it stands and how to open it at the
// top (SessionHeader.tsx), its whole conversation in the middle (SessionThread.tsx), and at the
// bottom a box that sends it a message where it runs, or what it waits on you to allow
// (SessionReply.tsx). The main window shows it as a panel, on the canvas and in Sessions; the
// floating bar's peek, a session kept on the desktop and the waiting window show it as a
// card of their own (SessionCard.tsx, which wires it the same for all three), for the pill under
// the pointer, the session kept and the one picked there, and a right-click anywhere on the card
// but the box gives the session's menu, under a message's Copy message where it's on one. In a
// panel the header gives it (SessionHeader.tsx): the conversation under it keeps a right-click for
// what's in it.
//
// Answered in turn, it works through what waits on you: ⌘⏎ in the box sends (or allows the call
// the session waits on) and goes on to the next, the check (⌘E) marks a finished turn seen and
// goes on, and ⌘] skips to it. What's commonly done to it is in its head, beside its name
// (`QueueStrip`, PanelHead.tsx), alike in the main window's panel, the notch and the waiting
// window: mark seen, mark done, snooze, archive, back and next (`Hotkeys`), with Merge and done…
// for a PR's primary session once the PR is ready to merge. Beside its name it says how the last one
// went; what the box has to say is said in the box's own foot, beside where you write
// (SessionReply.tsx `BoxSays`). A card with no keys of its own (the peek, a kept session) has its
// name in its header, and a line over it only while there's something to say (`NoticeStrip`).
// The keys the head says are read from where they're kept: a session's own from
// menus.ts `CHORDS` and snooze.ts `SNOOZE_CHORDS`, the ones for getting about from queue.ts
// `QUEUE_CHORDS`. In Sessions, ⇧⌘F
// expands it to the whole window, so the list is out of the way while you do. Rename in a pill's
// or a row's menu shows it with its name ready to change.
//
// A teammate's session (`Lane::teammate`, teammates.ts) shows the same, read only: what nothing
// here can act on is left out (its terminals, runs, what blocks it), and in its box's place is
// one that writes a comment for the team (TeammateSession.tsx). Comments show in the conversation,
// for one of yours the team reads too.
//
// The main window's panel pops the session out into a window of its own (its header's button, or
// Open in its own window in its menu): the window the peek's Keep makes (kept.rs). The panel
// stays as it was, showing the conversation, box and drawer in both places; its header button and
// menu offer Show its window while one is open.

import { useMemo, useState, type ComponentProps, type ReactNode } from 'react';
import type { AccountLimit } from '../accountLimit';
import { runCommand } from '../api';
import { awayActs, awayOf, type Away } from '../away';
import type { MenuGroup, MenuSpec } from '../contextMenu';
import { replyUnavailable, shortOf } from '../devices';
import { useKeptSessions } from '../kept';
import { asideable, seenable, waitsOnYou } from '../lanes';
import { CHORDS, chordSigns, doneLabel, type SessionActions } from '../menus';
import { AWAY_CHORD, QUEUE_CHORDS, queueAdvance, type QueueAction } from '../queue';
import { AUTO_SNOOZE_CHORD, autoSnoozeIn, SNOOZE_CHORDS } from '../snooze';
import type { Sent, Session, TerminalGlance } from '../types';
import type { Report } from '../report';
import type { WaitingRun } from '../schedules';
import { WaitingRuns } from './WaitingRuns';
import { openBotDialog } from '../botDialog';
import { TerminalDrawer } from './terminal/TerminalDrawer';
import { FileTerminalSession } from './fileActions';
import { SessionFilesHost } from './filePreview/SessionFiles';
import { besideOf, homeTerminalOf, idleRunnerOf, refreshTheirs, setDrawer, theirsRuns, useSessionTerminals, useSessionView } from '../terminals';
import { useSideAnswering } from '../side';
import { SessionTerminal, SessionViewSwitch, showView } from './terminal/SessionTerminal';
import { useBotPanel } from './BotConversation';
import { BotAskOver } from './BotAsk';
import { cardZoom } from '../zoom';
import { useMessageFork } from './EditFrom';
import { MoveDialog } from './MoveAccount';
import { Button, cx, DialogHostContext, OneLine, Rich, useDialogPlace, type PanelBackTo } from './primitives';
import { RepoHere, useRepoOf } from './RepoRefs';
import { RunContext, runFolder, type RunPlace } from './RunButton';
import { SessionBlocker } from './SessionBlocker';
import { SessionHeader, SessionMark, SessionName, underName, type SessionHeaderProps } from './SessionHeader';
import { Reply } from './SessionReply';
import { SessionThread } from './SessionThread';
import { useSessionTalk } from './TeammateSession';
import type { StripAction } from './Hotkey';
import { MovedNote, useMovedCopy } from './MovedNote';
import { PanelHead, type PanelHeadOf } from './PanelHead';
import { SnoozeSuggestion } from './SnoozeSuggestion';
import { LiveStrip } from './Listening';
import { useListening } from '../listening';
import type { FindAsk } from './ThreadFind';

/** Working through what waits on you: the next after this one. */
export interface Queue {
  /** The next one, by its title: a row's session, or a pill on the bar. */
  next: Pick<Session, 'title'> | null;
  /** How many wait on you after this one, the next among them, but the todos ready to start. */
  left?: number;
  /** The todos ready to start after those (queue.ts `WAITS`' last): there to pick up, not
   *  waiting on you. */
  ready?: number;
  onNext: () => void;
  /** False when the session shown isn't itself one of those waiting (it runs, say): the strip
   *  still goes on to them, but sending doesn't go on. */
  waiting?: boolean;
  /** What the main window's view has run out of, where Next goes on to another view's (`next`
   *  is then what waits there): `Nothing else waits in PRs`. */
  elsewhere?: string;
}

/** The head with what's commonly done to a session, each with its key, where the window is worked
 *  from the keyboard. What it adds to the session's own actions is the window's. */
export interface Hotkeys {
  /** Back to the session looked at before (⌃-), where the head is the way there: null with
   *  nowhere to go back to. */
  onBack?: (() => void) | null;
  /** Puts the session away (esc), where it can be. */
  onClose?: () => void;
  /** False where the head has no Next (⌘]). */
  next?: boolean;
  /** Why Next does nothing where what's shown has nothing to go through (a schedule, the
   *  canvas): it stays in its place, dimmed, saying so. */
  nowhere?: string;
  /** The window's keys for a session act on another than the one shown (the main window's list
   *  has none selected on the canvas): the session's buttons don't say them. */
  noKeys?: boolean;
  /** False where what Next goes through isn't the session's own queue (Kanban's todos): Next goes
   *  on through it, and ⌘E, marking seen, doesn't. */
  ownQueue?: boolean;
  /** The head is its window's title bar (the waiting window has no other): it drags the window,
   *  and leaves room at its start for the window's buttons. */
  titleBar?: boolean;
}
/** How the one before went: sent, or why it didn't go. */
export type Notice = { text: string; error: boolean };

export interface SessionPanelProps extends Omit<SessionHeaderProps, 'named' | 'compact' | 'accountBelow' | 'inMain' | 'onPopOut' | 'poppedOut'> {
  /** Active account-level usage limit that a new turn on this session would hit, when this
   *  session's own last turn didn't stop at a limit (accountLimit.ts `accountLimitFor`). */
  accountLimit?: AccountLimit | null;
  /** What waits for its turn to end (schedules.ts `waitingRunsFor`), under its conversation with
   *  Send now and Drop (WaitingRuns.tsx), where the window reports what came of them. */
  waiting?: readonly WaitingRun[];
  /** The bot still takes answers, but the session taking over its conversation hasn't arrived. */
  reconnecting?: boolean;
  report?: Report;
  /** A panel in the main window, or a card of its own (the bar's peek, the waiting
   *  window), where a right-click anywhere but the box gives the session's menu. */
  variant?: 'panel' | 'card';
  /** A card draws at the zoom, in percent, in the windows that float (zoom.ts `cardZoom`); the
   *  main window zooms its whole page instead. */
  zoom?: number;
  /** Working through what waits on you: what's left after this one, and how the one before went. */
  queue?: Queue;
  notice?: Notice | null;
  /** Its head is always there, with what's commonly done to the session and the keys for it. */
  hotkeys?: Hotkeys;
  /** Puts the cursor in the box. */
  autoFocus?: boolean;
  /** ⌘⏎ allows what it waits on (the waiting window and the notch, which are used from the keyboard). */
  keys?: boolean;
  /** Dedicated triage queue (Queue page, Waiting window, Notch): plain-clicking discrete prompt
   *  buttons advances automatically; elsewhere plain click stays and ⌘-click advances. */
  autoAdvance?: boolean;
  /** As a message goes on its way; `onSent` once it went, `onFailed` if it didn't and the box
   *  isn't showing to say so (SessionReply.tsx). */
  onSending?: () => void;
  onSent?: (sent: Sent) => void;
  onFailed?: (why: string) => void;
  onAnswered?: (said: string) => void;
  /** Sent or allowed with ⌘⏎: on to the next, with what was done. */
  onDone?: (done: string) => void;
  /** Once the conversation's first page is laid out. */
  onLoaded?: () => void;
  /** Shows the menu a right-click on a message in the conversation asks for (Copy message), the
   *  window's way: a card puts the session's own under it, as a right-click anywhere else on it
   *  gives the session's menu. */
  onThreadMenu?: (items: MenuSpec) => void;
  /** What the conversation's find bar opens on: the words a search found it by in what was said. */
  find?: FindAsk | null;
  /** A dialog the window holds for the session (Merge and done…, SessionCard.tsx), drawn with
   *  the panel, at a card's zoom, as Move's is. */
  dialog?: ReactNode;
  /** Its terminals of Codealong's own (`Board.terminals`), in a drawer under the box, for a
   *  session on this Mac: in the main window's panel and in a card (SessionCard.tsx), so a
   *  command run from either shows there. The terminal it runs in is the panel's alone. A session
   *  on another Mac has its drawer of the terminals there, read from it (`useSessionTerminals`). */
  terminals?: TerminalGlance[];
}

/** What's read out as what waits changes: how many wait on you after the session shown, and which
 *  goes next, where Next (⌘]) goes. */
export function queueWords(queue: Queue | undefined): string {
  if (!queue?.next) return '';
  if (queue.elsewhere) return `${queue.elsewhere} · next: ${queue.next.title}`;
  const ready = queue.ready ? `${queue.ready} ready ${queue.ready === 1 ? 'todo' : 'todos'}` : '';
  if (queue.left) return [`${queue.left} ${queue.waiting === false ? '' : 'more '}waiting · next: ${queue.next.title}`, ready && `then ${ready}`].filter(Boolean).join(' · ');
  return ready && `${ready} · next: ${queue.next.title}`;
}

/** A Snooze menu's times with the chord for each, as a tooltip says them: `⌃⌘1 for 15 minutes`. */
export function snoozeKeys(snooze: MenuGroup): string {
  return snooze.items
    .flatMap((it) => (it !== 'separator' && !('items' in it) && it.accelerator ? [`${chordSigns(it.accelerator)} ${it.label[0].toLowerCase()}${it.label.slice(1)}`] : []))
    .join(', ');
}

/** The snooze chords as one range, for the button that opens their menu: ⌃⌘1–7. */
export function snoozeRange(): string {
  const last = SNOOZE_CHORDS[SNOOZE_CHORDS.length - 1] ?? '';
  return `${chordSigns(SNOOZE_CHORDS[0] ?? '')}–${last.slice(-1)}`;
}

/** A queue action's keys as signs: the one its button says, and any others, for its tooltip. */
export function queueSigns(action: QueueAction): string[] {
  return QUEUE_CHORDS[action].map(chordSigns);
}

interface QueueStripProps {
  queue?: Queue;
  notice?: Notice | null;
  hotkeys?: Hotkeys;
  session?: Session;
  actions?: SessionActions;
  onSeen?: () => void;
  /** What's commonly done to the thing shown, where it isn't a session (a PR waiting on your
   *  review, PrCard.tsx): in place of the session's five. */
  buttons?: StripAction[];
  /** What the thing shown is, for the buttons' name: `this PR`. */
  of?: string;
  /** Shown in place of another panel or card (a PR from a session's chip): the way back to it, at
   *  the head's start. */
  back?: PanelBackTo;
  /** What it says under the title: when a schedule runs next. */
  say?: string;
  /** Why nothing reaches the session's device, which keeps what's done to it: its buttons keep
   *  their places and say so, and Next goes on as ever. */
  away?: Away | null;
  /** What it shows, its title first, with these actions beside it. */
  head: PanelHeadOf;
}

/** The head's Done button: plain `Done ⇧⌘E` when idle, or a split `Done ⇧⌘E ▾` (showing
 *  `Done · after ⇧⌘E ▾` while armed) when a turn is running so `⇧⌘E` keeps its exact behavior
 *  while the caret arms/cancels Done after this turn. */
function doneStripAction(session: Session | undefined, actions: SessionActions | undefined, doneGoes: boolean): StripAction {
  const done = actions?.done;
  const doneAfter = actions?.doneAfter;
  const label = session ? doneLabel(session) : 'Done';
  const title = (done && actions?.doneSays) || (doneGoes ? `It’s archived already: ${chordSigns(CHORDS.done ?? '')} goes on to the next` : 'It’s archived already');
  if (!done || !doneAfter) {
    return { label, chord: CHORDS.done, title, run: done && (() => done.run()) };
  }
  return {
    label,
    hint: session?.doneAfter ? 'after' : undefined,
    chord: CHORDS.done,
    title,
    menuTitle: session?.doneAfter ? 'Armed to mark done once this turn finishes cleanly — click to cancel' : 'Mark done once this turn finishes without follow-up',
    run: () => done.run(),
    menu: [doneAfter, { label: 'Mark as done now', accelerator: CHORDS.done, run: () => done.run() }],
  };
}

/** One of the head's buttons while nothing can be done to the session: off, saying why. */
function awayAction(action: StripAction, away: Away): StripAction {
  return { ...action, hint: undefined, run: undefined, menu: undefined, title: awayActs(away) };
}

/** What's commonly done to a session, each with its key, as its head has it. */
function sessionButtons(session: Session | undefined, actions: SessionActions | undefined, { onSeen, answering, queue, hotkeys }: { onSeen: (() => void) | undefined; answering: boolean; queue: Queue | undefined; hotkeys: Hotkeys | undefined }): StripAction[] {
  // One that needs you for something else, while its side conversation answers, is set aside
  // until that's done by the same key (board.rs `apply_aside`).
  const aside = session && answering && asideable(session) ? (onSeen ?? actions?.aside?.run) : undefined;
  const seen = session && seenable(session) ? (onSeen ?? actions?.seen?.run) : aside;
  const snooze = actions?.snooze;
  const autoSnoozeAction = autoSnoozeIn(snooze);
  const autoSnoozeInfo = actions?.autoSnooze;
  const archive = actions?.archive;
  const mergeDone = actions?.mergeDone;
  const sign = (name: keyof typeof CHORDS) => chordSigns(CHORDS[name] ?? '');
  // Seen goes on to the next only through the session's own queue.
  const seenGoes = !!queue?.next && hotkeys?.ownQueue !== false;
  const doneGoes = !!session?.archived && !!archive && !hotkeys?.noKeys && seenGoes && !queue?.elsewhere;
  return [
    // Only where there's a PR to merge: first, so the rest stay where they are from one session to the next.
    ...(mergeDone ? [{ label: 'Merge and done', headIcon: 'merge', chord: CHORDS.mergeDone, title: `${mergeDone.label.replace('…', '')}${hotkeys?.noKeys ? '' : ` (${sign('mergeDone')})`}: it merges once you confirm, and then this session is marked done`, run: () => mergeDone.run() }] : []),
    {
      label: 'Seen',
      headIcon: 'eye',
      chord: CHORDS.seen,
      title: !seen
        ? seenGoes && queue?.waiting === false
          ? `Nothing to mark as seen here: ${hotkeys?.noKeys ? 'Next' : sign('seen')} goes on to the next`
          : 'Nothing to mark as seen here'
        : aside
          ? 'Set it aside until its side conversation answers: it needs you again then'
          : seenGoes && queue?.waiting !== false
            ? 'Mark as seen and go on to the next'
            : 'Mark as seen: it goes idle and leaves what waits on you',
      run: seen && (() => seen()),
    },
    { ...doneStripAction(session, actions, doneGoes), headIcon: 'circle-check' },
    {
      label: 'Snooze',
      headIcon: 'moon',
      hint: autoSnoozeInfo?.short,
      chord: AUTO_SNOOZE_CHORD,
      title:
        autoSnoozeAction && autoSnoozeInfo
          ? `Auto snooze: ${autoSnoozeInfo.label[0].toLowerCase()}${autoSnoozeInfo.label.slice(1)} (${autoSnoozeInfo.why}).${hotkeys?.noKeys ? '' : ` ${chordSigns(AUTO_SNOOZE_CHORD)}`}`
          : snooze
            ? `Snooze: it waits apart until its time comes.${hotkeys?.noKeys ? '' : ` ${snoozeKeys(snooze)}`}`
            : 'It can’t be snoozed',
      menuTitle: snooze ? `More snooze times.${hotkeys?.noKeys ? '' : ` ${snoozeKeys(snooze)}`}` : 'It can’t be snoozed',
      run: autoSnoozeAction ? () => autoSnoozeAction.run() : undefined,
      menu: snooze?.items,
    },
    { label: archive?.label === 'Unarchive' ? 'Unarchive' : 'Archive', headIcon: 'archive', chord: CHORDS.archive, title: archive?.label ?? 'Archive', run: archive && (() => archive.run()) },
  ];
}

/** Over a card with no keys of its own (the peek, a kept session): how the one before went, and the
 *  way on to the next, while there's either. */
export function NoticeStrip({ queue, notice }: { queue?: Queue; notice?: Notice | null }) {
  const next = queue?.next;
  if (!notice && !next) return null;
  return (
    <div className="ca-reply-queue">
      <OneLine className={cx('ca-reply-queue-note', notice?.error && 'is-error')} role="status" down text={notice?.text ?? ''} />
      {next && (
        <Button variant="ghost" size="sm" kbd={[...queueSigns('next')[0]]} title={`Next: ${next.title}`} onClick={queue.onNext}>
          Next
        </Button>
      )}
    </div>
  );
}

/** A head with no queue to go through. */
const HEAD_ALONE: Hotkeys = { next: false };

/** The head of a session, a PR, a todo or anything else shown, in the main window's panel, the notch
 *  and the waiting window alike (PanelHead.tsx): what it names (`head`), what's commonly done to it
 *  as buttons that say their keys, the ones its menu runs (menus.ts), how the one before went, and
 *  the way on to the next (⌘]); the keys for back, next and putting it away are the queue's
 *  (queue.ts). */
export function QueueStrip({ queue, notice, hotkeys = HEAD_ALONE, session, actions, onSeen, buttons: own, of = 'this session', back, say, head, away }: QueueStripProps) {
  const next = queue?.next;
  const [nextKey, nextToo] = queueSigns('next');
  const answering = useSideAnswering(session?.key);
  const listed: StripAction[] = own ?? sessionButtons(session, actions, { onSeen, answering, queue, hotkeys });
  // Where the window's keys aren't this session's, its buttons say none (`Hotkeys.noKeys`).
  const signed = hotkeys.noKeys && !own ? listed.map((action) => ({ ...action, chord: undefined, keys: undefined })) : listed;
  const nextTitle = next ? `Next that waits on you: ${next.title}. ${nextKey} goes on, as ${nextToo} does, and ${queueSigns('back')[0]} goes back` : (hotkeys.nowhere ?? 'Nothing else waits on you');
  const [backKey, forwardKey] = [queueSigns('historyBack')[0], queueSigns('historyForward')[0]];
  return (
    <PanelHead
      {...head}
      actions={away ? signed.map((action) => awayAction(action, away)) : signed}
      keepsPlace={!!away}
      of={of}
      back={back}
      // What's said of this one (a schedule's next run, counting down by the minute) is read where
      // it stands, not announced as it changes.
      under={head.under ?? (say && <OneLine className="ca-reply-queue-note" down text={say} />)}
      note={notice ?? undefined}
      waits={back ? undefined : queueWords(queue)}
      past={hotkeys.onBack === undefined ? undefined : { keys: backKey, title: `Back to what you looked at before (${backKey}); ${forwardKey} goes forward again`, run: hotkeys.onBack ?? undefined }}
      next={hotkeys.next === false ? undefined : { left: queue?.elsewhere ? undefined : queue?.left, keys: nextKey, title: nextTitle, run: next && queue ? () => queue.onNext() : undefined }}
      onClose={hotkeys.onClose}
      closeTitle={`Put it away (${chordSigns(AWAY_CHORD)})`}
      titleBar={hotkeys.titleBar}
    />
  );
}

/** What a session's head says it shows, and its menu. */
function sessionHead({ session, lane, bot, onBot, now, renaming, onRename, actions, onMenu }: SessionHeaderProps, away: boolean): PanelHeadOf {
  return {
    mark: <SessionMark session={session} lane={lane} bot={bot} onBot={onBot} now={now} away={away} />,
    name: <SessionName session={session} renaming={renaming} onRename={onRename} actions={actions} />,
    under: underName({ session, bot, now, renaming }),
    onMenu,
    menuTitle: 'Snooze, archive, pin, rename, fork, copy and more',
  };
}

/** Nowhere to run: a teammate's session runs on their computer. */
const RUNS_NOWHERE = { localFolder: null, folder: null, runsOwn: false, runFolderNow: null, reusing: false, remoteMachine: undefined };

/** Where a session's shell blocks and `!` commands run: locally in its worktree folder, or on
 *  another Mac that accepts remote runs (`DeviceView.runs`); nowhere for a teammate's. */
function runTargetFor(
  s: Session,
  lane: Pick<SessionPanelProps['lane'], 'path' | 'teammate'>,
  device: SessionPanelProps['device'],
  apps: SessionPanelProps['apps'],
  shownTerminals: TerminalGlance[] | undefined,
  localTerminals: TerminalGlance[] | undefined,
): { localFolder: string | null; folder: string | null; runsOwn: boolean; runFolderNow: string | null; reusing: boolean; remoteMachine: string | undefined } {
  if (lane.teammate) return RUNS_NOWHERE;
  const remote = !!shortOf(s.key);
  const localFolder = remote ? null : runFolder(lane, s);
  const remoteRuns = theirsRuns(s.key, device);
  const folder = localFolder ?? (remoteRuns ? runFolder(lane, s) : null);
  const runsOwn = !remote && apps.runIn !== 'terminal';
  const idleRunner = remote ? idleRunnerOf(shownTerminals) : runsOwn ? idleRunnerOf(localTerminals) : null;
  const runFolderNow = folder === null ? null : (idleRunner?.folder || folder);
  return { localFolder, folder, runsOwn, runFolderNow, reusing: !!idleRunner, remoteMachine: remoteRuns ? device?.name : undefined };
}

/** What stands in a session's reply box's place: a teammate's box for comments, or why the device
 *  it's on takes no messages from here; none where the box can send, or will once the device is
 *  back (`away`), which keeps what you write till then (AwayBox.tsx). */
function boxInstead(device: SessionPanelProps['device'], away: Away | null, comments: ReactNode): ReactNode {
  if (comments) return comments;
  const unavailable = away ? null : replyUnavailable(device, false);
  return unavailable ? (
    <p className="ca-sessinsp-remote" role="status">
      {unavailable}
    </p>
  ) : null;
}

/** Whether what a bot asks you is answered from its session's panel here: not once the session goes
 *  on as its copy, nor on a device that can't be reached or takes no answers from this one. */
function answersHere(copy: unknown, device: SessionPanelProps['device'], away: Away | null): boolean {
  return !copy && !away && (!device || !!device.delegation);
}

/** A `RunPlace` retargeted to the moved copy whose approval card `Reply` shows, so commands run
 *  from it go to the copy in its own folder rather than the archived source session. */
function runPlaceForCopy(run: RunPlace | undefined, copy: ReturnType<typeof useMovedCopy>, remote: boolean): RunPlace | undefined {
  if (!copy || !run) return run;
  const copyFolder = runFolder(copy.lane, copy.session);
  return {
    ...run,
    folder: copyFolder,
    freshFolder: copyFolder,
    reusing: false,
    run: (command, at, block, fresh = false) =>
      runCommand(copy.session.key, at, command, block, fresh).then((said) => {
        if (remote) refreshTheirs(copy.session.key);
        return said;
      }),
  };
}

/** The line over the box: where a session that moved goes on, else a time to put it off till. */
function OverBox({ session, copy, now, snooze, onShow }: { session: Session; copy: ReturnType<typeof useMovedCopy>; now: number; snooze: ComponentProps<typeof SnoozeSuggestion>['snooze']; onShow: ComponentProps<typeof MovedNote>['onShow'] }) {
  if (copy) return <MovedNote to={copy} onShow={onShow} />;
  return <SnoozeSuggestion session={session} snooze={snooze} now={now} />;
}

export function SessionPanel({ variant = 'panel', zoom, queue, notice, hotkeys, autoFocus, autoAdvance, keys, onSending, onSent, onFailed, onAnswered, onDone, onLoaded, onThreadMenu, find, dialog, terminals, accountLimit, waiting, reconnecting, report, ...header }: SessionPanelProps) {
  const { lane, session: s, apps, now, onOpen, onMenu, device, renaming } = header;
  const listening = useListening(s.key);
  // A dialog opened from inside the card, from a PR's card over its conversation, say, covers it.
  const [placeDialogs, dialogHost] = useDialogPlace();
  const terminal = apps.terminal;
  const openIt = () => onOpen(s.openTarget);
  // Answering or sending with ⌘ moves the queue on only while this session itself waits on you.
  const advance = queueAdvance(queue, onDone, !!autoAdvance, reconnecting);
  const key = s.key;
  // The terminals its drawer lists: this Mac's, or another Mac's, read from it while shown.
  const shownTerminals = useSessionTerminals(key, terminals, device);
  const { localFolder, folder, runsOwn, runFolderNow, reusing, remoteMachine } = runTargetFor(s, lane, device, apps, shownTerminals, terminals);
  // What the team says about it, and for a teammate's, the box that comments.
  const talk = useSessionTalk(s, lane, now);
  // The box goes under the conversation unless something stands in its place.
  const away = awayOf(device);
  const instead = boxInstead(device, away, talk.box);
  const replies = !instead;
  // Where the drawer opens a new one: the session's folder here; there, the folder it works in.
  const drawerFolder = localFolder ?? (shownTerminals ? '' : null);
  const run = useMemo(
    () =>
      reconnecting || folder === null || runFolderNow === null
        ? undefined
        : {
            folder: runFolderNow,
            freshFolder: folder,
            own: runsOwn,
            reusing,
            machine: remoteMachine,
            terminal,
            run: (command: string, at: string, block: boolean, fresh = false) =>
              runCommand(key, at, command, block, fresh).then((said) => {
                if (remoteMachine !== undefined) refreshTheirs(key);
                return said;
              }),
          },
    [reconnecting, folder, runFolderNow, runsOwn, reusing, remoteMachine, terminal, key],
  );
  // Moving or handing off to another account asks first in a quick confirmation modal
  // (MoveAccount.tsx), from the account/model selector or from Move… on a turn-blocker card.
  // What's done to it on its device waits while that can't be reached.
  const acts = away ? undefined : header.actions;
  const moves = acts?.moveAccounts;
  // One that moved goes on as its copy (`Session.movedTo`), which the engine sends to instead: its
  // box is the copy's, and says so (MovedNote.tsx).
  const copy = useMovedCopy(s);
  // While the bot's open-asks tray is up on this session, settling a harness approval/question
  // must not advance past the unanswered bot asks (BotAskOver advances once any approval clears
  // and the final ask settles), while explicit ⌘⏎ / ⌘-click Send in the message box still works.
  const showsBotAsks = answersHere(copy, device, away) && !!s.bot?.current && (header.bot?.asks?.length ?? 0) > 0;
  const replyRun = useMemo(() => runPlaceForCopy(run, copy, remoteMachine !== undefined), [run, copy, remoteMachine]);
  const ownActions = copy ? undefined : acts;
  const [moving, setMoving] = useState<{ key: string; to: string | null; model?: string | null; modelLabel?: string | null } | null>(null);
  const ask = (to: string | null, model?: string | null, modelLabel?: string | null) => setMoving({ key, to, model, modelLabel });
  const messageFork = useMessageFork(s, replies ? acts : undefined);
  // The terminal it runs in, for a session started or resumed in Codealong's own: the panel
  // shows that or its conversation, and the drawer the terminals beside it.
  const home = variant === 'panel' && drawerFolder !== null ? homeTerminalOf(shownTerminals) : null;
  const view = useSessionView(key);
  const inTerminal = !!home && view === 'terminal';
  // A bot's session now shows its bot's conversation (BotConversation.tsx), and its record when
  // asked for, from the header's Session, its menu or a turn's own button, and back from the
  // header's Conversation.
  const botPart = useBotPanel(s, variant === 'panel' && s.bot?.current ? header.bot : undefined, now, find, inTerminal, replies, openIt, away);
  const toBox = () => document.querySelector<HTMLTextAreaElement>(`[data-shows-session="${CSS.escape(key)}"] .ca-composer-field textarea`)?.focus();
  // Kept in a window of its own (kept.rs), the panel stays as it was, and its pop-out button shows
  // that its window is open and brings it forward on a click.
  const poppedOut = useKeptSessions(variant === 'panel').has(key);
  const popOut = variant === 'panel' ? header.actions?.window?.run : undefined;
  const repo = useRepoOf(lane);
  // A bot's face opens its settings where the window has them.
  const { bot } = header;
  const onBot = bot && variant === 'panel' ? () => openBotDialog(bot) : undefined;
  const body = (
    <SessionFilesHost sessionKey={key} device={device} teammate={lane.teammate} folder={s.cwd} worktree={lane.path} moved={s.lastActivity}>
    <RepoHere.Provider value={repo}>
    <FileTerminalSession.Provider value={localFolder !== null && terminals ? key : null}>
          {/* Its head names it, and has the way back; a card with no keys has both in its header. */}
          {hotkeys ? (
            <QueueStrip queue={queue} notice={notice} hotkeys={hotkeys} session={s} actions={header.actions} onSeen={header.onSeen} back={header.back} head={sessionHead({ ...header, onBot }, !!away)} away={away} />
          ) : (
            <NoticeStrip queue={queue} notice={notice} />
          )}
          <SessionHeader {...header} onBot={onBot} back={hotkeys ? undefined : header.back} named={!!hotkeys} compact={variant === 'card'} accountBelow={replies && !s.hostApp} inMain={variant === 'panel'} onPopOut={popOut} poppedOut={poppedOut} besideOpen={botPart.button} />
          {home && <SessionViewSwitch sessionKey={key} home={home} view={view} />}
          {inTerminal && home && (
            <SessionTerminal
              sessionKey={key}
              home={home}
              onLeave={() => {
                // ⌃` in its terminal goes back to the conversation and its box.
                showView(key, 'conversation');
                requestAnimationFrame(toBox);
              }}
            />
          )}
          {/* A bot's conversation is its session's replies, so its shell blocks run as the
              record's do: for its session, in its folder. */}
          {!inTerminal && <RunContext.Provider value={run ?? null}>{botPart.shown}</RunContext.Provider>}
          {!inTerminal && botPart.record && <SessionThread
            key={s.key}
            session={s}
            now={now}
            onOpen={openIt}
            machine={lane.device}
            away={away}
            onLoaded={onLoaded}
            answeredBelow={replies}
            run={run}
            onMenu={onThreadMenu}
            find={botPart.find}
            toYou={botPart.toYou}
            tips={variant === 'panel'}
            onFork={messageFork.onFork}
            onRewind={messageFork.onRewind}
            notes={talk.notes}
            you={lane.teammate?.name}
            fallback={
              s.excerpt ? (
                <p className="ca-sessinsp-now">
                  <Rich text={s.excerpt} now={now} />
                </p>
              ) : null
            }
          />}
          {!inTerminal && waiting && report && <WaitingRuns runs={waiting} atPrompt={waitsOnYou(s)} steerable={!!s.steerable} report={report} />}
          {!inTerminal && listening && <LiveStrip session={s} listening={listening} />}
          {!copy && <SessionBlocker session={s} now={now} actions={acts} onMove={moves && (() => ask(null))} accountLimit={accountLimit} />}
          {/* Shell blocks in pending question, plan, and bot-ask cards run for the session, in its
              folder, as they do in the conversation above. */}
          {inTerminal ? null : instead ?? (
            <RunContext.Provider value={replyRun ?? null}>
              <Reply
                project={lane.project}
                session={copy?.session ?? s}
                terminal={terminal}
                device={device}
                runIn={folder ?? undefined}
                runsUnder={runsOwn}
                onOpen={openIt}
                autoFocus={autoFocus && !renaming}
                keys={keys}
                draftOnly={reconnecting}
                onSending={onSending}
                onSent={onSent}
                onFailed={onFailed}
                onAnswered={onAnswered}
                advance={advance}
                holdApprovalAdvance={showsBotAsks}
                onAsked={ownActions?.askAside}
                sayKeys={!!hotkeys}
                moves={ownActions?.moveAccounts}
                onMove={copy ? undefined : ask}
                onFollowMove={ownActions?.followMove}
                docked={answersHere(copy, device, away) ? <BotAskOver bot={header.bot} session={s} now={now} compact={variant === 'card'} keys={keys} advance={advance} /> : undefined}
                above={<OverBox session={s} copy={copy} now={now} snooze={acts?.snooze} onShow={header.onShowSession} />}
              />
            </RunContext.Provider>
          )}
          {drawerFolder !== null && shownTerminals && (
            <TerminalDrawer
              session={s}
              folder={drawerFolder}
              terminals={besideOf(shownTerminals)}
              onLeave={() => {
                // ⌃` in a terminal hides it and hands the keyboard back to the box, as VS Code's
                // ⌃` hides its terminal; ⌃` in the box shows it again.
                setDrawer(key, { open: false });
                toBox();
              }}
            />
          )}
    </FileTerminalSession.Provider>
    </RepoHere.Provider>
    </SessionFilesHost>
  );
  // Card dialogs render directly under `.ca-reply` outside `.ca-reply-scroll` so `.ca-scrim`
  // (`position: absolute; inset: 0`) covers the visible card even when `.ca-reply-scroll` scrolls.
  const dialogs = (
    <>
      {moves && moving?.key === key && <MoveDialog session={s} moves={moves} to={moving.to} model={moving.model} modelLabel={moving.modelLabel} terminal={terminal} onClose={() => setMoving(null)} />}
      {messageFork.dialogs}
      {dialog}
    </>
  );
  // `data-shows-session` says which session is shown here, for Improve Codealong to picture the
  // terminal tab it runs in beside the windows (improve.rs `SHOWN`).
  if (variant === 'card') {
    return (
      <div
        ref={placeDialogs}
        className="ca-reply"
        data-find="conversation"
        data-shows-session={key}
        style={cardZoom(zoom)}
        onContextMenu={(e) => {
          // The box keeps its own menu, for copy and paste, as does anything inside with one.
          if (!onMenu || e.defaultPrevented || (e.target instanceof Element && e.target.closest('input, textarea, [contenteditable="true"]'))) return;
          e.preventDefault();
          onMenu();
        }}
      >
        <DialogHostContext.Provider value={dialogHost}>
          <div className="ca-reply-scroll">{body}</div>
          {dialogs}
        </DialogHostContext.Provider>
      </div>
    );
  }
  return (
    <aside className="ca-insp ca-sessinsp" aria-label={`${s.title} details`} data-find="conversation" data-shows-session={key}>
      {body}
      {dialogs}
    </aside>
  );
}
