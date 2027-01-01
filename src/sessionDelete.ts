// Which session the main window asks whether to delete (ui/DeleteSessionDialog.tsx), what it says
// Delete does, and how a session's helpers (active and archived, at any depth) are collected and
// chosen to delete with it. Its menu's Delete… opens it (menus.ts `SessionCan.deleteSession`) from
// wherever the session shows, without each handing a setter down: the dialog's host listens
// (MainDialogs.tsx). Delete is the engine's Archive and then some (actions/done.rs `Leave::Delete`).

import { useSyncExternalStore } from 'react';
import type { DeleteHelpers } from './api';
import { DELETES, HARNESS_APP, HARNESS_WORD } from './harness';
import { standsWords, unfinished } from './lanes';
import { keptByOrchestrator } from './orchestrators';
import type { Lane, ScheduleItem, Session } from './types';

let asked: Session | null = null;
const listeners = new Set<() => void>();

/** Asks whether to delete `s`. */
export function openSessionDelete(s: Session): void {
  asked = s;
  listeners.forEach((l) => l());
}

/** Closes it. */
export function closeSessionDelete(): void {
  asked = null;
  listeners.forEach((l) => l());
}

function subscribe(l: () => void): () => void {
  listeners.add(l);
  return () => listeners.delete(l);
}

/** The session it's asking about now, if any. */
export function useSessionDelete(): Session | null {
  return useSyncExternalStore(
    subscribe,
    () => asked,
    () => asked,
  );
}

/** Whether a local session's conversation can be deleted for good (harness.ts `DELETES`), not
 *  one in the Claude app, which keeps its own, nor a bot's or an orchestrator's own session. */
export function canDeleteSession(s: Session): boolean {
  if (s.visitor || !DELETES.includes(s.harness)) return false;
  if (s.harness === 'claude' && s.surface === 'app') return false;
  return !s.bot?.current && !keptByOrchestrator(s);
}

/** What Delete does to `s`, said before you say so: its conversation goes from its harness and
 *  Codealong for good, after it ends as Archive ends it, work under way stopped. */
export function deleteWords(s: Pick<Session, 'harness' | 'status' | 'ownWorktree'>): string {
  const gone = `Its conversation is deleted from ${HARNESS_WORD[s.harness]} and from Codealong for good: it can’t be resumed or found again.`;
  const stops = s.status === 'working' ? ' What it’s doing now stops.' : '';
  const ends = s.ownWorktree ? ' It closes, and the worktree made for it goes unless something in it would be lost.' : ' It closes where Codealong can close it.';
  return `${gone}${stops}${ends}`;
}

/** Every local helper descending from `rootKey` at any depth across `lanes` (active) and `extra`
 *  (archived helpers fetched from `archived_sessions`), deduplicated and cycle-safe. Ordered with
 *  unfinished helpers first so active work stands out, then finished unarchived, then archived,
 *  newest first within each group. */
export function allHelpersOf(lanes: readonly Lane[], rootKey: string, extra: readonly Session[] = []): Session[] {
  const pool: Session[] = [];
  const inPool = new Set<string>();
  const add = (s: Session) => {
    if (s.visitor || inPool.has(s.key)) return;
    inPool.add(s.key);
    pool.push(s);
  };
  for (const lane of lanes) {
    if (lane.device) continue;
    for (const s of lane.sessions) add(s);
  }
  for (const s of extra) add(s);

  const seen = new Set<string>([rootKey]);
  const parents = [rootKey];
  const out: Session[] = [];
  for (let parent = parents.shift(); parent !== undefined; parent = parents.shift()) {
    for (const s of pool) {
      if (s.helper?.parent !== parent || seen.has(s.key)) continue;
      seen.add(s.key);
      out.push(s);
      parents.push(s.key);
    }
  }
  const rank = (s: Session) => (canDeleteSession(s) ? 0 : 3) + (s.archived ? 2 : unfinished(s) ? 0 : 1);
  return out.sort((a, b) => rank(a) - rank(b) || b.lastActivity - a.lastActivity || a.key.localeCompare(b.key));
}

/** Helpers that will stay attached to an unfinished ancestor helper that isn't being deleted (one
 *  you unchecked, or one whose harness can't delete): maps each descendant's key to that
 *  ancestor's title. Mirrors `delete_helpers_of`'s refusal to descend into a `MakeOwn` helper. */
export function stayedWithKeptParent(helpers: readonly Session[], kept: ReadonlySet<string>): Map<string, string> {
  const keptOwners = new Map<string, string>();
  for (const h of helpers) {
    if (!h.archived && unfinished(h) && (!canDeleteSession(h) || kept.has(h.key))) {
      keptOwners.set(h.key, h.title);
    }
  }
  const stayed = new Map<string, string>();
  if (keptOwners.size === 0) return stayed;
  const byParent = new Map<string, Session[]>();
  for (const h of helpers) {
    const p = h.helper?.parent;
    if (!p) continue;
    const list = byParent.get(p);
    if (list) list.push(h);
    else byParent.set(p, [h]);
  }
  const walk: Array<[string, string]> = [...keptOwners.entries()];
  for (let item = walk.shift(); item !== undefined; item = walk.shift()) {
    const [parent, title] = item;
    for (const child of byParent.get(parent) ?? []) {
      if (stayed.has(child.key) || keptOwners.has(child.key)) continue;
      stayed.set(child.key, title);
      walk.push([child.key, title]);
    }
  }
  return stayed;
}

/** Turns the helpers shown in the Delete dialog and the keys you unchecked (`kept`) into the
 *  engine's `delete` and `keep` lists (`sessionDelete`). */
export function deleteHelpersChoice(helpers: readonly Session[], kept: ReadonlySet<string>): DeleteHelpers {
  const stayed = stayedWithKeptParent(helpers, kept);
  const del: string[] = [];
  const keep: string[] = [];
  for (const h of helpers) {
    if (stayed.has(h.key)) continue;
    const deletable = canDeleteSession(h);
    if (deletable && !kept.has(h.key)) {
      del.push(h.key);
    } else if (!h.archived && unfinished(h)) {
      keep.push(h.key);
    }
  }
  return { delete: del, keep };
}

/** One line under a helper's title in the Delete dialog: where it stands, which account runs it,
 *  and (when it can't be deleted or stays under a kept helper) what becomes of it instead. */
export function helperDeleteSummary(h: Session, now: number, deletable: boolean, stayedWithParent?: string): string {
  if (stayedWithParent) return `stays with “${stayedWithParent}” · ${h.account}`;
  const holder = h.surface === 'app' && DELETES.includes(h.harness) ? `the ${HARNESS_APP[h.harness]}` : HARNESS_WORD[h.harness];
  if (!h.archived && unfinished(h)) {
    const stands = standsWords(h, now);
    return deletable ? `${stands} · ${h.account}` : `${stands} · ${h.account} · becomes your own (${holder} can’t delete)`;
  }
  if (h.archived) {
    return deletable ? `archived · ${h.account}` : `archived · ${h.account} · stays archived (${holder} can’t delete)`;
  }
  return deletable ? `finished · ${h.account}` : `finished · ${h.account} · archived only (${holder} can’t delete)`;
}

/** Schedules that still point at `key` (active or paused, not finished), using the resolved
 *  `thread` when a schedule followed a move or copy, else `run.session`. */
export function schedulesTargeting(schedules: readonly ScheduleItem[] | undefined, key: string): ScheduleItem[] {
  return (schedules ?? []).filter((s) => s.run.to === 'session' && s.finished == null && (s.thread ?? s.run.session) === key);
}

/** Warning shown in the Delete dialog when schedules still send to the session being deleted,
 *  or null when none do. */
export function scheduleDeleteWarning(schedules: readonly ScheduleItem[]): string | null {
  if (schedules.length === 0) return null;
  if (schedules.length === 1) {
    const [only] = schedules;
    return only.paused
      ? `The paused schedule “${only.name}” points at this session. If resumed, its next run will start a fresh session without this conversation.`
      : `The schedule “${only.name}” sends to this session. Its next run will start a fresh session without this conversation.`;
  }
  const names =
    schedules.length === 2
      ? `“${schedules[0].name}” and “${schedules[1].name}”`
      : `“${schedules[0].name}”, “${schedules[1].name}”, and ${schedules.length - 2} more`;
  const allPaused = schedules.every((s) => s.paused);
  return allPaused
    ? `These paused schedules still point at this session: ${names}. If resumed, their next runs will start fresh sessions without this conversation.`
    : `These schedules still send to this session: ${names}. Their next runs will start fresh sessions without this conversation.`;
}

/** Explains what happens to deletable helpers you unchecked in the Delete dialog, or null when
 *  every selectable helper is checked. */
export function uncheckedHelpersNote(helpers: readonly Session[], kept: ReadonlySet<string>, stayed: ReadonlyMap<string, string>): string | null {
  let hasUnfinished = false;
  let hasFinished = false;
  let hasArchived = false;
  for (const h of helpers) {
    if (!canDeleteSession(h) || stayed.has(h.key) || !kept.has(h.key)) continue;
    if (h.archived) hasArchived = true;
    else if (unfinished(h)) hasUnfinished = true;
    else hasFinished = true;
  }
  if (!hasUnfinished && !hasFinished && !hasArchived) return null;
  if (hasUnfinished && !hasFinished && !hasArchived) return 'Unchecked unfinished helpers become sessions of your own.';
  if (!hasUnfinished && hasFinished && !hasArchived) return 'Unchecked helpers aren’t deleted: they’re archived instead.';
  if (!hasUnfinished && !hasFinished && hasArchived) return 'Unchecked helpers aren’t deleted and stay archived.';
  const parts = [
    hasUnfinished && 'unfinished ones become sessions of your own',
    hasFinished && 'finished ones are archived',
    hasArchived && 'archived ones stay archived',
  ].filter((p): p is string => !!p);
  const rest = parts.length > 2 ? `${parts.slice(0, -1).join(', ')}, and ${parts[parts.length - 1]}` : parts.join(', and ');
  return `Unchecked helpers aren’t deleted: ${rest}.`;
}
