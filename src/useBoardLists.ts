// The React hook wiring the main window's views to the pure list rules in boardLists.ts and
// boardKanban.ts: keeps each list memoized until its own inputs change, so rows and memos
// downstream see stable arrays between board pushes.

import type { Ahead } from './aheadModel';
import { useCoresBy } from './cpu';
import { useTeammates } from './useTeammates';
import { useCallback, useMemo } from 'react';
import {
  addedSessions,
  agentOptions,
  archivedIn,
  archivedListed,
  archivedOn,
  asleepPrPins,
  boardPart,
  currentProject,
  deviceCountsOf,
  facetsOn,
  helperCounts,
  inPinOrder,
  pinsListed,
  prSessionsOf,
  prSessionsWith,
  placeHelpers,
  prFacetOptions,
  prInFacets,
  projectActions,
  projectsOf,
  prRowOf,
  prRowsOf,
  prsRead,
  recentSessionCount,
  runCounts,
  saidLinesOf,
  sessionIndexOf,
  sessionInFacets,
  sessionItemsOf,
  sessionLabelOptions,
  sessionTops,
  botFamilyListed,
  botTops,
  withBotCounts,
  unlistedHelpers,
  shownSessionsOf,
  sideCounts,
  todoInFacets,
  todoInQuery,
  todoLabelOptions,
  unarchived,
  type FacetId,
  type FacetOption,
  type Facets,
  type ListRow,
  type Said,
} from './boardLists';
import { archivedSectionCount, matchesDeviceFilter, mergeArchivedItems } from './useArchivedSessions';
import { canvasCards, DONE_SPAN, kanbanColumns, kanbanSessionCards, type KanbanColumn } from './boardKanban';
import type { BoardDoc } from './boards/model';
import { memberTest, ownLabels, subjectsOf } from './boards/rules';
import type { DeviceFilter } from './devices';
import { needsOn, withDevices, workingOn } from './devices';
import { sectionFold, type GroupOrders } from './groupPrefs';
import { groupRows, placeBy, rowsShown, type ListGroup, type ListGroupBy } from './groups';
import { filterByAge, inboxCounts, sessionHomes, type Filter, type Placed } from './lanes';
import { archivedBotRows, botFaces, botHeadsOf, botRows, botsIn, botsListedRows, type BotListing } from './bots';
import { leadRows } from './orchestrators';
import type { Pins } from './pins';
import { ALL_PROJECTS, inProject } from './quick';
import { hasSessionSections, SNOOZED_PINS, SNOOZED_PR_PINS, visibleSessionRows, type SessionSectionParts } from './sectionFolds';
import { isOpen, itemSection, todoIndex, todoInFilter, todoItem, todoSections, type TodoItem, type TodoSectionId, type TodoSort } from './todos';
import type { Board, DevicesView, Label, Lane, PrItem, Session, Todo } from './types';
import { inPrTab, prIsOpen, prMove, prPlace, prSections, prTabCounts, waitsOnReview, type PrGroupBy, type PrRowItem, type PrSort, type PrTab } from './ui/PrsView';
import { useHeldOrder } from './ui/heldOrder';
import { groupSessions, useSessionSections, waitingQueue, type SessionItem, type SessionSort, type StartedPlace } from './ui/SessionsView';
import { todoPlace } from './ui/TodoView';

/** The todos at work, which never fold away in their group: in progress, or in review. */
const AT_WORK: ReadonlySet<TodoSectionId> = new Set(['in-progress', 'review']);
/** What's on the board while there's none. */
const onNoBoard = (): boolean => false;

export interface ListsInput {
  /** The view shows teammates' sessions, which are read while it does (useTeammates.ts). */
  teamShown?: boolean;
  board: Board | null;
  /** Your changes on top of the board, which the lists show at once (`useHeldOrder`). */
  ahead?: readonly Ahead[];
  /** Other devices' worktrees, with your changes on top. */
  deviceLanes: Lane[];
  devices: DevicesView | null;
  deviceFilter: DeviceFilter;
  /** The project picked, before it's checked against the projects there are. */
  project: string | null;
  loading: boolean;
  /** The age filter: active since `cutoff` (0 for any time), and how a worktree with nothing
   *  left after it says so. */
  cutoff: number;
  since: string;
  now: number;
  query: string;
  /** What the text search found for `query`, by session key (useTextSearch.ts). */
  said: Said;
  filter: readonly Filter[];
  sessionPins: Pins;
  /** The sessions whose every helper Sessions lists under them (`placeHelpers`). */
  helpersShown: ReadonlySet<string>;
  /** The session Sessions' panel shows, by key, which its bot's rows keep (`botFamilyListed`). */
  heldSession?: string | null;
  lanePins: Pins;
  prPins: Pins;
  sessionSort: SessionSort;
  /** Whether a session another one started is listed under that one (SessionsView.tsx). */
  sessionStarted: StartedPlace;
  /** Whether Sessions is grouped, and by what; saved custom group order per grouping kind;
   *  and the groups opened past their fold or collapsed. */
  sessionGroup: ListGroupBy;
  groupOrders: GroupOrders;
  /** Your order of the bots under Bots (bots.ts `useBotOrder`). */
  /** How the window lists the bots: in your order, and the active ones' rows or every one's. */
  botListing: BotListing;
  groupCollapsed?: (view: string, g: Pick<ListGroup<unknown>, 'fold'>) => boolean;
  openGroups: ReadonlySet<string>;
  /** Whether PRs and Todo are grouped, and by what, and their groups opened past their fold. */
  prGroup: PrGroupBy;
  openPrGroups: ReadonlySet<string>;
  todoGroup: ListGroupBy;
  openTodoGroups: ReadonlySet<string>;
  prSort: PrSort;
  /** Whose PRs the PRs view lists (`PR_TABS`). */
  prTab: PrTab;
  todoSort: TodoSort;
  showArchived: boolean;
  /** Whether a Sessions section is folded (sectionFolds.ts). */
  sectionFolded: (id: string) => boolean;
  showDonePrs: boolean;
  todos: Todo[];
  labels: Label[];
  /** What the sidebar narrows each view to beside its statuses (`Facets`). */
  facets: Facets;
  showDoneTodos: boolean;
  showArchivedTodos: boolean;
  /** The board the Board view shows (boards/model.ts), none while the project has none. */
  shownBoard: BoardDoc | null;
  /** Whether a column of its Kanban is open: a folded one is a rail until it's opened. */
  columnOpen: (c: KanbanColumn) => boolean;
  /** On-demand paginated & hydrated archived sessions (useArchivedSessions.ts). */
  archived?: { items: SessionItem[]; total: number | null; hydrated: readonly SessionItem[]; loading?: boolean; error?: string | null };
}

const NO_LANES: Lane[] = [];
const NO_ITEMS: SessionItem[] = [];
const NO_PICKED: ReadonlySet<string> = new Set();

/** The lists, each kept while what it's made from stays the same. */
export function useBoardLists(input: ListsInput) {
  const { board, ahead, deviceLanes, devices, deviceFilter, project, loading, cutoff, since, now, query, said, filter, sessionPins, helpersShown, heldSession = null, lanePins, prPins, sessionSort, sessionStarted, sessionGroup, groupOrders, botListing, groupCollapsed, openGroups, prGroup, openPrGroups, todoGroup, openTodoGroups, prSort, prTab, todoSort, showArchived, sectionFolded, showDonePrs, todos, labels, facets, showDoneTodos, showArchivedTodos, shownBoard, columnOpen, archived } = input;

  const projects = useMemo(() => projectsOf(board?.projects ?? [], deviceLanes), [board?.projects, deviceLanes]);
  const current = currentProject(project, projects, loading);

  // Teammates' shared sessions, listed in Sessions beside or instead of yours (teammates.ts): never
  // where what narrows the list goes by what only yours have.
  const teammates = useTeammates(current, input.teamShown, deviceFilter.length > 0 || facetsOn(facets, 'sessions').length > 0);
  // Your own, where they're listed (with only teammates picked, none of them is).
  const { yours } = teammates;

  // Archived sessions leave every view but the Archived list.
  const rawLanes = useMemo(() => withDevices(board?.lanes ?? [], deviceLanes, deviceFilter), [board?.lanes, deviceLanes, deviceFilter]);
  // What needs you on each device, for the sidebar, whichever device the views show.
  const deviceNeeds = useMemo(() => deviceCountsOf(withDevices(board?.lanes ?? [], deviceLanes, []), devices?.devices ?? [], needsOn), [board?.lanes, deviceLanes, devices?.devices]);
  const deviceWorking = useMemo(() => deviceCountsOf(withDevices(board?.lanes ?? [], deviceLanes, []), devices?.devices ?? [], workingOn), [board?.lanes, deviceLanes, devices?.devices]);
  const lanes = useMemo(() => unarchived(rawLanes), [rawLanes]);
  const projectLanes = useMemo(() => lanes.filter((l) => inProject(l, current)), [lanes, current]);
  // Archived sessions are narrowed to the agents picked and Devices filter, as the rest are, and
  // merged with the on-demand paginated pages loaded from the engine's archive index.
  const localArchived = useMemo(() => archivedIn(rawLanes, current, query, said).filter((r) => sessionInFacets(r, facets)), [rawLanes, current, query, said, facets]);
  const archivedItems = useMemo(() => mergeArchivedItems(localArchived, archived?.items ?? [], rawLanes, deviceFilter), [localArchived, archived?.items, rawLanes, deviceFilter]);
  const archivedCount = useMemo(
    () =>
      archivedSectionCount(
        board,
        current,
        localArchived,
        archived?.items ?? [],
        archived?.total ?? null,
        !!(query || facets.agents?.length || facets.sessionLabels?.length),
        devices,
        deviceFilter,
        !!archived?.loading,
      ),
    [board, current, localArchived, archived?.items, archived?.total, archived?.loading, query, facets.agents, facets.sessionLabels, devices, deviceFilter],
  );
  const archivedTotal = yours(archivedCount, 0);
  // What Done & Archived lists of them: all with it open, the Done ones a search finds with it shut.
  const archivedShown = useMemo(() => archivedListed(yours(archivedItems, NO_ITEMS), showArchived, !!query, now), [yours, archivedItems, showArchived, query, now]);
  // Worktrees active since the cutoff and pinned ones, each showing only its sessions active
  // since then.
  const recentLanes = useMemo(() => filterByAge(projectLanes, cutoff, lanePins.set, since), [projectLanes, cutoff, lanePins.set, since]);

  // The Sessions view: each session once, in the worktree it runs in, pinned ones first. A bot's
  // session, or a stand-in for a bot with none (bots.ts), and an orchestrator's lead it instead,
  // under Bots, from whatever worktree each is in.
  // With yours left out (only a teammate's picked), so are your bots and orchestrators; a
  // teammate's sessions come after yours, in Sessions alone.
  // Your own (`projectItems`) are what every other view goes by, the boards among them; Sessions
  // lists them only where yours are picked, and teammates' after them (`sessionItems`).
  const projectItems = useMemo(() => sessionItemsOf(projectLanes).filter((r) => !r.session.orchestrator && !r.session.bot?.current), [projectLanes]);
  const teamItems = useMemo(() => sessionItemsOf(teammates.lanes.filter((l) => inProject(l, current))), [teammates.lanes, current]);
  const sessionItems = useMemo(() => yours(projectItems, NO_ITEMS).concat(teamItems), [yours, projectItems, teamItems]);
  // Every session a row here could show, for what's counted or found by its key.
  const allItems = useMemo(() => projectItems.concat(teamItems), [projectItems, teamItems]);
  // The bots' own rows, in your order, which a drag or ⌃⌘↑ ⌃⌘↓ moves among themselves. The sidebar
  // lists every one, whoever's sessions Sessions does and whichever devices' (`sideBots`).
  const everyLane = useMemo(() => unarchived(withDevices(board?.lanes ?? [], deviceLanes, [])), [board?.lanes, deviceLanes]);
  const everyBot = useMemo(() => botsIn(board?.bots, current, botListing.order), [board?.bots, current, botListing.order]);
  const sideLeads = useMemo(() => leadRows(botRows(everyBot, sessionItemsOf(everyLane), everyLane, now), sessionItemsOf(everyLane), everyBot, current), [everyBot, everyLane, now, current]);
  const sideBots = useMemo(() => botFaces(sideLeads), [sideLeads]);
  // What's under each there, as Sessions has it under its row with nothing narrowed: the helpers at
  // work or that want you, and with Started sessions under their session, those too.
  const sideUnder = useMemo(() => {
    const all = sessionItemsOf(everyLane).filter((r) => !r.session.bot?.current);
    const started = sessionStarted === 'under' ? all.filter((r) => !r.session.helper && !r.session.headless) : NO_ITEMS;
    return botTops(botHeadsOf(sideBots), started, unlistedHelpers(all, NO_PICKED, NO_PICKED), sessionStarted).under;
  }, [everyLane, sideBots, sessionStarted]);
  const botList = useMemo(() => yours(everyBot, []), [yours, everyBot]);
  const botsOfView = useMemo(() => botRows(botList, sessionItemsOf(lanes), lanes, now), [botList, lanes, now]);
  const orchestratorRows = useMemo(() => leadRows(botsOfView, sessionItemsOf(yours(lanes, NO_LANES)), botList, current), [yours, botsOfView, botList, lanes, current]);
  // Helpers under the sessions that started them, or out of sight while they don't need you.
  // The agents a session runs on narrow it after the rest, so each agent's count is of what it
  // would show.
  // A bot's session (or stand-in row `bot:<id>` when it has none yet) leads under Bots, out of
  // the rest, and holds its helpers and runs there (`bots.ts` `botHeadsOf`).
  const botHeads = useMemo(() => botHeadsOf(orchestratorRows), [orchestratorRows]);
  const listedSessions = useMemo(() => placeHelpers(shownSessionsOf(sessionItems, cutoff, sessionPins.set, query, filter, said), !!query, helpersShown, [...sessionItems, ...botHeads], sessionPins.set), [sessionItems, cutoff, sessionPins.set, query, filter, said, helpersShown, botHeads]);
  const shownSessions = useMemo(() => (facets.agents?.length || facets.sessionLabels?.length ? listedSessions.filter((r) => sessionInFacets(r, facets)) : listedSessions), [listedSessions, facets]);
  // A teammate's session runs on none of your agents.
  const agents = useMemo(() => agentOptions(listedSessions.filter((r) => !r.lane.teammate), facets), [listedSessions, facets]);
  const sessionLabels = useMemo(() => sessionLabelOptions(listedSessions, facets), [listedSessions, facets]);
  // A session found only by what was said in it shows the line that has the words.
  const saidLines = useMemo(() => saidLinesOf([...allItems, ...archivedItems], query, said), [allItems, archivedItems, query, said]);
  const saidOf = useCallback((k: string) => saidLines.get(k), [saidLines]);
  const runs = useMemo(() => runCounts(allItems), [allItems]);
  const runsOf = useCallback((k: string) => runs.get(k), [runs]);
  // Each session's side conversations: counted on its chip, and listed under it while one answers.
  const sides = useMemo(() => sideCounts(board?.sides), [board?.sides]);
  const sidesOf = useCallback((k: string) => sides.get(k), [sides]);
  const sideGlancesOf = useCallback((k: string) => board?.sides?.[k], [board?.sides]);
  const shownSessionCount = useMemo(() => recentSessionCount(projectItems, cutoff, sessionPins.set), [projectItems, cutoff, sessionPins.set]);
  // The sessions hearing a meeting lead the list, then the pinned ones, each with its helpers
  // under it (and the sessions it started when they go under it), not among the rest.
  const tops = useMemo(() => sessionTops(shownSessions, sessionPins, sessionStarted), [shownSessions, sessionPins, sessionStarted]);
  const { listening: listeningRows, pinned: allPinned, asleep: asleepPins } = tops;
  // Pinned lists a snoozed pin only once the chip on its heading opens them (boardLists.ts
  // `asleepPins`); what's moved among the pins goes by the ones it lists.
  const snoozedPinsOpen = !sectionFolded(SNOOZED_PINS);
  const pinnedRows = useMemo(() => pinsListed(allPinned, asleepPins, snoozedPinsOpen, (r) => r.session.key), [allPinned, asleepPins, snoozedPinsOpen]);
  const asleepPinRows = useMemo(() => allPinned.filter((r) => asleepPins.has(r.session.key)), [allPinned, asleepPins]);
  // A bot's helpers go under its row in Bots, whatever they wait on, and with Started sessions
  // under their session, the sessions it started, leaving the rest (boardLists.ts `botTops`): its
  // helpers at work, or all of them where you asked, and its runs where you asked, from those
  // Sessions lists nowhere else (`unlistedHelpers`).
  // Of a bot's family, its rows list a helper only while it wants you or the panel shows it, the
  // rest riding on its helpers chip (`botFamilyListed`); its face and whether its row is listed go
  // by all of them (`families`).
  const botParts = useMemo(() => {
    if (botHeads.length === 0) return { under: tops.under, families: tops.under, rest: tops.rest, botKeys: [] };
    const listed = new Set(shownSessions.map((r) => r.session.key));
    const bots = botTops(botHeads, tops.rest, unlistedHelpers(sessionItemsOf(lanes), listed, helpersShown), sessionStarted);
    const rows = [...bots.under].map(([k, family]): [string, SessionItem[]] => [k, botFamilyListed(k, family, helpersShown, sessionStarted, query ? listed : null, heldSession)]);
    const botKeys = [...botHeads, ...[...bots.under.values()].flat()].map((r) => r.session.key);
    return { under: new Map([...tops.under, ...rows.filter(([, r]) => r.length > 0)]), families: new Map([...tops.under, ...bots.under]), rest: bots.rest, botKeys };
  }, [botHeads, tops.under, tops.rest, shownSessions, lanes, helpersShown, sessionStarted, query, heldSession]);
  const { under: topHelpers, families: botFamilies, rest: restRows } = botParts;
  // Each session's helpers, a bot's family's from every project, as its rows come (`withBotCounts`).
  const helpers = useMemo(() => {
    const own = helperCounts(allItems);
    return botParts.botKeys.length === 0 ? own : withBotCounts(own, helperCounts(sessionItemsOf(lanes)), botParts.botKeys);
  }, [allItems, lanes, botParts.botKeys]);
  const helpersOf = useCallback((k: string) => helpers.get(k), [helpers]);
  // Under the status headings, or with no groups or grouped by place one list in Sort's order.
  const settledSecs = useSessionSections(restRows, sessionSort, sessionStarted, sessionGroup !== 'none', !!board?.queue?.newest_first, useCoresBy(sessionSort === 'cpu'));
  // In the order you're reading them in while your pointer moves over them (ui/heldOrder.ts), but
  // for what you chose to see and what you've done.
  const sessionSecs = useHeldOrder(settledSecs, [sessionSort, sessionStarted, sessionGroup, board?.queue?.newest_first, current, query, filter, facets, cutoff, deviceFilter, helpersShown, sessionPins.set, teammates.picked.join(), ahead]);
  // Grouped by project, repo or worktree (SessionsView.tsx `groupSessions`): unified ordered list
  // of groups (custom or alphabetical) with sorting applied underneath each group.
  const sessionPlace = placeBy(sessionGroup);
  const groupedSecs = useMemo(
    () => (sessionPlace ? groupSessions(sessionSecs, sessionPlace, { order: groupOrders[sessionPlace], opened: openGroups, whole: !!query }) : null),
    [sessionPlace, sessionSecs, groupOrders, openGroups, query],
  );
  // Under Bots go only the active bots unless you asked for all (bots.ts `botsListedRows`), each by
  // the helpers listed under it, and the one the panel shows, picked in the sidebar, say.
  const archivedBots = useMemo(() => archivedBotRows(botList, lanes, now, !!botListing.showArchivedBots, query), [botList, lanes, now, botListing.showArchivedBots, query]);
  const leadListed = useMemo(() => botsListedRows(orchestratorRows, (k) => botFamilies.get(k), botListing.shown, !!query, heldSession).concat(archivedBots), [orchestratorRows, botFamilies, botListing.shown, query, heldSession, archivedBots]);
  // Every bot, and of their rows the ones listed, which a drag or ⌃⌘↑ ⌃⌘↓ moves among, the
  // bots not listed keeping their places in your order (bots.ts `botOrderAfter`).
  const botFaceRows = useMemo(() => botFaces(orchestratorRows), [orchestratorRows]);
  const botsListed = useMemo(() => leadListed.filter((r) => botsOfView.includes(r)), [leadListed, botsOfView]);
  const sessionParts = useMemo<SessionSectionParts>(
    () => ({ orchestrators: leadListed, leads: orchestratorRows.concat(archivedBots), listening: listeningRows, pinned: allPinned, asleepPins, topHelpers, sections: sessionSecs, groups: groupedSecs, archived: archivedShown }),
    [leadListed, orchestratorRows, archivedBots, listeningRows, allPinned, asleepPins, topHelpers, sessionSecs, groupedSecs, archivedShown],
  );
  const sessionRows = useMemo<ListRow[]>(() => visibleSessionRows(sessionParts, sectionFolded, groupCollapsed ? (g) => groupCollapsed('sessions', g) : undefined), [sessionParts, sectionFolded, groupCollapsed]);
  const hasSessions = useMemo(() => hasSessionSections(sessionParts, showArchived, !!query) || archivedTotal > 0 || !!archived?.error, [sessionParts, showArchived, query, archivedTotal, archived?.error]);
  // What waits on you, for working through it from a session's panel (useWaitingQueue.ts).
  const waitingRows = useMemo(() => waitingQueue([...orchestratorRows, ...shownSessions]), [orchestratorRows, shownSessions]);

  // The PRs view: the project's PRs with the worktrees that hold them and the sessions that
  // worked on them, archived ones too (including hydrated on-demand archived entries, filtered by
  // `deviceFilter` and also indexed by key for archived sessions that worked in a visited worktree),
  // and the ones teammates share, who are on none of your devices.
  const teamLanes = deviceFilter.length > 0 ? NO_LANES : teammates.all;
  const { sessionIndex, archivedByKey } = useMemo(() => {
    const m = sessionIndexOf([...rawLanes, ...teamLanes]);
    const byKey = new Map<string, { lane: Lane; session: Session }>();
    for (const lane of rawLanes) {
      for (const session of lane.sessions) {
        if (!session.archived || session.visitor) continue;
        if (!byKey.has(session.key)) byKey.set(session.key, { lane, session });
      }
    }
    for (const r of [...(archived?.hydrated ?? []), ...(archived?.items ?? [])]) {
      if (!matchesDeviceFilter(r.session.key, deviceFilter)) continue;
      const k = `${r.lane.id}::${r.session.key}`;
      if (!m.has(k)) m.set(k, { lane: r.lane, session: r.session });
      if (!byKey.has(r.session.key)) byKey.set(r.session.key, { lane: r.lane, session: r.session });
    }
    return { sessionIndex: m, archivedByKey: byKey };
  }, [rawLanes, teamLanes, archived?.hydrated, archived?.items, deviceFilter]);
  const laneById = useMemo(() => new Map(lanes.map((l) => [l.id, l])), [lanes]);
  const onYourMachines = prSessionsOf(devices);
  const elsewhere = useMemo(() => prSessionsWith(onYourMachines, teammates.prs), [onYourMachines, teammates.prs]);
  const prRow = useCallback((pr: PrItem): PrRowItem => prRowOf(pr, laneById, sessionIndex, elsewhere, archivedByKey), [laneById, sessionIndex, elsewhere, archivedByKey]);
  const projectPrs = useMemo(() => (board?.prs ?? []).filter((p) => current === ALL_PROJECTS || p.project === current), [board?.prs, current]);
  const listedPrs = useMemo(() => prRowsOf(projectPrs, cutoff, prPins.set, query, filter, laneById, sessionIndex, said, elsewhere, archivedByKey), [projectPrs, cutoff, query, filter, laneById, sessionIndex, prPins.set, said, elsewhere, archivedByKey]);
  const prRows = useMemo(() => listedPrs.filter((r) => prInFacets(r, facets)), [listedPrs, facets]);
  // The pinned PRs show in every tab.
  const prFacets = useMemo(() => prFacetOptions(listedPrs, facets, (r) => inPrTab(r.pr, prTab) || prPins.set.has(r.pr.key)), [listedPrs, facets, prTab, prPins.set]);
  // Pinned PRs lead the PRs view in your order, whatever their age, and leave its sections.
  const allPinnedPrs = useMemo(() => inPinOrder(prRows, prPins.keys, (r) => r.pr.key), [prRows, prPins.keys]);
  // A snoozed one only once the chip on Pinned's heading opens them, as in Sessions.
  const asleepPrs = useMemo(() => asleepPrPins(allPinnedPrs), [allPinnedPrs]);
  const snoozedPrPinsOpen = !sectionFolded(SNOOZED_PR_PINS);
  const pinnedPrRows = useMemo(() => pinsListed(allPinnedPrs, asleepPrs, snoozedPrPinsOpen, (r) => r.pr.key), [allPinnedPrs, asleepPrs, snoozedPrPinsOpen]);
  const asleepPrPinRows = useMemo(() => allPinnedPrs.filter((r) => asleepPrs.has(r.pr.key)), [allPinnedPrs, asleepPrs]);
  const prSecs = useMemo(() => prSections(prRows.filter((r) => !prPins.set.has(r.pr.key)), prSort, prTab, prGroup !== 'none'), [prRows, prPins.set, prSort, prTab, prGroup]);
  const prCounts = useMemo(() => prTabCounts(prRows), [prRows]);
  // Grouped by project, repo or worktree (groups.ts): a PR that needs you never folds away, and
  // Merged & closed groups among itself at the bottom.
  const prPlaceBy = placeBy(prGroup);
  const groupedPrs = useMemo(
    () => (prPlaceBy ? groupRows(prSecs, prPlaceBy, (r) => prPlace(r, prPlaceBy), { order: groupOrders[prPlaceBy], opened: openPrGroups, whole: !!query, awake: ([r]) => prMove(r) !== null, apart: (id) => id === 'done' }) : null),
    [prPlaceBy, prSecs, groupOrders, openPrGroups, query],
  );
  // What a heading folds away (PrsView.tsx): Merged & closed until you show it, any other once you
  // fold it (groupPrefs.ts `sectionFold`).
  const prVisible = useMemo<ListRow[]>(() => {
    const shut = (id: string) => (id === 'done' ? !showDonePrs : !!groupCollapsed?.('prs', { fold: sectionFold(id) }));
    return [...(shut('pinned') ? [] : pinnedPrRows), ...rowsShown(prSecs, groupedPrs, shut, (g) => !!groupCollapsed?.('prs', g))];
  }, [pinnedPrRows, groupedPrs, prSecs, showDonePrs, groupCollapsed]);
  const openPrCount = useMemo(() => projectPrs.filter((p) => prIsOpen(p) && p.updatedAt >= cutoff).length, [projectPrs, cutoff]);
  const requestedCount = useMemo(() => projectPrs.filter(waitsOnReview).length, [projectPrs]);
  // Whether the project's PRs are in from GitHub, for the view to say it's reading them.
  const githubPrs = board ? prsRead(board, current) : 'read';

  // The Todo view: the project's todos, with the worktrees and sessions they're linked to.
  const homes = useMemo<Map<string, Placed>>(() => sessionHomes(lanes), [lanes]);
  // Archived ones too, for what a schedule's panel lists (`scheduleSessions`): an archived run's
  // session still has the ones it started after it, and every one is a click away.
  const allHomes = useMemo<Map<string, Placed>>(() => {
    const m = sessionHomes(rawLanes);
    for (const r of archived?.hydrated ?? []) if (!m.has(r.session.key)) m.set(r.session.key, { lane: r.lane, session: r.session });
    for (const r of archived?.items ?? []) if (!m.has(r.session.key)) m.set(r.session.key, { lane: r.lane, session: r.session });
    return m;
  }, [rawLanes, archived?.hydrated, archived?.items]);
  const labelById = useMemo(() => new Map(labels.map((l) => [l.id, l])), [labels]);
  const projectTodos = useMemo(() => todos.filter((t) => current === ALL_PROJECTS || t.project === current), [todos, current]);
  const everyHome = useMemo(() => sessionHomes(everyLane), [everyLane]);
  const todoItems = useMemo(() => projectTodos.map((t) => todoItem(t, laneById, homes, labelById, everyHome)), [projectTodos, laneById, homes, labelById, everyHome]);
  const listedTodos = useMemo(() => todoItems.filter((r) => todoInQuery(r, query, said) && todoInFilter(r, filter)), [todoItems, query, said, filter]);
  const todoRows = useMemo(() => listedTodos.filter((r) => todoInFacets(r, facets)), [listedTodos, facets]);
  const todoLabels = useMemo(() => todoLabelOptions(listedTodos, labels, facets), [listedTodos, labels, facets]);
  const todoSecs = useMemo(() => todoSections(todoRows, todos, todoSort, todoGroup !== 'none'), [todoRows, todos, todoSort, todoGroup]);
  // Grouped by project, repo or worktree (groups.ts): one in progress or in review never folds
  // away, Done groups among itself, and Archived stays ungrouped at the end.
  const todoPlaceBy = placeBy(todoGroup);
  const groupedTodos = useMemo(
    () =>
      todoPlaceBy
        ? groupRows(todoSecs.filter((s) => s.id !== 'archived'), todoPlaceBy, (r) => todoPlace(r, todoPlaceBy), {
            order: groupOrders[todoPlaceBy],
            opened: openTodoGroups,
            whole: !!query,
            awake: ([r]) => AT_WORK.has(itemSection(r, todos)),
            apart: (id) => id === 'done',
          })
        : null,
    [todoPlaceBy, todoSecs, groupOrders, openTodoGroups, query, todos],
  );
  // What a heading folds away (TodoView.tsx): Done and Archived until you show them, any other once
  // you fold it (groupPrefs.ts `sectionFold`). Grouped, Archived stays ungrouped at the end.
  const todoVisible = useMemo<ListRow[]>(() => {
    const shut = (id: string) => (id === 'done' ? !showDoneTodos : id === 'archived' ? !showArchivedTodos : !!groupCollapsed?.('todo', { fold: sectionFold(id) }));
    const collapsed = (g: ListGroup<TodoItem>) => !!groupCollapsed?.('todo', g);
    if (!groupedTodos) return rowsShown(todoSecs, null, shut, collapsed);
    const archived = shut('archived') ? [] : (todoSecs.find((s) => s.id === 'archived')?.rows ?? []);
    return [...rowsShown(todoSecs, groupedTodos, shut, collapsed), ...archived];
  }, [groupedTodos, todoSecs, showDoneTodos, showArchivedTodos, groupCollapsed]);
  const openTodoCount = useMemo(() => projectTodos.filter(isOpen).length, [projectTodos]);
  // Which todos each session and worktree is on, for their chips.
  const todoLinks = useMemo(() => todoIndex(todos, homes), [todos, homes]);
  // Which todos each session is linked to depends on the todos alone, so rows that ask keep one
  // function between pushes and needn't render again.
  const sessionTodos = useMemo(() => todoIndex(todos, new Map()).bySession, [todos]);
  const todosFor = useCallback((k: string) => sessionTodos.get(k), [sessionTodos]);

  // The board the Board view shows: what its rules ask of everything in its project, the archived
  // sessions it has by hand among it, and what's on it (boards/rules.ts). Under All projects a
  // project's board is of that project's work alone (`boardPart`). With no board, nothing's on one.
  const boardProject = shownBoard?.project ?? current;
  const part = useMemo(
    () => boardPart(boardProject, current, { lanes: projectLanes, sessions: projectItems, todoItems, todoRows, prs: projectPrs }, lanes),
    [boardProject, current, projectLanes, projectItems, todoItems, todoRows, projectPrs, lanes],
  );
  const boardArchived = useMemo(() => {
    if (!shownBoard) return [];
    const local = archivedOn(rawLanes, shownBoard);
    const hydrated = archived?.hydrated ?? [];
    if (hydrated.length === 0) return local;
    const added = new Set(shownBoard.added);
    const seen = new Set(local.map((r) => r.session.key));
    const extra = hydrated.filter((r) => !seen.has(r.session.key) && inProject(r.lane, shownBoard.project) && added.has(`session:${r.session.key}`));
    return extra.length > 0 ? [...local, ...extra] : local;
  }, [rawLanes, shownBoard, archived?.hydrated]);
  const boardSessions = useMemo(() => (boardArchived.length > 0 ? [...part.sessions, ...boardArchived] : part.sessions), [part.sessions, boardArchived]);
  const subjects = useMemo(() => subjectsOf({ todoItems: part.todoItems, todos, sessionItems: boardSessions, lanes: part.lanes, prs: part.prs, labels }), [part.todoItems, todos, boardSessions, part.lanes, part.prs, labels]);
  const member = useMemo(() => (shownBoard ? memberTest(shownBoard, subjects, now) : onNoBoard), [shownBoard, subjects, now]);
  // What the rules ask of everything the window shows, for whether another board holds a thing
  // (Add to board ›): under All projects the shown board's are of its own project alone, so the
  // window's go in beside them.
  const allSubjects = useMemo(
    () => (boardProject === current ? subjects : new Map([...subjectsOf({ todoItems, todos, sessionItems: projectItems, lanes: projectLanes, prs: projectPrs, labels }), ...subjects])),
    [boardProject, current, subjects, todoItems, todos, projectItems, projectLanes, projectPrs, labels],
  );
  // Its Kanban: the board's todos listed, and its sessions listed that no open todo's card shows,
  // in its columns, those it has by hand whatever their age. A label picked shows the todos with
  // it and the sessions you put it on.
  const handSessions = useMemo(() => (shownBoard ? addedSessions(shownBoard) : new Set<string>()), [shownBoard]);
  const boardShown = useMemo(() => (shownBoard ? shownSessionsOf(boardSessions, cutoff, handSessions, query, filter, said) : []), [shownBoard, boardSessions, cutoff, handSessions, query, filter, said]);
  const cardSessions = useMemo(() => {
    const picks = facets.labels ?? [];
    return picks.length > 0 ? boardShown.filter((r) => ownLabels(r.session, labels).some((id) => picks.includes(id))) : boardShown;
  }, [facets.labels, boardShown, labels]);
  const doneSince = cutoff || now - DONE_SPAN;
  const kanbanCols = useMemo(
    () => (shownBoard ? kanbanColumns({ todoRows: part.todoRows, todos, sessions: cardSessions, prs: board?.prs ?? [], doneSince, board: shownBoard, subjects, member, now }) : []),
    [part.todoRows, todos, cardSessions, board?.prs, doneSince, shownBoard, subjects, member, now],
  );
  const kanbanVisible = useMemo<ListRow[]>(() => kanbanCols.flatMap((c) => (columnOpen(c) ? c.cards : [])), [kanbanCols, columnOpen]);
  // Its Labels count the sessions it shows as cards of their own too, whatever label is picked, so
  // one you put only on sessions is there to pick.
  const kanbanLabels = useMemo(() => {
    const cards = shownBoard ? kanbanSessionCards({ todoRows: part.todoRows, todos, sessions: boardShown, prs: board?.prs ?? [], doneSince, board: shownBoard, member }) : [];
    return todoLabelOptions(listedTodos, labels, facets, cards);
  }, [shownBoard, part.todoRows, todos, boardShown, board?.prs, doneSince, member, listedTodos, labels, facets]);
  // What its canvas shows, whatever the search and the filters, which fade cards there instead.
  const canvasShows = useMemo(
    () => (shownBoard ? canvasCards({ todoItems: part.todoItems, todos, sessions: boardSessions, prs: part.prs, board: shownBoard, member }) : new Set<string>()),
    [shownBoard, part.todoItems, todos, boardSessions, part.prs, member],
  );
  // What's open on it: the cards outside the columns that start folded (Done).
  const openCardCount = useMemo(() => kanbanCols.reduce((n, c) => (c.column?.folded ? n : n + c.cards.length), 0), [kanbanCols]);

  // The sidebar's and the switcher's counts, and what each facet offers.
  const facetOptions = useMemo<Record<FacetId, FacetOption[]>>(() => ({ agents, sessionLabels, repos: prFacets.repos, prLabels: prFacets.prLabels, authors: prFacets.authors, labels: todoLabels }), [agents, sessionLabels, prFacets, todoLabels]);
  const kanbanFacetOptions = useMemo<Record<FacetId, FacetOption[]>>(() => ({ ...facetOptions, labels: kanbanLabels }), [facetOptions, kanbanLabels]);
  const counts = useMemo(() => inboxCounts(recentLanes), [recentLanes]);
  const totalLanes = useMemo(() => lanes.filter((l) => !l.hidden).length, [lanes]);
  const actions = useMemo(() => projectActions(lanes, projects, cutoff, lanePins.set, since), [lanes, projects, cutoff, lanePins.set, since]);

  return {
    projects,
    current,
    lanes,
    projectLanes,
    deviceNeeds,
    deviceWorking,
    archivedItems,
    archivedTotal,
    recentLanes,
    shownSessions,
    saidOf,
    shownSessionCount,
    listeningRows,
    pinnedRows,
    asleepPinRows,
    orchestratorRows,
    leadListed,
    botFaceRows,
    sideBots,
    sideUnder,
    botsShown: botListing.shown,
    showArchivedBots: !!botListing.showArchivedBots,
    botsListed,
    topHelpers,
    botFamilies,
    sessionSecs,
    groupedSecs,
    groupedPrs,
    groupedTodos,
    sessionParts,
    sessionRows,
    teammates,
    hasSessions,
    waitingRows,
    laneById,
    prSessions: elsewhere,
    prRowOf: prRow,
    prRows,
    pinnedPrRows,
    asleepPrPinRows,
    prSecs,
    prVisible,
    openPrCount,
    requestedCount,
    prCounts,
    githubPrs,
    homes,
    allHomes,
    labelById,
    facetOptions,
    kanbanFacetOptions,
    projectTodos,
    todoItems,
    todoSecs,
    todoVisible,
    openTodoCount,
    todoLinks,
    todosFor,
    subjects,
    allSubjects,
    member,
    canvasShows,
    rawLanes,
    boardLanes: part.lanes,
    boardArchived,
    archivedByKey,
    kanbanCols,
    kanbanVisible,
    openCardCount,
    helpersOf,
    runsOf,
    sidesOf,
    sideGlancesOf,
    counts,
    totalLanes,
    actions,
  };
}
