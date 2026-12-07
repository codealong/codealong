// The sessions a bot's session started that are at work or wait on you, as pills under its status
// in its header (botConversation.ts `botPillsOf`): each its glyph, its title and what it waits on
// you for. A click shows it, where its question box is when it asks you something; a right-click
// has its menu; and the pointer resting on one opens a card with what it asks in its own words and
// what's suggested you answer, saying who suggested it.

import { botPillsOf, pillWaits, suggestedAnswer } from '../botConversation';
import { absolute, agoPhrase } from '../format';
import { sessionFlag, waitsOnYou } from '../lanes';
import type { Kin } from '../lineage';
import type { Lane, Session } from '../types';
import { HoverCard, useHoverCard, type HoverCardState } from './HoverCard';
import { Chip, cx, Icon, Rich, SessionGlyph } from './primitives';

export interface BotPillsProps {
  /** What its session started (`Lineage.to`): only what's at work or waits on you shows. */
  kin: readonly Kin[];
  now: number;
  onShow?: (lane: Lane, session: Session) => void;
  onMenu?: (lane: Lane, session: Session) => void;
}

export function BotPills({ kin, now, onShow, onMenu }: BotPillsProps) {
  const pills = botPillsOf(kin);
  if (pills.length === 0) return null;
  return (
    <div className="ca-botpills" role="list" aria-label="What it started that’s at work or waits on you">
      {pills.map((k) => (
        <BotPill key={k.session.key} kin={k} now={now} onShow={onShow} onMenu={onMenu} />
      ))}
    </div>
  );
}

/** What it waits on you for, as a pill ends with it: `asks you`, `needs approval`. */
function waitWords(s: Session): string | null {
  const label = sessionFlag(s)?.label;
  if (!label) return null;
  // A word that's all capitals (API) keeps them.
  return /^[A-Z]{2}/.test(label) ? label : label[0].toLowerCase() + label.slice(1);
}

function BotPill({ kin, now, onShow, onMenu }: { kin: Kin; now: number; onShow?: BotPillsProps['onShow']; onMenu?: BotPillsProps['onMenu'] }) {
  const c = useHoverCard();
  const s = kin.session;
  const waits = pillWaits(s);
  const words = waits ? waitWords(s) : null;
  return (
    <span ref={(el) => void (c.anchor.current = el)} className="ca-botpill" role="listitem">
      <Chip
        className={cx('ca-botpill-chip', waits && 'is-waiting')}
        label={words ? `${s.title}, ${words}` : s.title}
        act={
          onShow &&
          (() => {
            c.close();
            onShow(kin.lane, s);
          })
        }
        onMenu={onMenu && (() => onMenu(kin.lane, s))}
        hover={{ onPointerEnter: c.show, onPointerLeave: c.hide }}
      >
        <SessionGlyph s={s} size={12} />
        <span className="ca-botpill-title">{s.title}</span>
        {words && <span className="ca-botpill-wait">· {words}</span>}
      </Chip>
      {c.open && c.anchor.current && <BotPillCard card={c} session={s} words={words} now={now} />}
    </span>
  );
}

/** A pill's card: what the session asks you in its own words (or, at work, what it's doing), what's
 *  suggested you answer and who suggested it, as its question box says it, and what a click does. */
function BotPillCard({ card, session: s, words, now }: { card: HoverCardState; session: Session; words: string | null; now: number }) {
  const suggested = pillWaits(s) ? suggestedAnswer(s) : null;
  const since = s.statusSince ?? s.lastActivity;
  return (
    <HoverCard card={card} label={s.title} className="ca-botpill-card">
      <div className="ca-botpill-card-head">
        <SessionGlyph s={s} size={12} />
        <b>{s.title}</b>
        <span className="ca-meta" title={absolute(since)}>
          {words ?? 'at work'} · {agoPhrase(since, now)}
        </span>
      </div>
      {s.excerpt && (
        <p className={cx('ca-botpill-ask', pillWaits(s) && 'is-asked')}>
          <Rich text={s.excerpt} now={now} />
        </p>
      )}
      {suggested && (
        <div className="ca-botpill-jev">
          <span className="ca-botpill-jev-who">
            <Icon name="sparkles" size={12} />
            {suggested.by ? `Suggested by ${suggested.by}` : 'Suggested'}
          </span>
          <span className="ca-chip ca-botpill-jev-pick">{suggested.pick}</span>
          {suggested.why && <p className="ca-botpill-jev-why">{suggested.why}</p>}
        </div>
      )}
      <p className="ca-botpill-hint">{waitsOnYou(s) ? 'Click to answer it in its question box' : s.status === 'needs' ? 'Click to answer it' : 'Click to show it'}</p>
    </HoverCard>
  );
}
