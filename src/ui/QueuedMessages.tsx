// Queued messages waiting on a session's running turn, shared by a session's full record
// (`SessionThread.tsx`) and a bot's conversation (`BotConversation.tsx`): optimistic send/unqueue
// tracking (`ahead.ts`), how long each has waited (`queuedFor`, by the window's ticking `now`), Send
// now, Edit (back into the reply box), Remove, and failure recovery. ⌃⏎ in the empty reply box is
// Send now on all of yours (`useSendHeld`).

import { Fragment, useCallback, useMemo, useState } from 'react';
import { fromCodealong, heldWords, steerAhead, steerAllAhead, unqueueAhead, useAhead, type Ahead } from '../ahead';
import { awayActs, type Away } from '../away';
import type { MenuSpec } from '../contextMenu';
import { addToDraft } from '../drafts';
import { editsHeld, removesHeld, sendsHeldNow } from '../harness';
import { isScheduleText } from '../orchestrators';
import { errorText } from '../report';
import { useAside } from '../side';
import type { QueuedMessage, Session } from '../types';
import { Button } from './primitives';
import { land } from './replyWays';
import { SentCard, heldItem, NotYetSaid, queuedKey, queuedState, queuedWord, uneditable, YourText } from './ThreadRows';

export interface UnheldError {
  key: string;
  id: string;
  why: string;
  removing: boolean;
  words?: string;
}

export interface SessionQueueState {
  /** Optimistic sends for this session (filtered to user-authored sends when `userOnly`). */
  sends: Ahead[];
  /** Messages currently held by the harness or Codealong, excluding those being steered or removed. */
  queued: QueuedMessage[];
  /** True while a removal is in flight, pausing sibling actions until Claude Code's re-queue settles. */
  removing: boolean;
  /** True while the reply box below belongs to a side conversation rather than this session. */
  aside: boolean;
  /** Why the last Send now, Edit or Remove on a held message didn't go through. */
  unheld: UnheldError | null;
  steer: (m: QueuedMessage) => void;
  unqueue: (m: QueuedMessage) => void;
  edit: (m: QueuedMessage, words: string) => void;
  clearUnheld: () => void;
  /** Filters `sent` to hide optimistic sends already represented by a `queued` row or mid-removal. */
  visibleSends: (sent: Ahead[]) => Ahead[];
}

/** Whether `m` is a user-authored queued message (not Codealong's own, another session's, or a
 *  schedule wakeup), shown in a bot's conversation where non-user wakeups stay in the session. */
export function isUserQueued(m: QueuedMessage): boolean {
  return heldItem(m) == null && !isScheduleText(m.text);
}

/** Tracks optimistic sends, removals and held-message actions for `session`. Pass `userOnly: true`
 *  for a bot's conversation so non-user wakeups (schedules, helpers, peer messages) stay out. */
export function useQueuedMessages(session: Session | null, { userOnly = false }: { userOnly?: boolean } = {}): SessionQueueState {
  const key = session?.key ?? '';
  const ahead = useAhead();
  const sends = useMemo(
    () =>
      key
        ? ahead.filter((a) => {
            if (a.change.kind !== 'send' || a.change.key !== key) return false;
            if (!userOnly) return true;
            // An answer to what its session waits on is the session's: no `you` of the bot's has it.
            if (a.change.given) return false;
            if (a.change.held && heldItem(a.change.held) != null) return false;
            return !fromCodealong(a.change.text) && !isScheduleText(a.change.text);
          })
        : [],
    [ahead, key, userOnly],
  );
  const removals = useMemo(
    () => (key ? ahead.flatMap((a) => (a.change.kind === 'unqueue' && a.change.key === key ? [{ id: a.change.id, going: a.doneAt == null }] : [])) : []),
    [ahead, key],
  );
  const queued = useMemo(() => {
    if (!session) return [];
    const steered = new Set(sends.flatMap((a) => (a.change.kind === 'send' && a.change.steers ? [a.change.steers] : [])));
    const removed = new Set(removals.map((r) => r.id));
    return (session.queued ?? []).filter((m) => !steered.has(m.id) && !removed.has(m.id) && (!userOnly || isUserQueued(m)));
  }, [session, sends, removals, userOnly]);
  const [rawUnheld, setUnheld] = useState<UnheldError | null>(null);
  const unheld = rawUnheld && rawUnheld.key === key ? rawUnheld : null;
  const clearUnheld = useCallback(() => setUnheld(null), []);
  const steer = useCallback(
    (m: QueuedMessage) => {
      if (!session) return;
      setUnheld(null);
      steerAhead(session, m).catch((e: unknown) => setUnheld({ key: session.key, id: m.id, why: errorText(e), removing: false }));
    },
    [session],
  );
  const unqueue = useCallback(
    (m: QueuedMessage) => {
      if (!session) return;
      setUnheld(null);
      unqueueAhead(session, m).catch((e: unknown) => setUnheld({ key: session.key, id: m.id, why: errorText(e), removing: true }));
    },
    [session],
  );
  // It comes out as you start rather than changing where it's held once you're done: a turn takes
  // in what it holds as a step ends, which is often sooner than you'd finish. Its words go in the
  // box once it's out, so one the turn took first isn't there to send twice.
  const edit = useCallback(
    (m: QueuedMessage, words: string) => {
      if (!session) return;
      setUnheld(null);
      unqueueAhead(session, m).then(
        () => addToDraft(session.key, words),
        (e: unknown) => setUnheld({ key: session.key, id: m.id, why: errorText(e), removing: true, words }),
      );
    },
    [session],
  );
  const aside = useAside(key);
  // While one is being taken out, yours that were held stay out of sight too, since Claude Code
  // gives them all back and they go in again under new ids (`unqueueAhead`), and nothing else is
  // done to what's held until it's over.
  const removing = removals.some((r) => r.going);
  const visibleSends = useCallback(
    (sent: Ahead[]) => {
      const held = new Set(queued.map((m) => m.id));
      return sent.filter((a) => a.queuedAs == null || (!held.has(a.queuedAs) && !removing));
    },
    [queued, removing],
  );
  return { sends, queued, removing, aside, unheld, steer, unqueue, edit, clearUnheld, visibleSends };
}

/** Send now on all of yours that wait on `session`'s turn, oldest first, for ⌃⏎ in its empty reply
 *  box; none for null, where that isn't offered. Says whether there was anything to send. Where one
 *  doesn't go, it and those after it are still held, and its box says why, or `onFailed` hears it
 *  where no box on the session shows any more. */
export function useSendHeld(session: Session | null, onFailed?: (why: string) => void): () => boolean {
  const { queued, removing } = useQueuedMessages(session, { userOnly: true });
  return () => {
    if (!session || removing || queued.length === 0) return false;
    steerAllAhead(session, queued).catch((e: unknown) => {
      const why = errorText(e);
      if (!land(session.key, { text: why, error: true })) onFailed?.(why);
    });
    return true;
  };
}

export interface QueuedMessagesListProps {
  session: Session;
  queue: SessionQueueState;
  now: number;
  answeredBelow?: boolean;
  /** Why nothing reaches its device, which holds them: nothing's done to them until it's back. */
  away?: Away | null;
  onMenu?: (items: MenuSpec) => void;
}

/** Held messages waiting on `session`'s running turn, with Send now, Edit and Remove controls,
 *  and recovery when a removal fails after the message left the queue. */
export function QueuedMessagesList({ session: s, queue, now, answeredBelow = false, away = null, onMenu }: QueuedMessagesListProps) {
  const { sends, queued, aside, unheld, steer, unqueue, edit, clearUnheld } = queue;
  // Hosted ACP sessions hold their queue in Codealong until the current turn ends
  // (never between steps, and without Claude Code's terminal give-all-back quirk).
  const queueHarness = s.hosted ? null : s.harness;
  const removing = queue.removing || !!away;
  const says = (does: string) => (away ? awayActs(away) : does);
  return (
    <>
      {queued.map((m) => {
        const words = heldWords(sends, m);
        const noEdit = uneditable(words, aside);
        const sendNow = s.steerable && <Button variant="ghost" size="sm" icon="bolt" className="ca-thread-sendnow" title={says(sendsHeldNow(queueHarness, answeredBelow && !aside && isUserQueued(m)))} aria-label="Send now" disabled={removing} onClick={() => steer(m)} />;
        const remove = <Button variant="ghost" size="sm" icon="trash" className="ca-thread-unqueue" title={says(removesHeld(queueHarness))} aria-label="Remove" disabled={removing} onClick={() => unqueue(m)} />;
        const why = unheld?.id === m.id && (
          <div className="ca-thread-askrow" role="alert">
            <span>{unheld.why}</span>
          </div>
        );
        // Codealong's own, or another session's, shows as it will once it goes in
        // (MessageCard.tsx), saying it's queued where it would say when; it offers Send now
        // and Remove, but no Edit: what it says isn't yours to rewrite.
        const held = heldItem(m);
        if (held)
          return (
            <Fragment key={queuedKey(m)}>
              <SentCard
                item={held}
                at={m.at}
                now={now}
                sessionKey={s.key}
                onMenu={onMenu}
                side={
                  <>
                    <span className="ca-meta" title={queuedState(queueHarness)}>
                      {queuedWord(m.at, now)}
                    </span>
                    {(s.steerable || s.hosted) && (
                      <span className="ca-thread-heldacts">
                        {sendNow}
                        {remove}
                      </span>
                    )}
                  </>
                }
              />
              {why}
            </Fragment>
          );
        return (
          <NotYetSaid
            key={queuedKey(m)}
            prompt={queuedKey(m)}
            body={<YourText text={m.text} />}
            state={queuedState(queueHarness, m.at, now)}
            // While the turn would take it sooner (`steerable`), each held message offers
            // Send now, Edit and Remove; hosted ACP sessions hold the queue in Codealong
            // so they offer Edit and Remove even when their adapter can't steer mid-turn,
            // and use hosted copy rather than terminal Claude's multi-message caveats.
            action={
              (s.steerable || s.hosted) && (
                <span className="ca-thread-heldacts">
                  {sendNow}
                  {answeredBelow && <Button variant="ghost" size="sm" icon="pencil" className="ca-thread-editheld" title={says(noEdit ?? editsHeld(queueHarness))} aria-label="Edit" disabled={removing || noEdit != null} onClick={() => words != null && edit(m, words)} />}
                  {remove}
                </span>
              )
            }
          >
            {why}
          </NotYetSaid>
        );
      })}
      {/* Why a removal or Send now didn't go through cleanly, where the message is no longer held
          to say it under (e.g. an uncertain post-write steer timeout that didn't requeue); the
          words of one you were editing are still yours to write again. */}
      {unheld && !queued.some((m) => m.id === unheld.id) && (
        <div className="ca-thread-askrow" role="alert">
          <span>{unheld.why}</span>
          {unheld.words != null && !aside && (
            <Button
              size="sm"
              icon="pencil"
              onClick={() => {
                addToDraft(s.key, unheld.words ?? '');
                clearUnheld();
              }}
            >
              Put in the box
            </Button>
          )}
          <Button variant="ghost" size="sm" icon="x" title="Stop showing this" aria-label="Stop showing this" onClick={clearUnheld} />
        </div>
      )}
    </>
  );
}
