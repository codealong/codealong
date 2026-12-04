// Messages held in Codealong's outbox (`Pending.held`) while a session waits on you to answer a
// prompt: shown on the pending card so you know they're waiting, can discard one without sending
// it, or (on an open question) use one as the answer and clear it from the outbox in one step.

import { useState, type Dispatch, type SetStateAction } from 'react';
import { answerHeldAhead } from '../ahead';
import { sessionDiscardHeld } from '../api';
import { shortOf } from '../devices';
import { answersDraft, writeDraft } from '../drafts';
import { agoPhrase } from '../format';
import { errorText } from '../report';
import type { HeldMessage, Pending, Session } from '../types';
import { ImagesFrom } from './DescriptionEditor';
import { Markdown } from './Markdown';
import { Button, Icon } from './primitives';
import { SessionLink } from './SessionLink';

export interface HeldStateOptions {
  session: Session;
  pending: Pending | null | undefined;
  setPending: Dispatch<SetStateAction<Pending | null | undefined>>;
  busy: boolean;
  setBusy: (on: boolean) => void;
  setNote: (note: { text: string; error: boolean } | null) => void;
  onUnanswered: (why: string | null) => void;
  onAnswered?: (said: string) => void;
}

/** Manages the held outbox messages shown on a pending card: optimistic discard, using one as the
 *  answer to an open question, and resetting local discard state whenever a fresh `Pending` loads. */
export function useHeldMessages({ session, pending, setPending, busy, setBusy, setNote, onUnanswered, onAnswered }: HeldStateOptions) {
  const [discarded, setDiscarded] = useState<string[]>([]);
  const list = (pending?.held ?? []).filter((m) => !discarded.includes(m.id));
  const reset = () => setDiscarded([]);

  const discard = (heldId: string) => {
    if (busy) return;
    setDiscarded((prev) => (prev.includes(heldId) ? prev : [...prev, heldId]));
    sessionDiscardHeld(session.key, heldId)
      .then(() => {
        setPending((cur) => (cur ? { ...cur, held: (cur.held ?? []).filter((m) => m.id !== heldId) } : cur));
      })
      .catch((e: unknown) => {
        setDiscarded((prev) => prev.filter((id) => id !== heldId));
        setNote({ text: errorText(e), error: true });
      });
  };

  const useAsAnswer = (heldId: string) => {
    if (!pending || busy) return;
    setBusy(true);
    setNote(null);
    onUnanswered(null);
    void answerHeldAhead(session, pending.id, heldId)
      .then((said) => {
        writeDraft(answersDraft(session.key), '');
        setNote({ text: said, error: false });
        setPending(null);
        onAnswered?.(said);
      })
      .catch((e: unknown) => {
        const why = errorText(e);
        setNote({ text: why, error: true });
        onUnanswered(why);
      })
      .finally(() => setBusy(false));
  };

  return { list, reset, discard, useAsAnswer };
}

export interface HeldMessagesProps {
  session: Session;
  held: HeldMessage[];
  busy: boolean;
  /** When set, offers "Use as answer" to resolve an open question with this message. */
  onUseAsAnswer?: (heldId: string) => void;
  /** Discards a held message from the outbox without sending it. */
  onDiscard: (heldId: string) => void;
}

export function HeldMessages({ session, held, busy, onUseAsAnswer, onDiscard }: HeldMessagesProps) {
  if (held.length === 0) return null;
  const now = Date.now();
  const device = shortOf(session.key);
  return (
    <div className="ca-held" aria-label="Held messages">
      {held.map((m) => (
        <div key={m.id} className="ca-held-item">
          <div className="ca-held-head">
            <Icon name="message-circle" size={13} />
            <span className="ca-held-from">
              Held from{' '}
              {m.fromKey ? (
                <ImagesFrom.Provider value={device}>
                  <SessionLink name={m.fromKey} unknown={m.from}>
                    {m.from}
                  </SessionLink>
                </ImagesFrom.Provider>
              ) : (
                <span className="ca-held-who">{m.from}</span>
              )}
            </span>
            {m.at > 0 && <span className="ca-held-at">{agoPhrase(m.at, now)}</span>}
            <span className="ca-held-actions">
              {onUseAsAnswer && (
                <Button size="sm" icon="send" disabled={busy} title="Answer the question with this message and clear it from the queue" onClick={() => onUseAsAnswer(m.id)}>
                  Use as answer
                </Button>
              )}
              <Button variant="ghost" size="sm" icon="x" className="ca-held-discard" aria-label="Discard held message" title="Discard this held message without sending it" disabled={busy} onClick={() => onDiscard(m.id)} />
            </span>
          </div>
          <div className="ca-held-body">
            <ImagesFrom.Provider value={device}>
              <Markdown text={m.text} className="ca-held-text" />
            </ImagesFrom.Provider>
          </div>
        </div>
      ))}
    </div>
  );
}
