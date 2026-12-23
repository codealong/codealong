// The buttons that say their keys: on the strip over a session's, a PR's and a todo's card
// (SessionPanel.tsx `QueueStrip`), in the head of a panel in the main window (PanelHead.tsx), and
// over several rows picked together (PickPanel.tsx). Each is one of what's commonly done to what
// it's over (`StripAction`), with the chord menus.ts keeps for it.

import { below, showContextMenu, type MenuSpec } from '../contextMenu';
import { keysSaid } from '../platform';
import { cx, Icon } from './primitives';

/** How much of a button that's there only at times the strip has room for: its words and key, its
 *  key alone, or its icon alone. */
export type Room = 'all' | 'key' | 'icon';

/** A button on the strip that says its key. One that doesn't apply to the session shown stays in
 *  its place, dimmed, so the strip holds still from one session to the next. One there only at
 *  times says as much of itself as the strip has `room` for (`fitFor`), its icon always, so its
 *  coming never moves a strip that fits without it. */
export function Hotkey({ label, icon, keys, title, run, room, className }: { label?: string; icon?: string; keys?: string; title: string; run: ((el: HTMLElement) => void) | undefined; room?: Room; className?: string }) {
  return (
    <button type="button" className={cx('ca-hotkey', room && 'is-roomy', room && room !== 'all' && 'is-wordless', room === 'icon' && 'is-keyless', className)} title={title} aria-label={label && !room ? undefined : title} disabled={!run} onClick={(e) => run?.(e.currentTarget)}>
      {icon && <Icon name={icon} size={12} />}
      {label && <span>{label}</span>}
      {keys && <kbd>{keysSaid(keys)}</kbd>}
    </button>
  );
}

/** One of what's commonly done on the strip: a `Hotkey` where the strip has room for it, and an
 *  item of its ⋯ menu where it hasn't (`fitFor`), which shows the same key beside it. */
export interface StripAction {
  label: string;
  /** Compact hint beside the label on a split button (e.g. `30m`, `CI`, `tmrw`). */
  hint?: string;
  /** Its chord, as menus.ts keeps it: the button says it, and the ⋯ menu shows it. */
  chord?: string;
  /** What the button says in its place, for several chords: Snooze's ⌃⌘1–7. */
  keys?: string;
  icon?: string;
  title: string;
  /** None where it doesn't apply to what's shown. */
  run?: () => void;
  /** The menu it drops instead (Snooze's times), or beside `run` on a split button, and a submenu of ⋯. */
  menu?: MenuSpec;
  /** Tooltip for the chevron half of a split button (when both `run` and `menu` are set). */
  menuTitle?: string;
  /** It's there only at times (Merge and done…), and gives up its words and key before any of the
   *  rest go into ⋯, so its coming moves nothing else (`Room`). */
  roomy?: boolean;
  /** Its icon where a panel's head has it (PanelHead.tsx), which says it by that and its key. */
  headIcon?: string;
  /** Where a panel's head has it: its `main` way on, a button with its words, green
   *  where that's what the work was for (`go`); or only in the ⋯ menu (`menu`), where the panel
   *  under it has the same button, or it's seldom wanted. Else it's `headIcon` and its key. */
  inHead?: 'main' | 'go' | 'menu';
}

/** A split strip button whose primary half runs the default action (Auto snooze) and whose chevron
 *  half drops the full menu of choices (`Snooze · 30m [⇧⌘H] ▾`). Measured as a single foldable
 *  child by `fitFor`. */
export function SplitHotkey({ label, hint, icon, keys, title, menuTitle, run, menu, className }: { label: string; hint?: string; icon?: string; keys?: string; title: string; menuTitle?: string; run: (() => void) | undefined; menu: MenuSpec | undefined; className?: string }) {
  return (
    <span className={cx('ca-hotkey-split', className)}>
      <button type="button" className="ca-hotkey is-split-main" title={title} disabled={!run} onClick={() => run?.()}>
        {icon && <Icon name={icon} size={12} />}
        <span>{label}</span>
        {hint && <span className="ca-hotkey-hint">· {hint}</span>}
        {keys && <kbd>{keysSaid(keys)}</kbd>}
      </button>
      <button
        type="button"
        className="ca-hotkey is-split-more"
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
