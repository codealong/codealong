// A link to a GitHub PR in a conversation (Markdown.tsx) or in what you wrote
// (DescriptionEditor.tsx). A bare one reads `name#123`, with the PR's state as its icon once
// Codealong knows the PR; one in a tool's output keeps its words as written, without the icon.
// Hovering it brings up a card: where the PR stands on GitHub, the worktrees that hold it and the
// sessions that worked on it, as the PRs view has them. A click shows the PR in Codealong when
// the board lists it, as a click on its chip does, on the tab that has what the link goes to
// (`followPrLink`); one the board doesn't list has no panel here and opens in the browser, as
// ⌘-click always does. A right-click has the PR's menu (menus.ts). A PR's chip in a session's
// panel (`PrChipCard`) has the same card, less Show in main window, which a click on the chip does.
// For an open PR the board lists, the card has the switch that has its primary session, listed
// first, told of what happens on it (nudges.rs), with a box to watch it, which has that be everything,
// waking it if it has stopped. An open PR's card ends in GitHub's merge box
// (MergeBox.tsx), as its panel has it, so a session's PR merges from the session: it stays once
// the PR has merged, saying so and offering to delete the branch.
//
// It costs nothing until you hover: the board already lists the PRs in your projects' repos with
// their sessions, and each link watches only its own PR there, so a push re-renders a link only
// when its PR changed. A PR the board doesn't list (an older one, or another repo's) is asked of
// GitHub once its card shows (pr_card, which matches it to sessions as the board does), and the
// answer is kept a while for every link to it. An open PR's merge box is read as its card shows,
// and kept for it until it's updated (MergeBox.tsx).

import { useEffect, useLayoutEffect, useState, useSyncExternalStore, type ReactNode } from 'react';
import type { PrTab } from '../agentReview';
import { archivedSessions, openUrl, prCard, setPrNudge, setPrWatch } from '../api';
import { absolute, agoPhrase, count } from '../format';
import { exactSession, isSessionKey, matchingSessionKeys, sessionNamed, sessionNames, type SessionNames } from '../codealongLinks';
import { shortOf } from '../devices';
import type { Placed } from '../lanes';
import { cmd } from '../platform';
import { prIndex, prRefOf, prTabOf, type PrRef } from '../prLinks';
import { prNamed, reposOf, type KnownRepo } from '../repoRefs';
import { nudgeWords, primaryHere, primaryWords, reviewersWords } from '../prStatus';
import { onReload, useReloads } from '../reload';
import { errorText, type Report } from '../report';
import { nudgeAboutFor } from '../repoSettings';
import type { Board, BotItem, DeviceView, Lane, Pr, PrItem, ScheduleItem, Session, Todo } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { MergeBox } from './MergeBox';
import { PanelSession } from './PanelSession';
import { PrLabels } from './PrLabels';
import { PrPills } from './PrPills';
import { Button, CheckBox, cx, Icon, PR_ICON, PR_WORD, PrChip } from './primitives';
import { MAX_CACHED_SESSIONS } from './replyWays';

/** What a window does with a PR link's card: showing and opening what's on it, and menus. */
export interface PrLinkActions {
  /** Shows the PR in the main window's PRs view, on `tab` when the link goes to one of its parts.
   *  Only for a PR the board lists. */
  showPr?: (pr: PrItem, tab: PrTab | null) => void;
  /** A click on a link to the PR: shows it as a click on its chip does, in place of the panel the
   *  link is in (App.tsx `showPrOf`). `showPr` where there's no such place. */
  followPr?: (pr: PrItem, tab: PrTab | null) => void;
  /** A click on a session, on a PR's card or a link to it (SessionLink.tsx): shows it in this
   *  window, or the main one. */
  showSession: (lane: Lane, session: Session) => void;
  /** A click on a link to a todo: shows it. The main window's Todo view, without it. */
  showTodo?: (todo: Todo) => void;
  /** A click on a link to a schedule: shows it. The main window's Schedules view, without it. */
  showSchedule?: (schedule: ScheduleItem) => void;
  /** A click on a link to a bot: shows it. The main window's Sessions view, without it. */
  showBot?: (bot: BotItem) => void;
  /** Double-click: opens it where it runs. */
  openSession: (lane: Lane, session: Session) => void;
  sessionMenu: (lane: Lane, session: Session) => void;
  /** The PR's right-click menu, with the board's PR when it lists it. */
  prMenu: (url: string, pr: PrItem | null) => void;
  /** Opens a web link; the quick panel steps aside first. The browser, without it. */
  openLink?: (url: string) => void;
  /** How the window says what went wrong after a card has gone: a merge from its box that GitHub
   *  refused once the card was put away (MergeBox.tsx). */
  report?: Report;
  /** Reads the board, for a window that has none yet (the peek, until the first push): a card
   *  waits for it rather than ask GitHub about a PR the board lists. */
  needBoard?: () => void;
}

const NO_LANES: readonly Lane[] = [];
const NO_DEVICES: readonly DeviceView[] = [];

/** This window's PRs and lanes and what it does with them (`usePrLinks`). Each window is a page
 *  of its own, so one is enough. */
const host = {
  prs: undefined as readonly PrItem[] | undefined,
  index: new Map<string, PrItem>(),
  /** The repos those PRs are in (repoRefs.ts), for a number written alone. */
  repos: [] as readonly KnownRepo[],
  lanes: [] as readonly Lane[],
  /** The board's own live worktrees and todos, as the engine sent them, for the links to a
   *  session or a todo (SessionLink.tsx). Archived sessions live off `Board.lanes` in the engine's
   *  `ArchivedIndex` and are hydrated on demand into `archivedEntries` when a link references one. */
  boardLanes: NO_LANES,
  /** Your other devices' worktrees, where the window follows them (useDevices.ts): a link to one
   *  of their sessions finds it there. */
  there: NO_LANES,
  todos: [] as readonly Todo[],
  schedules: [] as readonly ScheduleItem[],
  bots: [] as readonly BotItem[],
  /** Whether the window has received a board snapshot (avoid querying archives before first paint). */
  hasBoard: false,
  /** The board's `archivedRev`, used to re-validate local archived link lookups when the archive changes. */
  archivedRev: 0,
  /** Whether this Mac has any archived sessions to look up (`archivedRev > 0` or non-empty counts). */
  archivedHasLocal: false,
  /** Per-peer connection and archive revision signatures (`short -> sig`), so remote links
   *  re-validate when their owning Mac reconnects or updates its archive. */
  peerRevs: new Map<string, string>(),
  /** Incremented whenever archived link resolution state changes so subscribers re-read. */
  archivedGen: 0,
  /** What a PR's nudge tells of, which its card says: `[pull_requests] nudge_about`, and what its
   *  repo's team or your table for it says (repoSettings.ts `nudgeAboutFor`); and what becomes of
   *  its news while its primary session isn't running (nudges.rs `stopped_primaries`). */
  nudges: {} as NudgeSettings,
  actions: null as PrLinkActions | null,
  listeners: new Set<() => void>(),
};

/** PRs GitHub was asked about, by link key: kept a while, then asked again on the next hover. */
interface Fetched {
  at: number;
  item?: PrItem;
  error?: string;
  loading: boolean;
  /** Which asking it's from: only the latest one's answer is kept. */
  ask: object;
}
const fetched = new Map<string, Fetched>();
const FRESH_MS = 5 * 60_000;
const FAILED_MS = 30_000;
// A reload has each asked again when it next shows, what was read staying up until then.
onReload(() => {
  for (const [key, f] of fetched) fetched.set(key, { ...f, at: -Infinity, loading: false });
});
/** Max full session keys sent in one batched `archived_sessions` lookup. */
const ARCHIVED_KEY_BATCH = 100;
/** Bound on cached archived link entries, lookup checks, and prefix match results. */
export const MAX_ARCHIVED_LINKS = MAX_CACHED_SESSIONS;

interface ArchivedCheck {
  rev: string;
  at: number;
  error: boolean;
}

type ArchivedMatch = { rev: string; kind: 'hit'; key: string; exact: boolean } | { rev: string; kind: 'ambiguous' } | { rev: string; kind: 'miss' };

/** Archived sessions resolved on demand for `SessionLink`, keyed by full session key. Kept visible
 *  across revision bumps while re-validating so resolved links don't flicker back to raw URLs. */
const archivedEntries = new Map<string, Placed>();
/** Last checked device revision (and failure cooldown) per lookup token (`fullKey` or `match:<name>`). */
const archivedState = new Map<string, ArchivedCheck>();
/** Result of local `matchKey` queries (`hit`, `ambiguous`, or `miss`), so an ambiguous prefix stays
 *  unresolved even when another link hydrated one of its archived candidates into `archivedEntries`. */
const archivedMatches = new Map<string, ArchivedMatch>();
/** Ref-counts of currently mounted `SessionLink` targets so eviction drops only inactive entries
 *  and never evicts a mounted link into a continuous refetch loop. */
const pinnedArchivedKeys = new Map<string, number>();
const pinnedArchivedNames = new Map<string, number>();
const archivedInFlight = new Set<string>();
const pendingArchivedKeys = new Set<string>();
const pendingArchivedMatches = new Set<string>();
let archivedFlushQueued = false;
let archivedEpoch = 0;

function hasAnyArchived(counts: Record<string, number> | undefined): boolean {
  if (!counts) return false;
  for (const n of Object.values(counts)) if (n > 0) return true;
  return false;
}

function peerRevOf(d: DeviceView): string {
  const counts = d.archivedCounts
    ? Object.entries(d.archivedCounts)
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([k, v]) => `${k}=${v}`)
        .join(',')
    : '';
  return `${d.online ? 1 : 0}:${d.loading ? 1 : 0}:${d.archivedRev ?? 0}:${counts}`;
}

function localArchivedRevSig(): string {
  return `l:${host.archivedRev > 0 ? host.archivedRev : host.archivedHasLocal ? 0 : -2}`;
}

function revForTarget(name: string, away: string | null): string {
  if (!host.hasBoard) return '';
  const peer = name.startsWith('@') ? shortOf(name) : away;
  if (peer) return `p:${peer}:${host.peerRevs.get(peer) ?? ''}`;
  return localArchivedRevSig();
}

function revForFullKey(fullKey: string): string {
  const peer = shortOf(fullKey);
  if (peer) return `p:${peer}:${host.peerRevs.get(peer) ?? ''}`;
  return localArchivedRevSig();
}

function isPinnedMatch(name: string): boolean {
  return pinnedArchivedNames.has(name);
}

function isPinnedEntry(key: string): boolean {
  if (pinnedArchivedKeys.has(key)) return true;
  for (const name of pinnedArchivedNames.keys()) {
    const m = archivedMatches.get(name);
    if (m?.kind === 'hit' && m.key === key) return true;
  }
  return false;
}

function isPinnedState(token: string): boolean {
  return token.startsWith('match:') ? isPinnedMatch(token.slice(6)) : isPinnedEntry(token);
}

function evictInactive<K, V>(map: Map<K, V>, max: number, pinned: (k: K) => boolean, onEvict?: (k: K) => void): void {
  if (map.size <= max) return;
  for (const k of map.keys()) {
    if (map.size <= max) break;
    if (pinned(k)) continue;
    map.delete(k);
    onEvict?.(k);
  }
}

function evictInactiveCaches(): void {
  evictInactive(archivedEntries, MAX_ARCHIVED_LINKS, isPinnedEntry, (k) => archivedState.delete(k));
  evictInactive(archivedMatches, MAX_ARCHIVED_LINKS, isPinnedMatch, (name) => archivedState.delete(`match:${name}`));
  evictInactive(archivedState, MAX_ARCHIVED_LINKS, isPinnedState);
}

function putArchivedEntry(key: string, placed: Placed): void {
  if (archivedEntries.has(key)) archivedEntries.delete(key);
  archivedEntries.set(key, placed);
  evictInactive(archivedEntries, MAX_ARCHIVED_LINKS, isPinnedEntry, (k) => archivedState.delete(k));
}

function putArchivedState(token: string, check: ArchivedCheck): void {
  if (archivedState.has(token)) archivedState.delete(token);
  archivedState.set(token, check);
  evictInactive(archivedState, MAX_ARCHIVED_LINKS, isPinnedState);
}

function putArchivedMatch(name: string, match: ArchivedMatch): void {
  if (archivedMatches.has(name)) archivedMatches.delete(name);
  archivedMatches.set(name, match);
  evictInactive(archivedMatches, MAX_ARCHIVED_LINKS, isPinnedMatch, (n) => archivedState.delete(`match:${n}`));
}

function bumpPin(map: Map<string, number>, key: string, delta: number): void {
  const next = (map.get(key) ?? 0) + delta;
  if (next > 0) map.set(key, next);
  else map.delete(key);
}

/** Pins a mounted `SessionLink`'s cache targets for its lifetime and trims inactive cache entries
 *  once it unmounts. */
function retainArchivedSession(name: string, away: string | null): () => void {
  if (!name) return () => {};
  const isRemote = !!away || name.startsWith('@');
  const fullKey = away && !name.startsWith('@') ? `@${away}:${name}` : name;
  const keyPin = isSessionKey(fullKey) ? fullKey : null;
  const namePin = !isRemote ? fullKey : null;
  if (keyPin) bumpPin(pinnedArchivedKeys, keyPin, 1);
  if (namePin) bumpPin(pinnedArchivedNames, namePin, 1);
  return () => {
    if (keyPin) bumpPin(pinnedArchivedKeys, keyPin, -1);
    if (namePin) bumpPin(pinnedArchivedNames, namePin, -1);
    evictInactiveCaches();
  };
}

function isFreshCheck(token: string, rev: string): boolean {
  const prev = archivedState.get(token);
  if (!prev || prev.rev !== rev) return false;
  if (prev.error && performance.now() - prev.at >= FAILED_MS) return false;
  // Refresh LRU recency for actively mounted links so eviction drops inactive ones first.
  putArchivedState(token, prev);
  return true;
}

/** Drops cached archived session link resolutions (on server restart, board unload, or test cleanup). */
export function resetArchivedLinkCache(): void {
  archivedEpoch++;
  const had = archivedEntries.size > 0 || archivedMatches.size > 0;
  archivedEntries.clear();
  archivedState.clear();
  archivedMatches.clear();
  archivedInFlight.clear();
  pendingArchivedKeys.clear();
  pendingArchivedMatches.clear();
  if (had) host.archivedGen++;
}

function queueArchivedMatch(name: string, rev: string): void {
  const token = `match:${name}`;
  if (archivedInFlight.has(token) || pendingArchivedMatches.has(name) || isFreshCheck(token, rev)) return;
  pendingArchivedMatches.add(name);
  scheduleArchivedFlush();
}

function flushArchivedBatch(keys: string[], epoch: number): void {
  const revs = new Map(keys.map((k) => [k, revForFullKey(k)]));
  for (const k of keys) archivedInFlight.add(k);
  archivedSessions({ keys })
    .then((page) => {
      for (const k of keys) archivedInFlight.delete(k);
      if (epoch !== archivedEpoch) return;
      const now = performance.now();
      if (!page || !Array.isArray(page.items)) {
        for (const k of keys) putArchivedState(k, { rev: revs.get(k) ?? '', at: now, error: true });
        return;
      }
      const byKey = new Map(page.items.map((e) => [e.session.key, { lane: e.lane, session: e.session }]));
      let changed = false;
      for (const k of keys) {
        const rev = revs.get(k) ?? '';
        putArchivedState(k, { rev, at: now, error: false });
        const hit = byKey.get(k);
        if (hit) {
          putArchivedEntry(k, hit);
          changed = true;
        } else {
          if (archivedEntries.delete(k)) changed = true;
          // A local key-shaped target (e.g. `claude:work:abc`) may still be a prefix of an archived key.
          if (!k.startsWith('@') && host.archivedHasLocal) queueArchivedMatch(k, rev);
        }
      }
      if (changed) {
        host.archivedGen++;
        notify();
      }
    })
    // Transient lookup errors leave links as their fallback text and retry after FAILED_MS or on rev bump.
    .catch(() => {
      for (const k of keys) archivedInFlight.delete(k);
      if (epoch !== archivedEpoch) return;
      const now = performance.now();
      for (const k of keys) putArchivedState(k, { rev: revs.get(k) ?? '', at: now, error: true });
    });
}

function flushArchivedMatch(name: string, epoch: number): void {
  const token = `match:${name}`;
  const rev = localArchivedRevSig();
  archivedInFlight.add(token);
  archivedSessions({ matchKey: name })
    .then((page) => {
      archivedInFlight.delete(token);
      if (epoch !== archivedEpoch) return;
      const now = performance.now();
      if (!page || !Array.isArray(page.items)) {
        putArchivedState(token, { rev, at: now, error: true });
        return;
      }
      putArchivedState(token, { rev, at: now, error: false });
      const prev = archivedMatches.get(name);
      if (page.items.length === 1) {
        const hit = page.items[0];
        const exact = hit.session.key === name || hit.session.id === name;
        // Record the match mapping first so `isPinnedEntry` pins `hit.session.key` during eviction.
        putArchivedMatch(name, { rev, kind: 'hit', key: hit.session.key, exact });
        putArchivedEntry(hit.session.key, { lane: hit.lane, session: hit.session });
        host.archivedGen++;
        notify();
      } else {
        const next: ArchivedMatch = page.items.length > 1 ? { rev, kind: 'ambiguous' } : { rev, kind: 'miss' };
        putArchivedMatch(name, next);
        if (next.kind === 'miss' && prev?.kind === 'hit' && !isPinnedEntry(prev.key)) {
          archivedEntries.delete(prev.key);
          archivedState.delete(prev.key);
        }
        if (prev?.kind !== next.kind || prev?.rev !== next.rev) {
          host.archivedGen++;
          notify();
        }
      }
    })
    // Transient lookup errors leave links as their fallback text and retry after FAILED_MS or on rev bump.
    .catch(() => {
      archivedInFlight.delete(token);
      if (epoch !== archivedEpoch) return;
      putArchivedState(token, { rev, at: performance.now(), error: true });
    });
}

function scheduleArchivedFlush(): void {
  if (archivedFlushQueued) return;
  archivedFlushQueued = true;
  queueMicrotask(() => {
    archivedFlushQueued = false;
    const epoch = archivedEpoch;
    if (pendingArchivedKeys.size > 0) {
      const keys = [...pendingArchivedKeys];
      pendingArchivedKeys.clear();
      for (let i = 0; i < keys.length; i += ARCHIVED_KEY_BATCH) {
        flushArchivedBatch(keys.slice(i, i + ARCHIVED_KEY_BATCH), epoch);
      }
    }
    if (pendingArchivedMatches.size > 0) {
      const matches = [...pendingArchivedMatches];
      pendingArchivedMatches.clear();
      for (const name of matches) flushArchivedMatch(name, epoch);
    }
  });
}

/** Queues an on-demand `archived_sessions` lookup for `name` (in `away` device scope if set) when
 *  no exact live key/id settles it and it hasn't been checked at its owning device's current rev. */
function needArchivedSession(name: string, away: string | null): void {
  if (!host.hasBoard || !name) return;
  if (exactSession(liveSessionsNow(), name, away)) return;
  const isRemote = !!away || name.startsWith('@');
  if (!isRemote && !host.archivedHasLocal) return;
  const fullKey = away && !name.startsWith('@') ? `@${away}:${name}` : name;
  const rev = revForTarget(name, away);
  if (isSessionKey(fullKey)) {
    if (archivedInFlight.has(fullKey) || pendingArchivedKeys.has(fullKey)) return;
    if (isFreshCheck(fullKey, rev)) {
      const cached = archivedEntries.get(fullKey);
      if (cached) putArchivedEntry(fullKey, cached);
      else if (!isRemote) queueArchivedMatch(fullKey, rev);
      return;
    }
    pendingArchivedKeys.add(fullKey);
    scheduleArchivedFlush();
    return;
  }
  if (isRemote) return;
  const token = `match:${name}`;
  if (archivedInFlight.has(token) || pendingArchivedMatches.has(name)) return;
  if (isFreshCheck(token, rev)) {
    const m = archivedMatches.get(name);
    if (m) {
      putArchivedMatch(name, m);
      if (m.kind === 'hit') {
        const cached = archivedEntries.get(m.key);
        if (cached) putArchivedEntry(m.key, cached);
      }
    }
    return;
  }
  pendingArchivedMatches.add(name);
  scheduleArchivedFlush();
}

/** Exact local archived session already hydrated into `archivedEntries`, matched by key or id. */
function exactLocalArchived(name: string): Placed | null {
  const byKey = archivedEntries.get(name);
  if (byKey && !name.startsWith('@')) return byKey;
  for (const [k, placed] of archivedEntries) {
    if (!k.startsWith('@') && placed.session.id === name) return placed;
  }
  return null;
}

/** Resolves a `SessionLink` across live sessions and on-demand archived results, applying the CLI's
 *  local-first exact-then-prefix rule across both sets and keeping ambiguous or unconfirmed local
 *  prefixes as fallback text until the archive lookup settles. */
function resolveSessionLink(name: string, away: string | null): Placed | null {
  if (!name) return null;
  const live = liveSessionsNow();
  const exactLive = exactSession(live, name, away);
  if (exactLive) return exactLive;
  if (away || name.startsWith('@')) {
    const fullKey = away && !name.startsWith('@') ? `@${away}:${name}` : name;
    return archivedEntries.get(fullKey) ?? sessionNamed(live, name, away);
  }
  const exactByKey = archivedEntries.get(name);
  if (exactByKey && !name.startsWith('@')) return exactByKey;
  const match = archivedMatches.get(name);
  const currentMatch = match?.rev === localArchivedRevSig() ? match : undefined;
  if (currentMatch?.kind === 'hit' && currentMatch.exact) return archivedEntries.get(currentMatch.key) ?? null;
  if (currentMatch?.kind === 'ambiguous') return null;
  // Let a confirmed miss at the current rev override any stale cached entry with the same bare id.
  if (currentMatch?.kind !== 'miss') {
    const exactArch = exactLocalArchived(name);
    if (exactArch) return exactArch;
    if (match?.kind === 'hit' && match.exact) return archivedEntries.get(match.key) ?? null;
    if (match?.kind === 'ambiguous') return null;
  }
  const needsLocalArchive = host.hasBoard && host.archivedHasLocal;
  const settled = !needsLocalArchive || currentMatch !== undefined;
  const liveKeys = matchingSessionKeys(live, name, '');
  if (liveKeys.size > 1) return null;
  if (liveKeys.size === 1) {
    const [liveKey] = liveKeys;
    if (!settled) return null;
    if (match?.kind === 'hit' && match.key !== liveKey) return null;
    return live.get(liveKey) ?? null;
  }
  if (match?.kind === 'hit') return archivedEntries.get(match.key) ?? null;
  if (!settled) return null;
  return sessionNamed(live, name, null);
}

/** Links hear about a new board and about answers from GitHub. */
function subscribe(cb: () => void): () => void {
  host.listeners.add(cb);
  return () => void host.listeners.delete(cb);
}

function notify() {
  for (const cb of host.listeners) cb();
}

const lanesNow = () => host.lanes;

/** Asks GitHub about a PR, unless it was asked lately or is being asked now. */
function fetchCard(ref: PrRef) {
  const hit = fetched.get(ref.key);
  if (hit && (hit.loading || performance.now() - hit.at < (hit.error ? FAILED_MS : FRESH_MS))) return;
  const ask = {};
  const done = (f: { item?: PrItem; error?: string }) => {
    // Asked again since, for a reload: that answer is the one to keep.
    if (fetched.get(ref.key)?.ask !== ask) return;
    fetched.set(ref.key, { at: performance.now(), loading: false, ask, ...f });
    notify();
  };
  fetched.set(ref.key, { at: performance.now(), item: hit?.item, loading: true, ask });
  notify();
  prCard(ref.slug, ref.number)
    .then((item) => done({ item }))
    .catch((e: unknown) => done({ item: hit?.item, error: errorText(e) }));
}

/** A PR's title where the window knows it already, from the board or a card it read. */
export function usePrTitle(key: string): string | undefined {
  return useSyncExternalStore(subscribe, () => (host.index.get(key) ?? fetched.get(key)?.item)?.title);
}

/** A PR the board doesn't list, as GitHub says it is: asked as it's first shown, and kept as a
 *  link's card is. Nothing before it's asked; `error` where GitHub wouldn't say. */
export function usePrFromGitHub(slug: string, number: number): Pick<Fetched, 'item' | 'error'> | undefined {
  const key = `${slug}#${number}`.toLowerCase();
  const reloads = useReloads();
  useEffect(() => fetchCard({ slug, number, key, part: null }), [slug, number, key, reloads]);
  return useSyncExternalStore(subscribe, () => fetched.get(key));
}

/** What says what a PR's nudge tells of: the board's, each part as it was pushed. */
type NudgeSettings = Partial<Pick<Board, 'nudgeAbout' | 'prStopped' | 'repos' | 'teamFiles' | 'sessions'>>;

type LinkBoard = (NudgeSettings & Partial<Pick<Board, 'lanes' | 'todos' | 'schedules' | 'bots' | 'archivedCounts' | 'archivedRev'>>) | null | undefined;

/** Takes what the window's links go by from who has them now; what of the devices' archives the links
 *  resolved from them turn on, as one text. */
function holdLinks(prs: readonly PrItem[] | undefined, lanes: readonly Lane[] | undefined, actions: PrLinkActions, board: LinkBoard, there: readonly Lane[], devices: readonly DeviceView[] | null | undefined): string {
  host.actions = actions;
  if (host.prs !== prs) {
    host.prs = prs;
    host.index = prIndex(prs ?? []);
    host.repos = reposOf(prs ?? []);
  }
  const nextHasBoard = !!board;
  const nextRev = board?.archivedRev ?? 0;
  if (!nextHasBoard || nextRev < host.archivedRev) resetArchivedLinkCache();
  host.hasBoard = nextHasBoard;
  host.archivedRev = nextRev;
  host.archivedHasLocal = nextRev > 0 || hasAnyArchived(board?.archivedCounts);
  const nextPeerRevs = new Map<string, string>();
  for (const d of devices ?? NO_DEVICES) nextPeerRevs.set(d.short, peerRevOf(d));
  const peersSig = [...nextPeerRevs.entries()]
    .sort(([a], [b]) => a.localeCompare(b))
    .map(([k, v]) => `${k}=${v}`)
    .join('|');
  host.peerRevs = nextPeerRevs;
  host.lanes = lanes ?? [];
  host.boardLanes = board?.lanes ?? NO_LANES;
  host.there = there;
  host.todos = board?.todos ?? [];
  host.schedules = board?.schedules ?? [];
  host.bots = board?.bots ?? [];
  host.nudges = { nudgeAbout: board?.nudgeAbout, prStopped: board?.prStopped, repos: board?.repos, teamFiles: board?.teamFiles, sessions: board?.sessions };
  return peersSig;
}

/** Gives this window's PR links the board's PRs and lanes, and what the window does with them,
 *  with what a PR's nudge tells of (`board`'s parts). Links rendering with it read the new board
 *  at once; links that skip rendering hear about it after, and re-render only when their own PR
 *  changed. The links to a session or a todo (SessionLink.tsx) read the same: the sessions the
 *  window lists, the board's own, those of your other devices where the window follows them
 *  (`there`, useDevices.ts) and the board's todos (`linkHost`). Null `actions` leaves them to the part
 *  of the window that has them instead, which gives its own: they have one owner at a time. */
export function usePrLinks(
  prs: readonly PrItem[] | undefined,
  lanes: readonly Lane[] | undefined,
  actions: PrLinkActions | null,
  board: LinkBoard,
  there: readonly Lane[] = NO_LANES,
  devices?: readonly DeviceView[] | null,
) {
  const mine = actions !== null;
  const peersSig = actions ? holdLinks(prs, lanes, actions, board, there, devices) : '';
  const nextHasBoard = !!board;
  const nextRev = board?.archivedRev ?? 0;
  useLayoutEffect(() => {
    if (mine) notify();
  }, [mine, prs, lanes, there, nextHasBoard, nextRev, board?.archivedCounts, peersSig, board?.lanes, board?.todos, board?.schedules, board?.bots, board?.nudgeAbout, board?.prStopped, board?.repos, board?.teamFiles, board?.sessions]);
}

/** The window's live sessions by what a link may name one by: where it lists each, then the board's
 *  own and your other devices' for the ones it doesn't list. */
let liveNamed: { lanes: readonly Lane[]; boardLanes: readonly Lane[]; there: readonly Lane[]; names: SessionNames } | null = null;
function liveSessionsNow(): SessionNames {
  if (liveNamed?.lanes !== host.lanes || liveNamed.boardLanes !== host.boardLanes || liveNamed.there !== host.there) {
    liveNamed = { lanes: host.lanes, boardLanes: host.boardLanes, there: host.there, names: sessionNames([...host.lanes, ...host.boardLanes, ...host.there]) };
  }
  return liveNamed.names;
}

/** Live sessions merged with any archived sessions resolved on demand for `SessionLink`. Live
 *  sessions always take precedence over cached archived entries. */
let named: { live: SessionNames; archivedGen: number; names: SessionNames } | null = null;
function sessionsNow(): SessionNames {
  const live = liveSessionsNow();
  if (archivedEntries.size === 0) return live;
  if (named?.live !== live || named.archivedGen !== host.archivedGen) {
    const merged = new Map(live);
    for (const [key, placed] of archivedEntries) {
      if (!merged.has(key)) merged.set(key, placed);
    }
    named = { live, archivedGen: host.archivedGen, names: merged };
  }
  return named.names;
}

/** What a link to a session, todo, schedule or bot (SessionLink.tsx) reads of this window, and
 *  hears a new board by: its sessions, todos, schedules, bots, and what the window does with them. */
export const linkHost = {
  subscribe,
  sessions: sessionsNow,
  resolveSession: resolveSessionLink,
  /** Owning device's revision signature for `(name, away)`: empty before the board loads, local
   *  archive rev for local links, or the peer's connection/archive rev for remote links. */
  archivedSigFor: revForTarget,
  needArchived: needArchivedSession,
  retainArchived: retainArchivedSession,
  todos: () => host.todos,
  schedules: () => host.schedules,
  bots: () => host.bots,
  pr: (url: string) => {
    const ref = prRefOf(url);
    return ref ? (host.index.get(ref.key) ?? null) : null;
  },
  actions: () => host.actions,
};

/** Opens a link in the browser, as this window opens one. */
function browse(url: string) {
  const openLink = host.actions?.openLink;
  if (openLink) openLink(url);
  else void openUrl(url);
}

/** A click on a link to a PR, here or in a PR's description (PrInspector.tsx): the PR in Codealong
 *  when the board lists it, on the tab with what the link goes to (`prTabOf`), else, as with
 *  ⌘ held (`browser`), the link in the browser. */
export function followPrLink(url: string, ref: PrRef, browser: boolean) {
  const listed = host.index.get(ref.key);
  const show = host.actions?.followPr ?? host.actions?.showPr;
  if (listed && show && !browser) show(listed, prTabOf(ref));
  else browse(url);
}

/** A PR's card for what shows the PR, a link or a chip: the handlers its anchor takes, and the
 *  card while it's up. Without a window that says what to do with it (a page that never called
 *  usePrLinks), there's no card. `clickShows`: a click on what it's beside shows the PR in
 *  Codealong, so the card has no button for it. */
export function usePrCard(url: string, ref: PrRef, clickShows = false) {
  const hosted = host.actions !== null;
  const c = useHoverCard();

  const follow = (browser: boolean) => {
    c.close();
    followPrLink(url, ref, browser);
  };

  const card = c.open && c.anchor.current ? <PrCard card={c} prRef={ref} url={url} onBrowse={() => follow(true)} clickShows={clickShows} /> : null;
  return { hosted, anchor: c.anchor, show: c.show, hide: c.hide, close: c.close, follow, card };
}

/** `plain` keeps the link's words as written, without the PR's state icon before them: in a
 *  tool's output, which shows every character as it was, and in a message card's heading, which
 *  already has its own leading icon. */
export function PrLink({ url, pr: ref, plain, children }: { url: string; pr: PrRef; plain?: boolean; children: ReactNode }) {
  const item = useSyncExternalStore(subscribe, () => (plain ? undefined : (host.index.get(ref.key) ?? fetched.get(ref.key)?.item)));
  const c = usePrCard(url, ref);

  return (
    <>
      <a
        ref={(el) => void (c.anchor.current = el)}
        className="ca-md-a ca-prlink"
        href={url}
        onClick={(e) => {
          e.preventDefault();
          e.stopPropagation();
          c.follow(cmd(e));
        }}
        onMouseEnter={c.hosted ? c.show : undefined}
        onMouseLeave={c.hosted ? c.hide : undefined}
        onContextMenu={
          c.hosted
            ? (e) => {
                e.preventDefault();
                e.stopPropagation();
                c.close();
                host.actions?.prMenu(url, host.index.get(ref.key) ?? null);
              }
            : undefined
        }
      >
        {item && (
          <span className={`ca-lane-pricon ca-prlink-icon ca-pr--${item.state}`}>
            <Icon name={PR_ICON[item.state]} size={12} stroke={2} title={PR_WORD[item.state]} />
          </span>
        )}
        {children}
      </a>
      {c.card}
    </>
  );
}

/** The repo whose PR `#number` is, written after `before` in a conversation about the repo `here`
 *  (repoRefs.ts `prNamed`); null where it isn't known to be a PR. */
export function usePrNamed(number: number, before: string, here: string | null): string | null {
  return useSyncExternalStore(subscribe, () => (here ? prNamed(number, before, here, host.repos, (key) => host.index.has(key)) : null));
}

/** A PR's chip whose card shows on hover, as a link to it does: its title and the rest are
 *  there, so the chip needs no line of its own. A click shows it in Codealong and a double-click
 *  opens it on GitHub (PrChip), and a right-click has its menu; its card merges it. */
export function PrChipCard({ pr, onShow, onOpen, onMenu }: { pr: Pr; onShow?: () => void; onOpen?: () => void; onMenu?: () => void }) {
  const ref = prRefOf(pr.url);
  if (!ref) return <PrChip pr={pr} onShow={onShow} onOpen={onOpen} onMenu={onMenu} />;
  return <HoveredChip pr={pr} prRef={ref} onShow={onShow} onOpen={onOpen} onMenu={onMenu} />;
}

function HoveredChip({ pr, prRef, onShow, onOpen, onMenu }: { pr: Pr; prRef: PrRef; onShow?: () => void; onOpen?: () => void; onMenu?: () => void }) {
  const c = usePrCard(pr.url, prRef, !!onShow);
  return (
    <span ref={(el) => void (c.anchor.current = el)} className="ca-prchipcard" onMouseEnter={c.hosted ? c.show : undefined} onMouseLeave={c.hosted ? c.hide : undefined}>
      <PrChip
        pr={pr}
        titled={!c.hosted}
        onShow={
          onShow &&
          (() => {
            c.close();
            onShow();
          })
        }
        onOpen={
          onOpen &&
          (() => {
            c.close();
            onOpen();
          })
        }
        onMenu={
          onMenu &&
          (() => {
            c.close();
            onMenu();
          })
        }
      />
      {c.card}
    </span>
  );
}

/** Sessions listed before "and N more". */
const SESSIONS_SHOWN = 5;

interface CardProps {
  card: HoverCardState;
  prRef: PrRef;
  url: string;
  /** Open on GitHub: the link in the browser. */
  onBrowse: () => void;
  clickShows: boolean;
}

/** A switch for what the board says of a PR, set by its key: shown as just set until the board says
 *  so too, and as the board says again when setting it failed, which `failed` is told. */
/** Who a PR's nudge tells, as its card says it (prStatus.ts `nudgeWords`): its primary session as
 *  the window lists it; else, where the engine resumes one the window doesn't list, the one you
 *  marked done this week (board/prs.rs `done_primaries`), which is in the archive. */
function nudgedOf(pr: PrItem, primary: { lane: Lane; session: Session } | undefined) {
  const stopped = host.nudges.prStopped?.[pr.key];
  if (primary) return { title: primary.session.title, runs: primary.session.live && !primary.lane.device, stopped, blocked: !!primary.session.flagged && (host.nudges.sessions?.block_flagged_sessions ?? true) };
  return pr.primary && stopped === 'resumes' ? { title: '', runs: false, stopped, done: true } : null;
}

function useBoardSwitch(said: boolean, send: (key: string, on: boolean) => Promise<void>, failed: (error: string | null) => void): [boolean, (key: string, on: boolean) => void, () => void] {
  const [wanted, setWanted] = useState<boolean | null>(null);
  useEffect(() => {
    if (wanted !== null && said === wanted) setWanted(null);
  }, [said, wanted]);
  const set = (key: string, on: boolean) => {
    setWanted(on);
    failed(null);
    send(key, on).catch((e: unknown) => {
      setWanted(null);
      failed(errorText(e));
    });
  };
  return [wanted ?? said, set, () => setWanted(null)];
}

function PrCard({ card, prRef: ref, url, onBrowse, clickShows }: CardProps) {
  const listed = useSyncExternalStore(subscribe, () => host.index.get(ref.key));
  const lanes = useSyncExternalStore(subscribe, lanesNow);
  const asked = useSyncExternalStore(subscribe, () => fetched.get(ref.key));
  const hasBoard = useSyncExternalStore(subscribe, () => host.prs !== undefined);
  const pr = listed ?? asked?.item;
  const now = Date.now();

  useEffect(() => {
    if (listed) return;
    if (hasBoard || !host.actions?.needBoard) fetchCard(ref);
    else host.actions.needBoard();
  }, [listed, hasBoard, ref]);

  const laneById = new Map(lanes.map((l) => [l.id, l]));
  // Its primary session first, the one a nudge tells.
  const primaryTag = pr ? primaryHere(pr) : null;
  const isPrimary = (s: Session) => s.key === primaryTag?.key;
  const sessions = (pr?.sessions ?? [])
    .flatMap((x) => {
      const lane = laneById.get(x.lane);
      const session = lane?.sessions.find((s) => s.key === x.key);
      return lane && session ? [{ lane, session }] : [];
    })
    .sort((a, b) => Number(isPrimary(b.session)) - Number(isPrimary(a.session)) || Number(b.session.live) - Number(a.session.live) || b.session.lastActivity - a.session.lastActivity);
  const primary = sessions.find((x) => isPrimary(x.session));
  const holding = (pr?.lanes ?? []).flatMap((id) => laneById.get(id) ?? []);
  const ended = pr?.mergedAt ?? pr?.closedAt ?? null;
  const reviewers = pr ? reviewersWords(pr) : null;
  const open = !!pr && pr.state !== 'merged' && pr.state !== 'closed';
  // The merge box, from when the PR shows open: kept as it merges, so what was done stays said.
  const [merges, setMerges] = useState(false);
  if (open && !merges) setMerges(true);
  // The nudge and the watch, for an open PR the board lists.
  const [nudgeError, setNudgeError] = useState<string | null>(null);
  const canNudge = !!listed && open;
  const [nudges, setNudge] = useBoardSwitch(!!listed?.nudge, setPrNudge, setNudgeError);
  const [watches, setWatch, forgetWatch] = useBoardSwitch(!!listed?.watched, setPrWatch, setNudgeError);
  const nudgeAbout = listed ? nudgeAboutFor(host.nudges, listed) : undefined;
  // Doing something from the card closes it first.
  const act = (f: (a: PrLinkActions) => void) => {
    card.close();
    if (host.actions) f(host.actions);
  };
  // Its buttons: at its foot, or after the merge box's in their row, sized as those are.
  const buttons = (size: 'sm' | 'md') => (
    <>
      {listed && host.actions?.showPr && !clickShows && (
        <Button size={size} icon="layout-sidebar" onClick={() => act((a) => a.showPr?.(listed, prTabOf(ref)))}>
          Show in main window
        </Button>
      )}
      <Button size={size} icon="external" title={url} onClick={onBrowse}>
        Open on GitHub
      </Button>
    </>
  );

  return (
    <HoverCard card={card} label={`${ref.slug}#${ref.number}`} className="ca-prhover">
      <div className="ca-hovercard-head">
        <span className={cx('ca-lane-pricon', pr && `ca-pr--${pr.state}`)}>
          <Icon name={pr ? PR_ICON[pr.state] : 'pr'} size={14} stroke={1.75} title={pr ? PR_WORD[pr.state] : undefined} />
        </span>
        <span className="ca-prhover-ref">
          {ref.slug}#{ref.number}
        </span>
        {pr && <PrPills pr={pr} />}
      </div>
      {pr ? (
        <>
          <p className="ca-prhover-title">{pr.title}</p>
          <PrLabels labels={pr.labels} />
          <p className="ca-hovercard-meta">
            <code className="ca-ic">{pr.head}</code>
            {pr.base && (
              <>
                {' → '}
                <code className="ca-ic">{pr.base}</code>
              </>
            )}
          </p>
          <p className="ca-hovercard-meta">
            by {pr.mine ? 'you' : (pr.author ?? 'unknown')} ·{' '}
            {ended != null ? (
              <span title={absolute(ended)}>
                {pr.state === 'merged' ? 'merged' : 'closed'} {agoPhrase(ended, now)}
              </span>
            ) : (
              <span title={absolute(pr.updatedAt)}>updated {agoPhrase(pr.updatedAt, now)}</span>
            )}{' '}
            · +{pr.additions.toLocaleString('en-US')} −{pr.deletions.toLocaleString('en-US')} in {count(pr.changedFiles, 'file')}
          </p>
          {reviewers && <p className="ca-hovercard-meta ca-prhover-reviewers">{reviewers}</p>}
          {holding.length > 0 && (
            <p className="ca-hovercard-meta">
              Checked out in <span className="ca-prhover-lanes">{holding.map((l) => l.callsign).join(', ')}</span>
            </p>
          )}
        </>
      ) : asked?.error ? (
        <p className="ca-hovercard-error">{asked.error}</p>
      ) : (
        <p className="ca-hovercard-meta">Asking GitHub…</p>
      )}
      {sessions.length > 0 && (
        <div className="ca-hovercard-sec">
          <h4 className="ca-label">{sessions.length === 1 ? 'Its session' : `Sessions · ${sessions.length}`}</h4>
          <div className="ca-tree" role="tree" aria-label="Sessions">
            {sessions.slice(0, SESSIONS_SHOWN).map(({ lane, session }) => (
              <PanelSession
                key={session.key}
                lane={lane}
                session={session}
                now={now}
                onShow={(l, s) => act((a) => a.showSession(l, s))}
                onOpen={(l, s) => act((a) => a.openSession(l, s))}
                onMenu={(l, s) => host.actions?.sessionMenu(l, s)}
                primary={primaryTag && isPrimary(session) && sessions.length > 1 ? primaryWords(primaryTag) : undefined}
              />
            ))}
          </div>
          {sessions.length > SESSIONS_SHOWN && <p className="ca-hovercard-meta">and {sessions.length - SESSIONS_SHOWN} more</p>}
        </div>
      )}
      {canNudge && listed && (
        <div className="ca-hovercard-sec">
          <button
            type="button"
            className="ca-prhover-nudge"
            role="switch"
            aria-checked={nudges}
            onClick={() => {
              // Off, it takes the watch with it (prlinks.rs `set_nudge`), a tick the board hasn't said yet too.
              if (nudges) forgetWatch();
              setNudge(listed.key, !nudges);
            }}
          >
            <span>Nudge {sessions.length > 1 ? 'its primary session' : 'its session'} on updates</span>
            <span className={cx('ca-switch', nudges && 'is-on')} aria-hidden="true" />
          </button>
          <p className="ca-hovercard-meta">
            {nudgeWords(listed, nudges, nudgedOf(listed, primary), nudgeAbout, watches)}
          </p>
          {/* Not for a primary you marked done this week, which isn't listed (board/prs.rs
              `done_primaries`): a watch is on a session picked from the list (`PrItem::watched`). */}
          {nudges && listed.primary && primary && (
            <label className="ca-check ca-prhover-watch">
              <CheckBox checked={watches} onChange={(on) => setWatch(listed.key, on)} />
              <span>Watch this PR: tell it everything, even if it has stopped</span>
            </label>
          )}
          {nudgeError && <p className="ca-hovercard-error">{nudgeError}</p>}
        </div>
      )}
      {merges && pr ? (
        <div className="ca-hovercard-sec ca-prhover-merge">
          <MergeBox key={pr.key} pr={pr} trail={buttons('md')} report={host.actions?.report} />
        </div>
      ) : (
        <div className="ca-hovercard-foot">{buttons('sm')}</div>
      )}
    </HoverCard>
  );
}
