// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { act, engine, mountHook, settle } from '../testing/dom';
import { ALL_PROJECTS } from '../quick';
import type { BoardDoc } from './model';
import { useBoards } from './useBoards';

const secBoard: BoardDoc = { id: 'b-sec', name: 'Security', project: 'Northwind', rule: {}, added: [], removed: [] };
const opsBoard: BoardDoc = { id: 'b-ops', name: 'Ops', project: 'Atlas', rule: {}, added: [], removed: [] };
const newBoard: BoardDoc = { id: 'b-rel', name: 'Release', project: 'Northwind', rule: {}, added: [], removed: [] };

describe('useBoards', () => {
  it('merges cross-project boards into all, refreshes on boards-changed, applies ops optimistically, and supports cross-project pick', async () => {
    window.localStorage.clear();
    let store: BoardDoc[] = [secBoard, opsBoard];
    engine.answer('boards_list', (args: Record<string, unknown>) => {
      const p = String(args.project);
      return p === ALL_PROJECTS ? store : store.filter((b) => b.project === p);
    });
    engine.answer('board_op', (args: Record<string, unknown>) => {
      const op = args.op as { op: string; board?: BoardDoc; id?: string };
      if (op.op === 'create' && op.board) store = [...store, op.board];
      return { id: op.board?.id ?? op.id ?? '' };
    });

    const h = mountHook((project: string) => useBoards(project), 'Northwind' as string);
    await settle();

    expect(h.current.boards.map((b) => b.id)).toEqual(['b-sec']);
    expect(h.current.all.map((b) => b.id)).toEqual(['b-sec', 'b-ops']);

    // Cross-project pick writes under the target project without altering Northwind's pick
    act(() => h.current.pick('b-ops', 'Atlas'));
    expect(h.current.board?.id).toBe('b-sec');
    h.rerender('Atlas');
    await settle();
    expect(h.current.board?.id).toBe('b-ops');

    // Optimistic apply updates both boards and all immediately before engine replies
    h.rerender('Northwind');
    await settle();
    let applyDone!: Promise<unknown>;
    act(() => {
      applyDone = h.current.apply({ op: 'create', board: newBoard });
    });
    expect(h.current.boards.map((b) => b.id)).toContain('b-rel');
    expect(h.current.all.map((b) => b.id)).toContain('b-rel');
    await act(async () => {
      await applyDone;
    });
    await settle();

    // boards-changed for another project refreshes `all`
    const kestrelBoard: BoardDoc = { id: 'b-kes', name: 'Kestrel', project: 'Kestrel', rule: {}, added: [], removed: [] };
    store = [...store, kestrelBoard];
    act(() => engine.emit('boards-changed', { project: 'Kestrel', id: 'b-kes', from: null }));
    await settle();
    expect(h.current.all.map((b) => b.id)).toContain('b-kes');
  });

  it('avoids duplicate ALL_PROJECTS reads and retries transient cross-project read failures on project switch', async () => {
    window.localStorage.clear();
    let failAll = true;
    engine.answer('boards_list', (args: Record<string, unknown>) => {
      const p = String(args.project);
      if (p === ALL_PROJECTS) {
        if (failAll) return Promise.reject(new Error('transient'));
        return [secBoard, opsBoard];
      }
      return p === 'Northwind' ? [secBoard] : [opsBoard];
    });

    // Mount on Northwind with failing ALL_PROJECTS read: falls back to active project boards
    const h = mountHook((project: string) => useBoards(project), 'Northwind' as string);
    await settle();
    expect(h.current.all.map((b) => b.id)).toEqual(['b-sec']);

    // Once transient error clears, switching project retries ALL_PROJECTS and populates `all`
    failAll = false;
    h.rerender('Atlas');
    await settle();
    expect(h.current.all.map((b) => b.id).sort()).toEqual(['b-ops', 'b-sec']);

    // Switching to ALL_PROJECTS issues only one boards_list(ALL_PROJECTS) call, not two
    const before = engine.sent('boards_list').length;
    h.rerender(ALL_PROJECTS);
    await settle();
    expect(engine.sent('boards_list').slice(before)).toEqual([{ project: ALL_PROJECTS }]);
  });
});
