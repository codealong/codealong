import { describe, expect, it } from 'vitest';
import { keepBot, keepThread, keptBot, keptThread, NOTHING_KEPT, onto, threadId } from './keptThreads';
import type { TranscriptItem } from './types';

const item = (cursor: number, n = 0): TranscriptItem => ({ at: cursor, kind: 'agent', text: `Step ${cursor}`, failed: false, cursor, n });
const items = (from: number, to: number) => Array.from({ length: to - from }, (_, i) => item(from + i));
const cursors = (list: TranscriptItem[]) => [list[0]?.cursor, list[list.length - 1]?.cursor, list.length];

describe('the conversations a window keeps', () => {
  it('has one as it was last shown, by its session and the record it goes on from', () => {
    const id = threadId({ key: 'claude:claude:kestrel' });
    keepThread(id, items(100, 160), 100);
    expect(keptThread(id)).toEqual({ items: items(100, 160), before: 100, whole: true });
    expect(threadId({ key: 'claude:claude:kestrel', continues: 'claude:claude:atlas' })).not.toBe(id);
    // Nothing shown is nothing to keep.
    keepThread(id, [], null);
    expect(keptThread(id).items).toHaveLength(60);
    expect(keptThread('claude:claude:never ')).toBe(NOTHING_KEPT);
  });

  it('keeps a few, letting go of the one shown longest ago, and the end of a long one', () => {
    for (let i = 0; i < 9; i++) {
      keepThread(`s${i} `, items(0, 3), null);
      if (i === 7) keepThread('s0 ', items(0, 4), null);
    }
    expect(['s0 ', 's1 ', 's8 '].map((id) => keptThread(id).items.length)).toEqual([4, 0, 3]);
    keepThread('long ', items(0, 700), null);
    expect(cursors(keptThread('long ').items)).toEqual([500, 699, 200]);
    expect(keptThread('long ')).toMatchObject({ before: 500, whole: false });
  });

  it('puts the end read now after what was kept from before it', () => {
    const kept = { items: items(0, 100), before: null, whole: true };
    const page = { items: items(60, 120), before: 60, after: 120 };
    expect([cursors(onto(kept, page).items), onto(kept, page).before]).toEqual([[0, 119, 120], null]);
    // One that went on past what was kept, a long one's end, or nothing kept: the page alone.
    expect(onto(kept, { items: items(200, 260), before: 200, after: 260 }).items).toHaveLength(60);
    expect(onto({ ...kept, whole: false }, page)).toBe(page);
    expect(onto(NOTHING_KEPT, page)).toBe(page);
  });

  it('keeps none of a teammate’s, who can stop sharing it', () => {
    keepThread('team:northwind:ana:s1 ', items(0, 3), null);
    expect(keptThread('team:northwind:ana:s1 ')).toBe(NOTHING_KEPT);
  });

  it('has a bot’s conversation as it was last shown', () => {
    const shown = { bot: 'b-1', start: 4, entries: [{ kind: 'you' as const, at: 1, text: 'Anything due?' }], total: 5 };
    expect(keptBot('b-1')).toBeNull();
    keepBot(shown);
    expect(keptBot('b-1')).toBe(shown);
    // The end of a long one, by where in it that is.
    keepBot({ ...shown, entries: Array.from({ length: 700 }, (_, at) => ({ kind: 'you' as const, at, text: '' })) });
    expect([keptBot('b-1')?.start, keptBot('b-1')?.entries.length, keptBot('b-1')?.entries[0].at]).toEqual([504, 200, 500]);
  });
});
