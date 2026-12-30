// Turn-blocker cards docked directly above a session's reply box (SessionPanel.tsx): why a
// session's last turn stopped badly (usage limit, cut off partway, signed out, blocked by its
// provider's safety filter, API error, or a transient network error Codealong carries on itself) or why a new turn would hit its account's
// usage limit. Laid out like SessionApproval.tsx (header with icon and time, raw harness text in a
// copyable code well, and a footer with a plain-English note beside right-aligned buttons, primary
// last). When an account-level usage limit applies alongside a session blocker, it folds into that
// card as one decision with Move… promoted to primary so there's never a duplicate Move… button.
// A PR's box has the same card over it when GitHub doesn't answer (PrBox.tsx `Unanswered`).

import type { ReactNode } from 'react';
import { accountLimitPhrase, accountLimitSnoozeable, accountLimitSnoozeTitle, accountLimitWords, type AccountLimit } from '../accountLimit';
import { blockedTitle, blockedTurnWords } from '../blockedReplies';
import { agoPhrase, duration, resetsPhrase } from '../format';
import { apiErrorWords, cutOffWords, endedBlocked, endedOnApiError, endedPhrase, endedSignedOut, LIMIT_CARRY_ON_GRACE_MS, limitPhrase, limitWords, signedOutWords } from '../lanes';
import { chordSigns, type SessionActions } from '../menus';
import { AUTO_SNOOZE_CHORD, limitSnoozeTitle, suggestedIn, suggestedSnooze } from '../snooze';
import type { Session } from '../types';
import { CodeBlock } from './CopyButton';
import { Button, cx, Icon } from './primitives';

export interface SessionBlockerProps {
  session: Session;
  now: number;
  actions?: SessionActions;
  /** Asks which account or agent to move or hand off to (MoveAccount.tsx), where it can move. */
  onMove?: () => void;
  /** Active account-level usage limit that a new turn on this session would hit, when this
   *  session's own last turn didn't stop at a limit (accountLimit.ts `accountLimitFor`). */
  accountLimit?: AccountLimit | null;
}

/** Move… in a turn-blocker card: asks which account or agent to move or hand off to. */
function MoveButton({ onMove, primary = false }: { onMove: () => void; primary?: boolean }) {
  return (
    <Button variant={primary ? 'primary' : 'secondary'} size="sm" title="Move or hand off to another account or agent" onClick={onMove}>
      Move…
    </Button>
  );
}

interface FoldedAccountLimit {
  limit: AccountLimit & { phrase: string };
  tooltip: string;
  snooze?: { title: string; run: () => void };
}

export interface BlockerCardProps {
  warn?: boolean;
  icon: string;
  spin?: boolean;
  title: string;
  when?: string;
  detail?: string;
  note: string;
  tooltip: string;
  also?: FoldedAccountLimit;
  actions?: ReactNode;
}

export function BlockerCard({ warn = false, icon, spin = false, title, when, detail, note, tooltip, also, actions }: BlockerCardProps) {
  return (
    <div className={cx('ca-blocker', warn && 'is-warn')} role="note">
      <div className="ca-blocker-head" title={tooltip}>
        <Icon name={icon} size={14} className={spin ? 'ca-blocker-spin' : undefined} />
        <span className="ca-blocker-title">{title}</span>
        {when && <span className="ca-blocker-when">{when}</span>}
      </div>
      {detail && <CodeBlock text={detail} className="ca-blocker-detail" />}
      {also && (
        <div className="ca-blocker-also" title={also.tooltip}>
          <Icon name="gauge" size={14} />
          <span className="ca-blocker-also-title">{also.limit.phrase}</span>
          {also.snooze && (
            <button type="button" className="ca-blocker-link" title={also.snooze.title} onClick={also.snooze.run}>
              Snooze until it lifts
            </button>
          )}
        </div>
      )}
      <div className="ca-blocker-foot">
        <span className="ca-blocker-note">{note}</span>
        {actions && <div className="ca-blocker-actions">{actions}</div>}
      </div>
    </div>
  );
}

function buildFoldedLimit(accountLimit: AccountLimit | null | undefined, s: Session, now: number, actions: SessionActions | undefined, onMove: (() => void) | undefined): FoldedAccountLimit | undefined {
  if (!accountLimit || s.limit || s.status === 'working' || s.archived) return undefined;
  const canSnooze = !!(actions?.snoozeUntil && accountLimitSnoozeable(accountLimit, now) && accountLimit.resetsAt != null);
  return {
    limit: { ...accountLimit, phrase: accountLimitPhrase(accountLimit, now) },
    tooltip: accountLimitWords(accountLimit, now, !!onMove),
    snooze: canSnooze
      ? {
          title: accountLimitSnoozeTitle(accountLimit.resetsAt!, now),
          run: () => actions?.snoozeUntil?.(accountLimit.resetsAt!),
        }
      : undefined,
  };
}

/** Places Move… last as primary when an account limit makes retrying locally wait, else first. */
function pairActions(action: ReactNode, onMove: (() => void) | undefined, movePrimary: boolean): ReactNode {
  if (!action && !onMove) return undefined;
  return movePrimary && onMove ? (
    <>
      {action}
      <MoveButton onMove={onMove} primary />
    </>
  ) : (
    <>
      {onMove && <MoveButton onMove={onMove} />}
      {action}
    </>
  );
}

function liftedLimitNote(limit: NonNullable<Session['limit']>, now: number, hasCarryOn: boolean): string {
  const carryAt = limit.resetsAt! + LIMIT_CARRY_ON_GRACE_MS;
  if (limit.continues && carryAt > now) {
    return `It has lifted: Codealong carries it on ${resetsPhrase(carryAt, now)}.`;
  }
  return hasCarryOn
    ? 'It has lifted: Carry on sends it a message to pick up where it left off.'
    : 'It has lifted since: send it something to go on.';
}

function limitBlockerNote(limit: NonNullable<Session['limit']>, now: number, hasMoveOn: boolean, hasMove: boolean, hasCarryOn: boolean): string {
  if (limit.resetsAt != null && limit.resetsAt <= now) return liftedLimitNote(limit, now, hasCarryOn);
  if (hasMoveOn && limit.moveTo) return `${limit.moveTo} has room: it goes on there now, where it stopped.`;
  if (limit.spendCapped) return hasMove ? 'Out of extra usage: add credits, or move to another account.' : 'Out of extra usage: add credits or wait for the limit to lift.';
  if (limit.continues) return hasMove ? 'Codealong carries it on when it lifts, or move now.' : 'Codealong tells it to carry on once it lifts.';
  return hasMove ? 'Wait for it to lift, or move to another account.' : 'Wait for it to lift before sending another turn.';
}

function LimitBlocker({ session: s, now, actions, onMove }: { session: Session; now: number; actions?: SessionActions; onMove?: () => void }) {
  const limit = s.limit!;
  const lifted = limit.resetsAt != null && limit.resetsAt <= now;
  const inGrace = lifted && !!limit.continues && limit.resetsAt! + LIMIT_CARRY_ON_GRACE_MS > now;
  const liftsAt = suggestedSnooze(s, now);
  const snoozeTillLifted = liftsAt && liftsAt.why !== 'reply' ? suggestedIn(actions?.snooze) : null;
  const moveOn = lifted ? undefined : actions?.moveOn;
  const hasMoveOn = !!moveOn;
  const carryOn = lifted ? actions?.carryOnLimit : undefined;
  const carryBtn = carryOn && (
    <Button
      variant={inGrace ? 'secondary' : 'primary'}
      size="sm"
      title="It’s sent a message saying the usage limit has lifted, to carry on where it left off"
      onClick={() => carryOn.run()}
    >
      {inGrace ? carryOn.label : 'Carry on'}
    </Button>
  );
  const activeActions = !!(snoozeTillLifted && liftsAt) || hasMoveOn || !!onMove;
  return (
    <BlockerCard
      warn={inGrace}
      icon={inGrace ? 'refresh' : 'gauge'}
      spin={inGrace}
      title={limitPhrase(limit, now)}
      note={limitBlockerNote(limit, now, hasMoveOn, !!onMove, !!carryOn)}
      tooltip={limitWords(s.account, limit, now, hasMoveOn, true)}
      actions={
        lifted ? (
          pairActions(carryBtn, onMove, false)
        ) : activeActions ? (
          <>
            {snoozeTillLifted && liftsAt && (
              <Button size="sm" title={`${limitSnoozeTitle(liftsAt, limit, now)} (${chordSigns(AUTO_SNOOZE_CHORD)})`} onClick={() => snoozeTillLifted.run()}>
                {liftsAt.why === 'room' ? 'Snooze until it has room' : 'Snooze until it lifts'}
              </Button>
            )}
            {moveOn ? (
              <Button variant="primary" size="sm" title="Its conversation goes on under that account, told to carry on where it stopped; this one is closed and archived" onClick={() => moveOn.run()}>
                {moveOn.label}
              </Button>
            ) : (
              onMove && <MoveButton onMove={onMove} />
            )}
          </>
        ) : undefined
      }
    />
  );
}

function cutOffBlockerNote(s: Session, hasCarryOn: boolean, folded: FoldedAccountLimit | undefined, hasMove: boolean): string {
  if (folded) {
    return hasMove
      ? `Carrying on here will hit ${folded.limit.account}’s limit; move to another account instead.`
      : `Carrying on here will hit ${folded.limit.account}’s limit.`;
  }
  if (!hasCarryOn) return 'What ran it ended: its terminal closed, or the Mac restarted.';
  return s.hosted ? 'Carry on sends it a message to pick up where it left off.' : 'What ran it ended: Carry on resumes where it left off.';
}

function CutOffBlocker({ session: s, now, actions, onMove, folded }: { session: Session; now: number; actions?: SessionActions; onMove?: () => void; folded?: FoldedAccountLimit }) {
  const movePrimary = !!(folded && onMove);
  const carryOnBtn = actions?.carryOn && (
    <Button
      variant={movePrimary ? 'secondary' : 'primary'}
      size="sm"
      title={
        s.hosted
          ? 'It’s sent a message saying its last turn was cut off, to carry on where it left off'
          : 'It goes on where its account’s last session did, told to carry on the turn that was cut off'
      }
      onClick={() => actions.carryOn?.run()}
    >
      {actions.carryOn.label}
    </Button>
  );
  return (
    <BlockerCard
      icon="alert"
      title={endedPhrase(s, 'cut-off')}
      when={agoPhrase(s.cutOff!, now)}
      note={cutOffBlockerNote(s, !!actions?.carryOn, folded, !!onMove)}
      tooltip={cutOffWords(!!actions?.carryOn)}
      also={folded}
      actions={pairActions(carryOnBtn, onMove, movePrimary)}
    />
  );
}

function signedOutBlockerNote(account: string, continues: boolean, folded: FoldedAccountLimit | undefined, hasMove: boolean): string {
  if (folded) {
    const tail = hasMove ? ' unless you move to another account.' : '.';
    return continues
      ? `Codealong retries once ${account} is signed in, though a new turn here will hit its limit${tail}`
      : `Once signed in, a new turn here will hit ${folded.limit.account}’s limit${tail}`;
  }
  return continues ? `Codealong carries it on once ${account} is signed in again.` : 'Once you’ve signed in, send it something to go on.';
}

function SignedOutBlocker({ session: s, now, actions, onMove, folded }: { session: Session; now: number; actions?: SessionActions; onMove?: () => void; folded?: FoldedAccountLimit }) {
  const signedOut = s.signedOut!;
  const said = signedOut.said.trim() || undefined;
  const moveWhenFolded = folded ? onMove : undefined;
  const movePrimary = !!moveWhenFolded;
  const signInBtn = actions?.signIn && (
    <Button variant={movePrimary ? 'secondary' : 'primary'} size="sm" icon="terminal" title={`Opens a terminal that signs ${s.account} in`} onClick={() => actions.signIn?.run()}>
      {actions.signIn.label}
    </Button>
  );
  return (
    <BlockerCard
      icon="key"
      title={endedPhrase(s, 'signed-out')}
      when={agoPhrase(signedOut.at, now)}
      detail={said}
      note={signedOutBlockerNote(s.account, !!signedOut.continues, folded, !!moveWhenFolded)}
      tooltip={signedOutWords(s, !!actions?.signIn)}
      also={folded}
      actions={pairActions(signInBtn, moveWhenFolded, movePrimary)}
    />
  );
}

function apiBlockerNote(network: boolean, hasTryAgain: boolean, folded: FoldedAccountLimit | undefined, hasMove: boolean): string {
  if (network) {
    if (folded) {
      return hasMove
        ? `Codealong retries once the API can be reached, though a new turn here will hit ${folded.limit.account}’s limit unless you move to another account.`
        : `Codealong retries once the API can be reached, though a new turn here will hit ${folded.limit.account}’s limit.`;
    }
    return 'Codealong carries it on once the API can be reached.';
  }
  if (folded) {
    return hasMove
      ? `Trying again here will hit ${folded.limit.account}’s limit; move to another account instead.`
      : `Trying again here will hit ${folded.limit.account}’s limit.`;
  }
  return hasTryAgain ? 'Try again sends it a message to carry on where it left off.' : 'Send it something to try again.';
}

function ApiErrorBlocker({ session: s, now, actions, onMove, folded }: { session: Session; now: number; actions?: SessionActions; onMove?: () => void; folded?: FoldedAccountLimit }) {
  const network = !!s.connectionLost?.continues;
  const movePrimary = !!(folded && onMove);
  const said = s.apiError?.said.trim() || undefined;
  const at = s.apiError?.at ?? s.connectionLost?.at;
  const when = at != null ? (network ? `for ${duration(at, now)}` : agoPhrase(at, now)) : undefined;
  const title = network ? 'Couldn’t reach its API' : said ? 'API error' : endedPhrase(s, 'api');
  const tryBtn = actions?.tryAgain && (
    <Button
      variant={!network && !movePrimary ? 'primary' : 'secondary'}
      size="sm"
      title="It’s sent a message saying its last turn ended on an API error, to try again where it left off"
      onClick={() => actions.tryAgain?.run()}
    >
      {actions.tryAgain.label}
    </Button>
  );
  return (
    <BlockerCard
      warn={network}
      icon={network ? 'refresh' : 'alert'}
      spin={network}
      title={title}
      when={when}
      detail={said}
      note={apiBlockerNote(network, !!actions?.tryAgain, folded, !!onMove)}
      tooltip={apiErrorWords(s, !!actions?.tryAgain)}
      also={folded}
      actions={pairActions(tryBtn, onMove, movePrimary)}
    />
  );
}

/** A turn its provider's safety filter ended. No Try again: the same request would be blocked again. */
function BlockedBlocker({ session: s, now, onMove, folded }: { session: Session; now: number; onMove?: () => void; folded?: FoldedAccountLimit }) {
  const blocked = s.blocked!;
  const instead = onMove ? 'Ask in other words, or move it to another provider.' : 'Ask in other words, or start it on another provider.';
  return (
    <BlockerCard
      icon="shield"
      title={blockedTitle(s)}
      when={agoPhrase(blocked.at, now)}
      detail={blocked.said.trim() || undefined}
      note={`Trying again would likely be blocked too. ${instead}`}
      tooltip={blockedTurnWords(s)}
      also={folded}
      actions={onMove && <MoveButton onMove={onMove} primary />}
    />
  );
}

function AccountLimitBlocker({ active, onMove }: { active: FoldedAccountLimit; onMove?: () => void }) {
  const hasActions = !!active.snooze || !!onMove;
  const note = onMove
    ? 'A new turn here waits on it, unless you move to another account.'
    : `A new turn here will hit ${active.limit.account}’s limit.`;
  return (
    <BlockerCard
      warn
      icon="gauge"
      title={active.limit.phrase}
      note={note}
      tooltip={active.tooltip}
      actions={
        hasActions ? (
          <>
            {active.snooze && (
              <Button size="sm" title={active.snooze.title} onClick={active.snooze.run}>
                Snooze until it lifts
              </Button>
            )}
            {onMove && <MoveButton onMove={onMove} />}
          </>
        ) : undefined
      }
    />
  );
}

export function SessionBlocker({ session: s, now, actions, onMove, accountLimit }: SessionBlockerProps) {
  const activeAccountLimit = buildFoldedLimit(accountLimit, s, now, actions, onMove);
  const hasLimit = !!(s.limit && s.status !== 'working');
  const hasCutOff = s.cutOff != null && s.status !== 'working';
  const hasSignedOut = endedSignedOut(s);
  const hasBlocked = endedBlocked(s);
  const hasApiError = endedOnApiError(s);
  // When an account-level limit applies alongside a session blocker, fold it into the last
  // session blocker card so there is one decision and one Move… button.
  const foldInto = hasApiError ? 'api' : hasBlocked ? 'blocked' : hasSignedOut ? 'signed-out' : hasCutOff ? 'cut-off' : null;
  if (!hasLimit && !hasCutOff && !hasSignedOut && !hasBlocked && !hasApiError && !activeAccountLimit) return null;

  return (
    <div className="ca-blocker-stack">
      {hasLimit && <LimitBlocker session={s} now={now} actions={actions} onMove={onMove} />}
      {hasCutOff && <CutOffBlocker session={s} now={now} actions={actions} onMove={onMove} folded={foldInto === 'cut-off' ? activeAccountLimit : undefined} />}
      {hasSignedOut && <SignedOutBlocker session={s} now={now} actions={actions} onMove={onMove} folded={foldInto === 'signed-out' ? activeAccountLimit : undefined} />}
      {hasBlocked && <BlockedBlocker session={s} now={now} onMove={onMove} folded={foldInto === 'blocked' ? activeAccountLimit : undefined} />}
      {hasApiError && <ApiErrorBlocker session={s} now={now} actions={actions} onMove={onMove} folded={foldInto === 'api' ? activeAccountLimit : undefined} />}
      {activeAccountLimit && !foldInto && <AccountLimitBlocker active={activeAccountLimit} onMove={onMove} />}
    </div>
  );
}
