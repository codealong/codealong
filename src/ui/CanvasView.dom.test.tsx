// @vitest-environment jsdom
import { afterEach, describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act } from '../testing/dom';
import * as fx from '../testing/fixtures';
import { emptyDoc, entitiesOf, refId, type CanvasDoc, type OnBoard, type RefItem } from '../canvas/model';
import type { MenuSpec } from '../contextMenu';

const showContextMenuMock = vi.fn<(...args: unknown[]) => Promise<void>>(() => Promise.resolve());

vi.mock('../contextMenu', () => ({
  showContextMenu: (...args: unknown[]) => showContextMenuMock(...args),
}));

import { CanvasView } from './CanvasView';

function mountCanvas(menuFor: (it: RefItem) => MenuSpec | Promise<MenuSpec>) {
  if (typeof globalThis.ResizeObserver === 'undefined') {
    globalThis.ResizeObserver = class {
      observe() {}
      unobserve() {}
      disconnect() {}
    };
  }
  if (typeof window.matchMedia !== 'function') {
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      value: () => ({ matches: false, addEventListener() {}, removeEventListener() {} }),
    });
  }
  const el = document.body.appendChild(document.createElement('div'));
  Object.defineProperty(el, 'clientWidth', { value: 1000, configurable: true });
  Object.defineProperty(el, 'clientHeight', { value: 700, configurable: true });
  const key = 'claude:claude:arch-1';
  const id = refId('session', key);
  const doc: CanvasDoc = {
    ...emptyDoc(),
    camera: { x: 0, y: 0, zoom: 1 },
    items: [{ kind: 'ref', ref: 'session', key, x: 100, y: 80 }],
  };
  const holds: OnBoard = { shows: new Set([id]), has: (x) => x === id, removed: new Set() };
  const entities = entitiesOf(null, [], [], () => true);
  const root = createRoot(el);
  act(() => {
    root.render(
      <CanvasView
        doc={doc}
        update={vi.fn()}
        entities={entities}
        holds={holds}
        onTakeOff={vi.fn()}
        onPutOn={vi.fn()}
        onSettings={vi.fn()}
        labels={new Map()}
        todos={[]}
        now={fx.NOW}
        terminal="Ghostty"
        theme="light"
        project="Demo"
        focus={null}
        onOpen={vi.fn()}
        onShowPr={vi.fn()}
        menuFor={menuFor}
        onToast={vi.fn()}
        onUndo={vi.fn()}
        keys={{ current: () => false }}
        query=""
        filtering={false}
        matches={() => true}
        fitMatches={0}
        onSelect={vi.fn()}
      />,
    );
  });
  const canvasRoot = el.querySelector<HTMLElement>('.ca-cv')!;
  canvasRoot.getBoundingClientRect = () => ({
    left: 0,
    top: 0,
    right: 1000,
    bottom: 700,
    width: 1000,
    height: 700,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });
  return { el, root, canvasRoot };
}

describe('CanvasView deferred context menu', () => {
  afterEach(() => {
    showContextMenuMock.mockClear();
    document.body.innerHTML = '';
  });

  it('anchors a resolved deferred context menu to the original click coordinates', async () => {
    let resolveMenu!: (spec: MenuSpec) => void;
    const { root } = mountCanvas(() => new Promise<MenuSpec>((r) => { resolveMenu = r; }));
    const canvasRoot = document.querySelector<HTMLElement>('.ca-cv')!;

    act(() => {
      canvasRoot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 150, clientY: 110 }));
    });
    expect(showContextMenuMock).not.toHaveBeenCalled();

    await act(async () => {
      resolveMenu([{ label: 'Unarchive', run: vi.fn() }]);
      await Promise.resolve();
    });

    expect(showContextMenuMock).toHaveBeenCalledTimes(1);
    const [spec, at] = showContextMenuMock.mock.calls[0] as [MenuSpec, { x: number; y: number } | undefined];
    expect(spec.map((x) => (x === 'separator' ? '---' : x.label))).toEqual(['Unarchive', '---', 'Remove from board']);
    expect(at).toEqual({ x: 150, y: 110 });
    act(() => root.unmount());
  });

  it('cancels a pending deferred context menu on pointerdown elsewhere or unmount', async () => {
    let resolveFirst!: (spec: MenuSpec) => void;
    const first = mountCanvas(() => new Promise<MenuSpec>((r) => { resolveFirst = r; }));

    act(() => {
      first.canvasRoot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 150, clientY: 110 }));
    });
    // Left-click anywhere while lookup is pending cancels the stale menu.
    act(() => {
      window.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 0 }));
    });
    await act(async () => {
      resolveFirst([{ label: 'Stale', run: vi.fn() }]);
      await Promise.resolve();
    });
    expect(showContextMenuMock).not.toHaveBeenCalled();
    act(() => first.root.unmount());

    // Right-click elsewhere (e.g. sidebar or toolbar) while lookup is pending also cancels the stale menu.
    let resolveRight!: (spec: MenuSpec) => void;
    const right = mountCanvas(() => new Promise<MenuSpec>((r) => { resolveRight = r; }));
    act(() => {
      right.canvasRoot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 150, clientY: 110 }));
    });
    act(() => {
      window.dispatchEvent(new MouseEvent('pointerdown', { bubbles: true, button: 2 }));
    });
    await act(async () => {
      resolveRight([{ label: 'Stale right-click', run: vi.fn() }]);
      await Promise.resolve();
    });
    expect(showContextMenuMock).not.toHaveBeenCalled();
    act(() => right.root.unmount());

    // Unmounting CanvasView while lookup is pending also cancels the stale menu.
    let resolveSecond!: (spec: MenuSpec) => void;
    const second = mountCanvas(() => new Promise<MenuSpec>((r) => { resolveSecond = r; }));
    act(() => {
      second.canvasRoot.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 150, clientY: 110 }));
    });
    act(() => second.root.unmount());
    await act(async () => {
      resolveSecond([{ label: 'Unmounted', run: vi.fn() }]);
      await Promise.resolve();
    });
    expect(showContextMenuMock).not.toHaveBeenCalled();
  });
});
