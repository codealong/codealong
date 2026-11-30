import { describe, expect, it, vi } from 'vitest';
import type { BoardDoc } from './boards/model';
import { currentHistoryStop, historyStopOk, historyStopTitle, travelToStop } from './boardHistory';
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
    const ctx = {
      boards: [securityBoard, opsBoard],
      current: 'Northwind',
      showArchived: false,
      activeSessions: [],
      archivedItems: [],
      homeOf: (k: string) => (k === kestrel.key ? { lane: app, session: kestrel } : undefined),
      pickProject,
      pickBoard,
      setView,
      setCanvasMode,
      setSelectedKey: vi.fn(),
      setCanvasSelection,
      focusCanvas,
      clearCanvasSelection,
      unfoldSessionRow: vi.fn(),
      revealSession: vi.fn(),
      sayQueue: vi.fn(),
      setBoxFocus: vi.fn(),
    };

    // Board in another project (Atlas) switches project, picks board, sets Map mode, clears selection
    travelToStop(boardHistoryStop('b-ops', 'map'), false, ctx);
    expect(pickProject).toHaveBeenCalledWith('Atlas');
    expect(pickBoard).toHaveBeenCalledWith('b-ops');
    expect(setCanvasMode).toHaveBeenCalledWith('working-set');
    expect(setView).toHaveBeenCalledWith('canvas');
    expect(clearCanvasSelection).toHaveBeenCalledTimes(1);

    // Board with selected session restores Canvas/Map mode and focuses that session card
    travelToStop(boardHistoryStop('b-sec', 'canvas', kestrel.key), false, ctx);
    expect(pickBoard).toHaveBeenLastCalledWith('b-sec');
    expect(setCanvasMode).toHaveBeenLastCalledWith('board');
    expect(focusCanvas).toHaveBeenCalledWith(`session:${kestrel.key}`);
    expect(setCanvasSelection).toHaveBeenLastCalledWith(
      expect.objectContaining({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: kestrel.key }) }),
    );
  });
});
