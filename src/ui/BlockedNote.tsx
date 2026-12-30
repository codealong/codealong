// The line where a provider's safety filter blocked an agent's replies, in a session's conversation:
// whose, how often in a row and how it went, with what the agent was told under the pointer.

import { blockedEnd, blockedWords } from '../blockedReplies';
import { itemKey } from '../turnFolds';
import type { TranscriptItem } from '../types';
import { cx, Icon } from './primitives';

/** `item` is the first note of `times` in a row (turnFolds.ts `rowsOf`), among all the `items` read. */
export function BlockedNote({ items, item, times = 1, working }: { items: TranscriptItem[]; item: TranscriptItem; times?: number; working: boolean }) {
  const end = blockedEnd(items, items.findIndex((x) => itemKey(x) === itemKey(item)), working);
  return (
    <div className={cx('ca-thread-note is-blocked', end === 'ended' && 'is-ended')} title={item.text}>
      <Icon name="shield" size={12} stroke={2} />
      {blockedWords(item.blocked ?? {}, times, end)}
    </div>
  );
}
