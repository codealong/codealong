// The quick panel's rows that are its own, beside the sessions, reviews, todos and PRs it lists
// (quick.ts) and the skills (skills.ts): what Jev suggests, the row that lists the rest of the
// sessions a search found, and Send to's. With them, what a row pins to the desktop when it's
// dragged out of the panel, and the groups the rows are listed in. Kept free of React so the
// rules have tests; ui/QuickRows.tsx draws them.

import type { PrRow, ReviewRow, RowGroup, SessionRow, TodoRow } from './quick';
import { standsIn, type BotRow } from './quickBots';
import type { BoardRow, DashboardRow, QuickType, ScheduleRow, TypeList } from './quickTypes';
import { suggestions, type BotRouteContext, type Suggestion } from './route';
import type { SkillRow } from './skills';
import { waitsOnYou } from './lanes';
import { sessionPin } from './menus/shared';
import type { Board, DesktopPinned, Lane, Route, Session } from './types';

/** The new session's Start, in the box: its key among what the arrows move through, before the rows. */
export const COMPOSE = 'compose';

/** A suggestion from Jev, as a row: who else what's typed could go to (`suggested`), a session a
 *  search may mean (`likely`), or something else to do with it (`otherwise`: `suggestedApart`). */
export interface SuggestRow {
  kind: 'suggest';
  key: string;
  group: 'suggested' | 'likely' | 'otherwise';
  s: Suggestion;
}

/** Under a search's first few sessions, the rest of them, a click away. */
export interface MoreRow {
  kind: 'more';
  key: string;
  group: 'found';
  count: number;
}

/** Last of who else a prompt could go to, the way to send it to any session, not only one Jev
 *  suggests: the box then finds the session while the prompt waits under it (`sendTo`). */
export interface SendToRow {
  kind: 'sendto';
  key: string;
  group: 'suggested';
  /** How many sessions (and bots) it could go to. */
  count: number;
  /** How many bots among them, for copy. */
  bots?: number;
}

export type Row = SessionRow | BotRow | ReviewRow | TodoRow | PrRow | SuggestRow | MoreRow | SendToRow | SkillRow | ScheduleRow | DashboardRow | BoardRow;

/** Jev's suggestions as rows. Jev knows this Mac's worktrees, so it suggests starting only while a
 *  session would start here, not on another Mac. `isolated` is either the place's `isolatesIn` (a
 *  line each) or a per-repo map (`project/repo` -> `isolatesIn`) so each suggested repo starts
 *  where its own project's agent and place would. `machines`: your other machines' worktrees,
 *  whose sessions Jev may pick too, and whether each session takes what's sent from here
 *  (`sends`). */
export function suggestRows(route: Route | null, board: Board | null, elsewhere: boolean, isolated: string | Record<string, readonly string[]>, machines: Lane[] = [], sends?: (s: Session) => boolean, botCtx?: BotRouteContext): SuggestRow[] {
  if (!board || !route) return [];
  const isolatesIn = typeof isolated === 'string' ? (isolated ? isolated.split('\n') : []) : (lane: Lane) => isolated[`${lane.project}/${lane.repo}`] ?? [];
  return suggestions(route, board, isolatesIn, machines, sends, botCtx)
    .filter((sg) => !elsewhere || sg.kind !== 'start')
    .map((sg) => ({ kind: 'suggest', key: sg.key, group: 'suggested', s: sg }));
}

/** Jev's suggestions in the groups they're listed in. For a prompt (`prompt`), who else could take
 *  it, a session that waits on your answer among them, and apart from those what else could be done
 *  with it: a start somewhere the box isn't set to, a todo, a look at a teammate's session. For a
 *  search, the sessions it may mean that aren't among those found (`found`, by key) come first. */
export function suggestedApart(rows: SuggestRow[], prompt: boolean, found: ReadonlySet<string> = new Set()): { likely: SuggestRow[]; sends: SuggestRow[]; otherwise: SuggestRow[] } {
  const out = { likely: [] as SuggestRow[], sends: [] as SuggestRow[], otherwise: [] as SuggestRow[] };
  for (const r of rows) {
    const { s } = r;
    if (s.kind === 'open' && !prompt) {
      if (!found.has(s.session.key)) out.likely.push({ ...r, group: 'likely' });
    } else if (s.kind === 'send' || s.kind === 'bot' || (s.kind === 'open' && waitsOnYou(s.session))) out.sends.push({ ...r, group: 'suggested' });
    else out.otherwise.push({ ...r, group: 'otherwise' });
  }
  return out;
}

/** Whether a row is something a search found: what its ⏎ opens. A session only Jev thinks it means
 *  isn't, as its answer comes late, when ⏎ is already Start's: that one is there to be picked. */
function isFind(r: Row): boolean {
  return (r.kind === 'session' && r.group === 'found') || (r.kind === 'bot' && standsIn(r)) || r.kind === 'pr' || (r.kind === 'todo' && r.group === 'todos') || r.kind === 'schedule' || r.kind === 'dashboard' || r.kind === 'board';
}

/** What ⏎ does until you pick a row (its key): it starts a prompt (`prompt`), opens the first thing
 *  a search found (`searching`), and with nothing typed does the first row, as it does the first
 *  skill or bot whose name you're typing. With nothing to do instead, it starts. */
export function leadingKey(rows: Row[], { prompt, searching }: { prompt: boolean; searching: boolean }): string {
  if (prompt) return COMPOSE;
  return (searching ? rows.find(isFind) : rows[0])?.key ?? COMPOSE;
}

/** What a result pins to the desktop when it's dragged out of the panel: its session, todo or
 *  PR. Null for what has no card: a session on another device or archived, a start, more results. */
export function deskPin(r: Row | undefined): DesktopPinned | null {
  if (r?.kind === 'bot') return r.device ? null : { ref: 'bot', key: r.bot.id };
  if (r?.kind === 'suggest' && r.s.kind === 'bot') return r.s.device ? null : { ref: 'bot', key: r.s.bot.id };
  const session = r?.kind === 'session' ? r : r?.kind === 'suggest' && (r.s.kind === 'send' || r.s.kind === 'open') ? r.s : null;
  if (session) return session.lane.device || session.session.archived ? null : sessionPin(session.session);
  if (r?.kind === 'todo') return { ref: 'todo', key: r.item.todo.id };
  if (r?.kind === 'pr' || r?.kind === 'review') return { ref: 'pr', key: r.pr.key };
  return null;
}

/** What the pointer holds while it drags a result. */
export function deskTitle(r: Row | undefined): string {
  if (r?.kind === 'bot') return r.bot.name;
  if (r?.kind === 'suggest' && r.s.kind === 'bot') return r.s.bot.name;
  if (r?.kind === 'session') return r.session.title;
  if (r?.kind === 'suggest' && (r.s.kind === 'send' || r.s.kind === 'open')) return r.s.session.title;
  if (r?.kind === 'todo') return r.item.todo.title || 'Untitled';
  if (r?.kind === 'pr' || r?.kind === 'review') return `#${r.pr.number} ${r.pr.title}`;
  return '';
}

/** How many there are of a group, of which `listed` are listed, for its heading: more than are, or as
 *  many. */
export function headingCount(g: RowGroup, listed: number, has: { typed: TypeList | null; type: QuickType | null; ready: { count: number } | null; recent: { count: number } | null; attention: Partial<Record<RowGroup, number>> | undefined; found: number; sendTo: { count: number } | null }): number {
  if (has.typed) return has.typed.counts[g] ?? listed;
  if (g === 'ready') return has.ready?.count ?? listed;
  if (g === 'recent') return has.recent?.count ?? listed;
  if (g === 'found') return has.type ? listed : has.found;
  if (g === 'sendto') return has.sendTo?.count ?? listed;
  return has.attention?.[g] ?? listed;
}

/** A run of rows of one group, under its heading. */
export interface RowSection {
  group: RowGroup;
  rows: Row[];
}

/** The rows in the groups they're listed in, each group's rows under its one heading, where its
 *  first row is, with the headings that are there with nothing under them. A group's rows that
 *  come apart join the first of them: a group is its heading's key (Quick.tsx), and two headings
 *  for one group left copies of old rows behind on the page, which the selection then scrolled
 *  to. The panel lists its rows in this order, so the arrows and ⌘1 to ⌘9
 *  go down them as they're drawn. The bots offered by default are listed with who else could take a
 *  prompt. `routed`: a prompt that goes to Jev; `stale`: the groups the last answer's suggestions
 *  stand in while the next is worked out; `searching`: what's typed is a search; `inSendTo`: the box
 *  finds the session a prompt goes to; `foundUnder`: the heading a search has whatever it finds, which
 *  is Sessions' but in a list of another type. */
export function rowSections(rows: Row[], { routed, searching, inSendTo, stale = [], foundUnder = 'found' }: { routed: boolean; searching: boolean; inSendTo: boolean; stale?: RowGroup[]; foundUnder?: RowGroup }): RowSection[] {
  const sections: RowSection[] = [];
  for (const r of rows) {
    const group = r.group === 'handoff' ? 'suggested' : r.group;
    const its = sections.find((s) => s.group === group);
    if (its) its.rows.push(r);
    else sections.push({ group, rows: [r] });
  }
  const has = (g: RowGroup) => sections.some((x) => x.group === g);
  // While a prompt goes to Jev, who else could take it is there before Jev answers and when it has
  // nobody to suggest, so the rows under it don't move as answers come (ui/QuickRows.tsx
  // `SuggestedStandIn`).
  if (routed && !inSendTo && !has('suggested')) sections.unshift({ group: 'suggested', rows: [] });
  if (!inSendTo) {
    for (const g of stale) {
      if (has(g)) continue;
      // Where its rows were: the sessions a search may mean come before who else could take it.
      const before = g === 'likely' ? sections.findIndex((x) => x.group === 'suggested') : -1;
      sections.splice(before < 0 ? sections.length : before, 0, { group: g, rows: [] });
    }
  }
  // While there's a search, Sessions' heading is there even with no session found: it has the box
  // that lists archived sessions too. So has Send to's, with no session found in it.
  if (searching && !has(foundUnder)) sections.unshift({ group: foundUnder, rows: [] });
  if (inSendTo && sections.length === 0) sections.push({ group: 'sendto', rows: [] });
  return sections;
}
