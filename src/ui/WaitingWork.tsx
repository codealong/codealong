// Working through what waits on you, one at a time, wherever a window has it: the waiting window
// (Waiting.tsx) is one filled by it. It shows the first that waits, or the one its host asks for,
// as a card for its kind (a session's, SessionCard.tsx; a PR's, PrCard.tsx; a due todo's,
// TodoCard.tsx), and goes on to the next as each is dealt with, in the order `[queue]` puts them in
// (quick.ts `windowRows`), by the rules every window's queue goes by (queue.ts, useWaitingQueue.ts).
// The host says whose board it is, what "the main window" is from there, and when it's up. The main
// window's Queue page (QueuePage.tsx) has a list of what waits beside the card, drawn by the host
// and told what the card shows (`WaitingList`).

import { useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode, type Ref } from 'react';
import type { PrTab } from '../agentReview';
import type { Reveal, WaitingOpen } from '../api';
import { renameAhead, sendAhead, sentWorthSaying } from '../ahead';
import { prCardItem, prSessionsOf } from '../boardLists';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { deviceOf } from '../devices';
import { useEditorIcons } from '../editors';
import { useSessionHistory } from '../history';
import { moveDraft } from '../drafts';
import { homeOf, liveOrLatest, type Placed } from '../lanes';
import { useLatest } from '../latest';
import * as menus from '../menus';
import { hostedKey, openWhere, where } from '../open';
import { prRefOf } from '../prLinks';
import { attentionRows, reviewSince, WINDOW_READS, windowReads, windowRows, type WindowRow } from '../quick';
import { todoRowKey, type Shown } from '../queue';
import { todoProjects, useTodoStore } from '../todos';
import { TodoCard, type TodoCardCan } from './TodoCard';
import { errorText, type Report } from '../report';
import { repoReviews } from '../repoSettings';
import type { Board, DevicesView, Lane, PrItem, Session, Todo } from '../types';
import { MOVE_FOLLOW_WAIT_MS, useMoveFollow } from '../useMoveFollow';
import { useWaitingBoard } from '../useDevices';
import { shownSession, useWaitingQueue } from '../useWaitingQueue';
import { dialogUp, focusAtEnd } from './focusTrap';
import { cx } from './primitives';
import { PrCard, type CameFrom, type PrWindowCan } from './PrCard';
import { showPrTab } from './PrInspector';
import { usePrLinks } from './PrLink';
import { QueueEnd } from './QueueEnd';
import { SessionCard, type WindowCan } from './SessionCard';
import { Reading } from './Tip';
import { useNow } from './useNow';
import { useDoneHelpers } from './DoneHelpers';
import { chordMod } from '../platform';

// The session can disappear a push before the bot's runs name its copy. If they never do,
// the session may simply have been marked done elsewhere, with its questions still open.
const BOT_RESUME_GRACE_MS = 5_000;

/** Answering one ask can resume a bot as a copy. The old session can leave the board a push
 *  or two before the new one arrives. Keep the card in place while the bot still has asks,
 *  then follow its current session even if it's working and absent from the queue. */
function useWaitingSession(board: Board | null, key: string | null, setKey: React.Dispatch<React.SetStateAction<string | null>>, archived?: Placed) {
  const [last, setLast] = useState<Placed | null>(null);
  const direct = useMemo(() => {
    if (!board || !key) return null;
    for (const lane of board.lanes) {
      const session = lane.sessions.find((s) => s.key === key);
      if (session) return { lane, session };
    }
    return null;
  }, [board, key]);
  const previous = last?.session.key === key ? last : null;
  const bot = previous && board?.bots?.find((b) => b.id === previous.session.bot?.id);
  const following = !!bot?.asks?.length && bot.archivedAt == null;
  const current = following && board && bot.session !== key ? homeOf(board.lanes, bot.session) : null;
  const copy = current?.session.bot?.current && current.session.bot.id === bot?.id && !current.session.archived ? current : null;
  const holding = following && !direct && !copy;
  const successor = bot?.kept && bot.kept !== key && bot.archivedAt == null ? bot.kept : null;

  useEffect(() => {
    if (!holding) setLast(direct?.session.bot?.current ? direct : null);
  }, [direct, holding]);
  const to = copy?.session.key;
  useEffect(() => {
    if (!key || holding) return;
    // The last ask can close before the new session arrives. Its key alone is enough to
    // carry the draft over, even when there's no question left to keep the window here.
    const destination = to ?? (!direct ? successor : null);
    if (destination) moveDraft(key, destination);
    if (to) setKey((was) => (was === key ? to : was));
  }, [key, to, direct, holding, successor, setKey]);
  useEffect(() => {
    if (!holding || !key) return;
    const timer = window.setTimeout(() => {
      if (successor) moveDraft(key, successor);
      setLast(null);
    }, successor ? MOVE_FOLLOW_WAIT_MS : BOT_RESUME_GRACE_MS);
    return () => window.clearTimeout(timer);
  }, [holding, key, successor]);
  // A card opened from history can still be read after leaving the live board.
  const fromHistory = archived?.session.key === key ? archived : null;
  return { replying: copy ?? direct ?? (holding ? previous : fromHistory), holding };
}

/** The session, PR or due todo the card is of, as the queue takes it (queue.ts `Shown`). */
function shownOf(replying: Placed | null, reviewing: PrItem | null, todoing: Todo | null, queue: readonly WindowRow[]): Shown | null {
  if (replying) return shownSession(replying.session);
  if (reviewing) return { key: reviewing.key, title: `#${reviewing.number} ${reviewing.title}`, since: reviewSince(reviewing), seenable: false, skipsOnSeen: true };
  if (!todoing) return null;
  const due = queue.find((r): r is Extract<WindowRow, { kind: 'todo' }> => r.kind === 'todo' && r.todo.id === todoing.id);
  // One dealt with that waits again (opened again, due again) comes back, as in the notch.
  return { key: todoRowKey(todoing.id), title: todoing.title || 'Untitled todo', since: due?.todo.since, seenable: false, skipsOnSeen: true, comesBack: true };
}

/** The latest session that worked on a PR, where it's listed. */
function latestOn(pr: PrItem, lanes: readonly Lane[] | undefined): Placed | null {
  const found = pr.sessions.flatMap((x) => {
    const lane = lanes?.find((l) => l.id === x.lane);
    const session = lane?.sessions.find((s) => s.key === x.key);
    return lane && session ? [{ lane, session }] : [];
  });
  return liveOrLatest(found);
}

/** Calls `gone` as the one shown by `key` stops waiting while it stays shown. */
function useOnceGone(key: string | null, waits: boolean, gone: () => void) {
  const was = useRef<{ key: string | null; waits: boolean }>({ key: null, waits: false });
  const goneNow = useLatest(gone);
  useEffect(() => {
    const before = was.current;
    was.current = { key, waits };
    if (key && before.key === key && before.waits && !waits) goneNow.current();
  }, [key, waits, goneNow]);
}

/** Where a host with ⌃- of its own would have the sessions looked at here kept: nothing is. */
const NOT_KEPT = 'codealong.sessionHistory:none';

/** The keyboard to the card's box. */
const focusBox = () => focusAtEnd('.ca-waiting .ca-composer textarea');

/** What a host asks of it. */
export interface WaitingHandle {
  /** Brought up: on what was asked for, else on the one shown while it `wasUp`, else on the first
   *  that waits. */
  open: (asked: WaitingOpen | null, wasUp: boolean) => void;
  /** Revisit a card without starting the queue over. */
  revisit: (key: string) => void;
  /** Says how something went on the strip of the one shown. */
  report: Report;
}

/** Queue shares the main window's history. Returning starts on the visited card. While Queue
 *  stays open, revisit through the handle so handled items stay handled. */
export interface QueueNavigation {
  handle: Ref<WaitingHandle>;
  initialKey: string | null;
  archived: Placed | undefined;
  onShown: (key: string | null, session: boolean) => void;
  remember: () => void;
}

export interface WaitingWorkProps {
  navigation?: QueueNavigation;
  /** The board as the engine has it, and with the changes made here on top. */
  engineBoard: Board | null;
  board: Board | null;
  devices: DevicesView | null;
  deviceLanes: Lane[];
  /** Whose what waits is gone through: a project's, or all of them. */
  project: string;
  /** Up, and the board read since it came up. */
  up: boolean;
  read: boolean;
  /** Where the sessions looked at here are kept, for ⌃- and ⌃⇧- (history.ts), a host's own; null
   *  where those keys are the host's. */
  lookedKey: string | null;
  /** It fills a window of its own: its card's head is the window's title bar, and a letter typed
   *  with nothing focused goes to its box. */
  ownWindow: boolean;
  /** Shows something in the main window. */
  showMain: (r: Reveal) => void;
  handle?: Ref<WaitingHandle>;
  /** A list of what waits, before the card (QueuePage.tsx). */
  list?: (q: WaitingList) => ReactNode;
}

/** What a list of what waits goes by, and does. */
export interface WaitingList {
  /** Nothing waits and nothing is shown: there's no card, and the list has its room too. */
  alone: boolean;
  /** The end of what waits, for the list to say in place of its rows once it has none. */
  end: ReactNode;
  /** This Mac's board with your other devices' sessions, as what waits is worked out from it. */
  board: Board | null;
  /** The one shown, by its row's key. */
  shown: string | null;
  now: number;
  /** Shows a row's, with the cursor in its box unless the keyboard stays (`quiet`). */
  show: (key: string, quiet?: boolean) => void;
  focusBox: () => void;
  menu: (row: WindowRow) => void;
  /** Says what went wrong, on the strip of the one shown. */
  say: (why: string) => void;
  /** Sends a session a reply, wherever the card is; from the one shown it goes on to the next. */
  reply: (s: Session, text: string) => void;
}

export function WaitingWork({ engineBoard, board, devices, deviceLanes, project, up, read, lookedKey, ownWindow, showMain, handle, list, navigation }: WaitingWorkProps) {
  // The session or PR shown, by its key; none shows the first that waits, or says nothing does.
  const [key, setKey] = useState<string | null>(navigation?.initialKey ?? null);
  // The session the PR `pr` was shown in place of, from its chip or a link in its conversation.
  const [from, setFrom] = useState<(CameFrom & { pr: string }) | null>(null);
  // Each PR shown that way, with its session: gone back and forward to (⌃- ⌃⇧-), it leads back
  // to the session as it did, unless it was shown some other way since (a review the queue went
  // on to).
  const fromChips = useRef(new Map<string, CameFrom>());
  // The one shown from the keyboard on a list, which stays there: its box doesn't take the cursor.
  const [quiet, setQuiet] = useState<string | null>(null);
  // The session shown with its name ready to change.
  const [renameKey, setRenameKey] = useState<string | null>(null);
  const now = useNow(30_000);
  const icons = useEditorIcons(board?.apps);
  const onDesktop = menus.useDesktopPins();
  const { everywhere, there } = useWaitingBoard(engineBoard, board, devices, deviceLanes);
  // The session shown, while it's on the board or another device's.
  const { replying, holding } = useWaitingSession(everywhere, key, setKey, navigation?.archived);
  // A PR waiting on your review, or one shown from a session's chip, while the board lists it.
  const reviewing = useMemo(() => (board && key && !replying ? (board.prs.find((p) => p.key === key) ?? null) : null), [board, key, replying]);
  // A todo due, by its row's key, while the board has it, with the changes made here shown at
  // once (todos.ts `useTodoStore`).
  const todoStore = useTodoStore(board, (message) => way.say({ text: message, error: true }));
  const todoing = useMemo(() => (key?.startsWith('todo:') ? (todoStore.todos.find((t) => todoRowKey(t.id) === key) ?? null) : null), [key, todoStore.todos]);
  const cameFrom = from && from.pr === key ? from : null;
  // What it works through. Snoozed ones wait their time (quick.ts `groupOf`).
  const queue = useMemo(() => (everywhere ? windowRows(everywhere, project) : []), [everywhere, project]);
  // How many sessions are at work, for the end of what waits to say, as the quick panel counts them.
  const working = useMemo(() => (everywhere ? attentionRows(everywhere, project).counts.working : 0), [everywhere, project]);
  // What ⌃- and ⌃⇧- can go to: whatever the board still lists, archived sessions too, since Mark
  // as done archives the one it goes on from.
  const answerable = useMemo(() => new Set(everywhere ? [...everywhere.lanes.flatMap((l) => l.sessions.map((s) => s.key)), ...everywhere.prs.map((p) => p.key), ...everywhere.todos.map((t) => todoRowKey(t.id))] : []), [everywhere]);
  const shownKey = replying?.session.key ?? reviewing?.key ?? (todoing ? todoRowKey(todoing.id) : null);
  const onShown = navigation?.onShown;
  const isSession = !!replying;
  useLayoutEffect(() => onShown?.(shownKey, isSession), [onShown, shownKey, isSession]);
  const looked = useSessionHistory(up && lookedKey ? shownKey : null, (k) => answerable.has(k), lookedKey ?? NOT_KEPT);

  /** Shows a session or a PR here, in place of the one shown: a PR in place of the session `at`,
   *  when it was shown from one. */
  const show = (k: string, rename = false, at: CameFrom | null = null) => {
    setKey(k);
    setQuiet(null);
    setRenameKey(rename ? k : null);
    setFrom(at && { ...at, pr: k });
    if (at) fromChips.current.set(k, at);
    else fromChips.current.delete(k);
  };

  const revisit = (to: string) => {
    show(to, false, fromChips.current.get(to) ?? null);
    way.say(null);
  };
  const way = useWaitingQueue<WindowRow>({
    onAdvance: navigation?.remember,
    waiting: queue,
    along: queue,
    reads: everywhere ? windowReads(everywhere) : WINDOW_READS,
    shown: shownOf(replying, reviewing, todoing, queue),
    show: (row) => show(row.key),
    travel: lookedKey
      ? (dir) => {
          const to = dir === 'back' ? looked.goBack() : looked.goForward();
          if (to) revisit(to);
          return to !== null;
        }
      : undefined,
  });

  // Opening: on what was asked for; with nothing asked, on the one shown while it's up, else the
  // first that waits.
  const shownNow = useLatest(shownKey);
  const cameFromNow = useLatest(cameFrom);
  const fresh = way.fresh;
  const open = (asked: WaitingOpen | null, wasUp: boolean) => {
    if (!asked?.key && wasUp && shownNow.current) return;
    fresh();
    setKey(asked?.key || null);
    setRenameKey(asked?.key && asked.rename ? asked.key : null);
    setFrom(null);
  };

  // Keep the waiting window open on a moved session and switch to its copy once the board lists it.
  // Use the selected `key` rather than `shownKey` so a single board update that archives the source
  // and adds its copy doesn't cancel the follow before matching the copy.
  const moveFollow = useMoveFollow(key, board?.lanes, (copy) => show(copy.session.key));

  // With nothing shown, or one that's gone from the board, the first that waits takes the window,
  // once the board's been read since it was brought up; a PR shown from a session's chip goes
  // back to the session.
  const first = way.first;
  const backTo = cameFrom?.key ?? null;
  useEffect(() => {
    if (!up || !read || !board || board.loading || moveFollow.moving || (key !== null && (replying || reviewing || todoing))) return;
    setRenameKey(null);
    setKey(backTo ?? (first ? WINDOW_READS.keyOf(first) : null));
  }, [up, read, board, moveFollow.moving, key, replying, reviewing, todoing, first, backTo]);

  // A todo that stops waiting on you while it shows (started from the quick panel, done or given
  // another day in another window) has nothing more to show here, as a session that answers has:
  // the window goes on, or says nothing else waits. It goes by the engine's board, not what another
  // window took out ahead of it, which may come back (a snooze that fails) with what's written in
  // the card's box still there. One shown again from the window's history that doesn't wait stays.
  const todoKey = todoing ? todoRowKey(todoing.id) : null;
  const todoWaits = !!todoing && !!engineBoard?.todoQueue?.due.some((t) => t.id === todoing.id);
  useOnceGone(todoKey, todoWaits, () => (way.queue?.next ? void way.run('next') : went('last')));

  /** Done with the one shown and nothing else waits: the window says so, and how it went. */
  const went = (to: 'on' | 'last' | 'stay' | 'away') => {
    if (to === 'last') {
      setKey(null);
      setRenameKey(null);
    }
  };

  /** What comes of an open or a menu's action is said on the strip of the one shown. */
  const report: Report = {
    error: (message) => way.say({ text: message, error: true }),
    info: (message) => way.say({ text: message, error: false }),
  };
  const openHere = (lane: Lane, target: string) => {
    const hosted = hostedKey(target);
    if (hosted) showMain({ kind: 'session', laneId: lane.id, key: hosted });
    else openWhere(where(lane, target), { report, from: 'main' });
  };
  const openSession = (lane: Lane, s: Session) => openHere(lane, s.openTarget);
  const revealSession = (lane: Lane, s: Session) => showMain({ kind: 'session', laneId: lane.id, key: s.key });
  const revealPr = (pr: PrItem, tab?: PrTab | null) => showMain({ kind: 'pr', key: pr.key, tab: tab ?? undefined });
  const revealLane = (lane: Lane) => showMain({ kind: 'worktree', laneId: lane.id });
  // What its host asks of it, read as it's asked.
  useImperativeHandle(navigation?.handle ?? handle, () => ({ open, report, revisit }));

  /** What was done with the row `key` didn't go (a message, a merge, a review, a start), after the
   *  window went on from it: it's back in what's left, and the strip says why. With nothing shown
   *  since, the window is back on it, since it may not wait on you and nothing else would bring it
   *  back. */
  const cameBack = (key: string, why?: string | null) => {
    way.again(key);
    const on = shownNow.current === null ? key : undefined;
    if (on) setKey(on);
    if (why) way.say({ text: why, error: true }, on);
  };
  const unsent = (s: Session, why: string) => cameBack(s.key, `Didn’t send to ${s.title}: ${why}`);

  /** What the window does for a session's actions (SessionCard.tsx has the rest): the one shown
   *  goes on to the next that waits once it's left what waits on you; another is shown here. */
  // Mark as done's question about helpers whose work isn't over, for a PR card's session menu
  // (menus.ts `doneHelpers`); a session's card asks in its own (SessionCard.tsx).
  const askingHelpers = useDoneHelpers();
  const can = (lane: Lane, s: Session): WindowCan => ({
    report,
    open: openHere,
    reveal: () => revealSession(lane, s),
    reply: s.key === shownKey ? undefined : () => show(s.key),
    rename: () => show(s.key, true),
    left: s.key === shownKey ? (done) => went(way.left(s.key, done)) : undefined,
    // Its merge was refused after the window went on from it.
    failed: s.key === shownKey ? (why) => cameBack(s.key, why) : undefined,
    moving: s.key === shownKey ? (copy) => moveFollow.start(s.key, copy) : undefined,
    worktrees: board?.lanes,
  }) satisfies menus.CanIn<'waiting'>;
  const sessionMenu = (lane: Lane, s: Session): MenuSpec =>
    menus.sessionMenu(lane, s, { ...can(lane, s), ...({ terminal: board?.apps.terminal ?? 'Terminal', editors: board ? { apps: board.apps, icons } : undefined, desktop: onDesktop, labels: board?.labels, doneHelpers: board ? { lanes: board.lanes, ask: askingHelpers.ask } : undefined } satisfies menus.CanIn<'waitingNamed'>) });
  const showMenu = (spec: MenuSpec) => void showContextMenu(spec).catch((e: unknown) => report.error(errorText(e)));

  /** A click on the chip of the session shown's PR, or on a link to it in the conversation: the
   *  PR here in the session's place, on the tab the link goes to. */
  const followPr = (pr: PrItem, tab: PrTab | null = null) => {
    if (!replying) return;
    if (tab) showPrTab(pr.key, tab);
    show(pr.key, false, { key: replying.session.key, title: replying.session.title });
  };
  /** Back from the PR `pr` shown that way to its session, saying there how the PR went; nothing
   *  once another shows, as a review started from it can say so after you've moved on. */
  const returnFrom = (pr: string, said?: string) => {
    const at = cameFromNow.current;
    if (!at || at.pr !== pr || shownNow.current !== pr) return;
    show(at.key);
    if (said) way.say({ text: said, error: false }, at.key);
  };
  const reviewCan = (pr: PrItem): PrWindowCan => ({
    report,
    open: openHere,
    reveal: () => revealPr(pr),
    left: (done) => went(way.left(pr.key, done)),
    failed: (why) => cameBack(pr.key, why),
  });

  /** What the window does for a todo's card: Done, a snooze or a start goes on to the next that
   *  waits, one that didn't go comes back with why, and what's around it shows in the main window,
   *  but its sessions, which show here. */
  const todoCan = (todo: Todo): TodoCardCan => {
    const rowKey = todoRowKey(todo.id);
    return {
      report,
      left: (done) => went(way.left(rowKey, done)),
      failed: (why) => cameBack(rowKey, why),
      showTodo: (t) => showMain({ kind: 'todo', id: t.id }),
      showSession: (lane, s) => (s.archived ? showMain({ kind: 'session', laneId: lane.id, key: s.key }) : show(s.key)),
      showLane: revealLane,
      openSession,
      laneMenu: (l) => showMenu(menus.laneMenu(l, { report, open: openHere, reveal: () => revealLane(l), editors: board ? { apps: board.apps, icons } : undefined, desktop: onDesktop })),
      sessionMenu: (l, s) => showMenu(sessionMenu(l, s)),
      todoMenu: (card) => showMenu(menus.todoMenu(todo, { report, ...card, reveal: () => showMain({ kind: 'todo', id: todo.id }), desktop: onDesktop })),
    };
  };

  /** A PR's menu, on a link to it or its row in a list: `pr` where the board lists it. */
  const prMenu = (url: string, pr: PrItem | null) => {
    const s = pr ? latestOn(pr, board?.lanes) : null;
    showMenu(
      menus.prMenu(pr ?? { url, number: prRefOf(url)?.number ?? 0 }, {
        report,
        session: s ? { ...s, open: () => openSession(s.lane, s.session) } : undefined,
        reveal: pr ? () => revealPr(pr) : undefined,
        desktop: onDesktop,
      }),
    );
  };

  // PR links in a conversation shown here (PrLink.tsx): a click on one shows the PR here as its
  // chip does, a session on a PR's card shows here too, and Show in main window the PR in the main
  // window. A link to a session (SessionLink.tsx) shows it here as well, so it names only what
  // this window can show: this Mac's sessions, and those of your devices that wait here (`there`), and
  // in the main window any of theirs, the rest shown in Sessions.
  usePrLinks(board?.prs, board?.lanes, {
    report,
    showPr: revealPr,
    followPr: replying ? followPr : undefined,
    showSession: (lane, s) => (s.archived || !everywhere?.lanes.some((l) => l.id === lane.id) ? showMain({ kind: 'session', laneId: lane.id, key: s.key }) : show(s.key)),
    showTodo: (t) => showMain({ kind: 'todo', id: t.id }),
    showSchedule: (s) => showMain({ kind: 'schedule', id: s.id }),
    showBot: (b) => showMain({ kind: 'bot', id: b.id }),
    openSession,
    sessionMenu: (lane, s) => showMenu(sessionMenu(lane, s)),
    prMenu,
  }, board, ownWindow ? there : deviceLanes, devices?.devices);

  // The queue's keys, with nothing else taking them, and typing with nothing focused goes to the
  // box.
  const onQueueKey = way.onKey;
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing || dialogUp()) return;
      if (onQueueKey(e)) {
        e.preventDefault();
        return;
      }
      const el = document.activeElement;
      if (ownWindow && e.key.length === 1 && !chordMod(e) && (!el || el === document.body)) {
        focusBox();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onQueueKey, ownWindow]);

  const end = <QueueEnd said={way.ended} sessions={{ working, onShow: () => showMain({ kind: 'view', view: 'sessions' }) }} className="ca-waiting-empty" />;

  /** What a list beside the card is told, and does. */
  const listed: WaitingList = {
    // Not while the card asks something (`askingHelpers`), which goes with it.
    alone: read && queue.length === 0 && shownKey === null && !askingHelpers.dialog,
    end,
    board: everywhere,
    shown: shownKey,
    now,
    show: (k, keep = false) => {
      // A click commits to the card. Arrow keys can pass over many cards on the way.
      if (!keep) {
        navigation?.remember();
        window.setTimeout(focusBox);
      }
      show(k);
      setQuiet(keep ? k : null);
    },
    focusBox,
    say: report.error,
    menu: (row) => {
      if (row.kind === 'session') showMenu(sessionMenu(row.lane, row.session));
      else if (row.kind === 'review') prMenu(row.pr.url, row.pr);
      else {
        const todo = todoStore.todos.find((t) => t.id === row.todo.id);
        if (todo) showMenu(menus.todoMenu(todo, { report, start: () => listed.show(row.key), reveal: () => showMain({ kind: 'todo', id: todo.id }), desktop: onDesktop }));
      }
    },
    reply: (s, text) => {
      sendAhead(s, text).then(
        (sent) => sentWorthSaying(sent) && report.info(sent.message),
        (e: unknown) => unsent(s, errorText(e)),
      );
      if (s.key === shownKey) went(way.answered(s.key, 'Sent'));
    },
  };

  const back = lookedKey && looked.back ? () => void way.run('historyBack') : null;
  const apps = board?.apps ?? { terminal: 'Terminal', terminalId: '', editor: 'Editor', editorId: '' };

  // The main window zooms its whole page.
  const zoom = ownWindow ? board?.zoom : undefined;
  const card = (
    <div className={cx('ca-waiting', !ownWindow && 'ca-insp')} data-tauri-drag-region={!ownWindow || replying || reviewing || todoing ? undefined : 'deep'}>
      {replying ? (
        <SessionCard
          lane={replying.lane}
          session={replying.session}
          apps={apps}
          now={now}
          zoom={zoom}
          board={everywhere}
          prsElsewhere={prSessionsOf(devices)}
          device={deviceOf(devices, replying.session.key)}
          can={can(replying.lane, replying.session)}
          canFor={can}
          // A session it came from, or that came of it, shows here in its place.
          onShowSession={(_l, s) => show(s.key)}
          onShowLane={revealLane}
          onShowTodo={(t) => showMain({ kind: 'todo', id: t.id })}
          onShowPr={revealPr}
          onFollowPr={followPr}
          prCan={(pr) => {
            const on = latestOn(pr, board?.lanes);
            return { session: on ? { ...on, open: () => openSession(on.lane, on.session) } : undefined };
          }}
          autoFocus={quiet !== shownKey}
          keys
          autoAdvance
          reconnecting={holding}
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: ownWindow }}
          renaming={renameKey === replying.session.key}
          onRename={(name) => {
            const s = replying.session;
            setRenameKey(null);
            if (name) renameAhead(s, name).catch((e: unknown) => report.error(errorText(e)));
          }}
          onDone={(done) => went(way.answered(replying.session.key, done))}
          onSent={(sent) => {
            // What you'd want to know: the prompt is on the clipboard, say, or it may not have
            // gone in.
            if (sentWorthSaying(sent)) report.info(sent.message);
          }}
          onFailed={(why) => unsent(replying.session, why)}
        />
      ) : reviewing ? (
        <PrCard
          key={reviewing.key}
          // Where it lives on this Mac, as the PR panel shows it.
          item={prCardItem(reviewing, board?.lanes ?? [])}
          now={now}
          zoom={zoom}
          apps={apps}
          lanes={board?.lanes ?? []}
          usage={board?.usage ?? []}
          reviews={repoReviews(board, reviewing.repoSlug)}
          bots={board?.bots}
          teamFiles={board?.teamFiles}
          can={reviewCan(reviewing)}
          from={cameFrom ? { ...cameFrom, onBack: (said) => returnFrom(reviewing.key, said) } : undefined}
          autoFocus={quiet !== shownKey}
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: ownWindow }}
          onShowSession={(_l, s) => show(s.key)}
          onOpenSession={openSession}
          onShowLane={revealLane}
          onLaneMenu={(l) => showMenu(menus.laneMenu(l, { report, open: openHere, reveal: () => revealLane(l), editors: board ? { apps: board.apps, icons } : undefined, desktop: onDesktop }))}
          onSessionMenu={(l, s) => showMenu(sessionMenu(l, s))}
        />
      ) : todoing && board ? (
        <TodoCard
          key={todoing.id}
          todo={todoing}
          todos={todoStore.todos}
          labels={todoStore.labels}
          run={(op) => void todoStore.run(op)}
          lanes={board.lanes}
          usage={board.usage}
          projects={todoProjects(board.projects)}
          now={now}
          zoom={zoom}
          can={todoCan(todoing)}
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: ownWindow }}
        />
      ) : !board || board.loading ? (
        <Reading what="Reading sessions…" place="waiting" server />
      ) : (
        // Said once: by the list, when there's one with no rows.
        (!list || queue.length > 0) && end
      )}
      {askingHelpers.dialog}
    </div>
  );
  return list ? (
    <>
      {list(listed)}
      {read && !listed.alone && card}
    </>
  ) : (
    card
  );
}
