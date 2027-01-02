// What a PR's, a todo's and a schedule's one-line row says after its title: only what would change
// which one you open next, since the panel beside the list has the rest (a session's is insights.ts
// `rowWords`). For a PR, what stands in its way and whose move it is; for a todo, what it waits on
// and whether an agent is on it; for a schedule, when it runs, what it wakes and what went wrong.

import { dateText } from './format';
import { daysUntil, dueWords, type DueTone } from './due';
import { agentApproves, askedPill, heldForAgent, prReady, prStand, questionPill, staleWords, turnPill, type PrStand } from './prStatus';
import { runsOnce } from './schedules';
import type { PrItem, ScheduleItem, Todo } from './types';

export interface EndWord {
  text: string;
  tone?: PrStand['tone'];
}

/** Whose move a PR is and why, in a few words: yours by what holds it up, someone else's by its
 *  author first, in grey since it isn't yours to fix. Null where its icon or its heading (`section`)
 *  says it: a draft, or one of yours ready to merge under that heading. Pinned, grouped by place or
 *  with no groups, no heading says it waits on your review, so its words do. */
export function prEndWord(pr: PrItem, section?: string): EndWord | null {
  // Someone waits for your words, which nothing else on the row says.
  const asked = askedPill(pr);
  const question = questionPill(pr) ?? (asked?.tone === 'attn' ? asked : null);
  if (question) return { text: [pr.mine ? null : pr.author, pr.mine ? question.text : question.text.toLowerCase()].filter(Boolean).join(' · '), tone: 'attn' };
  const stand = prStand(pr);
  if (!pr.mine) {
    const says = pr.reviewRequested ? reviewWord(pr, section) : (stand.says?.toLowerCase() ?? (prReady(pr) ? 'ready' : null));
    const text = [pr.author, says].filter(Boolean).join(' · ');
    return text ? { text } : null;
  }
  // Changes asked for say whose move it is now, once a check that fails or a conflict is out of the way.
  const turn = pr.checks.failed > 0 || pr.merge === 'conflicts' ? null : turnPill(pr);
  if (turn) return { text: turn.text, tone: turn.tone === 'attn' ? 'attn' : 'plain' };
  if (stand.says) return { text: stand.says, tone: stand.tone };
  if (pr.state === 'draft') return null;
  const reviewers = pr.reviewersAsked ?? [];
  if (reviewers.length > 0) return { text: `Waits on ${reviewers.join(', ')}` };
  if (staleWords(pr)) return { text: 'Stale approval', tone: 'attn' };
  if (prReady(pr)) return pr.state !== 'approved' ? { text: 'No review asked' } : section === 'ready' ? null : { text: 'Ready to merge' };
  if (pr.checks.pending > 0) return { text: `${pr.checks.pending} ${pr.checks.pending === 1 ? 'check' : 'checks'} running` };
  return null;
}

/** What a PR that asks for your review waits on: the agent's word, then yours. */
function reviewWord(pr: PrItem, section?: string): string | null {
  if (agentApproves(pr)) return 'agent approves';
  if (section === 'requested' || section === 'agent') return null;
  return heldForAgent(pr) ? 'agent reviewing' : 'your review';
}

/** What a todo waits on, or what its review is to look at: its row's words after its title. */
export function todoSays(todo: Todo, blocked: readonly Pick<Todo, 'title'>[]): string {
  if (todo.status === 'done') return '';
  if (todo.waiting) return todo.waiting.note ? `Waits for ${todo.waiting.note}` : 'Marked as waiting';
  if (blocked.length > 0) return blocked.length === 1 ? `Waits on “${blocked[0].title || 'Untitled'}”` : `Waits on ${blocked.length} todos`;
  return todo.review?.note ? `Review ${todo.review.note}` : '';
}

/** An open todo's due date as a column says it: Today, Fri, Jan 15, 4 days late. */
export function todoDue(todo: Pick<Todo, 'due' | 'status'>, now: number): { text: string; tone: DueTone; title: string } | null {
  const said = todo.due && todo.status !== 'done' ? dueWords(todo.due, now) : null;
  if (!said) return null;
  // The year only for one that far off that its month alone would read as this one's.
  const near = (daysUntil(todo.due!, now) ?? 0) < 270;
  const text = said.text.replace(/^Due /, '').replace(/ overdue$/, ' late').replace(near ? /, \d{4}$/ : /$^/, '');
  return { text: text.charAt(0).toUpperCase() + text.slice(1), tone: said.tone, title: `Due ${said.long}` };
}

/** When a schedule runs, without what its icon says (that it watches, that it runs once) or its
 *  panel has (the command it watches). */
export function scheduleWhen(s: Pick<ScheduleItem, 'when' | 'whenWords' | 'once'>, now: number): string {
  if (s.when.kind === 'watch') return `Watches every ${s.when.every}`;
  const once = runsOnce(s) && /^Once,? (\d{4})-(\d{2})-(\d{2})( .*)?$/.exec(s.whenWords);
  if (!once) return s.whenWords;
  const day = new Date(Number(once[1]), Number(once[2]) - 1, Number(once[3]));
  const year = day.getFullYear() === new Date(now).getFullYear() ? undefined : ('numeric' as const);
  return `${dateText(day, { month: 'short', day: 'numeric', year })}${once[4] ?? ''}`;
}

/** Who or what a schedule wakes, where that's more than a new session. */
export function scheduleWakes(s: Pick<ScheduleItem, 'run' | 'thread'>, sessionTitle: (key: string) => string | null, botName: (id: string) => string | null = () => null): string | null {
  const r = s.run;
  if (r.to === 'bot') return botName(r.bot ?? '') ?? 'a bot that’s gone';
  if (r.to === 'command') return 'a script';
  if (r.to !== 'session') return null;
  const title = (s.thread ? sessionTitle(s.thread) : null) ?? sessionTitle(r.session);
  return title && `to “${title}”`;
}

/** How far off a schedule's next run is, in one unit, days by the calendar. Empty for a watch,
 *  whose looks aren't runs, and for one with none to come. */
export function runsIn(item: { nextAt?: number | null; paused?: boolean; finished?: number | null; when?: Pick<ScheduleItem['when'], 'kind'> }, now: number): string {
  if (item.nextAt == null || item.paused || item.finished != null || item.when?.kind === 'watch') return '';
  const minutes = (item.nextAt - now) / 60_000;
  if (minutes < 1) return 'now';
  if (minutes < 60) return `in ${Math.floor(minutes)}m`;
  if (minutes < 24 * 60) return `in ${Math.floor(minutes / 60)}h`;
  const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  return `in ${Math.round((midnight(item.nextAt) - midnight(now)) / 86_400_000)}d`;
}

/** Whether a schedule that should go on running hasn't yet: a new one, or one whose time never came. */
export function neverRan(s: Pick<ScheduleItem, 'runs' | 'paused' | 'finished' | 'problem' | 'once' | 'when' | 'commandAsk'>): boolean {
  return s.runs.length === 0 && !s.commandAsk && !s.paused && s.finished == null && !s.problem && !runsOnce(s);
}
