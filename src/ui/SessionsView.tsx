// The Sessions view: every session in the project, the ones hearing a meeting first, under
// Listening while they hear, then Pinned in your order (boardLists.ts `sessionTops`).
// The rest go under the headings the other views have (Needs you, Your turn, Working, Snoozed,
// Idle), under their projects, repos or worktrees, or under none; each by status or by when they
// started, the newest first. The bar over the list picks which,
// whether a session another one started goes under that one, and two lines a row or one
// (`SessionsBar`). Drag a pinned session or a bot, or press ⌃⌘↑ ⌃⌘↓, to reorder;
// drag any session up among them to pin it there, a pinned one down to unpin it, and any out of
// the window to pin it to the desktop (useRowDrag.tsx). ⌘-click and ⇧-click (or ⇧↑ ⇧↓) pick
// several, to mark seen, snooze, close, mark done or archive together (picks.ts,
// SessionPickPanel.tsx).
//
// Grouped (`groupSessions`), each worktree or repo heads its sessions once, under the heading its
// first session is under: a worktree whose session needs you is under Needs you with the rest of
// its sessions. A worktree's heading says where it stands (LaneRow.tsx `WorktreeHead`) and is a
// row of its own, selected for its panel, picked with others and pinned as a session is; pinned
// groups follow the pinned sessions, in your order. A group lists its first few sessions and folds
// the rest away until it's opened (`GROUP_SHOWN`).
//
// What works for a session goes under its row, set in: its helpers at work, its side conversation
// while one answers (LaneRow.tsx `SideRow`, which is no session: a click shows it above the
// session's box), and every one of a kind where its chip's double-click asked, with a row at the
// end that takes them away again while any would go (`FoldRow`); and, with Started sessions under
// their session, the sessions its agent started. Each of those has what works for it under it in turn, a step
// further in, as deep as it goes, joined by a thread (`family`, treeLines.ts).

import { Fragment, useEffect, useMemo, useRef, type ReactNode } from 'react';
import { newestFirst } from '../days';
import { ALL_ROWS, groupOptions, groupRows, groupsOf, groupWords, noneLabel, placeIn, type Grouped, type GroupOptions, type ListGroup, type ListGroupBy, type PlaceBy } from '../groups';
import { byRaise, bySession, byStatusTime, foldsOf, isDone, heldBack, listedStatus, listedUnder, runsShownKey, sidesListed, sidesShownKey, snoozedApart, startedOf, statusAt, waitingSince, workingFor, type Fold, type LaneItem, type Placed } from '../lanes';
import { sortStarting } from '../lineage';
import { treeLines, type TreeLine } from '../treeLines';
import type { SelectHow } from '../picks';
import type { HelperCount, RunCount, SideCount } from '../boardLists';
import type { SaidLine } from '../quick';
import type { Bay, BotItem, DesktopPinned, Label, Lane, Pr, Session, SideGlance, Starting, Status, Todo } from '../types';
import type { HelperActions } from './HelpersCard';
import { GroupBlock, useGroupDrag, type GroupActs } from './Groups';
import { AgentRow, FoldRow, SideRow, StartingListRow } from './LaneRow';
import { PinnedSection, type SnoozedPins } from './PinnedSection';
import { byWords, ListTools, rowsOptions, rowsSetting, ViewMenu, viewSetting, type RowLines } from './ListBar';
import { BAY_WORD, BayHeader, SectionHeader } from './primitives';
import { NEW_BOT_DROP, openBotAttach, openBotOf, setBotDropOver } from '../botDialog';
import { BOT_PREFIX, botPin, canAttachToBot, canBecomeBot, type BotsShown } from '../bots';
import { ArchivedBotRow, BotsHeading } from './BotRows';
import { useRowDrag, type DragProps, type DropTarget } from './useRowDrag';

interface BotDropTarget extends DropTarget {
  /** The bot, or `NEW_BOT_DROP` for one made of the session. */
  botId: string;
}

/** Finds a bot under `(x, y)`, its row here or in the sidebar, that can take the dragged session `r` as its helper, or the Bots
 *  heading or New bot, which makes a bot of it. */
function botDropAt(r: SessionItem | undefined, bots: readonly SessionItem[], x: number, y: number): BotDropTarget | null {
  if (!r || !canAttachToBot(r.lane, r.session)) return null;
  const at = document.elementFromPoint(x, y);
  const botId = at?.closest<HTMLElement>('[data-bot-drop]')?.dataset.botDrop;
  if (!botId) return at?.closest('[data-new-bot-drop]') && canBecomeBot(r.lane, r.session) ? { id: 'bot:new', botId: NEW_BOT_DROP, icon: 'robot', word: 'Make it a bot' } : null;
  const target = bots.find((b) => b.session.bot?.id === botId);
  if (!target) return null;
  const parent = r.session.helper?.parent;
  if (parent && (parent === target.session.key || parent === `${BOT_PREFIX}${botId}`)) return null;
  return { id: `bot:${botId}`, botId, icon: 'robot', word: `Put under ${target.session.bot?.name ?? target.session.title}` };
}

/** Wraps a bot's family row so dragging an eligible session onto it drops it under that bot. */
function BotDropSlot({ botId, dropBotId, children }: { botId: string | undefined; dropBotId: string | null; children: ReactNode }) {
  if (!botId) return <>{children}</>;
  return (
    <div data-bot-drop={botId} className={dropBotId === botId ? 'ca-botdrop-row' : undefined}>
      {children}
    </div>
  );
}

/** Opens the Put under bot dialog when a dragged session is dropped on a bot target, or the page
 *  that makes a bot of it. */
function handleBotDrop(r: SessionItem | undefined, target: BotDropTarget): void {
  if (r && target.botId === NEW_BOT_DROP) openBotOf(r.session, r.lane);
  else if (r) openBotAttach({ botId: target.botId, session: r.session, lane: r.lane });
}

export interface SessionItem {
  archivedBot?: BotItem;
  kind: 'agent';
  key: string;
  lane: Lane;
  session: Session;
  /** A helper, a headless run or a session another one started, listed under that session
   *  (`sessionSections`). */
  nested?: boolean;
  /** How many sessions up the session at the top of its family is, when it's nested: 1 right
   *  under it, 2 under one of its helpers, and so on (`treeUnder`). */
  depth?: number;
  /** A helper listed under a session in another worktree than its own, which its row then names. */
  elsewhere?: boolean;
}

/** How the sessions that aren't pinned are ordered. */
export type SessionSort = 'status' | 'started' | 'cpu';

export const SESSION_SORTS: { id: SessionSort; label: string; icon: string; title: string }[] = [
  { id: 'status', label: 'Status', icon: 'sort-descending-shapes', title: 'Sort by status: what needs you first, then your turns, working agents, idle ones and snoozed ones' },
  { id: 'started', label: 'Started', icon: 'sort-descending-numbers', title: 'Sort by start: the newest session first' },
  { id: 'cpu', label: 'CPU', icon: 'cpu', title: 'Sort by CPU: the session using the most over the last minute first' },
];

/** Where a session another session's agent started is listed: on its own, or under that session
 *  as its helpers are (lanes.ts `listedUnder`). */
export type StartedPlace = 'apart' | 'under';

export const STARTED_PLACES: { id: StartedPlace; label: string; icon: string; title: string }[] = [
  { id: 'apart', label: 'On their own', icon: 'list', title: 'Started sessions on their own: a session another session’s agent started is listed as any other' },
  { id: 'under', label: 'Under their session', icon: 'list-tree', title: 'Started sessions under their session: a session another session’s agent started (codealong start, a task the Claude app offered) is listed under that session, as its helpers are' },
];

/** How much each session's row says: where it runs, its todo and its account on a second line,
 *  or one line with its worktree and PR at the end. */
export const SESSION_ROWS = rowsOptions('under each session, its worktree, todo, account, PR and diff', 'each session with its worktree and PR at the end');

/** Whether the sessions that aren't pinned are grouped, and by what (groups.ts). */
export type SessionGroupBy = ListGroupBy;

export const SESSION_GROUPS = groupOptions('sessions', 'Needs you, Your turn and Working, as the floating bar has them, then Idle and Snoozed');

/** A worktree or a repo heading its sessions in Sessions grouped by it. */
export type SessionGroup = ListGroup<SessionItem>;
export type GroupedSessions = Grouped<SessionSection, SessionItem>;

/**
 * The sections `sessionSections` made, grouped by worktree or by repo (groups.ts `groupRows`): a
 * session with the rows nested under it is listed and folded whole, in its group whatever
 * worktree they're in, and one that waits on you or is working never folds away, nor one with
 * such a helper under it, whatever the sort: by start, one can come after five idle ones.
 */
export function groupSessions(sections: SessionSection[], by: PlaceBy, o: Omit<GroupOptions<SessionItem>, 'units' | 'awake' | 'apart'>): GroupedSessions {
  return groupRows(sections, by, (r) => placeIn(r.lane, by), {
    ...o,
    units: (rows) => familiesOf(rows).map(({ head, kids }) => [head, ...kids]),
    awake: (unit) => unit.some((r) => ATTENTION.some((g) => inGroup(g.statuses)(r))),
  });
}

/** The Done & Archived list split by stage (lanes.ts `isDone`), keeping its order: Done, whose
 *  rows have a check for their box, and Archived. A session marked done is Done while what was
 *  made for it is kept (`[sessions] keep_done_worktrees`), so it can come back whole; one you
 *  archive is Archived at once. With a search, the Done ones are listed with the section shut
 *  (boardLists.ts `archivedListed`). */
export function doneApart<T extends { session: Session }>(rows: readonly T[], now: number): { done: T[]; archived: T[] } {
  const done: T[] = [];
  const archived: T[] = [];
  for (const r of rows) (isDone(r.session, now) ? done : archived).push(r);
  return { done, archived };
}

/** A worktree's heading as a row of the list: selected for its panel, and picked with others. */
export function headItem(lane: Lane): LaneItem {
  return { kind: 'lane', key: lane.id, lane };
}

/** A group's rows as the keyboard goes through them: its worktree heading, then its sessions.
 *  A repo's heading isn't a row. */
export function groupHeadRows(g: SessionGroup): (SessionItem | LaneItem)[] {
  return g.lane ? [headItem(g.lane), ...g.rows] : g.rows;
}

/** A heading in the list and the sessions under it. The ones for what wants you, is running or is
 *  idle head as bays do; Snoozed as a section; and with no groups, the one section (`ALL_ROWS`)
 *  has no heading. */
export interface SessionSection {
  id: string;
  label: string;
  bay?: Bay;
  rows: SessionItem[];
}

/** The bar's groups, most urgent first: what needs you, turns that ended, then running agents. */
const ATTENTION: { bay: Bay; statuses: Status[]; queue: boolean }[] = [
  { bay: 'needs', statuses: ['needs', 'error'], queue: true },
  { bay: 'unread', statuses: ['unread'], queue: true },
  { bay: 'working', statuses: ['working'], queue: false },
];
const WORKING = ATTENTION.findIndex((g) => !g.queue);

// One set aside for its side conversation is listed with what's working (lanes.ts `listedStatus`).
const inGroup = (statuses: Status[]) => (r: SessionItem) => statuses.includes(listedStatus(r.session)) && !snoozedApart(r.session);
const byGroupTime = (a: SessionItem, b: SessionItem, latestFirst = false) => byStatusTime(a.session, b.session, latestFirst) || a.key.localeCompare(b.key);
/** Which of the bar's groups a session is in, the most urgent 0; past them all when it's in none. */
const urgency = (s: Session) => {
  const i = ATTENTION.findIndex(({ statuses }) => statuses.includes(listedStatus(s)) && !snoozedApart(s));
  return i < 0 ? ATTENTION.length : i;
};
/** Snoozed ones, the soonest back first. */
const bySnooze = (a: SessionItem, b: SessionItem) => (a.session.snoozedUntil ?? 0) - (b.session.snoozedUntil ?? 0) || a.key.localeCompare(b.key);

/**
 * The rows listed under a session, in the order its headings list sessions on their own: Needs
 * you, Your turn and Working, each the longest first, then the idle ones as a lane lists them
 * (lanes.ts `bySession`), then snoozed ones, the soonest back first. Each group goes by when its
 * status began, so a row moves when its status changes rather than as its agent works, where its
 * harness says when that was (`statusSince`); without it, its last activity stands in, as on the
 * headings.
 */
export function byHeading(a: SessionItem, b: SessionItem): number {
  const rank = (s: Session) => urgency(s) + Number(snoozedApart(s));
  const at = rank(a.session);
  return at - rank(b.session) || (at < ATTENTION.length ? byGroupTime(a, b) : at === ATTENTION.length ? bySession(a.session, b.session) : bySnooze(a, b));
}

/**
 * What a session's panel works through with ⌘⏎, `e` and ⌘]: the sessions listed that wait on you,
 * pinned ones too, Needs you then Your turn, each the longest wait first, as sorting by status
 * lists them and the queue goes through them (queue.ts `byPlace`). Snoozed ones wait their time,
 * and one on a device that's away waits for it to be back: nothing can be done to it until then, as
 * in the bar and the notch (devices.ts `floatingLanes`).
 */
export function waitingQueue(rows: SessionItem[]): SessionItem[] {
  const reached = rows.filter((r) => r.lane.device?.online !== false);
  return ATTENTION.filter((g) => g.queue).flatMap(({ statuses }) => reached.filter(inGroup(statuses)).sort(byGroupTime));
}

/**
 * When each session listed under Working came under it, as the list last had it (`was`, by row
 * key), and the times this listing goes by (`next`), for the one after it (`useSessionSections`).
 * A row under Working keeps its place while it stays there: when its status began moves under it
 * as its helpers start and report (the time it's waited on them since), as it goes from waiting
 * on them to working itself, or as a turn starts on the heels of the last, none of which takes it
 * out from under Working. One that comes back goes by when its status began: a new turn's at
 * Working's end, and one its helper's ask took to Needs you where it was, its own status
 * unchanged. Needs you and Your turn are queues, where a new wait joins the end.
 */
export interface WorkingHeld {
  was: ReadonlyMap<string, number>;
  next: Map<string, number>;
}

/** The rows under Working, each by when it came under it (`WorkingHeld`), else when its status
 *  began; the times they went by are noted in `held.next`. */
function heldInPlace<R extends { key: string; session: Session }>(rows: R[], held: WorkingHeld): R[] {
  const at = (r: R) => held.was.get(r.key) ?? statusAt(r.session);
  for (const r of rows) held.next.set(r.key, at(r));
  return rows.sort((a, b) => byRaise(a.session.raised, b.session.raised) || at(a) - at(b) || a.key.localeCompare(b.key));
}

/**
 * The sessions under their headings, in `sort`'s order; a heading with none under it is left out.
 * The headings are Needs you, Your turn and Working, in the floating bar's order, then Idle, and
 * Snoozed last, as what you put away until later (asked 2026-12-23). By status, each of the bar's
 * is the longest first (a row under Working keeping its place while it stays there with `held`),
 * Idle the one you last sent a prompt first, and Snoozed the soonest back first. By start, each is
 * the newest first. By CPU (`cores`, by session), each is the one that uses the most first, with what's
 * listed under it, and those that use as much as each other are as they are by status. With `flat` (no groups, or the list grouped by place, `groupSessions`), they're
 * one section under no heading (`ALL_ROWS`): by status in the headings' order, by start the newest
 * first.
 *
 * A helper or headless run listed with the session it works for (lanes.ts `workingFor`) goes
 * under that session (`nested`), its own in the headings' order (`byHeading`), and with `place`
 * under, so does a session it started (`listedUnder`), each as deep as it is: a helper's helper
 * under the helper (`depth`). The ones under a session go where the session would, unless
 * the helper waits on you and the session doesn't: then they're in Needs you, by the helper's wait,
 * so what it asks is seen beside the work it's for. A session it started takes them as far up as it is itself
 * (Your turn, Working), as it would be on its own.
 *
 * With `latestFirst` (`[queue] newest_first`), Needs you and Your turn by status are the latest
 * first, as the queue then goes through them; Working and the rows under a session stay as they are.
 */
export function sessionSections(rows: SessionItem[], sort: SessionSort, place: StartedPlace = 'apart', held?: WorkingHeld, flat = false, latestFirst = false, cores?: ReadonlyMap<string, number>): SessionSection[] {
  const { top, under } = families(rows, place === 'under');
  const byWait = (a: SessionItem, b: SessionItem) => byGroupTime(a, b, latestFirst);
  // What a session's place goes by: itself, the helper under it the queue goes to first, or
  // the session it started that's furthest up the bar's groups when that's further than itself. A
  // snoozed or set aside one waits only when nothing under it is further up.
  const lead = (r: SessionItem): Session => {
    if (waitingSince(r.session) != null && !heldBack(r.session)) return r.session;
    const kids = under.get(r.session.key) ?? [];
    const waiting = kids.filter((k) => waitingSince(k.session) != null && !heldBack(k.session)).sort(byWait);
    if (waiting.length > 0) return waiting[0].session;
    const ahead = kids.filter((k) => !workingFor(k.session) && urgency(k.session) < urgency(r.session)).sort((a, b) => urgency(a.session) - urgency(b.session) || (urgency(a.session) < WORKING ? byWait(a, b) : byGroupTime(a, b)));
    return ahead[0]?.session ?? r.session;
  };
  const withHelpers = (s: SessionSection): SessionSection => ({ ...s, rows: s.rows.flatMap((r) => [r, ...(under.get(r.session.key) ?? [])]) });
  const ranked = top.map((r) => ({ ...r, session: lead(r), row: r }));
  // By CPU, the one that uses the most with the rows under it: a helper's build is why its session is
  // up there.
  const used = (r: SessionItem) => [r, ...(under.get(r.session.key) ?? [])].reduce((sum, x) => sum + (cores?.get(x.session.key) ?? 0), 0);
  // A heading's rows: by start the newest first, by when each started itself; else as `byStatus`
  // has them, by its place's session (`lead`).
  const inOrder = (rs: typeof ranked, byStatus: (rs: typeof ranked) => typeof ranked) => (sort === 'started' ? newestFirst(rs, (r) => startedOf(r.row.session), (r) => r.key) : sort === 'cpu' ? byStatus(rs).sort((a, b) => used(b.row) - used(a.row)) : byStatus(rs)).map((r) => r.row);
  const headed = (queue: boolean) => (rs: typeof ranked) => (queue ? rs.sort(byWait) : held ? heldInPlace(rs, held) : rs.sort((a, b) => byGroupTime(a, b)));
  const attention = ATTENTION.map(({ bay, statuses, queue }) => ({ id: bay, label: BAY_WORD[bay], bay, rows: inOrder(ranked.filter(inGroup(statuses)), headed(queue)) }));
  const snoozed = { id: 'snoozed', label: 'Snoozed', rows: inOrder(ranked.filter((r) => snoozedApart(r.session)), (rs) => rs.sort(bySnooze)) };
  const idle: SessionSection = { id: 'idle', label: BAY_WORD.idle, bay: 'idle', rows: inOrder(ranked.filter((r) => !snoozedApart(r.session) && !ATTENTION.some((g) => g.statuses.includes(listedStatus(r.session)))), (rs) => rs.sort((a, b) => bySession(a.session, b.session))) };
  const sections = [...attention, idle, snoozed].filter((s) => s.rows.length > 0);
  if (!flat) return sections.map(withHelpers);
  const listed = sections.flatMap((s) => s.rows);
  const all = sort === 'started' ? newestFirst(top, (r) => startedOf(r.session), (r) => r.key) : sort === 'cpu' ? listed.sort((a, b) => used(b) - used(a)) : listed;
  return all.length > 0 ? [withHelpers({ id: ALL_ROWS, label: '', rows: all })] : [];
}

/** The helpers listed under each of `heads` (pinned sessions, which Pinned lists apart), as
 *  `sessionSections` would list them under those sessions, in the headings' order: each under the
 *  nearest of its sessions that's one of them, as deep as it is (`treeUnder`). One that's a head
 *  itself (pinned too) isn't, so it's listed once; a pinned helper's own helpers go under it. With
 *  `place` under, the sessions each started go under it too. */
export function helpersUnder(rows: SessionItem[], heads: ReadonlySet<string>, place: StartedPlace = 'apart'): Map<string, SessionItem[]> {
  const under = new Map<string, SessionItem[]>();
  if (heads.size === 0) return under;
  const byKey = new Map(rows.map((r) => [r.session.key, r]));
  // Each row whose climb reaches a head, under the session it names, which is that head or one
  // under it on the way.
  const kids = new Map<string, SessionItem[]>();
  for (const r of rows) {
    if (heads.has(r.session.key)) continue;
    const seen = new Set([r]);
    for (let at = r; ; ) {
      const up = listedUnder(at.session, place === 'under');
      const parent = up ? byKey.get(up) : undefined;
      if (!parent || seen.has(parent)) break;
      if (heads.has(parent.session.key)) {
        const own = listedUnder(r.session, place === 'under')!;
        kids.set(own, [...(kids.get(own) ?? []), r]);
        break;
      }
      seen.add(parent);
      at = parent;
    }
  }
  for (const r of rows) {
    const tree = heads.has(r.session.key) ? treeUnder(r, kids) : [];
    if (tree.length > 0) under.set(r.session.key, tree);
  }
  return under;
}

/** The rows that lead, and under each session's key the rows listed under it, as deep as they go
 *  (`treeUnder`): its helpers (and with `started`, the sessions it started), theirs under them. */
function families(rows: SessionItem[], started: boolean): { top: SessionItem[]; under: Map<string, SessionItem[]> } {
  const under = new Map<string, SessionItem[]>();
  if (!rows.some((r) => listedUnder(r.session, started))) return { top: rows, under };
  const byKey = new Map(rows.map((r) => [r.session.key, r]));
  // Whether a row leads: it names no listed session, or climbing from it goes round in a loop, so
  // sessions that name each other as their origin all show. One that doesn't climbs to one that
  // leads, through ones that don't either, so none goes under one that goes unlisted.
  const leads = (r: SessionItem): boolean => {
    const seen = new Set([r]);
    for (let at = r; ; ) {
      const up = listedUnder(at.session, started);
      const parent = up ? byKey.get(up) : undefined;
      if (!parent) return at === r;
      if (seen.has(parent)) return true;
      seen.add(parent);
      at = parent;
    }
  };
  const top: SessionItem[] = [];
  const kids = new Map<string, SessionItem[]>();
  for (const r of rows) {
    if (leads(r)) top.push(r);
    else {
      const own = listedUnder(r.session, started)!;
      kids.set(own, [...(kids.get(own) ?? []), r]);
    }
  }
  for (const r of top) {
    const tree = treeUnder(r, kids);
    if (tree.length > 0) under.set(r.session.key, tree);
  }
  return { top, under };
}

/** The rows listed under `head`, a level at a time: the ones `kids` has under its key (the session
 *  each names, lanes.ts `listedUnder`) in the headings' order (`byHeading`), each followed by its
 *  own a level deeper (`depth`), and `elsewhere` when it works in another worktree than the
 *  session it's under. */
function treeUnder(head: SessionItem, kids: ReadonlyMap<string, SessionItem[]>, depth = 1): SessionItem[] {
  return [...(kids.get(head.session.key) ?? [])].sort(byHeading).flatMap((k) => [{ ...k, nested: true, depth, elsewhere: k.lane.id !== head.lane.id }, ...treeUnder(k, kids, depth + 1)]);
}

/** A section's rows a family at a time: each session at the top, with the rows nested under it
 *  (`sessionSections`), which follow it. */
export function familiesOf(rows: readonly SessionItem[]): { head: SessionItem; kids: SessionItem[] }[] {
  const out: { head: SessionItem; kids: SessionItem[] }[] = [];
  for (const r of rows) {
    const last = out[out.length - 1];
    if (r.nested && last) last.kids.push(r);
    else out.push({ head: r, kids: [] });
  }
  return out;
}

/** `sessionSections` for the list, each row under Working holding its place from one listing to
 *  the next while it stays there (`WorkingHeld`). Run twice on the same rows, it lists them the same
 *  way, as the times it keeps are the ones it went by. */
export function useSessionSections(rows: SessionItem[], sort: SessionSort, place: StartedPlace, flat: boolean, latestFirst = false, cores?: ReadonlyMap<string, number>): SessionSection[] {
  const working = useRef<ReadonlyMap<string, number>>(new Map());
  return useMemo(() => {
    const next = new Map<string, number>();
    const sections = sessionSections(rows, sort, place, { was: working.current, next }, flat, latestFirst, cores);
    working.current = next;
    return sections;
  }, [rows, sort, place, flat, latestFirst, cores]);
}

/** The sessions in `sort`'s order, as their headings list them: the order the keyboard goes in. */
export function sortSessions(rows: SessionItem[], sort: SessionSort, place: StartedPlace = 'apart'): SessionItem[] {
  return sessionSections(rows, sort, place).flatMap((s) => s.rows);
}

/** Sessions' tools in the bar over the list (ListBar.tsx): how the list is sorted, what groups
 *  it, where a session another one started goes, how much each row says, and what narrows it
 *  (`panel`, ViewFilters.tsx), with the chips of the filters on (`filters`). */
export function SessionsBar({ sort, onSort, group, plainGroup, onGroup, started, onStarted, lines, onLines, panel }: { sort: SessionSort; onSort: (sort: SessionSort) => void; group: SessionGroupBy; plainGroup: SessionGroupBy; onGroup: (group: SessionGroupBy) => void; started: StartedPlace; onStarted: (place: StartedPlace) => void; lines: RowLines; onLines: (lines: RowLines) => void; panel?: ReactNode }) {
  return (
    <ListTools label="How Sessions is listed">
      <ViewMenu
        label="How Sessions is listed"
        settings={[
          viewSetting('Sort', SESSION_SORTS, sort, 'status', onSort, byWords),
          viewSetting('Group', SESSION_GROUPS, group, plainGroup, onGroup, groupWords),
          viewSetting('Started sessions', STARTED_PLACES, started, 'apart', onStarted, () => 'started under their session'),
          rowsSetting(SESSION_ROWS, lines, onLines),
        ]}
        filters={panel}
      />
    </ListTools>
  );
}

/** The heading over the bots and orchestrators that lead Sessions: Bots once a bot is among them. */
function leadsHead(rows: readonly SessionItem[]): { label: string } {
  const one = rows.length === 1;
  if (rows.some((r) => r.session.bot)) return { label: one ? 'Bot' : 'Bots' };
  return { label: one ? 'Orchestrator' : 'Orchestrators' };
}

/** Whether a leading row leaves out where it works: a lone orchestrator's, which keeps watch from a
 *  chat of its own; a bot's says the worktree it works in. */
function saysNoPlace(r: SessionItem, rows: readonly SessionItem[]): boolean {
  return rows.length === 1 && !r.session.bot;
}

/** The drag of the bots' own rows under Bots (`botKeys`, in your order), among themselves and
 *  nowhere else (bots.ts `useBotOrder`). What's under a bot is dragged as it is in the list
 *  (`listed`), and lands there: the bots' list, marked theirs, is passed over. */
function useBotDrag(rows: readonly SessionItem[], keys: readonly string[] = [], onPlace?: (key: string, index: number) => void) {
  const bot = (key: string) => rows.find((r) => r.session.key === key)?.session.bot;
  // Dragged out of the window, a bot's row pins the bot, whose card follows it across its sessions.
  const drag = useRowDrag({ onPlace, desktop: (key) => botPin(bot(key)), label: (key) => bot(key)?.name ?? '' });
  /** How the rows of `head`'s family under Bots are dragged. */
  const held = (head: SessionItem, listed: (x: SessionItem) => DragProps | undefined) => (x: SessionItem) => {
    if (x !== head) return listed(x);
    const at = onPlace ? keys.indexOf(x.session.key) : -1;
    return at >= 0 ? drag.rowProps(x.session.key, at, keys.length) : undefined;
  };
  return { held, listProps: drag.listProps, ghost: drag.ghost };
}

interface SessionsViewProps {
  /** The bots' rows and the orchestrators' sessions for what the view shows (orchestrators.ts
   *  `leadRows`), which lead it, above everything, and aren't pinned: turned off, one leaves. */
  orchestrators?: SessionItem[];
  /** Of those, the bots' own rows by their sessions' keys, in your order, and moving one to
   *  insertion point `index` among them: they're dragged among themselves (bots.ts `useBotOrder`). */
  botKeys?: readonly string[];
  onPlaceBot?: (key: string, index: number) => void;
  /** Every bot's row, listed or not; with none, the orchestrators' sessions go under a heading of
   *  their own. */
  bots?: readonly SessionItem[];
  /** Which bots `orchestrators` lists, and changing it. */
  botsShown?: BotsShown;
  onBotsShown?: (next: BotsShown) => void;
  /** The sessions hearing a meeting now, which lead the list while they hear, pinned or not. */
  listening: SessionItem[];
  pinned: SessionItem[];
  /** The pinned ones snoozed out of sight, for the chip on Pinned's heading that lists them. */
  snoozedPins?: SnoozedPins;
  /** The helpers listed under each listening and pinned session (`helpersUnder`). */
  topHelpers?: Map<string, SessionItem[]>;
  /** Everything under each bot's session, the helpers at work its rows leave out too
   *  (boardLists.ts `botFamilyListed`), which its face's badge and hover card go by. */
  botFamilies?: ReadonlyMap<string, readonly SessionItem[]>;
  /** The rest under their headings, in `sort`'s order. */
  sections: SessionSection[];
  /** The rest grouped instead, when the list is grouped (`groupSessions`), and what the groups'
   *  headings do. */
  groups?: GroupedSessions | null;
  groupActs?: GroupActs;
  /** Sorted by start, the rows show when each started where they'd show when it was last active. */
  sort: SessionSort;
  /** Two lines a session, or one. */
  lines: RowLines;
  now: number;
  selectedKey: string | null;
  /** The rows picked together with the selected one, when there are several. */
  picked: ReadonlySet<string>;
  /** A row's element id, a session's or a worktree's heading's, by its key. */
  domId: (row: { key: string }) => string;
  /** A row pressed with the primary button, alone or with ⌘ or ⇧: a right-click leaves the
   *  selection alone. */
  onSelect: (row: SessionItem, how: SelectHow) => void;
  onOpen: (row: SessionItem) => void;
  /** Right-click on a row. */
  onContextMenu: (row: SessionItem) => void;
  /** Open PRs associated with a session (direct or via its helpers), by session key. */
  prsFor?: (sessionKey: string) => readonly Pr[] | undefined;
  /** Right-click on one of a row's PRs: the PR's menu. */
  onPrMenu: (row: SessionItem, pr: Pr) => void;
  /** A click on one of a row's PRs: shows it in PRs. */
  onPrShow: (row: SessionItem, pr: Pr) => void;
  /** A double-click on one of a row's PRs: opens it on GitHub. */
  onPrOpen: (row: SessionItem, pr: Pr) => void;
  /** Puts a session at insertion point `index` among the pinned ones showing: a pinned one
   *  moves there, another is pinned there. */
  onPlacePinned: (key: string, index: number) => void;
  /** Unpins a session: its row dragged from the pinned ones down to the list, or out of the window. */
  onUnpin: (key: string) => void;
  /** Every pinned session, those listed under Listening while they hear among them. */
  pinnedKeys: ReadonlySet<string>;
  /** What a session's row pins to the desktop when it's dragged out of the window, if it can be. */
  desktop: (row: SessionItem) => DesktopPinned | null;
  /** Archived sessions, listed under the Done & Archived fold at the end, the Done ones with a
   *  check for their box (`doneApart`). */
  archived: SessionItem[];
  /** While a search is on with Done & Archived shut: list only the Done ones of `archived`, and
   *  offer the rest it found (boardLists.ts `archivedListed`). */
  archivedDoneOnly?: boolean;
  /** Total archived sessions matching the current view/filters (shown on the section badge even
   *  while folded and before all pages have been loaded). Defaults to `archived.length`. */
  archivedCount?: number;
  /** Whether more archived pages can be fetched via `onLoadMoreArchived`. */
  archivedHasMore?: boolean;
  /** True while the first page of archived sessions is loading. */
  archivedLoading?: boolean;
  /** True while the next page of archived sessions is loading. */
  archivedLoadingMore?: boolean;
  /** Error message when reading archived sessions failed. */
  archivedError?: string | null;
  onLoadMoreArchived?: () => void;
  onRetryArchived?: () => void;
  /** Whether a section (`orchestrators`, `listening`, `pinned`, `pinnedGroups`, a status's id,
   *  or `archived`) is folded, and its header toggle handler (undefined when non-toggleable, e.g.
   *  active sections while searching). */
  sectionFolded?: (id: string) => boolean;
  sectionToggle?: (id: string) => (() => void) | undefined;
  /** Whether a search is on, which lists what it finds, so a way back from listing every helper
   *  stays offered (lanes.ts `foldsOf`). */
  searching?: boolean;
  /** Todos a session is linked to, for its chip. */
  todosFor?: (sessionKey: string) => Todo[] | undefined;
  /** A session's helpers, for their chip on its row. */
  helpersOf?: (sessionKey: string) => HelperCount | undefined;
  /** The sessions whose every helper the list shows under them, which their chip's double-click
   *  turns on and off (`onToggleHelpers`). */
  helpersShown?: ReadonlySet<string>;
  onToggleHelpers?: (sessionKey: string) => void;
  /** A session's headless runs, for their chip on its row; all of them are listed under it while
   *  `helpersShown` holds its `runsShownKey`, which their chip's double-click turns on and off
   *  (`onToggleRuns`). */
  runsOf?: (sessionKey: string) => RunCount | undefined;
  onToggleRuns?: (sessionKey: string) => void;
  /** A session's side conversations, counted on its row's chip and listed under it while one
   *  answers, or all of them while `helpersShown` holds its `sidesShownKey`, which their chip's
   *  double-click turns on and off (`onToggleSides`). */
  sidesOf?: (sessionKey: string) => SideCount | undefined;
  sideGlancesOf?: (sessionKey: string) => SideGlance[] | undefined;
  onToggleSides?: (sessionKey: string) => void;
  /** Shows a side conversation: its session selected, and it above the session's box. */
  onShowSide?: (sessionKey: string, side: SideGlance) => void;
  /** Pending starts for a session (`Board.starting`), listed nested under it as its helpers are. */
  startingOf?: (sessionKey: string) => Starting[] | undefined;
  /** The pending start currently shown in the panel, by its `at`, so its nested row highlights. */
  selectedStarting?: number | null;
  onShowStarting?: (parent: SessionItem, starting: Starting) => void;
  onStartingMenu?: (parent: SessionItem, starting: Starting) => void;
  /** What a helpers chip's card does with a helper (HelpersCard.tsx). */
  helperActions?: HelperActions;
  onShowTodo?: (todo: Todo) => void;
  /** Shows only the sessions with a label: a double-click on its chip on a row. */
  onFilterLabel?: (label: Label) => void;
  /** The line a session the search found by what was said in it shows (boardLists.ts
   *  `saidLinesOf`). */
  saidOf?: (sessionKey: string) => SaidLine | undefined;
  /** The copy a moved session went on as (lineage.ts `movedTargets`), and jumping to it. */
  movedToOf?: (sessionKey: string) => Placed | undefined;
  /** The bot that started a full session (lineage.ts `botStarters`), which its row names, and
   *  showing that bot. */
  startedByOf?: (sessionKey: string) => BotItem | undefined;
  onShowBot?: (bot: BotItem) => void;
  onShowSession?: (to: Placed) => void;
}

const NO_KEYS: ReadonlySet<string> = new Set();

interface ArchivedSectionProps {
  archived: SessionItem[];
  doneOnly: boolean;
  count?: number;
  hasMore?: boolean;
  loading?: boolean;
  loadingMore?: boolean;
  error?: string | null;
  onLoadMore?: () => void;
  onRetry?: () => void;
  now: number;
  folded: boolean;
  onToggle?: () => void;
  row: (r: SessionItem) => ReactNode;
}

/** The Done & Archived section at the end of Sessions, as far as they've loaded, with Show more
 *  for the rest: the Done ones first, with a check for their box (`doneApart`), then the Archived
 *  ones, each the latest first. With a
 *  search on and the section shut, only the Done ones it found, and Show earlier for what else it
 *  found; finding none Done, it stays shut, its count saying how many it found. */
function ArchivedSection({ archived, doneOnly, count, hasMore, loading, loadingMore, error, onLoadMore, onRetry, now, folded, onToggle, row }: ArchivedSectionProps) {
  const total = count ?? archived.length;
  const { done, archived: rest } = doneApart(archived, now);
  // Shut too while a search finds nothing Done, unless reading what it found failed.
  const shut = folded || (doneOnly && done.length === 0 && !error);
  if (total === 0 && !error) return null;
  // What else a search found waits behind Show earlier, counted once every one it found has
  // loaded: one kept Done for its open pull request may be on a later page than Archived ones.
  const earlierLeft = doneOnly && !hasMore ? Math.max(0, total - done.length) : 0;
  const remaining = doneOnly ? 0 : Math.max(0, total - archived.length);
  const foot = (label: string, onClick?: () => void, disabled?: boolean) => (
    <div className="ca-archived-foot">
      <button type="button" className="ca-btn ca-archived-more" disabled={disabled} onClick={onClick}>
        {label}
      </button>
    </div>
  );
  return (
    <section className="ca-bayblock ca-archived">
      <SectionHeader label="Done & Archived" count={total} folded={shut} onToggle={onToggle} />
      {!shut && (
        <div className="ca-bay-lanes">
          {loading && archived.length === 0 ? (
            <div className="ca-archived-loading">Loading archived sessions…</div>
          ) : (
            // In the order its keys and picks go by (boardLists.ts `archivedListed`).
            (doneOnly ? done : [...done, ...rest]).map(row)
          )}
          {error && (
            <div className="ca-archived-error" role="alert">
              <span>{error}</span>
              {onRetry && (
                <button type="button" className="ca-btn ca-archived-more" onClick={onRetry}>
                  Retry
                </button>
              )}
            </div>
          )}
          {!error && earlierLeft > 0 && foot(`Show ${earlierLeft} earlier`, onToggle)}
          {!error && earlierLeft === 0 && hasMore && onLoadMore && foot(loadingMore ? 'Loading…' : remaining > 0 ? `Show more (${remaining} more)` : 'Show more', onLoadMore, loadingMore)}
        </div>
      )}
    </section>
  );
}

/** How a row that isn't pinned drags, among `pinned` pinned ones: up among them to pin it, or out
 *  of the window onto the desktop. A teammate's doesn't: nothing of theirs is pinned here. */
function unpinnedDrag(rowProps: (key: string, at: number | null, count: number) => DragProps, pinned: number) {
  return (x: SessionItem) => (x.lane.teammate ? undefined : rowProps(x.session.key, null, pinned));
}

export function SessionsView(props: SessionsViewProps) {
  const { orchestrators = [], botKeys, onPlaceBot, bots = [], botsShown = 'active', onBotsShown, listening, pinned, snoozedPins, topHelpers, botFamilies, sections, groups, groupActs, sort, lines, now, selectedKey, picked, domId, onSelect, onOpen, onContextMenu, prsFor, onPrMenu, onPrShow, onPrOpen, onPlacePinned, onUnpin, pinnedKeys, desktop, archived, archivedDoneOnly = false, archivedCount, archivedHasMore, archivedLoading, archivedLoadingMore, archivedError, onLoadMoreArchived, onRetryArchived, sectionFolded, sectionToggle, searching = false, todosFor, helpersOf, helpersShown, onToggleHelpers, runsOf, onToggleRuns, sidesOf, sideGlancesOf, onToggleSides, onShowSide, startingOf, selectedStarting, onShowStarting, onStartingMenu, helperActions, onShowTodo, onFilterLabel, saidOf, movedToOf, startedByOf, onShowBot, onShowSession } = props;
  const isFolded = (id: string) => !!sectionFolded?.(id);
  const toggleSection = (id: string) => sectionToggle?.(id);
  const shown = helpersShown ?? NO_KEYS;
  const allGroups = groups ? groupsOf(groups) : [];
  const listed = groups ? allGroups.flatMap((g) => g.rows) : sections.flatMap((s) => s.rows);
  const byKey = (key: string) => [...orchestrators, ...listening, ...pinned].find((r) => r.session.key === key) ?? [...(topHelpers?.values() ?? [])].flat().find((r) => r.session.key === key) ?? listed.find((r) => r.session.key === key);
  // Only the pinned rows carry an index: the others join them when dropped among them.
  // Dragging an eligible session over a bot's face or row drops it under that bot.
  const drag = useRowDrag<BotDropTarget>({
    onPlace: onPlacePinned,
    joins: true,
    onLeave: onUnpin,
    // A pinned session under Listening leaves the pins for the desktop as one under Pinned does.
    ordered: (key) => pinnedKeys.has(key),
    desktop: (key) => {
      const r = byKey(key);
      return r ? desktop(r) : null;
    },
    label: (key) => byKey(key)?.session.title ?? '',
    dropAt: (key, x, y) => botDropAt(byKey(key), bots, x, y),
    onDrop: (key, target) => handleBotDrop(byKey(key), target),
  });
  const dropBotId = drag.dropTarget?.botId ?? null;
  // The sidebar's rows take one too, and show it (SideBots.tsx).
  useEffect(() => setBotDropOver(dropBotId), [dropBotId]);
  useEffect(() => () => setBotDropOver(null), []);
  // The groups' headings are dragged apart from the sessions: among the pinned groups, or out of
  // the window.
  const groupDrag = useGroupDrag(allGroups, groupActs);
  const botDrag = useBotDrag(orchestrators, botKeys, onPlaceBot);

  /** A session's row: `index` is its place among the pinned ones; the archived aren't dragged.
   *  In a worktree's group it leaves out what the heading says: the worktree, its PR and diff. */
  const row = (r: SessionItem, index: number | null, held?: DragProps, inWorktree = false, inRepo = false, tree?: TreeLine) => (
    <AgentRow
      key={r.key}
      lane={r.lane}
      session={r.session}
      domId={domId(r)}
      now={now}
      age={sort === 'status' ? 'active' : sort}
      slim={lines === 'one'}
      selected={(r.key === selectedKey && selectedStarting == null) || picked.has(r.key)}
      onSelect={(how) => onSelect(r, how)}
      onOpen={() => onOpen(r)}
      pinned={index != null}
      onContextMenu={() => onContextMenu(r)}
      prs={prsFor?.(r.session.key)}
      onPrMenu={(pr) => onPrMenu(r, pr)}
      onPrShow={(pr) => onPrShow(r, pr)}
      onPrOpen={(pr) => onPrOpen(r, pr)}
      todos={todosFor?.(r.session.key)}
      helpers={helpersOf?.(r.session.key)}
      helpersShown={!!helpersShown?.has(r.session.key)}
      onToggleHelpers={onToggleHelpers && (() => onToggleHelpers(r.session.key))}
      runs={runsOf?.(r.session.key)}
      runsShown={!!helpersShown?.has(runsShownKey(r.session.key))}
      onToggleRuns={onToggleRuns && (() => onToggleRuns(r.session.key))}
      sides={sidesOf?.(r.session.key)}
      sidesShown={!!helpersShown?.has(sidesShownKey(r.session.key))}
      onToggleSides={onToggleSides && (() => onToggleSides(r.session.key))}
      sideActions={onShowSide && sideActionsOf(r.session.key)}
      helperActions={helperActions}
      nested={r.nested}
      elsewhere={r.elsewhere}
      tree={tree}
      inWorktree={inWorktree}
      inRepo={inRepo}
      onShowTodo={onShowTodo}
      onFilterLabel={onFilterLabel}
      said={saidOf?.(r.session.key)}
      movedTo={movedToOf?.(r.session.key)}
      startedBy={startedByOf?.(r.session.key)}
      onShowBot={onShowBot}
      onShowMoved={onShowSession}
      drag={held}
    />
  );

  /** What a side conversations chip's card does with one, by its id: shows it. */
  const sideActionsOf = (key: string): HelperActions => ({
    show: (id) => {
      const g = sideGlancesOf?.(key)?.find((x) => x.id === id);
      if (g) onShowSide?.(key, g);
    },
  });
  /** A session's pending starts listed nested under it (`Board.starting`). */
  const startingRows = (r: SessionItem) =>
    sortStarting(startingOf?.(r.session.key)).map((s) => (tree: TreeLine) => (
      <StartingListRow
        key={`starting:${r.key}:${s.at}`}
        starting={s}
        now={now}
        selected={selectedStarting === s.at && r.key === selectedKey}
        onShow={(st) => onShowStarting?.(r, st)}
        onContextMenu={onStartingMenu && ((st) => onStartingMenu(r, st))}
        tree={tree}
      />
    ));
  /** A session's side conversations listed under it (lanes.ts `sidesListed`). */
  const sideRows = (r: SessionItem) =>
    sidesListed(sideGlancesOf?.(r.session.key), r.session.key, shown).map((g) => (tree: TreeLine) => <SideRow key={`side:${r.key}:${g.id}`} sessionKey={r.session.key} side={g} now={now} onShow={(key, side) => onShowSide?.(key, side)} tree={tree} />);
  /** Back to listing only the ones at work, as the kind's chip's double-click does. */
  const fold = (f: Fold) => (f.kind === 'helpers' ? onToggleHelpers : f.kind === 'runs' ? onToggleRuns : onToggleSides)?.(f.key);
  /** A session's row, its pending starts and side conversations, the rows nested under it each with
   *  theirs, as deep as each is, and the way back from what's listed in full under any of them,
   *  after the last row under it; joined by the thread that draws (treeLines.ts). `held` is how
   *  each row is dragged. */
  const family = (head: SessionItem, kids: SessionItem[], index: number | null, held: (r: SessionItem, index: number | null) => DragProps | undefined, inWorktree = false, inRepo = false) => {
    const folds = foldsOf([head, ...kids].map((r) => r.session), shown, { helpers: (k) => helpersOf?.(k), runs: (k) => runsOf?.(k), sides: (k) => sidesOf?.(k) }, searching, kids.find((r) => r.key === selectedKey)?.session.key ?? null);
    const lines: { depth: number; draw: (tree: TreeLine) => ReactNode }[] = [];
    // The sessions whose rows are still being listed, the deepest last: each one's folds go once
    // a row no deeper than it comes, or the family ends.
    const open: SessionItem[] = [];
    const depthOf = (r: SessionItem) => (r === head ? 0 : (r.depth ?? 1));
    const close = (to: number) => {
      while (open.length > 0 && depthOf(open[open.length - 1]) >= to) {
        const r = open.pop()!;
        for (const f of folds.filter((x) => x.key === r.session.key)) lines.push({ depth: depthOf(r) + 1, draw: (tree) => <FoldRow key={`fold:${f.kind}:${f.key}`} fold={f} head={r === head} onFold={fold} tree={tree} /> });
      }
    };
    for (const r of [head, ...kids]) {
      const depth = depthOf(r);
      close(depth);
      const at = r === head ? index : null;
      lines.push({ depth, draw: (tree) => row(r, at, held(r, at), inWorktree, inRepo, tree) });
      for (const draw of [...startingRows(r), ...sideRows(r)]) lines.push({ depth: depth + 1, draw });
      open.push(r);
    }
    close(0);
    const trees = treeLines(lines.map((l) => l.depth));
    return <Fragment key={head.key}>{lines.map((l, i) => l.draw(trees[i]))}</Fragment>;
  };
  const listedRow = unpinnedDrag(drag.rowProps, pinned.length);

  /** A group: its collapsible heading, a row of its own for a worktree, its sessions, and the
   *  way to the ones folded away. `index` is its place among the reorderable groups. */
  const group = (g: SessionGroup, index: number | null, acts: GroupActs, count: number) => (
    <GroupBlock
      key={`group:${g.key}`}
      g={g}
      acts={acts}
      now={now}
      rows
      domId={g.lane ? domId({ key: g.lane.id }) : undefined}
      selected={!!g.lane && selectedKey === g.lane.id}
      drag={g.key ? groupDrag.rowProps(g.key, index, count) : undefined}
      none={noneLabel(g.by, 'No worktree')}
    >
      {familiesOf(g.rows).map(({ head, kids }) => family(head, kids, null, listedRow, !!g.lane, !g.lane && !!g.repo))}
    </GroupBlock>
  );
  const reorderCount = groups ? groups.groups.filter((g) => g.key !== '').length : 0;
  const pinsCount = pinned.length + (snoozedPins?.pins.length ?? 0);
  const listedCount = pinsCount + (groups ? groups.groups.length : sections.length);
  return (
    <>
      {(bots.length > 0 || orchestrators.length > 0) && (
        // Above the list its rows are dragged in: an orchestrator's session isn't pinned or grouped
        // (a bot's moves among the bots, `useBotDrag`), and says no worktree, since it keeps watch
        // from a chat of its own. Where several are listed (All projects), their rows' chips also
        // say what each keeps watch over (LaneRow.tsx `PlaceChip`). The bots lead with them
        // (BotRows.tsx; which of them, bots.ts `botsListedRows`), saying where each works, its helpers under it; what's under one is dragged
        // as it would be in the list.
        <section className="ca-bayblock ca-orchestrators">
          {bots.length > 0 ? (
            <BotsHeading
              bots={bots}
              count={orchestrators.length}
              under={(k) => (botFamilies ?? topHelpers)?.get(k)}
              shown={botsShown}
              onShown={(next) => onBotsShown?.(next)}
              folded={isFolded('orchestrators')}
              onToggle={toggleSection('orchestrators')}
              selectedKey={selectedKey}
              drop={dropBotId === NEW_BOT_DROP}
              now={now}
            />
          ) : (
            <SectionHeader {...leadsHead(orchestrators)} count={orchestrators.length} folded={isFolded('orchestrators')} onToggle={toggleSection('orchestrators')} />
          )}
          {!isFolded('orchestrators') && orchestrators.length > 0 && (
            <div className="ca-bay-lanes" {...botDrag.listProps}>
              {orchestrators.map((r) => r.archivedBot ? (
                <ArchivedBotRow key={r.key} id={domId(r)} bot={r.archivedBot} selected={r.key === selectedKey} onSelect={() => onSelect(r, 'one')} onMenu={() => onContextMenu(r)} />
              ) : (
                <BotDropSlot key={r.key} botId={r.lane.device ? undefined : r.session.bot?.id} dropBotId={dropBotId}>
                  {family(r, topHelpers?.get(r.session.key) ?? [], null, botDrag.held(r, listedRow), saysNoPlace(r, orchestrators))}
                </BotDropSlot>
              ))}
            </div>
          )}
        </section>
      )}
      {listening.length > 0 && (
        // Above the list its rows are dragged in, so a session that's hearing isn't dragged among
        // the pins: it keeps its place here while it hears, and goes out of the window to the
        // desktop as any row does.
        <section className="ca-bayblock ca-listening">
          <SectionHeader label="Listening" count={listening.length} folded={isFolded('listening')} onToggle={toggleSection('listening')} />
          {!isFolded('listening') && <div className="ca-bay-lanes">{listening.map((r) => family(r, topHelpers?.get(r.session.key) ?? [], null, listedRow))}</div>}
        </section>
      )}
      {listedCount > 0 && (
        <div className="ca-sessionlist" data-drag-list>
          {/* The first pin lands at the top of the list. */}
          {pinned.length === 0 && drag.dropIndex === 0 && <div className="ca-dropline" />}
          {pinsCount > 0 && (
            <PinnedSection
              items={pinned}
              snoozed={snoozedPins}
              folded={isFolded('pinned')}
              onToggle={toggleSection('pinned')}
              // Its helpers under it, not pinned themselves: they move with it.
              row={(r, i) => family(r, topHelpers?.get(r.session.key) ?? [], i, (x, at) => drag.rowProps(x.session.key, at, pinned.length))}
            />
          )}
          {groups && groupActs ? (
            groups.groups.map((g, i) => group(g, g.key ? i : null, groupActs, reorderCount))
          ) : (
            sections.map((s) => {
              // With no groups, one list under no heading, which nothing folds.
              const f = s.id !== ALL_ROWS && isFolded(s.id);
              return (
                <section key={s.id} className="ca-bayblock">
                  {s.id === ALL_ROWS ? null : s.bay ? <BayHeader bay={s.bay} count={s.rows.length} folded={f} onToggle={toggleSection(s.id)} /> : <SectionHeader label={s.label} count={s.rows.length} folded={f} onToggle={toggleSection(s.id)} />}
                  {!f && <div className="ca-bay-lanes">{familiesOf(s.rows).map(({ head, kids }) => family(head, kids, null, listedRow))}</div>}
                </section>
              );
            })
          )}
        </div>
      )}
      <ArchivedSection
        archived={archived}
        doneOnly={archivedDoneOnly}
        count={archivedCount}
        hasMore={archivedHasMore}
        loading={archivedLoading}
        loadingMore={archivedLoadingMore}
        error={archivedError}
        onLoadMore={onLoadMoreArchived}
        onRetry={onRetryArchived}
        now={now}
        folded={isFolded('archived')}
        onToggle={toggleSection('archived')}
        row={(r) => family(r, [], null, () => undefined)}
      />
      {drag.ghost}
      {groupDrag.ghost}
      {botDrag.ghost}
    </>
  );
}
