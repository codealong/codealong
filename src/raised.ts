// What has a session ahead of the rest of what waits on you (`Raised`), in words: the chips that
// say so on its row, its header and the quick panel (ui/RaisedChips.tsx), the words at a one-line
// row's end (insights.ts `rowWords`) and a pill's label (ui/BarPills.tsx) all say it from here.
// lanes.ts `byRaise` has the order they go in.

import { agoPhrase } from './format';
import type { Raised } from './types';

/** What a session is ahead by, as `Session` and the floating bar's `BarItem` have it: the one the
 *  queues go by, and that it paged you, is on urgent work or is Loud, whichever of them that is. */
export interface Ahead {
  raised?: Raised;
  paged?: Raised;
  urgent?: Raised;
  loud?: Raised;
}

/** Whether it paged you while its turn goes on: it's listed with what needs you, though its turn
 *  runs as any does. The engine's `Session::paged_midturn` says the same. */
export function pagedMidturn(s: { status: string; paged?: Raised }): boolean {
  return s.paged != null && s.status === 'working';
}

/** Whether it's out of its place for a turn: moved to the top, or having paged you, which Back in
 *  line undoes. Urgent work is where it belongs, and so is a Loud session. */
export function outOfLine(s: Ahead): boolean {
  return s.raised != null && s.raised.kind !== 'urgent' && s.raised.kind !== 'loud';
}

/** A session taken up, or put back in line: its move and its page are spent, and it's as urgent and
 *  as Loud as it was (board.rs `apply_raise`). */
export function takenUp(s: Ahead): Ahead {
  return { raised: s.urgent ?? s.loud, paged: undefined };
}

/** A session whose call or questions you answered: its page is spent, and a move to the top holds
 *  until you send it something or see its finished turn (board.rs `page_answered`). */
export function pageAnswered(s: Ahead): Ahead {
  if (!s.paged) return {};
  return { raised: s.raised?.kind === 'paged' ? (s.urgent ?? s.loud) : s.raised, paged: undefined };
}

/** The one the queues go by, of what a session is ahead by for a turn and what `lasts`: that goes
 *  after your own moves and a page, and before an agent's move (lanes.ts `byRaise`). */
function leading(s: Ahead, lasts: Raised | undefined): Raised | undefined {
  const turn = outOfLine(s) ? s.raised : undefined;
  const agents = turn != null && turn.kind == null && !!turn.agent;
  return lasts && (!turn || agents) ? lasts : turn;
}

/** A session with its work said to be urgent, or no longer with none. */
export function withUrgent(s: Ahead, urgent: Raised | undefined): Ahead {
  return { urgent, raised: leading(s, urgent ?? s.loud) };
}

/** A session made Loud, which is quiet no more, or no longer with none. */
export function withLoud(s: Ahead, loud: Raised | undefined): Ahead & { quiet?: boolean } {
  return { loud, raised: leading(s, s.urgent ?? loud), ...(loud && { quiet: false }) };
}

const ended = (note: string) => note.trim().replace(/\.$/, '');

/** Who moved a session to the top, as its words say it: ` by Orchestrator` for an agent's, by
 *  its session's title, and nothing for yours. */
export function raisedBy(r: Raised): string {
  return r.agent ? ` by ${r.byTitle || 'an agent'}` : '';
}

/** The whole of a move to the top: whose, why, and what ends it. */
export function movedWords(r: Raised): string {
  return `Moved to the top${raisedBy(r)}${r.note ? `: ${ended(r.note)}` : ''}. It’s first in every queue until you send it something or see its finished turn`;
}

/** Whether the page is known to have reached the paging service, as far as Codealong knows: one on
 *  its way counts, until its answer says otherwise. */
const rang = (r: Raised) => r.went == null || r.went === 'sent';

/** What a page's chip says, before why: one that didn't go says it was tried, so a silent phone is
 *  no surprise. */
export function pagedLabel(r: Raised): string {
  return rang(r) ? 'Paged you' : 'Tried to page you';
}

/** The whole of a page: when, why, how it went, and what ends it. */
export function pagedWords(r: Raised, now: number): string {
  const how =
    r.went === 'held' ? ' Your phone wasn’t rung: another page had gone out in the five minutes before.' : r.went === 'unsure' ? ' Your phone may not have rung: the paging service didn’t confirm it.' : '';
  return `${pagedLabel(r)} ${agoPhrase(r.at, now)}${r.note ? `: ${ended(r.note)}` : ''}.${how} It’s at the top until you send it something or mark it seen`;
}

/** Whose word it is that a session's work is urgent: yours, its own agent's, or, on a helper, the
 *  session it works for, which `by` names. */
function urgentBy(r: Raised): string {
  if (r.by) return `, as is the work it helps with in “${r.byTitle || 'another session'}”`;
  return r.agent ? ', its agent says' : ', you said';
}

/** The whole of urgent work: whose word it is, why, and what ends it. */
export function urgentWords(r: Raised): string {
  const until = r.by ? 'It goes ahead until that work isn’t' : 'It goes ahead of the rest each time it waits on you, until its work is finished or you clear Urgent in its menu';
  return `Urgent${urgentBy(r)}${r.note ? `: ${ended(r.note)}` : ''}. ${until}`;
}

/** The whole of Loud: whose, on a helper, and what ends it. */
export function loudWords(r: Raised): string {
  if (r.by) return `Goes ahead with the session it helps, “${r.byTitle || 'another session'}”, which is Loud`;
  return 'Loud: it goes ahead of the rest each time it waits on you, until you uncheck Loud in its menu';
}
