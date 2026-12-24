// Keeps the keyboard inside a dialog while it's up: Tab and ⇧Tab go round its controls and
// never out to the window behind it, the dialog has the keyboard as it opens, and what had it
// before gets it back when the dialog closes. `Dialog` in primitives.tsx uses it. The window's
// own keys, heard on the window itself, ask `dialogUp` and leave the keyboard to it.

import { useEffect, useLayoutEffect, useState, type RefObject } from 'react';
import { held, typed } from '../platform';

const STOPS = 'a[href], button, input, select, textarea, [tabindex]';

/** Mounted focus-trapped dialogs in open order: only the topmost handles Tab or owns shortcuts
 *  scoped to its dialog (such as Settings' ⌘F). */
const traps: HTMLElement[] = [];

/** Whether `el` belongs to the topmost focus-trapped dialog (or none is up). */
export function isTopDialog(el: Element | null): boolean {
  const top = traps[traps.length - 1];
  return !top || (el !== null && top.contains(el));
}

/** ⌘F in a dialog brings the keyboard to its own search (Settings', a folder's filter in the file
 *  preview), with what's typed there ready to type over. Nothing behind a dialog takes keys while
 *  it's up (mainKeys.ts, `dialogUp`), the window's find among them (WindowFind.tsx). */
export function useDialogFind(input: RefObject<HTMLInputElement | null>): void {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!held(e, 'Cmd') || e.key.toLowerCase() !== 'f') return;
      if (!isTopDialog(input.current)) return;
      e.preventDefault();
      input.current?.focus();
      input.current?.select();
    };
    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [input]);
}

/** Whether a dialog is up, so the keys of what's behind it (a list's, a session's chords, the
 *  queue's, ⌘⏎ allowing what a session waits on) don't act: a dialog a session's panel opens
 *  (MoveAccount.tsx) is in a window whose keys work on that session. */
export function dialogUp(): boolean {
  return document.querySelector('[aria-modal="true"]') !== null;
}

/** Focuses a text control and puts the caret at its end, unless a modal dialog is up (so a
 *  deferred focus from a list click never steals the keyboard out of a dialog that opened before
 *  its timer fired). */
export function focusAtEnd(selector: string): void {
  if (dialogUp()) return;
  const el = document.querySelector<HTMLTextAreaElement | HTMLInputElement>(selector);
  if (!el) return;
  el.focus();
  el.setSelectionRange(el.value.length, el.value.length);
}

/** What Tab stops at inside `root`, in the page's order: controls that are shown, enabled and
 *  not taken out of the order (`tabindex="-1"`). */
export function tabStops(root: Element): HTMLElement[] {
  return Array.from(root.querySelectorAll<HTMLElement>(STOPS)).filter((el) => el.tabIndex >= 0 && !el.matches(':disabled') && el.getClientRects().length > 0);
}

/** Where Tab (or ⇧Tab, `back`) goes from `active` when the browser's own next stop would be
 *  outside: round to the other end from the last or first stop, and to an end from anywhere
 *  that isn't a stop (the dialog itself, the window behind it). Null leaves it to the browser,
 *  which moves between two stops inside. */
export function tabStop<T>(stops: readonly T[], active: T | null, back: boolean): T | null {
  if (stops.length === 0) return null;
  const first = stops[0];
  const last = stops[stops.length - 1];
  const at = active === null ? -1 : stops.indexOf(active);
  if (at < 0) return back ? last : first;
  if (back && at === 0) return last;
  if (!back && at === stops.length - 1) return first;
  return null;
}

/** Gives a dialog the keyboard, unless something in it has it. */
function takeKeyboard(box: HTMLElement | null): void {
  if (box && !box.contains(document.activeElement)) box.focus({ preventScroll: true });
}

/** Traps the keyboard in `ref`'s element while it's mounted. The element takes the keyboard
 *  itself when nothing in it asked for it (`autoFocus`), so it needs a `tabIndex` of -1. */
export function useFocusTrap(ref: RefObject<HTMLElement | null>): void {
  // What had the keyboard before, read as the dialog first renders: by the time an effect runs,
  // a field in it that focuses itself already has it.
  const [before] = useState(() => (typeof document === 'undefined' ? null : (document.activeElement as HTMLElement | null)));
  // In the commit that shows it, so a key pressed as it comes up is the dialog's, not what's behind
  // it's; and again below, where something closing as it opened (a menu) took the keyboard back.
  useLayoutEffect(() => takeKeyboard(ref.current), [ref]);
  useEffect(() => {
    const box = ref.current;
    if (!box) return;
    traps.push(box);
    takeKeyboard(box);
    // After the page's own handlers, so a field that uses Tab itself keeps it.
    const onKey = (e: KeyboardEvent) => {
      if (traps[traps.length - 1] !== box) return;
      if (e.key !== 'Tab' || e.defaultPrevented || !typed(e)) return;
      const stops = tabStops(box);
      const active = document.activeElement as HTMLElement | null;
      const to = stops.length === 0 ? box : tabStop(stops, active, e.shiftKey);
      if (!to) return;
      e.preventDefault();
      to.focus();
    };
    document.addEventListener('keydown', onKey);
    return () => {
      const at = traps.indexOf(box);
      if (at >= 0) traps.splice(at, 1);
      document.removeEventListener('keydown', onKey);
      // Back to what had it, unless something has taken the keyboard since.
      const now = document.activeElement;
      if ((!now || now === document.body || box.contains(now)) && before?.isConnected) before.focus({ preventScroll: true });
    };
  }, [ref, before]);
}
