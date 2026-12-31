// Bringing any session, worktree, PR, todo, schedule, board, link, or terminal into view in the
// main window (from the floating bar, quick panel, desktop cards, or deep links), plus opening
// folded groups and scrolling the revealed row into sight.

import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { archivedSessions, type Reveal } from './api';
import { ageListingChain, ageListingPr, chainOf, prInDone, revealing, sessionItemOf, sessionItemsOf, unarchived } from './boardLists';
import { SNOOZED_PR_PINS } from './sectionFolds';
import { botRowTarget } from './bots';
import type { useBoards } from './boards/useBoards';
import { openBotDialog } from './botDialog';
import type { DeviceFilter } from './devices';
import { groupsOf } from './groups';
import { groupFoldsHolding, sectionFoldHolding, sessionGroupFoldsHolding, type useGroupPrefs } from './groupPrefs';
import { homeOf, type BoardRow } from './lanes';
import { useLatest } from './latest';
import { NEW_SESSION_WAIT_MS, listedIn } from './newSession';
import type { useMainPrefs } from './mainPrefs';
import { AGES } from './mainViews';
import type { usePins } from './pins';
import { errorText } from './report';
import { scheduleProject } from './schedules';
import type { SnoozeAsk } from './snooze';
import type { TodoItem, useTodoStore } from './todos';
import type { ArchivedEntry, Board, DevicesView, Lane } from './types';
import type { Drill } from './ui/MainPanel';
import { showPrTab } from './ui/PrInspector';
import type { SettingsSection } from './ui/SettingsDialog';
import { ALL_PROJECTS } from './ui/ProjectSwitcher';
import { inPrTab, reviewSnoozed, type PrRowItem } from './ui/PrsView';
import { hasServerArchived } from './useArchivedSessions';
import type { useBoardLists } from './useBoardLists';
import type { useNewSession } from './useNewSession';
import type { useRevealFind } from './useRevealFind';
import type { useSchedulesView } from './useSchedulesView';
import type { useTodoView } from './useTodoView';

type Row = BoardRow | PrRowItem | TodoItem;

/** A row's element id, for the list's active descendant. From its key, not its place in the
 *  list, so a row keeps its id when others move and needn't render again. */
export function domIdOf(key: string): string {
  return `row-${key}`;
}

export function domId(r: { key: string }): string {
  return domIdOf(r.key);
}

export interface MainRevealDeps {
  board: Board | null;
  devices?: DevicesView | null;
  deviceLanes: Lane[];
  loading: boolean;
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  archivedByKey: ReadonlyMap<string, ArchivedEntry>;
  seedArchived?: (entry: ArchivedEntry) => void;
  boards: ReturnType<typeof useBoards>;
  schedView: ReturnType<typeof useSchedulesView>;
  todoStore: ReturnType<typeof useTodoStore>;
  todoView: ReturnType<typeof useTodoView>;
  groupPrefs: ReturnType<typeof useGroupPrefs>;
  sessionPins: ReturnType<typeof usePins>;
  prPins: ReturnType<typeof usePins>;
  selectedKey: string | null;
  setSelectedKey: Dispatch<SetStateAction<string | null>>;
  unpick?: () => void;
  visible: readonly Row[];
  setDeviceFilter: Dispatch<SetStateAction<DeviceFilter>>;
  setQuery: (q: string) => void;
  clearFilters: () => void;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  setSnoozing: Dispatch<SetStateAction<SnoozeAsk | null>>;
  setRevealFind: ReturnType<typeof useRevealFind>['setRevealFind'];
  setShowArchived: (v: boolean) => void;
  setShowArchivedBots: (v: boolean) => void;
  /** Opens a fold of the lists (sectionFolds.ts): a pinned PR's snoozed ones, for one shown. */
  unfoldSection?: (id: string) => void;
  setShowDonePrs: (v: boolean) => void;
  setOpenGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  setOpenPrGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  setOpenTodoGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  pickProject: (name: string) => void;
  focusCanvasIds: (ids: string[]) => void;
  unfoldSessionRow: (key: string) => boolean;
  setBoxFocus: (key: string) => void;
  openNew: ReturnType<typeof useNewSession>['openNew'];
  showTerminal: (id: string, wait: boolean) => void;
  openSettings: (section?: SettingsSection) => void;
  focusLane: (lane: Lane, row?: { key: string; select: () => void }, moved?: boolean) => void;
  setToast: (message: string) => void;
  takeLink: () => void;
}

export function useMainReveal(deps: MainRevealDeps) {
  // The floating bar, the quick panel or a card on the desktop asks to show a session, worktree,
  // PR or todo here: in its project, with no search or machine filter hiding it, nor a PR or
  // worktree shown in its panel's place (`drill`), which selecting what's selected already would
  // leave.
  // Each time something asks to show a row here, which opens the group that folds it away even
  // when it's the row selected already.
  const [revealed, setRevealed] = useState(0);
  const [pendingUnfold, setPendingUnfold] = useState<string | null>(null);
  const [scrollTo, setScrollTo] = useState<string | null>(null);
  const unfoldedFor = useRef<string | null>(null);
  const archivedAsk = useRef(0);
  useEffect(
    () => () => {
      archivedAsk.current += 1;
    },
    [],
  );

  const revealArchived = useLatest((hit: ArchivedEntry, find?: string) => {
    const { board, deviceLanes, prefs, lists, setSelectedKey, setDeviceFilter, setQuery, clearFilters, setDrill, setRevealFind, setShowArchived, pickProject, seedArchived } = deps;
    const home = hit.lane.project;
    if (!home) return;
    const everyLane = [...(board?.lanes ?? []), ...deviceLanes];
    const offMachine = !lists.rawLanes.some((l) => l.id === hit.lane.id) && everyLane.some((l) => l.id === hit.lane.id);
    setRevealed((n) => n + 1);
    setRevealFind(find ? { key: hit.session.key, ask: { words: find, n: Date.now() } } : null);
    if (lists.current !== ALL_PROJECTS && lists.current !== home) pickProject(home);
    if (offMachine) setDeviceFilter([]);
    setQuery('');
    setDrill(null);
    prefs.setView('sessions');
    clearFilters();
    setShowArchived(true);
    seedArchived?.(hit);
    const key = `${hit.lane.id}::${hit.session.key}`;
    setSelectedKey(key);
    setScrollTo(key);
  });

  const reportArchivedError = useLatest((e: unknown) => {
    deps.setToast(errorText(e));
  });

  const reveal = useLatest((r: Reveal) => {
    archivedAsk.current += 1;
    const {
      board,
      deviceLanes,
      prefs,
      lists,
      archivedByKey,
      boards,
      schedView,
      todoStore,
      todoView,
      groupPrefs,
      sessionPins,
      prPins,
      selectedKey,
      setSelectedKey,
      setDeviceFilter,
      setQuery,
      clearFilters,
      setDrill,
      setSnoozing,
      setRevealFind,
      setShowArchived,
      unfoldSection,
      setShowDonePrs,
      pickProject,
      focusCanvasIds,
      unfoldSessionRow,
      openNew,
      showTerminal,
      openSettings,
      focusLane,
      takeLink,
    } = deps;
    const { views, boardsOn, age, setAge, prTab, setPrTab, setView, setCanvasMode, setHelpersShownList } = prefs;
    const { rawLanes, lanes, current } = lists;

    if (r.kind === 'link') {
      takeLink();
      return;
    }
    // Sessions, with New session in its panel: the cursor in its box, or on its way already.
    if (r.kind === 'new') {
      setView('sessions');
      setDrill(null);
      openNew(r.ask, selectedKey, r.sent, prefs.view);
      return;
    }
    if (r.kind === 'terminal') {
      showTerminal(r.id, !!r.wait);
      return;
    }
    // A view's chord pressed in a window that floats: that view, as the chord goes to it here.
    // One this window doesn't have (a board's, with boards off) leaves it on the one it shows.
    if (r.kind === 'view') {
      const to = views.find((v) => v.id === r.view);
      if (to) setView(to.id);
      return;
    }
    // Pick a time… in a Snooze menu: the window it was in is left as it is, and this one asks.
    if (r.kind === 'snooze') {
      setSnoozing({ keys: r.keys, reviews: r.reviews });
      return;
    }
    if (r.kind === 'settings') {
      openSettings(r.section);
      return;
    }
    // A board `codealong board open` asked for, or the canvas `board arrange --show` laid out,
    // with the frames it made in view. The command turns these down while boards are off.
    if (r.kind === 'board') {
      setRevealed((n) => n + 1);
      setRevealFind(null);
      if (!boardsOn) return;
      if (current !== r.project) pickProject(r.project);
      boards.pick(r.board, r.project);
      setQuery('');
      clearFilters();
      setDrill(null);
      setView(r.layout);
      if (r.focus?.length) {
        setCanvasMode('board');
        focusCanvasIds(r.focus);
      }
      return;
    }
    // A schedule a session came from: the Schedules view, on it, in the project that lists it
    // (All projects for one in none).
    if (r.kind === 'schedule') {
      setRevealed((n) => n + 1);
      setRevealFind(null);
      const x = board?.schedules?.find((s) => s.id === r.id);
      const home = x ? (scheduleProject(x, board?.lanes ?? [], board?.bots) ?? ALL_PROJECTS) : current;
      if (current !== ALL_PROJECTS && current !== home) pickProject(home);
      setQuery('');
      setView('schedules');
      if (schedView.scheduleListed.grouped) {
        const g = groupsOf(schedView.scheduleListed.grouped).find((x) => x.all.some((s) => s.id === r.id));
        if (g) groupPrefs.uncollapse('schedules', g.fold);
      }
      schedView.setScheduleId(r.id);
      schedView.setScheduleSession(null);
      // Its own panel, not what a heading showed in its place.
      setDrill(null);
      return;
    }
    // A bot (from a dashboard it keeps, say, or a link): its live session in Sessions, or its stand-in panel.
    if (r.kind === 'bot') {
      revealBot(r.id, deps, setRevealed, setPendingUnfold, setScrollTo);
      return;
    }
    // A todo the quick panel found: the Todo view, in its project.
    if (r.kind === 'todo') {
      setRevealed((n) => n + 1);
      setRevealFind(null);
      const t = todoStore.todos.find((x) => x.id === r.id);
      if (t) {
        setDrill(null);
        todoView.showTodo(t);
      }
      return;
    }
    // A worktree on a machine the sidebar's machine filter leaves out shows with the filter
    // cleared, as the sidebar's other filters are, and is looked for among every machine's.
    const everyLane = [...(board?.lanes ?? []), ...deviceLanes];
    const laneId = revealLaneId(r, everyLane);
    const offMachine = laneId != null && !rawLanes.some((l) => l.id === laneId) && everyLane.some((l) => l.id === laneId);
    const listed = offMachine ? unarchived(everyLane) : lanes;
    const lane = listed.find((l) => l.id === laneId);
    const session = lane?.sessions.find((s) => s.key === (r.kind === 'session' ? r.key : ''));
    // The engine extracts archived sessions off live `board.lanes`; reveal checks `archivedByKey`,
    // then any archived session still present in `everyLane`, and fetches `archivedSessions({ keys: [r.key] })` on a miss.
    const archivedHit = r.kind === 'session' && !session ? archivedByKey.get(r.key) : undefined;
    const archivedLane = archivedHit?.lane ?? (r.kind === 'session' && !session ? everyLane.find((l) => l.id === laneId) : undefined);
    const archived = archivedHit?.session ?? archivedLane?.sessions.find((s) => s.key === (r.kind === 'session' ? r.key : '') && s.archived);
    if (r.kind === 'session' && !session && !archived) {
      if (!hasServerArchived(board, deps.devices)) return;
      const id = archivedAsk.current;
      void archivedSessions({ keys: [r.key] })
        .then((page) => {
          if (archivedAsk.current !== id) return;
          const hit = page.items.find((e) => e.session.key === r.key);
          if (hit) revealArchived.current(hit, r.find);
        })
        .catch((e: unknown) => {
          if (archivedAsk.current !== id) return;
          reportArchivedError.current(e);
        });
      return;
    }
    const pr = r.kind === 'pr' ? board?.prs.find((p) => p.key === r.key) : undefined;
    const home = lane?.project ?? archivedLane?.project ?? pr?.project;
    if (!home) return;
    setRevealed((n) => n + 1);
    setRevealFind(r.kind === 'session' && r.find ? { key: r.key, ask: { words: r.find, n: Date.now() } } : null);
    if (current !== ALL_PROJECTS && current !== home) pickProject(home);
    if (offMachine) setDeviceFilter([]);
    setQuery('');
    setDrill(null);
    if (lane && r.kind === 'worktree') {
      // In another project, or on a machine that wasn't listed, what's listed now isn't what will be.
      focusLane(lane, undefined, (current !== ALL_PROJECTS && current !== home) || offMachine);
    } else if (archivedLane && archived) {
      // Its row in the Archived fold, opened, with its conversation in the panel; the age
      // filter doesn't apply there.
      setView('sessions');
      clearFilters();
      setShowArchived(true);
      const key = `${archivedLane.id}::${archived.key}`;
      setSelectedKey(key);
      setScrollTo(key);
    } else if (lane && session) {
      // Its own row in Sessions, with its conversation in the panel, whichever view was showing:
      // the board would only show its line on its worktree's row.
      setView('sessions');
      clearFilters();
      // One older than the age filter lets through: the filter widens as far as it, as for a PR,
      // and as far as the sessions a helper or a run is listed under. A finished helper, or a run
      // its session's row only counts, is listed under its session.
      const item = sessionItemOf({ lane, session });
      const items = sessionItemsOf(listed);
      const wider = ageListingChain(chainOf(item, items).map((r) => r.session), sessionPins.set, AGES, age, Date.now());
      if (wider) setAge(wider);
      setHelpersShownList((prev) => revealing(prev, items, item));
      const key = `${lane.id}::${session.key}`;
      unfoldSessionRow(key);
      setPendingUnfold(key);
      setSelectedKey(key);
    } else if (pr) {
      if (r.kind === 'pr' && r.tab) showPrTab(pr.key, r.tab);
      setView('prs');
      clearFilters();
      if (prInDone(pr, prPins.set)) setShowDonePrs(true);
      // A pin snoozed out of sight in Pinned comes into it.
      if (prPins.set.has(pr.key) && reviewSnoozed(pr)) unfoldSection?.(SNOOZED_PR_PINS);
      // Under its own tab when the one shown doesn't list it (a pinned one shows in every tab).
      // Only as it's shown: a tab picked after it stays, with it selected out of sight.
      if (!prPins.set.has(pr.key) && !inPrTab(pr, prTab)) setPrTab(pr.mine ? 'mine' : 'others');
      // One older than the age filter lets through: the filter widens as far as it.
      const wider = ageListingPr(pr, prPins.set, AGES, age, Date.now());
      if (wider) setAge(wider);
      setSelectedKey(`pr:${pr.key}`);
      // The list goes to it, though it was selected already: under a tab picked since, or
      // scrolled out of sight, its selection alone wouldn't move the list.
      setScrollTo(`pr:${pr.key}`);
    }
  });

  const { loading, selectedKey, visible, prefs, lists, groupPrefs, setOpenGroups, setOpenPrGroups, setOpenTodoGroups, unfoldSessionRow } = deps;
  const { view, sessionGroup, sessionStarted, prGroup, todoGroup } = prefs;
  const { homes, lanes, groupedSecs, groupedPrs, groupedTodos, pinnedPrRows, prSecs, todoSecs } = lists;

  // A row selected where its group or its section folds or collapses it away opens them, once as
  // selected. Merged & closed, Done and Archived open as the reveal says (`setShowDonePrs`).
  useEffect(() => {
    const ask = `${selectedKey}#${revealed}#${view}:${view === 'prs' ? prGroup : view === 'todo' ? todoGroup : `${sessionGroup}:${sessionStarted}`}`;
    if (loading || !selectedKey || unfoldedFor.current === ask) return;
    unfoldedFor.current = ask;
    if (visible.some((r) => r.key === selectedKey)) return;
    const openFolds = (v: string, set: Dispatch<SetStateAction<ReadonlySet<string>>>, folds: string[]) => {
      if (folds.length === 0) return;
      for (const f of folds) groupPrefs.uncollapse(v, f);
      set((o) => (folds.every((k) => o.has(k)) ? o : new Set([...o, ...folds])));
      setScrollTo(selectedKey);
    };
    const openSection = (v: string, fold: string | null) => {
      if (!fold) return;
      groupPrefs.uncollapse(v, fold);
      setScrollTo(selectedKey);
    };
    if (view === 'sessions') {
      const chainKeys = () => {
        const home = homes.get(selectedKey.split('::')[1] ?? '');
        return home ? chainOf(sessionItemOf(home), sessionItemsOf(lanes), sessionStarted === 'under').map((r) => r.key) : [];
      };
      openFolds('sessions', setOpenGroups, sessionGroupFoldsHolding(groupedSecs, selectedKey, chainKeys));
    } else if (view === 'prs') {
      openFolds('prs', setOpenPrGroups, groupFoldsHolding(groupedPrs, selectedKey));
      openSection('prs', sectionFoldHolding(prSecs, groupedPrs, selectedKey, pinnedPrRows));
    } else if (view === 'todo') {
      openFolds('todo', setOpenTodoGroups, groupFoldsHolding(groupedTodos, selectedKey));
      openSection('todo', sectionFoldHolding(todoSecs, groupedTodos, selectedKey));
    }
  }, [loading, selectedKey, revealed, visible, view, sessionGroup, sessionStarted, prGroup, todoGroup, homes, lanes, groupedSecs, groupedPrs, groupedTodos, pinnedPrRows, prSecs, todoSecs, groupPrefs, setOpenGroups, setOpenPrGroups, setOpenTodoGroups]);

  // A revealed session's section or group opens after filters and age widen to list it (`pendingUnfold`).
  useEffect(() => {
    if (!pendingUnfold) return;
    if (pendingUnfold !== selectedKey || unfoldSessionRow(pendingUnfold)) setPendingUnfold(null);
  }, [pendingUnfold, selectedKey, unfoldSessionRow]);

  useEffect(() => {
    if (!scrollTo) return;
    // Only while it's still the row selected: another selected meanwhile is scrolled to as it's
    // selected, and a later push mustn't take the list back to this one.
    if (scrollTo !== selectedKey) {
      setScrollTo(null);
      return;
    }
    if (!visible.some((r) => r.key === scrollTo)) return;
    document.getElementById(domIdOf(scrollTo))?.scrollIntoView({ block: 'nearest' });
    setScrollTo(null);
  }, [scrollTo, selectedKey, visible]);

  return { reveal: useForkReveal(deps, reveal), setScrollTo };
}

/** A window with no panel to follow the copy in asks the main window to show it.
 *  The id can arrive before the board update, including from another device. */
function useForkReveal(deps: MainRevealDeps, reveal: { current: (r: Reveal) => void }) {
  const [pending, setPending] = useState<{ key: string; over: string | null } | null>(null);
  const { board, deviceLanes, selectedKey, setBoxFocus } = deps;
  useEffect(() => {
    if (!pending) return;
    if (pending.over !== selectedKey) return setPending(null);
    const lane = listedIn([...(board?.lanes ?? []), ...deviceLanes], pending.key);
    if (!lane) return;
    setPending(null);
    reveal.current({ kind: 'session', laneId: lane.id, key: pending.key });
    setBoxFocus(`${lane.id}::${pending.key}`);
  }, [board, deviceLanes, pending, reveal, selectedKey, setBoxFocus]);
  useEffect(() => {
    if (!pending) return;
    const timer = window.setTimeout(() => setPending(null), NEW_SESSION_WAIT_MS);
    return () => window.clearTimeout(timer);
  }, [pending]);
  return useLatest((r: Reveal) => {
    if (r.kind === 'fork') setPending({ key: r.key, over: selectedKey });
    else {
      setPending(null);
      reveal.current(r);
    }
  });
}

/** Resolves the lane id for a session or worktree reveal, looking up the session's home lane
 *  (ignoring visitor rows) when the caller only knows its key (e.g. clicking an archive toast). */
export function revealLaneId(r: Reveal, everyLane: Lane[]): string | null {
  if (r.kind === 'worktree') return r.laneId;
  if (r.kind !== 'session') return null;
  if (r.laneId) return r.laneId;
  return homeOf(everyLane, r.key)?.lane.id ?? '';
}

/** Reveals a bot in Sessions, one on another of your machines too: its live session when it has one,
 *  else its stand-in panel, else its settings when its worktree isn't listed. */
function revealBot(
  id: string,
  deps: MainRevealDeps,
  setRevealed: Dispatch<SetStateAction<number>>,
  setPendingUnfold: Dispatch<SetStateAction<string | null>>,
  setScrollTo: Dispatch<SetStateAction<string | null>>,
): void {
  const { board, deviceLanes, prefs, lists, setSelectedKey, unpick, setDeviceFilter, setQuery, clearFilters, setDrill, setRevealFind, pickProject, unfoldSessionRow } = deps;
  const bot = board?.bots?.find((b) => b.id === id);
  if (bot?.archivedAt != null) deps.setShowArchivedBots(true);
  const target = bot && botRowTarget(bot, unarchived([...(board?.lanes ?? []), ...deviceLanes]));
  if (!target) {
    if (bot) openBotDialog(bot);
    return;
  }
  setRevealed((n) => n + 1);
  setRevealFind(null);
  if (lists.current !== ALL_PROJECTS && lists.current.toLowerCase() !== target.project.toLowerCase()) pickProject(target.project);
  if (!lists.rawLanes.some((l) => l.id === target.laneId)) setDeviceFilter([]);
  setQuery('');
  setDrill(null);
  prefs.setView('sessions');
  clearFilters();
  unpick?.();
  unfoldSessionRow(target.key);
  setPendingUnfold(target.key);
  setSelectedKey(target.key);
  setScrollTo(target.key);
}
