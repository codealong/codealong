// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { act, settle } from '../testing/dom';
import { createElement } from 'react';
import { createRoot } from 'react-dom/client';
import { CodeBlock } from './CopyButton';
import { RunContext, type RunPlace } from './RunButton';

describe('RunButton and CodeBlock click behavior', () => {
  function mount(place: RunPlace, run: { folder?: string; session?: boolean; ifCommands?: boolean } = {}) {
    const host = document.body.appendChild(document.createElement('div'));
    const root = createRoot(host);
    act(() => {
      root.render(
        createElement(
          RunContext.Provider,
          { value: place },
          createElement(CodeBlock, { text: 'echo hi', run }),
        ),
      );
    });
    const btn = host.querySelector('button[aria-label^="Run "]') as HTMLButtonElement;
    return {
      btn,
      unmount: () => {
        act(() => root.unmount());
        host.remove();
      },
    };
  }

  it('sends freshFolder on normal click and sets fresh=true on Option-click when reusing a runner', async () => {
    const spy = vi.fn<RunPlace['run']>(async () => 'Running');
    const place: RunPlace = { folder: '/tmp/deleted-dir', freshFolder: '/p/worktree', own: true, reusing: true, terminal: 'Ghostty', run: spy };
    const { btn, unmount } = mount(place);

    act(() => {
      btn.dispatchEvent(new MouseEvent('click', { bubbles: true, altKey: false }));
    });
    await settle();
    expect(spy).toHaveBeenLastCalledWith('echo hi', '/p/worktree', true, false);

    act(() => {
      btn.dispatchEvent(new MouseEvent('click', { bubbles: true, altKey: true }));
    });
    await settle();
    expect(spy).toHaveBeenLastCalledWith('echo hi', '/p/worktree', true, true);
    unmount();
  });

  it('forces a fresh tab in run.folder when a tool call ran in a different folder', async () => {
    const spy = vi.fn<RunPlace['run']>(async () => 'Running');
    const place: RunPlace = { folder: '/p/main', freshFolder: '/p/worktree', own: true, reusing: true, terminal: 'Ghostty', run: spy };
    const { btn, unmount } = mount(place, { folder: '/p/other-repo' });

    act(() => {
      btn.dispatchEvent(new MouseEvent('click', { bubbles: true, altKey: false }));
    });
    await settle();
    expect(spy).toHaveBeenLastCalledWith('echo hi', '/p/other-repo', true, true);
    unmount();
  });

  it('preserves explicit run.folder as fallback even when it matches the idle runner folder', async () => {
    const spy = vi.fn<RunPlace['run']>(async () => 'Running');
    const place: RunPlace = { folder: '/p/other-repo', freshFolder: '/p/worktree', own: true, reusing: true, terminal: 'Ghostty', run: spy };
    const { btn, unmount } = mount(place, { folder: '/p/other-repo' });

    act(() => {
      btn.dispatchEvent(new MouseEvent('click', { bubbles: true, altKey: false }));
    });
    await settle();
    expect(spy).toHaveBeenLastCalledWith('echo hi', '/p/other-repo', true, false);

    act(() => {
      btn.dispatchEvent(new MouseEvent('click', { bubbles: true, altKey: true }));
    });
    await settle();
    expect(spy).toHaveBeenLastCalledWith('echo hi', '/p/other-repo', true, true);
    unmount();
  });
});
