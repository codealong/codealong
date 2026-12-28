// What waits on you as a line coming toward you, and what works as lights behind it
// (queueLine.ts), on the floating bar and in the notch (Bar.tsx, Notch.tsx). Each thing on it is
// its session's emblem, or a PR's or todo's icon, in a ring the color of what it waits as; what
// there's no room for is counted at the end of its kind, a click on which lists it. Floating, the
// first is named and the line is one row; across the open notch it's larger, says how many of each
// there are under it, and names the one you point at in their place, with the first few by name
// below (`LineNames`). Closed, the notch has the first few on the camera's left (`LineAhead`), and
// lights after their count on its right.

import { useCallback, useEffect, useLayoutEffect, useRef, useState, type ButtonHTMLAttributes, type CSSProperties, type MouseEvent, type PointerEvent, type RefObject } from 'react';
import { plain, ROW_READS, type NotchRow } from '../bar';
import { ago } from '../format';
import { fitLine, kindTone, LINE, lightAt, lightsOf, lineSide, lineTone, lineWords, type LineGroup, type LineKind, type LineLook, type LineMeasures, type LineTone } from '../queueLine';
import { stripWorkingFor } from '../rowSignal';
import type { BarItem } from '../types';
import { reviewLabel, sessionLabel, todoLabel } from './BarPills';
import { cx, Icon, SessionEmblem } from './primitives';
import { usePlaceWords, type PlaceWords } from './ProjectSaid';

/** What pointing at, clicking or dragging something on the line does. */
export type RowActs = Pick<ButtonHTMLAttributes<HTMLButtonElement>, 'onClick' | 'onContextMenu' | 'onPointerDown' | 'onPointerEnter' | 'onPointerMove' | 'onPointerLeave'>;

export interface LineActs {
  of: (row: NotchRow) => RowActs;
  /** A click on how many more of a kind there are: they're listed. */
  more: (kind: LineKind, folded: NotchRow[], e: MouseEvent<HTMLButtonElement>) => void;
  /** A click on the lights drawn close together: the sessions at work are listed. */
  works: (e: MouseEvent<HTMLButtonElement>) => void;
}

/** What a row says to a screen reader, and as a tooltip where nothing else says more. */
function rowLabel(row: NotchRow, now: number, place: PlaceWords): string {
  if (row.kind === 'session') return sessionLabel(row.item, now, place);
  return row.kind === 'review' ? reviewLabel(row.review, place) : todoLabel(row.todo, place);
}

const ICON: Partial<Record<LineTone, string>> = { reviews: 'pr', merges: 'merge', due: 'calendar-due' };

/** What a row is known by, in a ring `size` across: its session's emblem, else its title's first
 *  letter, as on the phone; a PR's or a todo's icon. */
function Face({ row, size }: { row: NotchRow; size: number }) {
  const icon = ICON[lineTone(row)];
  if (icon) return <Icon name={icon} size={Math.round(size * 0.52)} stroke={1.75} />;
  if (row.kind === 'session' && row.item.emblem) return <SessionEmblem emblem={row.item.emblem} of={row.key} size={Math.round(size * 0.58)} />;
  return (
    <span className="ca-line-letter" aria-hidden="true">
      {[...ROW_READS.titleOf(row).trim()][0]?.toUpperCase() ?? '?'}
    </span>
  );
}

/** Why a session goes ahead of the rest, on its ring: it paged you, or its work is urgent. */
function aheadIcon(row: NotchRow): string | null {
  if (row.kind !== 'session') return null;
  return row.item.paged ? 'bell-ringing' : row.item.urgent ? 'urgent' : null;
}

interface MarkProps {
  row: NotchRow;
  label: string;
  /** Its label as a tooltip: where no peek shows the session. */
  told: boolean;
  shown: boolean;
  dragged: boolean;
  acts: RowActs;
}

/** What makes a button of a row, whichever way it's drawn. */
function rowButton({ row, label, told, shown, dragged, acts }: MarkProps) {
  return { type: 'button' as const, 'aria-label': label, 'aria-pressed': shown, title: told && !shown ? label : undefined, 'data-key': row.key, ...acts, className: cx(`is-${lineTone(row)}`, shown && 'is-shown', dragged && 'is-dragged') };
}

function Bead({ size, named, first, ...mark }: MarkProps & { size: number; named: boolean; first: boolean }) {
  const { row } = mark;
  const { className, ...button } = rowButton(mark);
  const why = aheadIcon(row);
  const device = row.kind === 'session' ? row.item.device : undefined;
  return (
    <button {...button} className={cx('ca-line-bead', className, first && 'is-first', named && 'is-named', row.kind === 'session' && !!row.item.paged && 'is-paged')} style={named ? { height: size } : { width: size, height: size }}>
      <Face row={row} size={size} />
      {why && <Icon name={why} size={named ? 12 : 10} className={named ? undefined : 'ca-line-why'} />}
      {named && <span className="ca-line-title">{ROW_READS.titleOf(row)}</span>}
      {device && <i className={`ca-labeldot is-${device.color}`} aria-hidden="true" />}
    </button>
  );
}

/** Lights drawn and nothing to point at: close together, or in the closed notch. */
function Dots({ n }: { n: number }) {
  const { alone, drawn } = lightsOf(n);
  return (
    <span className={cx('ca-line-dots', alone && 'is-alone')} aria-hidden="true">
      {Array.from({ length: drawn }, (_, i) => (
        <i key={i} className="ca-line-dot" style={{ opacity: lightAt(i, drawn, alone) }} />
      ))}
    </span>
  );
}

const worksWords = (works: BarItem[]) => `${works.length} working:\n${works.map((i) => i.title).join('\n')}`;

/** What the page measures of the line after each time it's drawn, before it's seen: how wide the
 *  first is, and the words, and the room the line has. Fonts come after the first drawing, and
 *  the notch is dragged wider without the bar drawing again. */
function useMeasured(line: RefObject<HTMLDivElement | null>, look: LineLook, roomFor: ((drawn: number) => number) | undefined): { m: LineMeasures; room: number } {
  const [measured, setMeasured] = useState<{ m: LineMeasures; room: number }>({ m: { first: LINE[look].first, words: {}, works: 0, lights: 0 }, room: Infinity });
  const measure = useCallback(() => {
    const el = line.current;
    if (!el) return;
    // As laid out, not as drawn: the ring under the pointer is drawn larger, and measured so would
    // fold another off a full line. The words in whole points, as much as they could be over, and
    // as wide as they'd be where they've given way.
    const width = (sel: string) => el.querySelector<HTMLElement>(sel)?.offsetWidth ?? 0;
    const lights = width('.ca-line-works-in');
    const words: LineMeasures['words'] = {};
    for (const w of el.querySelectorAll<HTMLElement>('[data-words]')) words[w.dataset.words as LineKind] = w.scrollWidth + 1;
    const m = { first: width('.ca-line-bead') || LINE[look].first, words, works: Math.max(lights, el.querySelector<HTMLElement>('[data-works]')?.scrollWidth ?? 0), lights };
    const next = { m, room: roomFor ? roomFor(el.getBoundingClientRect().width) : el.clientWidth };
    // The same measures leave it as it is: a session dragged wider asks again every frame.
    setMeasured((was) => (JSON.stringify(was) === JSON.stringify(next) ? was : next));
  }, [line, look, roomFor]);
  useLayoutEffect(measure);
  useEffect(() => {
    const observer = new ResizeObserver(measure);
    if (line.current) observer.observe(line.current);
    document.fonts.addEventListener('loadingdone', measure);
    return () => {
      observer.disconnect();
      document.fonts.removeEventListener('loadingdone', measure);
    };
  }, [line, measure]);
  return measured;
}

export interface QueueLineProps {
  groups: LineGroup[];
  works: BarItem[];
  look: LineLook;
  /** The room there is for the line, given how wide it's drawn now; without it, its own width. */
  roomFor?: (drawn: number) => number;
  now: number;
  /** What the peek shows, or the notch does under the line. */
  shownKey: string | null;
  /** The session whose card is being dragged off the bar. */
  draggedKey: string | null;
  acts: LineActs;
}

export function QueueLine({ groups, works, look, roomFor, now, shownKey, draggedKey, acts }: QueueLineProps) {
  const place = usePlaceWords();
  const s = LINE[look];
  const open = look === 'open';
  const line = useRef<HTMLDivElement>(null);
  const { m, room } = useMeasured(line, look, roomFor);
  const { fits, wordless } = fitLine(groups.map((g) => ({ kind: g.kind, n: g.rows.length })), s, m, room);
  // The one under the pointer, named across the open notch in place of how many there are.
  const [over, setOver] = useState<{ key: string; from: number; to: number } | null>(null);
  const rows = [...groups.flatMap((g) => g.rows), ...works.map((item): NotchRow => ({ kind: 'session', key: item.key, item }))];
  const named = open && over ? rows.find((r) => r.key === over.key) : undefined;
  const pointed = (row: NotchRow): RowActs => {
    const on = acts.of(row);
    if (!open) return on;
    return {
      ...on,
      onPointerEnter: (e: PointerEvent<HTMLButtonElement>) => {
        const [r, of] = [e.currentTarget.getBoundingClientRect(), line.current?.getBoundingClientRect()];
        if (of) setOver({ key: row.key, from: r.left - of.left, to: of.right - r.right });
        on.onPointerEnter?.(e);
      },
      onPointerLeave: (e: PointerEvent<HTMLButtonElement>) => {
        setOver(null);
        on.onPointerLeave?.(e);
      },
    };
  };
  // Floating, a session's peek says the rest; docked there's none, and a PR or todo has none.
  const mark = (row: NotchRow): MarkProps => ({ row, label: rowLabel(row, now, place), told: open || row.kind !== 'session', shown: row.key === shownKey, dragged: row.key === draggedKey, acts: pointed(row) });
  const alone = lightsOf(works.length).alone;
  const vars = { '--line-first': `${s.first}px`, '--line-space': `${s.space}px`, '--line-gap': `${s.gap}px` } as CSSProperties;
  return (
    <div ref={line} className={cx('ca-line', open ? 'is-open' : 'is-row', named && 'is-naming', wordless && 'is-wordless')} style={vars}>
      {groups.map((g, i) => {
        const { shown, folded } = fits[i];
        const more = g.rows.slice(shown);
        const tone = kindTone(g);
        const next = groups[i + 1];
        const words = lineWords(g.kind, g.rows.length);
        const behind = next ? kindTone(next) : works.length ? 'working' : tone;
        const list = (e: MouseEvent<HTMLButtonElement>) => {
          e.preventDefault();
          e.stopPropagation();
          acts.more(g.kind, more, e);
        };
        return (
          <div key={g.kind} role="group" aria-label={`${g.rows.length} ${words}`} className={cx('ca-line-kind', `is-${tone}`)} style={{ '--behind': `var(--line-${behind})` } as CSSProperties}>
            <div className="ca-line-beads">
              {g.rows.slice(0, shown).map((row, n) => (
                <Bead key={row.key} {...mark(row)} size={i === 0 && n === 0 ? s.first : lineSide(g.kind, s)} first={i === 0 && n === 0} named={!open && i === 0 && n === 0} />
              ))}
              {folded > 0 && (
                <button
                  type="button"
                  className={cx('ca-line-bead', 'is-more', `is-${tone}`, more.some((r) => r.key === shownKey) && 'is-shown')}
                  style={{ minWidth: lineSide(g.kind, s), height: lineSide(g.kind, s) }}
                  title={`${folded} ${shown ? 'more ' : ''}${words}:\n${more.map((r) => ROW_READS.titleOf(r)).join('\n')}`}
                  onClick={list}
                  onContextMenu={list}
                >
                  {shown ? `+${folded}` : folded}
                </button>
              )}
            </div>
            {open && (
              <span className="ca-line-words" data-words={g.kind}>
                <b>{g.rows.length}</b> {words}
              </span>
            )}
          </div>
        );
      })}
      {groups.length === 0 && <span className="ca-line-none">Nothing waits on you</span>}
      {(works.length > 0 || (open && groups.length > 0)) && (
        <div className={cx('ca-line-kind ca-line-works', works.length === 0 && 'is-tail')} style={works.length || !groups.length ? undefined : ({ '--behind': `var(--line-${kindTone(groups[groups.length - 1])})` } as CSSProperties)} role={works.length ? 'group' : undefined} aria-label={works.length ? `${works.length} working` : undefined}>
          <div className="ca-line-beads">
            <div className="ca-line-works-in">
              {alone ? (
                works.map((item, i) => {
                  const { className, ...button } = rowButton(mark({ kind: 'session', key: item.key, item }));
                  return (
                    <button key={item.key} {...button} className={cx('ca-line-light', className, item.waiting && 'is-waiting')}>
                      <i className="ca-line-dot" style={{ opacity: lightAt(i, works.length, true) }} />
                    </button>
                  );
                })
              ) : (
                <button type="button" className={cx('ca-line-close', works.some((i) => i.key === shownKey) && 'is-shown')} title={worksWords(works)} onClick={acts.works} onContextMenu={acts.works}>
                  <Dots n={works.length} />
                </button>
              )}
            </div>
          </div>
          {open && works.length > 0 && (
            <span className="ca-line-words" data-works="">
              <b>{works.length}</b> working
            </span>
          )}
        </div>
      )}
      {named && over && (
        // Under the one it names, running to whichever end of the line is further.
        <span className={cx('ca-line-named', over.from > over.to && 'is-back')} aria-hidden="true" style={over.from <= over.to ? { left: over.from } : { right: over.to }}>
          <b>{ROW_READS.titleOf(named)}</b>
          <span className="ca-line-where">
            <span>{rowPlace(named, place)}</span>
            {rowAge(named, now) && <span>{` · ${rowAge(named, now)}`}</span>}
          </span>
        </span>
      )}
    </div>
  );
}

const rowPlace = (row: NotchRow, place: PlaceWords): string => (row.kind === 'session' ? place(row.item.project, row.item.callsign) : row.kind === 'review' ? place(row.review.project, row.review.repo) : row.todo.project);

/** How long a row has been as it is; a todo that never said when it came to wait says nothing. */
function rowAge(row: NotchRow, now: number): string {
  const since = ROW_READS.sinceOf(row);
  return since > 0 ? ago(since, now) : '';
}

/** What a row wants of you, or is doing, in a few words: a session's last word, a PR's or todo's
 *  place. How long it has been at work is the age beside it. */
const rowSays = (row: NotchRow, now: number, place: PlaceWords): string => plain((row.kind === 'session' && stripWorkingFor(row.item.detail)) || rowPlace(row, place), now);

/** How many the open notch names under its line. */
const NAMED = 3;

/** The first few on the line by name, then what's at work, under the line in the open notch until
 *  a session takes their place. */
export function LineNames({ groups, works, now, draggedKey, acts }: Pick<QueueLineProps, 'groups' | 'works' | 'now' | 'draggedKey' | 'acts'>) {
  const place = usePlaceWords();
  const rows = [...groups.flatMap((g) => g.rows), ...works.map((item): NotchRow => ({ kind: 'session', key: item.key, item }))].slice(0, NAMED);
  return rows.map((row) => {
    const { className, ...button } = rowButton({ row, label: rowLabel(row, now, place), told: true, shown: false, dragged: row.key === draggedKey, acts: acts.of(row) });
    return (
      <button key={row.key} {...button} className={cx('ca-line-row', className)}>
        <span className="ca-line-row-face">
          <Face row={row} size={27} />
        </span>
        <span className="ca-line-title">{ROW_READS.titleOf(row)}</span>
        <span className="ca-line-says">{rowSays(row, now, place)}</span>
        <span className="ca-line-age">{rowAge(row, now)}</span>
      </button>
    );
  });
}

const AHEAD_SIZE = { first: 22, rest: 19 };

/** The front of the line, on the closed notch's left: the first of `rows` largest, the rest
 *  running on behind it into the camera. */
export function LineAhead({ rows }: { rows: NotchRow[] }) {
  // Last to first, so each is over the one behind it.
  const ahead = [...rows].reverse();
  return (
    <span className={cx('ca-line-ahead', `is-${lineTone(rows[rows.length - 1])}`)} aria-hidden="true">
      {ahead.map((row, i) => {
        const first = i === ahead.length - 1;
        const size = first ? AHEAD_SIZE.first : AHEAD_SIZE.rest;
        return (
          <span key={row.key} className={cx('ca-line-bead', `is-${lineTone(row)}`, first && 'is-first')} style={{ width: size, height: size }}>
            <Face row={row} size={size} />
          </span>
        );
      })}
    </span>
  );
}

/** What works, on the closed notch's right after the count. */
export function LineWing({ works }: { works: number }) {
  return works > 0 ? (
    <span className="ca-line-wing">
      <Dots n={works} />
    </span>
  ) : null;
}

