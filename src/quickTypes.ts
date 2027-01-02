// The quick panel's list kept to one type of thing (asked 2026-12-31): Everything, or only the
// sessions, bots, PRs, todos, schedules, dashboards or boards, from the menu beside the project's at
// the head of the list. It narrows what's listed and nothing else: what ⏎ does goes by the words
// typed, as ever, and the box still starts a session. With nothing typed a type lists all there is of
// it that isn't over (`typeList`), and what's typed finds only that type (`ofType`), more of it than
// a search of everything has room for. Each open of the panel starts on Everything.
//
// Schedules, dashboards and boards are found by a search of everything too, after what it always
// found. Kept free of React so the rules have tests; ui/QuickRows.tsx draws the rows.

import { boardsIn, ruleWords, type BoardDoc } from './boards/model';
import { keeperShown } from './dashboards/model';
import { byStatusTime, sessionHomes, unattended } from './lanes';
import { prFlag } from './prStatus';
import { ALL_PROJECTS, attentionRows, CHATS, GROUP_WORD, groupOf, hasWords, queryWords, recentRows, reviewRows, sessionsIn, statusTime, titleMarks, type PrRow, type RowGroup, type SessionRow, type TodoRow } from './quick';
import { availableBots, bareBotId, botDevice, botInProject, botSession, projectDefaultBot, type BotRow } from './quickBots';
import type { Row } from './quickRows';
import { commandStand, doesWords, lookFailed, scheduleProject, scheduleListing, scheduleRowLabel } from './schedules';
import { itemSection, todoItem, type TodoSectionId } from './todos';
import type { Board, DashListed, DevicesView, Lane, ScheduleItem, Session } from './types';

export type QuickType = 'sessions' | 'bots' | 'prs' | 'todos' | 'schedules' | 'dashboards' | 'boards';

export const EVERYTHING = 'Everything';

/** The types, in the menu's order, each with its view's icon. */
export const TYPES: readonly { id: QuickType; label: string; icon: string }[] = [
  { id: 'sessions', label: 'Sessions', icon: 'terminal' },
  { id: 'bots', label: 'Bots', icon: 'robot' },
  { id: 'prs', label: 'PRs', icon: 'pr' },
  { id: 'todos', label: 'Todos', icon: 'list-check' },
  { id: 'schedules', label: 'Schedules', icon: 'calendar' },
  { id: 'dashboards', label: 'Dashboards', icon: 'layout-dashboard' },
  { id: 'boards', label: 'Boards', icon: 'layout-kanban' },
];

export const typeOf = (id: QuickType) => TYPES.find((t) => t.id === id)!;

/** A type's name inside a sentence: `todos`, `PRs`. */
export const typeWord = (id: QuickType) => (id === 'prs' ? 'PRs' : id);

/** Whether a prompt can go to what a type lists: a session or a bot. */
export const takesPrompt = (type: QuickType | null) => type === null || type === 'sessions' || type === 'bots';

/** What a group's heading says in a list of one type, where that's not what it says among the rest. */
export function groupWord(group: RowGroup, type: QuickType | null): string {
  if (type === 'bots' && group === 'found') return 'Bots';
  if (type === 'todos' && group === 'ready') return 'Ready';
  return GROUP_WORD[group];
}

/** The heading what a search found of a type is under. */
export const FOUND_UNDER: Record<QuickType, RowGroup> = { sessions: 'found', bots: 'found', prs: 'prs', todos: 'todos', schedules: 'schedules', dashboards: 'dashboards', boards: 'boards' };

export interface ScheduleRow {
  kind: 'schedule';
  key: string;
  group: 'next' | 'paused' | 'schedules';
  item: ScheduleItem;
  /** The project it's in; null for a chat of its own, or for every project. */
  project: string | null;
  why: string;
  marks: [number, number][];
}

export interface DashboardRow {
  kind: 'dashboard';
  key: string;
  group: 'dashboards';
  dashboard: DashListed;
  why: string;
  marks: [number, number][];
}

export interface BoardRow {
  kind: 'board';
  key: string;
  group: 'boards';
  board: BoardDoc;
  why: string;
  marks: [number, number][];
}

/** What the panel has to list from: the board, and what's read beside it (useQuickTypes.ts). */
export interface TypedFrom {
  board: Board;
  devices: DevicesView | null;
  /** The worktrees of every machine, for the session each bot is in. */
  lanes: readonly Lane[];
  /** Every project's. */
  dashboards: DashListed[];
  boards: BoardDoc[];
}

/** What there is of a type: its rows, and how many each heading has when that's more than are listed. */
export interface TypeList {
  rows: Row[];
  counts: Partial<Record<RowGroup, number>>;
  /** How many in all. */
  total: number;
}

/** The older sessions listed at most: a search finds the rest. */
export const EARLIER = 40;
/** How many schedules, dashboards and boards a search of everything lists, of each. */
export const FOUND_EACH = 3;

/** A bot's own session, listed as its bot: an earlier one of the bot's is a session like any other. */
const isBots = (s: Session) => !!s.bot?.current;

/** The type a row is of: none for what isn't a thing of yours (a skill, a start somewhere else, a
 *  todo to make of what's typed). The way to send to any session goes with sessions: every bot is
 *  offered a prompt in a list of bots. */
function hasType(r: Row, type: QuickType): boolean {
  switch (r.kind) {
    case 'session':
      return type === (isBots(r.session) ? 'bots' : 'sessions');
    case 'suggest':
      if (r.s.kind === 'bot') return type === 'bots';
      return (r.s.kind === 'send' || r.s.kind === 'open') && type === (isBots(r.s.session) ? 'bots' : 'sessions');
    case 'sendto':
    case 'more':
      return type === 'sessions';
    case 'bot':
      return type === 'bots';
    case 'pr':
    case 'review':
      return type === 'prs';
    case 'todo':
      return type === 'todos';
    case 'schedule':
      return type === 'schedules';
    case 'dashboard':
      return type === 'dashboards';
    case 'board':
      return type === 'boards';
    case 'skill':
      return false;
  }
}

/** The rows of a type among `rows`; all of them for Everything (null). */
export function ofType<R extends Row>(rows: R[], type: QuickType | null): R[] {
  return type ? rows.filter((r) => hasType(r, type)) : rows;
}

const sessionRow = (lane: Lane, session: Session, group: RowGroup): SessionRow => ({ kind: 'session', key: session.key, group, lane, session, marks: [] });

/** What waits on you first, in the queue's order, then the ones at work, then the rest by day, as in
 *  the empty panel's list, which stops at a day. */
function sessionList(board: Board, project: string, now: number): TypeList {
  const mine = sessionsIn(board, project).filter(({ session: s }) => !isBots(s) && !unattended(s));
  const waiting = attentionRows(board, project, Infinity).rows.filter((r): r is SessionRow => r.kind === 'session' && r.group !== 'working' && !isBots(r.session));
  const working = mine
    .filter(({ session: s }) => groupOf(s) === 'working')
    .sort((a, b) => byStatusTime(a.session, b.session) || a.session.key.localeCompare(b.session.key))
    .map(({ lane, session }) => sessionRow(lane, session, 'working'));
  const listed = new Set([...waiting, ...working].map((r) => r.key));
  const recent = recentRows(board, project, listed, now, Infinity).rows.filter((r) => !isBots(r.session));
  for (const r of recent) listed.add(r.key);
  const earlier = mine
    .filter(({ session: s }) => !listed.has(s.key))
    .sort((a, b) => statusTime(b.session) - statusTime(a.session) || a.session.key.localeCompare(b.session.key))
    .map(({ lane, session }) => sessionRow(lane, session, 'earlier'));
  return { rows: [...waiting, ...working, ...recent, ...earlier.slice(0, EARLIER)], counts: { earlier: earlier.length }, total: listed.size + earlier.length };
}

const BOT_ORDER: RowGroup[] = ['top', 'needs', 'unread', 'working', 'idle'];

/** Every bot of the project's, by its session where it has one: the ones waiting on you, then at
 *  work, then the rest, the latest active first and the ones with no session last. General chat is
 *  in no project, so there it's every bot. */
function botList({ board, devices, lanes }: TypedFrom, at: string): TypeList {
  const project = at === CHATS ? ALL_PROJECTS : at;
  const first = projectDefaultBot(board, devices, project);
  const rows = availableBots(board, devices).flatMap((bot): (SessionRow | BotRow)[] => {
    const its = botSession(bot, lanes);
    if (!botInProject(bot, project, first && bareBotId(first.id), its)) return [];
    if (!its) return [{ kind: 'bot', key: `bot:${bot.id}`, group: 'idle', bot, session: null, device: botDevice(bot, devices), marks: [] }];
    const status = groupOf(its.session);
    return [sessionRow(its.lane, its.session, status && its.session.raised && status !== 'working' ? 'top' : (status ?? 'idle'))];
  });
  rows.sort((a, b) => {
    const by = BOT_ORDER.indexOf(a.group) - BOT_ORDER.indexOf(b.group);
    if (by) return by;
    if (a.kind === 'bot' || b.kind === 'bot') return Number(a.kind === 'bot') - Number(b.kind === 'bot') || (a.kind === 'bot' && b.kind === 'bot' ? a.bot.name.localeCompare(b.bot.name) : 0);
    return a.group === 'idle' ? b.session.lastActivity - a.session.lastActivity : byStatusTime(a.session, b.session);
  });
  return { rows, counts: {}, total: rows.length };
}

const OPEN = new Set(['open', 'draft', 'approved', 'changes']);

/** The PRs that wait on you, to review or to merge, then the rest that are open, your move first. */
function prList(board: Board, project: string): TypeList {
  const waiting = reviewRows(board, project);
  const listed = new Set(waiting.map((r) => r.key));
  const rest = (board.prs ?? [])
    .filter((p) => OPEN.has(p.state) && !listed.has(p.key) && (project === ALL_PROJECTS || p.project === project))
    .sort((a, b) => Number(!!prFlag(b)) - Number(!!prFlag(a)) || b.updatedAt - a.updatedAt || a.key.localeCompare(b.key))
    .map((pr): PrRow => ({ kind: 'pr', key: `pr:${pr.key}`, group: 'openPrs', pr, marks: [] }));
  const rows = [...waiting.filter((r) => r.group !== 'merges'), ...waiting.filter((r) => r.group === 'merges'), ...rest];
  return { rows, counts: {}, total: rows.length };
}

const TODO_GROUP: Partial<Record<TodoSectionId, TodoRow['group']>> = { ready: 'ready', 'in-progress': 'inProgress', review: 'inReview', waiting: 'waiting' };
const TODO_ORDER = ['ready', 'inProgress', 'inReview', 'waiting'];

/** The todos that aren't done, the ones ready to start first, in your order. */
function todoList(board: Board, project: string): TypeList {
  const todos = board.todos ?? [];
  const laneById = new Map(board.lanes.map((l) => [l.id, l]));
  const homes = sessionHomes(board.lanes);
  const labelById = new Map((board.labels ?? []).map((l) => [l.id, l]));
  const rows = todos
    .filter((t) => project === ALL_PROJECTS || t.project === project)
    .flatMap((t): TodoRow[] => {
      const item = todoItem(t, laneById, homes, labelById);
      const group = TODO_GROUP[itemSection(item, todos)];
      return group ? [{ kind: 'todo', key: `todo:${t.id}`, group, item, waiting: group === 'waiting', marks: [] }] : [];
    })
    .sort((a, b) => TODO_ORDER.indexOf(a.group) - TODO_ORDER.indexOf(b.group));
  return { rows, counts: {}, total: rows.length };
}

/** What a schedule's row says after its name: when it runs, and what's wrong with it, else what it does. */
function scheduleWhy(s: ScheduleItem, board: Board, homes: ReturnType<typeof sessionHomes>): string {
  const trouble = commandStand(s)?.text ?? (s.problem ? 'Can’t run' : s.runs[0]?.outcome === 'failed' ? 'Last run failed' : lookFailed(s) ? 'Last look failed' : null);
  const does = () => doesWords(s, (key) => homes.get(key)?.session.title ?? null, (id) => board.bots?.find((b) => b.id === id)?.name ?? null);
  return [s.whenWords, trouble ?? does()].filter(Boolean).join(' · ');
}

/** The schedules still to run in a project, in the order the Schedules view has them with no groups
 *  (the next to run first, the ones with no time to say after), and the paused ones after. */
function schedulesIn(board: Board, project: string): ScheduleRow[] {
  const homes = sessionHomes(board.lanes);
  const listed = scheduleListing(board.schedules ?? [], 'next', { by: 'flat', lanes: board.lanes, opened: new Set(), whole: true }).sections.find((x) => x.id !== 'finished')?.rows ?? [];
  const rows = listed.flatMap((item): ScheduleRow[] => {
    const at = scheduleProject(item, board.lanes, board.bots);
    return project === ALL_PROJECTS || at === project ? [{ kind: 'schedule', key: `schedule:${item.id}`, group: item.paused ? 'paused' : 'next', item, project: at, why: scheduleWhy(item, board, homes), marks: [] }] : [];
  });
  return [...rows.filter((r) => r.group === 'next'), ...rows.filter((r) => r.group === 'paused')];
}

/** The dashboards of a project, the last written to first. */
function dashboardsIn({ board, dashboards }: TypedFrom, project: string): DashboardRow[] {
  return dashboards
    .filter((d) => project === ALL_PROJECTS || d.project === project)
    .sort((a, b) => b.updatedAt - a.updatedAt || a.name.localeCompare(b.name))
    .map((dashboard): DashboardRow => {
      const keeper = keeperShown(dashboard.keeper, board.bots ?? [], board.schedules ?? []);
      const kept = keeper && `Kept by ${keeper.kind === 'bot' ? keeper.bot.name : keeper.schedule.name}`;
      const why = [dashboard.flagged > 0 && `${dashboard.flagged} flagged for you`, dashboard.stale > 0 && `${dashboard.stale} out of date`, kept].filter(Boolean).join(' · ');
      return { kind: 'dashboard', key: `dashboard:${dashboard.id}`, group: 'dashboards', dashboard, why, marks: [] };
    });
}

/** The boards of a project, as the Board view lists them. */
function boardRowsIn({ board, boards }: TypedFrom, project: string): BoardRow[] {
  return boardsIn(boards, project).map((b): BoardRow => ({ kind: 'board', key: `board:${b.id}`, group: 'boards', board: b, why: ruleWords(b.rule, board.labels ?? []), marks: [] }));
}

const listOf = (rows: Row[]): TypeList => ({ rows, counts: {}, total: rows.length });

/** All there is of a type in a project that isn't over: what the panel lists with nothing typed. */
export function typeList(type: QuickType, from: TypedFrom, project: string, now: number): TypeList {
  switch (type) {
    case 'sessions':
      return sessionList(from.board, project, now);
    case 'bots':
      return botList(from, project);
    case 'prs':
      return prList(from.board, project);
    case 'todos':
      return todoList(from.board, project);
    case 'schedules':
      return listOf(schedulesIn(from.board, project));
    case 'dashboards':
      return listOf(dashboardsIn(from, project));
    case 'boards':
      return listOf(boardRowsIn(from, project));
  }
}

/** Those of `rows` with every word typed in their name or in what else says which they are
 *  (`hay`), the ones named so first, each kept in its order. */
function named<R extends ScheduleRow | DashboardRow | BoardRow>(rows: R[], words: string[], name: (r: R) => string, hay: (r: R) => (string | null | undefined)[], limit: number): R[] {
  const found = rows.flatMap((r) => {
    const title = name(r);
    if (!hasWords([title, ...hay(r)].join('\n').toLowerCase(), words)) return [];
    return [{ row: { ...r, marks: titleMarks(title, words) }, inName: hasWords(title.toLowerCase(), words) }];
  });
  return found
    .sort((a, b) => Number(b.inName) - Number(a.inName))
    .slice(0, limit)
    .map((f) => f.row);
}

/** The schedules, dashboards and boards what's typed finds, by name, project, when they run and who
 *  keeps them: a few of each, or as many as `limit` of the type picked. In a project, only its own, as
 *  with todos and PRs. */
export function findOthers(from: TypedFrom, project: string, query: string, limit = FOUND_EACH): (ScheduleRow | DashboardRow | BoardRow)[] {
  const words = queryWords(query);
  if (words.length === 0) return [];
  return [
    ...named(schedulesIn(from.board, project), words, (r) => scheduleRowLabel(r.item), (r) => [r.why, r.project], limit).map((r) => ({ ...r, group: 'schedules' as const })),
    ...named(dashboardsIn(from, project), words, (r) => r.dashboard.name, (r) => [r.why, r.dashboard.project], limit),
    ...named(boardRowsIn(from, project), words, (r) => r.board.name, (r) => [r.board.project], limit),
  ];
}
