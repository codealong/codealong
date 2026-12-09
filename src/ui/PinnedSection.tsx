// The Pinned section at the top of the Sessions and PRs views: rows in your order. Drag
// one, or press ⌃⌘↑ ⌃⌘↓, to move it; drag any other row up here to pin it, and one of these down
// to the list to unpin it (useRowDrag.tsx). A snoozed pin is out of sight until the link on its
// heading shows it (boardLists.ts `asleepPins`), and back in its place when its snooze ends.

import type { ReactNode } from 'react';
import { snoozedWords } from '../snooze';
import { ReorderHint, SectionHeader } from './primitives';

/** The pins snoozed out of sight in a Pinned section, for the link on its heading. */
export interface SnoozedPins {
  /** Each one's name and what ends its snooze, as the Snooze menu says it (snooze.ts
   *  `snoozedWords`): a time, or its account having room, CI finishing. */
  pins: readonly { name: string; until: string }[];
  /** Whether they're listed with the rest now. */
  open: boolean;
  /** Shows them, or hides them again; none while a search lists them anyway. */
  onToggle?: () => void;
}

/** The toggle's data for a Pinned section's snoozed pins (`asleep`, boardLists.ts `asleepPins`),
 *  none without any: each one's name and its snooze (`said`); `open` and `onToggle` are their
 *  fold's (sectionFolds.ts `SNOOZED_PINS`). */
export function snoozedPinsOf<T>(asleep: readonly T[], said: (r: T) => { name: string; snooze: Parameters<typeof snoozedWords>[0] }, open: boolean, onToggle: (() => void) | undefined, now: number): SnoozedPins | undefined {
  if (asleep.length === 0) return undefined;
  return { pins: asleep.map((r) => ({ name: said(r).name, until: snoozedWords(said(r).snooze, now) })), open, onToggle };
}

interface PinnedSectionProps<T> {
  /** The pins listed, in your order. */
  items: T[];
  /** A pinned row, at its place among them. */
  row: (item: T, index: number) => ReactNode;
  folded?: boolean;
  onToggle?: () => void;
  snoozed?: SnoozedPins;
}

export function PinnedSection<T>({ items, row, folded, onToggle, snoozed }: PinnedSectionProps<T>) {
  // Its count is of every pin, the ones out of sight too, and the link shows or hides the sleeping ones.
  const away = snoozed && !snoozed.open ? snoozed.pins.length : 0;
  const toggle = !folded && snoozed && snoozed.pins.length > 0 ? <SnoozedPinsToggle {...snoozed} /> : undefined;
  const hint = toggle ?? (folded || items.length < 2 ? undefined : <ReorderHint hover />);
  return (
    <section className="ca-bayblock ca-pinned">
      <SectionHeader icon="pinned" label="Pinned" count={items.length + away} hint={hint} folded={folded} onToggle={onToggle} />
      {!folded && <div className="ca-bay-lanes">{items.map((item, index) => row(item, index))}</div>}
    </section>
  );
}

/** How many pins are snoozed, and a link to list them or hide them again — like Schedules'
 *  Finished and PRs' Merged & closed. Its tooltip names each and says when it's back. */
function SnoozedPinsToggle({ pins, open, onToggle }: SnoozedPins) {
  const one = pins.length === 1;
  const which = pins.map((p) => `${p.name}, until ${p.until}`).join('\n');
  const said = onToggle ? (open ? `listed until you hide ${one ? 'it' : 'them'}` : `out of sight until ${one ? 'it’s' : 'each is'} back`) : 'listed while you search';
  const title = `${pins.length} snoozed ${one ? 'pin' : 'pins'}, ${said}:\n${which}`;
  if (!onToggle) return <span title={title}>{pins.length} snoozed</span>;
  return (
    <button type="button" className="ca-linkbtn" aria-expanded={open} title={title} onClick={onToggle}>
      {open ? 'Hide snoozed' : `Show ${pins.length} snoozed`}
    </button>
  );
}
