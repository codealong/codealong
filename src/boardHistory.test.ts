import { describe, expect, it, vi } from 'vitest';
import type { BoardDoc } from './boards/model';
import { currentHistoryStop, historyStopOk, historyStopTitle, resolveKanbanNonAgent, travelToStop } from './boardHistory';
import { boardHistoryStop } from './history';
import * as fx from './testing/fixtures';

const kestrel = fx.session({ key: 'claude:northwind:kestrel', title: 'Kestrel rollout' });
const app = fx.lane({ id: '/r/northwind/app', project: 'Northwind', sessions: [kestrel] });
const securityBoard: BoardDoc = { id: 'b-sec', name: 'Security', project: 'Northwind', rule: {}, added: [], removed: [] };
const opsBoard: BoardDoc = { id: 'b-ops', name: 'Ops', project: 'Atlas', rule: {}, added: [], removed: [] };

describe('boardHistory', () => {
  it('computes board stops in Map, Kanban, and Canvas and session stops elsewhere', () => {
    expect(currentHistoryStop('canvas', securityBoard, 'map', null)).toBe('board:b-sec:map');
    expect(currentHistoryStop('canvas', securityBoard, 'map', kestrel.key)).toBe(`board:b-sec:map|${kestrel.key}`);
    expect(currentHistoryStop('kanban', securityBoard, 'kanban', kestrel.key)).toBe(`board:b-sec:kanban|${kestrel.key}`);
    expect(currentHistoryStop('sessions', securityBoard, 'map', kestrel.key)).toBe(kestrel.key);
    expect(currentHistoryStop('prs', securityBoard, 'map', null)).toBeNull();
  });

  it('validates board stops against available boards and formats readable tooltips', () => {
    const okCtx = {
      boardsOn: true,
      boards: [securityBoard],
      current: 'Northwind',
      cutoff: 0,
      pinnedKeys: new Set<string>(),
      homeOf: (k: string) => (k === kestrel.key ? { lane: app, session: kestrel } : undefined),
    };
    expect(historyStopOk('board:b-sec:map', okCtx)).toBe(true);
    expect(historyStopOk('board:b-gone:map', okCtx)).toBe(false);
    expect(historyStopOk('board:b-sec:map', { ...okCtx, boardsOn: false })).toBe(false);
    expect(historyStopOk(kestrel.key, okCtx)).toBe(true);

    const titleCtx = { boards: [securityBoard], sessionTitle: (k: string) => (k === kestrel.key ? kestrel.title : null) };
    expect(historyStopTitle(boardHistoryStop('b-sec', 'map'), 'Back', 'None', '⌃-', titleCtx)).toBe('Back to Security board (⌃-)');
    expect(historyStopTitle(boardHistoryStop('b-sec', 'map', kestrel.key), 'Back', 'None', '⌃-', titleCtx)).toBe('Back to Kestrel rollout · Security (⌃-)');
    expect(historyStopTitle(kestrel.key, 'Back', 'None', '⌃-', titleCtx)).toBe('Back to Kestrel rollout (⌃-)');
  });

  it('navigates back to a board across projects, restoring layout and selected session', () => {
    const pickProject = vi.fn();
    const pickBoard = vi.fn();
    const setView = vi.fn();
    const setCanvasMode = vi.fn();
    const setCanvasSelection = vi.fn();
    const focusCanvas = vi.fn();
    const clearCanvasSelection = vi.fn();
    const setSelectedKey = vi.fn();
    const setPendingKanbanNonAgent = vi.fn();
    const clearDrill = vi.fn();
    const ctx = {
      boards: [securityBoard, opsBoard],
      current: 'Northwind',
      activeSessions: [],
      archivedListed: [],
      homeOf: (k: string) => (k === kestrel.key ? { lane: app, session: kestrel } : undefined),
      pickProject,
      pickBoard,
      setView,
      setCanvasMode,
      setSelectedKey,
      kanbanNonAgentKey: (id: string) => (id === 'b-sec' ? 'todo:t1' : null),
      setPendingKanbanNonAgent,
      clearDrill,
      setCanvasSelection,
      focusCanvas,
      clearCanvasSelection,
      unfoldSessionRow: vi.fn(),
      revealSession: vi.fn(),
      sayQueue: vi.fn(),
      setBoxFocus: vi.fn(),
    };

    // Board in another project (Atlas) switches project, picks board under Atlas, sets Map mode, clears selection
    travelToStop(boardHistoryStop('b-ops', 'map'), false, ctx);
    expect(pickProject).toHaveBeenCalledWith('Atlas');
    expect(pickBoard).toHaveBeenCalledWith('b-ops', 'Atlas');
    expect(setCanvasMode).toHaveBeenCalledWith('working-set');
    expect(setView).toHaveBeenCalledWith('canvas');
    expect(setPendingKanbanNonAgent).toHaveBeenLastCalledWith(null);
    expect(clearDrill).toHaveBeenCalledTimes(1);
    expect(clearCanvasSelection).toHaveBeenCalledTimes(1);

    // Board with selected session restores Canvas/Map mode and focuses that session card (same project -> no inProject override)
    travelToStop(boardHistoryStop('b-sec', 'canvas', kestrel.key), false, ctx);
    expect(pickBoard).toHaveBeenLastCalledWith('b-sec', undefined);
    expect(setCanvasMode).toHaveBeenLastCalledWith('board');
    expect(focusCanvas).toHaveBeenCalledWith(`session:${kestrel.key}`);
    expect(setCanvasSelection).toHaveBeenLastCalledWith(
      expect.objectContaining({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: kestrel.key }) }),
    );

    // Returning to a non-session Kanban stop restores a non-agent row rather than leaving the old session selected
    travelToStop(boardHistoryStop('b-sec', 'kanban'), false, ctx);
    expect(setView).toHaveBeenLastCalledWith('kanban');
    expect(setSelectedKey).toHaveBeenLastCalledWith('todo:t1');
    expect(setPendingKanbanNonAgent).toHaveBeenLastCalledWith(null);

    // Returning to a cross-board / post-reload Kanban stop with no saved todo marks pending non-agent restoration
    travelToStop(boardHistoryStop('b-ops', 'kanban'), false, ctx);
    expect(setSelectedKey).toHaveBeenLastCalledWith(null);
    expect(setPendingKanbanNonAgent).toHaveBeenLastCalledWith('b-ops');
  });

  it('goes back to an archived session the list shows in place, keeping the search', () => {
    const done = { ...kestrel, archived: true };
    const row = { kind: 'agent' as const, key: `${app.id}::${done.key}`, lane: app, session: done };
    const ctx = {
      boards: [],
      current: 'Northwind',
      activeSessions: [],
      archivedListed: [row],
      homeOf: (k: string) => (k === done.key ? { lane: app, session: done } : undefined),
      pickProject: vi.fn(),
      pickBoard: vi.fn(),
      setView: vi.fn(),
      setCanvasMode: vi.fn(),
      setSelectedKey: vi.fn(),
      kanbanNonAgentKey: () => null,
      setPendingKanbanNonAgent: vi.fn(),
      clearDrill: vi.fn(),
      setCanvasSelection: vi.fn(),
      focusCanvas: vi.fn(),
      clearCanvasSelection: vi.fn(),
      unfoldSessionRow: vi.fn(),
      revealSession: vi.fn(),
      sayQueue: vi.fn(),
      setBoxFocus: vi.fn(),
    };
    // Listed (Done, found by a search with Done & Archived shut): selected where it is, the section
    // left shut.
    travelToStop(done.key, false, ctx);
    expect(ctx.setSelectedKey).toHaveBeenCalledWith(row.key);
    expect(ctx.revealSession).not.toHaveBeenCalled();
    expect(ctx.unfoldSessionRow).not.toHaveBeenCalled();
    // A session still listed has its section unfolded, as before.
    const live = { kind: 'agent' as const, key: `${app.id}::${kestrel.key}`, lane: app, session: kestrel };
    travelToStop(kestrel.key, false, { ...ctx, activeSessions: [live], homeOf: () => ({ lane: app, session: kestrel }) });
    expect(ctx.unfoldSessionRow).toHaveBeenCalledWith(live.key);
    // Not listed: revealed, which opens Archived.
    travelToStop(done.key, false, { ...ctx, archivedListed: [] });
    expect(ctx.revealSession).toHaveBeenCalledWith(app.id, done.key);
  });

  it('resolves non-agent Kanban keys from saved per-board state or current visible rows', () => {
    const saved = new Map([['b-sec', 'todo:t2'], ['b-ops', 'todo:t9']]);
    const rows = [
      { kind: 'agent', key: 'l1::s1' },
      { kind: 'todo', key: 'todo:t1' },
      { kind: 'todo', key: 'todo:t2' },
    ];
    expect(resolveKanbanNonAgent('b-sec', 'b-sec', saved, rows)).toBe('todo:t2');
    expect(resolveKanbanNonAgent('b-sec', 'b-sec', new Map([['b-sec', 'todo:gone']]), rows)).toBe('todo:t1');
    expect(resolveKanbanNonAgent('b-ops', 'b-sec', saved, rows)).toBe('todo:t9');
    expect(resolveKanbanNonAgent('b-none', 'b-sec', saved, rows)).toBeNull();
  });
});
