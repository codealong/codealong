// @vitest-environment jsdom
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { act, engine, settle } from '../testing/dom';
import * as fx from '../testing/fixtures';
import type { Removal } from '../types';
import { CleanUpListDialog } from './CleanUpListDialog';

// What Clean up worktrees… tells the window it did, for its toast.

const removal = (over: Partial<Removal>): Removal => ({ removed: true, message: '', steps: [], noted: false, ...over });
const old = (id: string) => fx.lane({ id, path: id, callsign: id.slice(3), origin: 'claude-app', cleanup: { ok: true }, lastActivity: fx.NOW - 60 * 86_400_000 });

let root: Root;
let did: string[] = [];
beforeEach(() => {
  did = [];
  root = createRoot(document.body.appendChild(document.createElement('div')));
});
afterEach(() => act(() => root.unmount()));

/** Removes every worktree of `ids`, each answered as `went` has it. */
async function cleanUp(went: Record<string, Removal>) {
  engine.answer('remove_worktree', ({ laneId, dryRun }: Record<string, unknown>) => (dryRun ? removal({ message: 'It can go.' }) : went[laneId as string]));
  act(() => root.render(<CleanUpListDialog lanes={Object.keys(went).map(old)} now={fx.NOW} onClose={() => did.push('closed')} onDone={(m, wrong) => did.push(`${wrong ? 'error' : 'info'}: ${m}`)} />));
  await settle();
  act(() => [...document.querySelectorAll<HTMLButtonElement>('button')].find((b) => /^Remove/.test(b.textContent ?? ''))?.click());
  await settle();
}

describe('what cleaning up worktrees came to', () => {
  it('is news when they went', async () => {
    await cleanUp({ '/r/atlas': removal({ message: 'Removed atlas.' }) });
    expect(did).toEqual(['info: Removed atlas.', 'closed']);
  });

  it('is that something went wrong when one went but its teardown failed, with the dialog gone', async () => {
    await cleanUp({ '/r/atlas': removal({ noted: true, message: 'Removed atlas through the repo’s WorktreeRemove hook, which failed, though: port 3000 still taken.' }) });
    expect(did).toEqual(['error: Removed atlas through the repo’s WorktreeRemove hook, which failed, though: port 3000 still taken.', 'closed']);
  });

  it('is that something went wrong when the only one stayed', async () => {
    await cleanUp({ '/r/atlas': removal({ removed: false, message: 'atlas has changes that aren’t committed.' }) });
    expect(did).toEqual(['error: atlas has changes that aren’t committed.']);
  });

  it('is news of the ones that went, with the dialog up on the one that stayed', async () => {
    await cleanUp({ '/r/atlas': removal({}), '/r/kestrel': removal({ removed: false, message: 'kestrel has changes that aren’t committed.' }) });
    expect(did).toEqual(['info: Removed 1 worktree.']);
    expect(document.body.textContent).toContain('kestrel has changes that aren’t committed.');
  });
});
