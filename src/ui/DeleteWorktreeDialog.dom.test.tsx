// @vitest-environment jsdom
import { describe, expect, it, vi } from 'vitest';
import { createRoot } from 'react-dom/client';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { Removal } from '../types';
import { DeleteWorktreeDialog } from './DeleteWorktreeDialog';

const lane = fx.lane({ id: '/Users/me/projects/northwind-app/.claude/worktrees/brave-otter', callsign: 'brave-otter', branch: 'worktree-brave-otter', origin: 'claude-app', cleanup: { ok: false, why: '2 uncommitted files, 1 commit on no remote' } });

const DRY: Removal = {
  removed: true,
  message: 'Clean up keeps brave-otter: 2 uncommitted files, 1 commit on no remote.',
  steps: ['git -C ~/projects/northwind-app worktree remove --force ~/projects/northwind-app/.claude/worktrees/brave-otter', 'git -C ~/projects/northwind-app branch -D worktree-brave-otter'],
  noted: false,
  lost: { files: ['src/parser.ts', 'notes.txt'], fileCount: 2, commits: ['Try the faster parser'], commitCount: 1, stamp: 'abc123 2 1' },
};

function open(answer: (args: { dryRun: boolean; seen: string }) => Removal) {
  engine.answer('delete_worktree', answer);
  const onClose = vi.fn();
  const onDone = vi.fn();
  const el = document.body.appendChild(document.createElement('div'));
  const root = createRoot(el);
  act(() => root.render(<DeleteWorktreeDialog lane={lane} onClose={onClose} onDone={onDone} />));
  const button = (label: string) => [...document.querySelectorAll('button')].find((b) => b.textContent?.trim() === label);
  return { el, root, button, onClose, onDone };
}

describe('DeleteWorktreeDialog', () => {
  it('names what it would throw away, and deletes only as it was shown', async () => {
    const { button, onClose, onDone, root } = open(({ dryRun }) => (dryRun ? DRY : { removed: true, message: 'Deleted the worktree brave-otter, with 2 uncommitted files and 1 commit on no remote. Its branch, worktree-brave-otter, went too.', steps: [], noted: false }));
    await settle();
    const text = document.body.textContent ?? '';
    expect(text).toContain('src/parser.ts');
    expect(text).toContain('notes.txt');
    expect(text).toContain('Try the faster parser');
    expect(text).toContain('2 uncommitted files');
    expect(text).toContain('1 commit on no remote');
    expect(text).toContain('branch -D worktree-brave-otter');
    expect(engine.sent('delete_worktree')).toEqual([{ laneId: lane.id, dryRun: true, seen: '' }]);
    act(() => button('Delete worktree')?.click());
    await settle();
    expect(engine.sent('delete_worktree')[1]).toEqual({ laneId: lane.id, dryRun: false, seen: 'abc123 2 1' });
    expect(onDone).toHaveBeenCalledWith(expect.stringContaining('Deleted the worktree brave-otter'), false);
    expect(onClose).toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('says something went wrong of one that went but whose teardown failed', async () => {
    const { button, onClose, onDone, root } = open(({ dryRun }) => (dryRun ? DRY : { removed: true, message: 'Deleted the worktree brave-otter through the repo’s WorktreeRemove hook, which failed, though: port 3000 still taken.', steps: [], noted: true }));
    await settle();
    act(() => button('Delete worktree')?.click());
    await settle();
    expect(onDone).toHaveBeenCalledWith(expect.stringContaining('port 3000 still taken'), true);
    expect(onClose).toHaveBeenCalled();
    act(() => root.unmount());
  });

  it('says why one can’t be deleted, and offers nothing to press', async () => {
    const { button, root } = open(() => ({ removed: false, message: 'brave-otter can’t be deleted: a session is running in it.', steps: [], noted: false, lost: null }));
    await settle();
    expect(document.body.textContent).toContain('a session is running in it');
    expect(button('Delete worktree')?.disabled).toBe(true);
    act(() => root.unmount());
  });

  it('stays open saying why when its device turns the delete down', async () => {
    const { button, onClose, onDone, root } = open(({ dryRun }) => (dryRun ? DRY : { removed: false, message: 'brave-otter wasn’t deleted: it changed since you looked; look at it again.', steps: [], noted: false }));
    await settle();
    act(() => button('Delete worktree')?.click());
    await settle();
    expect(document.body.textContent).toContain('it changed since you looked');
    expect(onDone).not.toHaveBeenCalled();
    expect(onClose).not.toHaveBeenCalled();
    act(() => root.unmount());
  });
});
