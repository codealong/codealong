// The choice of a bot's ask that merges a PR (bots/merge.rs, botMerge.ts), among the ask's other
// choices in its tray (BotAsk.tsx): set apart from them, with the merge's mark, the bot's label
// for it, and what picking it does in Codealong's words from what GitHub said (the PR's title,
// repo and number, the commit, the method), and its own button, whose click is what merges. It
// asks GitHub for the PR's box as it shows, and where the PR has merged, closed or moved on since
// the bot asked, it says so in place of the button. While it merges, what came of it, and why it
// didn't, it says under it; the tray's other choices wait meanwhile.

import { useEffect, useState } from 'react';
import { mergeBoxSoon, mergeButton, mergeTerms, mergeWhat, mergeWorking, staleOf } from '../botMerge';
import { advanceClickHint, type QueueAdvance } from '../queue';
import type { AskMerge } from '../types';
import { Button, cx, Icon, Rich } from './primitives';

/** What the tray says of the merge: under way, done, or refused and why. */
export interface MergeNote {
  text: string;
  error: boolean;
}

interface Props {
  merge: AskMerge;
  /** The tray answers, dismisses or merges now. */
  busy: boolean;
  merging: boolean;
  /** What came of the last click: done, or refused with why. */
  note: MergeNote | null;
  done: boolean;
  /** A card in the notch, the peek or on the desktop: the terms go in the button's tooltip. */
  compact?: boolean;
  /** The bot runs on another machine, which merges it (calls.rs `bot_merge` refuses it here). */
  elsewhere?: boolean;
  /** Set when merging settles the bot's last open ask in a queue (for the ⌘-click hint in Sessions). */
  advance?: Pick<QueueAdvance, 'hasNext' | 'promptsAdvance'>;
  onMerge: (e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => void;
}

export function BotMergeChoice({ merge, busy, merging, note, done, compact = false, elsewhere = false, advance, onMerge }: Props) {
  const [stale, setStale] = useState<string | null>(null);
  useEffect(() => {
    let live = true;
    mergeBoxSoon(merge.repo, merge.number, merge.head).then(
      (box) => live && setStale(staleOf(merge, box)),
      // Not reading it leaves the button: the click asks GitHub again, and says why it won't.
      () => {},
    );
    return () => {
      live = false;
    };
  }, [merge]);
  const terms = mergeTerms(merge);
  const there = elsewhere && !stale ? 'Its machine merges it: pick it in Codealong there.' : null;
  const said = note?.text ?? stale ?? there;
  return (
    <div className={cx('ca-botmerge', stale && 'is-stale', note?.error && 'is-refused', done && 'is-done', compact && 'is-compact')} role="group" aria-label={`${merge.option}: ${mergeButton(merge)}`}>
      <div className="ca-botmerge-head">
        <Icon name="merge" size={14} className="ca-botmerge-mark" />
        <span className="ca-botmerge-option">
          <Rich text={merge.option} now={0} />
        </span>
        <span className="ca-botmerge-tag">Merges a PR</span>
      </div>
      <div className="ca-botmerge-pr">
        <span className="ca-botmerge-title" title={merge.title}>
          {merge.title || `#${merge.number}`}
        </span>
        <span className="ca-botmerge-what">{mergeWhat(merge)}</span>
      </div>
      {!compact && <p className="ca-botmerge-terms">{terms}</p>}
      <div className="ca-botmerge-foot">
        {said && (
          <span className={cx('ca-botmerge-note', note?.error && 'is-error')} role={note?.error ? 'alert' : undefined}>
            {done && <Icon name="check" size={12} stroke={2.25} />}
            {said}
          </span>
        )}
        {!stale && !done && !there && (
          <Button variant="primary" size="sm" icon="merge" className="ca-botmerge-go" disabled={busy} title={advanceClickHint(compact ? terms : undefined, advance, true)} onClick={(e) => onMerge(e)}>
            {merging ? mergeWorking(merge) : mergeButton(merge)}
          </Button>
        )}
      </div>
    </div>
  );
}
