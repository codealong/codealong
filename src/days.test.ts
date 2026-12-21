import { describe, expect, it } from 'vitest';
import { newestFirst } from './days';

describe('newestFirst', () => {
  it('puts the newest first, equal times in one order', () => {
    const rows = [
      { k: 'b', t: 1 },
      { k: 'a', t: 1 },
      { k: 'c', t: 3 },
    ];
    expect(newestFirst(rows, (r) => r.t, (r) => r.k).map((r) => r.k)).toEqual(['c', 'a', 'b']);
  });
});
