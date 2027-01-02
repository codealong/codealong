// Which bot's settings the main window shows (BotDialog.tsx): a new one's, or one's to change, as a
// page in place of the list and the panel (MainDialogs.tsx `BotPageHost`); or the dialog that asks
// before one is archived, deleted or given a session (`BotDialogHost`).
// Asked for from wherever a bot shows (its rows' menus, its panel, the sidebar) without each
// handing a setter down: their hosts in the window listen.
// The page isn't over the window as a dialog is: the sidebar beside it goes elsewhere, and what
// takes the window elsewhere says so (`leaveBotPage`), which puts the page away, or has it ask
// first where it holds what Save would change (`holdBotPage`).

import { useSyncExternalStore } from 'react';
import type { BotItem, Lane, Session, TeamBot } from './types';

/** An existing session being put under a bot (BotAttach.tsx). */
export interface BotAttachAsk {
  botId: string;
  session: Session;
  lane: Lane;
}

/** A new bot made of a session of yours, which goes on as its first (BotDialog.tsx `from`). */
export interface BotOfSession {
  of: { session: Session; lane: Lane };
}

/** Your copy of a bot the team shares, to be added. */
export interface BotOfTeam {
  adding: TeamBot;
}

/** The page's tabs (BotDialog.tsx). */
export type BotTab = 'settings' | 'work' | 'notes' | 'team' | 'memory';

/** What's open: `new` for a new bot, one made of a session of yours or added from the team, a bot
 *  to change, one to delete, a session being put under a bot, or nothing. */
export type BotPageOn = 'new' | BotOfSession | BotOfTeam | BotItem;
export type BotDialogOn = BotPageOn | { archiving: BotItem } | { deleting: BotItem } | { attaching: BotAttachAsk } | null;

let open: BotDialogOn = null;
/** The tab a page opens on, where what opened it says one. */
let tab: BotTab = 'settings';
/** What opens in the page's place once you've said what becomes of what you changed there, null for
 *  nothing; undefined while nothing asks. */
let leaving: BotDialogOn | undefined;
/** Whether the page holds what Save would change. */
let holds: (() => boolean) | null = null;
const listeners = new Set<() => void>();
const changed = () => listeners.forEach((l) => l());

/** Whether it's a bot's settings, a page, rather than a dialog that asks. */
export function isBotPage(on: BotDialogOn): on is BotPageOn {
  return on === 'new' || (on !== null && ('slug' in on || 'of' in on || 'adding' in on));
}

/** Whether the page is a bot's there is, rather than a new one's. */
export function isBotThere(on: BotPageOn): on is BotItem {
  return on !== 'new' && 'slug' in on;
}

/** Opens `on`, once a page that holds what Save would change has asked about it. */
function go(on: BotDialogOn, at: BotTab = 'settings'): void {
  tab = at;
  if (isBotPage(open) && holds?.()) leaving = on;
  else open = on;
  changed();
}

/** Shows a bot's settings, or a new one's. */
export function openBotDialog(on: 'new' | BotItem, at?: BotTab): void {
  const same = isBotPage(open) && (isBotThere(open) ? on !== 'new' && open.id === on.id : open === on);
  if (!same || at) go(on, at);
}

/** Shows a bot of the team's, to add your copy of it. */
export function openTeamBot(bot: TeamBot): void {
  if (!open || typeof open === 'string' || !('adding' in open) || open.adding.id !== bot.id) go({ adding: bot });
}

/** Shows the page's bot as it is now that it was shared, or its shared instructions settled: read
 *  again from what was saved, with nothing of the page's to lose. */
export function replaceBotPage(on: BotItem, at: BotTab): void {
  open = on;
  tab = at;
  changed();
}

/** The tab the page opens on. */
export function openingTab(): BotTab {
  return tab;
}

/** The window is going elsewhere (a view, a row, another project): puts the page away, or has it
 *  ask what becomes of what you changed. */
export function leaveBotPage(): void {
  if (isBotPage(open)) go(null);
}

/** The page says whether it holds what Save would change; what's returned takes that back. */
export function holdBotPage(unsaved: () => boolean): () => void {
  holds = unsaved;
  return () => {
    if (holds === unsaved) holds = null;
  };
}

/** Answers what leaving asked: stay on the page, or go on, what you changed saved or dropped. */
export function stayOnBotPage(): void {
  leaving = undefined;
  changed();
}

/** Shows a new bot's settings, filled in to make it of a session of yours. */
export function openBotOf(session: Session, lane: Lane): void {
  go({ of: { session, lane } });
}

/** Asks whether to archive a bot. */
export function openBotArchive(bot: BotItem): void {
  go({ archiving: bot });
}

/** Asks whether to delete a bot. */
export function openBotDelete(bot: BotItem): void {
  go({ deleting: bot });
}

/** Opens the dialog to put an existing session under a bot as its helper. */
export function openBotAttach(ask: BotAttachAsk): void {
  go({ attaching: ask });
}

/** Closes it, going on to the page leaving it asked for, if any. */
export function closeBotDialog(): void {
  open = leaving ?? null;
  leaving = undefined;
  changed();
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** The bot a dragged session is held over, to go under it (SessionsView.tsx), or `NEW_BOT_DROP`
 *  over what makes a bot of it: the sidebar's rows take one too, and show it. */
export const NEW_BOT_DROP = 'new';
let dropOver: string | null = null;
export function setBotDropOver(bot: string | null): void {
  if (dropOver === bot) return;
  dropOver = bot;
  changed();
}
export function useBotDropOver(): string | null {
  return useSyncExternalStore(
    subscribe,
    () => dropOver,
    () => dropOver,
  );
}

/** Whether leaving the page has asked what becomes of what you changed. */
export function useLeavingBotPage(): boolean {
  return useSyncExternalStore(
    subscribe,
    () => leaving !== undefined,
    () => leaving !== undefined,
  );
}

/** What's open now. */
export function useBotDialog(): BotDialogOn {
  return useSyncExternalStore(
    subscribe,
    () => open,
    () => open,
  );
}
