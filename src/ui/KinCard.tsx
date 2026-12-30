// The card a resting pointer opens on a session in a header's tree of what came of it
// (SessionHeader.tsx `KinRow`), for one at work or waiting on you: what it asks you in its own
// words (or, at work, what it's doing), what's suggested you answer and who suggested it, as its
// question box says it, and what a click does.

import { flaggedLabel } from '../blockedReplies';
import { suggestedAnswer } from '../botConversation';
import { absolute, agoPhrase } from '../format';
import { endedBlocked, sessionFlag, waitsOnYou } from '../lanes';
import { kinWaits } from '../lineage';
import type { Session } from '../types';
import { HoverCard, type HoverCardState } from './HoverCard';
import { cx, Icon, Rich, SessionGlyph } from './primitives';

/** What it waits on you for, in a sentence's words: `asks you`, `needs approval`. */
export function waitWords(s: Session): string | null {
  const label = (sessionFlag(s) ?? (endedBlocked(s) ? flaggedLabel(s) : null))?.label;
  if (!label) return null;
  // A word that's all capitals (API) keeps them.
  return /^[A-Z]{2}/.test(label) ? label : label[0].toLowerCase() + label.slice(1);
}

export function KinCard({ card, session: s, now }: { card: HoverCardState; session: Session; now: number }) {
  const waits = kinWaits(s);
  const words = waits ? waitWords(s) : null;
  const suggested = waits ? suggestedAnswer(s) : null;
  const since = s.statusSince ?? s.lastActivity;
  return (
    <HoverCard card={card} label={s.title} className="ca-kincard">
      <div className="ca-kincard-head">
        <SessionGlyph s={s} size={12} />
        <b>{s.title}</b>
        <span className="ca-meta" title={absolute(since)}>
          {words ?? 'at work'} · {agoPhrase(since, now)}
        </span>
      </div>
      {s.excerpt && (
        <p className={cx('ca-kincard-ask', waits && 'is-asked')}>
          <Rich text={s.excerpt} now={now} />
        </p>
      )}
      {suggested && (
        <div className="ca-kincard-jev">
          <span className="ca-kincard-jev-who">
            <Icon name="sparkles" size={12} />
            {suggested.by ? `Suggested by ${suggested.by}` : 'Suggested'}
          </span>
          <span className="ca-chip ca-kincard-jev-pick">{suggested.pick}</span>
          {suggested.why && <p className="ca-kincard-jev-why">{suggested.why}</p>}
        </div>
      )}
      <p className="ca-kincard-hint">{waitsOnYou(s) ? 'Click to answer it in its question box' : s.status === 'needs' ? 'Click to answer it' : 'Click to show it'}</p>
    </HoverCard>
  );
}
