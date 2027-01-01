// The floating bar's page: a line of what waits on you, the first the queue goes to largest and
// named, and lights for what's running (QueueLine.tsx), then how many sessions you snoozed, how
// many others were started in the last day and how many todos are ready to start, in the project
// picked beside the mark or in all of them. The engine keeps the window up and sends it what to
// show (barfeed.rs); the page sizes the window to itself. What of the line doesn't fit is counted
// at the end of its kind, a click on which lists it. Hovering a session shows it in the peek under
// the bar (peek.rs, Peek.tsx), its conversation and a box to answer it; clicking it shows it in
// Codealong and double-clicking opens it where it lives, dragging it off the bar pins its card to
// the desktop where you let go (desktop.rs), right-clicking shows its menu, and the mark brings
// Codealong forward. Docked in the
// notch (bar.rs), the same line shows below the notch when it opens (Notch.tsx), dark, and there's
// no peek: a click on a session opens the notch further, into that session under the line
// (NotchSession.tsx), where its conversation is read and answered and the ones that wait on you
// are worked through in turn. There a session picked from a menu of the bar's shows the same way.
// Your other devices' sessions are on the line too (barfeed.rs), each with its device's color.

import { Fragment, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type MouseEvent, type PointerEvent, type ReactNode } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { barMode, dragToDesktop, fitBar, getBarFeed, onBarFeed, onDesktopDragEnd, onBarMode, onBarNote, onPeekShown, onWaitingShortcut, PEEK_AFTER_MS, peekHide, peekOpen, sessionAt, setBarMode, setNotchOpen, showMain, showQuick, showWaiting, type BarModeView, type PillRect } from '../api';
import { atWork, BAR_PROJECT_KEY, CLICK_WAIT_MS, elsewhereWaits, floatingRoom, notchRows, projectWaits, todoRowKey, type Group, type NotchRow } from '../bar';
import { showContextMenu, type MenuAction, type MenuSpec } from '../contextMenu';
import { useEditorIcons, type Apps } from '../editors';
import { ago } from '../format';
import * as menus from '../menus';
import { usePerf } from '../perf';
import { useLatest } from '../latest';
import { useViewKeys } from '../mainKeys';
import { barAhead, barView, observe, seenAhead, snoozeAhead, useAhead } from '../ahead';
import { ALL_PROJECTS, inProject } from '../quick';
import { snoozedWords, snoozeMenu } from '../snooze';
import type { BarFeed, BarItem, BarListening, BarRecent, BarReview, BarSnoozed, BarTodo, Emblem, MeetingOffer, PeekShown } from '../types';
import { queueKinds } from '../queue';
import { lineGroups, type LineKind } from '../queueLine';
import { below, ListeningPill, NotePill, ProjectButton, ReadyCount, RecentCount, reviewLabel, SnoozedCount, todoLabel } from './BarPills';
import { MarkLive } from './MarkLive';
import { applyTheme } from './ThemeSwitch';
import { NotchShell } from './Notch';
import { LineNames, QueueLine, type LineActs, type RowActs } from './QueueLine';
import { NotchReview } from './NotchReview';
import { NotchTodo } from './NotchTodo';
import { NotchSession, useNotchStage } from './NotchSession';
import { QueueEnd } from './QueueEnd';
import { placeWords, ProjectIcons, ProjectShown, type PlaceWords } from './ProjectSaid';
import { LOGO_LABEL, useLogo } from '../logo';
import { useMarkMoment } from '../mark';
import { useNow } from './useNow';
import { errorText, type Report } from '../report';
import { openWhere, openWords } from '../open';
import { asText, readStored, writeStored } from '../stored';
import { SaidCard, SaidLine, useSaid } from './Said';
import { MeetingOffered, MeetingSoon } from './Meeting';
import { hearingSays } from '../said';
import { useKeysShown } from '../keysShown';
import { useToolDisplaySync } from '../toolDisplay';
import { useGlass } from '../glass';

/** Room around the bar for its shadow: the window is this much bigger on every side. */
const MARGIN = 12;
/** How long the pointer rests on another session before the peek moves to it once it's up; before
 *  it's up, `PEEK_AFTER_MS`. */
const PEEK_SWITCH_MS = 90;
/** How far a session on the line moves with the button down before it's dragged off the bar rather
 *  than clicked. */
const DRAG_AFTER = 6;

export function Bar() {
  const [engineFeed, setFeed] = useState<BarFeed | null>(null);
  // Changes made in any window that the engine hasn't shown yet (ahead.ts): a session marked seen
  // in the peek goes at once.
  const ahead = useAhead();
  const feed = useMemo(() => (engineFeed ? barAhead(engineFeed, ahead) : null), [engineFeed, ahead]);
  useEffect(() => {
    if (engineFeed) observe(barView(engineFeed));
  }, [engineFeed]);
  // A failed open, or a note from the peek, shown at the end of the bar for a while, by the emblem
  // of the session it's about (`about`, its key) when it's about one.
  const [failed, setFailed] = useState<{ about?: string; message: string; tone?: 'error' | 'info' } | null>(null);
  // The session the peek shows, and whether it has the keyboard.
  const [peeked, setPeeked] = useState<PeekShown>({ key: null, engaged: false });
  const peekedNow = useRef(peeked);
  peekedNow.current = peeked;
  const hoverTimer = useRef<number | null>(null);
  // A click on a session waiting to see whether it's the first of two.
  const clickTimer = useRef<number | null>(null);
  // Where the button went down on a session, and whether it has been dragged off the bar
  // since: then the click it ends in isn't one.
  const press = useRef<{ key: string; x: number; y: number; dragged: boolean } | null>(null);
  // The session whose card is being dragged onto the desktop (desktop.rs `drag_out`).
  const [dragging, setDragging] = useState<string | null>(null);
  useEffect(() => onDesktopDragEnd(() => setDragging(null)), []);
  // What's pinned to the desktop, for the session menu's Pin to desktop.
  const onDesktop = menus.useDesktopPins();
  // The editors, once a session's menu has fetched them, for their icons in the next one.
  const [apps, setApps] = useState<Apps | undefined>(undefined);
  const icons = useEditorIcons(apps);
  useEffect(() => () => {
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
  }, []);
  // The session a pending hover is for.
  const hoverFor = useRef<string | null>(null);
  // Where the pointer last moved on the bar, in screen points.
  const pointerAt = useRef<{ x: number; y: number } | null>(null);
  const [project, setProject] = useState(() => readStored(BAR_PROJECT_KEY, asText, ALL_PROJECTS));
  const [projectMenuOpen, setProjectMenuOpen] = useState(false);
  // How many of the bar's menus are up: docked in the notch, it stays open under them.
  const [menusUp, setMenusUp] = useState(0);
  const popup = (spec: MenuSpec | Promise<MenuSpec>, at?: { x: number; y: number }) => {
    setMenusUp((n) => n + 1);
    return Promise.resolve(spec)
      .then((items) => showContextMenu(items, at))
      .finally(() => setMenusUp((n) => n - 1));
  };
  // Floating, or docked in the notch (bar.rs), with the notch's size.
  const [place, setPlace] = useState<BarModeView | null>(null);
  useEffect(() => {
    void barMode().then((v) => setPlace((current) => current ?? v));
    return onBarMode(setPlace);
  }, []);
  const notch = place?.mode === 'notch' ? place.notch : null;
  const keepOpen = place?.keepOpen ?? false;
  /** Pins the docked bar open or lets it close; it shows at once, and Codealong saves it. */
  const pinOpen = (keep: boolean) => {
    setPlace((p) => (p ? { ...p, keepOpen: keep } : p));
    void setNotchOpen(keep);
  };
  const now = useNow(30_000);
  const hud = useRef<HTMLDivElement>(null);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);

  // The engine sends the bar a small feed, and only when it changes, rather than the board.
  const feedArrived = useRef<number | null>(null);
  usePerf(engineFeed, feedArrived);
  useEffect(() => {
    const stop = onBarFeed((next) => {
      feedArrived.current = performance.now();
      setFeed(next);
    });
    getBarFeed()
      .then((first) => setFeed((current) => current ?? first))
      // The engine pushes the feed as it changes, so one that didn't read comes with the next.
      .catch(() => {});
    return stop;
  }, []);

  useEffect(() => {
    const offShown = onPeekShown(setPeeked);
    const offNote = onBarNote((n) => setFailed({ about: n.key, message: n.message, tone: n.tone }));
    return () => {
      offShown();
      offNote();
    };
  }, []);

  // The theme from config.toml, as in the board's windows.
  const theme = feed?.theme ?? 'system';
  useKeysShown(feed?.showKeys);
  useToolDisplaySync(feed?.tools);
  const logoStatus = useLogo(feed?.logoStatus);
  // What the mark plays as something happens (mark.ts).
  const moment = useMarkMoment(feed, ahead);
  // Docked in the notch it's dark whatever the theme, as the notch is; glass is the floating bar's alone.
  const docked = notch !== null;
  useGlass(!!feed?.glass && !docked);
  useEffect(() => {
    applyTheme(docked ? 'dark' : theme);
    document.documentElement.classList.toggle('is-notch', docked);
  }, [theme, docked]);
  // The notch's height on the page too, for what floats over the window under the camera rather
  // than behind it: the window's find (WindowFind.css).
  const notchHeight = notch?.height;
  useEffect(() => {
    const root = document.documentElement.style;
    if (notchHeight == null) root.removeProperty('--notch-h');
    else root.setProperty('--notch-h', `${notchHeight}px`);
  }, [notchHeight]);

  useEffect(() => {
    if (!failed) return;
    const id = window.setTimeout(() => setFailed(null), 6000);
    return () => window.clearTimeout(id);
  }, [failed]);

  // The project picked in the menu, while it's still one; the menu needs two to choose from.
  const projects = useMemo(() => feed?.projects ?? [], [feed]);
  const picking = projects.length > 1;
  const current = picking && projects.includes(project) ? project : ALL_PROJECTS;
  // A session's worktree is said after its project while the bar lists more than one.
  const shownProject = picking ? current : null;
  const placeOf: PlaceWords = (p, callsign) => placeWords(p, callsign, shownProject);
  const allItems = useMemo(() => feed?.items ?? [], [feed]);
  const items = useMemo(() => allItems.filter((i) => inProject(i, current)), [allItems, current]);
  const recent = useMemo(() => (feed?.recent ?? []).filter((i) => inProject(i, current)), [feed, current]);
  const snoozed = useMemo(() => (feed?.snoozed ?? []).filter((i) => inProject(i, current)), [feed, current]);
  const prs = useMemo(() => (feed?.reviews ?? []).filter((r) => current === ALL_PROJECTS || r.project === current), [feed, current]);
  const todos = useMemo(() => (feed?.todos ?? []).filter((t) => current === ALL_PROJECTS || t.project === current), [feed, current]);
  const due = useMemo(() => (feed?.due ?? []).filter((t) => current === ALL_PROJECTS || t.project === current), [feed, current]);
  const todoLists = useMemo(() => ({ due, ready: todos }), [due, todos]);
  // What waits on you in your order (`[queue] order`): the notch goes through it and counts by it.
  const order = queueKinds(feed?.queueOrder);
  const waits = useMemo(() => projectWaits(allItems, projects), [allItems, projects]);
  const others = useMemo(() => elsewhereWaits(waits, projects, current), [waits, projects, current]);
  const works = useMemo(() => atWork(items), [items]);
  const groups = useMemo(() => lineGroups(notchRows(items, prs, { due, ready: [] }, order, !!feed?.queueNewest)), [items, prs, due, order, feed?.queueNewest]);

  // Docked in the notch, the session shown under the line (NotchSession.tsx), in place of the
  // peek: which one, what it works through, and its keys.
  const listenings = useMemo(() => feed?.listenings ?? [], [feed]);
  const onBar = useMemo(() => new Set([...allItems, ...(feed?.recent ?? []), ...(feed?.snoozed ?? []), ...listenings].map((i) => i.key)), [allItems, feed, listenings]);
  const stage = useNotchStage(items, prs, todoLists, (key) => onBar.has(key) || prs.some((r) => r.key === key) || [...due, ...todos].some((t) => todoRowKey(t.id) === key), notch !== null, order, !!feed?.queueNewest);
  // A key held to talk, or a listening session's cue (said.ts): under the line while nothing
  // else is there, without the keyboard, which stays with whatever you're in.
  const { said, dismiss: dismissSaid } = useSaid(feed?.listenings);
  const saying = stage.open ? null : said;
  // The meeting counted down to before its offer (meetings.rs `counting_down`), and whether a
  // click on its countdown asked for its offer early (`early`, its id): then it's offered here as
  // if it were on offer, until it is, or it's answered, or (docked) the pointer leaves it.
  const soon = feed?.meetingSoon ?? null;
  const [early, setEarly] = useState<string | null>(null);
  const asked: MeetingOffer | null = soon && early === soon.id ? soon : null;
  const askSoon = () => {
    if (!soon) return;
    // Docked, its card goes where a session would: one shown there is put away for it.
    stage.close();
    setEarly((was) => (was === soon.id ? null : soon.id));
  };
  // The meeting on offer (meetings.rs): in the same place, ahead of what's said, until answered,
  // or tucked away in this notch (still offered in the other windows).
  const [tucked, setTucked] = useState<string | null>(null);
  const offered = feed?.meeting && feed.meeting.id !== tucked ? feed.meeting : null;
  const meeting = asked ?? (notch ? offered : (feed?.meeting ?? null));
  const offering = stage.open ? null : meeting;
  const closeOffering = () => {
    if (asked) setEarly(null);
    else if (feed?.meeting) setTucked(feed.meeting.id);
  };
  const hearing = hearingSays(feed?.listenings);
  // The shortcut that goes through what waits on you, docked in the notch: the notch opens on the
  // session that waits (or puts it away), and with nothing waiting, on the end of what waits,
  // which says so, even with sessions running, where a click on the notch would open one. The
  // waiting window is for a bar that isn't docked.
  const pressNow = useLatest(stage.workThrough);
  const dockedNow = useLatest(notch !== null);
  useEffect(
    () =>
      onWaitingShortcut(() => {
        if (dockedNow.current) pressNow.current();
        else void showWaiting();
      }),
    [pressNow, dockedNow],
  );
  // The session the peek shows, or the notch: it's marked on the line.
  const shownKey = notch ? (stage.open && stage.kind !== 'end' ? stage.key : null) : peeked.key;

  // What the floating bar's line has room for: what's left of the bar's own beside the rest of it.
  // Across the notch it has the notch's width (Notch.tsx).
  const lineRoom = useCallback((drawn: number) => floatingRoom(window.screen.availWidth) - ((hud.current?.getBoundingClientRect().width ?? drawn) - drawn), []);

  // The window follows the bar's size: after every render, since WebKit holds back resize
  // notifications while the window is hidden, and on resizes renders don't cause (fonts).
  const reported = useRef('');
  const report = useCallback(() => {
    const r = hud.current?.getBoundingClientRect();
    if (!r) return;
    const size = [Math.ceil(r.width) + 2 * MARGIN, Math.ceil(r.height) + 2 * MARGIN];
    if (size.join('x') === reported.current) return;
    reported.current = size.join('x');
    void fitBar(size[0], size[1]);
  }, []);
  useLayoutEffect(report);
  useEffect(() => {
    if (!hud.current) return;
    const observer = new ResizeObserver(report);
    observer.observe(hud.current);
    return () => observer.disconnect();
  }, [report]);

  const stopHover = () => {
    if (hoverTimer.current != null) window.clearTimeout(hoverTimer.current);
    hoverTimer.current = null;
    hoverFor.current = null;
  };

  /** Where a session is in the window, for the peek to open by. */
  const rectOf = (el: Element | null): PillRect | null => {
    if (!el) return null;
    const r = el.getBoundingClientRect();
    return { x: r.left, y: r.top, w: r.width, h: r.height };
  };

  /** The pointer came onto a session or moved on it: after a moment the peek shows it,
   *  sooner when the peek is already up. While you're typing in the peek, it stays on its session.
   *  Only a pointer that moved points at one: as sessions come and go the line shifts, and
   *  the one that slides under a still pointer doesn't take the peek. */
  const hover = (i: BarItem, e: PointerEvent<HTMLElement>) => {
    // One pressed is on its way to a click or a drag, not a look. Docked, there's no peek: a
    // click shows the session in the notch.
    if (e.buttons & 1 || notch) return;
    const at = pointerAt.current;
    if ((at && at.x === e.screenX && at.y === e.screenY) || hoverFor.current === i.key) return;
    stopHover();
    const p = peekedNow.current;
    if (p.key === i.key || (p.engaged && p.key)) return;
    const el = e.currentTarget;
    hoverFor.current = i.key;
    hoverTimer.current = window.setTimeout(
      () => {
        hoverTimer.current = null;
        hoverFor.current = null;
        // A hover has nowhere to say a peek didn't open; the next hover asks again.
        void peekOpen(i.key, rectOf(el)).catch(() => {});
      },
      p.key ? PEEK_SWITCH_MS : PEEK_AFTER_MS,
    );
  };

  /** The peek with the keyboard, ready to answer the session, or with `rename` to change its
   *  name; docked, the notch opens on it. */
  const reply = (i: BarItem, rename = false) => {
    stopHover();
    if (notch) return stage.show(i.key, rename);
    const el = hud.current?.querySelector(`[data-key="${CSS.escape(i.key)}"]`) ?? null;
    peekOpen(i.key, rectOf(el), true, rename).catch((e: unknown) => setFailed({ about: i.key, message: errorText(e) }));
  };

  /** Opens a session where it lives (open.ts), or with `target` another of its worktree's
   *  targets. A session on another device has nothing
   *  to open here (its feed has no open target, peerfeed.rs `shareable`): it shows in Codealong,
   *  where its panel reads it from that device. */
  const open = (i: BarItem | BarRecent | BarSnoozed, target = i.openTarget) => {
    stopHover();
    if (!target) {
      reveal(i);
      return;
    }
    const w = target === i.openTarget ? { laneId: i.laneId, target, listed: i.target } : { laneId: i.laneId, target };
    openWhere(w, {
      report: { error: (message) => setFailed({ about: i.key, message }), info: (message) => setFailed({ about: i.key, message, tone: 'info' }) },
      from: 'panel',
      before: () => {
        if (peekedNow.current.key) void peekHide();
        // The keyboard goes back before the session's own app comes forward.
        stage.close();
      },
    });
  };

  /** Puts the peek and the notch's session away, for Codealong's window to come forward. */
  const away = () => {
    stopHover();
    if (peekedNow.current.key) void peekHide();
    stage.close();
  };

  /** Shows the session in Codealong's window: what a click on it, or on an item in the bar's
   *  menus, does. */
  const reveal = (i: Pick<BarItem, 'laneId' | 'key'>) => {
    away();
    void showMain({ kind: 'session', laneId: i.laneId, key: i.key });
  };
  // A view's keys, while the notch's session has the keyboard.
  useViewKeys(away);

  /** What picking a session from one of the bar's menus does: it shows in Codealong's window, or,
   *  docked, in the notch, as a click on it on the line has it. */
  const pick = (i: BarItem | BarRecent) => (notch ? stage.show(i.key) : reveal(i));

  /** A click on a session shows it in Codealong, as a click on its row there selects it; a
   *  double-click opens it where it lives. The first click waits for a second, so a double-click
   *  doesn't bring Codealong forward on its way. Docked, a click shows it in the notch at once,
   *  as a click on a row shows its panel, and a click on the one shown puts it away. */
  const clickSession = (i: BarItem, e: MouseEvent<HTMLButtonElement>) => {
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
    clickTimer.current = null;
    stopHover();
    const p = press.current;
    press.current = null;
    if (p?.dragged) return;
    if (e.detail >= 2) {
      open(i);
      return;
    }
    if (notch) {
      stage.toggle(i.key);
      return;
    }
    clickTimer.current = window.setTimeout(() => {
      clickTimer.current = null;
      reveal(i);
    }, CLICK_WAIT_MS);
  };

  /** A click on the pill of a session that's hearing: docked, it shows in the notch, and a click
   *  on that of the one shown puts it away; floating, it shows in Codealong's window. */
  const clickHearing = (l: BarListening) => {
    // Its session is still being started: there's nothing to show yet.
    if (!l.key) return;
    stopHover();
    if (notch) stage.toggle(l.key);
    else reveal(l);
  };

  const pressSession = (i: BarItem, e: PointerEvent<HTMLElement>) => {
    press.current = e.button === 0 ? { key: i.key, x: e.screenX, y: e.screenY, dragged: false } : null;
  };

  /** A session moved far enough with the button down comes off the bar: its card follows
   *  the pointer onto the desktop, pinned where you let go, or put back if that's on the bar. */
  const dragSession = (i: BarItem, e: PointerEvent<HTMLElement>) => {
    const p = press.current;
    if (!p || p.key !== i.key || p.dragged || !(e.buttons & 1) || Math.abs(e.screenX - p.x) + Math.abs(e.screenY - p.y) < DRAG_AFTER) return;
    p.dragged = true;
    stopHover();
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
    clickTimer.current = null;
    if (peekedNow.current.key) void peekHide();
    stage.close();
    setDragging(i.key);
    dragToDesktop({ ref: 'session', key: i.key }).catch((err: unknown) => {
      setDragging(null);
      setFailed({ about: i.key, message: errorText(err) });
    });
  };

  /** Snoozing or waking takes the sessions off the bar or puts them back; the peek goes away
   *  from a session leaving it. */
  const snoozeDone = (keys: string[]) => (act: Promise<void>) => {
    const p = peekedNow.current.key;
    if (p && keys.includes(p)) void peekHide();
    // Several leave the bar at once: the notch closes rather than go on to one of them.
    if (stage.key && keys.includes(stage.key)) stage.close();
    act.catch(failedOn());
  };

  /** Marks sessions seen: they go at once, and come back with why if the engine can't. */
  const markSeen = (keys: string[]) => {
    if (stage.key && keys.includes(stage.key)) stage.close();
    seenAhead(keys).catch(failedOn());
  };

  /** A session's menu, as every window has it (menus.ts). The feed has only what the
   *  bar shows, so the rest of the session is asked of the engine as the menu opens. */
  const sessionMenu = (i: BarItem) => {
    const report: Report = {
      error: (message) => setFailed({ about: i.key, message }),
      info: (message) => setFailed({ about: i.key, message, tone: 'info' }),
    };
    const spec = sessionAt(i.key).then((at): MenuSpec => {
      if (!at) return [{ label: `${i.title} is no longer on the board`, run: () => {}, enabled: false }];
      setApps(at.apps);
      return menus.sessionMenu(at.lane, at.session, {
        report,
        open: (_, target) => open(i, target),
        terminal: at.apps.terminal,
        heading: true,
        reveal: () => reveal(i),
        reply: () => reply(i),
        rename: () => reply(i, true),
        editors: { apps: at.apps, icons },
        desktop: onDesktop,
        // The peek goes with a session that leaves the bar; the notch goes on to the next.
        left: (done) => {
          if (peekedNow.current.key === i.key) void peekHide();
          stage.left(i.key, done);
        },
      } satisfies menus.CanIn<'bar'>);
    });
    void popup(spec).catch(failedOn(i.key));
  };

  /** Shows what went wrong, with the session it's about when it's about one. */
  const failedOn = (about?: string) => (e: unknown) => setFailed({ about, message: errorText(e) });

  /** What a count of sessions lists: each to pick, and what can be done to them all at once. */
  const sessionsMenu = (group: Group | 'top', folded: BarItem[], e: MouseEvent<HTMLButtonElement>) => {
    const menu: MenuSpec = folded.map((i) => ({ label: `${i.title} · ${placeOf(i.project, i.callsign)}`, checked: i.key === shownKey || undefined, run: () => pick(i) }));
    const keys = folded.map((i) => i.key);
    if (group !== 'working') menu.push('separator');
    if (group === 'unread') menu.push({ label: 'Mark these as seen', run: () => markSeen(keys) });
    if (group !== 'working') menu.push(snoozeMenu(keys, Date.now(), { label: 'Snooze these', onDone: snoozeDone(keys) }));
    void popup(menu, below(e));
  };

  /** Wakes a snoozed session and opens it: you're taking it up now, so it doesn't come back later.
   *  The engine hears the wake before the open's mark seen, which comes once the session is open. */
  const wakeAndOpen = (i: BarSnoozed) => {
    snoozeAhead([i.key], null).catch(failedOn(i.key));
    open(i);
  };

  const snoozedMenu = (e: MouseEvent<HTMLButtonElement>) => {
    const t = Date.now();
    const terminal = feed?.terminal ?? 'Terminal';
    const menu: MenuSpec = snoozed.map((i) => ({
      label: `${i.title} · ${placeOf(i.project, i.callsign)} · until ${snoozedWords(i, t)}`,
      items: [
        { label: 'Open in main window', run: () => reveal(i) },
        { label: i.target?.label ?? openWords(i.openTarget, i.terminal ?? terminal), run: () => wakeAndOpen(i) },
        'separator',
        { label: 'Wake now', run: () => snoozeDone([i.key])(snoozeAhead([i.key], null)) },
        snoozeMenu([i.key], t, { label: 'Snooze instead', onDone: snoozeDone([i.key]) }),
      ],
    }));
    if (snoozed.length > 1) {
      const keys = snoozed.map((i) => i.key);
      menu.push('separator', { label: 'Wake all', run: () => snoozeDone(keys)(snoozeAhead(keys, null)) });
    }
    void popup(menu, below(e));
  };

  const recentMenu = (e: MouseEvent<HTMLButtonElement>) => {
    void popup(
      recent.map((i) => ({ label: `${i.title} · ${placeOf(i.project, i.callsign)} · ${ago(i.since, now)}`, run: () => pick(i) })),
      below(e),
    );
  };

  /** PRs that wait on you: docked in the notch, the one PR opens under the line, as a
   *  session does, and several drop a menu to pick from; floating, it shows
   *  the PR in the waiting window. */
  const prsMenu = (list: BarReview[]) => (e: MouseEvent<HTMLButtonElement>) => {
    const to = (p: BarReview) => (notch ? stage.show(p.key) : void showWaiting({ key: p.key }));
    if (list.length === 1) {
      if (notch) stage.toggle(list[0].key);
      else to(list[0]);
      return;
    }
    void popup(
      list.map((p) => ({ label: reviewLabel(p, placeOf), checked: p.key === shownKey || undefined, run: () => to(p) })),
      below(e),
    );
  };

  /** Opens the quick panel ready to start a session for a todo: its prompt, in its worktree. */
  const startTodo = (t: BarTodo) => void showQuick({ todo: t.id, project: t.project || null });

  /** A todo picked: in the notch its card under the line, to start it from there;
   *  on the floating bar the quick panel, ready to start it. */
  const toTodo = (t: BarTodo) => (notch ? stage.show(todoRowKey(t.id)) : startTodo(t));

  const todosMenu = (list: BarTodo[]) => (e: MouseEvent<HTMLButtonElement>) => {
    void popup(
      [
        ...list.map((t) => ({ label: todoLabel(t, placeOf), checked: todoRowKey(t.id) === shownKey || undefined, run: () => toTodo(t) })),
        'separator',
        { label: 'Show todos in main window', run: () => void showMain({ kind: 'todo', id: list[0].id }) },
      ],
      below(e),
    );
  };

  /** A click on todos: the only one, or in the notch the first, the way into working
   *  through them as the queue goes (⌘] on from there); else their menu. */
  const openTodos = (list: BarTodo[]) => (e: MouseEvent<HTMLButtonElement>) => {
    if (notch) stage.toggle(todoRowKey(list[0].id));
    else if (list.length === 1) startTodo(list[0]);
    else todosMenu(list)(e);
  };

  const pickProject = (name: string) => {
    setProject(name);
    writeStored(BAR_PROJECT_KEY, asText, name);
  };

  const projectMenu = (e: MouseEvent<HTMLButtonElement>) => {
    const item = (name: string): MenuAction => {
      const w = waits[name];
      const said = [w?.needs ? `${w.needs} ${w.needs === 1 ? 'needs' : 'need'} you` : '', w?.unread ? `${w.unread} finished` : ''].filter(Boolean);
      return { label: [name, ...said].join(' · '), checked: name === current, run: () => pickProject(name) };
    };
    setProjectMenuOpen(true);
    void popup([...projects.map(item), 'separator', item(ALL_PROJECTS)], below(e)).finally(() => setProjectMenuOpen(false));
  };

  const barMenu = () => {
    const unread = items.filter((i) => i.group === 'unread');
    void popup([
      { label: 'Show Codealong', run: () => void showMain() },
      ...(unread.length ? [{ label: 'Mark all as seen', run: () => markSeen(unread.map((i) => i.key)) }] : []),
      'separator',
      ...(docked ? [{ label: 'Keep the notch open', checked: keepOpen, run: () => pinOpen(!keepOpen) }] : []),
      docked ? { label: 'Float the bar instead', run: () => void setBarMode('floating') } : { label: 'Put the bar in the notch', run: () => void setBarMode('notch') },
      { label: 'Move it to the menu bar', run: () => void setBarMode('menubar') },
      { label: docked ? 'Hide the bar' : 'Hide floating bar', run: () => void setBarMode('off') },
    ]);
  };

  /** What pointing at, clicking and dragging something on the line does. */
  const sessionActs = (i: BarItem): RowActs => ({
    onClick: (e) => clickSession(i, e),
    onContextMenu: (e) => {
      e.preventDefault();
      e.stopPropagation();
      sessionMenu(i);
    },
    onPointerDown: (e) => pressSession(i, e),
    onPointerEnter: (e) => hover(i, e),
    onPointerMove: (e) => {
      dragSession(i, e);
      hover(i, e);
    },
    onPointerLeave: stopHover,
  });
  /** A PR or a todo opens on a click; a right-click lists it with the rest of its kind. */
  const opensActs = (pick: (e: MouseEvent<HTMLButtonElement>) => void, list: (e: MouseEvent<HTMLButtonElement>) => void): RowActs => ({
    onClick: pick,
    onContextMenu: (e) => {
      e.preventDefault();
      e.stopPropagation();
      list(e);
    },
  });
  const lineActs: LineActs = {
    of: (row: NotchRow) => {
      if (row.kind === 'session') return sessionActs(row.item);
      if (row.kind === 'todo') return opensActs(openTodos([row.todo]), todosMenu(due));
      return opensActs(prsMenu([row.review]), prsMenu(prs.filter((p) => !!p.merge === !!row.review.merge)));
    },
    more: (kind: LineKind, folded, e) => {
      if (kind === 'due') todosMenu(folded.flatMap((r) => (r.kind === 'todo' ? [r.todo] : [])))(e);
      else if (kind === 'reviews' || kind === 'firstReviews' || kind === 'merges') prsMenu(folded.flatMap((r) => (r.kind === 'review' ? [r.review] : [])))(e);
      else sessionsMenu(kind, folded.flatMap((r) => (r.kind === 'session' ? [r.item] : [])), e);
    },
    works: (folded, e) => {
      e.preventDefault();
      e.stopPropagation();
      sessionsMenu('working', folded, e);
    },
  };

  // The sessions that are hearing go first, whatever project the bar shows: what's being heard
  // is never out of sight.
  const hears = listenings.map((l) => <ListeningPill key={`hearing-${l.key}`} listening={l} peeked={shownKey === l.key} onOpen={() => clickHearing(l)} />);
  const known: { key: string; title: string; emblem?: Emblem }[] = [...allItems, ...(feed?.recent ?? []), ...(feed?.snoozed ?? []), ...(feed?.reviews ?? []), ...[...(feed?.due ?? []), ...(feed?.todos ?? [])].map((t) => ({ key: todoRowKey(t.id), title: t.title }))];
  const about = failed?.about ? known.find((i) => i.key === failed.about) : undefined;
  const noted = failed && <NotePill message={failed.message} tone={failed.tone ?? 'error'} of={about} onDismiss={() => setFailed(null)} />;
  const asides = [snoozed.length, recent.length, todos.length].some((n) => n > 0) && (
    <span className="ca-hud-asides">
      {snoozed.length > 0 && <SnoozedCount items={snoozed} now={now} onOpen={snoozedMenu} />}
      {recent.length > 0 && <RecentCount items={recent} now={now} onOpen={recentMenu} />}
      {todos.length > 0 && <ReadyCount todos={todos} shown={todos.some((t) => todoRowKey(t.id) === shownKey)} onOpen={openTodos(todos)} onMenu={todosMenu(todos)} />}
    </span>
  );
  // In the line's place, until the engine's first scan has finished (its feed has no sessions
  // yet), and with nothing on the bar at all.
  const quiet = groups.length === 0 && works.length === 0;
  const instead = !feed || feed.loading ? 'Reading sessions…' : quiet && !asides && listenings.length === 0 ? (current === ALL_PROJECTS ? 'No agents running' : `No agents running in ${current}`) : null;
  const line = instead ? (
    <span className="ca-hud-note">{instead}</span>
  ) : (
    <QueueLine groups={groups} works={works} look={notch ? 'open' : 'row'} roomFor={notch ? undefined : lineRoom} now={now} shownKey={shownKey} draggedKey={dragging} acts={lineActs} />
  );

  const projectIcons = useMemo(() => new Map(Object.entries(feed?.projectIcons ?? {})), [feed?.projectIcons]);

  if (notch) {
    return (
      <ProjectShown.Provider value={shownProject}>
        <ProjectIcons.Provider value={projectIcons}>
        <NotchShell
          notch={notch}
          logoStatus={logoStatus}
          moment={moment}
          groups={groups}
          works={works.length}
          asides={asides}
          names={instead ? null : <LineNames groups={groups} works={works} now={now} draggedKey={dragging} acts={lineActs} />}
          screen={{ w: window.screen.availWidth, h: window.screen.height }}
          zoom={feed?.zoom}
          project={picking ? <ProjectButton name={current} others={others} open={projectMenuOpen} onOpen={projectMenu} /> : null}
          held={projectMenuOpen || menusUp > 0 || dragging !== null}
          session={
            stage.key && stage.kind === 'review' ? (
              <NotchReview
                prKey={stage.key}
                now={now}
                zoom={feed?.zoom}
                queue={stage.queue}
                notice={stage.notice}
                onBack={stage.back}
                keys={stage.keys}
                onKeys={stage.takeKeys}
                onShow={stage.show}
                from={stage.from}
                onReturn={stage.returnFrom}
                onClose={stage.close}
                onLeft={stage.left}
                onFailed={stage.failed}
                onGone={(key) => {
                  // One shown from a session's chip goes back to the session, saying so there.
                  if (stage.from) {
                    stage.returnFrom(key, `${key} is no longer on the board.`);
                    return;
                  }
                  stage.close();
                  setFailed({ message: `${key} no longer waits on you.` });
                }}
              />
            ) : stage.key && stage.kind === 'todo' ? (
              <NotchTodo
                todoKey={stage.key}
                now={now}
                queue={stage.queue}
                notice={stage.notice}
                onBack={stage.back}
                keys={stage.keys}
                onKeys={stage.takeKeys}
                onClose={stage.close}
                onLeft={stage.left}
                onFailed={stage.failed}
                zoom={feed?.zoom}
                onGone={(key) => {
                  stage.close();
                  setFailed({ message: `${key.slice('todo:'.length)} is no longer a todo here.` });
                }}
              />
            ) : stage.key && stage.kind === 'end' ? (
              <QueueEnd key={stage.endOpens} said={stage.ended} className="ca-notch-end" />
            ) : offering ? (
              <MeetingOffered offer={offering} look="card" onClose={closeOffering} />
            ) : saying ? (
              <SaidCard said={saying} onDismiss={dismissSaid} />
            ) : stage.key ? (
              <NotchSession
                sessionKey={stage.key}
                rename={stage.rename}
                now={now}
                zoom={feed?.zoom}
                queue={stage.queue}
                notice={stage.notice}
                onBack={stage.back}
                keys={stage.keys}
                onKeys={stage.takeKeys}
                onShow={stage.show}
                onShowPr={stage.showPr}
                onClose={stage.close}
                onNext={stage.next}
                onLeft={stage.left}
                onUnsent={stage.unsent}
                onFailed={stage.failed}
                onGone={(key, sure) => {
                  // An answer from a board still being read, or none, says nothing of it.
                  if (sure && feed && !feed.loading) stage.gone(key);
                  stage.close();
                  setFailed({ message: 'That session is no longer on the board.' });
                }}
              />
            ) : null
          }
          sessionOpen={stage.open || saying !== null || offering !== null}
          sessionEnd={stage.open ? stage.kind === 'end' : saying !== null || offering !== null}
          sessionKeys={stage.open && stage.keys}
          hearing={hearing}
          soon={soon && <MeetingSoon meeting={soon} look="notch" onOpen={askSoon} />}
          onSessionLeft={() => {
            // A meeting's offer asked for early goes with the pointer, as a session without the
            // keyboard does; one that's on offer stays until it's answered or closed.
            setEarly(null);
            stage.close();
          }}
          onPress={() => {
            if (offering) closeOffering();
            else stage.press();
          }}
          onMove={stage.close}
          keepOpen={keepOpen}
          onKeepOpen={pinOpen}
          onPopOut={() => {
            // The waiting window goes on from the session or review shown here, which the notch
            // puts away as the keyboard goes to the window; with neither, it opens as it does
            // with nothing asked (waiting.rs `open`): where it was, else on the first that waits.
            const key = stage.open && stage.kind !== 'end' ? stage.key : null;
            stage.close();
            showWaiting(key ? { key } : {}).catch(failedOn());
          }}
          onMark={() => {
            // The keyboard goes to Codealong's window with it.
            stage.close();
            void showMain();
          }}
          onMenu={barMenu}
        >
          {hears.length > 0 && <div className="ca-notch-hears">{hears}</div>}
          {line}
          {noted}
        </NotchShell>
        </ProjectIcons.Provider>
      </ProjectShown.Provider>
    );
  }

  // Floating, a divider goes before each of these. The meeting on offer goes ahead of everything,
  // and the countdown to the next while its offer isn't showing; docked, one is the card under the
  // line and the other beside the camera.
  const sections = (
    [
      ['meeting', meeting && <MeetingOffered offer={meeting} look="line" />],
      ['soon', soon && !asked && <MeetingSoon meeting={soon} look="pill" onOpen={askSoon} />],
      ['hears', hears.length > 0 && hears],
      ['line', <Fragment key="line">{line}{asides}</Fragment>],
      ['noted', noted],
    ] as [string, ReactNode][]
  ).filter(([, section]) => section);

  return (
    <ProjectShown.Provider value={shownProject}>
      <ProjectIcons.Provider value={projectIcons}>
      <div
        ref={hud}
        className="ca-hud"
        data-tauri-drag-region="deep"
        onContextMenu={(e) => {
          e.preventDefault();
          barMenu();
        }}
        // After the line's own handlers, which compare with where it was before.
        onPointerMove={(e) => {
          pointerAt.current = { x: e.screenX, y: e.screenY };
        }}
        onPointerLeave={() => {
          pointerAt.current = null;
        }}
      >
        <button
          type="button"
          className="ca-quiet is-icon ca-hud-mark"
          title={hearing ? `${hearing}\nShow Codealong` : `Show Codealong · ${LOGO_LABEL[logoStatus]}`}
          onPointerDown={(e) => {
            if (e.button === 0) drag.current = { x: e.screenX, y: e.screenY, moved: false };
          }}
          onPointerMove={(e) => {
            // The mark doubles as the bar's handle: pressing and moving drags the window.
            const d = drag.current;
            if (!d || d.moved || !(e.buttons & 1) || Math.abs(e.screenX - d.x) + Math.abs(e.screenY - d.y) < 4) return;
            d.moved = true;
            void getCurrentWindow().startDragging();
          }}
          onClick={() => {
            const moved = drag.current?.moved;
            drag.current = null;
            if (!moved) void showMain();
          }}
        >
          <MarkLive size={16} status={logoStatus} moment={moment} hearing={!!hearing} />
        </button>
        {picking && <ProjectButton name={current} others={others} open={projectMenuOpen} onOpen={projectMenu} />}
        {/* What's said takes the line's place while it shows: beside it, the bar would outgrow
            its room. */}
        {said ? <SaidLine said={said} onShow={reveal} /> : sections.map(([key, section]) => (
          <Fragment key={key}>
            <span className="ca-hud-divider" aria-hidden="true" />
            {section}
          </Fragment>
        ))}
      </div>
      </ProjectIcons.Provider>
    </ProjectShown.Provider>
  );
}
