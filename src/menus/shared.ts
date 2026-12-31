// Shared menu primitives, layout helpers, desktop pins and common worktree items used across
// session and entity menus (re-exported by menus.ts).

import { useEffect, useState } from 'react';
import { desktopPins, onDesktopPins, openUrl, pinToDesktop, setReusable, showQuick, showsBoard, unpinFromDesktop } from '../api';
import type { MenuAction, MenuGroup, MenuSpec } from '../contextMenu';
import { shortOf } from '../devices';
import type { AppIcons, Apps } from '../editors';
import { count } from '../format';
import { errorText, type Report } from '../report';
import type { DesktopPinned, Lane, Session } from '../types';
import { CHORDS, KEYS } from './chords';

/** The editors installed here and their icons, for Open folder in and Open in. */
export interface Editors {
  apps: Apps;
  icons: AppIcons;
}

/** How a session, or a PR waiting on your review, left the list of what waits on you: the strip
 *  says it on the one gone on to (queue.ts `wentWords`). */
export type Left = 'marked seen' | 'set aside' | 'snoozed' | 'quieted' | 'closed' | 'done' | 'archived' | 'archived already' | 'approved' | 'commented on' | 'changes requested' | 'review started' | 'merged' | 'started' | 'rescheduled';

/** Groups of items, with a line between the ones that have any. */
export function sections(...groups: MenuSpec[]): MenuSpec {
  return groups.filter((g) => g.length > 0).flatMap((g, i): MenuSpec => (i === 0 ? g : ['separator', ...g]));
}

/** What showing something where it's listed is called: `view` in a window with the board's views,
 *  else the main window, which comes forward. */
export const revealWords = (view: 'Sessions' | 'PRs' | 'Todo'): string => (showsBoard() ? `Show in ${view}` : 'Open in main window');

export function copyItem(label: string, text: string | null | undefined, what: string, report: Report): MenuAction | undefined {
  if (!text) return undefined;
  const copy = () =>
    navigator.clipboard.writeText(text).then(
      () => report.info(`Copied the ${what}.`),
      () => report.error(`Couldn't copy the ${what}.`),
    );
  return { label, run: () => void copy() };
}

/** Pin to desktop, or Remove from desktop once it's there: a card over every window (desktop.rs). */
export function desktopItem(ref: DesktopPinned['ref'], key: string, pinned: ReadonlySet<string>, report: Report): MenuAction {
  const on = pinned.has(`${ref}:${key}`);
  const act = () => (on ? unpinFromDesktop({ ref, key }) : pinToDesktop({ ref, key }));
  return { label: on ? 'Remove from desktop' : 'Pin to desktop', run: () => void act().catch((e: unknown) => report.error(errorText(e))) };
}

/** What a session is on the desktop, pinned from its menu or dragged out of its window: its own
 *  card, or for a bot's session now on this Mac, its bot's face, which follows it across its
 *  sessions (DesktopBot.tsx). */
export function sessionPin(s: Pick<Session, 'key' | 'bot' | 'visitor'>): DesktopPinned {
  // Another Mac's bots aren't on this one's board, which the card reads: their sessions pin as
  // themselves, as they always did.
  return s.bot?.current && !s.visitor && !shortOf(s.key) ? { ref: 'bot', key: s.bot.id } : { ref: 'session', key: s.key };
}

/** Pin to desktop for a session (`sessionPin`): one pinned as a session before is still taken
 *  off as one. */
export function sessionDesktopItem(s: Pick<Session, 'key' | 'bot' | 'visitor'>, pinned: ReadonlySet<string>, report: Report): MenuAction {
  const pin = pinned.has(`session:${s.key}`) ? { ref: 'session' as const, key: s.key } : sessionPin(s);
  return desktopItem(pin.ref, pin.key, pinned, report);
}

/** What's pinned to the desktop, as `ref:key`, kept up to date, for Pin to desktop in a
 *  window's menus. */
export function useDesktopPins(): ReadonlySet<string> {
  const [pins, setPins] = useState<ReadonlySet<string>>(() => new Set());
  useEffect(() => {
    const take = (list: DesktopPinned[]) => setPins(new Set(list.map((p) => `${p.ref}:${p.key}`)));
    void desktopPins().then(take);
    return onDesktopPins(take);
  }, []);
  return pins;
}

/** Opens a worktree's PR on GitHub. */
export function prItem(lane: Lane, report: Report): MenuAction | undefined {
  const pr = lane.pr;
  return pr ? { label: `Open PR #${pr.number} on GitHub`, run: () => void openUrl(pr.url).catch((e: unknown) => report.error(errorText(e))) } : undefined;
}

/** Reuse for new work, checked while the worktree takes one piece of work after another: new work
 *  in a repo starts in its reusable worktrees (quick.ts `startLaneIn`), from the quick panel's
 *  start row and Jev's suggestions alike. Only a repo's worktree in one of your projects
 *  can be (board::can_reuse), and only this device's is marked here. */
export function reuseItem(lane: Lane, report: Report): MenuAction | undefined {
  if (lane.device || lane.project === 'Elsewhere' || lane.origin === 'folder') return undefined;
  const on = lane.reuse != null;
  return { label: 'Reuse for new work', checked: on, run: () => void setReusable(lane.id, !on).catch((e: unknown) => report.error(errorText(e))) };
}

/** Clean up worktree…, where the window has a dialog to confirm it in (`cleanUp`): enabled for
 *  the ones that can go with nothing in them lost (board.rs `cleanup`), else shown dimmed with
 *  why. Not shown for a worktree whose git isn't read yet, nor one on a Mac whose Codealong
 *  doesn't say. */
export function cleanUpItem(lanes: Lane[], cleanUp: ((lanes: Lane[]) => void) | undefined): MenuAction | undefined {
  const known = lanes.filter((l) => l.cleanup);
  if (!cleanUp || known.length === 0) return undefined;
  const ok = known.filter((l) => l.cleanup?.ok);
  if (ok.length > 0) return { label: lanes.length === 1 ? 'Clean up worktree…' : `Clean up ${count(ok.length, 'worktree')}…`, run: () => cleanUp(ok) };
  const why = lanes.length === 1 ? known[0].cleanup?.why : 'none can go';
  return { label: `${lanes.length === 1 ? 'Clean up worktree' : 'Clean up worktrees'} (${why})`, enabled: false, run: () => {} };
}

/** Delete worktree…, where the window has a dialog to confirm it in (`del`): for a worktree Clean
 *  up keeps for what only it has, to throw that away (ui/DeleteWorktreeDialog.tsx). Never a main
 *  checkout, a folder, a reusable worktree or one a session runs in, which its device refuses too. */
export function deleteItem(lane: Lane, del: ((lane: Lane) => void) | undefined): MenuAction | undefined {
  if (!del || !lane.cleanup || lane.cleanup.ok) return undefined;
  if (lane.origin === 'main' || lane.origin === 'folder' || lane.chats || lane.startsChats || lane.reuse != null) return undefined;
  if (lane.sessions.some((s) => s.live)) return undefined;
  return { label: 'Delete worktree…', run: () => del(lane) };
}

/** New session here…: the quick panel on the worktree, from any window. The panel starts
 *  sessions on this device, so another device's worktree needs a window that says otherwise. */
export function newSessionItem(lane: Lane, run: (() => void) | undefined): MenuAction | undefined {
  if (!run && shortOf(lane.id)) return undefined;
  return { label: 'New session here…', run: run ?? (() => void showQuick({ laneId: lane.id, project: lane.project })) };
}

/** An item that may not be there, as a list of it or of nothing. */
export function some<T>(x: T | undefined): T[] {
  return x ? [x] : [];
}

/** The one item a helper that returns a list of none or one gave. */
export function item<T extends MenuSpec[number]>(spec: T[]): Exclude<T, 'separator'> | undefined {
  const [first] = spec;
  return first === 'separator' ? undefined : (first as Exclude<T, 'separator'>);
}

type Item = MenuAction | MenuGroup;

/** A menu from a layout: each group's actions that are there (or the window's extras in their
 *  places), a line between groups that have any, and with `keys` each action's key beside it. */
export function laidOut<A extends object>(layout: readonly (readonly string[])[], actions: A, extras: Record<string, MenuSpec>, keys?: boolean | 'chords'): MenuSpec {
  const byName = actions as Record<string, Item | undefined>;
  const group = (names: readonly string[]): MenuSpec =>
    names.flatMap((name): MenuSpec => {
      if (name in extras) return extras[name];
      const it = byName[name];
      if (!it) return [];
      const key = keys ? (keys === 'chords' ? CHORDS : KEYS)[name as keyof typeof KEYS] : undefined;
      return [key && !('items' in it) ? { ...it, accelerator: key } : it];
    });
  return sections(...layout.map(group));
}
