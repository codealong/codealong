// Sidebar state derived from the main window's views, boards, facets, filters, and saved views,
// and what narrows the view showing as its View menu has it (ViewFilters.tsx) and its chips say it.

import { useMemo, type Dispatch, type SetStateAction } from 'react';
import { facetsIn, facetsOn, togglePick, type FacetId, type Facets } from './boardLists';
import type { useBoards } from './boards/useBoards';
import type { useCanvas } from './canvas/useCanvas';
import { showContextMenu } from './contextMenu';
import type { DeviceFilter } from './devices';
import type { Filter } from './lanes';
import type { useMainPrefs } from './mainPrefs';
import { AGES, type Age } from './mainViews';
import { newSavedId, sameView, savedViewMenu, type SavedView, type ViewState } from './savedViews';
import { ageAppliesIn, listFiltersOf, pickNamesOf, sideBoardsOf, sideFacetsOf, sideStatusesOf, sideViewsOf, viewSuggestionOf, type FiltersOn } from './sideLists';
import type { useTodoStore } from './todos';
import { windowRows } from './quick';
import type { Board, DevicesView } from './types';
import { ALL_PROJECTS } from './ui/ProjectSwitcher';
import type { useBoardLists } from './useBoardLists';
import type { useSchedulesView } from './useSchedulesView';
import type { ViewFiltersProps } from './ui/ViewFilters';

const NO_PICKS: readonly string[] = [];

export interface MainSidebarDeps {
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  boards: ReturnType<typeof useBoards>;
  canvas: ReturnType<typeof useCanvas>;
  schedView: ReturnType<typeof useSchedulesView>;
  /** What waits on you, as Queue lists it (useWaitingBoard.ts). */
  waitingBoard: Board | null;
  todoStore: ReturnType<typeof useTodoStore>;
  canvasFacetOptions: ReturnType<typeof useBoardLists>['facetOptions'];
  setCanvasFit: Dispatch<SetStateAction<number>>;
  facets: Facets;
  setFacets: Dispatch<SetStateAction<Facets>>;
  devices: DevicesView | null;
  deviceFilter: DeviceFilter;
  setDeviceFilter: Dispatch<SetStateAction<DeviceFilter>>;
  bayFilter: readonly Filter[];
  setBayFilter: Dispatch<SetStateAction<readonly Filter[]>>;
  pickProject: (name: string) => void;
  savedViews: SavedView[];
  keepSaved: (next: SavedView[]) => void;
  setToast: (msg: string) => void;
  now: number;
  loading: boolean;
}

export function useMainSidebar(d: MainSidebarDeps) {
  const {
    prefs,
    lists,
    boards,
    canvas,
    schedView,
    waitingBoard,
    todoStore,
    canvasFacetOptions,
    setCanvasFit,
    facets,
    setFacets,
    devices,
    deviceFilter,
    setDeviceFilter,
    bayFilter,
    setBayFilter,
    pickProject,
    savedViews,
    keepSaved,
    setToast,
    now,
    loading,
  } = d;
  const { view, views, setView, lastLayout, age, setAge, setSessionGroup } = prefs;
  const { current, projects, openCardCount, shownSessionCount, openTodoCount, openPrCount, githubPrs, requestedCount, counts, labelById, facetOptions, kanbanFacetOptions } = lists;
  const shownBoard = boards.board;
  const queueOn = views.some((v) => v.id === 'queue');
  const waiting = useMemo(() => (queueOn && waitingBoard ? windowRows(waitingBoard, current).length : 0), [queueOn, waitingBoard, current]);

  const toggleBay = (f: Filter) => {
    setBayFilter((fs) => (fs.includes(f) ? fs.filter((x) => x !== f) : [...fs, f]));
    if (view === 'canvas' && !bayFilter.includes(f)) setCanvasFit((n) => n + 1);
  };
  const toggleFacet = (id: FacetId, pick: string) => {
    const adding = !(facets[id] ?? NO_PICKS).includes(pick);
    setFacets((f) => togglePick(f, id, pick));
    if (view === 'canvas' && adding) setCanvasFit((n) => n + 1);
  };
  const toggleDevice = (id: string) => setDeviceFilter((d) => (d.includes(id) ? d.filter((x) => x !== id) : [...d, id]));

  // The sidebar: the views with their counts, the statuses to narrow them to, and what narrows
  // the view now, for the collapsed rail's badge.
  // What the board shown holds, in the layout the Board view shows it in, or would: its open cards
  // in Kanban, its cards on the canvas.
  const boardShowing = view === 'kanban' || view === 'canvas';
  const layoutShown = boardShowing ? view : lastLayout;
  const boardCount = layoutShown === 'canvas' ? (canvas.doc?.items.filter((it) => it.kind === 'ref').length ?? '') : openCardCount;
  const sideViews = sideViewsOf(views, layoutShown, { sessions: shownSessionCount, todos: openTodoCount, schedules: schedView.activeCount, prs: openPrCount, prsComing: githubPrs === 'coming', requested: requestedCount, waiting });
  // The project's boards go under the Board view (under All projects, every project's, each
  // saying its project). The one it shows has the view's keys beside it, which go back to it, and
  // its count while it shows.
  const sideBoards = sideBoardsOf(boards.boards, { current, labels: todoStore.labels, shown: shownBoard?.id, showing: boardShowing, count: boardCount, layoutShown });
  const sideStatuses = sideStatusesOf(counts);
  const ageApplies = ageAppliesIn(view);
  // The facets the view offers, and the picks among them that narrow it now, by their names.
  // The Kanban's and canvas's labels count their sessions too (boardLists.ts `todoLabelOptions`).
  const sideFacets = sideFacetsOf(view, view === 'kanban' ? kanbanFacetOptions : view === 'canvas' ? canvasFacetOptions : facetOptions, facets);
  const facetsNow = Object.fromEntries(facetsOn(facets, view).map((id) => [id, facets[id]])) as Facets;
  const pickNames = pickNamesOf(sideFacets);
  const viewNow: ViewState = { view, project: current, device: deviceFilter, age, filter: bayFilter, facets: facetsNow };
  const savedOn = savedViews.find((v) => sameView(v, viewNow))?.id ?? null;
  const deviceName = (id: string) => (id === 'here' ? devices?.me.name || 'This device' : (devices?.devices.find((x) => x.short === id)?.name ?? null));
  // What narrows the view now (sideLists.ts), as chips on the list's strip (ListBar.tsx
  // `FilterChips`) beside the View menu that holds them, each with the way to take it off.
  const filtersOn: FiltersOn = { devices: deviceFilter, deviceName, ageApplies, age, statuses: bayFilter, sideStatuses, facets: sideFacets };
  const listFilters = listFiltersOf(filtersOn, {
    device: toggleDevice,
    age: () => setAge('all'),
    status: toggleBay,
    facet: (facet: FacetId, pick: string) => setFacets((f) => togglePick(f, facet, pick)),
  });
  const clearListFilters = () => {
    setDeviceFilter([]);
    if (ageApplies) setAge('all');
    setBayFilter([]);
    setFacets((f) => ({ ...f, ...Object.fromEntries(facetsIn(view).map((id) => [id, []])) }));
  };
  const viewSuggestion = viewSuggestionOf(view, current, filtersOn, pickNames);
  const applySaved = (v: SavedView) => {
    // Checks project, view, device, age, and `facets.labels` against what exists now (a project,
    // device, or label may be gone); `v.filter` and other facets (repos, authors) are restored as saved.
    if (v.project !== current && (v.project === ALL_PROJECTS || projects.some((p) => p.name === v.project))) pickProject(v.project);
    const known = views.find((x) => x.id === v.view);
    if (known) setView(known.id);
    else if (v.view === 'worktrees') {
      setView('sessions');
      setSessionGroup('worktree');
    }
    setDeviceFilter(v.device.filter((id) => id === 'here' || devices?.devices.some((x) => x.short === id)));
    const a = AGES.find((x) => x.id === v.age);
    if (a) setAge(a.id);
    setBayFilter(v.filter);
    setFacets({ ...v.facets, labels: v.facets?.labels?.filter((id) => labelById.has(id)) });
  };
  const savedMenu = (v: SavedView) => void showContextMenu(savedViewMenu(v, { views: savedViews, now: viewNow, saved: savedOn !== null, keep: keepSaved })).catch((e: unknown) => setToast(String(e)));
  // The View menu's filters (ViewFilters.tsx), which the sidebar had: devices, how recent,
  // statuses, the view's facets and the views saved.
  const viewFilters: ViewFiltersProps = {
    now,
    devices,
    deviceFilter,
    onDevice: toggleDevice,
    onClearDevices: () => setDeviceFilter([]),
    deviceNeeds: lists.deviceNeeds,
    deviceWorking: lists.deviceWorking,
    ages: AGES,
    age,
    ageApplies,
    onAge: (id) => setAge(id as Age),
    statuses: sideStatuses,
    filter: bayFilter,
    onFilter: toggleBay,
    onClearFilters: () => setBayFilter([]),
    facets: sideFacets,
    onFacet: toggleFacet,
    onClearFacet: (id) => setFacets((f) => ({ ...f, [id]: [] })),
    saved: savedViews,
    savedOn,
    onApplySaved: applySaved,
    onSavedMenu: savedMenu,
    suggestion: viewSuggestion,
    onSave: (name) => keepSaved([...savedViews, { id: newSavedId(), name, ...viewNow }]),
    loading,
  };

  return {
    sideViews,
    /** The view showing, by name. */
    viewLabel: sideViews.find((v) => v.id === (boardShowing ? 'board' : view))?.label ?? 'Back',
    sideBoards,
    sideStatuses,
    ageApplies,
    sideFacets,
    viewNow,
    savedOn,
    listFilters,
    viewFilters,
    clearListFilters,
    viewSuggestion,
    applySaved,
    savedMenu,
    toggleBay,
    toggleFacet,
    toggleDevice,
  };
}
