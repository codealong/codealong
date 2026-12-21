// The heartbeat at the foot of the main window (ui/Pulse.tsx), as pure functions: where each beat
// is drawn on its trace, how tall, and what its card says for fun. A beat is a model call on any
// account (pulse.rs), drawn where it happened as the trace runs from right to left, as tall as
// what it wrote, in its account's color in the Analytics window.
//
// The trace's right end is a few seconds behind now (`BEHIND_MS`), so that most beats come in at
// that end as they happened. Not all: on a busy Mac the ledger reads a call's record anything from
// under a second to a minute after it's written (medians of three and six seconds in two samples
// of 2026-12-15; a new session's first calls wait for the ledger's minute), and the window asks
// every couple of seconds. A beat heard after its
// place has come in is put just past the right end as it's heard, those heard together one after
// another (`place`), so none appears partway along the line.
//
// It moves without the page doing anything: its beats are drawn once, on a strip wider than the
// trace, and the strip is slid along by an animation the window system runs (`RUN_FRAMES`), off
// the page's busy main thread. The page draws again only when a reading brings a beat in, and
// lays the strip out afresh once a run is over.

import type { Beat, Pulse } from './types';

/** How much time the trace shows, and how far behind now its right end is. */
export const SHOWN_MS = 20_000;
export const BEHIND_MS = 4_000;
/** The trace's size, in pixels: its CSS says the same (Pulse.css). */
export const TRACE_W = 94;
export const TRACE_H = 22;
/** How wide a beat is drawn, whatever the time it's over, and where its line rests. */
const BEAT_W = 7;
const BASE_Y = TRACE_H / 2;
/** How fast the trace moves, in pixels a millisecond. */
const PX_PER_MS = TRACE_W / SHOWN_MS;
/** How far past the right end a beat heard late is put, so that all of it comes in from there:
 *  half a beat's width. */
const EDGE_MS = BEAT_W / 2 / PX_PER_MS;
/** Calls heard late in one reading come in one after another, in the order they were made: a
 *  beat's width apart, or closer for many, all of them within `LATE_SPREAD_MS` past the first.
 *  Put at one place, a batch (the ledger's minute bringing in OpenCode's calls, say) would beat
 *  once for many calls; spread wider, it would run into the calls after it. A batch starts after
 *  the beats still to come in from the readings before, as the window asks every couple of
 *  seconds and a batch can take four, but never more than `LATE_SPREAD_MS` past the right end, so
 *  that calls heard late reading after reading can't queue up behind it. */
const BEAT_MS = BEAT_W / PX_PER_MS;
export const LATE_SPREAD_MS = BEHIND_MS;

/** How long the strip runs before it's laid out again, and how wide it is: the trace, what it
 *  runs on to, and room past that for the beats heard late as the run ends, a batch starting as
 *  far as `LATE_SPREAD_MS` past the right end and spreading as far again. */
export const RUN_MS = 60_000;
export const STRIP_W = Math.ceil(TRACE_W + (RUN_MS + BEHIND_MS + EDGE_MS + 2 * LATE_SPREAD_MS) * PX_PER_MS + BEAT_W / 2);
/** The strip's run, from where it's laid out to as far left as it goes in `RUN_MS`. */
export const RUN_FRAMES: Keyframe[] = [{ transform: 'translateX(0px)' }, { transform: `translateX(${-RUN_MS * PX_PER_MS}px)` }];

/** How tall a beat is, as a share of the tallest, by the tokens it wrote: a call that only asked
 *  for a tool is a blip, one that wrote a page nearly the whole height. */
export function beatHeight(output: number): number {
  const share = Math.log10(1 + Math.max(0, output)) / Math.log10(1 + 4_000);
  return Math.min(1, Math.max(0.3, 0.3 + 0.7 * share));
}

/** Where a beat at `at` is centred on a trace whose right end is the time `end`. */
export function beatX(at: number, end: number): number {
  return TRACE_W * (1 - (end - at) / SHOWN_MS);
}

/** A beat with the time it's drawn at (`at`), and a name that stays from one reading to the next. */
export interface Placed {
  beat: Beat;
  key: string;
  at: number;
}

/** A reading with where its beats are drawn. */
export interface Placing extends Pulse {
  placed: Placed[];
}

/** Where a reading's beats are drawn, given the reading before (none for the first since the
 *  window was shown): each where it was made, unless it was heard too late for that place still
 *  to come in at the trace's right end, when it's put just past that end as it's heard, after the
 *  others heard late with it and before it (`LATE_SPREAD_MS`). A beat the reading before placed stays where it
 *  was. The first reading's beats all go where they were made, to start the trace as it was. */
export function place(reading: Pulse, before: Placing | null, now: number): Placing {
  const had = new Map(before?.placed.map((p) => [p.key, p.at]));
  const soonest = now - BEHIND_MS + EDGE_MS;
  const seen = new Map<string, number>();
  const keyed = reading.beats.map((beat) => {
    // Keyed by when each call was made and on which account, which stay from one reading to the next.
    const id = `${beat.at}:${beat.account}`;
    const n = seen.get(id) ?? 0;
    seen.set(id, n + 1);
    return { beat, key: `${id}:${n}` };
  });
  const isLate = ({ beat, key }: { beat: Beat; key: string }) => !!before && !had.has(key) && beat.at < soonest;
  const late = keyed.filter(isLate).length;
  const gap = late > 0 ? Math.min(BEAT_MS, LATE_SPREAD_MS / late) : 0;
  const last = (before?.placed ?? []).reduce((most, p) => Math.max(most, p.at), -Infinity);
  const start = Math.min(Math.max(soonest, last + gap), soonest + LATE_SPREAD_MS);
  let next = 0;
  const placed = keyed.map((k) => ({ ...k, at: had.get(k.key) ?? (isLate(k) ? start + gap * next++ : k.beat.at) }));
  return { ...reading, placed };
}

/** A beat is centred on its call. Leave room for the next call even in a burst. */
export function drawn(beats: readonly Placed[], end: number, width = TRACE_W) {
  const points = beats.map((p) => ({ ...p, x: beatX(p.at, end) }))
    .filter(({ x }) => x >= -BEAT_W / 2 && x <= width + BEAT_W / 2)
    .sort((a, b) => a.x - b.x);
  return points.map(({ beat, key, x }, i) => {
    const before = points[i - 1], after = points[i + 1];
    const radius = Math.min(.9, before ? (x - before.x) / 4 : 1, after ? (after.x - x) / 4 : 1);
    const h = beatHeight(beat.output) * 4.75;
    return { key, beat, left: x - radius, right: x + radius, top: BASE_Y - h, bottom: BASE_Y + h };
  });
}

/** Connect adjacent peaks with one smooth stroke. The two stops on each call keep both halves
 *  in its account's color. Between calls the colors run together, or fade to grey over a rest. */
export function waveform(beats: readonly Placed[], end: number) {
  const stops: { x: number; account?: string; key?: string }[] = [];
  let path = '';
  let x = 0, y = BASE_Y;
  const curve = (to: number, height: number) => {
    const dx = (to - x) * .32;
    path += `C${round(x + dx)} ${round(y)} ${round(to - dx)} ${round(height)} ${round(to)} ${round(height)}`;
    x = to;
    y = height;
  };
  const rest = (to: number) => {
    if (path) curve(x + 2.2, BASE_Y);
    else path = `M${round(Math.min(0, to))} ${BASE_Y}`;
    path += `H${round(to)}`;
    x = to;
    stops.push({ x });
  };
  for (const b of drawn(beats, end, STRIP_W)) {
    if (!path || b.left - x > 5) {
      if (path) stops.push({ x: x + 2.2 });
      rest(b.left - 2.2);
    }
    stops.push({ x: b.left, account: b.beat.account, key: b.key }, { x: b.right, account: b.beat.account });
    curve(b.left, b.top);
    curve(b.right, b.bottom);
  }
  stops.push({ x: x + 2.2 });
  rest(Math.max(x + 2.2, STRIP_W));
  return { path, stops };
}

/** Start a faint glow for each call as it enters the trace. A burst shares one glow, so its
 *  brightness stays bounded. The window system plays the frames between readings. */
export function glow(beats: readonly Placed[], end: number): Keyframe[] {
  const frames: Keyframe[] = [];
  let next = -Infinity;
  for (const at of beats.map((p) => p.at - end).filter((ms) => ms > -720 && ms + 1440 <= RUN_MS).sort((a, b) => a - b)) {
    if (at < next) continue;
    next = at + 720;
    frames.push({ offset: (at + 720) / RUN_MS, opacity: .56 }, { offset: (at + 920) / RUN_MS, opacity: .78 }, { offset: (next + 720) / RUN_MS, opacity: .56 });
  }
  return frames;
}

const round = (n: number) => Math.round(n * 100) / 100;

/** Whether the trace has anything to move: a beat on it, or one that's come and is still to
 *  scroll in from its right end. A flat line stays as it is, and takes no drawing. */
export function moving(beats: readonly Placed[], end: number): boolean {
  return beats.some((b) => beatX(b.at, end) + BEAT_W / 2 >= 0);
}

// For fun, the card puts what's written in terms of what people write, at about three words to
// every four tokens (OpenAI's rule of thumb for English; it varies by model and by text).
const TOKENS_PER_WORD = 4 / 3;
/** A fast typist's words a minute, a novel's words and War and Peace's (in English). */
const TYPIST_WPM = 70;
const NOVEL_WORDS = 90_000;
const WAR_AND_PEACE_WORDS = 587_000;

/** How many people typing flat out would write as fast. */
export function typists(perSecond: number): number {
  return Math.round(perSecond / ((TYPIST_WPM * TOKENS_PER_WORD) / 60));
}

/** How long a novel takes at this rate, in words; none while nothing's written. */
export function novelEvery(perSecond: number): string | null {
  if (perSecond <= 0) return null;
  const s = (NOVEL_WORDS * TOKENS_PER_WORD) / perSecond;
  if (s < 90) return `${Math.max(1, Math.round(s))} seconds`;
  if (s < 90 * 60) return `${Math.round(s / 60)} minutes`;
  if (s < 36 * 3600) return `${Math.round(s / 3600)} hours`;
  return `${Math.round(s / 86_400)} days`;
}

/** What `tokens` come to in copies of War and Peace, in words: none for less than a tenth. */
export function warAndPeace(tokens: number): string | null {
  const copies = tokens / (WAR_AND_PEACE_WORDS * TOKENS_PER_WORD);
  if (copies < 0.1) return null;
  if (copies < 0.95) return `${Math.round(copies * 10)}/10 of War and Peace`;
  if (copies < 1.5) return 'War and Peace';
  return `War and Peace ${Math.round(copies)} times over`;
}

/** A share in whole percent, or less than one where there's any. */
export function percent(part: number, whole: number): string {
  if (whole <= 0) return '0%';
  const p = (100 * part) / whole;
  return p > 0 && p < 1 ? '<1%' : `${Math.round(p)}%`;
}

/** Tokens a second as the card and the trace's label say them: whole ones, but one place under
 *  ten. */
export function rate(perSecond: number): string {
  return perSecond > 0 && perSecond < 10 ? perSecond.toFixed(1) : Math.round(perSecond).toLocaleString('en-US');
}
