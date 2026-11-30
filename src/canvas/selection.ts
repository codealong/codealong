// Shared spatial selection mechanics for Board spatial views (CanvasView.tsx and
// WorkingSetCanvas.tsx): additive ⌘/⇧-click, press-to-drag vs click-to-collapse, marquee box
// hit-testing, and resolving a multi-selection into a typed batch for PickPanel and batch menus.

import { cmd } from '../platform';
import { contains, overlaps, type Rect, type RefItem, type RefKind } from './model';

/** What a spatial Board view (Map or Canvas) currently has selected for the right-hand panel and
 *  batch right-click menus: one ref card, one schedule hub, a homogeneous batch of refs, or null. */
export type SelectionBatch =
  | { kind: 'one'; item: RefItem }
  | { kind: 'schedule'; id: string }
  | { kind: 'sessions'; keys: string[] }
  | { kind: 'todos'; keys: string[] }
  | { kind: 'worktrees'; keys: string[] }
  | { kind: 'prs'; keys: string[] }
  | null;

/** A homogeneous multi-card selection for PickPanel and batch right-click menus. */
export type SelectionMultiBatch = Extract<SelectionBatch, { kind: 'sessions' | 'todos' | 'worktrees' | 'prs' }>;

/** Imperative hooks a spatial Board view exposes so PickPanel rows and panels can query, narrow,
 *  or clear its selection. */
export interface SelectionControl {
  /** Whether the spatial view currently renders a node with this id (`ref:key` or `schedule:id`). */
  has: (id: string) => boolean;
  /** Selects only this card id (`ref:key`), clearing any other selected items. */
  selectOnly: (id: string) => void;
  /** Removes this card id from the current selection. */
  deselect: (id: string) => void;
  /** Clears the entire selection; pass `silent = true` when replacing it with an external panel
   *  selection so the view does not emit `onSelect(null)` over it. */
  clear: (silent?: boolean) => void;
}

/** Whether a pointer event modifies the existing selection instead of replacing it (⌘ or ⇧). */
export function isAdditiveSelect(e: { metaKey: boolean; ctrlKey: boolean; shiftKey: boolean }): boolean {
  return cmd(e) || e.shiftKey;
}

/** Computes the selection update on pointerdown over `id`, plus what pointerup should do if the
 *  pointer does not drag: `'toggle'` removes an additive-clicked item; `'collapse'` narrows a
 *  multi-selection down to the clicked item. */
export function pressSelection(
  selection: ReadonlySet<string>,
  id: string,
  additive: boolean,
): { next: Set<string>; onClickNoDrag: 'toggle' | 'collapse' | null } {
  if (additive) {
    if (selection.has(id)) return { next: new Set(selection), onClickNoDrag: 'toggle' };
    return { next: new Set([...selection, id]), onClickNoDrag: null };
  }
  if (selection.has(id)) {
    return { next: new Set(selection), onClickNoDrag: selection.size > 1 ? 'collapse' : null };
  }
  return { next: new Set([id]), onClickNoDrag: null };
}

/** Completes a non-dragged click on `id` using the deferred action from `pressSelection`. */
export function finishSelectionClick(
  selection: ReadonlySet<string>,
  id: string,
  onClickNoDrag: 'toggle' | 'collapse' | null,
): Set<string> {
  if (onClickNoDrag === 'toggle') {
    const next = new Set(selection);
    next.delete(id);
    return next;
  }
  if (onClickNoDrag === 'collapse') return new Set([id]);
  return new Set(selection);
}

/** Axis-aligned world rectangle spanned by a marquee drag from `(sx, sy)` to `(px, py)`. */
export function marqueeRect(sx: number, sy: number, px: number, py: number): Rect {
  return { x: Math.min(sx, px), y: Math.min(sy, py), w: Math.abs(px - sx), h: Math.abs(py - sy) };
}

/** Everything hit by `box`, combined with `base` (empty for fresh marquee, prior selection for
 *  additive marquee). Frames require near-full containment so dragging across a frame picks its
 *  cards rather than the frame itself. */
export function marqueeHitIds(
  base: ReadonlySet<string>,
  items: readonly { id: string; rect: Rect; frame?: boolean }[],
  box: Rect,
): Set<string> {
  const out = new Set(base);
  for (const it of items) {
    const hit = it.frame ? contains(box, it.rect) && box.w >= it.rect.w * 0.9 : overlaps(box, it.rect);
    if (hit) out.add(it.id);
  }
  return out;
}

const BATCH_KIND: Record<RefKind, 'sessions' | 'todos' | 'worktrees' | 'prs'> = {
  session: 'sessions',
  todo: 'todos',
  worktree: 'worktrees',
  pr: 'prs',
};

/** Resolves a set of selected spatial ids into a single card, a schedule hub, or a homogeneous
 *  multi-selection batch for `MainPanel` and batch context menus. Returns null when empty or mixed. */
export function resolveSelectionBatch(
  selection: ReadonlySet<string>,
  refOf: (id: string) => RefItem | null,
  scheduleOf?: (id: string) => string | null,
): SelectionBatch {
  if (selection.size === 0) return null;
  if (selection.size === 1) {
    const [only] = selection;
    const item = refOf(only);
    if (item) return { kind: 'one', item };
    const schedId = scheduleOf?.(only) ?? null;
    return schedId ? { kind: 'schedule', id: schedId } : null;
  }
  const refs: RefItem[] = [];
  for (const id of selection) {
    const item = refOf(id);
    if (!item) return null;
    refs.push(item);
  }
  const firstRef = refs[0].ref;
  if (!refs.every((r) => r.ref === firstRef)) return null;
  return { kind: BATCH_KIND[firstRef], keys: refs.map((r) => r.key) };
}

/** Stable string key for a `SelectionBatch`, so views only notify the window when ids change. */
export function selectionBatchKey(batch: SelectionBatch): string {
  if (!batch) return '';
  if (batch.kind === 'one') return `one:${batch.item.ref}:${batch.item.key}`;
  if (batch.kind === 'schedule') return `schedule:${batch.id}`;
  return `${batch.kind}:${batch.keys.join(',')}`;
}
