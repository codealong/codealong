// A bot pinned to the desktop (desktop.rs `Kind::Bot`), from its menu or by dragging its face off
// the sidebar or its row out of Sessions: its face alone, floating over every window, with
// where it stands at its lower right corner, the most urgent of it and its helpers, as its face on
// the sidebar says it (bots.ts `botBadge`). While it asks you something, its open asks pop up in a
// bubble over it (under it, where there's no room above), the same tray the bot's box has
// (BotAsk.tsx `BotAskOver`), answered with a click: the card never takes the keyboard, so Write…
// takes your own words to the peek. The card follows the bot across its sessions. A click on the
// face shows its session in the peek under it (over it, low on the screen), the face staying where
// it is and the card's tail pointing at it (peek.rs `from_face`); a double-click opens it where it
// lives (the bot in the main window while it has none), dragging moves it, and its right-click
// menu is the bot's (bots.ts `botMenu`). Its window keeps the face where it is as the bubble opens
// and closes (desktop.rs `fitted`).

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type MouseEvent, type PointerEvent } from 'react';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { fitDesktop, peekFromFace, peekHide, showMain, unpinFromDesktop, type PillRect } from '../api';
import { CLICK_WAIT_MS } from '../bar';
import { botBadge, botMenu, noSessionWords, type BotBadge } from '../bots';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { sessionHomes } from '../lanes';
import { openWhere, where } from '../open';
import { useLatest } from '../latest';
import { errorText, type Report } from '../report';
import { autoSnooze, snoozeMenu } from '../snooze';
import type { BotItem, DesktopFeed, Lane, PeekShown, Session } from '../types';
import { BotAskOver } from './BotAsk';
import { botStands } from './SideBots';
import { cx, Icon, SessionEmblem, STATUS_WORD, StatusGlyph } from './primitives';

/** Room around the card for its shadow, as every desktop card has (DesktopPin.tsx). */
const MARGIN = 12;
/** The face's size, in points. */
export const FACE = 48;
/** How far the pointer moves with the button down before it drags the card rather than clicks it. */
const DRAG_AFTER = 4;
/** Room left between the bubble and the edge of the screen. */
const GAP = 16;

/** Which way the bubble goes from the face: over it or under it, and out to its left or right. */
export interface Way {
  up: boolean;
  left: boolean;
}

/** The part of the screen windows may use, in the page's screen coordinates (y down). */
export interface Room {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** Which way a bubble `height` tall goes from a face whose middle is at `at` on the screen: over
 *  it while there's room for it there (or more room than under it), and out toward the middle of
 *  the screen, so a face near its right edge has the bubble out to its left. */
export function bubbleWay(at: { x: number; y: number }, height: number, room: Room): Way {
  const above = at.y - FACE / 2 - room.top;
  const below = room.top + room.height - (at.y + FACE / 2);
  return { up: above >= height + GAP || above >= below, left: at.x > room.left + room.width / 2 };
}

const sameWay = (a: Way, b: Way) => a.up === b.up && a.left === b.left;

/** The screen this window is on, as the page has it. */
function screenRoom(): Room {
  const s = window.screen as Screen & { availLeft?: number; availTop?: number };
  return { left: s.availLeft ?? 0, top: s.availTop ?? 0, width: s.availWidth, height: s.availHeight };
}

/** Where an element is in the window, for the peek to open by. */
function rectOf(el: Element): PillRect {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, w: r.width, h: r.height };
}

/** What its face says: where it stands, and what a click does. */
function tooltip(bot: BotItem | undefined, title: string | null, own: Session | undefined, badge: BotBadge, now: number): string {
  if (!bot) return `${title ?? 'A bot'} is gone: right-click to take it off the desktop`;
  const stands = own ? botStands(own, badge, now) : noSessionWords(bot, now);
  const does = own ? 'Click to read and answer it, double-click to open it' : 'Click to show it in Codealong';
  return [bot.name, stands, does].join('\n');
}

export interface DesktopBotProps {
  feed: DesktopFeed;
  /** The feed's lanes, with what the windows changed ahead of the engine (ahead.ts). */
  lanes: Lane[];
  now: number;
  /** The session the peek shows, which rings the face while it's the bot's. */
  peeked: PeekShown;
  /** What's on the desktop, for its menu. */
  onDesktop: ReadonlySet<string>;
}

/** The window around a bot's face (desktop.rs `fitted`): it takes the card's size after every
 *  render, and on resizes renders don't cause (a picture loading), keeping the face where it is on
 *  the screen; and which way the bubble goes as it pops up (`bubbleWay`), from where the face is on
 *  the screen then, before the window has moved for it: its middle as last kept (`saved`, as the
 *  engine kept it, before this page has measured itself). A new card asking as it first shows has
 *  kept none, and its window keeps its top edge as it first takes its size: the face is taken to
 *  be at its top. The window isn't sized to the bubble until it's turned the way
 *  it goes: sized for the other way first, near the screen's edge it would be pushed back onto the
 *  screen, and the face with it, and kept there. */
function useFaceWindow(asking: boolean, saved: [number, number] | null) {
  const root = useRef<HTMLDivElement>(null);
  const face = useRef<HTMLDivElement>(null);
  const bubble = useRef<HTMLDivElement>(null);
  const [way, setWay] = useState<Way>({ up: true, left: true });
  const wayNow = useLatest(way);
  const kept = useRef<[number, number] | null>(null);
  // Until it has measured itself, the point the window kept last, as the engine has it: a card
  // put back after a relaunch, with its bubble still up, has its face under the bubble.
  const savedNow = useLatest(saved);
  const wasAsking = useRef(false);
  // The way the bubble is turning, until a render has turned it.
  const turning = useRef<Way | null>(null);
  useLayoutEffect(() => {
    const opened = asking && !wasAsking.current;
    wasAsking.current = asking;
    if (!opened) return;
    const f = face.current?.getBoundingClientRect();
    const at = kept.current ?? savedNow.current ?? [f ? f.left + f.width / 2 : 0, MARGIN + FACE / 2];
    const next = bubbleWay({ x: window.screenX + at[0], y: window.screenY + at[1] }, bubble.current?.offsetHeight ?? 0, screenRoom());
    if (sameWay(next, wayNow.current)) return;
    turning.current = next;
    setWay(next);
  }, [asking, wayNow, savedNow]);
  // Declared before the report, so it runs first in the render that turned the bubble.
  useLayoutEffect(() => {
    if (turning.current && sameWay(turning.current, way)) turning.current = null;
  }, [way]);

  const reported = useRef('');
  const report = useCallback(() => {
    if (turning.current) return;
    const r = root.current?.getBoundingClientRect();
    const f = face.current?.getBoundingClientRect();
    if (!r || !f) return;
    const size = [Math.ceil(r.width) + 2 * MARGIN, Math.ceil(r.height) + 2 * MARGIN];
    const keep: [number, number] = [Math.round(f.left + f.width / 2), Math.round(f.top + f.height / 2)];
    const line = [...size, ...keep].join('x');
    if (line === reported.current) return;
    reported.current = line;
    kept.current = keep;
    void fitDesktop(size[0], size[1], keep);
  }, []);
  useLayoutEffect(report);
  useEffect(() => {
    if (!root.current) return;
    const observer = new ResizeObserver(report);
    observer.observe(root.current);
    return () => observer.disconnect();
  }, [report]);
  return { root, face, bubble, way };
}

/** The face itself: its picture or emoji, or a robot for a bot with none, and where it stands at
 *  its corner. */
function Face({ bot, badge }: { bot: BotItem | undefined; badge: BotBadge }) {
  const face = bot?.face?.picture || bot?.face?.emoji ? bot.face : null;
  return (
    <>
      {face && bot ? <SessionEmblem emblem={face} of={bot.id} size={FACE} /> : <Icon name="robot" size={FACE * 0.6} className="ca-deskbot-robot" />}
      <span className="ca-deskbot-badge" aria-hidden="true">
        <StatusGlyph status={badge} size={12} title="" />
      </span>
    </>
  );
}

export function DesktopBot({ feed, lanes, now, peeked, onDesktop }: DesktopBotProps) {
  const bot = feed.bots[0];
  const homes = sessionHomes(lanes);
  const own = bot?.session ? homes.get(bot.session) : undefined;
  const helpers = [...homes.values()].filter((p) => p.session.key !== own?.session.key).map((p) => p.session);
  const badge = botBadge(own?.session ?? { status: 'stopped' }, helpers);
  const asking = bot?.archivedAt == null && !!bot?.asks?.length && own?.session.snoozedUntil == null;

  const { root, face, bubble, way } = useFaceWindow(asking, feed.keep);
  const drag = useRef<{ x: number; y: number; moved: boolean } | null>(null);
  const clickTimer = useRef<number | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const said: Report = { error: setFailed, info: setFailed };
  const fail = (e: unknown) => setFailed(errorText(e));
  useEffect(() => {
    if (!failed) return;
    const id = window.setTimeout(() => setFailed(null), 6000);
    return () => window.clearTimeout(id);
  }, [failed]);
  useEffect(() => () => {
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
  }, []);

  const remove = () => void unpinFromDesktop(feed.pin).catch(fail);
  const show = () => {
    if (bot) showMain({ kind: 'bot', id: bot.id }).catch(fail);
  };
  /** Shows its session in the peek, its tail at the face, ready to answer; clicked again
   *  (`toggle`), puts it away. With none, the bot in Codealong. */
  const peek = (toggle: boolean) => {
    const el = face.current;
    if (!own || !el) return show();
    if (toggle && peeked.key === own.session.key) void peekHide();
    else peekFromFace(own.session.key, rectOf(el)).catch(fail);
  };
  /** Where it lives: its session's terminal or app, or Codealong. */
  const open = () => {
    const target = own?.session.openTarget;
    if (own && target) openWhere(where(own.lane, target), { report: said, from: 'panel' });
    else if (own) void showMain({ kind: 'session', laneId: own.lane.id, key: own.session.key }).catch(fail);
    else show();
  };

  const snooze =
    own && !own.session.archived
      ? snoozeMenu([own.session.key], now, {
          until: own.session.snoozedUntil,
          forRoom: own.session.snoozedForRoom,
          wake: own.session.snoozedWake,
          auto: autoSnooze(own.session, own.lane.pr, now),
          onDone: (act) => void act.catch(fail),
        })
      : undefined;
  const menu = (): MenuSpec => (bot ? botMenu(bot, said, undefined, undefined, { desktop: new Set([...onDesktop, `bot:${bot.id}`]), show, snooze }) : [{ label: 'Remove from desktop', run: remove }]);
  const onContextMenu = (e: MouseEvent) => {
    e.preventDefault();
    void showContextMenu(menu()).catch(fail);
  };

  // The face is the handle: pressing and moving drags the window, a press without moving clicks it.
  const onPointerDown = (e: PointerEvent) => {
    if (e.button === 0) drag.current = { x: e.screenX, y: e.screenY, moved: false };
  };
  const onPointerMove = (e: PointerEvent) => {
    const d = drag.current;
    if (!d || d.moved || !(e.buttons & 1) || Math.abs(e.screenX - d.x) + Math.abs(e.screenY - d.y) < DRAG_AFTER) return;
    d.moved = true;
    void getCurrentWindow().startDragging();
  };
  const onClick = (e: MouseEvent) => {
    const moved = drag.current?.moved;
    drag.current = null;
    if (moved) return;
    if (clickTimer.current != null) window.clearTimeout(clickTimer.current);
    clickTimer.current = null;
    // The second click of a double-click: where it lives. The peek goes if the first opened it.
    if (e.detail >= 2) {
      if (peeked.key) void peekHide();
      open();
      return;
    }
    clickTimer.current = window.setTimeout(() => {
      clickTimer.current = null;
      peek(true);
    }, CLICK_WAIT_MS);
  };

  return (
    <div ref={root} className={cx('ca-deskbot', way.up ? 'is-up' : 'is-down', way.left ? 'is-left' : 'is-right')} onContextMenu={onContextMenu}>
      {bot && asking && (
        <div ref={bubble} className="ca-deskbot-bubble">
          <BotAskOver bot={bot} session={own?.session ?? null} now={now} compact choicesOnly onWrite={() => peek(false)} />
        </div>
      )}
      <div
        ref={face}
        className={cx('ca-deskbot-face', !(bot?.face?.picture || bot?.face?.emoji) && 'is-plain', !bot && 'is-gone')}
        role="button"
        aria-label={bot ? `${bot.name}, ${own?.session.snoozedUntil != null && badge === 'idle' ? 'snoozed' : STATUS_WORD[badge].toLowerCase()}` : (feed.title ?? 'A bot')}
        title={tooltip(bot, feed.title, own?.session, badge, now)}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onClick={onClick}
      >
        <Face bot={bot} badge={badge} />
      </div>
      {failed && (
        <button type="button" className="ca-desk-note" role="alert" title={failed} onClick={() => setFailed(null)}>
          {failed}
        </button>
      )}
    </div>
  );
}
