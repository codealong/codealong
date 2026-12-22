// What teammates' agents asked you about a PR (`PrItem.teamAsks`), over the box you answer it in,
// wherever a window shows the PR with its box (PrBox.tsx): each with who asks, since when, and
// its words, which are an agent's and drawn as plain text. Answering is a comment or a review on
// the PR, in the box or on GitHub, which takes them all away; Done puts one away without a word,
// and nobody is told.

import { useEffect, useRef, useState } from 'react';
import { teamAsksDone } from '../api';
import { absolute, ago } from '../format';
import { askerOf } from '../prStatus';
import { errorText } from '../report';
import type { PrItem } from '../types';
import { prIsOpen } from './PrsView';
import { Button, Icon } from './primitives';

export function TeamAsks({ pr, now, onAnswer, onDone }: { pr: PrItem; now: number; onAnswer: () => void; onDone?: () => void }) {
  // The ones put away here, gone at once; one the engine couldn't put away is back, with why.
  const [away, setAway] = useState<string[]>([]);
  const [error, setError] = useState('');
  const up = useRef(true);
  useEffect(() => {
    up.current = true;
    return () => void (up.current = false);
  }, []);
  const asks = prIsOpen(pr) ? (pr.teamAsks ?? []).filter((a) => !away.includes(a.id)) : [];
  if (asks.length === 0) return null;
  const done = (id: string) => {
    setError('');
    setAway((a) => [...a, id]);
    teamAsksDone([id]).then(
      () => asks.length === 1 && onDone?.(),
      (e: unknown) => {
        if (!up.current) return;
        setAway((a) => a.filter((x) => x !== id));
        setError(errorText(e));
      },
    );
  };
  return (
    <div className="ca-teamasks">
      {asks.map((a) => (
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
          <div className="ca-teamask-foot">
            <Button size="sm" title="Put it away without answering. Nobody is told." onClick={() => done(a.id)}>
              Done
            </Button>
            <Button size="sm" title="Write your answer in the box below. Comment posts it on the PR." onClick={onAnswer}>
              Answer
            </Button>
          </div>
        </div>
      ))}
      {error && (
        <p className="ca-teamask-error" role="alert">
          {error}
        </p>
      )}
    </div>
  );
}
