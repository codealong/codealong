// The waiting window's page (waiting.rs has its window): what waits on you, one at a time, in a
// window of its own that you size and keep where you like. It shows the first session that needs
// you, with its conversation and the box that answers it (SessionCard.tsx), or a PR waiting on
// your review with the box that reviews it (PrCard.tsx), or a todo due with the box that starts a
// session on it (TodoCard.tsx, as the notch shows one), and goes on to the next as each is dealt
// with: every session in every project that needs you, then the PRs waiting on your review, then
// the todos due, then the sessions whose turn ended, by default (`[queue] order`), each the
// longest wait first (quick.ts `windowRows`, queue.ts `byPlace`), snoozed ones left out. With nothing waiting it says so, and once you're through
// with the last one, how that went (QueueEnd.tsx, as the notch says it); the first that comes to
// wait on you then shows by itself.
//
// It works through them as a session's panel in Sessions and the notch do, with the same keys,
// from the same code (queue.ts, useWaitingQueue.ts): ⏎ sends and stays to watch the reply, ⌘⏎
// sends (or allows the call the session waits on) and goes on to the next, ⌘E marks a finished
// turn seen and goes on, ⌘] or ⌥⇧↓ skips to the next and ⌘[ or ⌥⇧↑ goes back, ⌥↑ ⌥↓ step
// along what waits, and ⌃- ⌃⇧- go back and forward through the ones looked at here
// (history.ts). The session's own shortcuts (⌃⌘A, ⌃⌘R, ⌃⌘P) are its card's.
//
// What's around a session (its worktree and todos) shows in the main window, which comes forward
// beside this one; a session it came from, or that came of it, shows here in its place, and so
// does a PR from its chip or from a link to it in the conversation: its card leads back to the
// session, and once the PR is merged, reviewed or snoozed the window goes back there rather than
// on (PrCard.tsx `from`), as the main window's panel does.
//
// The window has no title bar (waiting.rs): the card's strip is one, and with nothing shown the
// whole window drags.

import { useEffect, useMemo, useRef, useState } from 'react';
import type { PrTab } from '../agentReview';
import { onReloadMenu, onWaitingHidden, onWaitingOpen, showMain, waitingAsked, type WaitingOpen } from '../api';
import { boardAhead, renameAhead, sentWorthSaying, useAhead } from '../ahead';
import { useKeyPerf } from '../perf';
import { useTypingTrace } from '../typingTrace';
import { prCardItem, prSessionsOf } from '../boardLists';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { deviceOf, floatingBots, floatingLanes, withBots } from '../devices';
import { useEditorIcons } from '../editors';
import { followBoard } from '../followBoard';
import { useSessionHistory } from '../history';
import { moveDraft } from '../drafts';
import { homeOf, liveOrLatest, type Placed } from '../lanes';
import { useLatest } from '../latest';
import { useViewKeys } from '../mainKeys';
import * as menus from '../menus';
import { clearNotice, failedNotice, reportNotice } from '../notices';
import { openWhere, where } from '../open';
import { prRefOf } from '../prLinks';
import { ALL_PROJECTS, attentionRows, reviewSince, WINDOW_READS, windowReads, windowRows, type WindowRow } from '../quick';
import { todoRowKey } from '../queue';
import { todoProjects, useTodoStore } from '../todos';
import { TodoCard, type TodoCardCan } from './TodoCard';
import { errorText, type Report } from '../report';
import { reuse } from '../reuse';
import { repoReviews } from '../repoSettings';
import type { Board, Lane, PrItem, Session, Todo } from '../types';
import { useDeviceLanes, useDevices, useObserve } from '../useDevices';
import { MOVE_FOLLOW_WAIT_MS, useMoveFollow } from '../useMoveFollow';
import { shownSession, useWaitingQueue } from '../useWaitingQueue';
import { reloadCard } from './cardHost';
import { dialogUp } from './focusTrap';
import { MachinesShown } from './MachineChip';
import { PrCard, type CameFrom, type PrWindowCan } from './PrCard';
import { showPrTab } from './PrInspector';
import { usePrLinks } from './PrLink';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { QueueEnd } from './QueueEnd';
import { SessionCard, type WindowCan } from './SessionCard';
import { useTheme } from './ThemeSwitch';
import { Reading } from './Tip';
import { useNow } from './useNow';
import { useDoneHelpers } from './DoneHelpers';
import { chordMod } from '../platform';
import { useKeysShown } from '../keysShown';
import { useToolDisplaySync } from '../toolDisplay';

/** Where the sessions looked at here are kept, for ⌃- and ⌃⇧- (history.ts), apart from the other
 *  windows'. */
const LOOKED_KEY = 'codealong.sessionHistory:waiting';
const BOARD_NOTICE = 'waiting-board';
// The session can disappear a push before the bot's runs name its copy. If they never do,
// the session may simply have been marked done elsewhere, with its questions still open.
const BOT_RESUME_GRACE_MS = 5_000;

/** Answering one ask can resume a bot as a copy. The old session can leave the board a push
 *  or two before the new one arrives. Keep the card in place while the bot still has asks,
 *  then follow its current session even if it's working and absent from the queue. */
function useWaitingSession(board: Board | null, key: string | null, setKey: React.Dispatch<React.SetStateAction<string | null>>) {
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
  return { replying: copy ?? direct ?? (holding ? previous : null), holding };
}

export function Waiting() {
  const [engineBoard, setBoard] = useState<Board | null>(null);
  // Changes made in any window that the engine hasn't shown yet (ahead.ts), on top of the board.
  const ahead = useAhead();
  const board = useMemo(() => (engineBoard ? boardAhead(engineBoard, ahead) : null), [engineBoard, ahead]);
  // What moves the caret in its box, for the perf log (typingTrace.ts).
  useTypingTrace(engineBoard?.perfLog ?? false);
  // How long typed keys take to show, for it too (perf.ts).
  useKeyPerf(engineBoard?.perfLog ?? false);
  // Up, or put away: the page follows the board only while it's up.
  const [up, setUp] = useState(true);
  // Counts the times it was brought up after being put away, and the one the board was last read
  // for: what it shows first goes by a board read since, not the one it had when put away.
  const [opened, setOpened] = useState(0);
  const [readFor, setReadFor] = useState(-1);
  // The session or PR shown, by its key; none shows the first that waits, or says nothing does.
  const [key, setKey] = useState<string | null>(null);
  // The session the PR `pr` was shown in place of, from its chip or a link in its conversation.
  const [from, setFrom] = useState<(CameFrom & { pr: string }) | null>(null);
  // Each PR shown that way, with its session: gone back and forward to (⌃- ⌃⇧-), it leads back
  // to the session as it did, unless it was shown some other way since (a review the queue went
  // on to).
  const fromChips = useRef(new Map<string, CameFrom>());
  // The session shown with its name ready to change.
  const [renameKey, setRenameKey] = useState<string | null>(null);
  const now = useNow(30_000);
  const icons = useEditorIcons(board?.apps);
  const onDesktop = menus.useDesktopPins();
  useTheme(board?.theme ?? 'system');
  useKeysShown(board?.showKeys);
  useToolDisplaySync(board?.tools);

  // Followed afresh each time it's brought up (followBoard.ts): any board that comes then, read or
  // pushed, was made since it came up.
  useEffect(() => {
    if (!up) return;
    const following = followBoard(
      (b) => {
        setBoard((prev) => (prev ? reuse(prev, b) : b));
        setReadFor(opened);
        clearNotice(BOARD_NOTICE);
      },
      (e) => reportNotice(failedNotice(BOARD_NOTICE, 'Can’t read sessions', 'The waiting window couldn’t read your sessions', e)),
    );
    return following.off;
  }, [up, opened]);
  // Your other devices' sessions wait here too, the connected ones' (devices.ts `floatingLanes`),
  // with what any window changed of them (useDevices.ts).
  const devices = useDevices(up);
  const deviceLanes = useDeviceLanes(devices, ahead);
  const there = useMemo(() => floatingLanes(engineBoard?.devices, deviceLanes), [engineBoard?.devices, deviceLanes]);
  const theirBots = useMemo(() => floatingBots(engineBoard?.devices, devices), [engineBoard?.devices, devices]);
  const everywhere = useMemo(() => (board && there.length > 0 ? withBots({ ...board, lanes: board.lanes.concat(there) }, theirBots) : board), [board, there, theirBots]);
  // What it knows of the changes ahead of the engine follows the board while it's up.
  useObserve(engineBoard, devices, up && !!engineBoard);

  // The session shown, while it's on the board or another device's.
  const { replying, holding } = useWaitingSession(everywhere, key, setKey);
  // A PR waiting on your review, or one shown from a session's chip, while the board lists it.
  const reviewing = useMemo(() => (board && key && !replying ? (board.prs.find((p) => p.key === key) ?? null) : null), [board, key, replying]);
  // A todo due, by its row's key, while the board has it, with the changes made here shown at
  // once (todos.ts `useTodoStore`).
  const todoStore = useTodoStore(board, (message) => way.say({ text: message, error: true }));
  const todoing = useMemo(() => (key?.startsWith('todo:') ? (todoStore.todos.find((t) => todoRowKey(t.id) === key) ?? null) : null), [key, todoStore.todos]);
  const cameFrom = from && from.pr === key ? from : null;
  // What it works through. Snoozed ones wait their time (quick.ts `groupOf`).
  const queue = useMemo(() => (everywhere ? windowRows(everywhere, ALL_PROJECTS) : []), [everywhere]);
  // How many sessions are at work, for the end of what waits to say, as the quick panel counts them.
  const working = useMemo(() => (everywhere ? attentionRows(everywhere, ALL_PROJECTS).counts.working : 0), [everywhere]);
  // What ⌃- and ⌃⇧- can go to: whatever the board still lists, archived sessions too, since Mark
  // as done archives the one it goes on from.
  const answerable = useMemo(() => new Set(everywhere ? [...everywhere.lanes.flatMap((l) => l.sessions.map((s) => s.key)), ...everywhere.prs.map((p) => p.key), ...everywhere.todos.map((t) => todoRowKey(t.id))] : []), [everywhere]);
  const shownKey = replying?.session.key ?? reviewing?.key ?? (todoing ? todoRowKey(todoing.id) : null);
  const looked = useSessionHistory(up ? shownKey : null, (k) => answerable.has(k), LOOKED_KEY);

  /** Shows a session or a PR here, in place of the one shown: a PR in place of the session `at`,
   *  when it was shown from one. */
  const show = (k: string, rename = false, at: CameFrom | null = null) => {
    setKey(k);
    setRenameKey(rename ? k : null);
    setFrom(at && { ...at, pr: k });
    if (at) fromChips.current.set(k, at);
    else fromChips.current.delete(k);
  };

  const dueSince = (id: string) => queue.find((r): r is Extract<WindowRow, { kind: 'todo' }> => r.kind === 'todo' && r.todo.id === id)?.todo.since;
  const way = useWaitingQueue<WindowRow>({
    waiting: queue,
    along: queue,
    reads: everywhere ? windowReads(everywhere) : WINDOW_READS,
    shown: replying
      ? shownSession(replying.session)
      : reviewing
        ? { key: reviewing.key, title: `#${reviewing.number} ${reviewing.title}`, since: reviewSince(reviewing), seenable: false, skipsOnSeen: true }
        : todoing
          ? // One dealt with that waits again (opened again, due again) comes back, as in the notch.
            { key: todoRowKey(todoing.id), title: todoing.title || 'Untitled todo', since: dueSince(todoing.id), seenable: false, skipsOnSeen: true, comesBack: true }
          : null,
    show: (row) => show(row.key),
    travel: (dir) => {
      const to = dir === 'back' ? looked.goBack() : looked.goForward();
      if (to) show(to, false, fromChips.current.get(to) ?? null);
      return to !== null;
    },
  });

  // Opening: on what was asked for; with nothing asked, on the one shown while it's up, else the
  // first that waits. What the latest open asked is read as the page comes up, and each open
  // after that comes as an event.
  // Whether it's up as the events say, at once: put away and brought up again in one go, it starts
  // afresh, before a render would say it was put away.
  const upNow = useRef(true);
  const shownNow = useLatest(shownKey);
  const cameFromNow = useLatest(cameFrom);
  const fresh = way.fresh;
  useEffect(() => {
    const apply = (asked: WaitingOpen | null) => {
      const wasUp = upNow.current;
      upNow.current = true;
      setUp(true);
      if (!wasUp) setOpened((n) => n + 1);
      if (asked?.key) {
        fresh();
        setKey(asked.key);
        setRenameKey(asked.rename ? asked.key : null);
        setFrom(null);
        return;
      }
      if (wasUp && shownNow.current) return;
      fresh();
      setKey(null);
      setRenameKey(null);
      setFrom(null);
    };
    const offOpen = onWaitingOpen(apply);
    const offHidden = onWaitingHidden(() => {
      upNow.current = false;
      setUp(false);
    });
    void waitingAsked().then(apply, () => apply(null));
    return () => {
      offOpen();
      offHidden();
    };
  }, [fresh, upNow, shownNow]);

  // Keep the waiting window open on a moved session and switch to its copy once the board lists it.
  // Use the selected `key` rather than `shownKey` so a single board update that archives the source
  // and adds its copy doesn't cancel the follow before matching the copy.
  const moveFollow = useMoveFollow(key, board?.lanes, (copy) => show(copy.session.key));

  // With nothing shown, or one that's gone from the board, the first that waits takes the window,
  // once the board's been read since it was brought up; a PR shown from a session's chip goes
  // back to the session.
  const first = way.first;
  const read = readFor === opened;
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
  const todoWas = useRef<{ key: string | null; waits: boolean }>({ key: null, waits: false });
  const stepOn = useLatest(() => (way.queue?.next ? void way.run('next') : went('last')));
  useEffect(() => {
    const was = todoWas.current;
    todoWas.current = { key: todoKey, waits: todoWaits };
    if (todoKey && was.key === todoKey && was.waits && !todoWaits) stepOn.current();
  }, [todoKey, todoWaits, stepOn]);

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
  const openHere = (lane: Lane, target: string) => openWhere(where(lane, target), { report, from: 'main' });
  const openSession = (lane: Lane, s: Session) => openHere(lane, s.openTarget);
  const revealSession = (lane: Lane, s: Session) => void showMain({ kind: 'session', laneId: lane.id, key: s.key });
  const revealPr = (pr: PrItem, tab?: PrTab | null) => void showMain({ kind: 'pr', key: pr.key, tab: tab ?? undefined });
  const revealLane = (lane: Lane) => void showMain({ kind: 'worktree', laneId: lane.id });
  // A view's keys: Codealong's window comes forward over this one, as Open in main window has it.
  useViewKeys();
  // View › Reload with this window in front reloads it as ⌘R on its card does.
  const reportNow = useLatest(report);
  useEffect(() => onReloadMenu(() => reloadCard(reportNow.current)), [reportNow]);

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
    // Its merge was refused after the window went on from it: it's back in what's left, the strip
    // saying why, and with nothing shown since, the window is back on it, as for a review.
    failed:
      s.key === shownKey
        ? (why) => {
            way.again(s.key);
            const said = why && { text: why, error: true };
            if (shownNow.current === null) {
              setKey(s.key);
              if (said) way.say(said, s.key);
            } else if (said) way.say(said);
          }
        : undefined,
    moving: s.key === shownKey ? (copy) => moveFollow.start(s.key, copy) : undefined,
    worktrees: board?.lanes,
  }) satisfies menus.CanIn<'waiting'>;
  const sessionMenu = (lane: Lane, s: Session): MenuSpec =>
    menus.sessionMenu(lane, s, { ...can(lane, s), ...({ terminal: board?.apps.terminal ?? 'Terminal', editors: board ? { apps: board.apps, icons } : undefined, desktop: onDesktop, labels: board?.labels, doneHelpers: board ? { lanes: board.lanes, ask: askingHelpers.ask } : undefined } satisfies menus.CanIn<'waitingNamed'>) });
  const showMenu = (spec: MenuSpec) => void showContextMenu(spec).catch((e: unknown) => report.error(errorText(e)));

  /** The latest session that worked on a PR, where it's listed. */
  const prSession = (pr: PrItem): { lane: Lane; session: Session } | null => {
    const found = pr.sessions.flatMap((x) => {
      const lane = board?.lanes.find((l) => l.id === x.lane);
      const session = lane?.sessions.find((s) => s.key === x.key);
      return lane && session ? [{ lane, session }] : [];
    });
    return liveOrLatest(found);
  };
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
    // The review didn't go, after the window went on from it: it's back in what's left, and the
    // strip says why; with nothing shown since, the window is back on it.
    failed: (why) => {
      way.again(pr.key);
      if (shownNow.current === null) {
        setKey(pr.key);
        way.say({ text: why, error: true }, pr.key);
      } else way.say({ text: why, error: true });
    },
  });

  /** What the window does for a todo's card: Done, a snooze or a start goes on to the next that
   *  waits, one that didn't go comes back with why, and what's around it shows in the main window,
   *  but its sessions, which show here. */
  const todoCan = (todo: Todo): TodoCardCan => {
    const rowKey = todoRowKey(todo.id);
    return {
      report,
      left: (done) => went(way.left(rowKey, done)),
      failed: (why) => {
        way.again(rowKey);
        if (shownNow.current === null) {
          setKey(rowKey);
          way.say({ text: why, error: true }, rowKey);
        } else way.say({ text: why, error: true });
      },
      showTodo: (t) => void showMain({ kind: 'todo', id: t.id }),
      showSession: (lane, s) => (s.archived ? void showMain({ kind: 'session', laneId: lane.id, key: s.key }) : show(s.key)),
      showLane: revealLane,
      openSession,
      laneMenu: (l) => showMenu(menus.laneMenu(l, { report, open: openHere, reveal: () => revealLane(l), editors: board ? { apps: board.apps, icons } : undefined, desktop: onDesktop })),
      sessionMenu: (l, s) => showMenu(sessionMenu(l, s)),
      todoMenu: (edit, start) => showMenu(menus.todoMenu(todo, { report, start, reveal: () => void showMain({ kind: 'todo', id: todo.id }), edit, desktop: onDesktop })),
    };
  };

  // PR links in a conversation shown here (PrLink.tsx): a click on one shows the PR here as its
  // chip does, a session on a PR's card shows here too, and Show in main window the PR in the main
  // window. A link to a session (SessionLink.tsx) shows it here as well, so it names only what
  // this window can show: this Mac's sessions, and those of your devices that wait here (`there`).
  usePrLinks(board?.prs, board?.lanes, {
    report,
    showPr: revealPr,
    followPr: replying ? followPr : undefined,
    showSession: (lane, s) => (s.archived ? void showMain({ kind: 'session', laneId: lane.id, key: s.key }) : show(s.key)),
    showSchedule: (s) => void showMain({ kind: 'schedule', id: s.id }),
    showBot: (b) => void showMain({ kind: 'bot', id: b.id }),
    openSession,
    sessionMenu: (lane, s) => showMenu(sessionMenu(lane, s)),
    prMenu: (url, pr) => {
      const s = pr ? prSession(pr) : null;
      showMenu(
        menus.prMenu(pr ?? { url, number: prRefOf(url)?.number ?? 0 }, {
          report,
          session: s ? { ...s, open: () => openSession(s.lane, s.session) } : undefined,
          reveal: pr ? () => revealPr(pr) : undefined,
          desktop: onDesktop,
        }),
      );
    },
  }, board, there, devices?.devices);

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
      if (e.key.length === 1 && !chordMod(e) && (!el || el === document.body)) {
        document.querySelector<HTMLTextAreaElement>('.ca-waiting .ca-composer textarea')?.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onQueueKey]);

  const back = looked.back ? () => void way.run('historyBack') : null;
  const apps = board?.apps ?? { terminal: 'Terminal', terminalId: '', editor: 'Editor', editorId: '' };

  const page = (
    <div className="ca-waiting" data-tauri-drag-region={replying || reviewing || todoing ? undefined : 'deep'}>
      {replying ? (
        <SessionCard
          lane={replying.lane}
          session={replying.session}
          apps={apps}
          now={now}
          zoom={board?.zoom}
          board={everywhere}
          prsElsewhere={prSessionsOf(devices)}
          device={deviceOf(devices, replying.session.key)}
          can={can(replying.lane, replying.session)}
          canFor={can}
          // A session it came from, or that came of it, shows here in its place.
          onShowSession={(_l, s) => show(s.key)}
          onShowLane={revealLane}
          onShowTodo={(t) => void showMain({ kind: 'todo', id: t.id })}
          onShowPr={revealPr}
          onFollowPr={followPr}
          prCan={(pr) => {
            const on = prSession(pr);
            return { session: on ? { ...on, open: () => openSession(on.lane, on.session) } : undefined };
          }}
          autoFocus
          keys
          reconnecting={holding}
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: true }}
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
          // It didn't go, after the window went on from it: it's back in what's left, and the
          // strip says why; at the end of what waits, the window is back on it, as for a review,
          // since it may not wait on you and nothing else would bring it back.
          onFailed={(why) => {
            const s = replying.session;
            const said = { text: `Didn’t send to ${s.title}: ${why}`, error: true };
            way.again(s.key);
            if (shownNow.current === null) {
              setKey(s.key);
              way.say(said, s.key);
            } else way.say(said);
          }}
        />
      ) : reviewing ? (
        <PrCard
          key={reviewing.key}
          // Where it lives on this Mac, as the PR panel shows it.
          item={prCardItem(reviewing, board?.lanes ?? [])}
          now={now}
          zoom={board?.zoom}
          apps={apps}
          lanes={board?.lanes ?? []}
          usage={board?.usage ?? []}
          reviews={repoReviews(board, reviewing.repoSlug)}
          teamFiles={board?.teamFiles}
          can={reviewCan(reviewing)}
          from={cameFrom ? { ...cameFrom, onBack: (said) => returnFrom(reviewing.key, said) } : undefined}
          autoFocus
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: true }}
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
          zoom={board.zoom}
          can={todoCan(todoing)}
          queue={way.queue}
          notice={way.notice}
          hotkeys={{ onBack: back, titleBar: true }}
        />
      ) : !board || board.loading ? (
        <Reading what="Reading sessions…" place="waiting" server />
      ) : (
        <QueueEnd said={way.ended} working={working} className="ca-waiting-empty" />
      )}
      {askingHelpers.dialog}
    </div>
  );
  const projectIcons = useMemo(() => projectIconMap(board?.projects), [board?.projects]);
  // What waits comes from every project, so a session says its project before its worktree.
  return (
    <ProjectShown.Provider value={ALL_PROJECTS}>
      <ProjectIcons.Provider value={projectIcons}><MachinesShown devices={devices} usage={board?.usage}>{page}</MachinesShown></ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
