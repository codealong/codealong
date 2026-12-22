// Where sessions came from (`Session.origin`): a fork of another session (or a move, from
// another account), or started by another session's agent. The Canvas view and the cards pinned to the desktop draw a line from the
// session it came from to the one that came of it while either is hovered or selected; this is
// the line's shape, which both draw the same way.
//
// Cards often sit in a column, one under the other, where a straight line between their middles
// would run under the cards and show only in the gap between them. So the line leaves and meets
// the cards at their sides: the sides that face each other when there's room between them, else
// both on one side, bowing out past the cards.

import { botOfStandIn, earlierSession, standIn } from './bots';
import { shortOf } from './devices';
import { AGENT_BAY, heldBack, listedStatus, sideTitle, type Placed } from './lanes';
import type { Board, BotItem, Session, SessionOrigin, SideGlance, Starting } from './types';

export interface Pt {
  x: number;
  y: number;
}

export interface Box {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** A cubic Bézier: from `a` to `b`, pulled toward `c1` and `c2`. */
export interface Curve {
  a: Pt;
  c1: Pt;
  c2: Pt;
  b: Pt;
}

/** How far apart two cards side by side must be for the line to go straight across. */
const ACROSS_MIN = 16;

/** The line from the card `from` to the card `to`, in the same coordinates as the boxes (y down).
 *  `side` is where it bows out when they're one over the other: left unless told there's more room
 *  on the right. */
export function connector(from: Box, to: Box, side: 'left' | 'right' = 'left'): Curve {
  const midY = (r: Box) => r.y + r.h / 2;
  if (to.x - (from.x + from.w) >= ACROSS_MIN || from.x - (to.x + to.w) >= ACROSS_MIN) {
    const rightward = to.x > from.x;
    const a = { x: rightward ? from.x + from.w : from.x, y: midY(from) };
    const b = { x: rightward ? to.x : to.x + to.w, y: midY(to) };
    const pull = Math.max(24, Math.abs(b.x - a.x) / 2) * (rightward ? 1 : -1);
    return { a, c1: { x: a.x + pull, y: a.y }, c2: { x: b.x - pull, y: b.y }, b };
  }
  const bow = Math.min(90, 28 + Math.abs(midY(to) - midY(from)) * 0.15);
  if (side === 'right') {
    const a = { x: from.x + from.w, y: midY(from) };
    const b = { x: to.x + to.w, y: midY(to) };
    const out = Math.max(a.x, b.x) + bow;
    return { a, c1: { x: out, y: a.y }, c2: { x: out, y: b.y }, b };
  }
  const a = { x: from.x, y: midY(from) };
  const b = { x: to.x, y: midY(to) };
  const out = Math.min(a.x, b.x) - bow;
  return { a, c1: { x: out, y: a.y }, c2: { x: out, y: b.y }, b };
}

/** The point `t` of the way along a curve. */
export function pointAt(c: Curve, t: number): Pt {
  const u = 1 - t;
  const [k0, k1, k2, k3] = [u * u * u, 3 * u * u * t, 3 * u * t * t, t * t * t];
  return { x: k0 * c.a.x + k1 * c.c1.x + k2 * c.c2.x + k3 * c.b.x, y: k0 * c.a.y + k1 * c.c1.y + k2 * c.c2.y + k3 * c.b.y };
}

/** The curve as `n` straight pieces, for drawing with lines. */
export function polyline(c: Curve, n = 20): Pt[] {
  return Array.from({ length: n + 1 }, (_, i) => pointAt(c, i / n));
}

/** The arrowhead at the curve's end: its two barbs, from the tip back along the way it came. */
export function arrowhead(c: Curve, length = 8, spread = 0.5): [Pt, Pt] {
  // The direction it arrives from: toward the last control point, or the one before when they meet.
  const from = c.c2.x !== c.b.x || c.c2.y !== c.b.y ? c.c2 : c.c1;
  const angle = Math.atan2(from.y - c.b.y, from.x - c.b.x);
  const barb = (d: number) => ({ x: c.b.x + length * Math.cos(angle + d), y: c.b.y + length * Math.sin(angle + d) });
  return [barb(spread), barb(-spread)];
}

/** The curve as an SVG path. */
export function pathOf(c: Curve): string {
  const p = (q: Pt) => `${q.x.toFixed(1)} ${q.y.toFixed(1)}`;
  return `M ${p(c.a)} C ${p(c.c1)}, ${p(c.c2)}, ${p(c.b)}`;
}

/** How a session came of another, as the windows tell it. A fork into another account of its
 *  harness is a move (start.rs `move_to`), told by the accounts alone: the shared model has no
 *  word for it, so devices on older builds still read the origin. A session another's agent
 *  started as its helper (`Session.helper`) is that one's helper. */
export type KinHow = SessionOrigin['how'] | 'moved' | 'helper';

/** How `to` came of `from`, its origin saying `how`. */
export function kinHow(how: SessionOrigin['how'], from: Session, to: Session): KinHow {
  if (to.helper?.parent === from.key) return 'helper';
  return how === 'fork' && from.account !== to.account ? 'moved' : how;
}

/** How a session came of another, as a phrase before that one's title. */
export function originWord(how: KinHow): string {
  return how === 'fork' ? 'Forked from' : how === 'moved' ? 'Moved from' : how === 'helper' ? 'Helper of' : 'Started by';
}

/** What came of a session, as a phrase before that one's title. */
export function cameWord(how: KinHow): string {
  return how === 'fork' ? 'Forked into' : how === 'moved' ? 'Moved to' : how === 'helper' ? 'Its helper' : 'Started';
}

/** A session on the board and how it came of another, or that one of it. */
export type Kin = Placed & { how: KinHow };

/** Where a session came from and what came of it, as far as the board has them: the sessions
 *  (`to`), the headless runs its commands started apart from them (`runs`), since they come by the
 *  hundred, the side conversations asked about it (`sides`, `Board.sides`), which aren't
 *  sessions, and the starts its agent asked for whose sessions aren't here yet (`starting`,
 *  `Board.starting`). */
export interface Lineage {
  from: Kin | null;
  to: Kin[];
  runs: Kin[];
  sides: SideGlance[];
  starting: Starting[];
}

/** A session's lineage, looked up among the board's sessions where they live (`sessionHomes`),
 *  and its side conversations and the starts still on their way among the board's. A helper
 *  attached under a bot with no live session yet (`bot:<id>`) resolves to that bot's stand-in. */
export function lineageOf(session: Session, homes: Map<string, Placed>, board?: Pick<Board, 'sides' | 'starting'> & Partial<Pick<Board, 'bots' | 'lanes'>> | null): Lineage {
  const standInParent = (): Placed | undefined => {
    const key = session.helper?.parent;
    if (!key || session.helper?.pr) return undefined;
    const b = botOfStandIn(board?.bots, key);
    if (!b) return undefined;
    const lane = board?.lanes?.find((l) => l.id === b.worktree) ?? (b.worktree ? undefined : board?.lanes?.find((l) => l.startsChats));
    return lane ? { lane, session: standIn(b, lane, Date.now()) } : undefined;
  };
  const helperParent = (session.helper?.parent && !session.helper.pr ? homes.get(session.helper.parent) : undefined) ?? standInParent();
  const originFrom = session.origin ? homes.get(session.origin.key) : undefined;
  const from = helperParent
    ? { ...helperParent, how: 'helper' as const }
    : originFrom && session.origin
      ? { ...originFrom, how: kinHow(session.origin.how, originFrom.session, session) }
      : null;
  return {
    from,
    to: cameOf(session.key, homes.values()).map((p) => ({ ...p, how: kinHow(p.session.origin?.how ?? 'started', session, p.session) })),
    runs: [...homes.values()].filter((p) => p.session.headless && p.session.origin?.key === session.key && p.session.helper?.parent !== session.key).map((p) => ({ ...p, how: 'started' as const })),
    sides: board?.sides?.[session.key] ?? [],
    starting: board?.starting?.[session.key] ?? [],
  };
}

/** A start on its way, by how its prompt opens, which its session will likely be titled by. */
export function startingTitle(s: Starting): string {
  return s.opens ?? `${s.harness} on ${s.account}`;
}

/** The first non-blank line a stuck start's terminal shows, which says what it waits on (Codex's
 *  “Hooks need review”). */
export function screenHeadline(screen: string): string {
  return (screen.split('\n').find((l) => l.trim() !== '') ?? '').trim();
}

/** Where a start whose session isn't here yet stands, on one short phrase: what its terminal waits
 *  on, Waiting in its terminal, or Starting. */
export function startingState(s: Starting): string {
  if (!s.stuck) return 'Starting';
  const headline = s.screen ? screenHeadline(s.screen) : '';
  return headline ? `“${headline}”` : `Waiting in ${s.terminal ?? 'its terminal'}`;
}

/** A session's pending starts, in the order they appear under it: stuck ones first, then newest
 *  first. */
export function sortStarting(starts: readonly Starting[] | undefined): Starting[] {
  if (!starts || starts.length === 0) return [];
  return [...starts].sort((a, b) => Number(b.stuck) - Number(a.stuck) || b.at - a.at);
}

/** One line under a session's title for what came of it (SessionHeader.tsx): a session, its
 *  headless runs together (the latest first), a side conversation, or a start whose session
 *  isn't here yet, with the timestamp it orders by. */
export type CameLine = { kind: 'kin'; kin: Kin; at: number } | { kind: 'runs'; runs: Kin[]; at: number } | { kind: 'side'; side: SideGlance; at: number } | { kind: 'starting'; starting: Starting; at: number };

/** When a session in what came of another last moved, for ordering its tree (SessionHeader.tsx):
 *  a working session goes by when its turn began (`statusSince`, else `lastPromptAt` / `startedAt`)
 *  so active rows hold still as they stream; every other session goes by `lastActivity`, matching
 *  the age printed on its row so an older session attached to a bot surfaces where its recent
 *  activity puts it. */
function cameSessionAt(s: Session): number {
  if (s.status === 'working') return s.statusSince || s.lastPromptAt || s.startedAt || s.lastActivity;
  return s.lastActivity;
}

/** What came of a session, a line each, most recently active first (working ones by when their
 *  turn began, so the list holds still as they work; the rest and side conversations by their
 *  last activity, matching the age shown on each row). A start stuck in its terminal comes before
 *  them all: it waits on you, so it isn't folded away. */
export function cameLines(lineage: Pick<Lineage, 'to' | 'runs' | 'sides' | 'starting'> | null | undefined): CameLine[] {
  const lines: CameLine[] = [
    ...(lineage?.to ?? []).map((kin): CameLine => ({ kind: 'kin', kin, at: cameSessionAt(kin.session) })),
    ...(lineage?.sides ?? []).map((side): CameLine => ({ kind: 'side', side, at: side.lastAt })),
    ...(lineage?.starting ?? []).map((starting): CameLine => ({ kind: 'starting', starting, at: starting.at })),
  ];
  const runs = [...(lineage?.runs ?? [])].sort((a, b) => cameSessionAt(b.session) - cameSessionAt(a.session));
  if (runs.length > 0) lines.push({ kind: 'runs', runs, at: cameSessionAt(runs[0].session) });
  const waits = (l: CameLine) => l.kind === 'starting' && l.starting.stuck;
  return lines.sort((a, b) => Number(waits(b)) - Number(waits(a)) || b.at - a.at);
}

/** Whether `s` waits on you for something, as the board lists it: it asks you, wants an approval
 *  or ended in an error, and isn't held back (snoozed, set aside for its side conversation, its
 *  reply being read: lanes.ts `heldBack`, `listedStatus`). */
export function kinWaits(s: Pick<Session, 'status' | 'snoozedUntil' | 'aside' | 'reading'>): boolean {
  const status = listedStatus(s);
  return !heldBack(s) && (status === 'needs' || status === 'error');
}

/** Whether a session is at work, waits on you or has a turn to see, so a list that folds what's
 *  finished keeps it in sight. */
const active = (s: Session): boolean => !s.archived && AGENT_BAY[listedStatus(s)] != null;

/** Whether a line of what came of a session stays in sight in its header's tree, as Sessions keeps
 *  a helper listed under its session (lanes.ts `staysListed`): a session at work, waiting on you or
 *  with a turn to see; the headless runs while one is at work or waits on you; a side conversation
 *  answering, open above the box, or with an answer you haven't read (`answeredAt`); a start on its
 *  way. */
function inSight(l: CameLine): boolean {
  if (l.kind === 'kin') return active(l.kin.session);
  if (l.kind === 'runs') return l.runs.some((k) => active(k.session) && listedStatus(k.session) !== 'unread');
  return l.kind === 'side' ? l.side.running || l.side.open || l.side.answeredAt != null : true;
}

/** What came of a session as its header's tree lists it (SessionHeader.tsx): the lines in sight
 *  (`inSight`), what waits on you first, then as `cameLines` has them; and the rest, finished,
 *  which open under them on asking (`folded`). */
export function cameTree(lineage: Pick<Lineage, 'to' | 'runs' | 'sides' | 'starting'> | null | undefined): { shown: CameLine[]; folded: CameLine[] } {
  const lines = cameLines(lineage);
  const waits = (l: CameLine) => (l.kind === 'kin' && kinWaits(l.kin.session)) || (l.kind === 'starting' && !!l.starting.stuck);
  return { shown: lines.filter(inSight).sort((a, b) => Number(waits(b)) - Number(waits(a))), folded: lines.filter((l) => !inSight(l)) };
}

/** A session in the list of the ones behind a PR, a todo or a schedule (`workTree`): the listed one
 *  it came of and how, where it's under another, and the ones under it. */
export interface WorkRow extends Placed {
  from: { session: Session; how: KinHow } | null;
  kids: WorkRow[];
}

/** The listed session `row` came of: the one it helps, else the one that started it or that it's a
 *  fork of. */
const cameFrom = ({ session: s }: WorkRow, rows: ReadonlyMap<string, WorkRow>) => rows.get(s.helper?.parent ?? '') ?? rows.get(s.origin?.key ?? '');

/** The listed session `row` goes under: the first it came of, whatever came between, or none. The
 *  primary session is under no other, as it leads. */
function workRoot(row: WorkRow, rows: ReadonlyMap<string, WorkRow>, primary: string | null): WorkRow | null {
  const seen = new Set<string>();
  let at = row;
  while (at.session.key !== primary && !seen.has(at.session.key)) {
    seen.add(at.session.key);
    const from = cameFrom(at, rows);
    if (!from) return at === row ? null : at;
    at = from;
  }
  // Round in a circle, which no record should say, each stands on its own.
  return at === row || seen.has(at.session.key) ? null : at;
}

/**
 * The sessions behind a PR, a todo or a schedule as its panel lists them (PanelSession.tsx
 * `PanelSessions`): side by side, since none of them came of the PR or the todo, but for one that
 * came of another listed, which goes under that one as in a session's header. The primary session
 * is first, then what waits on you, then the latest active, archived ones last; the ones `apart`
 * says (a worktree's earlier work) come after all of those, in the same order. One with others
 * under it goes by whichever of them comes first, so a helper that waits on you brings up the
 * finished session it's under. `shown` keeps the primary, what's active (`active`), and what
 * `keeps` says (a schedule's latest run), each with the one it's under; with none of those, the
 * one that comes first, so there's always one to go to. The rest are finished, and fold (`folded`)
 * until every one is asked for (`all`).
 */
export function workTree(placed: readonly Placed[], { primary = null, keeps, apart }: { primary?: string | null; keeps?: (key: string) => boolean; apart?: (s: Session) => boolean } = {}): { shown: WorkRow[]; all: WorkRow[]; folded: Session[] } {
  const rows = new Map(placed.map((p) => [p.session.key, { lane: p.lane, session: p.session, from: null, kids: [] } as WorkRow]));
  const all: WorkRow[] = [];
  for (const row of rows.values()) {
    const root = workRoot(row, rows, primary);
    if (root) {
      const of = (cameFrom(row, rows) ?? root).session;
      row.from = { session: of, how: kinHow(row.session.origin?.how ?? 'started', of, row.session) };
      root.kids.push(row);
    } else all.push(row);
  }
  const place = ({ session: s }: WorkRow) => (s.key === primary ? 0 : kinWaits(s) ? 1 : s.archived ? 3 : 2);
  const away = ({ session: s }: WorkRow) => Number(!!apart?.(s));
  const order = (a: WorkRow, b: WorkRow) => away(a) - away(b) || place(a) - place(b) || cameSessionAt(b.session) - cameSessionAt(a.session);
  const kept = ({ session: s }: WorkRow) => s.key === primary || active(s) || !!keeps?.(s.key);
  const first = (row: WorkRow) => [row, ...row.kids].sort(order)[0];
  for (const row of all) row.kids.sort(order);
  all.sort((a, b) => order(first(a), first(b)));
  const some = all.flatMap((row) => {
    const kids = row.kids.filter(kept);
    return kids.length > 0 || kept(row) ? [{ ...row, kids }] : [];
  });
  const shown = some.length > 0 ? some : all.slice(0, 1).map((row) => ({ ...row, kids: row.kids.filter((kid) => kid === first(row)) }));
  const inIt = new Set(shown.flatMap((row) => [row.session.key, ...row.kids.map((k) => k.session.key)]));
  return { shown, all, folded: all.flatMap((row) => [row, ...row.kids]).flatMap((r) => (inIt.has(r.session.key) ? [] : [r.session])) };
}

/** A line of what came of a session in words, for the tooltip that lists the ones folded away. */
export function cameLineWords(line: CameLine): string {
  if (line.kind === 'kin') return `${cameWord(line.kin.how)} ${line.kin.session.title}`;
  if (line.kind === 'side') return `On the side: ${sideTitle(line.side)}`;
  if (line.kind === 'starting') return `${line.starting.helper ? 'Its helper' : 'Started'}, starting: ${startingTitle(line.starting)}`;
  return line.runs.length === 1 ? 'A headless run' : `${line.runs.length} headless runs`;
}

/** The sessions that came of `key`, among `sessions`: forks of it, ones its agent started, and its
 *  helpers, which include the automatic reviews of a PR it opened (autoreview.rs `nest_own`). Not
 *  the headless runs its commands started, which come by the hundred: its row counts those
 *  (boardLists.ts `runCounts`). */
export function cameOf<T extends { session: Session }>(key: string, sessions: Iterable<T>): T[] {
  const out: T[] = [];
  for (const x of sessions) if ((x.session.origin?.key === key && !x.session.headless) || x.session.helper?.parent === key) out.push(x);
  return out;
}

/** For every session on the board that the engine marked moved (`Session.movedTo`), maps its key
 *  to the destination copy still on the board, following any chain of `movedTo` links. Kept
 *  handoffs (`keep: true`) have no `movedTo` from the engine and are not included. */
export function movedTargets(homes: Map<string, Placed>): Map<string, Placed> {
  const direct = new Map<string, Placed>();
  for (const p of homes.values()) {
    if (p.session.headless || !p.session.movedTo) continue;
    const away = shortOf(p.session.key);
    const raw = p.session.movedTo;
    const full = raw.startsWith('@') ? raw : away ? `@${away}:${raw}` : raw;
    const target = homes.get(full);
    if (target && target.session.key !== p.session.key) direct.set(p.session.key, target);
  }
  const out = new Map<string, Placed>();
  for (const [key, first] of direct) {
    let cur = first;
    const seen = new Set<string>([key, cur.session.key]);
    while (true) {
      const next = direct.get(cur.session.key);
      if (!next || seen.has(next.session.key)) break;
      seen.add(next.session.key);
      cur = next;
    }
    out.set(key, cur);
  }
  return out;
}

/** For every full session a bot started (`codealong start` without `--helper`), maps its key to
 *  the bot (`Board.bots`): by the session that started it, its current one or an earlier one it
 *  took over from (bots.ts `earlierSession`), which is archived then and among the homes only
 *  once the Archived list has loaded it. Sessions lists one on its own unless you list started
 *  sessions under their session, so its row says which bot started it (LaneRow.tsx
 *  `StartedByChip`), or it reads as one of yours, or as a helper out of its place. Not a helper,
 *  whose row says so itself, nor a headless run, which is counted on its starter's. */
export function botStarters(homes: Map<string, Placed>, bots: readonly BotItem[] | undefined): Map<string, BotItem> {
  const out = new Map<string, BotItem>();
  if (!bots?.length) return out;
  const byId = new Map(bots.map((b) => [b.id, b]));
  for (const p of homes.values()) {
    const s = p.session;
    if (s.origin?.how !== 'started' || s.helper || s.headless || s.origin.key === s.key) continue;
    const from = s.origin.key;
    const of = homes.get(from)?.session.bot;
    const bot = (of && byId.get(of.id)) ?? bots.find((b) => b.session === from) ?? earlierSession(bots, s)?.bot;
    if (bot) out.set(s.key, bot);
  }
  return out;
}
