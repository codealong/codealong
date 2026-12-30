// Label chips for a session and a worktree: what a session waits on you for (lanes.ts), and the
// read of them (insights.ts), Jev's or an agent's tag: how far the work got, how risky a waiting
// command looks, and a worktree that looks finished.

import { blockedLabel, flaggedLabel } from '../blockedReplies';
import { endingLabel, finishedLabel, landingLabel, riskLabel, type InsightLabel } from '../insights';
import { endedBlocked, sessionFlag } from '../lanes';
import type { Lane, Session } from '../types';
import { Chip, Icon } from './primitives';

function Insight({ l }: { l: InsightLabel }) {
  return (
    <Chip className={`ca-insight is-${l.tone}`} title={l.title}>
      {l.label}
    </Chip>
  );
}

/** What the session waits on you for: asks you, needs approval, stuck, or an error. */
export function FlagChip({ session }: { session: Session }) {
  const l = sessionFlag(session);
  return l ? <Insight l={l} /> : null;
}

/** That a safety filter ended a turn of its conversation, or that it blocked replies in this one
 *  which its agent went on from. */
export function ProviderFlagChip({ session }: { session: Session }) {
  const l = flaggedLabel(session) ?? blockedLabel(session);
  return l ? <Insight l={l} /> : null;
}

/** What a session listed under another waits on you for, where its row has no other chips. */
export function WaitChip({ session }: { session: Session }) {
  return endedBlocked(session) ? <ProviderFlagChip session={session} /> : <FlagChip session={session} />;
}

/** The session's risk while it waits on you; else that it's finished; else how its turn leaves
 *  things with you while it's Your turn, and (for non-bot sessions) how far its work got. Not
 *  after a lost connection ended its turn: Jev read Claude Code's error, which it takes for being
 *  blocked. In one-line mode (`slim`), quiet turn endings (`Offers more`, `Waits on its own
 *  work`) stay out of the row's way. */
export function InsightChips({ session, slim = false }: { session: Session; slim?: boolean }) {
  const risk = riskLabel(session);
  const lost = !!session.connectionLost && session.status !== 'working';
  const finished = risk || lost ? null : finishedLabel(session);
  const rawEnding = risk || lost || finished ? null : endingLabel(session);
  const ending = slim && rawEnding?.tone === 'quiet' ? null : rawEnding;
  const landing = risk || lost || finished || session.bot ? null : landingLabel(session.insight);
  return (
    <>
      <ProviderFlagChip session={session} />
      {[risk, finished, ending, landing].map((l) => l && <Insight key={l.label} l={l} />)}
    </>
  );
}

/** That a session is finished, alone, with why in its tooltip: where sessions are listed to be
 *  marked done together, without room for the rest of the read. */
export function FinishedChip({ session }: { session: Session }) {
  const l = finishedLabel(session);
  return l ? <Insight l={l} /> : null;
}

export function LooksFinished({ lane }: { lane: Lane }) {
  if (!lane.looksFinished) return null;
  return <Insight l={{ label: 'Looks finished', tone: 'quiet', title: 'Every session here reads as done, and nothing is running. It may be ready to clean up.' }} />;
}

/** Armed to mark done once its current turn finishes cleanly (`Session.doneAfter`), or why it
 *  stayed open for follow-up (`Session.doneAfterKept`). In a session header (`onCancel`), clicking
 *  the armed chip disarms it. */
export function DoneAfterChip({ session: s, onCancel, compact = false }: { session: Session; onCancel?: () => void; compact?: boolean }) {
  if (s.doneAfter && !s.archived) {
    const label = compact ? 'Done after' : 'Done after turn';
    const title = s.doneAfter.archive
      ? `Marks done once this turn finishes cleanly (no questions, next steps, errors, or unsaved worktree changes).${onCancel ? ' Click to cancel.' : ''}`
      : `Closes its terminal once this turn ends and leaves its reply in Your turn.${onCancel ? ' Click to cancel.' : ''}`;
    if (onCancel) {
      return (
        <button type="button" className="ca-chip ca-doneafterchip is-cancel" title={title} onClick={onCancel}>
          <Icon name="circle-check" size={12} />
          <span>{label}</span>
          <Icon name="x" size={10} />
        </button>
      );
    }
    return (
      <Chip className="ca-doneafterchip" title={title}>
        <Icon name="circle-check" size={12} />
        {label}
      </Chip>
    );
  }
  if (s.doneAfterKept && !s.archived) {
    const why = s.doneAfterKept.why.replace(/\.$/, '');
    const title = `Not marked done: ${why}.`;
    return (
      <Chip className="ca-insight is-warn ca-doneafterkept" title={title}>
        <Icon name="circle-check" size={12} />
        {compact ? 'Not marked done' : `Not marked done: ${why}`}
      </Chip>
    );
  }
  return null;
}
