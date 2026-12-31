// The quick panel's size. The card is as tall as what's in it: the box, and what's listed under it,
// up to a height past which the list scrolls (asked 2026-12-30; from 2026-10-16 it kept one height,
// as it grew and shrank with every key while suggestions and results came and went). So that typing
// doesn't bounce it, it only grows while you type, and takes the height of what it shows once you
// pause and the suggestions for what's typed are in. A menu of the box's opens within it, over the
// list, the card growing to hold it, and as it grows (its folded worktrees unfolded, say): macOS's
// glass fills the window but for the shadow's room (quick.rs `fit_glass`), so nothing can hang past
// the card.
//
// quick.rs sizes its window to the card, plus room for the shadow, its top edge staying where it
// is: the open reports that height, to the script that opened it, which returns it, or with
// quickReady, and so does each change after. Opened to listen (Quick.tsx) it lists nothing, and is
// one height of its own: what a listening asks, with room for every choice it can show.

import { useEffect, useLayoutEffect, useRef, useState, type MutableRefObject, type RefObject } from 'react';
import { quickReady } from '../api';
import { useLatest } from '../latest';

/** Room around the card for its shadow, which is drawn to fit it (`--shadow-quick`, held to it by
 *  quick.rs's tests). The window (quick.rs `MARGIN`) is the card and this on each side. */
export const MARGIN = 20;
/** The tallest the card is: past it, what's listed scrolls. */
export const HEIGHT = 640;

/** The card's height when the panel is opened to listen: the box, what a listening asks with
 *  every choice showing (a meeting from the calendar, a session on each request), and the row that
 *  starts it, with a line to spare for something that went wrong. */
export const LISTEN_HEIGHT = 500;

/** How long typing has to pause before the card may shrink to what it shows. */
const PAUSE_MS = 400;
/** The input grows to this many lines, then scrolls. */
const INPUT_LINES = 8;
/** What a menu keeps clear of the card's foot. */
const MENU_FOOT = 12;

/** The tallest the card can be where the window has `room` on its screen (null: off any screen),
 *  `tall` when it has the room. */
export function cardHeight(room: number | null, tall: number = HEIGHT): number {
  return room ? Math.min(tall, room - 2 * MARGIN) : tall;
}

/** The card's height for what's in it (`content`) and the menu open over it, which reaches down to
 *  `menu`: no taller than `most`, and no shorter than it is (`now`) while what's typed hasn't
 *  settled. */
export function fitHeight({ content, menu, now, settled, most }: { content: number; menu: number; now: number; settled: boolean; most: number }): number {
  return Math.min(most, Math.ceil(Math.max(content, menu, settled ? 0 : now)));
}

/** Whether what's typed has settled: you've paused, and Jev's suggestions for it are in
 *  (`routing`: they're being worked out). An empty box is settled as it's emptied. */
export function useSettled(typed: string, routing: boolean): boolean {
  const [paused, setPaused] = useState<string | null>(null);
  useEffect(() => {
    const id = window.setTimeout(() => setPaused(typed), PAUSE_MS);
    return () => {
      window.clearTimeout(id);
      // A letter taken out and typed again is typing, though it's what you'd paused on.
      setPaused(null);
    };
  }, [typed]);
  return !typed || (paused === typed && !routing);
}

export interface QuickSize {
  list: RefObject<HTMLDivElement | null>;
  scroller: RefObject<HTMLDivElement | null>;
  input: RefObject<HTMLTextAreaElement | null>;
  /** What the box holds, which it grows to show. */
  boxText: string;
  /** True while a dialog over the panel has the keyboard (DevSetupDialog.tsx): an open leaves it
   *  there rather than giving it to the input behind it. */
  asking: { readonly current: boolean };
  /** A menu of the box's is open (quickKeys.ts `PickerKind`), or a dialog over the panel. */
  menu: string | null;
  /** Counts opens; each is answered with the height. */
  opens: number;
  /** Up, and not folded to its chip, which quick.rs sizes the window to by itself. */
  up: boolean;
  /** How tall the window can be on its screen. */
  room: number | null;
  /** Opened to listen: one height, `LISTEN_HEIGHT`. */
  listen: boolean;
  /** What's typed has settled (`useSettled`), so the card may shrink. */
  settled: boolean;
  /** Who opens the panel while it's being laid out: the script that returns the height, or the page. */
  opening: MutableRefObject<'script' | 'page' | null>;
  /** The height last reported, which the opening script returns. */
  reported: MutableRefObject<number>;
  /** Set by the open that unfolds the panel (quick.rs `put_aside`): the caret stays where it was. */
  caretKept: MutableRefObject<boolean>;
}

/** The menu open in the panel, if one is: from the box, or the projects' from the list's head. */
const menuIn = (card: HTMLElement | null | undefined) => card?.querySelector<HTMLElement>('.ca-picker, .ca-quick-startmenu') ?? null;

/** Moves a menu back to its box's edge where its button is too far along for its width
 *  (`--quick-menu-shift`, Quick.css). */
export function keepMenuIn(menu: HTMLElement, box: HTMLElement): void {
  box.style.setProperty('--quick-menu-shift', '0px');
  const past = menu.getBoundingClientRect().right - box.getBoundingClientRect().right;
  if (past > 0) box.style.setProperty('--quick-menu-shift', `${-Math.ceil(past)}px`);
}

/** Makes room for the menu that's open over the card, if one is, and says how far down it reaches:
 *  it's as tall as what's left under the box, or from the list's top, at the card's tallest
 *  (`--quick-menu-room`, Quick.css), and keeps within its box (`keepMenuIn`). A dialog over the panel has all of the card. */
function menuReach(card: HTMLElement, most: number): number {
  if (card.querySelector(':scope > .ca-scrim')) return most;
  const menu = menuIn(card);
  const box = menu?.closest<HTMLElement>('.ca-quick-box, .ca-quick-list');
  if (!menu || !box) return 0;
  const top = card.getBoundingClientRect().top;
  const at = box.getBoundingClientRect();
  box.style.setProperty('--quick-menu-room', `${Math.round(top + most - (box.classList.contains('ca-quick-box') ? at.bottom : at.top))}px`);
  keepMenuIn(menu, box);
  return menu.getBoundingClientRect().bottom - top + MENU_FOOT;
}

/** How tall the card would be with everything in it: its parts, the list by what it holds
 *  (`.ca-quick-content`) rather than by the room the card leaves it, so that nothing has to be let
 *  go of to measure. */
function contentHeight(card: HTMLElement, scroller: HTMLElement): number {
  const parts = Array.from(card.children).filter((c): c is HTMLElement => c instanceof HTMLElement && !c.classList.contains('ca-scrim'));
  const tall = parts.map((c) => (c.contains(scroller) ? ((scroller.firstElementChild as HTMLElement | null)?.offsetHeight ?? 0) : c.offsetHeight));
  return tall.reduce((sum, h) => sum + h, parseFloat(getComputedStyle(card).paddingTop) || 0);
}

/** The box's words grow with what's written (`boxText`), to a height past which they scroll. At its
 *  tallest with more than it shows there's nothing to measure: setting it to auto to measure laid a
 *  long prompt out again at every key. `again`: anything else that has it measured afresh. */
export function useInputHeight(input: RefObject<HTMLTextAreaElement | null>, boxText: string, again: unknown): void {
  useLayoutEffect(() => {
    const el = input.current;
    if (!el) return;
    const line = parseFloat(getComputedStyle(el).lineHeight) || 22;
    const tallest = Math.ceil(line * INPUT_LINES);
    if (el.style.height === `${tallest}px` && el.scrollHeight > el.clientHeight) return;
    el.style.height = 'auto';
    el.style.height = `${Math.min(el.scrollHeight, tallest)}px`;
  }, [boxText, again, input]);
}

export function useQuickSize({ list, scroller, input, boxText, asking, menu, opens, up, room, listen, settled, opening, reported, caretKept }: QuickSize): void {
  useInputHeight(input, boxText, opens);

  // The card's own height, after every render. An open starts afresh, whatever the last one held.
  const now = useRef(0);
  const openAt = useRef(0);
  const fit = () => {
    const card = list.current?.closest<HTMLElement>('.ca-quick');
    const el = scroller.current;
    if (!card || !el || !up) return;
    const most = cardHeight(room, listen ? LISTEN_HEIGHT : HEIGHT);
    const fresh = openAt.current !== opens;
    openAt.current = opens;
    // Listening, its menus have the room there is, and it stays the height it is.
    const reach = menuReach(card, most);
    now.current = listen ? most : fitHeight({ content: contentHeight(card, el), menu: reach, now: now.current, settled: settled || fresh, most });
    card.style.height = `${now.current}px`;
    // A scrollbar, where macOS shows one, narrows the rows while the list scrolls; Listen now's row
    // below it keeps in line with them.
    list.current?.style.setProperty('--quick-gutter', `${el.offsetWidth - el.clientWidth}px`);
  };
  useLayoutEffect(fit);

  useLayoutEffect(() => {
    if (opens === 0) return;
    reported.current = now.current + 2 * MARGIN;
    // The cursor goes at the end of whatever the panel opens with: nothing, a todo's prompt, or
    // what a failed start left; unfolded, where you left it.
    const el = input.current;
    if (el && !asking.current) {
      el.focus();
      if (!caretKept.current) el.setSelectionRange(el.value.length, el.value.length);
    }
    caretKept.current = false;
    if (opening.current !== 'script') void quickReady(reported.current);
    // The refs are the same objects on every render: it runs as each open lays out.
  }, [opens, input, asking, opening, reported, caretKept]);

  // The window follows the card once it's open.
  const follow = () => {
    const height = now.current + 2 * MARGIN;
    if (!up || opens === 0 || opening.current || height === reported.current) return;
    reported.current = height;
    void quickReady(height);
  };
  useLayoutEffect(follow);

  // An open menu can grow with nothing else drawn again: its folded worktrees unfolded, what its
  // filter finds, folders found on the disk.
  const again = useLatest(() => {
    fit();
    follow();
  });
  useLayoutEffect(() => {
    const open = menu ? menuIn(list.current?.closest<HTMLElement>('.ca-quick')) : null;
    if (!open) return;
    const grown = new ResizeObserver(() => again.current());
    grown.observe(open);
    return () => grown.disconnect();
  }, [menu, list, again]);
}
