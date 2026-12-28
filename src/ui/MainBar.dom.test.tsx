// @vitest-environment jsdom
import '../testing/dom';
import { act } from 'react';
import { createRoot } from 'react-dom/client';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as fx from '../testing/fixtures';
import type { Board } from '../types';
import { MainBar } from './MainBar';

let cleanup: (() => void) | null = null;
afterEach(() => {
  cleanup?.();
  cleanup = null;
});

function mount(board: Board) {
  const on = { onNew: vi.fn(), onPanel: vi.fn() };
  const host = document.body.appendChild(document.createElement('div'));
  const root = createRoot(host);
  cleanup = () => {
    act(() => root.unmount());
    host.remove();
  };
  act(() =>
    root.render(
      <MainBar
        board={board}
        elsewhere={[]}
        now={1_750_000_000_000}
        sideCollapsed={false}
        onToggleSidebar={() => {}}
        history={{ back: null, forward: null }}
        historyTitle={(_to, word) => word}
        onTravel={() => {}}
        switcher={null}
        onQuick={() => {}}
        onShowListening={() => {}}
        onMeetings={() => {}}
        barPlace="off"
        onBarPlace={() => {}}
        pickedTodos={0}
        todoSelected={false}
        {...on}
      />,
    ),
  );
  return { on, button: (label: string) => host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`) };
}

describe('General chat in the title bar', () => {
  it('opens a chat, and says the shortcut that does it from any app', () => {
    const { on, button } = mount(fx.board({ chatShortcut: "Option+Cmd+'" }));
    const chat = button('General chat');
    expect(chat?.title).toMatch(/\(⌥⌘'\)$/);
    act(() => chat?.click());
    expect(on.onPanel.mock.calls).toEqual([['chat']]);
    expect(on.onNew).not.toHaveBeenCalled();
  });

  it('names no shortcut when it’s turned off', () => {
    expect(mount(fx.board({ chatShortcut: '' })).button('General chat')?.title).not.toContain('(');
  });
});
