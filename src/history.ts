// The places you looked at in a window, in order, for going back to the one before and
// forward again (⌃- and ⌃⇧-, as in VS Code). It works as a browser's history does: looking at a
// session from somewhere back in the list drops what was ahead.

import { useCallback, useEffect, useRef } from 'react';
import { chordPressed } from './platform';
import { useStored, type Codec } from './stored';

export interface History {
  /** Session keys and encoded stops, oldest first. */
  keys: string[];
  /** The one you're on, or were on last; -1 with none. */
  at: number;
}

export const NO_HISTORY: History = { keys: [], at: -1 };
/** As many as a long day's worth; the oldest go first. */
const LIMIT = 100;
/** A session counts as looked at once its conversation has shown this long, so the ones passed
 *  over on the way down a list aren't stops on the way back. */
export const DWELL_MS = 1000;
/** Explicit board switches settle quickly (still past a mount frame, fast enough for quick clicks). */
export const BOARD_DWELL_MS = 250;

export type HistoryBoardLayout = 'map' | 'kanban' | 'canvas';

/** A card or list item in its original view and project. A schedule can show a session under it. */
export interface PageStop {
  kind: 'page';
  view: 'queue' | 'prs' | 'todo' | 'schedules' | 'dashboards' | 'team';
  project: string;
  key: string | null;
  sessionKey: string | null;
}

export type HistoryStop =
  | PageStop
  | { kind: 'session'; key: string }
  | { kind: 'board'; boardId: string; layout: HistoryBoardLayout; sessionKey: string | null };

/** Encodes a Board view stop for the history stack (optionally with a selected session on it). */
export function boardHistoryStop(boardId: string, layout: HistoryBoardLayout, sessionKey?: string | null): string {
  return sessionKey ? `board:${boardId}:${layout}|${sessionKey}` : `board:${boardId}:${layout}`;
}

/** Keep the existing string stack. Names and keys can contain any of the separators in a board stop. */
export function pageHistoryStop(view: PageStop['view'], project: string, key: string | null, sessionKey: string | null = null): string {
  return `page:${JSON.stringify([view, project, key, sessionKey])}`;
}

function parsePage(raw: string): PageStop | null {
  try {
    const parts: unknown = JSON.parse(raw.slice('page:'.length));
    if (!Array.isArray(parts) || parts.length !== 4) return null;
    const [view, project, key, sessionKey] = parts;
    if (view !== 'queue' && view !== 'prs' && view !== 'todo' && view !== 'schedules' && view !== 'dashboards' && view !== 'team') return null;
    if (typeof project !== 'string' || (key !== null && typeof key !== 'string') || (sessionKey !== null && typeof sessionKey !== 'string')) return null;
    return { kind: 'page', view, project, key, sessionKey };
  } catch {
    return null;
  }
}

/** Plain keys and board stops from before page history still work. */
export function parseHistoryStop(raw: string): HistoryStop {
  if (raw.startsWith('page:')) return parsePage(raw) ?? { kind: 'session', key: raw };
  if (!raw.startsWith('board:')) return { kind: 'session', key: raw };
  const body = raw.slice('board:'.length);
  const pipe = body.indexOf('|');
  const head = pipe >= 0 ? body.slice(0, pipe) : body;
  const sessionKey = pipe >= 0 ? body.slice(pipe + 1) || null : null;
  const colon = head.lastIndexOf(':');
  const layout = colon >= 0 ? head.slice(colon + 1) : '';
  if (colon > 0 && (layout === 'map' || layout === 'kanban' || layout === 'canvas')) {
    return { kind: 'board', boardId: head.slice(0, colon), layout, sessionKey };
  }
  return { kind: 'board', boardId: head, layout: 'map', sessionKey };
}

/** `h` after looking at `key`: it follows the one you're on, in place of what was ahead. */
export function visit(h: History, key: string): History {
  if (h.keys[h.at] === key) return h;
  const keys = [...h.keys.slice(0, h.at + 1), key].slice(-LIMIT);
  return { keys, at: keys.length - 1 };
}

/**
 * Where Back goes from `shown`, the session showing now (null for none): the nearest one before
 * it that `ok` says can still be shown, or null with nowhere to go. A session showing that isn't
 * in the list yet is put there first, so Forward comes back to it; from no session at all, Back
 * is to the last one you were on. Sessions that can't be shown are passed over but kept: one
 * can come back (unarchived, say).
 */
export function back(h: History, shown: string | null, ok: (key: string) => boolean): History | null {
  const from = shown === null ? h : visit(h, shown);
  for (let i = shown === null ? from.at : from.at - 1; i >= 0; i--) {
    if (from.keys[i] !== shown && ok(from.keys[i])) return { keys: from.keys, at: i };
  }
  return null;
}

/** Where Forward goes: the nearest one after the one you're on. From a session that isn't the
 *  one the list is on there's nothing ahead: it's the newest. */
export function forward(h: History, shown: string | null, ok: (key: string) => boolean): History | null {
  if (shown !== null && shown !== h.keys[h.at]) return null;
  for (let i = h.at + 1; i < h.keys.length; i++) {
    if (h.keys[i] !== shown && ok(h.keys[i])) return { keys: h.keys, at: i };
  }
  return null;
}

/** What storage kept, or none if it isn't a history. */
export function parseHistory(text: string | null): History {
  try {
    const v: unknown = JSON.parse(text ?? '');
    if (!v || typeof v !== 'object') return NO_HISTORY;
    const { keys, at } = v as { keys?: unknown; at?: unknown };
    if (!Array.isArray(keys) || !keys.every((k) => typeof k === 'string') || keys.length === 0) return NO_HISTORY;
    const kept = (keys as string[]).slice(-LIMIT);
    const i = typeof at === 'number' && Number.isInteger(at) ? at - (keys.length - kept.length) : kept.length - 1;
    return { keys: kept, at: Math.min(kept.length - 1, Math.max(0, i)) };
  } catch {
    return NO_HISTORY;
  }
}

/** How a window's history is kept: as JSON, read back by `parseHistory`. */
const HISTORY_STORED: Codec<History> = { parse: parseHistory, format: (h) => JSON.stringify(h) };

/** Back and forward through the sessions you looked at, as VS Code has them. */
export const HISTORY_CHORDS = { back: 'Ctrl+-', forward: 'Ctrl+Shift+-' } as const;

/** ⌃- and ⌃⇧-, back and forward through the sessions you looked at, as VS Code has them (Alt and
 *  - on Linux, platform.ts). The key goes by what it types or where it is, so a layout that puts -
 *  elsewhere has it too. */
export function historyChord(e: Pick<KeyboardEvent, 'key' | 'code' | 'ctrlKey' | 'metaKey' | 'altKey' | 'shiftKey'>): boolean {
  return chordPressed(HISTORY_CHORDS.back, e) || chordPressed(HISTORY_CHORDS.forward, e);
}

export interface SessionHistory {
  /** The session Back would show, or null with none. */
  back: string | null;
  forward: string | null;
  /** Goes there, and answers the session to show (null with nowhere to go). */
  goBack: () => string | null;
  goForward: () => string | null;
  /** An explicit action counts even if the card was up for less than a second. */
  remember: () => void;
}

/**
 * A window's history of sessions. `shown` is the session whose conversation shows now, `ok`
 * whether a session can still be shown. It's kept under `storageKey`, so a relaunch doesn't lose
 * the way back.
 */
export function useSessionHistory(shown: string | null, ok: (key: string) => boolean, storageKey: string): SessionHistory {
  return useHistoryNavigation(shown, ok, useHistoryStore(storageKey));
}

export function useHistoryStore(storageKey: string) {
  return useStored<History>(storageKey, HISTORY_STORED, NO_HISTORY);
}

/** The main window also needs the stored keys to look up archived sessions before checking stops. */
export function useHistoryNavigation(shown: string | null, ok: (key: string) => boolean, [history, keep]: ReturnType<typeof useHistoryStore>): SessionHistory {
  // The latest, for the timer and for a key pressed before the next render.
  const now = useRef(history);
  now.current = history;
  const remember = useCallback(() => {
    if (shown === null) return;
    const next = visit(now.current, shown);
    if (next !== now.current) {
      now.current = next;
      keep(next);
    }
  }, [shown, keep]);
  useEffect(() => {
    if (shown === null) return;
    const parsed = parseHistoryStop(shown);
    const delay = parsed.kind === 'board' && !parsed.sessionKey ? BOARD_DWELL_MS : DWELL_MS;
    const t = window.setTimeout(remember, delay);
    return () => window.clearTimeout(t);
  }, [shown, remember]);
  const go = (to: History | null) => {
    if (!to) return null;
    now.current = to;
    keep(to);
    return to.keys[to.at];
  };
  const b = back(history, shown, ok);
  const f = forward(history, shown, ok);
  return {
    remember,
    back: b ? b.keys[b.at] : null,
    forward: f ? f.keys[f.at] : null,
    goBack: () => go(back(now.current, shown, ok)),
    goForward: () => go(forward(now.current, shown, ok)),
  };
}
