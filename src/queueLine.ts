// What waits on you as a line coming toward you, as the iPhone's lock screen draws it (codealong-ios
// Widgets/QueueLine.swift): the first the queue goes to nearest and largest, the rest behind it by
// kind in the queue's order, and what's still working further back, as lights, or across the open
// notch, which has the room, as rings of their own. The floating bar and the notch draw it
// (ui/QueueLine.tsx); what of it there's room for is worked out here, from what the page measures.

import { ROW_READS, waitingRows, type NotchRow } from './bar';
import type { Waits } from './queue';

/** What the line groups: what's been put ahead of the rest (moved to the top, paged you, urgent or
 *  Loud), whatever it waits as, then each kind. The reviews of a repo that puts them first are
 *  `firstReviews` while another kind comes between them and the rest, as in the quick panel's list
 *  (quick.ts `attentionRows`). */
export type LineKind = Exclude<Waits, 'ready'> | 'top' | 'firstReviews';

export interface LineGroup {
  kind: LineKind;
  rows: NotchRow[];
}

/** What waits on you, by kind, of `rows` in the queue's order (bar.ts `notchRows`). The todos ready
 *  to start aren't on it: there are nearly always some, and none is waiting. */
export function lineGroups(rows: NotchRow[]): LineGroup[] {
  const groups: LineGroup[] = [];
  for (const row of waitingRows(rows)) {
    const waits = ROW_READS.waitsOf(row);
    if (waits === 'ready') continue;
    const kind = ROW_READS.raisedOf(row) ? 'top' : ROW_READS.firstOf?.(row) ? 'firstReviews' : waits;
    const group = groups.find((g) => g.kind === kind);
    if (group) group.rows.push(row);
    else groups.push({ kind, rows: [row] });
  }
  // With nothing between the reviews that go first and the rest, they're all reviews.
  const first = groups.findIndex((g) => g.kind === 'firstReviews');
  const rest = groups.findIndex((g) => g.kind === 'reviews');
  if (first >= 0 && (rest < 0 || rest === first + 1)) groups.splice(first, rest < 0 ? 1 : 2, { kind: 'reviews', rows: groups.slice(first, rest < 0 ? first + 1 : rest + 1).flatMap((g) => g.rows) });
  return groups;
}

/** How many of a kind wait, in words. */
export function lineWords(kind: LineKind, n: number): string {
  switch (kind) {
    case 'top':
      return 'at top';
    case 'needs':
      return n === 1 ? 'needs you' : 'need you';
    case 'reviews':
    case 'firstReviews':
      return n === 1 ? 'review' : 'reviews';
    case 'merges':
      return 'to merge';
    case 'due':
      return 'due';
    case 'unread':
      return 'your turn';
  }
}

/** What a row is colored as: what it waits as, a session that failed red, one at work plain. */
export type LineTone = 'error' | 'needs' | 'reviews' | 'merges' | 'due' | 'unread' | 'working';

export function lineTone(row: NotchRow): LineTone {
  if (row.kind === 'session') return row.item.status === 'error' ? 'error' : row.item.group === 'needs' ? 'needs' : row.item.group === 'working' ? 'working' : 'unread';
  if (row.kind === 'review') return row.review.merge ? 'merges' : 'reviews';
  return 'due';
}

/** What the closed notch says beside the camera: how many wait on you in all, in the color of the
 *  first of them; with nothing waiting, how many are at work, and nothing when none is. The first
 *  kind's count alone read as all there was: 5 need you, with 16 more Your turn unsaid (asked
 *  2026-11-11). `words` says each kind, and `needs` how many need you. */
export function lineCount(groups: readonly LineGroup[], works: number): { tone: LineTone; n: number; words: string; needs: number } | null {
  const rows = groups.flatMap((g) => g.rows);
  if (rows.length === 0) return works > 0 ? { tone: 'working', n: works, words: `${works} working`, needs: 0 } : null;
  const needs = rows.filter((r) => r.kind === 'session' && r.item.group === 'needs').length;
  return { tone: lineTone(rows[0]), n: rows.length, words: groups.map((g) => `${g.rows.length} ${lineWords(g.kind, g.rows.length)}`).join(', '), needs };
}

/** What a kind is colored as: itself, so ten that need you aren't said in red for the one of them
 *  that failed; and what's ahead of the rest, as the first of it is. */
export const kindTone = (g: LineGroup): LineTone => (g.kind === 'top' ? lineTone(g.rows[0]) : g.kind === 'firstReviews' ? 'reviews' : g.kind);

/** How big the line is drawn, in points: the first on it, what needs you, and the rest further
 *  back; the space between two, and between two kinds; and the most places a kind takes, what
 *  needs you and the others, the last of them for how many more there are. */
export interface LineSize {
  first: number;
  near: number;
  far: number;
  space: number;
  gap: number;
  most: { needs: number; rest: number };
  /** The ring of a session at work, and the space between two; without it they're lights. */
  work?: { side: number; space: number };
}

/** On the floating bar the line is one row as tall as the bar, its first named, and kept short;
 *  across the open notch it has the notch's width, and what's at work has rings of its own. */
export type LineLook = 'row' | 'open';
export const LINE: Record<LineLook, LineSize> = {
  row: { first: 24, near: 22, far: 20, space: 3, gap: 11, most: { needs: 4, rest: 3 } },
  open: { first: 32, near: 28, far: 26, space: 6, gap: 14, most: { needs: Infinity, rest: Infinity }, work: { side: 24, space: 4 } },
};

/** The size of a kind's on the line, but for the first of all. */
export const lineSide = (kind: LineKind, s: LineSize): number => (kind === 'needs' || kind === 'top' ? s.near : s.far);

/** What the page measures of the line: how wide the first is (it's named on the floating bar), the
 *  lights of what's working at its end, and what's said in its place with nothing waiting; 0 for
 *  none. */
export interface LineMeasures {
  first: number;
  lights: number;
  none: number;
}

/** A kind on the line: its first `shown`, then one place counting the other `folded`. */
export interface LineFit {
  shown: number;
  folded: number;
}

/** What of the line shows: each kind that waits on you, and what's at work. */
export interface LineFits {
  kinds: LineFit[];
  works: LineFit;
}

type Kinds = readonly { kind: LineKind; n: number }[];

/** How wide a count is at most, `+12`, its type and padding as QueueLine.css has them. */
const countWidth = ({ shown, folded }: LineFit): number => 11 + 7 * (String(folded).length + (shown ? 1 : 0));

/** How wide `fit` is of things `side` across and `space` apart, the first of them `first`. */
function fitWidth(fit: LineFit, side: number, space: number, first = side): number {
  const shown = fit.shown > 0 ? first + (fit.shown - 1) * (side + space) : 0;
  const count = fit.folded > 0 ? Math.max(side, countWidth(fit)) : 0;
  return shown + count + (shown && count ? space : 0);
}

/** How wide the line is with its kinds and what's at work as `fits` say. */
export function lineWidth(kinds: Kinds, fits: LineFits, s: LineSize, m: LineMeasures): number {
  const widths = kinds.map(({ kind }, i) => fitWidth(fits.kinds[i], lineSide(kind, s), s.space, i === 0 ? m.first : undefined));
  if (kinds.length === 0 && m.none > 0) widths.push(m.none);
  if (s.work && fits.works.shown + fits.works.folded > 0) {
    // The line fades out after the last that waits, clear of the first at work.
    if (kinds.length > 0) widths.push(0);
    widths.push(fitWidth(fits.works, s.work.side, s.work.space));
  }
  if (!s.work && m.lights > 0) widths.push(m.lights);
  return widths.reduce((a, b) => a + b, 0) + Math.max(0, widths.length - 1) * s.gap;
}

const fitIn = (n: number, places: number): LineFit => (n <= places ? { shown: n, folded: 0 } : { shown: places - 1, folded: n - places + 1 });

/** Folds the line until it fits in `room`: the `works` sessions at work first, down to their count,
 *  since none of them waits on you; then a place at a time from the kind that has the most, the
 *  furthest back of those with as many, so a long tail of finished turns gives way before what
 *  needs you. The first of all always shows; any other kind can come down to its count alone. */
export function fitLine(kinds: Kinds, works: number, s: LineSize, m: LineMeasures, room: number): LineFits {
  const places = kinds.map(({ kind, n }) => Math.min(n, kind === 'needs' || kind === 'top' ? s.most.needs : s.most.rest));
  const least = kinds.map(({ n }, i) => (i === 0 ? Math.min(n, 2) : 1));
  let working = works;
  const fits = (): LineFits => ({ kinds: kinds.map(({ n }, i) => fitIn(n, places[i])), works: fitIn(works, working) });
  const over = () => lineWidth(kinds, fits(), s, m) > room;
  while (s.work && working > 1 && over()) working -= 1;
  while (over()) {
    let from = -1;
    places.forEach((p, i) => {
      if (p > least[i] && (from < 0 || p >= places[from])) from = i;
    });
    if (from < 0) break;
    places[from] -= 1;
  }
  return fits();
}

/** The most sessions at work that each have a light of their own, to point at; past that they're
 *  drawn close, three abreast and at most so many deep, as one thing that lists them. */
export const LIGHTS_ALONE = 5;
const LIGHTS_ABREAST = 3;
const LIGHTS_DEEP = 6;

/** How the lights of `n` sessions at work are drawn: each `alone`, or `drawn` of them close
 *  together. */
export function lightsOf(n: number): { alone: boolean; drawn: number } {
  return n <= LIGHTS_ALONE ? { alone: true, drawn: n } : { alone: false, drawn: Math.min(n, LIGHTS_ABREAST * LIGHTS_DEEP) };
}

/** How bright the light at `i` of `drawn` is: dimmer the further back, never out. */
export function lightAt(i: number, drawn: number, alone: boolean): number {
  const place = alone ? i : Math.floor(i / LIGHTS_ABREAST);
  const deep = alone ? drawn : Math.ceil(drawn / LIGHTS_ABREAST);
  return Math.round((1 - (0.6 * place) / deep) * 100) / 100;
}
