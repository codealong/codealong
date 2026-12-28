// Messages held in Codealong's outbox (`Pending.held`) while a session waits on you to answer a
// prompt: shown on the pending card so you know they're waiting, can discard one without sending
// it, or (on an open question) use one as the answer and clear it from the outbox in one step.

import { useState, type Dispatch, type SetStateAction } from 'react';
import { sessionDiscardHeld } from '../api';
import { shortOf } from '../devices';
import { agoPhrase } from '../format';
import { errorText } from '../report';
import type { HeldMessage, Pending, Session } from '../types';
import { ImagesFrom } from './DescriptionEditor';
import { Markdown } from './Markdown';
import { Button, Icon } from './primitives';
import { RunContext } from './RunButton';
import { SessionLink } from './SessionLink';

/** Manages the held outbox messages shown on a pending card: optimistic discard and resetting
 *  local discard state whenever a fresh `Pending` loads. */
export function useHeldMessages(sessionKey: string, pending: Pending | null | undefined, setPending: Dispatch<SetStateAction<Pending | null | undefined>>, busy: boolean, onError: (why: string) => void) {
  const [discarded, setDiscarded] = useState<string[]>([]);
  const list = (pending?.held ?? []).filter((m) => !discarded.includes(m.id));
  const reset = () => setDiscarded([]);

  const discard = (heldId: string) => {
    if (busy) return;
    setDiscarded((prev) => (prev.includes(heldId) ? prev : [...prev, heldId]));
    sessionDiscardHeld(sessionKey, heldId)
      .then(() => {
        setPending((cur) => (cur ? { ...cur, held: (cur.held ?? []).filter((m) => m.id !== heldId) } : cur));
      })
      .catch((e: unknown) => {
        setDiscarded((prev) => prev.filter((id) => id !== heldId));
        onError(errorText(e));
      });
  };

  return { list, reset, discard };
}

export interface HeldMessagesProps {
  session: Session;
  held: HeldMessage[];
  busy: boolean;
  /** When set, offers "Use as answer" to resolve an open question with this message. */
  onUseAsAnswer?: (heldId: string, e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => void;
  useAsAnswerTitle?: string;
  /** Discards a held message from the outbox without sending it. */
  onDiscard: (heldId: string) => void;
}

export function HeldMessages({ session, held, busy, onUseAsAnswer, useAsAnswerTitle, onDiscard }: HeldMessagesProps) {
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
                <Button size="sm" icon="send" disabled={busy} title={useAsAnswerTitle ?? 'Answer the question with this message and clear it from the queue'} onClick={(e) => onUseAsAnswer(m.id, e)}>
                  Use as answer
                </Button>
              )}
              <Button variant="ghost" size="sm" icon="x" className="ca-held-discard" aria-label="Discard held message" title="Discard this held message without sending it" disabled={busy} onClick={() => onDiscard(m.id)} />
            </span>
          </div>
          <div className="ca-held-body">
            {/* Messages held before delivery aren't in this session yet, so shell blocks keep Copy alone. */}
            <RunContext.Provider value={null}>
              <ImagesFrom.Provider value={device}>
                <Markdown text={m.text} className="ca-held-text" />
              </ImagesFrom.Provider>
            </RunContext.Provider>
          </div>
        </div>
      ))}
    </div>
  );
}
