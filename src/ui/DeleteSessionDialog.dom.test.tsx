// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { Session } from '../types';
import { DeleteSessionDialog } from './DeleteSessionDialog';

function open(session: Session, answer: (args: { key: string; stop: boolean }) => unknown) {
  engine.answer('session_delete', answer);
  const onClose = vi.fn();
  const onDone = vi.fn();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<DeleteSessionDialog session={session} onClose={onClose} onDone={onDone} />));
  const button = (label: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  return { root, button, onClose, onDone };
}

describe('DeleteSessionDialog', () => {
  const session = fx.session({ key: 'claude:claude:a1', harness: 'claude', title: 'Fix the login flake', status: 'working', ownWorktree: '/Users/me/projects/northwind-app/.claude/worktrees/brave-otter' });

  it('says what goes for good, leaves Cancel under the cursor, and deletes once told', async () => {
    const { button, onClose, onDone, root } = open(session, () => ({ done: true, message: 'Deleted “Fix the login flake”: its turn is stopped. Claude Code’s record of it is deleted.', at: null }));
    const text = document.body.textContent ?? '';
    expect(text).toContain('Delete “Fix the login flake”?');
    expect(text).toContain('deleted from Claude Code and from Codealong for good');
    expect(text).toContain('What it’s doing now stops.');
    expect(text).toContain('the worktree made for it goes unless something in it would be lost');
    // Return or a click by habit lands on Cancel, not on Delete.
    expect(document.activeElement).toBe(button('Cancel'));
    expect(engine.sent('session_delete')).toEqual([]);
    act(() => button('Delete')?.click());
    await settle();
    expect(engine.sent('session_delete')).toEqual([{ key: 'claude:claude:a1', stop: true }]);
    expect(onDone).toHaveBeenCalledWith(expect.stringContaining('Claude Code’s record of it is deleted'));
    expect(onClose).not.toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('stays open saying why when the session is still running, nothing of it deleted', async () => {
    const { button, onDone, root } = open(session, () => ({ done: false, message: '“Fix the login flake” is still running, so nothing of it is deleted. Its terminal didn’t close.', at: null }));
    act(() => button('Delete')?.click());
    await settle();
    expect(document.body.textContent).toContain('is still running, so nothing of it is deleted');
    expect(onDone).not.toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('stays open saying why when it isn’t deleted', async () => {
    const { button, onDone, root } = open({ ...session, status: 'idle', ownWorktree: null }, () => {
      throw new Error('Delete a session in Codealong on the machine it runs on.');
    });
    expect(document.body.textContent).not.toContain('What it’s doing now stops.');
    act(() => button('Delete')?.click());
    await settle();
    expect(document.body.textContent).toContain('on the machine it runs on');
    expect(onDone).not.toHaveBeenCalled();
    expect(button('Delete')?.disabled).toBe(false);
    act(() => root.unmount());
  });
});
