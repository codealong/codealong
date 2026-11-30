import { describe, expect, it } from 'vitest';
import type { RefItem } from './model';
import {
  finishSelectionClick,
  isAdditiveSelect,
  marqueeHitIds,
  marqueeRect,
  pressSelection,
  resolveSelectionBatch,
  selectionBatchKey,
} from './selection';

const ref = (kind: RefItem['ref'], key: string): RefItem => ({ kind: 'ref', ref: kind, key, x: 0, y: 0 });

describe('spatial selection mechanics', () => {
  it('treats Cmd/Ctrl and Shift as additive modifiers', () => {
    expect(isAdditiveSelect({ metaKey: false, ctrlKey: false, shiftKey: false })).toBe(false);
    expect(isAdditiveSelect({ metaKey: true, ctrlKey: false, shiftKey: false })).toBe(true);
    expect(isAdditiveSelect({ metaKey: false, ctrlKey: false, shiftKey: true })).toBe(true);
  });

  it('selects on press, keeps multi-selection for drag, and collapses or toggles on non-dragged click', () => {
    // Plain press on unselected item replaces selection immediately
    const p1 = pressSelection(new Set(['a']), 'b', false);
    expect([...p1.next]).toEqual(['b']);
    expect(p1.onClickNoDrag).toBeNull();

    // Additive press adds unselected item immediately
    const p2 = pressSelection(new Set(['b']), 'c', true);
    expect([...p2.next]).toEqual(['b', 'c']);
    expect(p2.onClickNoDrag).toBeNull();

    // Additive press on already-selected item preserves selection for dragging, then toggles off on click
    const p3 = pressSelection(new Set(['b', 'c']), 'b', true);
    expect([...p3.next]).toEqual(['b', 'c']);
    expect(p3.onClickNoDrag).toBe('toggle');
    expect([...finishSelectionClick(p3.next, 'b', p3.onClickNoDrag)]).toEqual(['c']);

    // Plain press on an already-selected item inside a multi-selection preserves it for dragging,
    // and collapses to that single item when released without dragging
    const p4 = pressSelection(new Set(['a', 'b', 'c']), 'b', false);
    expect([...p4.next]).toEqual(['a', 'b', 'c']);
    expect(p4.onClickNoDrag).toBe('collapse');
    expect([...finishSelectionClick(p4.next, 'b', p4.onClickNoDrag)]).toEqual(['b']);

    // Plain press on the lone selected item stays single without changing
    const p5 = pressSelection(new Set(['b']), 'b', false);
    expect([...p5.next]).toEqual(['b']);
    expect(p5.onClickNoDrag).toBeNull();
  });

  it('marquee-selects overlapping cards and requires near-full containment for frames', () => {
    const box = marqueeRect(200, 180, 50, 40);
    expect(box).toEqual({ x: 50, y: 40, w: 150, h: 140 });

    const items = [
      { id: 'session:1', rect: { x: 80, y: 60, w: 100, h: 50 } },
      { id: 'session:2', rect: { x: 250, y: 60, w: 100, h: 50 } },
      { id: 'frame:big', rect: { x: 0, y: 0, w: 400, h: 300 }, frame: true },
      { id: 'frame:small', rect: { x: 60, y: 50, w: 120, h: 100 }, frame: true },
    ];
    expect([...marqueeHitIds(new Set(), items, box)]).toEqual(['session:1', 'frame:small']);
    expect([...marqueeHitIds(new Set(['session:2']), items, box)]).toEqual(['session:2', 'session:1', 'frame:small']);
  });

  it('resolves single cards and homogeneous batches, returning null for mixed or non-ref selections', () => {
    const map = new Map<string, RefItem>([
      ['session:s1', ref('session', 's1')],
      ['session:s2', ref('session', 's2')],
      ['todo:t1', ref('todo', 't1')],
      ['todo:t2', ref('todo', 't2')],
      ['worktree:w1', ref('worktree', 'w1')],
      ['worktree:w2', ref('worktree', 'w2')],
      ['pr:p1', ref('pr', 'p1')],
      ['pr:p2', ref('pr', 'p2')],
    ]);
    const refOf = (id: string) => map.get(id) ?? null;

    expect(resolveSelectionBatch(new Set(), refOf)).toBeNull();

    const one = resolveSelectionBatch(new Set(['session:s1']), refOf);
    expect(one).toEqual({ kind: 'one', item: ref('session', 's1') });
    expect(selectionBatchKey(one)).toBe('one:session:s1');

    const sessions = resolveSelectionBatch(new Set(['session:s1', 'session:s2']), refOf);
    expect(sessions).toEqual({ kind: 'sessions', keys: ['s1', 's2'] });
    expect(selectionBatchKey(sessions)).toBe('sessions:s1,s2');

    expect(resolveSelectionBatch(new Set(['todo:t1', 'todo:t2']), refOf)).toEqual({ kind: 'todos', keys: ['t1', 't2'] });
    expect(resolveSelectionBatch(new Set(['worktree:w1', 'worktree:w2']), refOf)).toEqual({ kind: 'worktrees', keys: ['w1', 'w2'] });
    expect(resolveSelectionBatch(new Set(['pr:p1', 'pr:p2']), refOf)).toEqual({ kind: 'prs', keys: ['p1', 'p2'] });

    // Mixed ref kinds or non-ref items (notes, frames, schedule hubs) yield null batch, while a lone schedule resolves
    expect(resolveSelectionBatch(new Set(['session:s1', 'todo:t1']), refOf)).toBeNull();
    expect(resolveSelectionBatch(new Set(['session:s1', 'schedule:sc1']), refOf, (id) => (id === 'schedule:sc1' ? 'sc1' : null))).toBeNull();
    const sched = resolveSelectionBatch(new Set(['schedule:sc1']), refOf, (id) => (id === 'schedule:sc1' ? 'sc1' : null));
    expect(sched).toEqual({ kind: 'schedule', id: 'sc1' });
    expect(selectionBatchKey(sched)).toBe('schedule:sc1');
    expect(resolveSelectionBatch(new Set(['note:n1']), refOf)).toBeNull();
  });
});
