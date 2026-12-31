// A menu that drops from a button in the quick panel: a filter field, then the options in
// sections, and below them a setting that goes with whatever is picked (the agent menu's effort).
// It's made for the keyboard: typing filters, ↑ ↓ move, ⏎ picks, ← → change the setting while
// the filter is empty, and Escape closes it and leaves the panel open. Native menus aren't used here: the panel doesn't activate
// Codealong, and a menu can't show usage meters or filter. Options seldom picked can be folded
// away behind one row at the end that says how many, and an option can put text in the filter
// rather than be picked, to go on typing from (a folder's path). What's typed keeps the options
// that have each word of it, in their order, unless the menu finds its own way (`find`: an agent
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
}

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
  /** The sections with what's typed in them, in the order to list them. */
  find?: (sections: PickerSection[], filter: string) => PickerSection[];
}

/** The row that opens the folded sections, as an option: no option's id starts with a NUL. */
const MORE = '\0more';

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

export function Picker({ sections, value, placeholder, onPick, onClose, empty = 'Nothing matches.', className, foot, onStep, onFilter, trigger, find = findListed }: PickerProps) {
  const [filter, setFilter] = useState('');
  const typed = (text: string) => {
    setFilter(text);
    onFilter?.(text);
  };
  const words = useMemo(() => filterWords(filter), [filter]);
  const [unfolded, setUnfolded] = useState(false);
  const shown = useMemo(() => {
    const folded = sections.filter((s) => s.folded);
    const open = unfolded || words.length > 0 || folded.some((s) => s.options.some((o) => o.id === value));
    const listed = find([...sections.filter((s) => !s.folded), ...(open ? folded : [])], filter);
    const more = open ? 0 : folded.reduce((n, s) => n + s.options.length, 0);
    if (more === 0) return listed;
    const row: PickerOption = { id: MORE, text: '', label: <span className="ca-picker-more">{[`${more} more`, folded.find((s) => s.away)?.away].filter(Boolean).join(', ')}</span>, lead: <Icon name="chevron-down" size={12} /> };
    return [...listed, { key: MORE, options: [row] }];
  }, [sections, words, filter, find, unfolded, value]);
  const pickable = useMemo(() => shown.flatMap((s) => s.options).filter((o) => !o.disabled), [shown]);
  // The option highlighted, by its line; as it opens, by the id picked.
  const [active, setActive] = useState<string | null>(() => {
    const o = sections.flatMap((s) => s.options).find((x) => x.id === value);
    return o ? lineOf(o) : value;
  });
  const box = useRef<HTMLDivElement>(null);
  const filterRef = useRef<HTMLInputElement>(null);
  const footRef = useRef<HTMLDivElement>(null);
  const activeOption = pickable.find((o) => lineOf(o) === active) ?? pickable.find((o) => o.id === active) ?? pickable[0] ?? null;
  const activeId = activeOption?.id ?? null;
  const highlight = (o: PickerOption | undefined) => setActive(o ? lineOf(o) : null);

  // A new filter starts from the best match.
  useEffect(() => {
    if (words.length > 0) highlight(pickable[0]);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- keyed on the words typed: options that change under the same filter leave the highlight where you moved it
  }, [words.join(' ')]);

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

  // The row in the folded sections' place opens them, leaving the first of them to pick; an
  // option that fills the filter goes on from what it puts there.
  const pick = (id: string) => {
    const fill = sections.flatMap((s) => s.options).find((o) => o.id === id)?.fill;
    if (fill !== undefined) {
      typed(fill);
      return;
    }
    if (id !== MORE) {
      onPick(id);
      return;
    }
    setUnfolded(true);
    highlight(sections.flatMap((s) => (s.folded ? s.options : [])).find((o) => !o.disabled));
  };

  const move = (delta: number) => {
    if (pickable.length === 0) return;
    const i = pickable.findIndex((o) => o === activeOption);
    highlight(pickable[Math.min(pickable.length - 1, Math.max(0, i + delta))]);
  };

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
              // An option's id may be empty: a schedule's No worktree.
              if (activeId !== null) pick(activeId);
            } else if (e.key === 'Escape') {
              e.preventDefault();
              e.stopPropagation();
              onClose();
            } else if (e.key === 'Tab') {
              handleFilterTab(e, footRef.current, onClose);
            } else if (onStep && !filter && (e.key === 'ArrowLeft' || e.key === 'ArrowRight') && !cmd(e) && !e.altKey && !e.shiftKey) {
              e.preventDefault();
              onStep(e.key === 'ArrowLeft' ? -1 : 1);
            }
          }}
        />
      </label>
      <div className="ca-picker-list" role="listbox">
        {shown.length === 0 && <p className="ca-picker-empty">{empty}</p>}
        {shown.map((s) => (
          <div key={s.key} className="ca-picker-section" role="group">
            {s.head && <div className="ca-picker-head">{s.head}</div>}
            {s.options.map((o) => (
              <button
                key={lineOf(o)}
                type="button"
                role="option"
                aria-selected={o.id === value}
                disabled={o.disabled}
                title={o.title}
                className={cx('ca-picker-opt', o.id === activeId && 'is-on', o.id === value && 'is-chosen')}
                onMouseMove={() => !o.disabled && o.id !== activeId && highlight(o)}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => pick(o.id)}
              >
                {o.lead}
                <span className="ca-picker-label">
                  <span className="ca-picker-title">{o.label}</span>
                  {o.detail && <span className="ca-picker-detail">{o.detail}</span>}
                </span>
                {o.trail}
              </button>
            ))}
          </div>
        ))}
      </div>
      {foot && (
        <div ref={footRef} className="ca-picker-foot" onKeyDown={(e) => handleFootKeyDown(e, footRef.current, filterRef.current, onClose)}>
          {foot}
        </div>
      )}
    </div>
  );
}
