// Dynamic Working Set mode for Canvas: a self-curating spatial map of live sessions,
// schedule hubs and auto-clustered workstreams with damped force layout, drag-to-group/detach,
// one-key shelving, action spotlight and Tab-to-next-action navigation.

import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type MutableRefObject,
  type PointerEvent as ReactPointerEvent,
} from 'react';
import type { BoardDoc } from '../boards/model';
import { showContextMenu, type MenuSpec } from '../contextMenu';
import { arrowhead, connector, pathOf } from '../lineage';
import { chordMod, keysIn, pinch, zoomWheel } from '../platform';
import { useStored } from '../stored';
import type { Label, Pr, PrItem, ScheduleItem, Todo } from '../types';
import type { Camera, CanvasDoc, Entities, OnBoard, Rect, RefItem } from '../canvas/model';
import {
  finishSelectionClick,
  isAdditiveSelect,
  marqueeHitIds,
  marqueeRect,
  pressSelection,
  resolveSelectionBatch,
  selectionBatchKey,
  type SelectionBatch,
  type SelectionControl,
  type SelectionMultiBatch,
} from '../canvas/selection';
import {
  buildWorkingSet,
  detachNode,
  emptyPrefs,
  groupManyNodes,
  groupNodes,
  pinClusterMoved,
  pinNodeAt,
  relaxLayout,
  renameCluster,
  shelveNodes,
  type NodeBox,
  type WorkingCluster,
  type WorkingEdge,
  type WorkingNode,
  type WorkingSetPrefs,
} from '../canvas/workingSet';
import { edgeLabelPos } from '../canvas/workingSetLayout';
import { CardFace } from './card/CardFace';
import { cx, Icon } from './primitives';
import { WorkingSetClusterPanel } from './WorkingSetClusterPanel';
import { EMPTY_MAP, mapToPrefs, nodeMenuSpec, PREFS_BY_PROJECT, prefsToMap, pullInMenuSpec } from './workingSetMenus';

const MIN_ZOOM = 0.25;
const MAX_ZOOM = 2.2;
const clampZoom = (z: number) => Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, z));

type DragState =
  | { kind: 'pan'; sx: number; sy: number; cam: Camera }
  | { kind: 'marquee'; sx: number; sy: number; add: Set<string> }
  | { kind: 'node'; id: string; ids: string[]; sx: number; sy: number; ox: number; oy: number; clusterId: string | null; moved: boolean; onClickNoDrag: 'toggle' | 'collapse' | null }
  | { kind: 'cluster'; id: string; sx: number; sy: number; nodeIds: string[]; moved: boolean };

export interface WorkingSetCanvasProps {
  /** When backed by a Board, membership comes from the board and Map overrides persist in `doc.map`. */
  board?: BoardDoc | null;
  doc?: CanvasDoc | null;
  update?: (fn: (doc: CanvasDoc) => CanvasDoc) => void;
  holds?: OnBoard;
  onTakeOff?: (cards: string[]) => void;
  onPutOn?: (cards: string[]) => void;
  onSettings?: () => void;
  entities: Entities;
  schedules: ScheduleItem[];
  prs: PrItem[];
  todos: Todo[];
  labels: Map<string, Label>;
  now: number;
  project: string;
  query: string;
  filtering?: boolean;
  matches?: (it: RefItem) => boolean;
  onSelect: (batch: SelectionBatch) => void;
  selectionControl?: MutableRefObject<SelectionControl | null>;
  focus?: { ids: string[]; n: number } | null;
  onFocused?: (n: number) => void;
  onOpen: (it: RefItem) => void;
  onShowPr?: (pr: Pr) => void;
  onShowSchedule?: (id: string) => void;
  menuFor: (it: RefItem) => MenuSpec;
  multiMenuFor?: (batch: SelectionMultiBatch) => MenuSpec;
  onToast: (message: string) => void;
  onUndo: (message: string, undo: () => void, icon?: string) => void;
  keys: MutableRefObject<(e: KeyboardEvent) => boolean>;
}

function edgeStrokeClass(e: WorkingEdge, active: boolean): string {
  return cx('ca-ws-edge', `is-${e.kind}`, e.crossCluster && 'is-cross', active && 'is-active');
}

function hitsBox(pt: { x: number; y: number }, b: NodeBox, pad = 0): boolean {
  return pt.x >= b.x - pad && pt.x <= b.x + b.w + pad && pt.y >= b.y - pad && pt.y <= b.y + b.h + pad;
}

export function WorkingSetCanvas({
  board = null,
  doc = null,
  update,
  holds,
  onTakeOff,
  onPutOn,
  onSettings,
  entities,
  schedules,
  prs,
  todos,
  labels,
  now,
  project,
  query,
  filtering = false,
  matches,
  onSelect,
  selectionControl,
  focus = null,
  onFocused,
  onOpen,
  onShowPr,
  onShowSchedule,
  menuFor,
  multiMenuFor,
  onToast,
  onUndo,
  keys,
}: WorkingSetCanvasProps) {
  const [localPrefs, setLocalPrefs] = useStored<Record<string, WorkingSetPrefs>>('ca-ws-prefs', PREFS_BY_PROJECT, EMPTY_MAP);
  const boardBacked = !!(board && update);
  const prefs = useMemo(
    () => (boardBacked ? mapToPrefs(doc?.map) : (localPrefs[project] ?? emptyPrefs())),
    [boardBacked, doc?.map, localPrefs, project],
  );

  const updatePrefs = useCallback(
    (fn: (cur: WorkingSetPrefs) => WorkingSetPrefs) => {
      if (boardBacked && update) {
        update((d) => {
          const cur = mapToPrefs(d.map);
          const next = fn(cur);
          if (next === cur) return d;
          const map = prefsToMap(next);
          const copy: CanvasDoc = { ...d };
          if (map) copy.map = map;
          else delete copy.map;
          return copy;
        });
        return;
      }
      setLocalPrefs((prev) => {
        const cur = prev[project] ?? emptyPrefs();
        const next = fn(cur);
        return next === cur ? prev : { ...prev, [project]: next };
      });
    },
    [boardBacked, update, project, setLocalPrefs],
  );

  const boardScope = useMemo(
    () => (board && holds ? { board, member: holds.has, shows: holds.shows } : undefined),
    [board, holds],
  );

  const graph = useMemo(
    () => buildWorkingSet({ entities, schedules, prs, todos, labels, now, prefs, boardScope }),
    [entities, schedules, prs, todos, labels, now, prefs, boardScope],
  );

  const [selection, setSelection] = useState<Set<string>>(() => new Set());
  const [selectedClusterId, setSelectedClusterId] = useState<string | null>(null);
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [marquee, setMarquee] = useState<Rect | null>(null);
  const [actionOnly, setActionOnly] = useState(false);
  const [editingCluster, setEditingCluster] = useState<string | null>(null);
  const [spaceHeld, setSpaceHeld] = useState(false);
  const [dragDelta, setDragDelta] = useState<{ ids: Set<string>; dx: number; dy: number } | null>(null);
  const [dropTarget, setDropTarget] = useState<{ kind: 'node' | 'cluster'; id: string } | null>(null);
  const [actionIdx, setActionIdx] = useState(0);

  const rootRef = useRef<HTMLDivElement>(null);
  const worldRef = useRef<HTMLDivElement>(null);
  const zoomLabelRef = useRef<HTMLButtonElement>(null);
  const cam = useRef<Camera>({ x: 0, y: 0, zoom: 1 });
  const drag = useRef<DragState | null>(null);
  const fittedProject = useRef<string | null>(null);

  const nodeById = useMemo(() => new Map(graph.nodes.map((n) => [n.id, n])), [graph.nodes]);
  const clusterById = useMemo(() => new Map(graph.clusters.map((c) => [c.id, c])), [graph.clusters]);
  const clusterOfNode = useMemo(() => {
    const m = new Map<string, WorkingCluster>();
    for (const c of graph.clusters) for (const id of c.nodeIds) m.set(id, c);
    return m;
  }, [graph.clusters]);

  // Live boxes adjusted by any active drag delta so edges follow dragged cards smoothly.
  const liveBoxes = useMemo(() => {
    if (!dragDelta) return graph.boxes;
    const out = new Map(graph.boxes);
    for (const id of dragDelta.ids) {
      const b = out.get(id);
      if (b) out.set(id, { ...b, x: b.x + dragDelta.dx, y: b.y + dragDelta.dy });
    }
    return out;
  }, [graph.boxes, dragDelta]);

  const applyCamera = useCallback(() => {
    const c = cam.current;
    if (worldRef.current) {
      worldRef.current.style.transform = `translate(${c.x}px, ${c.y}px) scale(${c.zoom})`;
      worldRef.current.style.setProperty('--z', String(c.zoom));
      worldRef.current.style.setProperty('--label-scale', Math.min(2.2, Math.max(1, 1 / c.zoom)).toFixed(3));
    }
    if (zoomLabelRef.current) zoomLabelRef.current.textContent = `${Math.round(c.zoom * 100)}%`;
  }, []);

  const fitBounds = useCallback(
    (rects: NodeBox[], maxZ = 1.05) => {
      const el = rootRef.current;
      if (!el || rects.length === 0) return;
      const vw = el.clientWidth;
      const vh = el.clientHeight;
      if (vw <= 0 || vh <= 0) return;
      let minX = Infinity;
      let minY = Infinity;
      let maxX = -Infinity;
      let maxY = -Infinity;
      for (const r of rects) {
        minX = Math.min(minX, r.x);
        minY = Math.min(minY, r.y);
        maxX = Math.max(maxX, r.x + r.w);
        maxY = Math.max(maxY, r.y + r.h);
      }
      const padTop = 76;
      const padSide = 48;
      const padBottom = 78;
      const availW = Math.max(200, vw - padSide * 2);
      const availH = Math.max(180, vh - padTop - padBottom);
      const bw = Math.max(1, maxX - minX);
      const bh = Math.max(1, maxY - minY);
      const z = clampZoom(Math.min(maxZ, availW / bw, availH / bh));
      const cx = (minX + maxX) / 2;
      const cy = (minY + maxY) / 2;
      cam.current = { x: vw / 2 - cx * z, y: padTop + availH / 2 - cy * z, zoom: z };
      applyCamera();
    },
    [applyCamera],
  );

  const fitAll = useCallback(() => {
    const rects: NodeBox[] = [
      ...graph.clusters.map((c) => ({ x: c.x, y: c.y, w: c.w, h: c.h })),
      ...[...graph.boxes.values()],
    ];
    fitBounds(rects, 1.0);
  }, [graph.clusters, graph.boxes, fitBounds]);

  const fitSelection = useCallback(() => {
    const rects: NodeBox[] = [...selection].flatMap((id) => {
      const b = graph.boxes.get(id);
      return b ? [b] : [];
    });
    if (rects.length > 0) fitBounds(rects, 1.15);
  }, [selection, graph.boxes, fitBounds]);

  const zoomAt = useCallback(
    (sx: number, sy: number, nextZ: number) => {
      const c = cam.current;
      const z = clampZoom(nextZ);
      const wx = (sx - c.x) / c.zoom;
      const wy = (sy - c.y) / c.zoom;
      cam.current = { x: sx - wx * z, y: sy - wy * z, zoom: z };
      applyCamera();
    },
    [applyCamera],
  );

  const zoomBy = useCallback(
    (factor: number) => {
      const el = rootRef.current;
      zoomAt((el?.clientWidth ?? 0) / 2, (el?.clientHeight ?? 0) / 2, cam.current.zoom * factor);
    },
    [zoomAt],
  );

  const centerOn = useCallback(
    (id: string) => {
      const b = graph.boxes.get(id);
      const el = rootRef.current;
      if (!b || !el) return;
      const z = Math.max(0.85, Math.min(1.05, cam.current.zoom));
      cam.current = { x: el.clientWidth / 2 - (b.x + b.w / 2) * z, y: el.clientHeight / 2 - (b.y + b.h / 2) * z, zoom: z };
      applyCamera();
    },
    [graph.boxes, applyCamera],
  );

  // Auto-fit once per project/board load (and whenever the layout goes from empty to populated).
  const fitKey = `${project}:${board?.id ?? ''}`;
  useLayoutEffect(() => {
    if (graph.nodes.length === 0) return;
    if (fittedProject.current === fitKey) return;
    fittedProject.current = fitKey;
    fitAll();
  }, [fitKey, graph.nodes.length, fitAll]);

  const refOf = useCallback(
    (id: string): RefItem | null => {
      const node = nodeById.get(id);
      return node?.kind === 'session' ? { kind: 'ref', ref: 'session', key: node.key, x: 0, y: 0, title: node.session.title } : null;
    },
    [nodeById],
  );
  const scheduleOf = useCallback(
    (id: string): string | null => {
      const node = nodeById.get(id);
      return node?.kind === 'schedule' ? node.schedule.id : null;
    },
    [nodeById],
  );

  // Keep MainPanel synchronized with the selected card, schedule hub, or multi-selection batch.
  const skipEmptySelect = useRef(false);
  const lastFocusN = useRef<number | null>(null);
  const focusPending = !!focus?.ids.length && focus.n !== lastFocusN.current;
  const selectionBatch = useMemo(() => resolveSelectionBatch(selection, refOf, scheduleOf), [selection, refOf, scheduleOf]);
  const batchKey = selectionBatchKey(selectionBatch);
  useEffect(() => {
    if (!selectionBatch && (skipEmptySelect.current || focusPending)) {
      skipEmptySelect.current = false;
      return;
    }
    skipEmptySelect.current = false;
    onSelect(selectionBatch);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- batchKey changes only when selected ids change
  }, [batchKey, onSelect]);

  useEffect(() => () => onSelect(null), [onSelect]);

  // Clear selection when switching boards; only call onSelect(null) directly when batchKey is
  // already empty (e.g. after clear(true)) and no simultaneous focus request is selecting a card.
  const lastBoardId = useRef(board?.id);
  useEffect(() => {
    if (lastBoardId.current === board?.id) return;
    lastBoardId.current = board?.id;
    setSelection(new Set());
    setSelectedClusterId(null);
    if (!batchKey && !focusPending) onSelect(null);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- only react to board switches; batchKey/focusPending are read for the transition
  }, [board?.id, onSelect]);

  // Honor explicit focus requests (history navigation, schedule run clicks, Show on board).
  useEffect(() => {
    if (!focus || focus.ids.length === 0) return;
    lastFocusN.current = focus.n;
    onFocused?.(focus.n);
    const present = focus.ids.filter((id) => nodeById.has(id));
    if (present.length === 0) return;
    setSelectedClusterId(null);
    setSelection(new Set(present));
    if (present.length === 1) centerOn(present[0]);
    else fitBounds(present.flatMap((id) => { const b = graph.boxes.get(id); return b ? [b] : []; }), 1.15);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- n counts explicit focus asks
  }, [focus?.n]);

  if (selectionControl) {
    selectionControl.current = {
      has: (id) => nodeById.has(id),
      selectOnly: (id) => {
        setSelectedClusterId(null);
        setSelection(new Set([id]));
        centerOn(id);
      },
      deselect: (id) =>
        setSelection((cur) => {
          const next = new Set(cur);
          next.delete(id);
          return next;
        }),
      clear: (silent) => {
        if (silent && batchKey) skipEmptySelect.current = true;
        setSelection(new Set());
      },
    };
  }

  // Drop stale ids if nodes leave the working set.
  useEffect(() => {
    setSelection((cur) => {
      let stale = false;
      for (const id of cur) if (!nodeById.has(id)) { stale = true; break; }
      if (!stale) return cur;
      const next = new Set<string>();
      for (const id of cur) if (nodeById.has(id)) next.add(id);
      return next;
    });
    if (selectedClusterId && !clusterById.has(selectedClusterId)) setSelectedClusterId(null);
  }, [selectedClusterId, nodeById, clusterById]);

  // Wheel pan & pinch zoom (matching CanvasView).
  useEffect(() => {
    const el = rootRef.current;
    if (!el) return;
    const onWheel = (e: WheelEvent) => {
      if ((e.target as HTMLElement).closest('.ca-ws-panel')) return;
      e.preventDefault();
      const line = e.deltaMode === 1 ? 16 : 1;
      if (zoomWheel(e)) {
        const rect = el.getBoundingClientRect();
        const z = cam.current.zoom * Math.exp(-e.deltaY * line * (pinch(e) ? 0.01 : 0.0025));
        zoomAt(e.clientX - rect.left, e.clientY - rect.top, z);
        return;
      }
      cam.current = { ...cam.current, x: cam.current.x - e.deltaX * line, y: cam.current.y - e.deltaY * line };
      applyCamera();
    };
    el.addEventListener('wheel', onWheel, { passive: false });
    return () => el.removeEventListener('wheel', onWheel);
  }, [zoomAt, applyCamera]);

  const toWorld = useCallback((clientX: number, clientY: number) => {
    const rect = rootRef.current?.getBoundingClientRect();
    const sx = clientX - (rect?.left ?? 0);
    const sy = clientY - (rect?.top ?? 0);
    const c = cam.current;
    return { x: (sx - c.x) / c.zoom, y: (sy - c.y) / c.zoom };
  }, []);

  const handleShelveMany = useCallback(
    (ids: string[]) => {
      const unique = [...new Set(ids)];
      if (unique.length === 0) return;
      const drop = new Set(unique);
      setSelection((cur) => {
        const next = new Set(cur);
        for (const id of drop) next.delete(id);
        return next;
      });
      const boardSessions = board && onTakeOff && onPutOn ? unique.filter((id) => id.startsWith('session:')) : [];
      const prefIds = board && onTakeOff && onPutOn ? unique.filter((id) => !id.startsWith('session:')) : unique;
      const before = prefs;
      if (boardSessions.length > 0) onTakeOff?.(boardSessions);
      if (prefIds.length > 0) updatePrefs((p) => shelveNodes(p, prefIds));
      const one = unique.length === 1 ? nodeById.get(unique[0]) : undefined;
      const label = one ? (one.kind === 'session' ? one.session.title : one.schedule.name) : `${unique.length} items`;
      const where = board ? board.name : 'working set';
      onUndo(
        unique.length === 1 ? `Shelved “${label}” from ${where}` : `Shelved ${label} from ${where}`,
        () => {
          if (boardSessions.length > 0) onPutOn?.(boardSessions);
          if (prefIds.length > 0) updatePrefs(() => before);
        },
        'archive',
      );
    },
    [nodeById, board, onTakeOff, onPutOn, prefs, updatePrefs, onUndo],
  );

  const handleShelve = useCallback((id: string) => handleShelveMany([id]), [handleShelveMany]);

  const hopNextAction = useCallback(() => {
    if (graph.actionOrder.length === 0) return;
    const only = selection.size === 1 ? [...selection][0] : null;
    const curPos = only ? graph.actionOrder.indexOf(only) : -1;
    const nextIdx = curPos >= 0 ? (curPos + 1) % graph.actionOrder.length : actionIdx % graph.actionOrder.length;
    const targetId = graph.actionOrder[nextIdx];
    setActionIdx(nextIdx + 1);
    setSelectedClusterId(null);
    setSelection(new Set([targetId]));
    centerOn(targetId);
  }, [graph.actionOrder, selection, actionIdx, centerOn]);

  // Keyboard shortcuts while Working Set mode is active (shared with CanvasView).
  keys.current = (e: KeyboardEvent) => {
    if (editingCluster) return false;
    const key = e.key.toLowerCase();
    const mod = chordMod(e);
    if (e.key === ' ') {
      e.preventDefault();
      if (!e.repeat) setSpaceHeld(true);
      return true;
    }
    if (e.key === 'Tab' && !mod && !e.altKey) {
      e.preventDefault();
      hopNextAction();
      return true;
    }
    if (e.key === 'Escape') {
      setSelection(new Set());
      setSelectedClusterId(null);
      onSelect(null);
      return true;
    }
    if (e.shiftKey && !mod && (e.code === 'Digit1' || e.code === 'Digit2' || e.code === 'Digit0')) {
      e.preventDefault();
      if (e.code === 'Digit1') fitAll();
      else if (e.code === 'Digit2') fitSelection();
      else zoomAt((rootRef.current?.clientWidth ?? 0) / 2, (rootRef.current?.clientHeight ?? 0) / 2, 1);
      return true;
    }
    if (mod && key === '0') {
      e.preventDefault();
      zoomAt((rootRef.current?.clientWidth ?? 0) / 2, (rootRef.current?.clientHeight ?? 0) / 2, 1);
      return true;
    }
    if ((mod && (key === '=' || key === '+')) || (!mod && (e.key === '=' || e.key === '+'))) {
      e.preventDefault();
      zoomBy(1.2);
      return true;
    }
    if ((mod && key === '-') || (!mod && e.key === '-')) {
      e.preventDefault();
      zoomBy(0.83);
      return true;
    }
    if (mod && key === 'a') {
      e.preventDefault();
      setSelectedClusterId(null);
      setSelection(new Set(graph.nodes.map((n) => n.id)));
      return true;
    }
    if (mod || e.altKey) return false;
    if (key === 'a') {
      setActionOnly((on) => !on);
      return true;
    }
    if ((e.key === 'Backspace' || e.key === 'Delete') && selection.size > 0) {
      e.preventDefault();
      handleShelveMany([...selection]);
      return true;
    }
    if (e.key === 'Enter' && selection.size === 1) {
      const node = nodeById.get([...selection][0]);
      if (node?.kind === 'session') {
        e.preventDefault();
        onOpen({ kind: 'ref', ref: 'session', key: node.key, x: 0, y: 0, title: node.session.title });
        return true;
      }
    }
    if (e.key.startsWith('Arrow')) {
      e.preventDefault();
      const step = e.shiftKey ? 10 : 1;
      const dx = e.key === 'ArrowLeft' ? -step : e.key === 'ArrowRight' ? step : 0;
      const dy = e.key === 'ArrowUp' ? -step : e.key === 'ArrowDown' ? step : 0;
      if (selection.size === 0) {
        cam.current = { ...cam.current, x: cam.current.x - dx * 20, y: cam.current.y - dy * 20 };
        applyCamera();
        return true;
      }
      updatePrefs((p) => pinClusterMoved(p, [...selection], graph.boxes, dx, dy));
      return true;
    }
    return false;
  };

  useEffect(() => {
    const up = (e: KeyboardEvent) => {
      if (e.key === ' ') setSpaceHeld(false);
    };
    const blur = () => setSpaceHeld(false);
    window.addEventListener('keyup', up);
    window.addEventListener('blur', blur);
    return () => {
      window.removeEventListener('keyup', up);
      window.removeEventListener('blur', blur);
    };
  }, []);

  /* ---- Pointer dragging (marquee select, Space/middle pan, node drag-to-group/pin/detach, cluster drag) ---- */

  const onCanvasPointerDown = (e: ReactPointerEvent<HTMLDivElement>) => {
    if (e.button !== 0 && e.button !== 1) return;
    if ((e.target as HTMLElement).closest('button, input, .ca-ws-panel, .ca-ws-hud, .ca-ws-toolbar')) return;
    rootRef.current?.focus({ preventScroll: true });
    // Synthetic pointer events in tests have no active pointer id, so capture ignores NotFoundError.
    const capture = () => {
      try {
        e.currentTarget.setPointerCapture?.(e.pointerId);
      } catch {
        // Not an active pointer (e.g. synthetic PointerEvent in checks).
      }
    };

    if (e.button === 1 || spaceHeld) {
      drag.current = { kind: 'pan', sx: e.clientX, sy: e.clientY, cam: { ...cam.current } };
      capture();
      e.preventDefault();
      return;
    }

    const cardEl = (e.target as HTMLElement).closest<HTMLElement>('[data-ws-node]');
    const clusterHeadEl = (e.target as HTMLElement).closest<HTMLElement>('[data-ws-cluster-head]');

    if (cardEl) {
      const id = cardEl.dataset.wsNode!;
      const b = graph.boxes.get(id);
      if (!b) return;
      const { next, onClickNoDrag } = pressSelection(selection, id, isAdditiveSelect(e));
      setSelection(next);
      setSelectedClusterId(null);
      const cl = clusterOfNode.get(id);
      drag.current = { kind: 'node', id, ids: [...next], sx: e.clientX, sy: e.clientY, ox: b.x, oy: b.y, clusterId: cl?.id ?? null, moved: false, onClickNoDrag };
      capture();
      return;
    }

    if (clusterHeadEl) {
      const cid = clusterHeadEl.dataset.wsClusterHead!;
      const cl = clusterById.get(cid);
      if (!cl) return;
      if (isAdditiveSelect(e)) {
        setSelectedClusterId(null);
        setSelection((cur) => new Set([...cur, ...cl.nodeIds]));
        return;
      }
      drag.current = { kind: 'cluster', id: cid, sx: e.clientX, sy: e.clientY, nodeIds: cl.nodeIds, moved: false };
      capture();
      return;
    }

    // Empty-space left-drag draws a selection marquee (matching CanvasView).
    const p = toWorld(e.clientX, e.clientY);
    const additive = isAdditiveSelect(e);
    setSelectedClusterId(null);
    if (!additive) {
      setSelection(new Set());
      onSelect(null);
    }
    drag.current = { kind: 'marquee', sx: p.x, sy: p.y, add: additive ? new Set(selection) : new Set() };
    setMarquee({ x: p.x, y: p.y, w: 0, h: 0 });
    capture();
  };

  const onCanvasPointerMove = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    if (!d) return;
    if (d.kind === 'pan') {
      cam.current = { ...d.cam, x: d.cam.x + (e.clientX - d.sx), y: d.cam.y + (e.clientY - d.sy) };
      applyCamera();
      return;
    }
    if (d.kind === 'marquee') {
      const p = toWorld(e.clientX, e.clientY);
      const r = marqueeRect(d.sx, d.sy, p.x, p.y);
      setMarquee(r);
      const hits = graph.nodes.flatMap((n) => {
        const b = graph.boxes.get(n.id);
        return b ? [{ id: n.id, rect: b }] : [];
      });
      setSelection(marqueeHitIds(d.add, hits, r));
      return;
    }
    const dx = (e.clientX - d.sx) / cam.current.zoom;
    const dy = (e.clientY - d.sy) / cam.current.zoom;
    if (!d.moved && Math.hypot(e.clientX - d.sx, e.clientY - d.sy) < 5) return;
    d.moved = true;

    if (d.kind === 'node') {
      const movingSet = new Set(d.ids);
      setDragDelta({ ids: movingSet, dx, dy });
      // Detect drop target (another node when dragging one, or another cluster) under pointer
      const pt = toWorld(e.clientX, e.clientY);
      let hit: { kind: 'node' | 'cluster'; id: string } | null = null;
      if (d.ids.length === 1) {
        for (const n of graph.nodes) {
          if (n.id === d.id) continue;
          const b = graph.boxes.get(n.id);
          if (b && hitsBox(pt, b, 6)) {
            hit = { kind: 'node', id: n.id };
            break;
          }
        }
      }
      if (!hit) {
        for (const cl of graph.clusters) {
          if (d.ids.every((id) => clusterOfNode.get(id)?.id === cl.id)) continue;
          if (hitsBox(pt, cl, 8)) {
            hit = { kind: 'cluster', id: cl.id };
            break;
          }
        }
      }
      setDropTarget(hit);
    } else if (d.kind === 'cluster') {
      setDragDelta({ ids: new Set(d.nodeIds), dx, dy });
    }
  };

  const onCanvasPointerUp = (e: ReactPointerEvent<HTMLDivElement>) => {
    const d = drag.current;
    drag.current = null;
    if (!d) return;

    if (d.kind === 'pan') return;
    if (d.kind === 'marquee') {
      setMarquee(null);
      return;
    }

    const dx = (e.clientX - d.sx) / cam.current.zoom;
    const dy = (e.clientY - d.sy) / cam.current.zoom;
    const target = dropTarget;
    setDragDelta(null);
    setDropTarget(null);

    if (!d.moved) {
      if (d.kind === 'node') {
        if (d.onClickNoDrag) setSelection((cur) => finishSelectionClick(cur, d.id, d.onClickNoDrag));
      } else if (d.kind === 'cluster') {
        setSelection(new Set());
        setSelectedClusterId((cur) => (cur === d.id ? null : d.id));
      }
      return;
    }

    if (d.kind === 'node') {
      const before = prefs;
      if (d.ids.length > 1) {
        if (target?.kind === 'cluster') {
          const anchor = clusterById.get(target.id)?.nodeIds[0];
          if (anchor) {
            updatePrefs((p) => groupManyNodes(p, d.ids, anchor, target.id));
            onUndo(`Moved ${d.ids.length} cards into ${clusterById.get(target.id)?.title ?? 'cluster'}`, () => updatePrefs(() => before), 'subtask');
            return;
          }
        }
        updatePrefs((p) => pinClusterMoved(p, d.ids, graph.boxes, dx, dy));
        return;
      }
      if (target?.kind === 'node') {
        const targetCluster = clusterOfNode.get(target.id);
        updatePrefs((p) => groupNodes(p, d.id, target.id, targetCluster?.id));
        onUndo('Grouped into cluster', () => updatePrefs(() => before), 'subtask');
      } else if (target?.kind === 'cluster') {
        const anchor = clusterById.get(target.id)?.nodeIds[0];
        if (anchor) {
          updatePrefs((p) => groupNodes(p, d.id, anchor, target.id));
          onUndo(`Moved into ${clusterById.get(target.id)?.title ?? 'cluster'}`, () => updatePrefs(() => before), 'subtask');
        }
      } else {
        const nx = d.ox + dx;
        const ny = d.oy + dy;
        const ownCluster = d.clusterId ? clusterById.get(d.clusterId) : null;
        const draggedOutside = ownCluster && !hitsBox({ x: nx + 140, y: ny + 50 }, ownCluster, 36);
        if (draggedOutside) {
          updatePrefs((p) => detachNode(p, d.id, { x: nx, y: ny }));
          onUndo('Detached from cluster', () => updatePrefs(() => before), 'pin');
        } else {
          updatePrefs((p) => pinNodeAt(p, d.id, { x: nx, y: ny }));
        }
      }
    } else if (d.kind === 'cluster') {
      updatePrefs((p) => pinClusterMoved(p, d.nodeIds, graph.boxes, dx, dy));
    }
  };

  /* ---- Context menus & Pull-in menu ---- */

  const openNodeMenu = (e: React.MouseEvent, node: WorkingNode) => {
    e.preventDefault();
    e.stopPropagation();
    const spec = nodeMenuSpec({ node, selection, graph, prefs, clusterOfNode, refOf, menuFor, multiMenuFor, onShowSchedule, updatePrefs, onShelveMany: handleShelveMany, onUndo });
    void showContextMenu(spec, { x: e.clientX, y: e.clientY }).catch((err: unknown) => onToast(String(err)));
  };

  const openPullInMenu = (e: React.MouseEvent<HTMLButtonElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const items = pullInMenuSpec({ board, graph, prefs, onPutOn, updatePrefs });
    void showContextMenu(items, { x: r.left, y: r.top - 120 }).catch((err: unknown) => onToast(String(err)));
  };

  const openCanvasMenu = (e: React.MouseEvent<HTMLDivElement>) => {
    if ((e.target as HTMLElement).closest('[data-ws-node], .ca-ws-panel, .ca-ws-hud, .ca-ws-toolbar')) return;
    e.preventDefault();
    const spec: MenuSpec = [
      { label: 'Zoom to fit', run: fitAll },
      {
        label: 'Relax layout',
        enabled: Object.keys(prefs.pinnedPos).length > 0,
        run: () => {
          updatePrefs(relaxLayout);
          window.setTimeout(fitAll, 30);
        },
      },
      ...(onSettings ? ['separator' as const, { label: 'Board settings…', run: onSettings }] : []),
    ];
    void showContextMenu(spec, { x: e.clientX, y: e.clientY }).catch((err: unknown) => onToast(String(err)));
  };

  /* ---- Filtering / highlight computation ---- */

  const focusIds = useMemo(() => {
    const out = new Set(selection);
    if (hoveredId) out.add(hoveredId);
    return out;
  }, [selection, hoveredId]);

  const relatedIds = useMemo(() => {
    const out = new Set<string>();
    if (focusIds.size === 0) return out;
    for (const e of graph.edges) {
      if (focusIds.has(e.from)) out.add(e.to);
      if (focusIds.has(e.to)) out.add(e.from);
    }
    for (const id of focusIds) out.delete(id);
    return out;
  }, [focusIds, graph.edges]);

  // Spotlight dimming only kicks in for a single focused card (hover or single select), never
  // while marquee-selecting or building a multi-selection so other cards stay readable to pick.
  const spotlightIds = useMemo(() => {
    if (marquee) return null;
    const lone = hoveredId ?? (selection.size === 1 ? [...selection][0] : null);
    if (!lone) return null;
    const set = new Set<string>([lone]);
    for (const e of graph.edges) {
      if (e.from === lone) set.add(e.to);
      if (e.to === lone) set.add(e.from);
    }
    return set;
  }, [marquee, hoveredId, selection, graph.edges]);

  const qNorm = query.trim().toLowerCase();
  const matchesFilter = useCallback(
    (n: WorkingNode) => {
      if (filtering && matches && n.kind === 'session') {
        return matches({ kind: 'ref', ref: 'session', key: n.key, x: 0, y: 0, title: n.session.title });
      }
      if (!qNorm) return true;
      const hay =
        n.kind === 'session'
          ? `${n.session.title} ${n.summary} ${n.lane.repo} ${n.lane.callsign} ${n.session.account}`.toLowerCase()
          : `${n.schedule.name} ${n.nextLabel}`.toLowerCase();
      return qNorm.split(/\s+/).every((w) => hay.includes(w));
    },
    [filtering, matches, qNorm],
  );

  const selectedCluster = selectedClusterId ? clusterById.get(selectedClusterId) ?? null : null;
  const selectedClusterNodes = useMemo(
    () => (selectedCluster ? selectedCluster.nodeIds.map((id) => nodeById.get(id)).filter((n): n is WorkingNode => !!n) : []),
    [selectedCluster, nodeById],
  );

  const pinnedCount = Object.keys(prefs.pinnedPos).length;
  const urgentTotal = graph.nodes.filter((n) => n.action.tier === 'urgent').length;
  const actionTotal = graph.actionOrder.length;

  const { inactiveEdges, activeEdges, activeLabels } = useMemo(() => {
    const inactive: { e: WorkingEdge; d: string; arrow: string | null }[] = [];
    const active: { e: WorkingEdge; d: string; arrow: string | null }[] = [];
    const labelsOut: { id: string; text: string; x: number; y: number }[] = [];
    const allCardBoxes = [...liveBoxes.values()];
    const placedLabelBoxes: NodeBox[] = [];
    const labelScale = Math.min(1.5, Math.max(1, 1 / (cam.current.zoom || 1)));

    const labelFocusId = hoveredId ?? (selection.size === 1 ? [...selection][0] : null);
    for (const e of graph.edges) {
      const fromBox = liveBoxes.get(e.from);
      const toBox = liveBoxes.get(e.to);
      if (!fromBox || !toBox) continue;
      const curve = connector(fromBox, toBox);
      const isAct = focusIds.size > 0 && (focusIds.has(e.from) || focusIds.has(e.to));
      const directed = e.kind === 'helper' || e.kind === 'origin' || e.kind === 'schedule';
      const [b1, b2] = directed ? arrowhead(curve, 7, 0.45) : [null, null];
      const arrow = directed && b1 && b2 ? `M ${b1.x.toFixed(1)} ${b1.y.toFixed(1)} L ${curve.b.x.toFixed(1)} ${curve.b.y.toFixed(1)} L ${b2.x.toFixed(1)} ${b2.y.toFixed(1)}` : null;
      const item = { e, d: pathOf(curve), arrow };
      if (isAct) {
        active.push(item);
        if (e.label && labelFocusId && (e.from === labelFocusId || e.to === labelFocusId)) {
          const text = e.label.slice(0, 24);
          const pos = edgeLabelPos(curve, text, allCardBoxes, placedLabelBoxes, labelScale);
          placedLabelBoxes.push(pos.box);
          labelsOut.push({ id: e.id, text, x: pos.x, y: pos.y });
        }
      } else {
        inactive.push(item);
      }
    }
    return { inactiveEdges: inactive, activeEdges: active, activeLabels: labelsOut };
  }, [graph.edges, liveBoxes, focusIds, hoveredId, selection]);

  return (
    <div
      ref={rootRef}
      className={cx('ca-ws', spaceHeld && 'is-panning', !!dragDelta && 'is-dragging')}
      tabIndex={-1}
      onPointerDown={onCanvasPointerDown}
      onPointerMove={onCanvasPointerMove}
      onPointerUp={onCanvasPointerUp}
      onPointerCancel={onCanvasPointerUp}
      onContextMenu={openCanvasMenu}
      aria-label="Working set map"
    >
      {/* Top-left floating HUD: Action hopper + Action spotlight */}
      <div className="ca-ws-hud" role="toolbar" aria-label="Working set controls">
        {actionTotal > 0 ? (
          <button
            type="button"
            className={cx('ca-ws-hop', urgentTotal > 0 ? 'is-urgent' : 'is-handoff')}
            title="Jump to next session needing action (Tab)"
            onClick={hopNextAction}
          >
            <span className="ca-ws-hop-dot" aria-hidden="true" />
            <span>{actionTotal} {actionTotal === 1 ? 'needs action' : 'need action'}</span>
            <kbd className="ca-ws-kbd">Tab</kbd>
          </button>
        ) : (
          <span className="ca-ws-clear">
            <Icon name="circle-check" size={13} />
            <span>All clear</span>
          </span>
        )}
        <button
          type="button"
          className={cx('ca-ws-pill', actionOnly && 'is-on')}
          aria-pressed={actionOnly}
          title="Dim sessions that don’t need action (A)"
          onClick={() => setActionOnly((v) => !v)}
        >
          <Icon name="filter" size={13} />
          <span>Action only</span>
        </button>
      </div>

      {/* World transform layer: clusters, curved edges, cards */}
      <div ref={worldRef} className="ca-ws-world">
        {/* Soft neighborhood cluster halos */}
        {graph.clusters.map((cl) => {
          const isMovingCluster = dragDelta && cl.nodeIds.every((id) => dragDelta.ids.has(id));
          const cxPos = cl.x + (isMovingCluster ? dragDelta.dx : 0);
          const cyPos = cl.y + (isMovingCluster ? dragDelta.dy : 0);
          const isDrop = dropTarget?.kind === 'cluster' && dropTarget.id === cl.id;
          return (
            <div
              key={cl.id}
              className={cx('ca-ws-cluster', `is-${cl.color}`, selectedClusterId === cl.id && 'is-selected', isDrop && 'is-drop')}
              style={{ transform: `translate(${cxPos}px, ${cyPos}px)`, width: cl.w, height: cl.h }}
            >
              <div
                className="ca-ws-cluster-head"
                data-ws-cluster-head={cl.id}
                onDoubleClick={(e) => {
                  e.stopPropagation();
                  setEditingCluster(cl.id);
                }}
                title="Click for cluster overview · Drag to move cluster · Double-click to rename"
              >
                <span className="ca-ws-cluster-dot" aria-hidden="true" />
                {editingCluster === cl.id ? (
                  <input
                    className="ca-ws-cluster-input"
                    autoFocus
                    defaultValue={cl.title}
                    onFocus={(e) => e.currentTarget.select()}
                    onBlur={(e) => {
                      updatePrefs((p) => renameCluster(p, cl.id, e.currentTarget.value));
                      setEditingCluster(null);
                    }}
                    onKeyDown={(e) => {
                      e.stopPropagation();
                      if (e.key === 'Enter' || e.key === 'Escape') e.currentTarget.blur();
                    }}
                    aria-label="Cluster title"
                    spellCheck={false}
                  />
                ) : (
                  <span className="ca-ws-cluster-title">{cl.title}</span>
                )}
                <span className="ca-ws-cluster-count">{cl.nodeIds.length}</span>
                {cl.actionCount > 0 && (
                  <span className={cx('ca-ws-cluster-badge', cl.urgentCount > 0 ? 'is-urgent' : 'is-handoff')}>
                    {cl.actionCount} {cl.actionCount === 1 ? 'action' : 'actions'}
                  </span>
                )}
              </div>
            </div>
          );
        })}

        {/* Inactive relationship edges (behind cards) */}
        <svg className="ca-ws-edges" aria-hidden="true">
          {inactiveEdges.map(({ e, d, arrow }) => (
            <g key={e.id} className={edgeStrokeClass(e, false)}>
              <path d={d} />
              {arrow && <path className="ca-ws-arrow" d={arrow} />}
            </g>
          ))}
        </svg>

        {/* Session Cards (unified CardFace detail="rich") & Schedule Hubs */}
        {graph.nodes.map((node) => {
          const box = liveBoxes.get(node.id);
          if (!box) return null;
          const isSelected = selection.has(node.id);
          const isRelated = relatedIds.has(node.id);
          const isHovered = hoveredId === node.id;
          const isDrop = dropTarget?.kind === 'node' && dropTarget.id === node.id;
          const isDraggingThis = !!dragDelta?.ids.has(node.id);
          const dimmed =
            (actionOnly && node.action.rank > 2) ||
            !matchesFilter(node) ||
            (spotlightIds !== null && !spotlightIds.has(node.id) && !isSelected);

          if (node.kind === 'schedule') {
            return (
              <div
                key={node.id}
                data-ws-node={node.id}
                className={cx('ca-ws-hub', `tier-${node.action.tier}`, isSelected && 'is-selected', isRelated && 'is-related', isDrop && 'is-drop', dimmed && 'is-dimmed', isDraggingThis && 'is-moving')}
                style={{ transform: `translate(${box.x}px, ${box.y}px)`, width: box.w, height: box.h }}
                onPointerEnter={() => setHoveredId(node.id)}
                onPointerLeave={() => setHoveredId((h) => (h === node.id ? null : h))}
                onDoubleClick={(e) => {
                  e.stopPropagation();
                  onShowSchedule?.(node.schedule.id);
                }}
                onContextMenu={(e) => openNodeMenu(e, node)}
              >
                <div className="ca-ws-hub-top">
                  <Icon name={node.schedule.when.kind === 'watch' ? 'eye' : node.schedule.when.kind === 'time' ? 'clock' : 'bolt'} size={14} />
                  <span className="ca-ws-hub-title">{node.schedule.name}</span>
                  {node.quietRuns > 0 && <span className="ca-ws-chip is-muted">{node.quietRuns} folded</span>}
                  {node.pinned && <Icon name="pin" size={11} className="ca-ws-pin-mark" />}
                </div>
                <div className="ca-ws-hub-meta">
                  <span className="ca-ws-hub-next">{node.nextLabel}</span>
                  <span className="ca-ws-hub-when">{node.schedule.whenWords}</span>
                </div>
              </div>
            );
          }

          const s = node.session;
          return (
            <CardFace
              key={node.id}
              detail="rich"
              item={{ ref: 'session', key: s.key, title: s.title }}
              data={{ ref: 'session', lane: node.lane, session: s }}
              now={now}
              meta={{
                action: node.action,
                summary: node.summary,
                scheduleName: node.scheduleName,
                pinned: node.pinned,
                prs: node.prs,
                timers: node.timers,
                helpers: node.helpers,
                onShelve: () => handleShelve(node.id),
              }}
              style={{ transform: `translate(${box.x}px, ${box.y}px)`, width: box.w, height: box.h }}
              className={cx('ca-ws-card', isSelected && 'is-selected', isRelated && 'is-related', isHovered && 'is-hovered', isDrop && 'is-drop', dimmed && 'is-faded', isDraggingThis && 'is-moving')}
              domProps={{
                'data-ws-node': node.id,
                onPointerEnter: () => setHoveredId(node.id),
                onPointerLeave: () => setHoveredId((h) => (h === node.id ? null : h)),
                onDoubleClick: (e) => {
                  e.stopPropagation();
                  onOpen({ kind: 'ref', ref: 'session', key: s.key, x: 0, y: 0, title: s.title });
                },
                onContextMenu: (e) => openNodeMenu(e, node),
              }}
              onPrShow={onShowPr}
            />
          );
        })}

        {/* Active relationship edges & labels (rendered above cards so labels are never covered) */}
        {activeEdges.length > 0 && (
          <svg className="ca-ws-edges is-top" aria-hidden="true">
            {activeEdges.map(({ e, d, arrow }) => (
              <g key={e.id} className={edgeStrokeClass(e, true)}>
                <path d={d} />
                {arrow && <path className="ca-ws-arrow" d={arrow} />}
              </g>
            ))}
          </svg>
        )}
        {activeLabels.length > 0 && (
          <div className="ca-ws-labels" aria-hidden="true">
            {activeLabels.map((l) => (
              <div
                key={l.id}
                className="ca-ws-edge-label"
                style={{ transform: `translate(${l.x.toFixed(1)}px, ${l.y.toFixed(1)}px) translate(-50%, -50%) scale(var(--label-scale, 1))` }}
              >
                {l.text}
              </div>
            ))}
          </div>
        )}
        {marquee && <div className="ca-cv-marquee" style={{ transform: `translate(${marquee.x}px, ${marquee.y}px)`, width: marquee.w, height: marquee.h }} />}
      </div>

      {graph.nodes.length === 0 && (
        <div className="ca-ws-empty">
          <Icon name="sparkles" size={24} />
          <p>{board ? `No sessions on “${board.name}” right now.` : `Your working set is clear in ${project}.`}</p>
          <button type="button" className="ca-ws-pill" onClick={openPullInMenu}>
            <Icon name="plus" size={13} />
            <span>Pull in a session</span>
          </button>
        </div>
      )}

      {selectedCluster && (
        <WorkingSetClusterPanel
          cluster={selectedCluster}
          nodes={selectedClusterNodes}
          now={now}
          onSelectSession={(key) => {
            setSelectedClusterId(null);
            setSelection(new Set([`session:${key}`]));
            centerOn(`session:${key}`);
          }}
          onOpenSession={(key) => onOpen({ kind: 'ref', ref: 'session', key, x: 0, y: 0 })}
          onShelve={handleShelve}
          onRename={(cid, title) => updatePrefs((p) => renameCluster(p, cid, title))}
          onClose={() => setSelectedClusterId(null)}
        />
      )}

      {/* Bottom floating toolbar */}
      <div className="ca-ws-toolbar" role="toolbar" aria-label="Working set tools" onDoubleClick={(e) => e.stopPropagation()}>
        <button
          type="button"
          className="ca-ws-tool is-wide"
          title="Pull shelved or quiet sessions onto the working set"
          onClick={openPullInMenu}
        >
          <Icon name="plus" size={14} />
          <span>Pull in</span>
          {(graph.folded.shelvedSessions.length > 0 || graph.folded.quietSessions.length > 0) && (
            <span className="ca-ws-tool-count">
              {graph.folded.shelvedSessions.length + graph.folded.quietSessions.length}
            </span>
          )}
        </button>
        <button
          type="button"
          className="ca-ws-tool is-wide"
          disabled={pinnedCount === 0}
          title="Clear pinned positions and re-settle the force layout"
          onClick={() => {
            updatePrefs(relaxLayout);
            window.setTimeout(fitAll, 30);
          }}
        >
          <Icon name="refresh" size={14} />
          <span>Relax{pinnedCount > 0 ? ` (${pinnedCount})` : ''}</span>
        </button>
        {(graph.folded.collapsedRuns > 0 || graph.folded.foldedHelpers > 0) && (
          <span className="ca-ws-folded-note">
            {[
              graph.folded.collapsedRuns > 0 && `${graph.folded.collapsedRuns} old runs folded`,
              graph.folded.foldedHelpers > 0 && `${graph.folded.foldedHelpers} helpers tucked`,
            ]
              .filter(Boolean)
              .join(' · ')}
          </span>
        )}
        <span className="ca-ws-sep" />
        <button type="button" className="ca-ws-tool" title="Zoom out (−)" aria-label="Zoom out" onClick={() => zoomBy(0.83)}>
          <Icon name="zoom-out" size={15} />
        </button>
        <button ref={zoomLabelRef} type="button" className="ca-ws-zoom" title={keysIn('Zoom to fit (⇧1). ⇧2 zooms to the selection, ⇧0 to 100%.')} onClick={fitAll}>
          100%
        </button>
        <button type="button" className="ca-ws-tool" title="Zoom in (+)" aria-label="Zoom in" onClick={() => zoomBy(1.2)}>
          <Icon name="zoom-in" size={15} />
        </button>
      </div>
    </div>
  );
}
