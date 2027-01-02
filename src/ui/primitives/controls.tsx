// Buttons, checkboxes, auto-growing text boxes, dialogs, segmented controls, pick chips, and tabs.

import type { ButtonHTMLAttributes, CSSProperties, FormEvent, KeyboardEvent as ReactKeyboardEvent, ReactNode, TextareaHTMLAttributes } from 'react';
import { createContext, forwardRef, useContext, useId, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { numberText } from '../../format';
import { typed } from '../../platform';
import { useFocusTrap } from '../focusTrap';
import { useEscape } from '../useDismiss';
import { cx, Icon, Kbd } from './glyphs';
import { PanelBack } from './list';

interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: 'primary' | 'secondary' | 'ghost';
  size?: 'md' | 'sm';
  icon?: string;
  kbd?: string[];
  children?: ReactNode;
}

export function Button({ variant = 'secondary', size = 'md', icon, kbd, children, className, ...rest }: ButtonProps) {
  return (
    <button type="button" {...rest} className={cx('ca-btn', `ca-btn--${variant}`, `ca-btn--${size}`, !children && 'is-icon', className)}>
      {icon && <Icon name={icon} size={size === 'sm' ? 14 : 16} />}
      {children && <span>{children}</span>}
      {kbd && <Kbd keys={kbd} />}
    </button>
  );
}

interface IconButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  /** What it does, said by a screen reader, and on hover where there's no `title` that says more. */
  label: string;
  icon?: string;
  iconSize?: number;
  stroke?: number;
  /** In place of its icon, something else drawn as small: how loud it is while it listens. */
  children?: ReactNode;
}

/** A button that's an icon alone, with nothing behind it until it's pointed at (controls.css
 *  `.ca-quiet`). `className` gives it its size and place. One with a border or a fill of its own is
 *  a `Button`. */
export function IconButton({ label, icon, iconSize = 14, stroke, children, title = label, className, ...rest }: IconButtonProps) {
  return (
    <button type="button" aria-label={label} title={title} {...rest} className={cx('ca-quiet is-icon', className)}>
      {children ?? (icon && <Icon name={icon} size={iconSize} stroke={stroke} />)}
    </button>
  );
}

/** A checkbox as Codealong draws it, the same in WebKit and Chrome: the real one stays for the
 *  keyboard and screen readers, unseen, and a drawn box shows its state (controls.css
 *  `.ca-checkbox`). It's the box alone; what it's for goes beside it, in the label it's in. */
export function CheckBox({ checked, onChange, disabled, onKeyDown, ariaLabel }: { checked: boolean; onChange: (on: boolean) => void; disabled?: boolean; onKeyDown?: (e: ReactKeyboardEvent<HTMLInputElement>) => void; ariaLabel?: string }) {
  return (
    <span className="ca-checkbox">
      <input type="checkbox" checked={checked} disabled={disabled} aria-label={ariaLabel} onChange={(e) => onChange(e.target.checked)} onKeyDown={onKeyDown} />
      <span className="ca-checkbox-face" aria-hidden="true">
        <Icon name="check" size={11} stroke={2.5} />
      </span>
    </span>
  );
}

interface BoxTextProps extends Omit<TextareaHTMLAttributes<HTMLTextAreaElement>, 'placeholder' | 'value' | 'rows'> {
  value: string;
  /** What the empty box says. */
  hint: string;
  /** The most lines it grows to before it scrolls. */
  lines: number;
}

/** The text of a box to write in (a session's reply, a PR's review). It grows with what's
 *  written, wrapped lines as well as new ones, up to `lines`, and then scrolls: a copy of what it
 *  shows, laid out in its place as the textarea lays out its text, gives it its height, with
 *  nothing measured. The copy is the hint while the box is empty, drawn over it in place of the
 *  textarea's own placeholder, and what's written after, unseen. WebKit lays a placeholder out as
 *  wide as its box times a card's CSS zoom (zoom.ts), so in a card drawn at a zoom the empty box
 *  scrolled sideways and a long hint was cut off, and no CSS on `::placeholder` takes it out of
 *  the layout (checked in a WKWebView on 2026-10-06). The hint is the textarea's
 *  `aria-placeholder`, for a screen reader.
 *
 *  The first time it's focused, the caret goes to the end of what's in it. WebKit puts it at the
 *  start of a box focused for the first time without being told where, as a key pressed with
 *  nothing focused does in the peek, the notch and the waiting window, so the key went in before
 *  the draft. After that WebKit puts the caret back where it was left, and a click places it
 *  where it lands, after the focus (checked in a WKWebView on 2026-10-12). */
export const BoxText = forwardRef<HTMLTextAreaElement, BoxTextProps>(function BoxText({ value, hint, lines, onFocus, ...rest }, ref) {
  const placed = useRef(false);
  return (
    <div className="ca-composer-text" style={{ '--ca-box-lines': lines } as CSSProperties}>
      <textarea
        ref={ref}
        value={value}
        rows={1}
        aria-placeholder={hint}
        {...rest}
        onFocus={(e) => {
          if (!placed.current) {
            placed.current = true;
            const end = e.currentTarget.value.length;
            e.currentTarget.setSelectionRange(end, end);
          }
          onFocus?.(e);
        }}
      />
      {/* The space after the text gives a last line that's empty its height. */}
      <span className={cx('ca-composer-copy', value === '' && 'ca-composer-hint')} aria-hidden="true">
        {value === '' ? hint : `${value} `}
      </span>
    </div>
  );
});

interface DialogProps {
  title: string;
  /** A sentence or two under the title: what it's for. */
  lede?: ReactNode;
  /** While it works (saving, closing terminals): Escape, a press outside and its ✕ wait. */
  busy?: boolean;
  onClose: () => void;
  /** Makes it a form: Return in a field, or a `type="submit"` button in the foot, runs this. */
  onSubmit?: () => void;
  /** The buttons at the foot's end: the one that does it last. */
  foot?: ReactNode;
  /** What the foot says or offers at its start: a count, a way to clear it. */
  aside?: ReactNode;
  /** The dialog's own class, for its width and what's in it. */
  className?: string;
  /** Drawn in its host's place (`DialogHost`) rather than where it's rendered: one opened from
   *  deep inside a card or from a card the pointer brought up (a PR's merge box, MergeBox.tsx). */
  lifted?: boolean;
  /** A page in place of what the window shows, rather than over it with a scrim (a bot's settings,
   *  BotDialog.tsx): the way back in place of its ✕, and what else its strip offers. It keeps the
   *  keyboard as a dialog does; the pointer can go to what's beside it. */
  page?: { back: string; end?: ReactNode };
  /** Drawn in the header's place, given the id its title has to have: a file's name with where it
   *  is and what can be done to it (filePreview/FilePreview.tsx), its own ✕ among them. */
  head?: (id: string) => ReactNode;
  /** Keys pressed in it, before the window's. */
  onKeyDown?: (e: ReactKeyboardEvent) => void;
  children?: ReactNode;
}

/** Where a `lifted` dialog goes, and what it keeps up while it's up. A session's or a PR's card
 *  in a floating window (`.ca-reply`) gives its own element, so a dialog covers the card rather
 *  than the window, which in the notch is taller than the card and would put it below what's
 *  seen; elsewhere it's the window's body. A card the pointer brought up (HoverCard.tsx) gives
 *  `keep`, which holds it up, and its dismissal off, while a dialog opened from it is up: a
 *  press, a key or the window going to the background is the dialog's then. */
export interface DialogHost {
  place: Element | null;
  /** Called as a dialog inside opens; what it returns, as it closes. */
  keep?: () => () => void;
}

export const DialogHostContext = createContext<DialogHost>({ place: null });

/** A card's own element as the place its lifted dialogs go: the ref for the element, and the
 *  host to give what's inside it (`DialogHostContext`). */
export function useDialogPlace(): [(el: HTMLElement | null) => void, DialogHost] {
  const [place, setPlace] = useState<HTMLElement | null>(null);
  const host = useMemo(() => ({ place }), [place]);
  return [setPlace, host];
}

/** A dialog over the window: every one is this. It owns what they share: the scrim and a press
 *  on it, Escape (after any popover open inside it, `useEscape`), its name for a screen reader,
 *  its header and ✕, and the keyboard, which it takes as it opens, keeps (Tab goes round it,
 *  not out to the window behind, `useFocusTrap`) and hands back to what had it; and, opened from
 *  a card the pointer brought up, the card kept up under it (`DialogHost`). */
export function Dialog({ title, lede, busy = false, onClose, onSubmit, foot, aside, className, lifted = false, page, head, onKeyDown, children }: DialogProps) {
  const id = useId();
  const box = useRef<HTMLDivElement & HTMLFormElement>(null);
  const host = useContext(DialogHostContext);
  const close = () => {
    if (!busy) onClose();
  };
  useEscape(close);
  useFocusTrap(box);
  const { keep } = host;
  // Synchronous at commit so a host card hides and pauses its dismissal before paint or any event
  // on the newly mounted dialog.
  useLayoutEffect(() => keep?.(), [keep]);
  const Box = onSubmit ? 'form' : 'div';
  const dialog = (
    <Box
      ref={box}
      className={cx('ca-dialog', page && 'is-page', className)}
      role="dialog"
      aria-modal="true"
      aria-labelledby={id}
      // It takes the keyboard itself when nothing in it does, only so Tab starts inside it:
      // it draws no ring for that.
      tabIndex={-1}
      style={{ outline: 'none' }}
      onKeyDown={onKeyDown}
      onSubmit={
        onSubmit &&
        ((e: FormEvent) => {
          e.preventDefault();
          onSubmit();
        })
      }
    >
      {head ? head(id) : <header className="ca-dialog-head">
        {page && <PanelBack back={{ label: page.back, onBack: close }} strip />}
        <h2 id={id}>{title}</h2>
        {page ? page.end : <Button variant="ghost" size="sm" icon="x" aria-label="Close" onClick={onClose} disabled={busy} />}
      </header>}
      {lede && <p className="ca-dialog-lede">{lede}</p>}
      {children}
      {/* One that does what it shows as it's used (a team's settings) has nothing for a foot. */}
      {(foot != null || aside != null) && (
        <footer className="ca-dialog-foot">
          {aside ?? <span />}
          {/* The two names the styles have for a foot's buttons, until they have one. */}
          <span className="ca-previewdlg-actions ca-idle-actions">{foot}</span>
        </footer>
      )}
    </Box>
  );
  if (page) return dialog;
  const over = (
    <div
      className="ca-scrim"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) close();
      }}
    >
      {dialog}
    </div>
  );
  return lifted ? createPortal(over, host.place ?? document.body) : over;
}

/** One choice of a segmented control. */
export interface SegOption<T> {
  id: T;
  label: string;
  /** Said after the label, quieter, as a tab's count is: how long ago, say. */
  note?: string;
  title?: string;
  /** Drawn before the label, or in its place (`look`). */
  icon?: string;
  disabled?: boolean;
}

interface SegProps<T> {
  options: readonly SegOption<T>[];
  /** The choice that's on. Null is a choice of its own where an option has it for its id (the
   *  account's own effort), and otherwise none of them. */
  value: T | null;
  onPick: (id: T) => void;
  /** What it chooses, for a screen reader: in words, or the id of the element that says it. */
  label?: string;
  labelledBy?: string;
  className?: string;
  title?: string;
  disabled?: boolean;
  /** What a choice draws: its icon then its label, its label alone (`text`), or its icon alone
   *  (`icon`), where the label is its name and, with no title of its own, its tooltip. */
  look?: 'both' | 'text' | 'icon';
  iconSize?: number;
  /** Choices that turn on and off, none of which need be on (where the bar goes): buttons that
   *  say whether they're pressed, where the others are radios. */
  toggles?: boolean;
  /** A press leaves the keyboard where it is: under a menu whose filter is being typed in. */
  keepsFocus?: boolean;
}

/** A segmented control: a few choices side by side, one of them on. Every one in the app is
 *  this, so they look, read and say what's on the same way. Picking the choice that's on calls
 *  `onPick` too; a caller for whom that would do something says so itself. */
export function Seg<T extends string | number | null>({ options, value, onPick, label, labelledBy, className, title, disabled, look = 'both', iconSize = 14, toggles = false, keepsFocus = false }: SegProps<T>) {
  return (
    <div className={cx('ca-segctl', className)} role={toggles ? 'group' : 'radiogroup'} aria-label={label} aria-labelledby={labelledBy} title={title}>
      {options.map((o) => {
        const on = value === o.id;
        return (
          <button
            key={String(o.id)}
            type="button"
            role={toggles ? undefined : 'radio'}
            aria-checked={toggles ? undefined : on}
            aria-pressed={toggles ? on : undefined}
            aria-label={look === 'icon' ? o.label : undefined}
            className={on ? 'is-on' : undefined}
            title={o.title ?? (look === 'icon' ? o.label : undefined)}
            disabled={disabled || o.disabled}
            onMouseDown={keepsFocus ? (e) => e.preventDefault() : undefined}
            onClick={() => onPick(o.id)}
          >
            {o.icon && look !== 'text' && <Icon name={o.icon} size={iconSize} />}
            {look !== 'icon' && o.label}
            {look !== 'icon' && o.note && <span className="ca-segctl-note">{o.note}</span>}
          </button>
        );
      })}
    </div>
  );
}

/** A chip you pick, any number of them, and pick again to unpick: the sidebar's statuses and
 *  facets, a rule's parts (RuleFields.tsx). */
/** A select drawn as the start menus' are (controls.css `.ca-start-select`), which says what it
 *  chooses as its tooltip: in a dialog's form, and in a team's bars and forms. */
export function Select<T extends string>({ label, title, value, options, onPick, disabled, className }: { label: string; title?: string; value: T; options: { id: T; label: string; disabled?: boolean }[]; onPick: (v: T) => void; disabled?: boolean; className?: string }) {
  return (
    <div className={cx('ca-start-select', className)} title={title ?? label}>
      <select aria-label={label} value={value} disabled={disabled} onChange={(e) => onPick(e.target.value as T)}>
        {options.map((o) => (
          <option key={o.id} value={o.id} disabled={o.disabled}>
            {o.label}
          </option>
        ))}
      </select>
      <Icon name="chevron-down" size={12} />
    </div>
  );
}

export function PickChip({ on, onPick, title, className, children }: { on: boolean; onPick: () => void; title?: string; className?: string; children: ReactNode }) {
  return (
    <button type="button" className={cx('ca-side-chip', on && 'is-on', className)} aria-pressed={on} title={title} onClick={onPick}>
      {children}
    </button>
  );
}

/** One tab of a tab bar. */
export interface TabOption<T extends string> {
  id: T;
  label: string;
  /** How many it holds, quieter after the label; none says nothing. */
  count?: number | null;
  /** Something in it is under way (an agent reviewing): a dot after the label. */
  busy?: boolean;
  title?: string;
}

interface TabsProps<T extends string> {
  tabs: readonly TabOption<T>[];
  value: T;
  onPick: (id: T) => void;
  /** What the tabs are of, for a screen reader. */
  label: string;
  /** Ids the tabs' panels are named by: `${idBase}-${tab}`, a panel's tab `${idBase}-${tab}-tab`. */
  idBase: string;
  className?: string;
}

/** A tab bar: the parts of one thing, one shown at a time under it (a PR's description, changes
 *  and review). ← → go from tab to tab, as a tab bar's do. Its panels are the caller's, each
 *  `role="tabpanel"` with the id `${idBase}-${tab}`. */
export function Tabs<T extends string>({ tabs, value, onPick, label, idBase, className }: TabsProps<T>) {
  const bar = useRef<HTMLDivElement>(null);
  const step = (by: number) => {
    const at = tabs.findIndex((t) => t.id === value);
    const next = tabs[(at + by + tabs.length) % tabs.length];
    if (!next) return;
    onPick(next.id);
    bar.current?.querySelector<HTMLElement>(`#${CSS.escape(`${idBase}-${next.id}-tab`)}`)?.focus();
  };
  return (
    <div
      ref={bar}
      className={cx('ca-tabs', className)}
      role="tablist"
      aria-label={label}
      onKeyDown={(e) => {
        if (!typed(e) || (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight')) return;
        e.preventDefault();
        step(e.key === 'ArrowRight' ? 1 : -1);
      }}
    >
      {tabs.map((t) => {
        const on = t.id === value;
        return (
          <button key={t.id} id={`${idBase}-${t.id}-tab`} type="button" role="tab" aria-selected={on} aria-controls={`${idBase}-${t.id}`} tabIndex={on ? 0 : -1} className={cx('ca-tab', on && 'is-on')} title={t.title} onClick={() => onPick(t.id)}>
            {t.label}
            {t.count != null && <span className="ca-tab-count">{numberText(t.count)}</span>}
            {t.busy && <span className="ca-tab-busy" aria-hidden />}
          </button>
        );
      })}
    </div>
  );
}
