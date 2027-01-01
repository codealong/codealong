// The buttons that say their keys: what's commonly done to a session, a PR or a todo
// (`StripAction`), which its head draws as icons (PanelHead.tsx), and the buttons with words over
// several rows picked together (PickPanel.tsx `PickKeys`), each with the chord menus.ts keeps for it.

import { below, showContextMenu, type MenuSpec } from '../contextMenu';
import { keysSaid } from '../platform';
import { cx, Icon } from './primitives';

/** A button that says its key, with its words. One that doesn't apply to what's shown stays in its
 *  place, dimmed, so the row holds still from one to the next. */
export function Hotkey({ label, icon, keys, title, run }: { label: string; icon?: string; keys?: string; title: string; run: (() => void) | undefined }) {
  return (
    <button type="button" className="ca-quiet ca-hotkey" title={title} disabled={!run} onClick={() => run?.()}>
      {icon && <Icon name={icon} size={12} />}
      <span>{label}</span>
      {keys && <kbd>{keysSaid(keys)}</kbd>}
    </button>
  );
}

/** One of what's commonly done to what a head names, there in every window. */
export interface StripAction {
  label: string;
  /** Compact hint beside the label on a split button (e.g. `30m`, `CI`, `tmrw`). */
  hint?: string;
  /** Its chord, as menus.ts keeps it, which the button says. */
  chord?: string;
  /** What the button says in its place, for several chords: Snooze's ⌃⌘1–7. */
  keys?: string;
  title: string;
  /** None where it doesn't apply to what's shown. */
  run?: () => void;
  /** The menu it drops instead (Snooze's times), or beside `run` on a split button. */
  menu?: MenuSpec;
  /** Tooltip for the chevron half of a split button (when both `run` and `menu` are set). */
  menuTitle?: string;
  /** Its icon, which says it with its key; without one it says its words. */
  headIcon?: string;
  /** With its words: the `main` way on, where what's shown is there for it (Start, Wake now). */
  inHead?: 'main';
}

/** A split strip button whose primary half runs the default action (Auto snooze) and whose chevron
 *  half drops the full menu of choices (`Snooze · 30m [⇧⌘H] ▾`). */
export function SplitHotkey({ label, hint, icon, keys, title, menuTitle, run, menu, className }: { label: string; hint?: string; icon?: string; keys?: string; title: string; menuTitle?: string; run: (() => void) | undefined; menu: MenuSpec | undefined; className?: string }) {
  return (
    <span className={cx('ca-hotkey-split', className)}>
      <button type="button" className="ca-quiet ca-hotkey is-split-main" title={title} disabled={!run} onClick={() => run?.()}>
        {icon && <Icon name={icon} size={12} />}
        <span>{label}</span>
        {hint && <span className="ca-hotkey-hint">· {hint}</span>}
        {keys && <kbd>{keysSaid(keys)}</kbd>}
      </button>
      <button
        type="button"
        className="ca-quiet ca-hotkey is-split-more"
        title={menuTitle ?? `More ${label.toLowerCase()} options`}
        aria-label={menuTitle ?? `More ${label.toLowerCase()} options`}
        aria-haspopup="menu"
        disabled={!menu}
        onClick={(e) => menu && drop(menu)(e.currentTarget)}
      >
        <Icon name="chevron-down" size={10} />
      </button>
    </span>
  );
}

/** Drops a menu from the button clicked. One that didn't pop up leaves nothing half done, and the
 *  keys for what's in it still work. */
export function drop(menu: MenuSpec): (el: HTMLElement) => void {
  return (el) => void showContextMenu(menu, below(el)).catch(() => {});
}
