// The choice of a bot's ask that archives idle sessions (bots/archive.rs, `AskArchive`), in
// Codealong's own words: the bot's label says what it calls the choice, and these check each
// offered session against the live board (archived already, moved on since it asked, active now)
// and word the card's button and terms. Archiving itself runs only at your click in the engine
// (`calls.rs` `bot_archive`).

import type { AskArchive, AskArchiveSession, Session } from './types';

/** Why a session offered to archive can no longer be archived as asked, or null while eligible. */
export function archiveSessionState(
  item: Pick<AskArchiveSession, 'at'>,
  live: Pick<Session, 'archived' | 'status' | 'lastActivity' | 'background' | 'running' | 'stalledSince' | 'listening' | 'bot' | 'orchestrator' | 'snoozedUntil' | 'aside' | 'reading' | 'queuedAt' | 'queued'> | null | undefined,
): string | null {
  if (!live) return null;
  if (live.archived) return 'Archived already';
  if (live.bot || live.orchestrator) return 'Bot session';
  if (live.status === 'working') return 'Working now';
  if (live.status === 'needs' || live.status === 'error') return 'Waiting on you';
  if (live.status === 'unread') return 'Has an unread reply';
  if (live.background || live.running) return 'Running a command';
  if (live.stalledSince != null) return 'Stuck mid-turn';
  if (live.listening) return 'Listening to a meeting';
  if (live.snoozedUntil != null) return 'Snoozed';
  if (live.aside != null || live.reading != null) return 'Held back';
  if (live.queuedAt != null || (live.queued?.length ?? 0) > 0) return 'Has a queued message';
  if (item.at > 0 && live.lastActivity > item.at) return 'Active since it asked';
  return null;
}

/** The archive card's button label for `selected` checked sessions out of `eligible` total. */
export function archiveButton(selected: number, eligible: number): string {
  if (eligible <= 1) return 'Archive session';
  if (selected === 0) return 'Select sessions to archive';
  if (selected === eligible) return `Archive ${selected} sessions`;
  return `Archive ${selected} of ${eligible} sessions`;
}

/** What the card says in place of its button when none of the offered sessions remain archivable. */
export function allStaleNote(states: readonly (string | null)[]): string | null {
  if (states.length === 0 || states.some((s) => s === null)) return null;
  if (states.every((s) => s === 'Archived already')) {
    return states.length === 1 ? 'This session has been archived already.' : 'All of these sessions have been archived already.';
  }
  return states.length === 1 ? `${states[0]}: nothing left to archive.` : 'None of these sessions are still idle and unchanged.';
}

type Offered = Pick<AskArchiveSession, 'key' | 'title' | 'worktree'>;

/** What the terms say of the worktrees that may go with the sessions `checked`, and of which
 *  it's true, or nothing where none may: as the choice's own words say it (archive.rs
 *  `worktrees_said`). One checked of `several` is named. */
function worktreesSaid(checked: readonly Offered[], several: boolean): string {
  const theirs = checked.filter((s) => s.worktree);
  const [one] = theirs;
  if (!one) return '';
  if (!several) return 'Its worktree is removed only if nothing in it would be lost. ';
  if (theirs.length === 1) return `The worktree of “${one.title || one.key}” is removed only if nothing in it would be lost. `;
  if (theirs.length === checked.length) return 'Each one’s worktree is removed only if nothing in it would be lost. ';
  return `${theirs.length} of them have a worktree made for them, each removed only if nothing in it would be lost. `;
}

/** The terms under the list, for the sessions `checked` in it, of `several` you can check or not:
 *  Codealong checks each again on click, and what becomes of the worktrees made for them. */
export function archiveTerms(checked: readonly Offered[], several: boolean): string {
  const what = several ? 'checked sessions' : 'this session';
  return `At your click, Codealong archives ${what} if still idle and unchanged. ${worktreesSaid(checked, several)}Conversations stay on disk to unarchive.`;
}

/** Whether `picked` (an answer's picks) picked the ask's archive choice. */
export function pickedArchive(a: Pick<AskArchive, 'option'> | null | undefined, picked: readonly string[] | undefined): boolean {
  return !!a && !!picked?.includes(a.option);
}
