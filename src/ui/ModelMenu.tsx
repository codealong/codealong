// A quiet chip in a box's foot that opens a menu above the box (`BoxMenu`): a session's account,
// model and effort (SessionAgent.tsx), an account with its model and effort wherever one is picked
// (AgentMenu.tsx), an automation's agent (AgentPromptBox.tsx), and the mode of a session Codealong
// runs, at the foot's other end (ModeLabel.tsx `ModeMenu`), or where one that isn't running goes
// on, there and styled as the mode is (SessionAgent.tsx `BoxPlace`). What picking a line does is
// the caller's. New session's box has the chips alone (`BoxChip`), its menus being the quick panel's
// (QuickBar.tsx), which its keys open.

import { useLayoutEffect, useRef, useState, type ReactNode, type RefObject } from 'react';
import { scaleOf } from '../zoom';
import { Picker, type PickerSection } from './Picker';
import { cx, Icon } from './primitives';

/** The menu is never shorter than this, and keeps this far from the window's top. */
const MENU_MIN = 160;
const MENU_MARGIN = 12;

/** What a box menu has under its lines: a row of its own, or one made with what closes the menu,
 *  for a pick there that's done with it (a running session's effort, SessionAgent.tsx). */
export type MenuFoot = ReactNode | ((close: () => void) => ReactNode);

/** A box menu's classes, and its chip's, by what it picks. */
const BOX_MENU = { model: ['ca-modelmenu', 'ca-modelmenu-chip'], mode: ['ca-modemenu', 'ca-modemenu-chip'], place: ['ca-boxplace ca-modemenu', 'ca-modemenu-chip'] } as const;

/** Where what's above box `field` is cut off, on the screen: the top of the nearest element around
 *  it that scrolls or clips (a team's conversation scrolls with its box at its foot), else the
 *  window's. A menu that opens above the box goes no higher. */
export function clipTop(field: HTMLElement): number {
  for (let el = field.parentElement; el; el = el.parentElement) {
    if (getComputedStyle(el).overflowY !== 'visible') return Math.max(0, el.getBoundingClientRect().top);
  }
  return 0;
}

/** Says the room there is above the box around `at` while a menu is open over it (`--ca-menu-room`,
 *  ModelMenu.css): a window sized to what it shows (the peek) has no more than its conversation's
 *  height to open the menu into. */
export function useMenuRoom(at: RefObject<HTMLElement | null>, open: boolean): void {
  useLayoutEffect(() => {
    const field = open ? at.current?.closest<HTMLElement>('.ca-composer-field') : null;
    if (!at.current || !field) return;
    // On the screen's scale; the menu's height is in the card's own pixels, which a zoom makes
    // bigger (zoom.ts `scaleOf`).
    const room = (field.getBoundingClientRect().top - clipTop(field)) / scaleOf(field);
    at.current.style.setProperty('--ca-menu-room', `${Math.max(MENU_MIN, room - MENU_MARGIN)}px`);
  }, [at, open]);
}

interface BoxChipProps {
  kind: keyof typeof BOX_MENU;
  /** Extra class on what holds the chip and its menu. */
  className?: string;
  /** Extra class on the trigger chip button (e.g. alert tint when Accept all is active). */
  chipClassName?: string;
  /** Before the chip's words. */
  icon?: ReactNode;
  label: ReactNode;
  /** After them, quieter. */
  detail?: ReactNode;
  title: string;
  disabled?: boolean;
  open: boolean;
  /** Its menu opens under the box rather than over it. */
  down?: boolean;
  /** In a form rather than a box's foot (Settings' groups), where it has a down arrow as the selects
   *  around it do. A box's own have none (asked 2027-01-01). */
  arrow?: boolean;
  onClick: () => void;
  /** Its menu, while it's `open`. */
  children?: ReactNode;
}

/** A quiet chip in a box's foot, and the menu it opens, which is placed against the box. */
export function BoxChip({ kind, className, chipClassName, icon, label, detail, title, disabled, open, down = false, arrow = false, onClick, children }: BoxChipProps) {
  const chip = useRef<HTMLDivElement>(null);
  useMenuRoom(chip, open && !down);
  return (
    <div ref={chip} className={cx(BOX_MENU[kind][0], className)}>
      <button type="button" data-picker-trigger className={cx('ca-quiet', BOX_MENU[kind][1], chipClassName)} title={title} disabled={disabled} aria-haspopup="dialog" aria-expanded={open} onClick={onClick}>
        {icon}
        <span>{label}</span>
        {detail && <span className="ca-modelmenu-detail">{detail}</span>}
        {arrow && <Icon name="chevron-down" size={12} />}
      </button>
      {open && children}
    </div>
  );
}

interface BoxMenuProps extends Pick<BoxChipProps, 'kind' | 'chipClassName' | 'label' | 'title' | 'disabled' | 'down' | 'arrow'> {
  sections: PickerSection[];
  value: string | null;
  icon?: string;
  iconSize?: number;
  detail?: string | null;
  placeholder: string;
  foot?: MenuFoot;
  onStep?: (delta: -1 | 1) => void;
  /** How what's typed finds its lines, where that isn't the menu's own (Picker.tsx). */
  find?: (sections: PickerSection[], filter: string) => PickerSection[];
  onPick: (id: string) => void;
  onDone: () => void;
}

/** A quiet chip beside Send that opens its menu above the box, against the box's right edge, or
 *  under it (`down`): a box near the top of what scrolls (Settings), where the room above is cut
 *  off. */
export function BoxMenu({ kind, sections, value, icon, iconSize = 14, chipClassName, label, detail, title, disabled, placeholder, foot, onStep, find, onPick, onDone, down, arrow }: BoxMenuProps) {
  const [open, setOpen] = useState(false);
  const close = () => {
    setOpen(false);
    onDone();
  };
  return (
    <BoxChip kind={kind} chipClassName={chipClassName} icon={icon && <Icon name={icon} size={iconSize} />} label={label} detail={detail} title={title} disabled={disabled} open={open} down={down} arrow={arrow} onClick={() => (open ? close() : setOpen(true))}>
      <Picker
        className={cx(down ? 'is-down' : 'is-up', kind === 'model' && 'is-agents')}
        sections={sections}
        value={value}
        placeholder={placeholder}
        onPick={(id) => {
          onPick(id);
          close();
        }}
        onClose={close}
        foot={typeof foot === 'function' ? foot(close) : foot}
        onStep={onStep}
        find={find}
      />
    </BoxChip>
  );
}
