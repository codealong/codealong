// A bot's question to you (`codealong bot ask`, bots/voice.rs `OpenAsk`): its words, the choices it
// offers as buttons, and a box for an answer of your own, which goes to the bot as yours with the
// question ahead of it (`botOp` answer). Shown where it was asked in the bot's conversation
// (BotConversation.tsx), saying what you answered once you have, and over the box of its session's
// card (the notch, the waiting window, the peek) while it's open (`BotAskOver`). Asking doesn't stop
// the bot: it goes on with its other work meanwhile.

import { useState } from 'react';
import { botOp } from '../api';
import { errorText } from '../report';
import type { BotAsk as Asked, BotItem, Session } from '../types';
import { Markdown } from './Markdown';
import { Button, cx, Icon } from './primitives';

export interface BotAskProps {
  bot: Pick<BotItem, 'id' | 'name'>;
  ask: Asked;
  /** What you answered, once you have: none while it's open. */
  answered?: string | null;
  /** It asked again before you answered: this one takes no answer. */
  superseded?: boolean;
}

export function BotAsk({ bot, ask, answered, superseded = false }: BotAskProps) {
  const [own, setOwn] = useState('');
  const [busy, setBusy] = useState(false);
  const [sent, setSent] = useState<string | null>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const done = answered ?? sent;
  const closed = done != null || superseded;
  const answer = (text: string) => {
    const t = text.trim();
    if (!t || busy) return;
    setBusy(true);
    setFailed(null);
    botOp({ op: 'answer', id: bot.id, at: ask.at, text: t }).then(
      () => {
        setBusy(false);
        setSent(t);
      },
      (e: unknown) => {
        setBusy(false);
        setFailed(errorText(e));
      },
    );
  };
  return (
    <div className={cx('ca-botask', closed && 'is-answered')} role="group" aria-label={`${bot.name} asks you`}>
      <div className="ca-botask-head">
        <Icon name="help" size={13} />
        <span>{bot.name} asks you</span>
      </div>
      <Markdown text={ask.question} className="ca-thread-agent ca-botask-question" />
      {done != null ? (
        <p className="ca-botask-done">
          You answered: <b>{done}</b>
        </p>
      ) : superseded ? (
        <p className="ca-botask-done">It asked again since: the newer question takes your answer.</p>
      ) : (
        <>
          {ask.choices.length > 0 && (
            <div className="ca-botask-choices">
              {ask.choices.map((c) => (
                <Button key={c} size="sm" disabled={busy} onClick={() => answer(c)}>
                  {c}
                </Button>
              ))}
            </div>
          )}
          <form
            className="ca-botask-own"
            onSubmit={(e) => {
              e.preventDefault();
              answer(own);
            }}
          >
            <input type="text" value={own} placeholder={ask.choices.length > 0 ? 'Or write an answer of your own' : 'Write your answer'} aria-label="Your answer" onChange={(e) => setOwn(e.target.value)} />
            <Button size="sm" variant="primary" type="submit" disabled={busy || !own.trim()}>
              Answer
            </Button>
          </form>
          {failed && (
            <p className="ca-botask-failed" role="alert">
              {failed}
            </p>
          )}
          <p className="ca-botask-note">It goes on with its other work until you answer; your answer goes to it as a message from you.</p>
        </>
      )}
    </div>
  );
}

/** Over the box of a bot's session's card while the bot has a question open for you: none for any
 *  other session, nor a session the bot had before. */
export function BotAskOver({ bot, session }: { bot: BotItem | undefined; session: Session }) {
  if (!bot?.ask || !session.bot?.current) return null;
  return <BotAsk key={bot.ask.at} bot={bot} ask={bot.ask} />;
}
