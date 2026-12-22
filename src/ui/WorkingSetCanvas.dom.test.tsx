// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import type { BoardDoc } from '../boards/model';
import type { ScheduleItem } from '../types';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { emptyDoc, entitiesOf, refId, type CanvasDoc, type OnBoard } from '../canvas/model';
import type { SelectionControl } from '../canvas/selection';
import { WorkingSetCanvas } from './WorkingSetCanvas';

describe('WorkingSetCanvas', () => {
  it('renders clustered cards, hops through actionable items on Tab, toggles spotlight and shelves with undo', () => {
    window.localStorage.clear();
    const el = document.body.appendChild(document.createElement('div'));
    Object.defineProperty(el, 'clientWidth', { value: 1200, configurable: true });
    Object.defineProperty(el, 'clientHeight', { value: 800, configurable: true });
    const root = createRoot(el);

    const s1 = fx.session({
      key: 'claude:a:1111aaaa',
      id: '1111aaaa',
      title: 'Kestrel rollout publish',
      status: 'needs',
      need: 'approval',
      insight: { note: 'Run publish script after approval.' },
    });
    const s2 = fx.session({
      key: 'claude:a:2222bbbb',
      id: '2222bbbb',
      title: 'Kestrel rollout verification',
      status: 'working',
      insight: { note: 'Waiting on 1111aaaa approval to verify.' },
    });
    const entities = entitiesOf(null, [fx.lane({ id: 'l1', repo: 'atlas', sessions: [s1, s2] })], [], () => true);

    const onSelect = vi.fn();
    const onUndo = vi.fn();
    const keys = { current: (_e: KeyboardEvent) => false };
    const selectionControl = { current: null as SelectionControl | null };

    act(() =>
      root.render(
        <WorkingSetCanvas
          entities={entities}
          schedules={[]}
          prs={[]}
          todos={[]}
          labels={new Map()}
          now={fx.NOW}
          project="Demo"
          query=""
          onSelect={onSelect}
          selectionControl={selectionControl}
          onOpen={vi.fn()}
          menuFor={() => []}
          onToast={vi.fn()}
          onUndo={onUndo}
          keys={keys}
        />,
      ),
    );

    // Both sessions render via unified CardFace (detail="rich") inside one auto-clustered halo
    expect(el.querySelectorAll('.ca-ws-card.ca-cv-card.is-rich').length).toBe(2);
    expect(el.querySelectorAll('.ca-ws-cluster').length).toBe(1);
    expect(el.querySelector('.ca-cv-beacon.tier-urgent')?.textContent).toBe('Approve');

    // Tab jumps straight to the actionable session and notifies MainPanel via onSelect
    act(() => {
      keys.current(new KeyboardEvent('keydown', { key: 'Tab' }));
    });
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s1.key }) });

    // Cmd/Shift-clicking a second card builds a multi-selection batch for SessionPickPanel, and
    // PickPanel's deselect/selectOnly controls update the map selection directly.
    const card2 = el.querySelector<HTMLElement>(`[data-ws-node="${refId('session', s2.key)}"]`);
    act(() => {
      card2?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, shiftKey: true }));
      card2?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1, shiftKey: true }));
    });
    expect(el.querySelectorAll('.ca-ws-card.is-selected').length).toBe(2);
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'sessions', keys: [s1.key, s2.key] });

    act(() => selectionControl.current?.deselect(refId('session', s2.key)));
    expect(el.querySelectorAll('.ca-ws-card.is-selected').length).toBe(1);
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s1.key }) });

    // Active edge labels render in the top overlay layer AFTER all cards so cards never cover them
    const labelLayer = el.querySelector('.ca-ws-labels');
    const edgeLabels = el.querySelectorAll('.ca-ws-edge-label');
    const lastCard = el.querySelectorAll('.ca-ws-card')[1];
    expect(edgeLabels.length).toBeGreaterThan(0);
    expect(edgeLabels[0]?.textContent).toBe('refs');
    expect(labelLayer && lastCard && !!(lastCard.compareDocumentPosition(labelLayer) & Node.DOCUMENT_POSITION_FOLLOWING)).toBe(true);

    // Action-only spotlight fades the non-actionable working card
    const spotlight = el.querySelector<HTMLButtonElement>('.ca-ws-pill');
    act(() => spotlight?.click());
    const workingCard = el.querySelector<HTMLElement>(`[data-ws-node="${refId('session', s2.key)}"]`);
    expect(workingCard?.classList.contains('is-faded')).toBe(true);

    // Shelving a card removes it and offers undo
    const shelveBtn = el.querySelector<HTMLButtonElement>(`[data-ws-node="${refId('session', s1.key)}"] .ca-cv-shelve`);
    act(() => shelveBtn?.click());
    expect(el.querySelectorAll('.ca-ws-card').length).toBe(1);
    expect(onUndo).toHaveBeenCalledTimes(1);

    // Running undo restores the shelved card
    const undoFn = onUndo.mock.calls[0][1] as () => void;
    act(() => undoFn());
    expect(el.querySelectorAll('.ca-ws-card').length).toBe(2);

    act(() => root.unmount());
    el.remove();
  });

  it('places the labels again as the map zooms, at their own size and never one on another', () => {
    window.localStorage.clear();
    const el = document.body.appendChild(document.createElement('div'));
    Object.defineProperty(el, 'clientWidth', { value: 1200, configurable: true });
    Object.defineProperty(el, 'clientHeight', { value: 800, configurable: true });
    const root = createRoot(el);
    // One worktree's sessions are each joined to the others: the selected one has several labels.
    const sessions = ['a', 'b', 'c', 'd', 'e'].map((id) => fx.session({ key: `claude:a:${id}`, id, title: `Kestrel ${id}`, status: 'working' }));
    const entities = entitiesOf(null, [fx.lane({ id: 'l1', repo: 'atlas', branch: 'kestrel', sessions })], [], () => true);
    act(() =>
      root.render(
        <WorkingSetCanvas
          entities={entities}
          schedules={[]}
          prs={[]}
          todos={[]}
          labels={new Map()}
          now={fx.NOW}
          project="Demo"
          query=""
          onSelect={vi.fn()}
          onOpen={vi.fn()}
          menuFor={() => []}
          onToast={vi.fn()}
          onUndo={vi.fn()}
          keys={{ current: (_e: KeyboardEvent) => false }}
        />,
      ),
    );
    const card = el.querySelector<HTMLElement>('.ca-ws-card');
    act(() => {
      card?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      card?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    // Where each label is on screen, by the transform it's drawn with: jsdom lays nothing out, so
    // the map doesn't fit itself either, and is at 100% until it's zoomed.
    const drawn = () => {
      const zoom = Number(el.querySelector<HTMLElement>('.ca-ws-world')?.style.getPropertyValue('--z')) || 1;
      return [...el.querySelectorAll<HTMLElement>('.ca-ws-edge-label')].map((l) => {
        const [, x, y, scale] = /^translate\((\S+)px, (\S+)px\).* scale\((\S+)\)$/.exec(l.style.transform)!.map(Number);
        return { x: x * zoom, y: y * zoom, h: 20 * scale * zoom, w: 80 * scale * zoom, zoom };
      });
    };
    const zoomOut = el.querySelector<HTMLButtonElement>('[aria-label="Zoom out"]');
    for (let i = 0; i < 12; i++) {
      const at = drawn();
      expect(at.length).toBeGreaterThan(2);
      at.forEach((a, n) => {
        expect(a.h).toBeCloseTo(20 * Math.max(1, a.zoom), 0);
        for (const b of at.slice(n + 1)) expect(Math.abs(a.x - b.x) < a.w && Math.abs(a.y - b.y) < a.h, `labels apart at ${a.zoom}`).toBe(false);
      });
      act(() => zoomOut?.click());
    }
    expect(drawn()[0].zoom).toBeCloseTo(0.25);

    act(() => root.unmount());
    el.remove();
  });

  it('persists shelve/undo through board ops and cluster renames inside CanvasDoc.map', () => {
    window.localStorage.clear();
    const el = document.body.appendChild(document.createElement('div'));
    Object.defineProperty(el, 'clientWidth', { value: 1200, configurable: true });
    Object.defineProperty(el, 'clientHeight', { value: 800, configurable: true });
    const root = createRoot(el);

    const s1 = fx.session({ key: 'claude:a:aaaa1111', id: 'aaaa1111', title: 'Northwind rollout', status: 'needs', need: 'approval' });
    const s2 = fx.session({ key: 'claude:a:bbbb2222', id: 'bbbb2222', title: 'Northwind check', status: 'working', insight: { note: 'Depends on aaaa1111.' } });
    const entities = entitiesOf(null, [fx.lane({ id: 'l1', repo: 'atlas', sessions: [s1, s2] })], [], () => true);

    const board: BoardDoc = { id: 'b-nw', name: 'Northwind', project: 'Northwind', rule: {}, added: [], removed: [] };
    let doc: CanvasDoc = emptyDoc();
    const update = vi.fn((fn: (d: CanvasDoc) => CanvasDoc) => {
      doc = fn(doc);
    });
    const onTakeOff = vi.fn();
    const onPutOn = vi.fn();
    const onUndo = vi.fn();
    const keys = { current: (_e: KeyboardEvent) => false };

    const renderWith = (d: CanvasDoc) =>
      act(() =>
        root.render(
          <WorkingSetCanvas
            board={board}
            doc={d}
            update={update}
            holds={{ shows: new Set([refId('session', s1.key), refId('session', s2.key)]), has: () => true, removed: new Set() }}
            onTakeOff={onTakeOff}
            onPutOn={onPutOn}
            entities={entities}
            schedules={[]}
            prs={[]}
            todos={[]}
            labels={new Map()}
            now={fx.NOW}
            project="Demo"
            query=""
            onSelect={vi.fn()}
            onOpen={vi.fn()}
            menuFor={() => []}
            onToast={vi.fn()}
            onUndo={onUndo}
            keys={keys}
          />,
        ),
      );

    renderWith(doc);
    expect(el.querySelectorAll('.ca-ws-card').length).toBe(2);

    // Shelving delegates to onTakeOff (board_op: remove), and Undo delegates to onPutOn (board_op: add)
    const shelveBtn = el.querySelector<HTMLButtonElement>(`[data-ws-node="${refId('session', s1.key)}"] .ca-cv-shelve`);
    act(() => shelveBtn?.click());
    expect(onTakeOff).toHaveBeenCalledWith([refId('session', s1.key)]);
    const undoFn = onUndo.mock.calls[0][1] as () => void;
    act(() => undoFn());
    expect(onPutOn).toHaveBeenCalledWith([refId('session', s1.key)]);

    // Select all (Cmd+A) + Backspace shelves both sessions in one batch op with one undo
    act(() => {
      keys.current(new KeyboardEvent('keydown', { key: 'a', metaKey: true }));
    });
    expect(el.querySelectorAll('.ca-ws-card.is-selected').length).toBe(2);
    act(() => {
      keys.current(new KeyboardEvent('keydown', { key: 'Backspace' }));
    });
    expect(onTakeOff).toHaveBeenLastCalledWith([refId('session', s1.key), refId('session', s2.key)]);

    // Double-clicking a cluster header renames it into doc.map (not localStorage)
    const head = el.querySelector<HTMLElement>('.ca-ws-cluster-head');
    act(() => {
      head?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    });
    const input = el.querySelector<HTMLInputElement>('.ca-ws-cluster-input');
    expect(input).toBeTruthy();
    if (input) {
      act(() => {
        input.focus();
        input.value = 'Northwind Rollout';
        input.blur();
      });
    }
    expect(update).toHaveBeenCalled();
    expect(Object.values(doc.map?.groupNames ?? {})).toContain('Northwind Rollout');
    renderWith(doc);
    expect(el.querySelector('.ca-ws-cluster-title')?.textContent).toBe('Northwind Rollout');

    act(() => root.unmount());
    el.remove();
  });

  it('selects schedule hubs in-board on single click, opens Schedules on double click, and honors focus', () => {
    window.localStorage.clear();
    const el = document.body.appendChild(document.createElement('div'));
    Object.defineProperty(el, 'clientWidth', { value: 1200, configurable: true });
    Object.defineProperty(el, 'clientHeight', { value: 800, configurable: true });
    const root = createRoot(el);

    const s1 = fx.session({ key: 'claude:a:3333cccc', id: '3333cccc', title: 'Security check run', status: 'working' });
    const s2 = fx.session({ key: 'claude:a:4444dddd', id: '4444dddd', title: 'Audit follow-up', status: 'unread' });
    // Quiet old schedule run collapsed out of the working set (present in entities, omitted from nodeById).
    const collapsedRun = fx.session({ key: 'claude:a:5555eeee', id: '5555eeee', title: 'Old quiet run', status: 'idle', lastActivity: fx.NOW - 10 * 86_400_000 });
    const entities = entitiesOf(null, [fx.lane({ id: 'l1', repo: 'atlas', sessions: [s1, s2, collapsedRun] })], [], () => true);
    const schedule: ScheduleItem = {
      id: 'sched-sec',
      name: 'Nightly security scan',
      paused: false,
      when: { kind: 'time', rule: '0 9 * * *' },
      onlyIf: '',
      whenWords: 'Every day at 9am',
      nextAt: fx.NOW + 3600,
      run: { to: 'new', session: '', folder: '/repo', worktree: false, account: 'a', prompt: 'Run audit', freshAfter: '' },
      quiet: false,
      notes: false,
      overlap: 'skip',
      catchUp: 'skip',
      createdAt: fx.NOW - 3600,
      updatedAt: fx.NOW - 60,
      asked: 0,
      runs: [
        { at: fx.NOW - 60, why: 'schedule', outcome: 'started', said: '', session: s1.key },
        { at: fx.NOW - 120, why: 'schedule', outcome: 'started', said: '', session: s2.key },
        { at: fx.NOW - 10 * 86_400_000, why: 'schedule', outcome: 'started', said: '', session: collapsedRun.key },
      ],
    };

    const onSelect = vi.fn();
    const onShowSchedule = vi.fn();
    const onFocused = vi.fn();
    const selectionControl = { current: null as SelectionControl | null };
    const keys = { current: (_e: KeyboardEvent) => false };

    const board1: BoardDoc = { id: 'b-one', name: 'Board One', project: 'Demo', rule: {}, added: [], removed: [] };
    const board2: BoardDoc = { id: 'b-two', name: 'Board Two', project: 'Demo', rule: {}, added: [], removed: [] };
    const renderWith = (focus: { ids: string[]; n: number } | null, activeBoard: BoardDoc = board1, holds?: OnBoard) =>
      act(() =>
        root.render(
          <WorkingSetCanvas
            board={activeBoard}
            holds={holds}
            entities={entities}
            schedules={[schedule]}
            prs={[]}
            todos={[]}
            labels={new Map()}
            now={fx.NOW}
            project="Demo"
            query=""
            focus={focus}
            onFocused={onFocused}
            selectionControl={selectionControl}
            onSelect={onSelect}
            onOpen={vi.fn()}
            onShowSchedule={onShowSchedule}
            menuFor={() => []}
            onToast={vi.fn()}
            onUndo={vi.fn()}
            keys={keys}
          />,
        ),
      );

    renderWith(null);

    // SelectionControl.has reflects rendered nodes (omitting collapsed quiet runs so clicks fall back cleanly)
    expect(selectionControl.current?.has('schedule:sched-sec')).toBe(true);
    expect(selectionControl.current?.has(refId('session', s1.key))).toBe(true);
    expect(selectionControl.current?.has(refId('session', collapsedRun.key))).toBe(false);

    // Single-clicking a schedule hub selects it in-board instead of leaving for Schedules
    const hub = el.querySelector<HTMLElement>('[data-ws-node="schedule:sched-sec"]');
    expect(hub).toBeTruthy();
    act(() => {
      hub?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      hub?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    expect(hub?.classList.contains('is-selected')).toBe(true);
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'schedule', id: 'sched-sec' });
    expect(onShowSchedule).not.toHaveBeenCalled();

    // Double-clicking a schedule hub still jumps to the full Schedules view
    act(() => {
      hub?.dispatchEvent(new MouseEvent('dblclick', { bubbles: true }));
    });
    expect(onShowSchedule).toHaveBeenCalledWith('sched-sec');

    // Explicit focus selects the target card and notifies onFocused so callers consume it before remounts
    renderWith({ ids: [refId('session', s2.key)], n: 1 });
    expect(onFocused).toHaveBeenCalledWith(1);
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s2.key }) });

    // Silent clear (when opening a schedule that has no hub) clears .is-selected without clobbering the panel,
    // and Escape, empty-space click, and re-clicking the same session card all notify onSelect cleanly.
    const callsBeforeClear = onSelect.mock.calls.length;
    act(() => selectionControl.current?.clear(true));
    expect(el.querySelectorAll('.ca-ws-card.is-selected').length).toBe(0);
    expect(onSelect.mock.calls.length).toBe(callsBeforeClear);
    act(() => {
      keys.current(new KeyboardEvent('keydown', { key: 'Escape' }));
    });
    expect(onSelect).toHaveBeenLastCalledWith(null);

    const card2 = el.querySelector<HTMLElement>(`[data-ws-node="${refId('session', s2.key)}"]`);
    act(() => {
      card2?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      card2?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s2.key }) });

    // Empty-space click after clear(true) also emits onSelect(null) so an external schedule panel can be dismissed
    act(() => selectionControl.current?.clear(true));
    const wsEl = el.querySelector<HTMLElement>('.ca-ws');
    act(() => {
      wsEl?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1, clientX: 5, clientY: 5 }));
      wsEl?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1, clientX: 5, clientY: 5 }));
    });
    expect(onSelect).toHaveBeenLastCalledWith(null);

    // Plain board switch after clear(true) emits onSelect(null) to dismiss an external schedule panel
    act(() => {
      card2?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      card2?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    act(() => selectionControl.current?.clear(true));
    onSelect.mockClear();
    renderWith(null, board2);
    expect(onSelect).toHaveBeenCalledWith(null);

    // Switching boards WITH a simultaneous focus on an already-selected session (Back/Forward across boards)
    // keeps the card highlighted and does not emit onSelect(null) over the caller's selection.
    const card2OnB2 = el.querySelector<HTMLElement>(`[data-ws-node="${refId('session', s2.key)}"]`);
    act(() => {
      card2OnB2?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      card2OnB2?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    onSelect.mockClear();
    renderWith({ ids: [refId('session', s2.key)], n: 2 }, board1);
    expect(el.querySelector(`[data-ws-node="${refId('session', s2.key)}"]`)?.classList.contains('is-selected')).toBe(true);
    expect(onSelect).not.toHaveBeenCalledWith(null);

    // Switching between boards with DISJOINT cards while focusing a destination-only session never flashes onSelect(null).
    const holdsOnly = (key: string): OnBoard => {
      const id = refId('session', key);
      return { shows: new Set([id]), has: (cardId) => cardId === id, removed: new Set() };
    };
    renderWith(null, board1, holdsOnly(s1.key));
    const card1Only = el.querySelector<HTMLElement>(`[data-ws-node="${refId('session', s1.key)}"]`);
    act(() => {
      card1Only?.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, button: 0, pointerId: 1 }));
      card1Only?.dispatchEvent(new PointerEvent('pointerup', { bubbles: true, button: 0, pointerId: 1 }));
    });
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s1.key }) });
    onSelect.mockClear();
    renderWith({ ids: [refId('session', s2.key)], n: 3 }, board2, holdsOnly(s2.key));
    expect(onSelect).not.toHaveBeenCalledWith(null);
    expect(onSelect).toHaveBeenLastCalledWith({ kind: 'one', item: expect.objectContaining({ ref: 'session', key: s2.key }) });
    expect(el.querySelector(`[data-ws-node="${refId('session', s2.key)}"]`)?.classList.contains('is-selected')).toBe(true);

    // Remounting after focus was consumed (focus=null) does not spuriously re-select the old card
    act(() => root.unmount());
    const root2 = createRoot(el);
    onSelect.mockClear();
    act(() =>
      root2.render(
        <WorkingSetCanvas
          entities={entities}
          schedules={[schedule]}
          prs={[]}
          todos={[]}
          labels={new Map()}
          now={fx.NOW}
          project="Demo"
          query=""
          focus={null}
          onFocused={onFocused}
          selectionControl={selectionControl}
          onSelect={onSelect}
          onOpen={vi.fn()}
          onShowSchedule={onShowSchedule}
          menuFor={() => []}
          onToast={vi.fn()}
          onUndo={vi.fn()}
          keys={keys}
        />,
      ),
    );
    expect(el.querySelectorAll('.ca-ws-card.is-selected').length).toBe(0);
    expect(onSelect).toHaveBeenLastCalledWith(null);

    act(() => root2.unmount());
    el.remove();
  });
});
