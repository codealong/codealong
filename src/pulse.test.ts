import { describe, expect, it } from 'vitest';
import { BEHIND_MS, beatHeight, beatX, drawn, moving, novelEvery, percent, rate, SHOWN_MS, TRACE_W, typists, warAndPeace } from './pulse';
import type { Beat } from './types';

const NOW = 1_790_000_000_000;
const beat = (ago: number, output = 500, account = 'claude'): Beat => ({ at: NOW - ago, account, output });

describe('the heartbeat’s trace', () => {
  const end = NOW - BEHIND_MS;

  it('runs from SHOWN_MS before its end on the left to its end on the right', () => {
    expect(beatX(end, end)).toBe(TRACE_W);
    expect(beatX(end - SHOWN_MS, end)).toBe(0);
    expect(beatX(end - SHOWN_MS / 2, end)).toBe(TRACE_W / 2);
  });

  it('draws the beats on it, and none gone past its left end or still to come in', () => {
    const beats = [beat(BEHIND_MS + SHOWN_MS + 2_000), beat(BEHIND_MS + 10_000), beat(BEHIND_MS / 2)];
    expect(drawn(beats, end).map((d) => d.beat)).toEqual([beats[1]]);
  });

  it('draws a beat as a spike rising from where the line rests, as tall as what it wrote', () => {
    const [small, big] = drawn([beat(BEHIND_MS + 5_000, 20), beat(BEHIND_MS + 10_000, 4_000)], end);
    const top = (d: string) => Math.min(...d.slice(1).split('L').map((p) => Number(p.split(' ')[1])));
    expect(top(big.d)).toBeLessThan(top(small.d));
    expect(small.d.startsWith('M')).toBe(true);
  });

  it('makes a call that wrote little a blip, and one that wrote a page the tallest', () => {
    expect(beatHeight(0)).toBe(0.3);
    expect(beatHeight(4_000)).toBeCloseTo(1);
    expect(beatHeight(400_000)).toBe(1);
    expect(beatHeight(200)).toBeGreaterThan(0.3);
    expect(beatHeight(200)).toBeLessThan(beatHeight(2_000));
  });

  it('moves while a beat is on it or still to come in, and lies flat once they’ve all gone', () => {
    expect(moving([], end)).toBe(false);
    expect(moving([beat(BEHIND_MS + SHOWN_MS + 2_000)], end)).toBe(false);
    expect(moving([beat(BEHIND_MS + 3_000)], end)).toBe(true);
    expect(moving([beat(1_000)], end)).toBe(true);
  });
});

describe('the heartbeat’s card, for fun', () => {
  it('says how many people typing flat out would write as fast', () => {
    // 70 words a minute at 4/3 tokens a word: about 1.56 tokens a second each.
    expect(typists(0)).toBe(0);
    expect(typists(314)).toBe(202);
  });

  it('says how long a novel takes at this rate', () => {
    expect(novelEvery(0)).toBeNull();
    expect(novelEvery(314)).toBe('6 minutes');
    expect(novelEvery(5_000)).toBe('24 seconds');
    expect(novelEvery(10)).toBe('3 hours');
    expect(novelEvery(0.5)).toBe('3 days');
  });

  it('puts a day’s writing in copies of War and Peace', () => {
    expect(warAndPeace(10_000)).toBeNull();
    expect(warAndPeace(300_000)).toBe('4/10 of War and Peace');
    expect(warAndPeace(800_000)).toBe('War and Peace');
    expect(warAndPeace(12_000_000)).toBe('War and Peace 15 times over');
  });

  it('says shares and rates as the card shows them', () => {
    expect(percent(0, 0)).toBe('0%');
    expect(percent(985, 1_000)).toBe('99%');
    expect(percent(1, 1_000)).toBe('<1%');
    expect(rate(0)).toBe('0');
    expect(rate(3.25)).toBe('3.3');
    expect(rate(1_234.4)).toBe('1,234');
  });
});
