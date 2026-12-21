// What a project team says about a session (its discussion, TeamThread.tsx's for channels and PRs),
// shown in the session's own conversation: a teammate's session you read, or one of yours the team
// reads. Which messages are comments, and where each goes among what the conversation draws, by
// its time. The cards and the box that writes one are TeammateSession.tsx's.

import type { ReactNode } from 'react';
import { mine, person, threadsOf, messagesFor } from './team';
import type { ThreadRow } from './turnFolds';
import type { PostAction, TeamMessage, TeamTopic, TeamView } from './types';

export type SessionTopic = Extract<TeamTopic, { kind: 'session' }>;

/** A comment as its card says it. */
export interface Comment {
  id: string;
  at: number;
  /** Their name, or You. */
  by: string;
  mine: boolean;
  /** A review's word beside it, where it was more than a comment (Looks good, Changes requested). */
  action: PostAction;
  message: TeamMessage;
  unread: boolean;
}

/** The session's discussion as comments, oldest first: a reaction is a chip on its message in
 *  Team, not a comment of its own, and a thread marked resolved says so on its message there. */
export function commentsOf(v: TeamView, topic: SessionTopic): Comment[] {
  const { byId } = threadsOf(v);
  const unread = new Set(v.unread);
  return messagesFor(v, topic)
    .filter((m) => {
      const group = byId.get(m.id);
      return m.post.action !== 'resolve' && (!group || group.root === m || group.replies.includes(m));
    })
    .sort((a, b) => a.at - b.at || a.id.localeCompare(b.id))
    .map((m) => ({ id: m.id, at: m.at, by: mine(v, m.author) ? 'You' : person(v, m.author), mine: mine(v, m.author), action: m.post.action, message: m, unread: unread.has(m.id) }));
}

/** A comment as the conversation places it (SessionThread.tsx `notes`): when, and its card. */
export interface ThreadNote {
  id: string;
  at: number;
  node: ReactNode;
}

/** When a row the conversation draws starts: its first item's time. */
export function rowAt(r: ThreadRow): number | undefined {
  switch (r.kind) {
    case 'item':
      return r.item.at;
    case 'tools':
      return r.calls[0]?.item.at;
    case 'answers':
      return r.result.at;
    case 'turn':
      return r.rows.length ? rowAt(r.rows[0]) : undefined;
  }
}

export type Placed<N> = { row: ThreadRow } | { note: N };

/**
 * The conversation's rows with the notes among them, each before the first row that started after
 * it, between rows and never inside one (a turn folded away doesn't hide one). One from before the
 * first row read waits for the page it falls in, unless the conversation is read from its start;
 * one after the last goes at the end. A row without a time keeps its place after the one before.
 */
export function placeNotes<N extends { at: number }>(rows: readonly ThreadRow[], notes: readonly N[], fromStart: boolean): Placed<N>[] {
  if (notes.length === 0) return rows.map((row) => ({ row }));
  const out: Placed<N>[] = [];
  let i = 0;
  let first = true;
  for (const row of rows) {
    const at = rowAt(row);
    if (at !== undefined) {
      while (i < notes.length && notes[i].at < at) {
        if (!first || fromStart) out.push({ note: notes[i] });
        i += 1;
      }
      first = false;
    }
    out.push({ row });
  }
  for (; i < notes.length; i += 1) out.push({ note: notes[i] });
  return out;
}
