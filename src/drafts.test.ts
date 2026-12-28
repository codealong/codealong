import { describe, expect, it, vi } from 'vitest';
import { addSpoken, addToDraft, answersDraft, draftChange, moveDraft, pruneDrafts, putBack, readAnswers, readDraft, returnQueued, returnQueuedLocked, sideDraft, saidAfter, writeDraft, writtenAnswers, type DraftLockManager, type DraftStorage } from './drafts';

/** Local storage as the app's windows share it, in memory. */
function memoryStorage(): DraftStorage & { items: Map<string, string> } {
  const items = new Map<string, string>();
  return {
    items,
    get length() {
      return items.size;
    },
    key: (i: number) => [...items.keys()][i] ?? null,
    getItem: (k: string) => items.get(k) ?? null,
    setItem: (k: string, v: string) => void items.set(k, v),
    removeItem: (k: string) => void items.delete(k),
  };
}

const DAY = 24 * 60 * 60 * 1000;

describe('drafts', () => {
  it('keeps each session its own draft, and drops it once empty', () => {
    const store = memoryStorage();
    writeDraft('claude:claude:a', 'half a thought', store);
    writeDraft('codex:codex:b', 'another', store);
    expect(readDraft('claude:claude:a', store)).toBe('half a thought');
    expect(readDraft('codex:codex:b', store)).toBe('another');
    expect(readDraft('claude:claude:c', store)).toBe('');
    writeDraft('claude:claude:a', '', store);
    expect(readDraft('claude:claude:a', store)).toBe('');
    expect([...store.items.keys()]).toEqual(['codealong.draft.codex:codex:b']);
  });

  it('keeps what is written to a session’s side conversation apart from what is written to it', () => {
    const store = memoryStorage();
    writeDraft('claude:claude:a', 'for the session', store);
    writeDraft(sideDraft('claude:claude:a'), 'for the copy', store);
    expect(readDraft('claude:claude:a', store)).toBe('for the session');
    expect(readDraft(sideDraft('claude:claude:a'), store)).toBe('for the copy');
    // Another window hears each as its own.
    const e = { key: 'codealong.draft.' + sideDraft('claude:claude:a'), newValue: store.getItem('codealong.draft.' + sideDraft('claude:claude:a')) };
    expect(draftChange('claude:claude:a', e)).toBeNull();
    expect(draftChange(sideDraft('claude:claude:a'), e)).toBe('for the copy');
  });

  it('keeps a draft in the window when storage refuses it', () => {
    const store = memoryStorage();
    writeDraft('claude:claude:a', 'older', store);
    const full: DraftStorage = {
      ...store,
      length: store.length,
      setItem: () => {
        throw new Error('QuotaExceededError');
      },
    };
    writeDraft('claude:claude:a', 'newer', full);
    expect(readDraft('claude:claude:a', full)).toBe('newer');
    // Once storage takes it again, the stored one is the draft.
    writeDraft('claude:claude:a', 'newest', store);
    expect(readDraft('claude:claude:a', store)).toBe('newest');
    writeDraft('claude:claude:x', 'no storage at all', null);
    expect(readDraft('claude:claude:x', null)).toBe('no storage at all');
  });

  it('drops drafts left alone for a month, and leaves other items be', () => {
    const store = memoryStorage();
    const now = 100 * DAY;
    writeDraft('claude:claude:old', 'from long ago', store, now - 31 * DAY);
    writeDraft('claude:claude:new', 'from yesterday', store, now - DAY);
    store.setItem('codealong.draft.junk', 'not json');
    store.setItem('codealong.bar.project', 'Acme');
    pruneDrafts(store, now);
    expect([...store.items.keys()].sort()).toEqual(['codealong.bar.project', 'codealong.draft.claude:claude:new']);
  });

  it('adds words that are nowhere else, even ones what’s written has in it', () => {
    const store = memoryStorage();
    const key = 'claude:claude:b';
    addToDraft(key, 'Run tests', true, store);
    expect(readDraft(key, store)).toBe('Run tests');
    writeDraft(key, 'Do not run tests yet  \n', store);
    addToDraft(key, 'run tests', true, store);
    expect(readDraft(key, store)).toBe('Do not run tests yet\n\nrun tests');
  });

  it('adds what was said aloud on the same line, as typing on would be', () => {
    const store = memoryStorage();
    const key = 'claude:claude:c';
    addSpoken(key, ' Rebase onto main. ', store);
    expect(readDraft(key, store)).toBe('Rebase onto main.');
    addSpoken(key, 'Then run the tests.', store);
    expect(readDraft(key, store)).toBe('Rebase onto main. Then run the tests.');
    // After a line you ended yourself, it starts the next without a space.
    writeDraft(key, 'First:\n', store);
    addSpoken(key, 'rebase.', store);
    expect(readDraft(key, store)).toBe('First:\nrebase.');
    // Nothing said changes nothing.
    addSpoken(key, '   ', store);
    expect(readDraft(key, store)).toBe('First:\nrebase.');
    expect(saidAfter('', ' hello ')).toBe('hello');
    expect(saidAfter('so', 'hello')).toBe(' hello');
    expect(saidAfter('so ', 'hello')).toBe('hello');
  });

  it('puts a prompt the session took back in an empty box, once', () => {
    const store = memoryStorage();
    const key = 'claude:claude:a';
    expect(putBack(key, '900:0', 'Who is the sponsor?', false, store)).toBe(true);
    expect(readDraft(key, store)).toBe('Who is the sponsor?');
    // Cleared, it stays clear: the same prompt doesn't come back by itself.
    writeDraft(key, '', store);
    expect(putBack(key, '900:0', 'Who is the sponsor?', false, store)).toBe(false);
    expect(readDraft(key, store)).toBe('');
    // What you're writing isn't replaced; asked for, it goes after it.
    writeDraft(key, 'Something new', store);
    expect(putBack(key, '1400:0', 'Another question', false, store)).toBe(false);
    expect(readDraft(key, store)).toBe('Something new');
    expect(putBack(key, '1400:0', 'Another question', true, store)).toBe(true);
    expect(readDraft(key, store)).toBe('Something new\n\nAnother question');
    // Once is enough: it's there already.
    expect(putBack(key, '1400:0', 'Another question', true, store)).toBe(false);
    // Its note goes when drafts do.
    pruneDrafts(store, Date.now() + 31 * DAY);
    expect(store.items.size).toBe(0);
  });

  it('returns unsent queued prompts to the box once per id without clobbering existing text', () => {
    const store = memoryStorage();
    const key = 'antigravity:antigravity:s1';
    writeDraft(key, 'Do not deploy', store);
    // Deduplicates strictly by message id: overlapping words in an existing draft are still appended.
    expect(returnQueued(key, [{ id: 'acp-q-1', text: 'deploy' }, { id: 'acp-q-2', text: 'Also check tests' }], store)).toEqual(['acp-q-1', 'acp-q-2']);
    expect(readDraft(key, store)).toBe('Do not deploy\n\ndeploy\n\nAlso check tests');
    // Same ids never come back a second time, even after the user clears the box.
    writeDraft(key, '', store);
    expect(returnQueued(key, [{ id: 'acp-q-1', text: 'deploy' }, { id: 'acp-q-2', text: 'Also check tests' }], store)).toEqual(['acp-q-1', 'acp-q-2']);
    expect(readDraft(key, store)).toBe('');
    // A later stop with a new id does come back.
    expect(returnQueued(key, [{ id: 'acp-q-3', text: 'One more check' }], store)).toEqual(['acp-q-3']);
    expect(readDraft(key, store)).toBe('One more check');
    // A batch larger than RETURNED_CAP retains every active id so replaying the board never re-adds prompt #1.
    const bigKey = 'antigravity:antigravity:big';
    const bigBatch = Array.from({ length: 55 }, (_, i) => ({ id: `acp-q-b${i}`, text: `Prompt ${i}` }));
    expect(returnQueued(bigKey, bigBatch, store)).toHaveLength(55);
    writeDraft(bigKey, '', store);
    returnQueued(bigKey, bigBatch, store);
    expect(readDraft(bigKey, store)).toBe('');
    // When storage is readable but rejects writes, in-memory tracking prevents re-adding and retires cleanly.
    const readonlyKey = 'antigravity:antigravity:readonly';
    const failWrite: DraftStorage = {
      get length() { return 0; },
      key: () => null,
      getItem: () => null,
      setItem: () => { throw new Error('quota exceeded'); },
      removeItem: () => {},
    };
    expect(returnQueued(readonlyKey, [{ id: 'acp-q-r1', text: 'Keep in memory' }], failWrite)).toEqual([]);
    expect(readDraft(readonlyKey, failWrite)).toBe('Keep in memory');
    writeDraft(readonlyKey, '', failWrite);
    expect(returnQueued(readonlyKey, [{ id: 'acp-q-r1', text: 'Keep in memory' }], failWrite)).toEqual([]);
    expect(readDraft(readonlyKey, failWrite)).toBe('');
    // Retiring an empty batch drops the in-memory fallback entry.
    expect(returnQueued(readonlyKey, [], failWrite)).toEqual([]);
    // Returned id records are pruned with old drafts.
    pruneDrafts(store, Date.now() + 31 * DAY);
    expect(store.items.size).toBe(0);
  });

  it('commits restored text and returned-id receipts atomically across window reloads', async () => {
    const backing = memoryStorage();
    const key = 'antigravity:antigravity:atomic';

    // Case 1: draft write fails -> neither text nor receipt commits, nothing is acknowledged, and
    // a reloaded window with writable storage restores the prompt once without loss.
    const rejectDraft: DraftStorage = {
      get length() { return backing.length; },
      key: (i) => backing.key(i),
      getItem: (k) => backing.getItem(k),
      setItem: (k, v) => {
        if (k.startsWith('codealong.draft.')) throw new Error('QuotaExceededError');
        backing.setItem(k, v);
      },
      removeItem: (k) => backing.removeItem(k),
    };
    expect(returnQueued(key, [{ id: 'q1', text: 'Recover me' }], rejectDraft)).toEqual([]);
    expect(backing.items.size).toBe(0);

    vi.resetModules();
    let freshWindow = await import('./drafts');
    expect(freshWindow.readDraft(key, backing)).toBe('');
    expect(freshWindow.returnQueued(key, [{ id: 'q1', text: 'Recover me' }], backing)).toEqual(['q1']);
    expect(freshWindow.readDraft(key, backing)).toBe('Recover me');

    // Case 2: only one setItem is allowed per returnQueued call (any second write throws) ->
    // text and receipt commit together in that single write, so a reloaded window never duplicates.
    const key2 = 'antigravity:antigravity:single-write';
    let writes = 0;
    const singleWriteOnly: DraftStorage = {
      get length() { return backing.length; },
      key: (i) => backing.key(i),
      getItem: (k) => backing.getItem(k),
      setItem: (k, v) => {
        writes += 1;
        if (writes > 1) throw new Error('QuotaExceededError on second key');
        backing.setItem(k, v);
      },
      removeItem: (k) => backing.removeItem(k),
    };
    expect(freshWindow.returnQueued(key2, [{ id: 'q2', text: 'Once only' }], singleWriteOnly)).toEqual(['q2']);
    expect(writes).toBe(1);

    vi.resetModules();
    freshWindow = await import('./drafts');
    expect(freshWindow.returnQueued(key2, [{ id: 'q2', text: 'Once only' }], backing)).toEqual(['q2']);
    expect(freshWindow.readDraft(key2, backing)).toBe('Once only');
  });

  it('ignores orphan legacy receipts on upgrade, reads once per snapshot, and persists fallback receipts on edit', async () => {
    // 1. Orphan legacy `codealong.returned.*` without a saved draft (old build failed draft write
    //    but saved the smaller receipt): upgrade must restore the prompt from the server rather
    //    than acknowledging an empty draft.
    const legacyStore = memoryStorage();
    const legacyKey = 'antigravity:antigravity:legacy-orphan';
    legacyStore.setItem('codealong.returned.' + legacyKey, JSON.stringify({ ids: ['q-old'], at: Date.now() }));
    expect(returnQueued(legacyKey, [{ id: 'q-old', text: 'Lost on old build' }], legacyStore)).toEqual(['q-old']);
    expect(readDraft(legacyKey, legacyStore)).toBe('Lost on old build');

    // When a real non-empty legacy draft DID exist alongside the legacy receipt, keep it without duplicating.
    const legacyOkKey = 'antigravity:antigravity:legacy-ok';
    legacyStore.setItem('codealong.draft.' + legacyOkKey, JSON.stringify({ text: 'Already saved', at: Date.now() }));
    legacyStore.setItem('codealong.returned.' + legacyOkKey, JSON.stringify({ ids: ['q-ok'], at: Date.now() }));
    expect(returnQueued(legacyOkKey, [{ id: 'q-ok', text: 'Already saved' }], legacyStore)).toEqual(['q-ok']);
    expect(readDraft(legacyOkKey, legacyStore)).toBe('Already saved');

    // When a pre-existing draft predated a failed legacy append (old build saved `Existing work`,
    // rejected the append of Q, and saved the smaller receipt), upgrade must still append Q.
    const legacyAppendKey = 'antigravity:antigravity:legacy-failed-append';
    legacyStore.setItem('codealong.draft.' + legacyAppendKey, JSON.stringify({ text: 'Existing work', at: Date.now() }));
    legacyStore.setItem('codealong.returned.' + legacyAppendKey, JSON.stringify({ ids: ['q-missing'], at: Date.now() }));
    expect(returnQueued(legacyAppendKey, [{ id: 'q-missing', text: 'Appended prompt Q' }], legacyStore)).toEqual(['q-missing']);
    expect(readDraft(legacyAppendKey, legacyStore)).toBe('Existing work\n\nAppended prompt Q');

    // 2. Single-snapshot read: `returnQueued` reads `codealong.draft.*` at most once so a racing
    //    window cannot split receipts from draft text and duplicate the prompt.
    const snapStore = memoryStorage();
    const snapKey = 'antigravity:antigravity:snap';
    let draftReads = 0;
    const countedStore: DraftStorage = {
      get length() { return snapStore.length; },
      key: (i) => snapStore.key(i),
      getItem: (k) => {
        if (k === 'codealong.draft.' + snapKey) draftReads += 1;
        return snapStore.getItem(k);
      },
      setItem: (k, v) => snapStore.setItem(k, v),
      removeItem: (k) => snapStore.removeItem(k),
    };
    expect(returnQueued(snapKey, [{ id: 'q-snap', text: 'Single read' }], countedStore)).toEqual(['q-snap']);
    expect(draftReads).toBe(1);
    expect(readDraft(snapKey, snapStore)).toBe('Single read');

    // 3. After a failed restoration write, a subsequent composer edit that succeeds must persist
    //    the in-memory fallback receipt with the edited draft so reloading does not re-append it.
    const editBacking = memoryStorage();
    const editKey = 'antigravity:antigravity:edit-after-quota';
    let allowWrite = false;
    const flakyStore: DraftStorage = {
      get length() { return editBacking.length; },
      key: (i) => editBacking.key(i),
      getItem: (k) => editBacking.getItem(k),
      setItem: (k, v) => {
        if (!allowWrite) throw new Error('QuotaExceededError');
        editBacking.setItem(k, v);
      },
      removeItem: (k) => editBacking.removeItem(k),
    };
    expect(returnQueued(editKey, [{ id: 'q-edit', text: 'Original prompt' }], flakyStore)).toEqual([]);
    expect(readDraft(editKey, flakyStore)).toBe('Original prompt');
    allowWrite = true;
    writeDraft(editKey, 'Edited prompt', flakyStore);

    vi.resetModules();
    const reloaded = await import('./drafts');
    expect(reloaded.readDraft(editKey, editBacking)).toBe('Edited prompt');
    expect(reloaded.returnQueued(editKey, [{ id: 'q-edit', text: 'Original prompt' }], editBacking)).toEqual(['q-edit']);
    expect(reloaded.readDraft(editKey, editBacking)).toBe('Edited prompt');
  });

  it('serializes overlapping cross-window returnQueuedLocked batches under the per-session lock', async () => {
    // Storage stub that simulates another window committing `[A, B]` between this window's
    // `getItem` and `setItem` whenever the per-session lock is NOT held.
    function racingStore(key: string, isLockHeld: () => boolean) {
      const backing = memoryStorage();
      let injected = false;
      let readWhileHeld = false;
      let wroteWhileHeld = false;
      const store: DraftStorage = {
        get length() { return backing.length; },
        key: (i) => backing.key(i),
        getItem: (k) => {
          const val = backing.getItem(k);
          if (k === 'codealong.draft.' + key) {
            if (isLockHeld()) readWhileHeld = true;
            else if (!injected) {
              // Without the lock held, another window slips in `[A, B]` after our read and before our write.
              injected = true;
              backing.setItem(k, JSON.stringify({ text: 'Prompt A\n\nPrompt B', at: 101, returned: ['a', 'b'] }));
            }
          }
          return val;
        },
        setItem: (k, v) => {
          if (k === 'codealong.draft.' + key && isLockHeld()) wroteWhileHeld = true;
          backing.setItem(k, v);
        },
        removeItem: (k) => backing.removeItem(k),
      };
      return { backing, store, stats: () => ({ injected, readWhileHeld, wroteWhileHeld }) };
    }

    // Negative control: unlocked `returnQueued` lets Window 2 slip between read and write, and Window 1 clobbers B.
    const unlockedKey = 'antigravity:antigravity:unlocked-race';
    const unlocked = racingStore(unlockedKey, () => false);
    expect(returnQueued(unlockedKey, [{ id: 'a', text: 'Prompt A' }], unlocked.store, 100)).toEqual(['a']);
    expect(unlocked.stats().injected).toBe(true);
    expect(readDraft(unlockedKey, unlocked.backing)).toBe('Prompt A');

    // Locked `returnQueuedLocked` acquires `codealong.draft.<key>`, holds it across read + write
    // (blocking any intervening write), and serializes overlapping `[A]` and `[A, B]` calls.
    const held = new Set<string>();
    const requested: string[] = [];
    const tails = new Map<string, Promise<unknown>>();
    const sharedLocks: DraftLockManager = {
      request: <T>(name: string, cb: () => T | Promise<T>): Promise<T> => {
        requested.push(name);
        const prev = tails.get(name) ?? Promise.resolve();
        const next = prev.then(async () => {
          expect(held.has(name)).toBe(false);
          held.add(name);
          try {
            await Promise.resolve();
            return await cb();
          } finally {
            held.delete(name);
          }
        });
        tails.set(name, next.then(() => undefined, () => undefined));
        return next;
      },
    };

    const k1 = 'antigravity:antigravity:locked-race-1';
    const locked1 = racingStore(k1, () => held.has('codealong.draft.' + k1));
    const [ack1, ack2] = await Promise.all([
      returnQueuedLocked(k1, [{ id: 'a', text: 'Prompt A' }], locked1.store, 100, sharedLocks),
      returnQueuedLocked(k1, [{ id: 'a', text: 'Prompt A' }, { id: 'b', text: 'Prompt B' }], locked1.store, 101, sharedLocks),
    ]);
    expect(requested).toEqual(['codealong.draft.' + k1, 'codealong.draft.' + k1]);
    expect(locked1.stats()).toEqual({ injected: false, readWhileHeld: true, wroteWhileHeld: true });
    expect(held.size).toBe(0);
    expect(ack1).toEqual(['a']);
    expect(ack2).toEqual(['a', 'b']);
    expect(readDraft(k1, locked1.backing)).toBe('Prompt A\n\nPrompt B');

    // Reverse order: `[A, B]` then `[A]` must preserve `B` rather than letting the later batch overwrite the draft.
    const k2 = 'antigravity:antigravity:locked-race-2';
    const locked2 = racingStore(k2, () => held.has('codealong.draft.' + k2));
    const [ack3, ack4] = await Promise.all([
      returnQueuedLocked(k2, [{ id: 'a', text: 'Prompt A' }, { id: 'b', text: 'Prompt B' }], locked2.store, 100, sharedLocks),
      returnQueuedLocked(k2, [{ id: 'a', text: 'Prompt A' }], locked2.store, 101, sharedLocks),
    ]);
    expect(locked2.stats()).toEqual({ injected: false, readWhileHeld: true, wroteWhileHeld: true });
    expect(ack3).toEqual(['a', 'b']);
    expect(ack4).toEqual(['a']);
    expect(readDraft(k2, locked2.backing)).toBe('Prompt A\n\nPrompt B');

    // Disjoint overlapping batches `[A]` and `[B]` must both survive under the per-session lock.
    const k3 = 'antigravity:antigravity:locked-race-3';
    const locked3 = racingStore(k3, () => held.has('codealong.draft.' + k3));
    const [ack5, ack6] = await Promise.all([
      returnQueuedLocked(k3, [{ id: 'a', text: 'Prompt A' }], locked3.store, 100, sharedLocks),
      returnQueuedLocked(k3, [{ id: 'b', text: 'Prompt B' }], locked3.store, 101, sharedLocks),
    ]);
    expect(locked3.stats()).toEqual({ injected: false, readWhileHeld: true, wroteWhileHeld: true });
    expect(held.size).toBe(0);
    expect(ack5).toEqual(['a']);
    expect(ack6).toEqual(['b']);
    expect(readDraft(k3, locked3.backing)).toBe('Prompt A\n\nPrompt B');
  });

  it('hears another window change a session’s draft', () => {
    const k = 'codealong.draft.claude:claude:a';
    expect(draftChange('claude:claude:a', { key: k, newValue: JSON.stringify({ text: 'more', at: 1 }) })).toBe('more');
    // Sent from the other window.
    expect(draftChange('claude:claude:a', { key: k, newValue: null })).toBe('');
    // Another session's draft, or something else.
    expect(draftChange('claude:claude:a', { key: 'codealong.draft.claude:claude:b', newValue: '{"text":"x","at":1}' })).toBeNull();
    expect(draftChange('claude:claude:a', { key: 'codealong.bar.project', newValue: 'All projects' })).toBeNull();
    // Storage cleared.
    expect(draftChange('claude:claude:a', { key: null, newValue: null })).toBe('');
  });
  it('keeps your answers to a call’s questions apart from the box’s draft, for that call only', () => {
    const store = memoryStorage();
    const key = 'claude:claude:a';
    const answers = { call: 'ask-1a2b', picks: { 'Which days?': ['Mon', 'Tue'], 'Which color?': [] }, own: { 'Which color?': 'Green' }, at: 1 };
    writeDraft(key, 'for the session', store);
    writeDraft(answersDraft(key), writtenAnswers(answers), store);
    expect(readDraft(key, store)).toBe('for the session');
    expect(readAnswers(readDraft(answersDraft(key), store), 'ask-1a2b')).toEqual(answers);
    // Another call's questions start afresh, though they ask the same.
    expect(readAnswers(readDraft(answersDraft(key), store), 'ask-3c4d')).toBeNull();
    // They go with drafts left alone for a month.
    pruneDrafts(store, Date.now() + 31 * DAY);
    expect(readDraft(answersDraft(key), store)).toBe('');
  });

  it('writes no answers while nothing is picked, written or gone on to', () => {
    const call = 'ask-1a2b';
    expect(writtenAnswers({ call, picks: {}, own: {}, at: 0 })).toBe('');
    expect(writtenAnswers({ call, picks: {}, own: { 'Which color?': '' }, at: 0 })).toBe('');
    // Untouched again, a choice taken back is still an answer begun: a suggested pick stays away.
    expect(writtenAnswers({ call, picks: { 'Which days?': [] }, own: {}, at: 0 })).not.toBe('');
    expect(writtenAnswers({ call, picks: {}, own: {}, at: 1 })).not.toBe('');
    expect(writtenAnswers({ call, picks: {}, own: {}, at: 0, unchecked: [] })).toBe('');
    const withUnchecked = writtenAnswers({ call, picks: {}, own: {}, at: 0, unchecked: ['claude:claude:s2', 'claude:claude:s2'] });
    expect(withUnchecked).not.toBe('');
    expect(readAnswers(withUnchecked, call)).toEqual({ call, picks: {}, own: {}, at: 0, unchecked: ['claude:claude:s2'] });
  });

  it('reads what of kept answers it can', () => {
    expect(readAnswers('', 'c')).toBeNull();
    expect(readAnswers('not json', 'c')).toBeNull();
    expect(readAnswers('"c"', 'c')).toBeNull();
    expect(readAnswers(JSON.stringify({ call: 'c', picks: { a: ['x', 2], b: 'y' }, own: { a: 'w', b: 3 }, at: -1 }), 'c')).toEqual({ call: 'c', picks: { a: ['x'] }, own: { a: 'w' }, at: 0 });
    expect(readAnswers(JSON.stringify({ call: 'c' }), 'c')).toEqual({ call: 'c', picks: {}, own: {}, at: 0 });
  });

  it('moves an unsent draft to a replacement key, preserving attachments and existing text', () => {
    const store = memoryStorage();
    writeDraft('claude:claude:s23', 'check logs\n\n![image](images/shot.png)', store);
    expect(moveDraft('claude:claude:s23', 'bot:b-ops', store)).toBe(true);
    expect(readDraft('claude:claude:s23', store)).toBe('');
    expect(readDraft('bot:b-ops', store)).toBe('check logs\n\n![image](images/shot.png)');

    // When the target already has text, the moved draft goes ahead of it.
    writeDraft('claude:claude:s24', 'and alerts', store);
    expect(moveDraft('bot:b-ops', 'claude:claude:s24', store)).toBe(true);
    expect(readDraft('bot:b-ops', store)).toBe('');
    expect(readDraft('claude:claude:s24', store)).toBe('check logs\n\n![image](images/shot.png)\n\nand alerts');

    // Empty, whitespace-only, or same-key moves are no-ops.
    writeDraft('claude:claude:blank', '   \n', store);
    expect(moveDraft('claude:claude:blank', 'claude:claude:s24', store)).toBe(false);
    expect(moveDraft('claude:claude:s24', 'claude:claude:s24', store)).toBe(false);
    expect(moveDraft('', 'claude:claude:s24', store)).toBe(false);
    expect(readDraft('claude:claude:s24', store)).toBe('check logs\n\n![image](images/shot.png)\n\nand alerts');
  });
});
