// The heartbeat at the foot of the main window (ui/Pulse.tsx), as pure functions: where each beat
// is drawn on its trace, how tall, and what its card says for fun. A beat is a model call on any
// account (pulse.rs), drawn where it happened as the trace runs from right to left, as tall as
// what it wrote, in its account's color in the Analytics window.
//
// The trace's right end is a few seconds behind now (`BEHIND_MS`): the ledger reads a call's
// record a second or two after it's written and the window asks every couple of seconds, and a
// beat that came in after its place had scrolled past the end would appear partway along the line,
// not come in at its end as the rest do.

import type { Beat } from './types';

/** How much time the trace shows, and how far behind now its right end is. */
export const SHOWN_MS = 20_000;
export const BEHIND_MS = 4_000;
/** The trace's size, in pixels: its CSS says the same (Pulse.css). */
export const TRACE_W = 88;
export const TRACE_H = 18;
/** How wide a beat is drawn, whatever the time it's over, and where its line rests. */
const BEAT_W = 7;
const BASE_Y = 11;
/** How far up the tallest beat's spike goes from where the line rests. */
const RISE = 10;

/** One beat's shape, an electrocardiogram's: a small rise, a dip, the spike, a deeper dip, a
 *  bump, each point as a share of its width and of its height (upwards). */
const SHAPE: [number, number][] = [
  [0, 0],
  [0.12, 0.12],
  [0.24, 0],
  [0.36, 0],
  [0.44, -0.18],
  [0.54, 1],
  [0.64, -0.32],
  [0.74, 0],
  [0.86, 0.16],
  [1, 0],
];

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

/** The beats any part of which is on a trace whose right end is `end`, each with its path, in the
 *  order they came. */
export function drawn(beats: readonly Beat[], end: number): { beat: Beat; d: string }[] {
  const out: { beat: Beat; d: string }[] = [];
  for (const b of beats) {
    const x = beatX(b.at, end);
    if (x + BEAT_W / 2 < 0 || x - BEAT_W / 2 > TRACE_W) continue;
    const h = beatHeight(b.output) * RISE;
    const points = SHAPE.map(([px, py]) => `${round(x - BEAT_W / 2 + px * BEAT_W)} ${round(BASE_Y - py * h)}`);
    out.push({ beat: b, d: `M${points.join('L')}` });
  }
  return out;
}

/** The line where nothing beats. */
export const BASELINE = `M0 ${BASE_Y}L${TRACE_W} ${BASE_Y}`;

const round = (n: number) => Math.round(n * 10) / 10;

/** Whether the trace has anything to move: a beat on it, or one that's come and is still to
 *  scroll in from its right end. A flat line stays as it is, and takes no drawing. */
export function moving(beats: readonly Beat[], end: number): boolean {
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
