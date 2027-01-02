// A list whose rows change places without a jump. A board push can put a session under another
// heading, bring one in or take one out: its row slides to its new place and the ones around it
// make way, a row new to the list fades in, and one gone far fades in where it went rather than
// fly there. In a list you've scrolled, the rows you're looking at stay where they are as others
// come in above them: WebKit doesn't hold a scroller's place by itself.
//
// Only what the board does. A list you sort, group, filter or search another way (`scene`) is
// another list: it's just there, as a row you dragged is where you dropped it.
//
// It wraps the rows with no element of its own. Where each row is, is read just before React
// changes the page (`getSnapshotBeforeUpdate`, which no hook has) and again after, and only when
// the order changed, so a push that moves nothing costs nothing.

import { Component, type ReactNode, type RefObject } from 'react';
import { baseMs, moveBy, movesHere, stopped } from '../motion';

/** A row's place down its scroller's view. */
export interface RowPlace {
  top: number;
  height: number;
}
/** Where each row was, by its element id; a row or heading without one, by its element. */
export type RowPlaces = Map<string | Element, RowPlace>;

const inView = (s: RowPlace, view: number) => s.top < view && s.top + s.height > 0;

/** How far the scroller has to go for what's in view to stay where it is: as far as the topmost
 *  row in view that moved together with another did, so not with a row that left on its own. */
export function heldBy(before: RowPlaces, after: RowPlaces, view: number): number {
  const moved = [...before]
    .filter(([k, s]) => inView(s, view) && after.has(k))
    .sort(([, a], [, b]) => a.top - b.top)
    .map(([k, s]) => after.get(k)!.top - s.top);
  // Where the topmost stayed, nothing came in above it: a heading there was opened or folded.
  if (moved.length > 0 && Math.abs(moved[0]) < 1) return 0;
  const together = moved.find((d, i) => moved.some((e, j) => j !== i && Math.abs(e - d) < 1));
  return together ?? moved[0] ?? 0;
}

/** How a row comes to its place: slid there from `by`, or faded in, being new to the list or from
 *  too far to follow. None where it's still. */
export type Move = { by: number } | 'fades' | null;

export function moveOf(was: RowPlace | undefined, now: RowPlace, view: number): Move {
  if (!was) return inView(now, view) ? 'fades' : null;
  const by = was.top - now.top;
  if (Math.abs(by) < 1 || (!inView(was, view) && !inView(now, view))) return null;
  return Math.abs(by) > view / 2 ? 'fades' : { by };
}

/** The one that goes farthest goes over the others: it changed places, and they make way. */
export function framesOf(move: NonNullable<Move>): Keyframe[] {
  if (move === 'fades') return [{ opacity: 0 }, { opacity: 1 }];
  const zIndex = Math.round(Math.abs(move.by));
  return [{ transform: `translateY(${move.by}px)`, zIndex }, { transform: 'none', zIndex }];
}

/** How long after a drop the list still changes for it. */
const DROP_MS = 500;
let droppedAt = -Infinity;

/** A row was dropped at its new place by hand (useRowDrag.tsx). */
export function noteDrop(): void {
  droppedAt = Date.now();
}

interface ListGlideProps {
  /** The element the rows are in, and the one that scrolls it. */
  list: RefObject<HTMLElement | null>;
  scroller: RefObject<HTMLElement | null>;
  /** The rows in the order they're listed: they moved when it changes. */
  order: string;
  /** What you chose to see and how: another is another list. */
  scene: string;
  children: ReactNode;
}

export class ListGlide extends Component<ListGlideProps> {
  private running: Animation[] = [];

  private places(): RowPlaces {
    const { list, scroller } = this.props;
    const top = scroller.current?.getBoundingClientRect().top ?? 0;
    const rows = list.current?.querySelectorAll<HTMLElement>('.ca-lane, .ca-bay') ?? [];
    return new Map(
      [...rows].map((el) => {
        const r = el.getBoundingClientRect();
        return [el.id || el, { top: r.top - top, height: r.height }];
      }),
    );
  }

  getSnapshotBeforeUpdate(prev: ListGlideProps): RowPlaces | null {
    return prev.order !== this.props.order && prev.scene === this.props.scene ? this.places() : null;
  }

  componentDidUpdate(_prev: ListGlideProps, _state: unknown, before: RowPlaces | null) {
    const list = this.props.list.current;
    const el = this.props.scroller.current;
    if (!before || !list || !el) return;
    // Where each is going, not where a slide still under way has it.
    for (const run of this.running) stopped(run);
    this.running = [];
    let after = this.places();
    const view = el.clientHeight;
    // At its top a list shows what comes in there.
    if (el.scrollTop > 0) {
      const at = el.scrollTop;
      el.scrollTop += heldBy(before, after, view);
      const went = el.scrollTop - at;
      if (went !== 0) after = new Map([...after].map(([k, s]) => [k, { ...s, top: s.top - went }]));
    }
    if (!movesHere() || Date.now() - droppedAt < DROP_MS) return;
    const timing = { duration: baseMs(list), easing: 'ease-out' };
    for (const row of list.querySelectorAll<HTMLElement>('.ca-lane, .ca-bay')) {
      const now = after.get(row.id || row);
      const move = now && moveOf(before.get(row.id || row), now, view);
      if (!move) continue;
      this.running.push(moveBy(row, framesOf(move), timing));
    }
  }

  componentWillUnmount() {
    for (const run of this.running) stopped(run);
  }

  render() {
    return this.props.children;
  }
}
