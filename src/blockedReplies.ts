// What a provider's safety filter blocking an agent's replies comes to, in words: the line in the
// conversation where it happened, the session's chip while its agent went on, and what's said of a
// turn it ended (SessionBlocker.tsx, the Flagged chip).

import type { InsightLabel } from './insights';
import { endedBlocked } from './lanes';
import { modelName } from './start';
import type { Session, TranscriptItem } from './types';

/** How a blocked reply went: its agent tried again and went on, is still trying, or its turn ended. */
export type BlockedEnd = 'went-on' | 'trying' | 'ended';

/** How the blocked reply at `i` went, by what came after it in its turn. What's left of a reply
 *  that was blocked too isn't its agent going on. */
export function blockedEnd(items: readonly TranscriptItem[], i: number, working: boolean): BlockedEnd {
  for (const it of items.slice(i + 1)) {
    if (it.kind === 'you' || it.kind === 'codealong' || it.kind === 'peer') return 'ended';
    if (it.kind !== 'agent' && it.kind !== 'tool') continue;
    if (!it.blocked) return 'went-on';
    if (it.failed) return 'ended';
  }
  return working ? 'trying' : 'ended';
}

/** Whose filter it was, where that's known. */
const filterOf = (by: string | null | undefined, unknown = 'The provider’s') => `${by ? `${by}’s` : unknown} safety filter`;

/** The line for `times` replies blocked in a row, the agent switched to another model after where
 *  its harness did that. */
export function blockedWords({ by, switchedTo }: NonNullable<TranscriptItem['blocked']>, times: number, end: BlockedEnd): string {
  if (end === 'ended') return times > 1 ? `${filterOf(by)} kept blocking its replies and ended the turn` : `${filterOf(by)} blocked a reply and ended the turn`;
  const how = switchedTo ? `switched to ${modelName(switchedTo, [])}` : 'tried again';
  const went = end === 'trying' ? (switchedTo ? `${how}, trying again` : 'trying again') : `it ${how} and went on`;
  return `${filterOf(by)} blocked ${times > 1 ? `${times} replies` : 'a reply'} · ${went}`;
}

/** The session's chip while replies were blocked in its latest turn and it went on. One whose turn
 *  a block ended is Flagged instead. */
export function blockedLabel(s: Pick<Session, 'blockedReplies' | 'flagged'>): InsightLabel | null {
  const b = s.blockedReplies;
  if (!b || s.flagged) return null;
  const many = b.times > 1;
  const how = b.switchedTo ? `switched to ${modelName(b.switchedTo, [])} to go on` : 'tried again';
  return {
    label: many ? `${b.times} replies blocked` : 'Reply blocked',
    tone: 'quiet',
    title: `${filterOf(b.by)} blocked ${many ? `${b.times} replies` : 'a reply'} since your last prompt, and it ${how}. It’s told to answer without what was blocked, so its answer may leave something out. Messages still reach it.`,
  };
}

export const blockedTitle = (s: Pick<Session, 'blocked'>) => `Blocked by ${filterOf(s.blocked?.by, 'its provider’s')}`;

/** What's said of a turn it ended under the pointer. */
export function blockedTurnWords(s: Pick<Session, 'blocked'>): string {
  return `${filterOf(s.blocked?.by)} blocked its reply and ended its last turn. What it did before that stands.`;
}

const KEPT_OFF = 'Automatic messages, resumes and account moves are blocked by default in Settings › Automation. You can still reply yourself.';

/** The Flagged chip, for a session a safety filter ended a turn of, its last or one before. */
export function flaggedLabel(s: Pick<Session, 'blocked' | 'flagged' | 'status'>): InsightLabel | null {
  if (!s.flagged) return null;
  const what = endedBlocked(s) ? blockedTurnWords(s) : 'Its provider’s safety filter ended a turn of this conversation.';
  return { label: 'Flagged', tone: 'bad', title: `${what} ${KEPT_OFF}` };
}
