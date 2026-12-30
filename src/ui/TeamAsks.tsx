// What teammates' agents asked you about a PR (`PrItem.teamAsks`), over the box you answer it in,
// wherever a window shows the PR with its box (PrBox.tsx): each with who asks, since when, and
// its words, which are an agent's and drawn as plain text. Answering is a comment or a review on
// the PR, in the box or on GitHub, which takes them all away; Done puts one away without a word,
// and nobody is told.
//
// A card of several with answers to pick (`TeamAsk.card`) isn't here: it shows as what the PR asks
// you (PrAsked.tsx).
//
// Where a bot of yours drafts your replies (`TeamAsk.draft`), its draft shows under the question,
// as it would be posted, with its note to you apart. Post reply posts just those words as your
// comment and answers that question alone; Edit puts them in the box, for you to change and post
// from there. Comment's key posts it too, with nothing written in the box (`PrBox.reply`).

import { useEffect, useRef, useState } from 'react';
import { teamAskReply, teamAsksDone } from '../api';
import { absolute, ago } from '../format';
import { askerOf, openAsks, wordedAsks } from '../prStatus';
import { errorText, type Report } from '../report';
import type { PrItem, TeamAsk } from '../types';
import { prIsOpen } from './PrsView';
import { Button, Icon } from './primitives';

/** A PR's questions and what's done with them, for its box and the window's keys. */
export interface PrAsks {
  asks: TeamAsk[];
  /** The one whose reply is on its way to GitHub. */
  posting: string | null;
  /** Why one couldn't be put away or replied to. */
  error: string;
  done: (id: string) => void;
  /** Posts its draft, as shown, as your comment on the PR. */
  post: (ask: TeamAsk) => void;
}

/** How the last question left the PR: put away, or answered. */
export type AsksLeft = (how: 'done' | 'commented on') => void;

export function usePrAsks(pr: PrItem, report: Report, onLeft?: AsksLeft): PrAsks {
  // The ones put away or answered here, gone at once; one that couldn't be is back, with why.
  const [away, setAway] = useState<string[]>([]);
  const [posting, setPosting] = useState<string | null>(null);
  const [error, setError] = useState('');
  const up = useRef(true);
  useEffect(() => {
    up.current = true;
    return () => void (up.current = false);
  }, []);
  useEffect(() => setError(''), [pr.key]);
  const asks = prIsOpen(pr) ? wordedAsks(pr).filter((a) => !away.includes(a.id)) : [];
  // A card on the PR still waits on you, though it shows elsewhere (PrAsked.tsx).
  const last = openAsks(pr).filter((a) => !away.includes(a.id)).length === 1;
  const failed = (why: string) => (up.current ? setError(why) : report.error(why));
  const done = (id: string) => {
    setError('');
    setAway((a) => [...a, id]);
    teamAsksDone([id]).then(
      () => last && onLeft?.('done'),
      (e: unknown) => {
        setAway((a) => a.filter((x) => x !== id));
        failed(errorText(e));
      },
    );
  };
  const post = (ask: TeamAsk) => {
    const text = ask.draft?.text;
    if (!text || posting) return;
    setError('');
    setPosting(ask.id);
    teamAskReply(ask.id, pr.key, text)
      .then(
        () => {
          setAway((a) => [...a, ask.id]);
          report.info(`Replied to ${askerOf(ask)} on #${pr.number}.`);
          if (last && up.current) onLeft?.('commented on');
        },
        (e: unknown) => failed(errorText(e)),
      )
      .finally(() => setPosting(null));
  };
  return { asks, posting, error, done, post };
}

/** What a bot of yours makes of a question: its reply as it would be posted, its note to you, or
 *  that it's still on it or didn't get to one. */
function Draft({ ask }: { ask: TeamAsk }) {
  const d = ask.draft;
  if (!d) return null;
  if (!d.text) {
    const says = d.holds ? 'is drafting a reply…' : d.note ? `has no reply for you: ${d.note}` : 'hasn’t drafted a reply yet';
    const title = d.holds ? 'It comes to you with the draft, or without one ten minutes after it was asked. You can answer meanwhile.' : undefined;
    return (
      <p className="ca-teamask-drafting" title={title}>
        <Icon name="robot" size={13} />
        <span>
          {d.name} {says}
        </span>
      </p>
    );
  }
  return (
    <div className="ca-teamask-draft">
      <div className="ca-teamask-by" title={`Written by your bot. Nobody has it but you until you post it.`}>
        <Icon name="robot" size={13} />
        <span>{d.name}’s draft reply</span>
      </div>
      <p className="ca-teamask-text">{d.text}</p>
      {d.note && (
        <p className="ca-teamask-note" title="Its note to you, which isn’t posted">
          Only for you: {d.note}
        </p>
      )}
    </div>
  );
}

interface TeamAsksProps {
  pr: PrItem;
  asks: PrAsks;
  now: number;
  /** The draft Comment's key posts now, whose Post reply is the main button. */
  main: TeamAsk | null;
  onAnswer: () => void;
  /** Puts a draft in the box, to change before it's posted. */
  onEdit: (text: string) => void;
}

export function TeamAsks({ pr, asks: { asks, posting, error, done, post }, now, main, onAnswer, onEdit }: TeamAsksProps) {
  if (asks.length === 0) return null;
  return (
    <div className="ca-teamasks">
      {asks.map((a) => {
        const text = a.draft?.text;
        const busy = posting === a.id;
        return (
          <div key={a.id} className="ca-teamask" role="note" aria-label={`${askerOf(a)} asks`}>
            <div className="ca-teamask-head">
              <Icon name="help" size={14} />
              <span className="ca-teamask-who" title={`Asked by an agent on the ${a.project} team, not by ${a.from} in person`}>
                {askerOf(a)} asks
              </span>
              <span className="ca-teamask-when" title={absolute(a.at)}>
                {ago(a.at, now)}
              </span>
            </div>
            <p className="ca-teamask-text">{a.text}</p>
            <Draft ask={a} />
            <div className="ca-teamask-foot">
              <Button size="sm" disabled={busy} title="Put it away without answering. Nobody is told." onClick={() => done(a.id)}>
                Done
              </Button>
              {text ? (
                <>
                  <Button size="sm" disabled={busy} title="Put the draft in the box below, to change it. Comment posts it from there." onClick={() => onEdit(text)}>
                    Edit
                  </Button>
                  <Button size="sm" variant={main?.id === a.id ? 'primary' : 'secondary'} disabled={!!posting} title={`Post the draft on #${pr.number}, as it’s written here, as your comment`} onClick={() => post(a)}>
                    {busy ? 'Posting…' : 'Post reply'}
                  </Button>
                </>
              ) : (
                <Button size="sm" title="Write your answer in the box below. Comment posts it on the PR." onClick={onAnswer}>
                  Answer
                </Button>
              )}
            </div>
          </div>
        );
      })}
      {error && (
        <p className="ca-teamask-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
