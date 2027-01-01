// The head of what a window shows: of a panel in the main window, level with the head of the list
// beside it (ListBar.tsx), and of a card that's worked from the keyboard, in the notch and the
// waiting window. What it shows, by its mark and title, and what's commonly done to it, in one row.
// A session's, a PR's and a todo's are made in SessionPanel.tsx `QueueStrip`, from the same actions
// and keys (`StripAction`) in every window: each its icon, with its key beside it where there's
// room (Merge and done's too: asked 2026-12-24), then ⋯ with what's shown's own menu, what the thing
// is there for with its words (Start, Wake now), Back where the window has the way there, and Next with how many wait after this one, as
// quiet as the rest: it's there to go on by, seldom what you came for (asked 2026-12-23).
//
// The title is on the one line every page's title is, at its size, so the two read across. How the
// last one went is said beside it for the moment it's up, so nothing under the head moves as it
// comes and goes; what there is to know of this one at a glance (when a schedule runs next) is under
// it. As the panel narrows, the icons' keys go, then the icons (PanelHead.css), and the row stays one
// line, no key under its icon: tooltips say the keys, which work as ever, and ⋯ has what they do.
// What waits next is on Next's tooltip, and read out as it changes.

import type { ReactNode } from 'react';
import { below, type MenuSpec } from '../contextMenu';
import { chordSigns } from '../menus';
import { keysSaid } from '../platform';
import { drop, type StripAction } from './Hotkey';
import { cx, headerMenu, Icon, OneLine, PanelBack, type PanelBackTo } from './primitives';

/** What a head says it shows. */
export interface PanelHeadOf {
  /** Its status and emblem, ahead of its title. */
  mark?: ReactNode;
  /** Its title (a heading, or the field it's changed in) and what goes right after it: a
   *  schedule's switch. */
  name: ReactNode;
  /** Under the title, on a line of its own: a bot's status, when a schedule runs next. */
  under?: ReactNode;
  /** The menu of what's shown, as its row has it: below the ⋯ button, or at the pointer for a
   *  right-click on the head. Without it there's no ⋯. */
  onMenu?: (at?: { x: number; y: number }) => void;
  /** What ⋯ says it has. */
  menuTitle?: string;
}

/** The way on to what waits next. */
export interface HeadNext {
  /** How many wait after this one. */
  left?: number;
  keys: string;
  title: string;
  run?: () => void;
}

interface PanelHeadProps extends PanelHeadOf {
  actions?: StripAction[];
  /** Back to what was looked at before (⌃-), where the window has no other way there: dimmed with
   *  no `run`. */
  past?: { keys: string; title: string; run?: () => void };
  /** It's its window's title bar (the waiting window has no other): it drags the window, and leaves
   *  room at its start for the window's buttons. */
  titleBar?: boolean;
  /** Its icons keep their places while none can be done, saying why: its device is away. */
  keepsPlace?: boolean;
  /** What the thing shown is, for the actions' name: `this PR`. */
  of: string;
  back?: PanelBackTo;
  /** Beside the title: how the last one went. */
  note?: { text: string; error?: boolean };
  /** What waits next, in words, for a screen reader. */
  waits?: string;
  next?: HeadNext;
  /** Puts away what's shown, and what the × says it does. */
  onClose?: () => void;
  closeTitle?: string;
}

const signsOf = (a: StripAction) => a.keys ?? (a.chord && chordSigns(a.chord));

/** An icon in the row, all of one weight: the eye is drawn larger, or as wide and only two thirds as
 *  tall as the rest, it looks small beside them. Its class is for the ones that don't fill their
 *  square (PanelHead.css). */
function HeadIcon({ name }: { name: string }) {
  const size = name === 'eye' ? 20 : 18;
  return <Icon name={name} size={size} stroke={29 / size} className={`is-${name}`} />;
}

/** A button in the head: an icon and its key, or with `words`, its label too. */
function HeadButton({ action: a, words = false, className }: { action: Pick<StripAction, 'label' | 'title' | 'menu' | 'run' | 'keys' | 'chord' | 'headIcon' | 'hint'>; words?: boolean; className?: string }) {
  const keys = signsOf(a);
  // Its key is in its tooltip too, where the row hasn't room to say it.
  const title = keys && !a.title.includes(keysSaid(keys)) ? `${a.title} (${keysSaid(keys)})` : a.title;
  const run = a.run ?? (a.menu && drop(a.menu));
  return (
    <button type="button" className={cx('ca-quiet', 'ca-hotkey', words ? 'is-pill' : 'is-act', className)} title={title} disabled={!run} onClick={(e) => run?.(e.currentTarget)}>
      {a.headIcon && (words ? <Icon name={a.headIcon} size={15} stroke={2} /> : <HeadIcon name={a.headIcon} />)}
      <span className={words ? undefined : 'ca-sr'}>{a.hint ? `${a.label} · ${a.hint}` : a.label}</span>
      {keys && <kbd>{keysSaid(keys)}</kbd>}
    </button>
  );
}

/** One that does its usual at a click and has the rest of its choices beside it: Snooze's times. */
function HeadSplit({ action: a, menu }: { action: StripAction; menu: MenuSpec }) {
  const more = a.menuTitle ?? `More ${a.label.toLowerCase()} options`;
  return (
    <span className="ca-hotkey-split is-act">
      <HeadButton action={a} className="is-split-main" />
      <button type="button" className="ca-quiet ca-hotkey is-split-more" title={more} aria-label={more} aria-haspopup="menu" onClick={(e) => drop(menu)(e.currentTarget)}>
        <Icon name="chevron-down" size={10} stroke={2.25} />
      </button>
    </span>
  );
}

function HeadAction({ action: a }: { action: StripAction }) {
  // One with no icon of its own says its words, quietly.
  if (a.inHead || !a.headIcon) return <HeadButton action={a} words />;
  return a.run && a.menu ? <HeadSplit action={a} menu={a.menu} /> : <HeadButton action={a} />;
}

export function PanelHead({ mark, name, under, onMenu, menuTitle = 'More', actions = [], keepsPlace, of, back, note, waits, past, next, onClose, closeTitle = 'Close', titleBar }: PanelHeadProps) {
  const worded = (a: StripAction) => !!a.inHead;
  // With none of them its to do (a teammate's session), they'd only be dimmed.
  const icons = actions.filter((a) => !worded(a));
  const can = keepsPlace || icons.some((a) => a.run || a.menu);
  return (
    <div className={cx('ca-reply-queue ca-panelhead', titleBar && 'is-titlebar')} data-tauri-drag-region={titleBar ? 'deep' : undefined} onContextMenu={headerMenu(onMenu && (() => onMenu()))}>
      {back && <PanelBack back={back} strip />}
      {mark && <span className="ca-panelhead-mark">{mark}</span>}
      <div className="ca-panelhead-who">
        <div className="ca-panelhead-name">
          {name}
          {note?.text && <OneLine className={cx('ca-reply-queue-note', note.error && 'is-error')} role="status" down text={note.text} />}
        </div>
        {under && <div className="ca-panelhead-under">{under}</div>}
      </div>
      {!note?.text && waits && (
        <span className="ca-reply-queue-note ca-sr" role="status">
          {waits}
        </span>
      )}
      <div className="ca-hotkeys" role="toolbar" aria-label={`What’s commonly done to ${of}`}>
        {can && (
          <span className="ca-panelhead-acts">
            {icons.map((a) => (
              <HeadAction key={a.label} action={a} />
            ))}
          </span>
        )}
        {onMenu && (
          <button type="button" className="ca-quiet ca-hotkey is-act is-more" aria-label="More" aria-haspopup="menu" title={menuTitle} onClick={(e) => onMenu(below(e.currentTarget))}>
            <HeadIcon name="dots" />
          </button>
        )}
        {actions.filter(worded).map((a) => (
          <HeadAction key={a.label} action={a} />
        ))}
        {past && (
          <button type="button" className="ca-quiet ca-hotkey is-act is-back" title={past.title} disabled={!past.run} onClick={past.run}>
            <HeadIcon name="chevron-left" />
            <span className="ca-sr">Back</span>
            <kbd>{keysSaid(past.keys)}</kbd>
          </button>
        )}
        {next && (
          <button type="button" className="ca-quiet ca-hotkey is-act is-next" title={next.title} disabled={!next.run} onClick={next.run}>
            <span>
              Next
              {!!next.left && <b>{next.left}</b>}
            </span>
            <kbd>{keysSaid(next.keys)}</kbd>
          </button>
        )}
        {onClose && (
          <button type="button" className="ca-quiet ca-hotkey is-act" aria-label="Close" title={closeTitle} onClick={onClose}>
            <HeadIcon name="x" />
          </button>
        )}
      </div>
    </div>
  );
}
