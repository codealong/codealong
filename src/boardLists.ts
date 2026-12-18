// What the main window's views list, worked out from the board, the sidebar's filters and the
// search: the project's sessions with the pinned ones first, its PRs and todos, and the counts
// the sidebar and the switcher show. Kanban/Canvas card rules live in boardKanban.ts and the
// React hook that wires them lives in useBoardLists.ts; these rules are pure functions with
// tests (boardLists.test.ts).

import { AGENT_BAY, botHelperListed, bySession, filterByAge, heldBack, helperAtWork, helpsAnAgent, homeOf, type HelperGlance, inboxCounts, keptCopy, listedStatus, listedUnder, prNeedsWork, runsShownKey, selfShownKey, sideTitle, snoozedApart, unattended, waitingSince, workingFor, worktreeName, type BoardRow, type Filter, type LaneCopies, type Placed } from './lanes';
import type { Pins } from './pins';
import type { RefKind } from './canvas/model';
import type { BoardDoc } from './boards/model';
import { unlistedUnderBots } from './bots';
import { ownLabels } from './boards/rules';
import { ALL_PROJECTS, hasWords, inProject, queryWords, saidLine, type SaidLine } from './quick';
import { isOpen, type TodoItem } from './todos';
import { primaryHere } from './prStatus';
import { scheduleProject } from './schedules';
import type { Board, BotItem, DevicesView, HarnessSchedule, Label, Lane, PrItem, PrSession, ProjectSummary, ScheduleItem, Session, SharedSession, SharedWorktree, TeamSessions, TextHit, Todo } from './types';
import type { ActionCounts } from './ui/ProjectSwitcher';
import { prIsOpen, prPlaces, type PrRowItem, prSessionsNow, reviewSnoozed } from './ui/PrsView';
import { doneApart, helpersUnder, type SessionItem, type StartedPlace } from './ui/SessionsView';

const ELSEWHERE = 'Elsewhere';

/** A row any of the list views shows. */
export type ListRow = BoardRow | PrRowItem | TodoItem;

/** This device's projects, then any only another device has: its worktrees go into this device's
 *  projects by repo (peers.rs), and the rest keep that device's own project, listed here too,
 *  before Elsewhere. */
export function projectsOf(here: ProjectSummary[], deviceLanes: Lane[]): ProjectSummary[] {
  const names = new Set(here.map((p) => p.name));
  const elsewhere: Map<string, number> = new Map();
  for (const l of deviceLanes) {
    if (!names.has(l.project) && !l.hidden) elsewhere.set(l.project, (elsewhere.get(l.project) ?? 0) + 1);
  }
  if (elsewhere.size === 0) return here;
  const extra = [...elsewhere].map(([name, lanes]) => ({ name, lanes, repos: [] }));
  const last = here.length > 0 && here[here.length - 1].name === ELSEWHERE ? here.length - 1 : here.length;
  return [...here.slice(0, last), ...extra, ...here.slice(last)];
}

/** The project the window shows: the one picked while the board lists it, else the first but
 *  Elsewhere, else all of them. The board lists no projects until it's read, so the one you left
 *  it on holds until then. */
export function currentProject(picked: string | null, projects: { name: string }[], loading: boolean): string {
  const known = picked === ALL_PROJECTS || projects.some((p) => p.name === picked) || (loading && !!picked);
  return known && picked ? picked : (projects.find((p) => p.name !== ELSEWHERE)?.name ?? ALL_PROJECTS);
}

/** The text search's hits by session key (useTextSearch.ts): a session whose conversation has
 *  every word typed. */
export type Said = ReadonlyMap<string, TextHit>;
const NO_HITS: Said = new Map();

/** Whether what describes something has every word of the search, by the quick panel's rule
 *  (quick.ts `hasWords`): the words in any order, a word of one or two letters among others only
 *  whole. */
function described(hay: string[], q: string): boolean {
  return hasWords(hay.join('\n').toLowerCase(), queryWords(q));
}

/** Search on the board: the worktree, its PR and the accounts and titles of its sessions, or what
 *  one of its sessions said. */
export function laneInQuery(lane: Lane, q: string, said: Said = NO_HITS): boolean {
  if (!q) return true;
  const hay = [lane.callsign, lane.repo, lane.branch ?? '', lane.headline, lane.path, lane.pr ? `#${lane.pr.number} ${lane.pr.title}` : '', ...lane.sessions.map((s) => `${s.account} ${s.title}`)];
  return described(hay, q) || lane.sessions.some((s) => said.has(s.key));
}

/** Whether a session in the Sessions view is found by what describes it: the session, then its
 *  worktree and PR. */
function sessionDescribed(r: SessionItem, q: string): boolean {
  const { lane, session: s } = r;
  return described([s.title, s.account, s.excerpt ?? '', lane.callsign, lane.repo, lane.branch ?? '', lane.pr ? `#${lane.pr.number} ${lane.pr.title}` : '', ...(s.labels ?? []).map((l) => l.name)], q);
}

/** Search in the Sessions view: what describes the session, or what was said in it. */
export function sessionInQuery(r: SessionItem, q: string, said: Said = NO_HITS): boolean {
  return !q || sessionDescribed(r, q) || said.has(r.session.key);
}

/** The line each session found only by what was said in it shows under its title, by its key, as
 *  the quick panel shows one. */
export function saidLinesOf(items: SessionItem[], q: string, said: Said): Map<string, SaidLine> {
  const out = new Map<string, SaidLine>();
  if (!q || said.size === 0) return out;
  const words = queryWords(q);
  for (const r of items) {
    const hit = said.get(r.session.key);
    if (hit && !sessionDescribed(r, q)) out.set(r.session.key, saidLine(hit, words));
  }
  return out;
}

/** The status filters, applied to one session: any of them. */
export function sessionInFilter(r: SessionItem, fs: readonly Filter[]): boolean {
  return fs.length === 0 || fs.some((f) => sessionIn(r, f));
}

export function sessionIn(r: SessionItem, f: Filter): boolean {
  const pr = r.lane.pr;
  const status = listedStatus(r.session);
  switch (f) {
    case 'needs':
      return status === 'needs' || status === 'error';
    case 'working':
    case 'unread':
      return status === f;
    case 'review':
      return !!pr && pr.state !== 'merged' && pr.state !== 'closed';
    case 'work':
      return prNeedsWork(r.lane.pr);
    default:
      return r.lane.bay === f;
  }
}

/** Search in the PRs view: number (`#123` or `123`), title, author, branch, repo, labels, or what
 *  a session that worked on it said. */
export function prInQuery(r: PrRowItem, q: string, said: Said = NO_HITS): boolean {
  if (!q) return true;
  const p = r.pr;
  const labels = (p.labels ?? []).map((l) => l.name);
  return described([`#${p.number}`, p.title, p.author ?? '', p.head, p.repoSlug, ...labels], q) || r.sessions.some(({ session }) => said.has(session.key));
}

/** Search in the Todo view: the title, the description, labels, and the worktrees and sessions
 *  it's linked to, or what one of those sessions said. */
export function todoInQuery(r: TodoItem, q: string, said: Said = NO_HITS): boolean {
  if (!q) return true;
  const hay = [
    r.todo.title,
    r.todo.description,
    ...r.labels.map((l) => l.name),
    ...r.places.map((p) => `${p.lane.callsign} ${p.lane.branch ?? ''}`),
    ...r.sessions.map((s) => `${s.session.account} ${s.session.title}`),
  ];
  return described(hay, q) || r.sessions.some(({ session }) => said.has(session.key));
}

/** The status filters, applied to a PR and the sessions that worked on it: any of them. */
export function prInFilter(r: PrRowItem, fs: readonly Filter[]): boolean {
  return fs.length === 0 || fs.some((f) => prIn(r, f));
}

export function prIn(r: PrRowItem, f: Filter): boolean {
  const p = r.pr;
  switch (f) {
    case 'needs':
    case 'working':
    case 'unread':
      return prSessionsNow(r).some((s) => AGENT_BAY[listedStatus(s)] === f);
    case 'review':
      return prIsOpen(p);
    case 'work':
      return prNeedsWork(p);
    default:
      return false;
  }
}

/** What the sidebar narrows a view to beside its statuses: Sessions to agents (accounts) and the
 *  labels you put on them, PRs to repos, their labels and who opened them, Todo and the Board view
 *  (Kanban and Canvas) to labels. Each takes any number of picks, none showing everything; a row shows when it has
 *  any of a facet's picks and every facet holds. A session's labels are picked by name in any case
 *  (`labelPick`), since a session on another device wears that Mac's labels; todos' by id. */
export type FacetId = 'agents' | 'sessionLabels' | 'repos' | 'prLabels' | 'authors' | 'labels';
export type Facets = Partial<Record<FacetId, readonly string[]>>;

export const FACET_WORD: Record<FacetId, string> = { agents: 'Agents', sessionLabels: 'Labels', repos: 'Repos', prLabels: 'Labels', authors: 'Authors', labels: 'Labels' };

/** The facets the sidebar offers in each view. */
export function facetsIn(view: string): FacetId[] {
  return view === 'sessions' ? ['agents', 'sessionLabels'] : view === 'prs' ? ['repos', 'prLabels', 'authors'] : view === 'todo' || view === 'kanban' || view === 'canvas' ? ['labels'] : [];
}

/** One pick a facet offers, with how many of the view's rows it would show. */
export interface FacetOption {
  id: string;
  label: string;
  count: number;
  /** A PR label's color on GitHub (six hex digits), or a todo label's. */
  color?: string;
  title?: string;
}

const holds = (picks: readonly string[] | undefined, has: (pick: string) => boolean) => !picks?.length || picks.some(has);

/** Picks one, or unpicks it. */
export function togglePick(f: Facets, id: FacetId, pick: string): Facets {
  const picks = f[id] ?? [];
  return { ...f, [id]: picks.includes(pick) ? picks.filter((p) => p !== pick) : [...picks, pick] };
}

/** Only this one, or everything again when it's the only one picked: a chip's double-click on a
 *  row (a repo's, a label's). */
export function onlyPick(f: Facets, id: FacetId, pick: string): Facets {
  const picks = f[id] ?? [];
  return { ...f, [id]: picks.length === 1 && picks[0] === pick ? [] : [pick] };
}

/** The facets with picks, among the ones `view` offers. */
export function facetsOn(f: Facets, view: string): FacetId[] {
  return facetsIn(view).filter((id) => (f[id]?.length ?? 0) > 0);
}

/** A facet's pick as a chip on the strip over the list (ListBar.tsx `FilterChips`). */
export interface FacetChip {
  facet: FacetId;
  pick: string;
  /** What the chip says: the pick's name, or its id (`atlas/api`) where another pick of the
   *  facet has the same name, so each chip says which it takes off. */
  label: string;
  /** What it narrows to, with the facet's word, which its × names: `Repos: atlas/api`. */
  name: string;
  /** Its tooltip: `name`, with what the sidebar's tooltip adds (a repo's full name, a label's
   *  description). */
  title: string;
}

/** The picks of the facets the sidebar shows, as the strip's chips, in the sidebar's order. */
export function facetChips(facets: { id: FacetId; label: string; options: FacetOption[]; picked: readonly string[] }[]): FacetChip[] {
  return facets.flatMap((f) => {
    const picks = f.picked.map((pick) => {
      const o = f.options.find((x) => x.id === pick);
      return { pick, said: o?.label ?? pick, more: o?.title };
    });
    return picks.map(({ pick, said, more }) => {
      const label = picks.some((p) => p.pick !== pick && p.said === said) ? pick : said;
      const name = `${f.label}: ${label}`;
      return { facet: f.id, pick, label, name, title: more && more !== label ? `${name} · ${more}` : name };
    });
  });
}

/** A session label's pick: its name in lower case. */
export const labelPick = (l: Pick<Label, 'name'>) => l.name.toLowerCase();

export function sessionInFacets(r: SessionItem, f: Facets): boolean {
  return holds(f.agents, (a) => r.session.account === a) && holds(f.sessionLabels, (name) => (r.session.labels ?? []).some((l) => labelPick(l) === name));
}

export function prInFacets(r: PrRowItem, f: Facets): boolean {
  return holds(f.repos, (slug) => r.pr.repoSlug === slug) && holds(f.prLabels, (name) => (r.pr.labels ?? []).some((l) => l.name === name)) && holds(f.authors, (login) => r.pr.author === login);
}

export function todoInFacets(r: TodoItem, f: Facets): boolean {
  return holds(f.labels, (id) => r.todo.labels.includes(id));
}

/** Each pick's count, the most first, then by name; a pick with none left is still offered while
 *  it's picked, so it can be unpicked. */
function optionsOf<T>(rows: T[], keys: (r: T) => string[], picked: readonly string[] | undefined, label: (id: string) => Omit<FacetOption, 'id' | 'count'>): FacetOption[] {
  const counts = new Map<string, number>();
  for (const r of rows) for (const k of new Set(keys(r))) counts.set(k, (counts.get(k) ?? 0) + 1);
  for (const p of picked ?? []) if (!counts.has(p)) counts.set(p, 0);
  return [...counts]
    .map(([id, count]) => ({ id, count, ...label(id) }))
    .sort((a, b) => b.count - a.count || a.label.localeCompare(b.label));
}

/** Sessions' agents: each account with how many of `rows` it has, of those the labels picked let
 *  through. */
export function agentOptions(rows: SessionItem[], f: Facets): FacetOption[] {
  return optionsOf(
    rows.filter((r) => sessionInFacets(r, { ...f, agents: [] })),
    (r) => [r.session.account],
    f.agents,
    (id) => ({ label: id }),
  );
}

/** The labels on sessions: each with how many of `rows` wear it, of those the agents picked let
 *  through, named and colored as the first of them wears it. */
export function sessionLabelOptions(rows: SessionItem[], f: Facets): FacetOption[] {
  const through = rows.filter((r) => sessionInFacets(r, { ...f, sessionLabels: [] }));
  const worn = new Map<string, Label>();
  for (const r of through) for (const l of r.session.labels ?? []) if (!worn.has(labelPick(l))) worn.set(labelPick(l), l);
  return optionsOf(
    through,
    (r) => (r.session.labels ?? []).map(labelPick),
    f.sessionLabels,
    (pick) => {
      const l = worn.get(pick);
      return l ? { label: l.name, color: l.color, title: `Sessions you labelled ${l.name}` } : { label: pick };
    },
  );
}

/** PRs' repos, labels and authors, each counting the open PRs among `rows` that the other facets
 *  let through and the tab shown lists (`shown`), so none counts PRs a pick of it wouldn't show.
 *  Your own PRs' author is "you", first. */
export function prFacetOptions(rows: PrRowItem[], f: Facets, shown: (r: PrRowItem) => boolean = () => true): { repos: FacetOption[]; prLabels: FacetOption[]; authors: FacetOption[] } {
  const open = rows.filter((r) => prIsOpen(r.pr) && shown(r));
  const names = new Map(open.map((r) => [r.pr.repoSlug, r.pr.repo]));
  const labels = new Map(open.flatMap((r) => (r.pr.labels ?? []).map((l) => [l.name, l] as const)));
  const me = rows.find((r) => r.pr.mine && r.pr.author)?.pr.author;
  return {
    authors: optionsOf(
      open.filter((r) => prInFacets(r, { ...f, authors: [] })),
      (r) => (r.pr.author ? [r.pr.author] : []),
      f.authors,
      (login) => (login === me ? { label: 'you', title: `PRs you opened, as ${login}` } : { label: login, title: `PRs ${login} opened` }),
    ).sort((a, b) => Number(b.id === me) - Number(a.id === me)),
    repos: optionsOf(
      open.filter((r) => prInFacets(r, { ...f, repos: [] })),
      (r) => [r.pr.repoSlug],
      f.repos,
      (slug) => ({ label: names.get(slug) ?? slug.split('/').pop() ?? slug, title: slug }),
    ),
    prLabels: optionsOf(
      open.filter((r) => prInFacets(r, { ...f, prLabels: [] })),
      (r) => (r.pr.labels ?? []).map((l) => l.name),
      f.prLabels,
      (name) => ({ label: name, color: labels.get(name)?.color, title: labels.get(name)?.description ?? undefined }),
    ),
  };
}

/** Todos' labels, in your labels' order, each counting the open todos among `rows` that have it,
 *  and with `sessions` (the Kanban's), the sessions you put it on (rules.ts `ownLabels`). One
 *  picked that's since been deleted (in another window, say) is still offered, so it can be
 *  unpicked. */
export function todoLabelOptions(rows: TodoItem[], labels: Label[], f: Facets, sessions: SessionItem[] = []): FacetOption[] {
  const counts = new Map<string, number>();
  const count = (id: string) => counts.set(id, (counts.get(id) ?? 0) + 1);
  for (const r of rows) if (isOpen(r.todo)) r.todo.labels.forEach(count);
  for (const r of sessions) new Set(ownLabels(r.session, labels)).forEach(count);
  const known = labels.filter((l) => counts.has(l.id) || f.labels?.includes(l.id)).map((l) => ({ id: l.id, label: l.name, count: counts.get(l.id) ?? 0, color: l.color }));
  const gone = (f.labels ?? []).filter((id) => !labels.some((l) => l.id === id)).map((id) => ({ id, label: 'Deleted label', count: 0 }));
  return [...known, ...gone];
}

/** The schedules the Schedules view lists: those in the project shown (schedules.ts
 *  `scheduleProject`, which a bot's schedule takes from its bot; every one under All projects), as
 *  the find narrows them. */
export function schedulesIn(items: ScheduleItem[], lanes: Lane[], bots: readonly BotItem[] | undefined, project: string, query: string): ScheduleItem[] {
  const words = query.trim().toLowerCase();
  return items.filter((x) => (project === ALL_PROJECTS || scheduleProject(x, lanes, bots) === project) && (!words || [x.name, x.whenWords, x.run.prompt, x.run.command ?? ''].some((t) => t.toLowerCase().includes(words))));
}

/** The schedules the harnesses keep that the Schedules view lists: in the project shown, by the
 *  worktree of the session each wakes, or of the folder it starts its own in (every one under All
 *  projects; under a project, none whose place can't be told), as the find narrows them. */
export function harnessSchedulesIn(items: HarnessSchedule[], homes: ReadonlyMap<string, Placed>, lanes: Lane[], project: string, query: string): HarnessSchedule[] {
  const words = query.trim().toLowerCase();
  const projectsOf = (h: HarnessSchedule) => {
    const woken = h.session ? homes.get(h.session)?.lane.project : undefined;
    const started = (h.folders ?? []).map((f) => lanes.find((l) => !l.device && l.path === f)?.project);
    return [woken, ...started].filter((p): p is string => !!p);
  };
  return items.filter((h) => (project === ALL_PROJECTS || projectsOf(h).includes(project)) && (!words || [h.name, h.whenWords, h.prompt, h.kind].some((t) => t.toLowerCase().includes(words))));
}

/** A session at work, or waiting on you: listed in its schedule's panel whichever run it's from. */
const SESSION_AT_WORK: readonly Session['status'][] = ['needs', 'error', 'working', 'unread'];

/** Whether a schedule has a session at work or waiting on you: grouped, it never folds away
 *  (schedules.ts `scheduleListing`), as such a session never does in Sessions. */
export function scheduleAtWork(item: Pick<ScheduleItem, 'runs'>, homes: ReadonlyMap<string, Placed>): boolean {
  return scheduleSessions(item, homes, false).rows.some((p) => SESSION_AT_WORK.includes(p.session.status));
}

/** The sessions a schedule's panel lists (SchedulePanel.tsx), as a PR's or a todo's lists theirs:
 *  each one its runs started or sent to, the latest run's first, each followed by the sessions its
 *  agent started (what a triage found, handed on), not its helpers, which are listed under it in
 *  Sessions. Listed: the latest run's, and any other
 *  at work or waiting on you, archived ones left out; the rest only with `all`. `more` is how many
 *  are listed only then. */
export function scheduleSessions(item: Pick<ScheduleItem, 'runs'>, homes: ReadonlyMap<string, Placed>, all: boolean): { rows: Placed[]; more: number } {
  const seen = new Set<string>();
  const families: Placed[][] = [];
  const latest = (a: Placed, b: Placed) => b.session.lastActivity - a.session.lastActivity;
  for (const run of item.runs) {
    const runKey = run.session;
    if (!runKey || seen.has(runKey)) continue;
    seen.add(runKey);
    const head = homes.get(runKey);
    const kids = [...homes.values()].filter((p) => p.session.origin?.key === runKey && p.session.origin.how === 'started' && !p.session.helper && !p.session.headless && !seen.has(p.session.key)).sort(latest);
    for (const k of kids) seen.add(k.session.key);
    const family = head ? [head, ...kids] : kids;
    if (family.length > 0) families.push(family);
  }
  const listed = (p: Placed, i: number) => !p.session.archived && (i === 0 || SESSION_AT_WORK.includes(p.session.status));
  const every = families.flatMap((f, i) => f.map((p) => ({ p, listed: listed(p, i) })));
  return { rows: every.filter((x) => all || x.listed).map((x) => x.p), more: every.filter((x) => !x.listed).length };
}

const UNARCHIVED: LaneCopies = new WeakMap();

/** Every worktree with its archived sessions left out: they leave every view but the Archived list.
 *  A worktree that's the same object as at the last push gives back the same copy (`keptCopy`). */
export function unarchived(lanes: Lane[]): Lane[] {
  return lanes.map((l) => (l.sessions.some((s) => s.archived) ? keptCopy(l, UNARCHIVED, '', () => ({ ...l, sessions: l.sessions.filter((s) => !s.archived) })) : l));
}

/** The project's archived sessions, the latest first, for the Archived list: with a search, the
 *  ones it finds, so the list says how many archived sessions match and shows them. */
export function archivedIn(lanes: Lane[], project: string, query = '', said: Said = NO_HITS): SessionItem[] {
  return lanes
    .filter((l) => inProject(l, project))
    .flatMap((lane) => lane.sessions.filter((s) => !s.visitor && s.archived).map((s): SessionItem => ({ kind: 'agent', key: `${lane.id}::${s.key}`, lane, session: s })))
    .filter((r) => sessionInQuery(r, query, said))
    .sort((a, b) => b.session.lastActivity - a.session.lastActivity);
}

/** The archived sessions the Sessions view lists, of those loaded, in the order it lists them,
 *  which its keys and picks go by too: every one with Done & Archived open, the Done ones first
 *  (`doneApart`); with it shut, while a search is on, the Done ones it finds, so what you finished
 *  lately is found as the sessions still listed are; else none. */
export function archivedListed<T extends { session: Session }>(rows: readonly T[], open: boolean, searching: boolean, now: number): readonly T[] {
  const { done, archived } = doneApart(rows, now);
  if (open) return [...done, ...archived];
  return searching ? done : [];
}

/** The archived sessions in a board's project that it has by hand: a board shows what you put on
 *  it, these too, in Done (boards/rules.ts `sessionStage`). */
export function archivedOn(lanes: Lane[], doc: BoardDoc): SessionItem[] {
  const added = new Set(doc.added);
  return archivedIn(lanes, doc.project).filter((r) => added.has(`session:${r.session.key}`));
}

/** What the board shown is worked out from. */
export interface BoardPart {
  lanes: Lane[];
  sessions: SessionItem[];
  /** Every todo, and those listed (the search and filters applied). */
  todoItems: TodoItem[];
  todoRows: TodoItem[];
  prs: PrItem[];
}

/** What the board shown is worked out from, of what the window has for the project it shows:
 *  all of it on one of that project's boards, and under All projects, on another project's
 *  board, only that project's, as a board shows its own project's work wherever it's shown.
 *  `lanes` are every project's. */
export function boardPart(boardProject: string, current: string, here: BoardPart, lanes: Lane[]): BoardPart {
  if (boardProject === current) return here;
  const own = lanes.filter((l) => inProject(l, boardProject));
  const ofIt = (r: TodoItem) => r.todo.project === boardProject;
  return { lanes: own, sessions: sessionItemsOf(own), todoItems: here.todoItems.filter(ofIt), todoRows: here.todoRows.filter(ofIt), prs: here.prs.filter((p) => p.project === boardProject) };
}

/** The project a thing on a board is in: a session's or a worktree's by its worktree, a todo's or
 *  a PR's its own; null for one the board doesn't have. `lanes` are as the engine sends them, so
 *  an archived session has its project too. */
export function projectOfCard(ref: RefKind, key: string, has: { lanes: Lane[]; todos: Todo[]; prs: PrItem[] }): string | null {
  switch (ref) {
    case 'session':
      return homeOf(has.lanes, key)?.lane.project ?? null;
    case 'worktree':
      return has.lanes.find((l) => l.id === key)?.project ?? null;
    case 'todo':
      return has.todos.find((t) => t.id === key)?.project ?? null;
    case 'pr':
      return has.prs.find((p) => p.key === key)?.project ?? null;
  }
}

/** The keys of the sessions a board has by hand, which the age filter leaves on its Kanban as it
 *  leaves a pinned session in Sessions. */
export function addedSessions(doc: BoardDoc): Set<string> {
  return new Set(doc.added.flatMap((c) => (c.startsWith('session:') ? [c.slice('session:'.length)] : [])));
}

/** Each session once, in the worktree it runs in: the Sessions view's rows. */
export function sessionItemsOf(lanes: Lane[]): SessionItem[] {
  return lanes.flatMap((lane) => lane.sessions.filter((s) => !s.visitor).map((session) => sessionItemOf({ lane, session })));
}

/** A session's row in Sessions, by where it lives. */
export function sessionItemOf({ lane, session }: Placed): SessionItem {
  return { kind: 'agent', key: `${lane.id}::${session.key}`, lane, session };
}

/** A session's helpers on the board, for the chip on its row: how many, how many of them work or
 *  wait on you, and each, the most urgent first, as a lane lists its sessions (lanes.ts
 *  `bySession`). */
export interface HelperCount {
  count: number;
  working: number;
  waiting: number;
  each: HelperGlance[];
}

/** Each session's helpers (`Session.helper`), by the session's key: the ones not archived. */
export function helperCounts(items: SessionItem[]): Map<string, HelperCount> {
  return countsBy(items, (s) => s.helper?.parent ?? undefined);
}

/** The sessions `items` holds under each session's key, by `parentOf`, the archived ones left
 *  out, counted as a chip counts them and each as a row of its card (HelpersCard.tsx), the most
 *  urgent first as a lane lists its sessions, the snoozed ones after those at work, as the
 *  headings list them (lanes.ts `helperAtWork`). */
function countsBy(items: SessionItem[], parentOf: (s: Session) => string | undefined): Map<string, HelperCount> {
  const of = new Map<string, SessionItem[]>();
  const laneOf = new Map(items.map((r) => [r.session.key, r.lane.id]));
  for (const r of items) {
    const parent = r.session.archived ? undefined : parentOf(r.session);
    if (!parent) continue;
    of.set(parent, [...(of.get(parent) ?? []), r]);
  }
  const out = new Map<string, HelperCount>();
  for (const [parent, rows] of of) {
    const away = (s: Session) => (helperAtWork(s) ? 0 : snoozedApart(s) ? 1 : 2);
    const each = [...rows]
      .sort((a, b) => away(a.session) - away(b.session) || bySession(a.session, b.session))
      .map(
        ({ lane, session: s }): HelperGlance => ({
          key: s.key,
          title: s.title,
          status: listedStatus(s),
          snoozedUntil: s.snoozedUntil,
          background: s.background ?? undefined,
          since: s.statusSince ?? s.lastActivity,
          review: s.helper?.pr ? `#${s.helper.pr.split('#')[1]}` : null,
          excerpt: s.excerpt,
          account: s.account,
          model: s.model ?? null,
          worktree: lane.id === laneOf.get(parent) ? null : worktreeName(lane),
          reports: !!s.helper?.report,
        }),
      );
    const list = rows.map((r) => r.session);
    // One snoozed doesn't wait on you till its time.
    const waiting = list.filter((s) => (s.status === 'needs' || s.status === 'error') && !snoozedApart(s)).length;
    out.set(parent, { count: list.length, working: list.filter((s) => listedStatus(s) === 'working').length, waiting, each });
  }
  return out;
}

/** A session's headless runs on the board (`Session.headless`, lanes.ts `workingFor`), for the
 *  chip on its row (LaneRow.tsx `RunsChip`) and its card, as a session's helpers are counted. */
export type RunCount = HelperCount;

/** Each session's headless runs, by the session's key: the ones not archived. */
export function runCounts(items: SessionItem[]): Map<string, RunCount> {
  return countsBy(items, (s) => (s.headless ? workingFor(s) : undefined));
}

/** A session's side conversations (`Board.sides`), for the chip on its row (LaneRow.tsx
 *  `SidesChip`) and its card, as its helpers are counted: one answering counts as at work. */
export type SideCount = HelperCount;

/** Each session's side conversations, by its key: the one answering first, then the latest
 *  started. Each is a helper's glance by its id, titled by what it was first asked. */
export function sideCounts(sides: Board['sides']): Map<string, SideCount> {
  const out = new Map<string, SideCount>();
  for (const [key, list] of Object.entries(sides ?? {})) {
    if (list.length === 0) continue;
    const each = [...list]
      .sort((a, b) => Number(b.running) - Number(a.running))
      .map((g): HelperGlance => ({ key: g.id, title: sideTitle(g), status: g.running ? 'working' : 'idle', since: g.lastAt, review: null, excerpt: null, account: '', model: null, worktree: null, reports: false }));
    const working = list.filter((g) => g.running).length;
    out.set(key, { count: list.length, working, waiting: 0, each });
  }
  return out;
}

/** Whether a helper or a headless run is listed under its session however it stands: you asked
 *  for every one of its kind there (`shown`). */
function listedAll(s: Session, shown: ReadonlySet<string>): boolean {
  const parent = workingFor(s);
  return !!parent && shown.has(s.headless ? runsShownKey(parent) : parent);
}

/** The sessions whose every helper (or headless run) Sessions lists under them, with what it
 *  takes to list `helper`, which its session's chip's card shows or opens: its session added (its
 *  `runsShownKey` for a run) unless `rows` (what Sessions lists now) have the helper and it's at
 *  work or waiting on you (a run, waiting on you), so stays listed under its session
 *  (`placeHelpers`) once opening one Codealong runs clears the search and the filters (App.tsx
 *  `reveal`). A finished one a search lists now would go with the search; an active one the
 *  search or a filter leaves out is listed from all of them (`placeHelpers`'s `all`). Unchanged
 *  otherwise, so the list stays as it is. The keys that list the sessions above it in `all`
 *  (`chainOf`) that are kept already stay, as `revealing` keeps them. */
export function showingHelper(shown: string[], rows: readonly ListRow[], helper: SessionItem, all: readonly SessionItem[] = []): string[] {
  const s = helper.session;
  // A run is listed with the search cleared only while it needs you (`placeHelpers`).
  const stays = s.headless ? !unattended(s) : helperAtWork(s);
  const listed = rows.some((r) => 'session' in r && r.session.key === s.key);
  const [key, ...above] = chainOf(helper, all).flatMap(listingKey);
  if (!key || shown.includes(key) || (listed && stays)) return shown;
  return keeping(shown, [...above.filter((k) => shown.includes(k)).reverse(), key]);
}

/** What `shown` holds to list `r` under the session it works for: its session's key for a
 *  helper, its `runsShownKey` for a headless run; none for a session of yours. */
function listingKey(r: SessionItem): string[] {
  const parent = workingFor(r.session);
  return parent ? [r.session.headless ? runsShownKey(parent) : parent] : [];
}

/** `shown` with `need` last, in its order, ones there already moved there, trimmed to
 *  `HELPERS_SHOWN_MAX`: the oldest others go, never one of `need`. */
function keeping(shown: string[], need: readonly string[]): string[] {
  return need.length === 0 ? shown : [...shown.filter((k) => !need.includes(k)), ...need].slice(-HELPERS_SHOWN_MAX);
}

/**
 * The helpers and headless runs Sessions lists (lanes.ts `unattended`). A helper: under the
 * session that started one, when that's listed, while the helper works or waits on you and you
 * haven't snoozed it (SessionsView.tsx `sessionSections` puts it there), and every one of a session you asked to see
 * them all of (`shown`, its chip's double-click); the rest of a session's helpers are on its row's
 * chip (`helperCounts`). A headless run is only counted on its session's chip (`runCounts`),
 * however it stands, unless you asked to see them all there, so an eval's judge doesn't list a
 * row a call; one no session on the board started (a script in a terminal of yours) is listed as
 * a session of its own. Otherwise a helper or a run is listed on its own only while it waits on
 * you: one whose session isn't listed, and a review of a PR that waits on your review, which its
 * PR lists; or once a window asked to show one nothing lists it under (`selfShownKey`, a review
 * of a PR clicked in its panel). A search lists every one it finds. A helper's own helpers go under it in turn, so its
 * chip's double-click does too; and the helpers of a session you asked to see them all of come
 * from `all` (every session not archived), not only `rows`, since the age and status filters
 * leave out ones its chip counts. A helper you `pinned` isn't put away by its snooze: Pinned does
 * that itself (`asleepPins`).
 */
export function placeHelpers(rows: SessionItem[], searching: boolean, shown: ReadonlySet<string> = NONE, all: readonly SessionItem[] = rows, pinned: ReadonlySet<string> = NONE): SessionItem[] {
  const inRows = new Set(rows.map((r) => r.session.key));
  const more = shown.size === 0 ? [] : all.filter((r) => !inRows.has(r.session.key) && listedAll(r.session, shown));
  if (more.length === 0 && !rows.some((r) => r.session.helper || r.session.headless)) return rows;
  const candidates = [...rows, ...more];
  const onBoard = new Set(all.map((r) => r.session.key));
  const orphan = (s: Session) => !!s.headless && !onBoard.has(workingFor(s) ?? '');
  // Your own sessions, helpers and runs that need you (a helper you snoozed doesn't till its time,
  // unless you pinned it: Pinned puts that away itself, `asleepPins`) or a search found or a
  // window showed, and runs no session here started, whatever's above them.
  const own = (s: Session) => !unattended(s) && !(helpsAnAgent(s) && snoozedApart(s) && !pinned.has(s.key));
  const listed = new Set(rows.filter(({ session: s }) => searching || own(s) || orphan(s) || shown.has(selfShownKey(s.key))).map((r) => r.session.key));
  // Then the helpers under a listed session, a level at a time: the ones at work, not snoozed
  // (lanes.ts `helperAtWork`), or all of them where you asked; and its runs where you asked.
  for (let grew = true; grew; ) {
    grew = false;
    for (const { session: s } of candidates) {
      const parent = workingFor(s);
      if (listed.has(s.key) || !parent || !listed.has(parent) || !(listedAll(s, shown) || (!s.headless && helperAtWork(s, pinned.has(s.key))))) continue;
      listed.add(s.key);
      grew = true;
    }
  }
  return candidates.filter((r) => listed.has(r.session.key));
}
const NONE: ReadonlySet<string> = new Set();

/** A session and the ones Sessions lists it under, nearest first (lanes.ts `workingFor`): a run's
 *  session, a helper's, and so on up, as far as `all` has them; with `started`, a session's that
 *  started it too (`listedUnder`). */
export function chainOf(item: SessionItem, all: readonly SessionItem[], started = false): SessionItem[] {
  const byKey = new Map(all.map((r) => [r.session.key, r]));
  const chain = [item];
  for (;;) {
    const up = listedUnder(chain[chain.length - 1].session, started);
    const parent = up ? byKey.get(up) : undefined;
    if (!parent || chain.includes(parent)) break;
    chain.push(parent);
  }
  return chain;
}

/** The sessions whose helpers or runs Sessions lists them all of, with what it takes to list
 *  `item` once a window asks to show it (App.tsx `reveal`, which clears the search and the
 *  filters, and widens the age filter for its chain, `ageListingChain`): unchanged when Sessions
 *  lists it among `all` then, else with every helper or every headless run of its session listed
 *  (`listedAll`), as its chip's double-click would, and so on up its chain (`chainOf`) to a
 *  session that's listed: a run of a finished helper needs that helper listed too. One at the top
 *  of its chain that isn't listed, with no session on the board above it (a finished review of a
 *  PR, which no session started, or a helper whose session is archived), is listed on its own
 *  (`selfShownKey`). The keys it
 *  needs go last together, ones there already moved there, so trimming to `HELPERS_SHOWN_MAX`
 *  takes the oldest others, never one of them. Without it, a finished helper or a run the quick
 *  panel found, or a review clicked in its PR's panel, would be selected and not listed, and the
 *  panel would show another session. */
export function revealing(shown: string[], all: readonly SessionItem[], item: SessionItem): string[] {
  // A bot's helper at work that `placeHelpers` lists is still out of its bot's rows till asked for.
  const lists = (keys: string[]) => placeHelpers([...all], false, new Set(keys), all).some((r) => r.session.key === item.session.key) && !hiddenUnderBot(item, all, new Set(keys));
  const chain = chainOf(item, all);
  const need: string[] = [];
  for (const [i, r] of chain.entries()) {
    const next = keeping(shown, need);
    if (lists(next)) return next;
    need.push(...(i === chain.length - 1 ? [selfShownKey(r.session.key)] : listingKey(r)));
  }
  return keeping(shown, need);
}

/** The sessions you asked to see all the helpers of, with `key` added or taken out: the latest
 *  `HELPERS_SHOWN_MAX` kept, so sessions long gone don't pile up. */
export function toggleShown(shown: readonly string[], key: string): string[] {
  return shown.includes(key) ? shown.filter((k) => k !== key) : [...shown, key].slice(-HELPERS_SHOWN_MAX);
}
export const HELPERS_SHOWN_MAX = 100;

/** What the age filter lets through: sessions active since the cutoff, and pinned ones. */
function recentSession(r: SessionItem, cutoff: number, pinned: Set<string>): boolean {
  return r.session.lastActivity >= cutoff || pinned.has(r.session.key);
}

/** The sessions the Sessions view shows: recent or pinned, matching the search and the filters. */
export function shownSessionsOf(items: SessionItem[], cutoff: number, pinned: Set<string>, query: string, filter: readonly Filter[], said: Said = NO_HITS): SessionItem[] {
  return items.filter((r) => recentSession(r, cutoff, pinned) && sessionInQuery(r, query, said) && sessionInFilter(r, filter));
}

/** How many sessions the age filter lets through, whatever the search and the filters: the sidebar's count. */
export function recentSessionCount(items: SessionItem[], cutoff: number, pinned: Set<string>): number {
  return items.filter((r) => recentSession(r, cutoff, pinned)).length;
}

/** The rows that are pinned, in the pins' order. */
export function inPinOrder<T>(rows: T[], keys: string[], keyOf: (r: T) => string): T[] {
  const byKey = new Map(rows.map((r) => [keyOf(r), r]));
  return keys.flatMap((k) => byKey.get(k) ?? []);
}

/** What leads Sessions, above its headings, and the rest for them (SessionsView.tsx
 *  `sessionSections`). First the sessions hearing a meeting now (`Session.listening`), in a group
 *  of their own while they hear, in the list's order (lanes.ts `bySession`); a pinned one is there
 *  rather than among the pinned, and back in its place once it stops. Then the pinned ones, in your
 *  order. Each with the helpers listed under it (`helpersUnder`), and with `started` under, the
 *  sessions it started, which leave the rest with it. `asleep` has the pinned ones Pinned tucks
 *  away while they're snoozed (`asleepPins`). */
export function sessionTops(shown: SessionItem[], pins: Pick<Pins, 'keys' | 'set'>, started: StartedPlace): { listening: SessionItem[]; pinned: SessionItem[]; asleep: Set<string>; under: Map<string, SessionItem[]>; rest: SessionItem[] } {
  const listening = shown.filter((r) => r.session.listening).sort((a, b) => bySession(a.session, b.session));
  const hearing = new Set(listening.map((r) => r.session.key));
  const pinned = inPinOrder(shown, pins.keys, (r) => r.session.key).filter((r) => !hearing.has(r.session.key));
  const heads = hearing.size > 0 ? new Set([...hearing, ...pins.set]) : pins.set;
  const under = helpersUnder(shown, heads, started);
  const listed = new Set([...heads, ...[...under.values()].flat().map((r) => r.session.key)]);
  return { listening, pinned, asleep: asleepPins(pinned, under), under, rest: shown.filter((r) => !listed.has(r.session.key)) };
}

/** The pinned sessions Pinned lists only once you ask for them, by the chip on its heading (asked
 *  2026-12-08: a snoozed pin took the room of one at work): the ones snoozed apart (lanes.ts
 *  `snoozedApart`), less one with something listed under it that waits on you, which stays in
 *  sight with what it asks. */
export function asleepPins(pinned: readonly SessionItem[], under: ReadonlyMap<string, readonly SessionItem[]>): Set<string> {
  const asks = (r: SessionItem) => waitingSince(r.session) != null && !heldBack(r.session);
  return new Set(pinned.filter((r) => snoozedApart(r.session) && !(under.get(r.session.key) ?? []).some(asks)).map((r) => r.session.key));
}

/** The pinned PRs the PRs view's Pinned lists only once you ask for them, as `asleepPins` has it
 *  for sessions: the ones whose review or merge you snoozed (PrsView.tsx `reviewSnoozed`), which
 *  its Snoozed section has when they aren't pinned. */
export function asleepPrPins(pinned: readonly PrRowItem[]): Set<string> {
  return new Set(pinned.filter((r) => reviewSnoozed(r.pr)).map((r) => r.pr.key));
}

/** The pins a Pinned section lists, in your order: all of them while its snoozed ones are opened
 *  (`open`), and otherwise the ones that aren't `asleep`. What's dragged among them goes by these,
 *  so a pin out of sight keeps its place (pins.ts `placePinned`). */
export function pinsListed<T>(pinned: readonly T[], asleep: ReadonlySet<string>, open: boolean, keyOf: (r: T) => string): T[] {
  return open || asleep.size === 0 ? [...pinned] : pinned.filter((r) => !asleep.has(keyOf(r)));
}

/** The helpers and headless runs Sessions lists nowhere (`listed` has what it lists) that may go
 *  under a bot's session (`botTops`'s `unlisted`), since that leads Sessions apart from the rest
 *  `placeHelpers` lists them among: a helper at work, or any where you asked to see all of its
 *  session's (`shown`), and a run where you asked to see its session's runs; otherwise a run is
 *  only counted on its session's chip, as `placeHelpers` has it. */
export function unlistedHelpers(all: readonly SessionItem[], listed: ReadonlySet<string>, shown: ReadonlySet<string>): SessionItem[] {
  return all.filter(({ session: s }) => {
    if (listed.has(s.key)) return false;
    if (s.headless) return listedAll(s, shown);
    return !!s.helper?.parent && (!['idle', 'stopped'].includes(listedStatus(s)) || shown.has(s.helper.parent));
  });
}

/** What goes under each bot's session in Bots (`heads`, its row there, which leads Sessions
 *  apart from the rest), and the `rest` of Sessions (`sessionTops`'s) that's left for its headings.
 *  Under a bot: its helpers, whatever they wait on (asked 2026-12-07: one that asks you goes under
 *  its bot, not in Needs you), and with `started` under, the sessions it started, whatever they
 *  wait on; each with what's listed under it, as deep as it goes, as under a pinned session. They
 *  come from the rest (one waiting on you, or one a search found) and from `unlisted`, the helpers
 *  Sessions lists nowhere, which a bot's own at work are among, since the bot's session isn't
 *  among the rest to list them under; less those that work for a session among the rest
 *  (bots.ts `unlistedUnderBots`), which go as Sessions lists them, its filters and all. */
export function botTops(heads: readonly SessionItem[], rest: readonly SessionItem[], unlisted: readonly SessionItem[], started: StartedPlace): { under: Map<string, SessionItem[]>; rest: SessionItem[] } {
  if (heads.length === 0) return { under: new Map(), rest: [...rest] };
  const under = helpersUnder([...heads, ...unlistedUnderBots(unlisted, rest), ...rest], new Set(heads.map((r) => r.session.key)), started);
  const taken = new Set([...under.values()].flat().map((r) => r.session.key));
  return { under, rest: rest.filter((r) => !taken.has(r.session.key)) };
}

/** Of what goes under a bot's session (`family`, its rows from `botTops`, as deep as they go,
 *  under `head`), the rows Bots lists (asked 2026-12-10: helpers at work took the room of what
 *  wants you): a helper of the bot's, or of one of its helpers, only while it wants you (lanes.ts
 *  `botHelperListed`), where you asked to see all of its session's (`shown`) or it on its own, or
 *  with a row listed under it, so what asks you keeps its place in the tree. The sessions it
 *  started (with Started sessions under it) and what's under them, a helper you talk to, and a
 *  run, as `botTops` has them. The rest ride on the bot's helpers chip, whose card lists each, and
 *  still count for its face and whether its row is listed (bots.ts `botsListedRows`), which go by
 *  the whole `family`. While a search is on, `found` has what it found, and those of its helpers
 *  are listed in place of the ones that want you: `botTops` brings the bot's helpers whatever the
 *  search, and one it didn't find isn't listed, as nowhere else in Sessions. The session the panel
 *  shows (`held`) stays listed as one that wants you does, so a helper you reply to doesn't leave
 *  its row, and the panel with it, as it goes to work (asked 2026-12-17: sessions should stay put);
 *  it rides on the chip again once you pick another. */
export function botFamilyListed(head: string, family: readonly SessionItem[], shown: ReadonlySet<string>, started: StartedPlace, found: ReadonlySet<string> | null = null, held: string | null = null): SessionItem[] {
  const byKey = new Map(family.map((r) => [r.session.key, r]));
  const parentOf = (s: Session) => listedUnder(s, started === 'under');
  // The bot's own helpers and theirs, in the tree's order, a session before the ones under it.
  const workers = new Set<string>();
  for (const { session: s } of family) {
    const parent = parentOf(s);
    if (helpsAnAgent(s) && !s.headless && (parent === head || workers.has(parent ?? ''))) workers.add(s.key);
  }
  const keep = new Set<string>();
  for (const r of family) {
    const s = r.session;
    const stays = found ? found.has(s.key) : botHelperListed(s) || s.key === held;
    if (workers.has(s.key) && !stays && !listedAll(s, shown) && !shown.has(selfShownKey(s.key))) continue;
    for (let at: SessionItem | undefined = r; at && !keep.has(at.session.key); at = byKey.get(parentOf(at.session) ?? '')) keep.add(at.session.key);
  }
  return family.filter((r) => keep.has(r.session.key));
}

/** Whether a bot's rows leave `item` out (`botFamilyListed`) with `shown` as it is: a helper of
 *  the bot's, or of one of its helpers (as far up as `all` has them), that doesn't want you, and
 *  that you didn't ask to see. `placeHelpers` lists one at work under the session it works for,
 *  so `revealing` asks this too. */
export function hiddenUnderBot(item: SessionItem, all: readonly SessionItem[], shown: ReadonlySet<string>): boolean {
  const s = item.session;
  if (!helpsAnAgent(s) || s.headless || botHelperListed(s) || listedAll(s, shown) || shown.has(selfShownKey(s.key))) return false;
  const byKey = new Map(all.map((r) => [r.session.key, r.session]));
  const seen = new Set([s.key]);
  for (let at = s; ; ) {
    const up = byKey.get(workingFor(at) ?? '');
    if (!up || seen.has(up.key)) return false;
    if (up.bot?.current) return true;
    if (!helpsAnAgent(up) || up.headless) return false;
    seen.add(up.key);
    at = up;
  }
}

/** Each session's helpers as its chip counts them (`own`, from the sessions a view lists), with a
 *  bot's and those of the sessions under it (`bots`) counted from every project (`everywhere`):
 *  `botTops` takes a bot's helpers from every worktree, so its chip stands for each one its rows
 *  leave out, one at work in another project too. */
export function withBotCounts<T>(own: ReadonlyMap<string, T>, everywhere: ReadonlyMap<string, T>, bots: Iterable<string>): Map<string, T> {
  const out = new Map(own);
  for (const k of bots) {
    const c = everywhere.get(k);
    if (c) out.set(k, c);
  }
  return out;
}

/** Each session by its worktree's id and its key, in the worktree it's listed under. */
export function sessionIndexOf(lanes: Lane[]): Map<string, { lane: Lane; session: Session }> {
  const m = new Map<string, { lane: Lane; session: Session }>();
  for (const lane of lanes) for (const session of lane.sessions) m.set(`${lane.id}::${session.key}`, { lane, session });
  return m;
}

/** A PR as the PRs view lists it: with the worktrees that hold it and the sessions that worked on
 *  it, this Mac's and then those your other Macs say worked on it there (`elsewhere`, the devices
 *  view's `prSessions`), since what this Mac reads in the records it has can't see them. A session is
 *  looked up in the worktree it's listed under, which for one that made or worked in a worktree
 *  isn't its own; one in a worktree the views leave out (another Mac's, while the sidebar's
 *  Devices narrow them to this one) isn't listed. Its primary session is this Mac's, else the
 *  first listed that another machine says is its primary there: nudges are each machine's own, so
 *  that one is told by that machine. */
export function prRowOf(
  pr: PrItem,
  laneById: Map<string, Lane>,
  sessionIndex: Map<string, { lane: Lane; session: Session }>,
  elsewhere: PrSessionsElsewhere = NO_PR_SESSIONS,
  archivedByKey?: ReadonlyMap<string, { lane: Lane; session: Session }>,
): PrRowItem {
  const holding = pr.lanes.flatMap((id) => laneById.get(id) ?? []);
  const listed = [...pr.sessions, ...(elsewhere[pr.key.toLowerCase()] ?? [])];
  const found = listed.flatMap((x) => {
    const at = sessionIndex.get(`${x.lane}::${x.key}`);
    if (at) return [{ ...at, x }];
    // Hydrated archived sessions come back under their home lane, even when the PR link records a
    // visited worktree; pair them with the visited lane from `laneById` (when present) so
    // `prPlaces` preserves the visited worktree association.
    const arch = archivedByKey?.get(x.key);
    return arch ? [{ lane: laneById.get(x.lane) ?? arch.lane, session: arch.session, x }] : [];
  });
  const sessions = found.map(({ lane, session, x }) => (x.viaHelper ? { lane, session, viaHelper: true } : { lane, session }));
  const there = found.find(({ x }) => x.primary);
  const primary = primaryHere(pr) ?? (there ? { key: there.x.key, by: there.x.primary, pushes: 0, machine: there.lane.device?.name } : null);
  return { kind: 'pr', key: `pr:${pr.key}`, pr, lane: holding[0] ?? null, sessions, places: prPlaces(holding, sessions), primary };
}

/** The sessions your other Macs say worked on each PR, by its key in lowercase (DevicesView `prSessions`). */
export type PrSessionsElsewhere = Readonly<Record<string, readonly PrSession[]>>;
export const NO_PR_SESSIONS: PrSessionsElsewhere = {};

/** The sessions your other Macs say worked on each PR, as a window has your devices; none while
 *  devices are off. */
export function prSessionsOf(devices: Pick<DevicesView, 'enabled' | 'prSessions'> | null | undefined): PrSessionsElsewhere {
  return devices?.enabled ? devices.prSessions : NO_PR_SESSIONS;
}

/** A PR as a card in another window shows it (PrCard.tsx: the notch, the waiting window), from
 *  the worktrees that window has, as the PRs view lists it. */
export function prCardItem(pr: PrItem, lanes: Lane[]): PrRowItem {
  return prRowOf(pr, new Map(lanes.map((l) => [l.id, l])), sessionIndexOf(lanes));
}

/** The PRs the PRs view shows: updated since the cutoff or pinned, matching the search and the filters. */
export function prRowsOf(
  prs: PrItem[],
  cutoff: number,
  pinned: Set<string>,
  query: string,
  filter: readonly Filter[],
  laneById: Map<string, Lane>,
  sessionIndex: Map<string, { lane: Lane; session: Session }>,
  said: Said = NO_HITS,
  elsewhere: PrSessionsElsewhere = NO_PR_SESSIONS,
  archivedByKey?: ReadonlyMap<string, { lane: Lane; session: Session }>,
): PrRowItem[] {
  return prs
    .filter((p) => p.updatedAt >= cutoff || pinned.has(p.key))
    .map((p) => prRowOf(p, laneById, sessionIndex, elsewhere, archivedByKey))
    .filter((r) => prInQuery(r, query, said) && prInFilter(r, filter));
}

/** How far the PRs of `project` have come from GitHub, for the PRs view to say it's reading them
 *  rather than that there are none. A repo whose worktree is on a branch of its own is read in
 *  full, and `githubCurrent` says whether it has been yet (null: asked, not read); any other
 *  repo's are only the PRs that wait on your review, from a search that's in once GitHub's first
 *  poll has ended (`githubPolled`), as is a repo no poll has asked about yet. `coming` while one
 *  of them isn't in; `failing` while that's so but GitHub's notice says why, which waiting won't
 *  put right; else `read`, as for a project with no repo on GitHub, which nothing is asked about.
 *  The PRs listed are this Mac's, whatever device the views show, so its worktrees are the ones
 *  that count. */
export function prsRead(board: Board, project: string): 'coming' | 'failing' | 'read' {
  const current = board.githubCurrent ?? {};
  const unread = board.lanes.some((l) => {
    if (!l.repoSlug || !inProject(l, project)) return false;
    const at = current[l.repoSlug];
    return at === undefined ? !board.githubPolled : at === null;
  });
  if (!unread) return 'read';
  return board.notices.some((n) => n.key === 'github') ? 'failing' : 'coming';
}

/** Whether a PR is listed under Merged & closed, which the PRs view keeps folded until it's
 *  opened: one that's merged or closed and not pinned, since pinned PRs lead the view whatever
 *  their state. A window asked to show such a PR opens that section, or the panel would show the
 *  view's first PR in its place. */
export function prInDone(pr: PrItem, pinned: ReadonlySet<string>): boolean {
  return !prIsOpen(pr) && !pinned.has(pr.key);
}

/** The age filter a window asked to show a PR widens to, from `current`: the narrowest of `ages`
 *  (narrowest first, a span of 0 for no limit) that lists a PR last updated when this one was,
 *  as `prRowsOf` goes by. Null when the filter lists it already, or it's pinned, which lists it
 *  whatever its age. Without it the PR isn't listed and can't be selected, and the panel would
 *  show the view's first PR in its place, as it did for one under Merged & closed (`prInDone`). */
export function ageListingPr<A extends string>(pr: PrItem, pinned: ReadonlySet<string>, ages: readonly { id: A; ms: number }[], current: A, now: number): A | null {
  return ageListing(pr.updatedAt, pinned.has(pr.key), ages, current, now);
}

/** The age filter a window asked to show a session widens to, as `ageListingPr` has it for a PR:
 *  the narrowest that lists a session last active when this one was, as the Sessions view goes by
 *  (`shownSessionsOf`). Null when the filter lists it already, or it's pinned. Without it the
 *  session isn't listed, and Sessions would select another of its worktree's, or its first. */
export function ageListingSession<A extends string>(s: Session, pinned: ReadonlySet<string>, ages: readonly { id: A; ms: number }[], current: A, now: number): A | null {
  return ageListing(s.lastActivity, pinned.has(s.key), ages, current, now);
}

/** The age filter a window asked to show a session widens to, as `ageListingSession` has it, so
 *  that the sessions it's listed under (`chainOf`, `chain` with it first) are listed too: the
 *  widest any of them needs, or null when the filter lists them all already. */
export function ageListingChain<A extends string>(chain: readonly Session[], pinned: ReadonlySet<string>, ages: readonly { id: A; ms: number }[], current: A, now: number): A | null {
  const rank = (id: A) => ages.findIndex((a) => a.id === id);
  const wider = chain.flatMap((s) => ageListingSession(s, pinned, ages, current, now) ?? []);
  return wider.length === 0 ? null : wider.reduce((a, b) => (rank(b) > rank(a) ? b : a));
}

/** The narrowest of `ages` that lists what was last active `at`, when `current` doesn't. */
function ageListing<A extends string>(at: number, pinned: boolean, ages: readonly { id: A; ms: number }[], current: A, now: number): A | null {
  const lists = (ms: number) => ms === 0 || at >= now - ms;
  const shown = ages.find((a) => a.id === current);
  if (pinned || !shown || lists(shown.ms)) return null;
  return ages.find((a) => lists(a.ms))?.id ?? null;
}

/** Needs you and Your turn per project, for the switcher's badge and menu. */
export function projectActions(lanes: Lane[], projects: { name: string }[], cutoff: number, pinned: Set<string>, since: string): Record<string, ActionCounts> {
  const out: Record<string, ActionCounts> = {};
  for (const name of [...projects.map((p) => p.name), ALL_PROJECTS]) {
    const { needs, unread } = inboxCounts(filterByAge(lanes.filter((l) => inProject(l, name)), cutoff, pinned, since));
    out[name] = { needs, unread };
  }
  return out;
}

/** How many sessions need you, or are working, on each device, for the sidebar's devices. */
export function deviceCountsOf(lanes: Lane[], devices: { short: string }[], count: (lanes: Lane[], short: string | null) => number): Map<string | null, number> {
  return new Map<string | null, number>([null, ...devices.map((d) => d.short)].map((m) => [m, count(lanes, m)]));
}

// A shared row has no local session key, account, commands or waiting action.
// Retain the publishing endpoint, even when several belong to one person.
export interface TeammateSession {
  key: string;
  depth: number;
  publisher: TeamSessions;
  lane: SharedWorktree;
  session: SharedSession;
}

function sharedFilter({ session, lane: {pr} }: TeammateSession, f: Filter) {
  if (f === 'review') return !!pr && pr.state !== 'closed' && pr.state !== 'merged';
  if (f === 'merged') return pr?.state === 'merged';
  if (f === 'work') return !!pr && pr.state !== 'closed' && pr.state !== 'merged' && (pr.failed > 0 || pr.state === 'changes');
  return (AGENT_BAY[session.status] ?? 'idle') === f;
}

// A parent id is meaningful only inside one publisher's feed. Decide which
// rows match first. Search must still find a helper whose parent is hidden.
// Walk iteratively so a malformed cycle cannot hang the list.
function nestSessions(found: Map<string, TeammateSession>) {
  const newest = [...found.values()].sort((a, b) => b.session.at - a.session.at || a.key.localeCompare(b.key));
  const children = new Map<string, TeammateSession[]>();
  const roots: TeammateSession[] = [];
  const linked = new Set<string>();
  for (const row of newest) {
    let current = row;
    while (!linked.has(current.key)) {
      linked.add(current.key);
      const {publisher, session} = current;
      const parent = session.parent && found.get(JSON.stringify([publisher.room, publisher.owner, session.parent]));
      if (!parent) { roots.push(current); break; }
      if (!children.has(parent.key)) children.set(parent.key, []);
      children.get(parent.key)!.push(current);
      current = parent;
    }
  }
  const rows: TeammateSession[] = [];
  const seen = new Set<string>();
  // Unreachable cycles fall back to individual rows.
  const stack = roots.reverse();
  while (stack.length) {
    const row = stack.pop()!;
    rows.push(row);
    seen.add(row.key);
    for (const child of children.get(row.key)?.reverse() ?? []) {
      child.depth = row.depth + 1;
      stack.push(child);
    }
  }
  return rows.concat(newest.filter((row) => !seen.has(row.key)));
}

export function teamSessionList(feeds: TeamSessions[], chosen: string[], query: string, cutoff: number, filters: readonly Filter[], personalOnly: boolean) {
  const people = new Map(feeds.map((f) => [f.person, f.name]));
  const picked = chosen.filter((id) => id === 'mine' || people.has(id));
  const mine = !picked.length || picked.includes('mine');
  const found = new Map<string, TeammateSession>();
  for (const publisher of feeds) {
    const {person, name, project, room, owner} = publisher;
    if (personalOnly || (picked.length && !picked.includes(person))) continue;
    for (const lane of publisher.worktrees) {
      for (const session of lane.sessions) {
        if (session.at < cutoff) continue;
        const key = JSON.stringify([room, owner, session.id]);
        const row = {key, publisher, lane, session, depth: 0};
        if (filters.length && !filters.some((f) => sharedFilter(row, f))) continue;
        if (query && !described([name, project, lane.repo, lane.branch ?? '', lane.pr ? '#' + lane.pr.number : '', session.title ?? ''], query)) continue;
        if (!found.has(key)) found.set(key, row);
      }
    }
  }
  return {mine, picked, people, rows: nestSessions(found)};
}

export function toggleSessionPerson(picked: string[], id: string) {
  if (id === 'all') return [];
  return picked.includes(id) ? picked.filter((p) => p !== id) : [...picked, id];
}
