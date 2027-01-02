// The head of the main window's list, above the scrolling body and level with the head of the panel
// beside it (PanelHead.tsx): what the page is and how many it lists (`ListTitle`), whose (`Whose`),
// how it shows (`ListTools`: its View menu, `ViewMenu`, with how it's sorted and grouped and how
// much a row says), and what adds to it. The filters narrowing it go under that as chips
// (`FilterChips`), and the list's find takes the title's place while it's open. ⌥⌘F or / from
// anywhere in the
// window (mainKeys.ts) open it, as ⌥⌘F filters a PR's files where they show (findKeys.ts): ⌘F finds
// in the whole window without narrowing anything (WindowFind.tsx). What's typed in it narrows the
// view's list to what matches (boardLists.ts), and the canvas fades the
// cards that don't. The keys in the field are the window's (mainKeys.ts): ↓ hands the list the
// keyboard, ⏎ opens the selected row, Escape clears the find and puts it away. Left with nothing
// typed, it goes away by itself; left with words, it stays, narrowing the list, until they're
// cleared. Finding sessions, todos and PRs anywhere, and starting work, is the quick panel's, the
// box in the title bar.

import { useRef, useState, type ReactNode, type RefObject } from 'react';
import { numberText } from '../format';
import { whoseChoices, whoseLabel, type WhoseId, type WhoseOffer } from '../whose';
import { Button, Chip, cx, Icon, Seg, Tabs } from './primitives';
import { useDismiss } from './useDismiss';

export function ListBar({ children }: { children: ReactNode }) {
  return <div className="ca-listbar">{children}</div>;
}

/** What the page is, and how many it lists, as the sidebar counts them. */
export function ListTitle({ children, count }: { children: ReactNode; count?: number | string }) {
  return (
    <h2 className="ca-listtitle">
      <span>{children}</span>
      {!!count && <small>{typeof count === 'number' ? numberText(count) : count}</small>}
    </h2>
  );
}

/** One of the words on a track in the list's head. */
export interface BarChoice<T extends string> {
  id: T;
  label: string;
  title?: string;
  /** Said quieter after it; none, or 0, says nothing. */
  count?: number | null;
}

interface BarChoicesProps<T extends string> {
  /** What they choose, for a screen reader. */
  label: string;
  choices: readonly BarChoice<T>[];
  picked: readonly string[];
  onPick: (id: T) => void;
  /** Where one is picked at a time and what's under the head is its panel: they're tabs, which
   *  ← → go through, by the ids `Tabs` makes of this. Buttons that say they're pressed without. */
  tabs?: string;
  className?: string;
}

/** What a list shows, picked in its head: each choice a word on one track, the ones picked raised
 *  off it, with no icon before them (ListBar.css `.ca-barchoices`). Whose rows is `Whose`, which
 *  words them; Team's are its own (TeamInbox.tsx). */
export function BarChoices<T extends string>({ label, choices, picked, onPick, tabs, className }: BarChoicesProps<T>) {
  const look = cx('ca-barchoices', className);
  if (tabs) return <Tabs className={look} label={label} idBase={tabs} tabs={choices.map((c) => ({ ...c, count: c.count || null }))} value={picked[0] as T} onPick={onPick} />;
  return (
    <div className={look} role="group" aria-label={label}>
      {choices.map((c) => (
        <button type="button" key={c.id} aria-pressed={picked.includes(c.id)} title={c.title} onClick={() => onPick(c.id)}>
          {c.label}
          {!!c.count && <> <span className="ca-tab-count">{numberText(c.count)}</span></>}
        </button>
      ))}
    </div>
  );
}

/** Whose rows a list shows, at its head's end, in the same words and order over every list
 *  (whose.ts): a page gives its people and its counts, and says whether they're `tabs`, one at a
 *  time, or buttons, for a list that takes several people at once or a choice that goes to another
 *  page. */
export function Whose<W extends WhoseId, P extends string = never>({ picked, onPick, tabs, ...offer }: WhoseOffer<W, P> & Pick<BarChoicesProps<W | P>, 'picked' | 'onPick' | 'tabs'>) {
  return <BarChoices className="ca-whose" label={whoseLabel(offer.of)} choices={whoseChoices(offer)} picked={picked} onPick={onPick} tabs={tabs} />;
}

/** A view's tools in the list's head, outside the list's listbox: its View menu. */
export function ListTools({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="ca-listtools" role="toolbar" aria-label={label}>
      {children}
    </div>
  );
}

/** How much each row of a list says: two lines, or one, the default. */
export type RowLines = 'two' | 'one';

export interface RowsOption {
  id: RowLines;
  label: string;
  icon: string;
  title: string;
}

/** Rows' two buttons, each tooltip saying what a row of the view shows that way. */
export function rowsOptions(two: string, one: string): RowsOption[] {
  return [
    { id: 'two', label: 'Two lines', icon: 'baseline-density-medium', title: `Two lines: ${two}` },
    { id: 'one', label: 'One line', icon: 'baseline-density-small', title: `One line: ${one}` },
  ];
}

/** One choice of a view's settings: how it sorts, groups or how much a row says. */
export interface ListOption<T extends string> {
  id: T;
  label: string;
  icon: string;
  title: string;
}

/** One of a view's settings in its View menu: its name, its choices as a segmented control, and
 *  what the View button says of it while it's off its default (`viewSetting`). */
export interface ViewSetting {
  label: string;
  control: ReactNode;
  /** The words the button adds for it, "by repo"; null at its default, where it says nothing. */
  said: string | null;
}

/** A label within a phrase: "by repo", and an abbreviation as it's written, "by CPU". */
const lowered = (label: string) => (label === label.toUpperCase() ? label : label.toLowerCase());

/** A setting for the View menu. `plain` is its default, which the button leaves unsaid; `say`
 *  words the choice that isn't, from its label. */
export function viewSetting<T extends string>(label: string, options: ListOption<T>[], value: T, plain: T, onPick: (id: T) => void, say: (label: string) => string): ViewSetting {
  const on = options.find((o) => o.id === value);
  return {
    label,
    said: value !== plain && on ? say(lowered(on.label)) : null,
    control: <Seg className="ca-viewmenu-seg" label={label} look="text" options={options} value={value} onPick={onPick} />,
  };
}

/** The words for a setting that's a sort or a grouping: "by repo". */
export const byWords = (label: string) => `by ${label}`;

/** Rows' setting: two lines a row, or one, the default. */
export function rowsSetting(options: RowsOption[], value: RowLines, onPick: (lines: RowLines) => void): ViewSetting {
  return viewSetting('Rows', options, value, 'one', onPick, (label) => label);
}

/** What a View menu has to set, for its button's tooltip while everything is at its default. */
function viewHas(settings: readonly Pick<ViewSetting, 'label'>[], filters: boolean): string {
  if (settings.length === 1 && !filters) return settings[0].label.toLowerCase();
  return settings.length ? (filters ? 'sort, groups, rows and filters' : 'sort, groups and rows') : 'filters';
}

/** A view's settings behind one round button: how its list is sorted and grouped and how much a row
 *  says, and under them what narrows it (ViewFilters.tsx), which the chips under the head say while
 *  any is on (`FilterChips`). The button names whatever setting isn't at its default, so the list's
 *  look reads without opening it; the popover stays up while you change several, and a press outside
 *  it or Escape puts it away. */
export function ViewMenu({ label, settings, filters }: { label: string; settings: ViewSetting[]; filters?: ReactNode }) {
  const [open, setOpen] = useState(false);
  const ref = useRef<HTMLDivElement>(null);
  useDismiss(ref, () => setOpen(false), { when: open });
  const said = settings.flatMap((s) => (s.said ? [s.said] : []));
  return (
    <div className="ca-viewmenu" ref={ref}>
      <button
        type="button"
        className={cx('ca-viewmenu-btn', said.length > 0 && 'is-changed')}
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={['View', ...said].join(' · ')}
        title={`${label}: ${said.length ? said.join(', ') : viewHas(settings, !!filters)}`}
        onClick={() => setOpen((o) => !o)}
      >
        <Icon name="adjustments-horizontal" size={17} />
        {said.length > 0 && <span className="ca-viewmenu-said">{said.join(' · ')}</span>}
      </button>
      {open && (
        <div className="ca-menu ca-viewmenu-pop" role="dialog" aria-label={label}>
          {settings.map((s) => (
            <div key={s.label} className="ca-viewmenu-row">
              <span className="ca-viewmenu-label">{s.label}</span>
              {s.control}
            </div>
          ))}
          {filters && <div className={cx('ca-viewmenu-filters', settings.length > 0 && 'is-under')}>{filters}</div>}
        </div>
      )}
    </div>
  );
}

/** A filter narrowing the list, as a chip under the list's head: its name, and how to take it off. */
export interface ListFilter {
  key: string;
  label: string;
  /** What it narrows to, which its × names: "Repos: atlas/api". */
  name: string;
  /** Its tooltip, where it says more than `name`: a label's description. */
  title?: string;
  clear: () => void;
}

/** The filters that narrow the view's list now, its View menu's, as chips under the list's head:
 *  each one's × takes it off, and with several, Clear takes them all. Nothing shows while none
 *  is on. */
export function FilterChips({ filters, onClearAll }: { filters: ListFilter[]; onClearAll: () => void }) {
  if (filters.length === 0) return null;
  return (
    <div className="ca-listfilters" role="group" aria-label="Filters">
      {filters.map((f) => (
        <Chip key={f.key} className="ca-listfilter" title={`Filtered to ${f.title ?? f.name}`} remove={{ label: `Stop filtering to ${f.name}`, title: 'Stop filtering', run: f.clear }}>
          <span className="ca-listfilter-label">{f.label}</span>
        </Chip>
      ))}
      {filters.length > 1 && (
        <button type="button" className="ca-linkbtn ca-listfilters-clear" onClick={onClearAll}>
          Clear
        </button>
      )}
    </div>
  );
}

interface ListFindProps {
  inputRef: RefObject<HTMLInputElement | null>;
  value: string;
  onChange: (value: string) => void;
  /** What the view finds in: "Find in sessions". */
  placeholder: string;
  /** The keyboard left the field. */
  onLeave: () => void;
  /** Clears what's typed and puts the find away. */
  onClose: () => void;
}

export function ListFind({ inputRef, value, onChange, placeholder, onLeave, onClose }: ListFindProps) {
  return (
    <div className="ca-listfind" role="search">
      <label className="ca-listfind-field">
        <Icon name="search" size={12} />
        <input ref={inputRef} value={value} placeholder={placeholder} aria-label={placeholder} spellCheck={false} onChange={(e) => onChange(e.target.value)} onBlur={onLeave} />
      </label>
      {/* The cursor stays in the field until the find goes away. */}
      <Button variant="ghost" size="sm" icon="x" title="Close (esc)" aria-label="Close find" onMouseDown={(e) => e.preventDefault()} onClick={onClose} />
    </div>
  );
}
