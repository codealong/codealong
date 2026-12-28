// The main window's Queue page (ui/QueuePage.tsx): everything that waits on you as one list, in the
// order every window works through it (quick.ts `windowRows`, queue.ts `byPlace`), with what each
// wants of you. What it lists, under which headings, what a row can answer at once and what its foot
// counts are here, as pure functions with tests; working through it is WaitingWork.tsx's.

import { askHeadlineOf } from './botConversation';
import { botOf } from './bots';
import { dueWords } from './due';
import { midturnWait, sessionWhy, waitsOnYou } from './lanes';
import { ALL_PROJECTS, attentionRows, GROUP_WORD, windowRows, type WindowRow } from './quick';
import type { Board, Session } from './types';

/** Rows under one heading. */
export interface QueueSection {
  id: string;
  label: string;
  rows: WindowRow[];
}

/** What a row is listed under: its group, as the quick panel heads it, and a due todo's own. */
const headingOf = (r: WindowRow): [string, string] => (r.kind === 'todo' ? ['due', 'Due'] : [r.group, GROUP_WORD[r.group]]);

/** The rows under their headings, in the order they come: a heading each time the kind changes. */
export function queueSections(rows: readonly WindowRow[]): QueueSection[] {
  const out: QueueSection[] = [];
  for (const row of rows) {
    const [id, label] = headingOf(row);
    const last = out[out.length - 1];
    if (last?.id === id) last.rows.push(row);
    else out.push({ id, label, rows: [row] });
  }
  return out;
}

/** What the page lists: what waits on you, or with nothing waiting, the sessions at work. */
export function queueListed(board: Board, project: string): { waiting: number; rows: WindowRow[] } {
  const waiting = windowRows(board, project);
  return { waiting: waiting.length, rows: waiting.length > 0 ? waiting : attentionRows(board, project, Infinity).rows };
}

/** The tray opens on the oldest ask. Name it and count all its questions, even when
 *  the bot's status line is about work it's doing in the meantime. A held call comes first. */
export function queueWants(s: Session, bots: Board['bots'], now: number): string {
  const showingAsk = s.status === 'needs' ? s.asks : midturnWait(s) != null && !s.paged;
  const asks = showingAsk && s.bot?.current ? botOf(bots, s)?.asks : undefined;
  if (!asks?.length) return sessionWhy(s.detail, s.headline, now);
  const count = asks.reduce((n, a) => n + a.questions.length, 0);
  const title = askHeadlineOf(asks[0]);
  return count > 1 ? `${count} questions · ${title}` : title;
}

/** The reply a row sends at a click: the first suggested, for a session that takes one as it is.
 *  Not while it waits at a prompt, where a message would turn down what it asks for. */
export function quickReply(s: Session): string | null {
  return waitsOnYou(s) ? null : (s.suggestions?.replies[0] ?? null);
}

/** What a due todo wants of you: it's listed only while nobody is on it. */
export function dueWants(due: string | null | undefined, now: number): string {
  const said = due ? dueWords(due, now)?.text : undefined;
  return said ? `${said} · nobody is on it` : 'Nobody is on it';
}

/** What the page's foot counts, of what isn't waiting: the sessions at work, what's snoozed until
 *  later today, and the todos ready to start. */
export interface QueueFoot {
  working: number;
  back: { sessions: number; prs: number; todos: number };
  ready: number;
}

export function queueFoot(board: Board, project: string, now: number): QueueFoot {
  const mine = (p: string) => project === ALL_PROJECTS || p === project;
  const midnight = new Date(now).setHours(24, 0, 0, 0);
  const today = (until: number | null | undefined) => until != null && until > now && until < midnight;
  const lanes = board.lanes.filter((l) => mine(l.project));
  return {
    working: attentionRows(board, project).counts.working,
    back: {
      sessions: lanes.reduce((n, l) => n + l.sessions.filter((s) => !s.visitor && !s.archived && today(s.snoozedUntil)).length, 0),
      prs: board.prs.filter((p) => mine(p.project) && today(p.snoozedUntil)).length,
      todos: board.todos.filter((t) => mine(t.project) && !t.archivedAt && t.status !== 'done' && today(t.snoozedUntil)).length,
    },
    ready: (board.todoQueue?.ready ?? []).filter((t) => mine(t.project)).length,
  };
}
