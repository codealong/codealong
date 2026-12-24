// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, engine, mountHook, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { archivedToastTarget, Toasts, useToasts, type Archived, type ToastState } from './Toasts';

globalThis.ResizeObserver ??= class {
  observe() {}
  unobserve() {}
  disconnect() {}
};

describe('archivedToastTarget', () => {
  it('prefers the acting session when an agent marked another done or archived a batch', () => {
    expect(archivedToastTarget({ keys: ['claude:a:child'], by: 'claude:a:parent', title: 'Word OK response' })).toBe('claude:a:parent');
    expect(archivedToastTarget({ keys: ['claude:a:one', 'claude:a:two'], by: 'claude:a:parent', title: 'One' })).toBe('claude:a:parent');
  });

  it('falls back to the single archived session, and none for a user batch', () => {
    expect(archivedToastTarget({ keys: ['claude:a:only'], title: 'Only' })).toBe('claude:a:only');
    expect(archivedToastTarget({ keys: ['claude:a:one', 'claude:a:two'], title: 'One' })).toBeNull();
  });
});

describe('a plain toast', () => {
  let state!: ToastState;
  let container: HTMLElement;
  let root: Root;
  const Host = () => {
    state = useToasts();
    return createElement(Toasts, { state, onUnarchive: () => {} });
  };
  const toast = () => container.querySelector('.ca-toast');
  const drawn = () => toast()?.querySelector('.ca-icon')?.innerHTML;
  beforeEach(async () => {
    container = document.body.appendChild(document.createElement('div'));
    root = createRoot(container);
    act(() => root.render(createElement(Host)));
    await settle();
  });
  afterEach(() => {
    act(() => root.unmount());
    container.remove();
  });

  it('is marked as wrong only when something went wrong', () => {
    act(() => state.report.error('That project is gone.'));
    expect(toast()?.textContent).toBe('That project is gone.');
    expect(toast()?.classList.contains('is-error')).toBe(true);
    const alert = drawn();

    act(() => state.report.info('Copied the path.'));
    expect(toast()?.textContent).toBe('Copied the path.');
    expect(toast()?.classList.contains('is-error')).toBe(false);
    expect(drawn()).toBeTruthy();
    expect(drawn()).not.toBe(alert);

    // What a hook says with no word on how it went is what a call was refused with.
    act(() => state.setToast('It’s signed out.'));
    expect(toast()?.classList.contains('is-error')).toBe(true);
    act(() => (toast() as HTMLElement).click());
    expect(toast()).toBeNull();
  });

  it('says what a start from the quick panel came to as news', () => {
    act(() => engine.emit('quick-start', { phase: 'end', id: 1, key: null, message: 'Saved “Triage” as a todo in Northwind.' }));
    expect(toast()?.textContent).toBe('Saved “Triage” as a todo in Northwind.');
    expect(toast()?.classList.contains('is-error')).toBe(false);
  });

  it('shows nothing when there’s nothing to say', () => {
    act(() => state.report.info(''));
    expect(toast()).toBeNull();
  });
});

describe('useToasts agent-done events', () => {
  it('keeps the acting session key when agent-done sends one', async () => {
    const mounted = mountHook(() => useToasts());
    await settle();
    act(() => {
      engine.emit('agent-done', {
        key: 'claude:a:child',
        by: 'claude:a:parent',
        title: 'Helper run',
        message: '“Main” marked “Helper run” done: it’s archived.',
      });
    });
    expect(mounted.current.archived).toEqual({
      keys: ['claude:a:child'],
      by: 'claude:a:parent',
      title: 'Helper run',
      message: '“Main” marked “Helper run” done: it’s archived.',
    });
  });

  it('opens the acting session on click and passes every archived key to Undo without opening', async () => {
    const onUnarchive = vi.fn();
    const onOpenSession = vi.fn();
    let captured: Archived | null = null;
    function Host() {
      const state = useToasts();
      captured = state.archived;
      return createElement(Toasts, { state, onUnarchive, onOpenSession });
    }
    const container = document.body.appendChild(document.createElement('div'));
    const root = createRoot(container);
    act(() => root.render(createElement(Host)));
    await settle();

    act(() => {
      engine.emit('agent-done', {
        key: 'claude:a:one',
        keys: ['claude:a:one', 'claude:a:two', 'claude:a:three'],
        by: 'claude:a:cleanup',
        title: 'Old cleanup 1',
        message: '“Cleanup review” archived 3 sessions.',
      });
    });

    expect(captured).toEqual({
      keys: ['claude:a:one', 'claude:a:two', 'claude:a:three'],
      by: 'claude:a:cleanup',
      title: 'Old cleanup 1',
      message: '“Cleanup review” archived 3 sessions.',
    });
    expect(container.textContent).toContain('“Cleanup review” archived 3 sessions.');

    const open = container.querySelector('button.ca-toast-open') as HTMLButtonElement | null;
    expect(open).not.toBeNull();
    act(() => open!.click());
    expect(onOpenSession).toHaveBeenCalledTimes(1);
    expect(onOpenSession).toHaveBeenCalledWith('claude:a:cleanup');
    expect(onUnarchive).not.toHaveBeenCalled();
    // Clicking to inspect the session keeps the toast so Undo stays reachable.
    expect(captured).not.toBeNull();

    const undo = container.querySelector('button.ca-toast-action') as HTMLButtonElement | null;
    expect(undo?.textContent).toBe('Undo');
    act(() => undo!.click());
    expect(onUnarchive).toHaveBeenCalledWith({
      keys: ['claude:a:one', 'claude:a:two', 'claude:a:three'],
      by: 'claude:a:cleanup',
      title: 'Old cleanup 1',
      message: '“Cleanup review” archived 3 sessions.',
    });
    expect(onOpenSession).toHaveBeenCalledTimes(1);
    expect(captured).toBeNull();
    act(() => root.unmount());
    container.remove();
  });

  it('opens a single user-archived session on click, and leaves a user batch non-clickable', async () => {
    const onUnarchive = vi.fn();
    const onOpenSession = vi.fn();
    let setArchived!: (a: Archived | null) => void;
    function Host() {
      const state = useToasts();
      setArchived = state.setArchived;
      return createElement(Toasts, { state, onUnarchive, onOpenSession });
    }
    const container = document.body.appendChild(document.createElement('div'));
    const root = createRoot(container);
    act(() => root.render(createElement(Host)));
    await settle();

    act(() => setArchived({ keys: ['claude:a:solo'], title: 'Solo work' }));
    const open = container.querySelector('button.ca-toast-open') as HTMLButtonElement | null;
    expect(open).not.toBeNull();
    act(() => open!.click());
    expect(onOpenSession).toHaveBeenCalledWith('claude:a:solo');

    act(() => setArchived({ keys: ['claude:a:one', 'claude:a:two'], title: 'One', message: 'Archived 2 sessions.' }));
    expect(container.querySelector('button.ca-toast-open')).toBeNull();
    expect(container.querySelector('button.ca-toast-action')?.textContent).toBe('Undo');

    act(() => root.unmount());
    container.remove();
  });
});
