// The floating bar's peek (peek.rs has its window): the session whose pill is under the pointer,
// with the header its panel has in the main window, its conversation, and the box that answers it
// (SessionCard.tsx, which the waiting window shows too). A click in it gives it the
// keyboard; ⏎ sends and the peek closes at once, so the app you were in has the keyboard back (a
// message that doesn't go says so on the bar, and is back in the box). Once an answer went
// through it closes too, but stays while the box holds something for you to send next. Escape
// closes it too, and what you'd typed stays with the session (drafts.ts), here and in its panels,
// until you send it. Its header's ✓ marks a finished turn seen; its ⋯ button, or a right-click,
// has the session's menu (menus.ts), where snoozing and archiving it are, either of which takes it
// off the bar, as marking it seen does. The Sessions list's shortcuts work on it too (⌘E, ⌃⌘A,
// ⌃⌘R, ⌃⌘P). Rename in that menu, or in a pill's, shows the session's name ready to change; ⏎
// renames it and the peek closes. While it's up, the
// session follows the board, and the peek stays on it as its pill moves along the bar.
//
// Its header's × puts it away, as Escape does. The pin there keeps the session on the desktop,
// and so does dragging the peek's right edge, its far edge or the corner between them to make it
// bigger, or dragging it somewhere else by its header: the session gets a window of its own where
// the peek is let go (kept.rs), which this page draws too (`kept`). There it stays up whatever
// you do: sending leaves it open, its header drags it, its edges size it, and its × (or ⌘W)
// takes it off the desktop. It comes back at launch where it was left. The main window's panel
// pops a session out into the same window (SessionPanel.tsx) while staying as it was, and Main
// window brings the main window forward on it while leaving the kept window open.
//
// A session's side conversation popped out (kept.rs `pop_side`) is a kept window too, which this
// page draws (`side`) as the side conversation and the box that asks it (`SideReply`), dragged by
// the strip's top line and sized by its edges as a kept session is. Its × and ⌘W end the side
// conversation and close the window; Put back closes the window alone.

import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { archivedSessions, getBoard, getDevices, inPreview, keepSession, keptClose, keptFocus, keptReady, keptResize, keptSession, onKeptKeys, onKeptSession, onPeekHidden, onPeekOpen, onPeekShown, peekDrag, peekFit, peekFocus, peekHide, peekOpen, peekReady, peekResize, sideClose } from '../api';
import { renameAhead, sentWorthSaying } from '../ahead';
import { BAR_PROJECT_KEY } from '../bar';
import { deviceOf, shortOf } from '../devices';
import { readDraft } from '../drafts';
import { followBoard } from '../followBoard';
import { useLatest } from '../latest';
import { useViewKeys } from '../mainKeys';
import type { CanIn } from '../menus';
import { endSide } from '../side';
import { homeOf } from '../lanes';
import { attentionRows, ALL_PROJECTS } from '../quick';
import type { Board, Lane, PeekOpen, Session } from '../types';
import { useKeyPerf } from '../perf';
import { useDevices } from '../useDevices';
import { useMoveFollow } from '../useMoveFollow';
import { useCardHost, useLiveSession } from './cardHost';
import { ProjectIcons, projectIconMap, ProjectShown } from './ProjectSaid';
import { SessionCard, type WindowCan } from './SessionCard';
import { SideReply } from './SessionReply';
import { useTheme } from './ThemeSwitch';
import { useNow } from './useNow';
import { useSizeGrips } from './useSizeGrips';
import { errorText } from '../report';
import { asText, readStored } from '../stored';
import { cardZoom, zoomFactor } from '../zoom';
import { Button, cx } from './primitives';
import { chordMod, held } from '../platform';
import { useKeysShown } from '../keysShown';
import { useToolDisplaySync } from '../toolDisplay';

/** Room around the card for its shadow (`--shadow-peek`, which falls away from the bar): the
 *  window (peek.rs) is the card, this on its sides, `FAR` on the side away from the bar, and
 *  `NEAR` on the side toward the bar, where it mustn't cover the bar's pills. */
const MARGIN = 20;
const FAR = 32;
const NEAR = 8;
/** Opened from a bot's face on the desktop, the room toward the face for the card's tail, which
 *  points at it, in place of `NEAR` (peek.rs `from_face`). */
const TAIL = 12;
/** The room on the side toward the bar, or toward the bot's face it opened from. */
const nearOf = (o: PeekOpen | null) => (o?.tail != null ? TAIL : NEAR);
/** How far the header moves with the button down before it drags the window. */
const DRAG_AFTER = 4;
/** How long an open waits for the conversation before showing what it has. */
const LOAD_WAIT_MS = 250;
/** Where a preview (scripts/preview.sh) says which session to peek at. */
const PREVIEW_KEY = 'codealong.preview.peek';

/** The session a preview names for the peek or a kept window, else the first one that needs you;
 *  `@` names a connected device's first session (PREVIEW_DEVICES). */
async function previewKey(board: Board): Promise<string | null> {
  const key = readStored(PREVIEW_KEY, asText, null);
  if (key === '@') return (await getDevices())?.lanes.find((l) => l.device?.online)?.sessions.find((s) => !s.visitor)?.key ?? null;
  // Every row: reviews can come ahead of the sessions (`[pull_requests] reviews_first`).
  return key || attentionRows(board, ALL_PROJECTS, Infinity).rows.find((r) => r.kind === 'session')?.key || null;
}

/** A preview has no engine to open the peek: it opens on `previewKey`'s session. */
async function previewOpen(): Promise<PeekOpen | null> {
  const board = await getBoard();
  const key = await previewKey(board);
  const home = homeOf(board.lanes, key) ?? homeOf((await getDevices())?.lanes ?? [], key);
  if (!home) return null;
  const { lane, session } = home;
  return { id: 1, lane, session, terminal: board.apps.terminal, apps: board.apps, theme: board.theme, zoom: board.zoom, room: Math.round(580 * zoomFactor(board.zoom)) + FAR + NEAR, below: true, focus: false, rename: false };
}

/** The peek, or with `kept` a session kept on the desktop, or with `side` too a session's side
 *  conversation in a window of its own. */
export function Peek({ kept = false, side = false }: { kept?: boolean; side?: boolean }) {
  const [open, setOpen] = useState<PeekOpen | null>(null);
  // A kept session's lookup state when not on the live board: distinguished from an offline
  // on-demand peer or transient lookup error so the window retries automatically when the peer
  // reconnects or `archivedRev` advances instead of sticking on "gone".
  const [keptStatus, setKeptStatus] = useState<'loading' | 'offline' | 'error' | 'gone'>('loading');
  const [keptRetry, setKeptRetry] = useState(0);
  // You dragged an edge, or the header: the card fills the window, which keeps the size you gave
  // it, or the one it had.
  const [sized, setSized] = useState(false);
  // You dragged it by its header away from the face its tail pointed at.
  const [moved, setMoved] = useState(false);
  const [shown, setShown] = useState(false);
  const [engaged, setEngaged] = useState(false);
  // The session whose name the peek's own menu asked to change.
  const [renameAsked, setRenameAsked] = useState<string | null>(null);
  const now = useNow(30_000);
  const card = useRef<HTMLDivElement>(null);
  // The open answered with its height, and the height last reported after it.
  const answered = useRef<number | null>(null);
  const reported = useRef(0);
  // The session whose conversation is laid out.
  const loadedView = useRef<string | null>(null);

  useEffect(() => {
    if (kept) return;
    const offOpen = onPeekOpen((o) => {
      setOpen(o);
      setRenameAsked(null);
      setShown(true);
      setSized(false);
      setMoved(false);
      setEngaged(o.focus);
    });
    const offHidden = onPeekHidden(() => {
      setShown(false);
      setEngaged(false);
      setSized(false);
      setMoved(false);
      loadedView.current = null;
    });
    const offShown = onPeekShown((s) => setEngaged(s.engaged));
    if (inPreview) {
      void previewOpen().then((o) => {
        if (!o) return;
        setOpen(o);
        setShown(true);
      });
    }
    return () => {
      offOpen();
      offHidden();
      offShown();
    };
  }, [kept]);

  // A kept session's window knows which session it keeps; the board says the rest, once it has
  // read the session (at launch, the window is there before the first scan is done), and for one
  // on another Mac, your devices (useDevices.ts), as it was when last seen while that Mac is away.
  const [keptKey, setKeptKey] = useState<string | null>(null);
  // A kept window following a moved session in place (kept.rs `follow`): keep showing the old
  // session until the board has the copy, then swap `open` seamlessly without closing the window.
  const [pendingKept, setPendingKept] = useState<string | null>(null);
  const [keptBoard, setKeptBoard] = useState<Board | null>(null);
  const keptElsewhere = keptKey !== null && shortOf(keptKey) !== null;
  const found = open !== null;
  const keptDevices = useDevices(kept && keptElsewhere && !found);
  useEffect(() => {
    if (!kept) return;
    let over = false;
    const offKeys = onKeptKeys(setEngaged);
    const offSession = onKeptSession((nextKey) => {
      if (over || !nextKey) return;
      setKeptKey(nextKey);
      setPendingKept(nextKey);
    });
    void (inPreview ? getBoard().then(previewKey) : keptSession()).then((key) => {
      if (over) return;
      if (key) {
        setKeptKey(key);
        return;
      }
      setKeptStatus('gone');
      void keptReady();
    });
    return () => {
      over = true;
      offKeys();
      offSession();
    };
  }, [kept]);
  // Read once, then taken push by push until it's found (followBoard.ts): a read that didn't come
  // back is made up for by the next push.
  useEffect(() => (kept && keptKey !== null && !found ? followBoard(setKeptBoard).off : undefined), [kept, keptKey, found]);
  const keptBoardNow = useLatest(keptBoard);
  const keptPeer = keptKey && keptDevices?.enabled ? deviceOf(keptDevices, keptKey) : null;
  const keptPeerOffline = !!(keptElsewhere && keptPeer && keptPeer.archivedOnDemand && !keptPeer.online);
  const keptPeerCounts = keptPeer?.archivedCounts
    ? Object.entries(keptPeer.archivedCounts)
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([k, v]) => `${k}=${v}`)
        .join(',')
    : '';
  const keptCheckSig = keptElsewhere
    ? `${keptPeer?.online ? 1 : 0}:${keptPeer?.loading ? 1 : 0}:${keptPeer?.archivedRev ?? 0}:${keptPeerCounts}`
    : `${keptBoard?.archivedRev ?? 0}`;
  const keptHome = keptKey && keptBoard && !found ? (keptElsewhere ? keptDevices && homeOf(keptDevices.lanes, keptKey) : homeOf(keptBoard.lanes, keptKey)) : null;
  const keptReadyToCheck = !!keptKey && !!keptBoard && !found && !keptHome && !keptBoard.loading && (!keptElsewhere || !!keptDevices);
  useEffect(() => {
    if (!keptHome || !keptBoard || found) return;
    const b = keptBoard;
    setKeptStatus('loading');
    setShown(true);
    setOpen((o) => o ?? { id: 1, lane: keptHome.lane, session: keptHome.session, terminal: b.apps.terminal, apps: b.apps, theme: b.theme, zoom: b.zoom, room: 0, below: true, focus: false, rename: false });
  }, [keptHome, keptBoard, found]);
  useEffect(() => {
    if (!keptReadyToCheck || !keptKey) return;
    if (keptPeerOffline) {
      setKeptStatus('offline');
      void keptReady();
      return;
    }
    let cancelled = false;
    setKeptStatus('loading');
    void archivedSessions({ keys: [keptKey] })
      .then((page) => {
        if (cancelled) return;
        const b = keptBoardNow.current;
        const hit = page.items.find((e) => e.session.key === keptKey) ?? page.items[0];
        if (hit && b) {
          setKeptStatus('loading');
          setShown(true);
          setOpen((o) => o ?? { id: 1, lane: hit.lane, session: hit.session, terminal: b.apps.terminal, apps: b.apps, theme: b.theme, zoom: b.zoom, room: 0, below: true, focus: false, rename: false });
          return;
        }
        setKeptStatus('gone');
        void keptReady();
      })
      .catch(() => {
        if (cancelled) return;
        setKeptStatus('error');
        void keptReady();
      });
    return () => {
      cancelled = true;
    };
  }, [keptReadyToCheck, keptKey, keptPeerOffline, keptCheckSig, keptRetry, keptBoardNow]);

  // The session as the board has it now, while the peek is up, and the board's PRs, worktrees and
  // todos for what its header says around it (cardHost.ts). Each open tells of the session
  // afresh.
  const key = open?.session.key ?? null;
  const told = useMemo(() => (open ? { lane: open.lane, session: open.session } : null), [open]);
  const live = useLiveSession(told, shown);
  const engagedNow = useLatest(engaged);
  // Swap a kept window in place once the board has the moved copy announced by `kept-session`.
  useEffect(() => {
    if (!kept || !pendingKept) return;
    if (open?.session.key === pendingKept) {
      setPendingKept(null);
      return;
    }
    const lanes = live.board?.lanes ?? keptBoard?.lanes;
    const home = lanes && homeOf(lanes, pendingKept);
    if (!home) return;
    setPendingKept(null);
    setKeptStatus('loading');
    setShown(true);
    setOpen((o) =>
      o
        ? { ...o, lane: home.lane, session: home.session }
        : keptBoard
          ? { id: 1, lane: home.lane, session: home.session, terminal: keptBoard.apps.terminal, apps: keptBoard.apps, theme: keptBoard.theme, zoom: keptBoard.zoom, room: 0, below: true, focus: false, rename: false }
          : null,
    );
  }, [kept, pendingKept, open?.session.key, live.board?.lanes, keptBoard]);
  // Moving a session to another account keeps the peek or kept window open and switches to the
  // copy in place once the board lists it (whether its key came back right away or via origin).
  const moveFollow = useMoveFollow(key, live.board?.lanes, (copy) => {
    if (kept || inPreview) {
      setKeptKey(copy.session.key);
      setOpen((o) => (o ? { ...o, lane: copy.lane, session: copy.session } : o));
    } else {
      void peekOpen(copy.session.key, null, engagedNow.current).catch((e: unknown) => host.report.error(errorText(e)));
    }
  });
  const projectIcons = useMemo(() => projectIconMap(live.projects), [live.projects]);
  const { lane, session } = live;
  const theme = live.theme ?? open?.theme ?? 'system';
  useTheme(theme);
  useKeysShown(live.showKeys);
  useToolDisplaySync(live.tools);
  // The card draws at the zoom, which the open said and the board keeps up (zoom.ts); the peek's
  // window opens as much bigger (peek.rs `place`).
  const zoom = live.zoom ?? open?.zoom;

  const near = nearOf(open);
  const measure = (o: PeekOpen) => Math.ceil((card.current?.getBoundingClientRect().height ?? 0) + FAR + nearOf(o));

  /** Answers the open with the page's height, once: when the conversation is laid out, or after a
   *  moment without it. A kept session's window has its size already, and shows. */
  const ready = useCallback(() => {
    if (!open || answered.current === open.id) return;
    answered.current = open.id;
    if (kept) {
      void keptReady();
      return;
    }
    reported.current = measure(open);
    void peekReady(open.id, reported.current);
  }, [open, kept]);
  useEffect(() => {
    if (!open) return;
    const id = window.setTimeout(ready, LOAD_WAIT_MS);
    return () => window.clearTimeout(id);
  }, [open, ready]);

  // An open for the session already shown (Reply here on the pill it shows) answers at once; a
  // hidden peek shows nothing, so each showing reads the conversation afresh.
  const view = open?.session.key ?? '';
  const loaded = () => {
    loadedView.current = view;
    ready();
  };
  useLayoutEffect(() => {
    if (loadedView.current === view) ready();
  }, [open, view, ready]);

  // Once shown, the window follows the card: new steps, a longer draft, an approval coming up.
  // Not once you've given it a size, which it keeps.
  useLayoutEffect(() => {
    const el = card.current;
    if (!el || kept || sized) return;
    const observer = new ResizeObserver(() => {
      if (!open || answered.current !== open.id) return;
      const h = measure(open);
      if (h === reported.current) return;
      reported.current = h;
      void peekFit(h);
    });
    observer.observe(el);
    return () => observer.disconnect();
  }, [open, shown, kept, sized]);

  // With the perf log on, how long typed keys take to show: as the open says, or, in a kept or
  // side window, which no open tells, as the board does.
  useKeyPerf((open?.perfLog ?? false) || live.perfLog);

  /** Closes a popped-out side conversation and its window, for its × and ⌘W: an answer on its way
   *  still comes, read where the kept ones are. */
  const closeSide = useLatest(() => {
    if (key) endSide(key, sideClose);
    void keptClose();
  });

  // Escape closes it, and ⌘Q, ⌘H and ⌘W close it rather than going to Codealong: the menu bar is
  // the other app's. A kept session stays up for all of them but ⌘W, which takes it off the
  // desktop, and a side conversation's window for ⌘W, which closes it too. Typing with nothing
  // focused goes to the box.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.isComposing) return;
      if (e.key === 'Escape' && !kept) {
        e.preventDefault();
        void peekHide();
        return;
      }
      if ((held(e, 'Cmd') || held(e, 'Shift', 'Cmd')) && ['q', 'h', 'w'].includes(e.key.toLowerCase())) {
        e.preventDefault();
        if (!kept) void peekHide();
        else if (e.key.toLowerCase() === 'w') {
          if (side) closeSide.current();
          else void keptClose();
        }
        return;
      }
      const el = document.activeElement;
      if (e.key.length === 1 && !chordMod(e) && (!el || el === document.body)) {
        document.querySelector<HTMLTextAreaElement>('.ca-peek .ca-composer textarea')?.focus();
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [kept, side, closeSide]);

  /** Puts the peek away. A session kept on the desktop stays where it is. */
  const away = () => {
    if (!kept) void peekHide();
  };
  useViewKeys(away);

  const below = open?.below ?? true;
  // Its edges size it, the far one being the bottom under the bar and in a kept window, the top
  // over the bar. Letting go of an edge that made the peek bigger keeps it on the desktop at that
  // size.
  const grip = useSizeGrips('ca-peek-grip', {
    up: !below,
    // With the keyboard it stays up while the pointer runs ahead of its edge, where a peek up
    // from a hover would take the pointer for gone.
    onStart: () => {
      if (!engaged) void (kept ? keptFocus() : peekFocus());
    },
    onMoved: () => setSized(true),
    size: (w, h) => void (kept ? keptResize(w, h) : peekResize(w, h)),
    done: (w, h) => void (kept ? keptResize(w, h) : peekResize(w, h).then(keepSession)).catch((e: unknown) => host.report.error(errorText(e))),
  });

  // The header drags the window, as a card's face drags a card: a kept session's as any window
  // is dragged, and the peek's by the engine (peek.rs), which takes it where the pointer goes and
  // keeps it on the desktop where it's let go.
  const moving = useRef<{ x: number; y: number } | null>(null);
  const startMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const on = e.target instanceof Element ? e.target : null;
    moving.current = e.button === 0 && on?.closest('.ca-sessinsp-head, .ca-sidestrip-head') && !on.closest('button, a, input, [role="button"]') ? { x: e.screenX, y: e.screenY } : null;
  };
  const moveWindow = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = moving.current;
    if (!d || !(e.buttons & 1)) return;
    const [dx, dy] = [e.screenX - d.x, e.screenY - d.y];
    if (Math.abs(dx) + Math.abs(dy) < DRAG_AFTER) return;
    moving.current = null;
    if (kept) {
      void getCurrentWindow().startDragging();
      return;
    }
    // It keeps the size it has from here, whatever its card comes to hold.
    setSized(true);
    setMoved(true);
    void peekDrag(dx, dy);
  };

  // What's around the session shows in the main window, and what comes of an open, a menu or a
  // send is said on the bar by the peek's own session, or as a toast in the window it opened
  // beside, where the bar may not be up (cardHost.ts).
  const host = useCardHost({ sessionKey: key, beside: open?.beside, live, apps: open?.apps, terminal: open?.terminal ?? 'Terminal', away });

  // A kept session's window is never empty: a clear window would take the clicks meant for what's
  // under it. Until the board has read the session it says so, and so it does when the board has
  // lost it (aged out, its transcript deleted); either way it can be closed.
  if (kept && !open) {
    const keptMessage =
      keptStatus === 'gone'
        ? 'This session isn’t on the board any more.'
        : keptStatus === 'offline'
          ? `Waiting for ${keptPeer?.name || 'that Mac'} to reconnect…`
          : keptStatus === 'error'
            ? 'Couldn’t load this archived session right now.'
            : 'Reading sessions…';
    return (
      <div className="ca-peek-root is-kept" style={{ padding: `${NEAR}px ${MARGIN}px ${FAR}px` }}>
        <div className="ca-peek ca-peek-gone" onPointerDown={() => void keptFocus()}>
          <p>{keptMessage}</p>
          <div style={{ display: 'flex', gap: 8 }}>
            {keptStatus === 'error' && (
              <Button size="sm" onClick={() => setKeptRetry((n) => n + 1)}>
                Retry
              </Button>
            )}
            <Button size="sm" onClick={() => void keptClose()}>
              Close
            </Button>
          </div>
        </div>
      </div>
    );
  }
  if (!open || !lane || !session || !shown) return null;

  const { report } = host;

  /** Takes the session off the bar, and puts the peek away. */
  const dismiss = (act: Promise<void>) => {
    away();
    act.catch((e: unknown) => report.error(errorText(e)));
  };

  /** Renames the session, or leaves its name, and puts the peek away: that's what it opened for. */
  const renamed = (name: string | null) => {
    const here = renameAsked === session.key && !open.rename;
    setRenameAsked(null);
    if (name) dismiss(renameAhead(session.key, name));
    // Asked from the peek's own menu, leaving the name goes back to the conversation.
    else if (!here) away();
  };

  /** What the peek does for its session's actions (SessionCard.tsx has the rest): whatever takes
   *  the session off the bar puts the peek away. A kept session stays open when Main window brings
   *  the main window forward on it (close it with × or ⌘W). For a kept, Codealong-hosted session,
   *  Show in main window is the header's only way to focus the main window, so route it through
   *  `host.showSession` directly rather than `open_from_bar` (which also marks the turn seen). */
  const openTarget = (l: Lane, target: string) =>
    kept && session.hosted && target === session.openTarget ? host.showSession(l, session) : host.open(l, target);
  const can: WindowCan = { report, open: openTarget, reveal: () => host.showSession(lane, session), rename: () => setRenameAsked(session.key), left: away, moving: (copy) => moveFollow.start(session.key, copy) } satisfies CanIn<'peek'>;
  /** A session it came from, or that came of it, takes the peek's place; from a kept session it
   *  shows in Codealong, and the kept one stays. Its menu is its own. */
  const showKin = (l: Lane, s: Session) => (kept ? host.showSession(l, s) : void peekOpen(s.key, null, engaged).catch((e: unknown) => report.error(errorText(e))));
  /** Keeps the session on the desktop, where the peek is. */
  const keep = () => void keepSession().catch((e: unknown) => report.error(errorText(e)));

  // The card fills its window once the window has a size of its own: kept, or dragged to one.
  const filled = kept || sized;
  if (side) {
    return (
      <div className="ca-peek-root is-kept is-filled" style={{ padding: `${NEAR}px ${MARGIN}px ${FAR}px` }}>
        <div
          ref={card}
          className="ca-peek"
          onPointerDown={(e) => {
            if (!engaged) void keptFocus();
            startMove(e);
          }}
          onPointerMove={moveWindow}
        >
          <div className="ca-reply" style={cardZoom(zoom)}>
            <SideReply session={session} terminal={open.terminal} inWindow={{ about: session.title, show: () => host.showSession(lane, session), putBack: () => void keptClose(), close: () => closeSide.current() }} />
          </div>
        </div>
        {grip('side')}
        {grip('far')}
        {grip('corner')}
      </div>
    );
  }
  const page = (
    <div
      className={cx('ca-peek-root', !open.below && 'is-over', kept && 'is-kept', filled && 'is-filled', open.tail != null && 'is-from-face')}
      style={{ padding: open.below ? `${near}px ${MARGIN}px ${FAR}px` : `${FAR}px ${MARGIN}px ${near}px` }}
      onMouseDown={(e) => {
        // The shadow around the card is part of the window; a click there is a click outside.
        if (e.target === e.currentTarget) away();
      }}
    >
      <div
        ref={card}
        className="ca-peek"
        // As tall as what's in it, up to the room it has, which what's in it caps itself by
        // (`--card-room`: the drawer of terminals under its box, Peek.css).
        style={filled ? undefined : ({ maxHeight: open.room - FAR - near, '--card-room': `${open.room - FAR - near}px` } as CSSProperties)}
        onPointerDown={(e) => {
          // Hovering never gives it the keyboard; a click does.
          if (!engaged) void (kept ? keptFocus() : peekFocus());
          startMove(e);
        }}
        onPointerMove={moveWindow}
      >
        <SessionCard
          lane={lane}
          session={session}
          apps={open.apps ?? { terminal: open.terminal, terminalId: '', editor: 'Editor', editorId: '' }}
          now={now}
          zoom={zoom}
          board={live.board}
          there={live.there}
          prsElsewhere={live.prsElsewhere}
          device={live.device}
          can={can}
          // A session it came from, or that came of it: its menu shows it in Codealong. What's
          // done to it leaves the peek up, which is on another session, so it's the peek's part
          // without what puts the peek's own session back, renames it or goes on from it.
          canFor={(l, s) => ({ report, open: host.open, reveal: () => host.showSession(l, s) }) satisfies CanIn<'peekNamed'>}
          onShowSession={showKin}
          onShowLane={host.showLane}
          onShowTodo={host.showTodo}
          onShowPr={host.showPr}
          autoFocus={open.focus}
          // Opened from a PR's or todo's panel that a search found by what it said: on those words.
          find={open.find ? { words: open.find, n: open.id } : null}
          onLoaded={loaded}
          renaming={open.rename || renameAsked === session.key}
          onRename={renamed}
          onKeep={kept ? undefined : keep}
          onClose={kept ? () => void keptClose() : away}
          closeTitle={kept ? undefined : 'Close (esc)'}
          onSending={away}
          onSent={(sent) => {
            // What you'd want to know goes on the bar (or the window it opened beside): the prompt
            // is on the clipboard, say, or it may not have gone in.
            if (sentWorthSaying(sent)) report.info(sent.message);
          }}
          // It's back in the box for when the peek shows it again.
          onFailed={report.error}
          onAnswered={() => {
            // What you wrote while it waited is likely what you'd send next.
            if (!readDraft(session.key)) away();
          }}
        />
      </div>
      {/* Opened from a bot's face, its tail points at the face, until it's dragged away. */}
      {open.tail != null && !moved && <span className="ca-peek-tail" style={{ left: open.tail }} aria-hidden="true" />}
      {/* Its edges size it, in the room the window keeps around the card. */}
      {grip('side')}
      {grip('far')}
      {grip('corner')}
    </div>
  );
  // The peek says a session's project as the bar it came from does, under the project the bar
  // shows; a session kept on the desktop is under none, and says it.
  const shownProject = kept ? ALL_PROJECTS : readStored(BAR_PROJECT_KEY, asText, ALL_PROJECTS);
  return (
    <ProjectShown.Provider value={shownProject}>
      <ProjectIcons.Provider value={projectIcons}>{page}</ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
