import { describe, expect, it } from 'vitest';
import { BEHIND_MS, beatHeight, beatX, drawn, moving, novelEvery, percent, place, rate, SHOWN_MS, STRIP_W, TRACE_W, typists, warAndPeace, type Placing } from './pulse';
import type { Beat } from './types';

const NOW = 1_790_000_000_000;
const beat = (ago: number, output = 500, account = 'claude'): Beat => ({ at: NOW - ago, account, output });
const reading = (beats: Beat[]) => ({ beats, perMinute: beats.length, perSecond: 0, lastAt: null, asOf: 0 });
/** Beats placed as a first reading places them: each where it was made. */
const placed = (...beats: Beat[]) => place(reading(beats), null, NOW).placed;

describe('the heartbeat’s trace', () => {
  const end = NOW - BEHIND_MS;

  it('runs from SHOWN_MS before its end on the left to its end on the right', () => {
    expect(beatX(end, end)).toBe(TRACE_W);
    expect(beatX(end - SHOWN_MS, end)).toBe(0);
    expect(beatX(end - SHOWN_MS / 2, end)).toBe(TRACE_W / 2);
  });

  it('draws the beats on it, and none gone past its left end or still to come in', () => {
    const beats = [beat(BEHIND_MS + SHOWN_MS + 2_000), beat(BEHIND_MS + 10_000), beat(BEHIND_MS / 2)];
    expect(drawn(placed(...beats), end).map((d) => d.beat)).toEqual([beats[1]]);
  });

  it('draws a run’s strip with the beats still to come in on it too, where they’ll be as it slides', () => {
    const beats = [beat(BEHIND_MS + 10_000), beat(BEHIND_MS / 2)];
    const strip = drawn(placed(...beats), end, STRIP_W);
    expect(strip.map((d) => d.beat)).toEqual(beats);
    // The strip's start is the trace's: a beat is where it is on the trace when the run starts.
    expect(strip[0].d).toBe(drawn(placed(...beats), end)[0].d);
  });

  it('draws a beat as a spike rising from where the line rests, as tall as what it wrote', () => {
    const [small, big] = drawn(placed(beat(BEHIND_MS + 5_000, 20), beat(BEHIND_MS + 10_000, 4_000)), end);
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
    expect(moving(placed(beat(BEHIND_MS + SHOWN_MS + 2_000)), end)).toBe(false);
    expect(moving(placed(beat(BEHIND_MS + 3_000)), end)).toBe(true);
    expect(moving(placed(beat(1_000)), end)).toBe(true);
  });

  it('starts with each beat where it was made, then brings one heard late in at the right end, where it stays', () => {
    const first = place(reading([beat(BEHIND_MS + 15_000), beat(BEHIND_MS + 2_000)]), null, NOW);
    expect(first.placed.map((p) => p.at)).toEqual([NOW - BEHIND_MS - 15_000, NOW - BEHIND_MS - 2_000]);
    // Two seconds on, a call made nine seconds ago is heard, and one made just now.
    const later = NOW + 2_000;
    const late = { at: later - 9_000, account: 'work', output: 900 };
    const prompt = { at: later - 500, account: 'claude', output: 40 };
    const second = place(reading([...first.beats, late, prompt]), first, later);
    const [a, b, c, d] = second.placed;
    expect([a.at, b.at]).toEqual([first.placed[0].at, first.placed[1].at]);
    // The late one is all past the right end as it's heard, and comes in from there.
    const left = (at: number) => Number(drawn([c], at, STRIP_W)[0].d.slice(1).split(' ')[0]);
    expect(left(later - BEHIND_MS)).toBeGreaterThanOrEqual(TRACE_W);
    expect(left(later - BEHIND_MS + 1_000)).toBeLessThan(TRACE_W);
    // The one on time goes where it was made.
    expect(d.at).toBe(prompt.at);
    // And at the next reading, the late one stays where it was put.
    const third: Placing = place(reading(second.beats), second, later + 2_000);
    expect(third.placed[2].at).toBe(c.at);
  });

  it('tells two calls made at the same moment on one account apart', () => {
    const twins = placed(beat(5_000), beat(5_000));
    expect(new Set(twins.map((p) => p.key)).size).toBe(2);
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
