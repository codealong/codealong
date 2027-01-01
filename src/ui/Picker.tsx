// A menu that drops from a button in the quick panel: a filter field, then the options in
// sections, and below them a setting that goes with whatever is picked (the agent menu's effort).
// It's made for the keyboard: typing filters, ↑ ↓ move, ⏎ picks, ← → change the setting while
// the filter is empty, and Escape closes it and leaves the panel open. Native menus aren't used here: the panel doesn't activate
// Codealong, and a menu can't show usage meters or filter. Options seldom picked can be folded
// away behind one row at the end that says how many, and an option can put text in the filter
// rather than be picked, to go on typing from (a folder's path). An option can have others inside it
// (a repo its worktrees), listed under it once → or its arrow opens it, and a section can stay in
// sight under the list. What's typed keeps the options that have each word of it, in their order, unless the menu finds its own way (`find`: an agent
// menu's, best first, find.ts).

import { useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type ReactNode } from 'react';
import { useDismiss } from './useDismiss';
import { cx, Icon } from './primitives';
import { bare, cmd, emacsCtrl, typed as typedMods } from '../platform';

export interface PickerOption {
  id: string;
  /** What it is, where picking it can come to ask for something else while the menu is open (a
   *  model's line, at another level): the highlight stays on it. Its id otherwise. */
  line?: string;
  /** What the filter matches, lowercased or not. */
  text: string;
  label: ReactNode;
  detail?: ReactNode;
  /** Shown at the start of the row. */
  lead?: ReactNode;
  /** Shown at the end of the row. */
  trail?: ReactNode;
  disabled?: boolean;
  title?: string;
  /** Picking it puts this in the filter instead, to go on typing from: a folder's path. */
  fill?: string;
  /** What finds it after the options called what's typed (find.ts): what Auto would start. */
  also?: string;
  /** Options it stands for, listed in its place where only they have what's typed (find.ts): a
   *  model at each of its levels. */
  finer?: PickerOption[];
  /** A version typed may be its own, which it doesn't say (find.ts). */
  unversioned?: boolean;
  /** What's inside it, listed under it once → or the arrow at its end opens it, while nothing is
   *  typed and there's more than one thing to pick there. It's still an option of its own. */
  inside?: PickerInside;
}

export interface PickerInside {
  options: PickerOption[];
  /** Seldom picked: behind a row that says how many, as a folded section is, where there are several. */
  more: PickerOption[];
  /** What the arrow opens, on hover. */
  title: string;
}

/** An option as the menu lists it: `under` the one it's inside. */
type Line = PickerOption & { under?: string };

const lineOf = (o: PickerOption): string => o.line ?? o.id;

export interface PickerSection {
  key: string;
  head?: ReactNode;
  options: PickerOption[];
  /** Seldom picked: listed after the other sections, and only once the row in their place is
   *  opened, while the filter looks through them, or while they hold the option picked. */
  folded?: boolean;
  /** What the row that opens it says of what's folded away, after how many: where they are. */
  away?: string;
  /** In sight under the list, side by side, while nothing is typed. */
  apart?: boolean;
}

interface PickerProps {
  sections: PickerSection[];
  value: string | null;
  placeholder: string;
  onPick: (id: string) => void;
  onClose: () => void;
  /** Said when the filter leaves nothing. */
  empty?: string;
  className?: string;
  /** A setting under the options, which stays put while they're filtered. */
  foot?: ReactNode;
  /** ← or → while the filter is empty, for the setting below. */
  onStep?: (delta: -1 | 1) => void;
  /** What's typed in the filter, as it changes: for options that depend on it. */
  onFilter?: (text: string) => void;
  /** The button that opens it, where that isn't beside it: a press there closes it by itself. */
  trigger?: string;
  /** The option opened, with what's inside it listed, as the menu opens. */
  opened?: string | null;
  /** The sections with what's typed in them, in the order to list them. */
  find?: (sections: PickerSection[], filter: string) => PickerSection[];
}

/** The row that opens the folded sections, as an option, and with an option's id after it, the
 *  rest of what's inside that one: no option's id starts with a NUL. */
const MORE = '\0more';

const inIt = (o: PickerOption): PickerOption[] => (o.inside ? [...o.inside.options, ...o.inside.more] : []);
/** Whether it's the option `id`, or that one is inside it. */
const holds = (o: PickerOption, id: string | null): boolean => o.id === id || inIt(o).some((x) => x.id === id);
const opensUp = (o: PickerOption): boolean => inIt(o).length > 1;

/** The options as listed: what's inside each one opened under it, the seldom picked of them once
 *  their own row is opened, or while they hold the option picked. */
function withInside(options: PickerOption[], opened: ReadonlySet<string>, value: string | null): Line[] {
  return options.flatMap((o): Line[] => {
    if (!o.inside || !opensUp(o) || !opened.has(o.id)) return [o];
    const { options: first, more } = o.inside;
    const row = `${MORE}${o.id}`;
    const rest = more.length < 2 || opened.has(row) || more.some((x) => x.id === value) ? more : [{ id: row, text: '', label: <span className="ca-picker-more">{`${more.length} more`}</span> }];
    return [o, ...[...first, ...rest].map((x) => ({ ...x, under: o.id }))];
  });
}

/** The words of what's typed in the filter, each of which an option's text must have. */
export function filterWords(filter: string): string[] {
  return filter.toLowerCase().split(/\s+/).filter(Boolean);
}

/** Every filter word in the option's text: what the menu lists for what's typed. */
export function matches(o: Pick<PickerOption, 'text'>, words: string[]): boolean {
  const t = o.text.toLowerCase();
  return words.every((w) => t.includes(w));
}

/** The options with every word typed, in the order they're listed. */
function findListed(sections: PickerSection[], filter: string): PickerSection[] {
  const words = filterWords(filter);
  return sections.map((s) => ({ ...s, options: s.options.filter((o) => matches(o, words)) })).filter((s) => s.options.length > 0);
}

const FOOT_FOCUSABLE = 'button:not(:disabled), [href], input:not(:disabled), [tabindex]:not([tabindex="-1"])';

/** Enabled focusable controls in the picker's foot, in DOM order. */
function footFocusables(foot: HTMLElement | null): HTMLElement[] {
  return foot ? Array.from(foot.querySelectorAll<HTMLElement>(FOOT_FOCUSABLE)) : [];
}

/** Tab from the filter input moves into the foot when it has a focusable control; Shift+Tab or
 *  an empty foot closes the picker. */
function handleFilterTab(e: ReactKeyboardEvent<HTMLInputElement>, foot: HTMLElement | null, onClose: () => void) {
  const first = bare(e) ? footFocusables(foot)[0] : undefined;
  if (first) {
    e.preventDefault();
    first.focus();
  } else {
    onClose();
  }
}

/** Keyboard navigation inside `.ca-picker-foot`: Escape closes without leaking to ancestors,
 *  Shift+Tab returns to the filter input from the first control, and Tab closes past the last. */
function handleFootKeyDown(e: ReactKeyboardEvent<HTMLDivElement>, foot: HTMLElement | null, filter: HTMLInputElement | null, onClose: () => void) {
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    onClose();
    return;
  }
  if (e.key !== 'Tab' || !typedMods(e)) return;
  const items = footFocusables(foot);
  const at = items.indexOf(document.activeElement as HTMLElement);
  if (e.shiftKey) {
    e.preventDefault();
    (at > 0 ? items[at - 1] : filter)?.focus();
  } else if (at >= 0 && at < items.length - 1) {
    e.preventDefault();
    items[at + 1].focus();
  } else {
    onClose();
  }
}

interface PickerListArgs extends Required<Pick<PickerProps, 'sections' | 'value' | 'find' | 'opened'>> {
  filter: string;
  /** The words of it. */
  words: string[];
}

/** The sections as listed: with something typed, what it finds of all of them; else what's inside
 *  each option opened under it, the folded ones behind a row of their own, unless that's opened
 *  (`openIds`) or they hold the option picked, and the ones that stay apart last. */
function listSections({ sections, value, find, filter, words }: PickerListArgs, openIds: ReadonlySet<string>): (PickerSection & { options: Line[] })[] {
  const folded = sections.filter((s) => s.folded);
  const open = openIds.has(MORE) || words.length > 0 || folded.some((s) => s.options.some((o) => holds(o, value)));
  const listed = find([...sections.filter((s) => !s.folded), ...(open ? folded : [])], filter);
  if (words.length > 0) return listed;
  const lists = listed.map((s) => ({ ...s, options: withInside(s.options, openIds, value) }));
  const more = open ? 0 : folded.reduce((n, s) => n + s.options.length, 0);
  const row: PickerOption = { id: MORE, text: '', label: <span className="ca-picker-more">{[`${more} more`, folded.find((s) => s.away)?.away].filter(Boolean).join(', ')}</span>, lead: <Icon name="chevron-down" size={12} /> };
  return [...lists.filter((s) => !s.apart), ...(more === 0 ? [] : [{ key: MORE, options: [row] }]), ...lists.filter((s) => s.apart)];
}

/** What a menu lists, which of it is open, and the option highlighted, with what the keys do to them. */
function usePickerList(args: PickerListArgs) {
  const { sections, value, filter, words, find, opened } = args;
  // The options opened, and the rows that stand for what's folded away (`MORE`).
  const [openIds, setOpenIds] = useState<ReadonlySet<string>>(() => new Set(opened === null ? [] : [opened]));
  const shown = useMemo(() => listSections({ sections, value, find, filter, words, opened }, openIds), [sections, value, find, filter, words, opened, openIds]);
  const pickable = useMemo(() => shown.flatMap((s) => s.options).filter((o) => !o.disabled), [shown]);
  // The option highlighted, by its line; as it opens, by the id picked, or the one that's inside.
  const [line, setLine] = useState<string | null>(() => {
    const there = shown.flatMap((s) => s.options);
    const o = there.find((x) => x.id === value) ?? there.find((x) => holds(x, value));
    return o ? lineOf(o) : value;
  });
  const active = pickable.find((o) => lineOf(o) === line) ?? pickable.find((o) => o.id === line) ?? pickable[0] ?? null;
  const activeId = active?.id ?? null;
  const highlight = (o: PickerOption | undefined) => setLine(o ? lineOf(o) : null);

  // A new filter starts from the best match.
  useEffect(() => {
    if (words.length > 0) highlight(pickable[0]);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on the words typed: options that change under the same filter leave the highlight where you moved it
  }, [words.join(' ')]);

  const move = (delta: number) => {
    if (pickable.length === 0) return;
    const i = pickable.findIndex((o) => o === active);
    highlight(pickable[Math.min(pickable.length - 1, Math.max(0, i + delta))]);
  };
  const setOpen = (id: string, open: boolean) => setOpenIds((ids) => new Set(open ? [...ids, id] : [...ids].filter((x) => x !== id)));
  /** Opens or closes what's inside an option, which is then the one highlighted. */
  const toggle = (o: Line) => {
    setOpen(o.id, !openIds.has(o.id));
    highlight(o);
  };
  /** Opens what the row `id` stands for, leaving the first of it to pick. */
  const unfold = (id: string) => {
    setOpen(id, true);
    const within = sections.flatMap((s) => s.options).find((o) => `${MORE}${o.id}` === id);
    highlight((within?.inside?.more ?? sections.flatMap((s) => (s.folded ? s.options : []))).find((o) => !o.disabled));
  };
  /** → opens what's inside the option highlighted, then goes into it, and ← goes back out and
   *  closes it: whether there was anything to open or close. */
  const stepInside = (delta: -1 | 1): boolean => {
    const canOpen = !!active && opensUp(active);
    const open = canOpen && openIds.has(active.id);
    if (delta === -1 && active?.under !== undefined) highlight(pickable.find((x) => x.id === active.under));
    else if (delta === 1 && open) move(1);
    else if (canOpen && open === (delta === -1)) toggle(active);
    else return false;
    return true;
  };

  const opens = words.length === 0 && sections.some((s) => s.options.some(opensUp));
  /** How a line shows (`PickerLine`). */
  const lineFor = (o: Line) => ({ on: o.id === activeId, chosen: holds(o, value), open: opens ? openIds.has(o.id) : null, onPoint: () => void (!o.disabled && o.id !== activeId && highlight(o)), onOpen: () => toggle(o) });
  return { shown, apart: words.length > 0 ? [] : shown.filter((s) => s.apart), active, activeId, lineFor, unfold, move, stepInside };
}

interface PickerLineProps {
  o: Line;
  on: boolean;
  chosen: boolean;
  /** Whether what's inside it is listed; null in a menu where nothing opens, which keeps no room
   *  for the arrow. */
  open: boolean | null;
  onPoint: () => void;
  onPick: () => void;
  onOpen: () => void;
}

/** One option of a menu. */
function PickerLine({ o, on, chosen, open, onPoint, onPick, onOpen }: PickerLineProps) {
  const opens = opensUp(o);
  return (
    <button
      type="button"
      role="option"
      aria-selected={chosen}
      aria-expanded={opens && open !== null ? open : undefined}
      disabled={o.disabled}
      title={o.title}
      className={cx('ca-picker-opt', on && 'is-on', chosen && 'is-chosen', o.under !== undefined && 'is-under')}
      onMouseMove={onPoint}
      onMouseDown={(e) => e.preventDefault()}
      onClick={onPick}
    >
      {o.lead}
      <span className="ca-picker-label">
        <span className="ca-picker-title">{o.label}</span>
        {o.detail && <span className="ca-picker-detail">{o.detail}</span>}
      </span>
      {o.trail}
      {open !== null && (
        <span
          className={cx('ca-picker-open', opens && 'ca-quiet')}
          title={opens ? o.inside?.title : undefined}
          onClick={(e) => {
            if (!opens) return;
            e.stopPropagation();
            onOpen();
          }}
        >
          {opens && <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />}
        </span>
      )}
    </button>
  );
}

export function Picker({ sections, value, placeholder, onPick, onClose, empty = 'Nothing matches.', className, foot, onStep, onFilter, trigger, opened = null, find = findListed }: PickerProps) {
  const [filter, setFilter] = useState('');
  const typed = (text: string) => {
    setFilter(text);
    onFilter?.(text);
  };
  const words = useMemo(() => filterWords(filter), [filter]);
  const { shown, apart, active, activeId, lineFor, unfold, move, stepInside } = usePickerList({ sections, value, filter, words, find, opened });
  const box = useRef<HTMLDivElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const footRef = useRef<HTMLDivElement>(null);

  // It opens with the option picked in the middle, what's around it in view; from there the list
  // moves no more than it has to.
  const placed = useRef(false);
  useEffect(() => {
    const on = box.current?.querySelector<HTMLElement>('.ca-picker-opt.is-on');
    const list = on?.closest<HTMLElement>('.ca-picker-list');
    // Not `scrollIntoView` in the middle, which would move the page under the menu too.
    if (on && list && !placed.current) list.scrollTop = on.offsetTop - list.offsetTop - (list.clientHeight - on.offsetHeight) / 2;
    else on?.scrollIntoView({ block: 'nearest' });
    placed.current = true;
  }, [activeId]);

  // A press anywhere else closes it, on another menu's button too; its own button, beside it,
  // closes it itself.
  useDismiss(box, onClose, {
    inside: (t) => {
      if (trigger && t.closest(trigger)) return true;
      const own = box.current?.parentElement;
      return !!own && t.closest('[data-picker-trigger]')?.parentElement === own;
    },
  });

  // The row in the folded options' place opens them; an option that fills the filter goes on from
  // what it puts there.
  const pick = (o: PickerOption) => {
    if (o.fill !== undefined) typed(o.fill);
    else if (o.id.startsWith(MORE)) unfold(o.id);
    else onPick(o.id);
  };
  const line = (o: Line) => <PickerLine key={lineOf(o)} o={o} {...lineFor(o)} onPick={() => pick(o)} />;
  return (
    <div ref={box} className={cx('ca-picker', className)} role="dialog">
      <label className="ca-picker-find">
        <Icon name="search" size={14} />
        <input
          ref={filterRef}
          className="ca-picker-filter"
          value={filter}
          autoFocus
          spellCheck={false}
          autoCorrect="off"
          autoCapitalize="off"
          placeholder={placeholder}
          aria-label={placeholder}
          onChange={(e) => typed(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'ArrowDown' || emacsCtrl(e, 'n')) {
              e.preventDefault();
              move(1);
            } else if (e.key === 'ArrowUp' || emacsCtrl(e, 'p')) {
              e.preventDefault();
              move(-1);
            } else if (e.key === 'Enter') {
              e.preventDefault();
              e.stopPropagation();
              if (active) pick(active);
            } else if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            } else if (e.key === 'Tab') {
              handleFilterTab(e, footRef.current, onClose);
            } else if (!filter && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !cmd(e) && !e.altKey && !e.shiftKey) {
              const delta = e.key === 'ArrowLeft' ? -1 : 1;
              const stepped = stepInside(delta);
              if (stepped || onStep) e.preventDefault();
              if (!stepped) onStep?.(delta);
            }
          }}
        />
      </label>
      <div className="ca-picker-list" role="listbox">
        {shown.length === 0 && <p className="ca-picker-empty">{empty}</p>}
        {shown.filter((s) => !apart.includes(s)).map((s) => (
          <div key={s.key} className="ca-picker-section" role="group">
            {s.head && <div className="ca-picker-head">{s.head}</div>}
            {s.options.map(line)}
          </div>
        ))}
      </div>
      {apart.length > 0 && (
        <div className="ca-picker-foot ca-picker-apart" role="listbox">
          {/* What's beside a name in the list is on hover here. */}
          {apart.flatMap((s) => s.options).map((o) => line({ ...o, title: o.title ?? (typeof o.detail === 'string' ? o.detail : undefined) }))}
        </div>
      )}
      {foot && (
        <div ref={footRef} className="ca-picker-foot" onKeyDown={(e) => handleFootKeyDown(e, footRef.current, filterRef.current, onClose)}>
          {foot}
        </div>
      )}
    </div>
  );
}
