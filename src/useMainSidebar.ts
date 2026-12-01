// Sidebar state derived from the main window's views, boards, facets, filters, and saved views.

import type { Dispatch, SetStateAction } from 'react';
import { facetsIn, facetsOn, togglePick, type FacetId, type Facets } from './boardLists';
import type { useBoards } from './boards/useBoards';
import type { useCanvas } from './canvas/useCanvas';
import { showContextMenu } from './contextMenu';
import type { DeviceFilter } from './devices';
import type { Filter } from './lanes';
import type { useMainPrefs } from './mainPrefs';
import { AGES } from './mainViews';
import { sameView, savedViewMenu, type SavedView, type ViewState } from './savedViews';
import { ageAppliesIn, listFiltersOf, pickNamesOf, sideBoardsOf, sideFacetsOf, sideFiltersOf, sideStatusesOf, sideViewsOf, viewSuggestionOf, type FiltersOn } from './sideLists';
import type { useTodoStore } from './todos';
import type { DevicesView } from './types';
import { ALL_PROJECTS } from './ui/ProjectSwitcher';
import type { useBoardLists } from './useBoardLists';
import type { useSchedulesView } from './useSchedulesView';

export interface MainSidebarDeps {
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  boards: ReturnType<typeof useBoards>;
  canvas: ReturnType<typeof useCanvas>;
  schedView: ReturnType<typeof useSchedulesView>;
  todoStore: ReturnType<typeof useTodoStore>;
  canvasFacetOptions: ReturnType<typeof useBoardLists>['facetOptions'];
  facets: Facets;
  setFacets: Dispatch<SetStateAction<Facets>>;
  devices: DevicesView | null;
  deviceFilter: DeviceFilter;
  setDeviceFilter: Dispatch<SetStateAction<DeviceFilter>>;
  toggleDevice: (id: string) => void;
  bayFilter: readonly Filter[];
  setBayFilter: Dispatch<SetStateAction<readonly Filter[]>>;
  toggleBay: (f: Filter) => void;
  pickProject: (name: string) => void;
  savedViews: SavedView[];
  keepSaved: (next: SavedView[]) => void;
  setToast: (msg: string) => void;
}

export function useMainSidebar(d: MainSidebarDeps) {
  const {
    prefs,
    lists,
    boards,
    canvas,
    schedView,
    todoStore,
    canvasFacetOptions,
    facets,
    setFacets,
    devices,
    deviceFilter,
    setDeviceFilter,
    toggleDevice,
    bayFilter,
    setBayFilter,
    toggleBay,
    pickProject,
    savedViews,
    keepSaved,
    setToast,
  } = d;
  const { view, views, setView, lastLayout, age, setAge, setSessionGroup } = prefs;
  const { current, projects, openCardCount, shownSessionCount, openTodoCount, openPrCount, githubPrs, requestedCount, counts, labelById, facetOptions, kanbanFacetOptions } = lists;
  const shownBoard = boards.board;

  const boardShowing = view === 'kanban' || view === 'canvas';
  const layoutShown = boardShowing ? view : lastLayout;
  const boardCount = layoutShown === 'canvas' ? (canvas.doc?.items.filter((it) => it.kind === 'ref').length ?? '') : openCardCount;
  const activeSchedules = schedView.projectSchedules.filter((x) => !x.paused && x.finished == null).length;
  const sideViews = sideViewsOf(views, layoutShown, { sessions: shownSessionCount, todos: openTodoCount, schedules: activeSchedules, prs: openPrCount, prsComing: githubPrs === 'coming', requested: requestedCount });
  const sideBoards = sideBoardsOf(boards.boards, { current, labels: todoStore.labels, shown: shownBoard?.id, showing: boardShowing, count: boardCount, layoutShown });
  const sideStatuses = sideStatusesOf(counts);
  const ageApplies = ageAppliesIn(view);
  const sideFacets = sideFacetsOf(view, view === 'kanban' ? kanbanFacetOptions : view === 'canvas' ? canvasFacetOptions : facetOptions, facets);
  const facetsNow = Object.fromEntries(facetsOn(facets, view).map((id) => [id, facets[id]])) as Facets;
  const pickNames = pickNamesOf(sideFacets);
  const viewNow: ViewState = { view, project: current, device: deviceFilter, age, filter: bayFilter, facets: facetsNow };
  const savedOn = savedViews.find((v) => sameView(v, viewNow))?.id ?? null;
  const deviceName = (id: string) => (id === 'here' ? devices?.me.name || 'This device' : (devices?.devices.find((x) => x.short === id)?.name ?? null));
  const filtersOn: FiltersOn = { devices: deviceFilter, deviceName, ageApplies, age, statuses: bayFilter, sideStatuses, facets: sideFacets };
  const sideFilters = sideFiltersOf(filtersOn, pickNames);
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

  return {
    sideViews,
    sideBoards,
    sideStatuses,
    ageApplies,
    sideFacets,
    viewNow,
    savedOn,
    sideFilters,
    listFilters,
    clearListFilters,
    viewSuggestion,
    applySaved,
    savedMenu,
  };
}
