// Which bot the main window's Bot dialog is open on (BotDialog.tsx): a new one, or one to change,
// or one to delete, which asks first (MainDialogs.tsx `BotDialogHost`).
// Asked for from wherever a bot shows (its rows' menus, its panel, Sessions' bar) without each
// handing a setter down: the dialog's host in the window (MainDialogs.tsx) listens.

import { useSyncExternalStore } from 'react';
import type { BotItem, Lane, Session } from './types';

/** An existing session being put under a bot (BotAttach.tsx). */
export interface BotAttachAsk {
  botId: string;
  session: Session;
  lane: Lane;
}

/** What the dialog is open on: `new` for a new bot, a bot to change, one to delete, a session
 *  being put under a bot, or nothing. */
export type BotDialogOn = 'new' | BotItem | { archiving: BotItem } | { deleting: BotItem } | { attaching: BotAttachAsk } | null;

let open: BotDialogOn = null;
const listeners = new Set<() => void>();

/** Opens the dialog on a bot, or on a new one. */
export function openBotDialog(on: 'new' | BotItem): void {
  open = on;
  listeners.forEach((l) => l());
}

/** Asks whether to archive a bot. */
export function openBotArchive(bot: BotItem): void {
  open = { archiving: bot };
  listeners.forEach((l) => l());
}

/** Asks whether to delete a bot. */
export function openBotDelete(bot: BotItem): void {
  open = { deleting: bot };
  listeners.forEach((l) => l());
}

/** Opens the dialog to put an existing session under a bot as its helper. */
export function openBotAttach(ask: BotAttachAsk): void {
  open = { attaching: ask };
  listeners.forEach((l) => l());
}

/** Closes it. */
export function closeBotDialog(): void {
  open = null;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** What the dialog is open on now. */
export function useBotDialog(): BotDialogOn {
  return useSyncExternalStore(
    subscribe,
    () => open,
    () => open,
  );
}
