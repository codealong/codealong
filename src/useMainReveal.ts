// Bringing any session, worktree, PR, todo, schedule, board, link, or terminal into view in the
// main window (from the floating bar, quick panel, desktop cards, or deep links), plus opening
// folded groups and scrolling the revealed row into sight.

import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react';
import { archivedSessions, type Reveal } from './api';
import { ageListingChain, ageListingPr, chainOf, prInDone, revealing, sessionItemOf, sessionItemsOf, unarchived } from './boardLists';
import type { useBoards } from './boards/useBoards';
import type { DeviceFilter } from './devices';
import { groupsOf } from './groups';
import { groupFoldsHolding, sessionGroupFoldsHolding, type useGroupPrefs } from './groupPrefs';
import type { BoardRow } from './lanes';
import { useLatest } from './latest';
import type { useMainPrefs } from './mainPrefs';
import { AGES } from './mainViews';
import type { usePins } from './pins';
import { errorText } from './report';
import { scheduleProject } from './schedules';
import type { SnoozeAsk } from './snooze';
import type { TodoItem, useTodoStore } from './todos';
import type { ArchivedEntry, Board, Lane } from './types';
import type { Drill } from './ui/MainPanel';
import { showPrTab } from './ui/PrInspector';
import { ALL_PROJECTS } from './ui/ProjectSwitcher';
import { inPrTab, type PrRowItem } from './ui/PrsView';
import { hasServerArchived } from './useArchivedSessions';
import type { useBoardLists } from './useBoardLists';
import type { useNewSession } from './useNewSession';
import type { useRevealFind } from './useRevealFind';
import type { useSchedulesView } from './useSchedulesView';
import type { useTodoView } from './useTodoView';

type Row = BoardRow | PrRowItem | TodoItem;

export function domIdOf(key: string): string {
  return `row-${key}`;
}

export function domId(r: { key: string }): string {
  return domIdOf(r.key);
}

export interface MainRevealDeps {
  board: Board | null;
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
  visible: readonly Row[];
  setDeviceFilter: Dispatch<SetStateAction<DeviceFilter>>;
  setQuery: (q: string) => void;
  clearFilters: () => void;
  setDrill: Dispatch<SetStateAction<Drill | null>>;
  setSnoozing: Dispatch<SetStateAction<SnoozeAsk | null>>;
  setRevealFind: ReturnType<typeof useRevealFind>['setRevealFind'];
  setShowArchived: (v: boolean) => void;
  setShowDonePrs: (v: boolean) => void;
  setOpenGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  setOpenPrGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  setOpenTodoGroups: Dispatch<SetStateAction<ReadonlySet<string>>>;
  pickProject: (name: string) => void;
  focusCanvasIds: (ids: string[]) => void;
  unfoldSessionRow: (key: string) => boolean;
  openNew: ReturnType<typeof useNewSession>['openNew'];
  showTerminal: (id: string, wait: boolean) => void;
  focusLane: (lane: Lane, row?: { key: string; select: () => void }, moved?: boolean) => void;
  setToast: (message: string) => void;
  takeLink: () => void;
}

export function useMainReveal(deps: MainRevealDeps) {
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
      setShowDonePrs,
      pickProject,
      focusCanvasIds,
      unfoldSessionRow,
      openNew,
      showTerminal,
      focusLane,
      takeLink,
    } = deps;
    const { views, boardsOn, age, setAge, prTab, setPrTab, setView, setCanvasMode, setHelpersShownList } = prefs;
    const { rawLanes, lanes, current } = lists;

    if (r.kind === 'link') {
      takeLink();
      return;
    }
    if (r.kind === 'new') {
      setView('sessions');
      setDrill(null);
      openNew(r.draft, selectedKey);
      return;
    }
    if (r.kind === 'terminal') {
      showTerminal(r.id, !!r.wait);
      return;
    }
    if (r.kind === 'view') {
      const to = views.find((v) => v.id === r.view);
      if (to) setView(to.id);
      return;
    }
    if (r.kind === 'snooze') {
      setSnoozing({ keys: r.keys, reviews: r.reviews });
      return;
    }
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
    if (r.kind === 'schedule') {
      setRevealed((n) => n + 1);
      setRevealFind(null);
      const x = board?.schedules?.find((s) => s.id === r.id);
      const home = x ? (scheduleProject(x, board?.lanes ?? []) ?? ALL_PROJECTS) : current;
      if (current !== ALL_PROJECTS && current !== home) pickProject(home);
      setQuery('');
      setView('schedules');
      if (schedView.scheduleListed.grouped) {
        const g = groupsOf(schedView.scheduleListed.grouped).find((x) => x.all.some((s) => s.id === r.id));
        if (g) groupPrefs.uncollapse('schedules', g.fold);
      }
      schedView.setScheduleId(r.id);
      schedView.setScheduleSession(null);
      setDrill(null);
      return;
    }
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
    const everyLane = [...(board?.lanes ?? []), ...deviceLanes];
    const laneId = r.kind === 'session' || r.kind === 'worktree' ? r.laneId : null;
    const offMachine = laneId != null && !rawLanes.some((l) => l.id === laneId) && everyLane.some((l) => l.id === laneId);
    const listed = offMachine ? unarchived(everyLane) : lanes;
    const lane = listed.find((l) => l.id === laneId);
    const session = lane?.sessions.find((s) => s.key === (r.kind === 'session' ? r.key : ''));
    const archivedHit = r.kind === 'session' && !session ? archivedByKey.get(r.key) : undefined;
    const archivedLane = archivedHit?.lane ?? (r.kind === 'session' && !session ? everyLane.find((l) => l.id === r.laneId) : undefined);
    const archived = archivedHit?.session ?? archivedLane?.sessions.find((s) => s.key === (r.kind === 'session' ? r.key : '') && s.archived);
    if (r.kind === 'session' && !session && !archived) {
      if (!hasServerArchived(board)) return;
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
      focusLane(lane, undefined, (current !== ALL_PROJECTS && current !== home) || offMachine);
    } else if (archivedLane && archived) {
      setView('sessions');
      clearFilters();
      setShowArchived(true);
      const key = `${archivedLane.id}::${archived.key}`;
      setSelectedKey(key);
      setScrollTo(key);
    } else if (lane && session) {
      setView('sessions');
      clearFilters();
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
      if (!prPins.set.has(pr.key) && !inPrTab(pr, prTab)) setPrTab(pr.mine ? 'mine' : 'others');
      const wider = ageListingPr(pr, prPins.set, AGES, age, Date.now());
      if (wider) setAge(wider);
      setSelectedKey(`pr:${pr.key}`);
      setScrollTo(`pr:${pr.key}`);
    }
  });

  const { loading, selectedKey, visible, prefs, lists, groupPrefs, setOpenGroups, setOpenPrGroups, setOpenTodoGroups, unfoldSessionRow } = deps;
  const { view, sessionGroup, sessionStarted, prGroup, todoGroup } = prefs;
  const { homes, lanes, groupedSecs, groupedPrs, groupedTodos } = lists;

  // A row selected where its group folds or collapses it away opens its group, once as selected.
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
    if (view === 'sessions') {
      const chainKeys = () => {
        const home = homes.get(selectedKey.split('::')[1] ?? '');
        return home ? chainOf(sessionItemOf(home), sessionItemsOf(lanes), sessionStarted === 'under').map((r) => r.key) : [];
      };
      openFolds('sessions', setOpenGroups, sessionGroupFoldsHolding(groupedSecs, selectedKey, chainKeys));
    } else if (view === 'prs') openFolds('prs', setOpenPrGroups, groupFoldsHolding(groupedPrs, selectedKey));
    else if (view === 'todo') openFolds('todo', setOpenTodoGroups, groupFoldsHolding(groupedTodos, selectedKey));
  }, [loading, selectedKey, revealed, visible, view, sessionGroup, sessionStarted, prGroup, todoGroup, homes, lanes, groupedSecs, groupedPrs, groupedTodos, groupPrefs, setOpenGroups, setOpenPrGroups, setOpenTodoGroups]);

  // A revealed session's section or group opens after filters and age widen to list it (`pendingUnfold`).
  useEffect(() => {
    if (!pendingUnfold) return;
    if (pendingUnfold !== selectedKey || unfoldSessionRow(pendingUnfold)) setPendingUnfold(null);
  }, [pendingUnfold, selectedKey, unfoldSessionRow]);

  useEffect(() => {
    if (!scrollTo) return;
    if (scrollTo !== selectedKey) {
      setScrollTo(null);
      return;
    }
    if (!visible.some((r) => r.key === scrollTo)) return;
    document.getElementById(domIdOf(scrollTo))?.scrollIntoView({ block: 'nearest' });
    setScrollTo(null);
  }, [scrollTo, selectedKey, visible]);

  return { reveal, setScrollTo };
}
