// Canvas and Board view state for the main window: board entities, canvas document sync, focus
// requests, selection control, filter matching, and layout switching.

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { canvasLabelOptions, cardMatches } from './boardKanban';
import type { Facets, Said } from './boardLists';
import { holdsOf, newBoardId } from './boards/model';
import type { useBoards } from './boards/useBoards';
import { entitiesOf, homeLane, refId, type OnBoard, type RefItem, type RefKind } from './canvas/model';
import type { SelectionBatch, SelectionControl } from './canvas/selection';
import { useCanvas } from './canvas/useCanvas';
import type { Filter } from './lanes';
import type { useMainPrefs } from './mainPrefs';
import { errorText } from './report';
import type { useTodoStore } from './todos';
import type { Board } from './types';
import type { BoardBarLayout } from './ui/BoardBar';
import { ALL_PROJECTS } from './ui/ProjectSwitcher';
import type { useBoardLists } from './useBoardLists';

const NO_PICKS: readonly string[] = [];

export interface MainCanvasDeps {
  board: Board | null;
  loading: boolean;
  now: number;
  prefs: ReturnType<typeof useMainPrefs>;
  lists: ReturnType<typeof useBoardLists>;
  boards: ReturnType<typeof useBoards>;
  todoStore: ReturnType<typeof useTodoStore>;
  query: string;
  said: Said;
  bayFilter: readonly Filter[];
  since: string;
  facets: Facets;
  setToast: (msg: string) => void;
}

export function useMainCanvas(d: MainCanvasDeps) {
  const { board, loading, now, prefs, lists, boards, todoStore, query, said, bayFilter, since, facets, setToast } = d;
  const { view, setView, boardsOn, canvasMode, setCanvasMode } = prefs;
  const { current, boardLanes, boardArchived, member, canvasShows, todoItems, prRowOf, subjects, facetOptions } = lists;
  const shownBoard = boards.board;
  const boardProject = shownBoard?.project ?? current;

  const entities = useMemo(
    () => entitiesOf(board, boardLanes, todoStore.todos, (p) => boardProject === ALL_PROJECTS || p === boardProject, boardArchived),
    [board, boardLanes, todoStore.todos, boardProject, boardArchived],
  );
  const holds = useMemo<OnBoard>(() => (shownBoard ? holdsOf(shownBoard, member, canvasShows) : { shows: canvasShows, has: member, removed: new Set() }), [member, shownBoard, canvasShows]);
  const canvas = useCanvas(shownBoard?.id ?? null, view === 'canvas', !loading && boardsOn, entities, now, holds);
  const applyBoard = useCallback((op: Parameters<typeof boards.apply>[0]) => boards.apply(op).catch((e: unknown) => setToast(errorText(e))), [boards, setToast]);

  const focusSeq = useRef(0);
  const [focus, setFocus] = useState<{ ids: string[]; n: number } | null>(null);
  const focusIds = useCallback((ids: string[]) => setFocus({ ids, n: ++focusSeq.current }), []);
  const consumeFocus = useCallback((n: number) => setFocus((cur) => (cur?.n === n ? null : cur)), []);
  useEffect(() => {
    if (view !== 'canvas') setFocus(null);
  }, [view]);

  const keys = useRef<(e: KeyboardEvent) => boolean>(() => false);
  const shown = view === 'canvas' && !!board && !loading && !!shownBoard && (canvasMode === 'working-set' || !!canvas.doc);
  useEffect(() => {
    if (!shown) keys.current = () => false;
  }, [shown]);

  const [selection, setSelection] = useState<SelectionBatch>(null);
  const sel = selection?.kind === 'one' ? selection.item : null;
  const selCtrl = useRef<SelectionControl | null>(null);
  const [fit, setFit] = useState(0);
  const lane = view === 'canvas' && sel ? homeLane(entities, sel.ref, sel.key) : null;

  const showOnCanvas = (ref: RefKind, key: string) => {
    const id = canvas.place(ref, key);
    setView('canvas');
    focusIds([id]);
  };

  const barLayout: BoardBarLayout = view === 'kanban' ? 'kanban' : canvasMode === 'working-set' ? 'map' : 'canvas';
  const pickBoardLayout = (next: BoardBarLayout) => {
    if (next === 'kanban') setView('kanban');
    else {
      setCanvasMode(next === 'map' ? 'working-set' : 'board');
      setView('canvas');
    }
  };
  const startWorkingSetBoard = () => {
    const id = newBoardId();
    void applyBoard({ op: 'create', board: { id, name: 'Working set', project: current, rule: {}, added: [], removed: [], columns: null } });
    boards.pick(id);
    setCanvasMode('working-set');
    setView('canvas');
  };

  const matchesBase = useCallback(
    (it: Pick<RefItem, 'ref' | 'key'>) => cardMatches(it, entities, todoItems, prRowOf, query, said, bayFilter, since),
    [entities, todoItems, query, said, bayFilter, since, prRowOf],
  );
  const matches = useCallback(
    (it: RefItem) => cardMatches(it, entities, todoItems, prRowOf, query, said, bayFilter, since, facets.labels ?? NO_PICKS, subjects, todoStore.labels),
    [entities, todoItems, query, said, bayFilter, since, prRowOf, facets.labels, subjects, todoStore.labels],
  );
  const canvasFacetOptions = useMemo(() => {
    const cards = (canvas.doc?.items ?? []).filter((it): it is RefItem => it.kind === 'ref');
    return { ...facetOptions, labels: canvasLabelOptions(cards, todoStore.labels, facets, subjects, matchesBase) };
  }, [canvas.doc?.items, facetOptions, todoStore.labels, facets, subjects, matchesBase]);

  const hasSpatial = (ref: RefKind, key: string) =>
    view === 'canvas' && (canvasMode === 'working-set' ? !!selCtrl.current?.has(refId(ref, key)) : canvas.has(ref, key));

  return {
    boardProject,
    entities,
    holds,
    canvas,
    applyBoard,
    focus,
    setFocus,
    focusIds,
    consumeFocus,
    keys,
    shown,
    selection,
    setSelection,
    sel,
    selCtrl,
    fit,
    setFit,
    lane,
    showOnCanvas,
    barLayout,
    pickBoardLayout,
    startWorkingSetBoard,
    matches,
    canvasFacetOptions,
    hasSpatial,
  };
}
