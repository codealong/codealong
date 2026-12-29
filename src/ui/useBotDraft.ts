// A new bot worked out from what you wrote in New bot's box (BotNew.tsx *Fill in the rest*; the
// engine's bots/draft.rs): asked for by a press, since an account writes it on your usage. What comes
// back fills the page in, and may ask a question or two, which you can leave: it's written as if
// you'd picked the likeliest answers, and with yours it's worked out again from your words, which
// are kept to go back to. An answer to words you've changed since is dropped.

import { useRef, useState } from 'react';
import { draftBot } from '../api';
import { useLatest } from '../latest';
import { errorText } from '../report';
import type { BotDraft, BotDraftAnswer, BotDraftAsk } from '../types';

type Stage =
  | { at: 'idle'; error: string | null }
  | { at: 'working'; since: number; words: string }
  /** Filled in: from which words, as which instructions, and what it asks. */
  | { at: 'done'; words: string; wrote: string; questions: BotDraft['questions'] };

interface DraftFrom {
  /** The box as it is, and what the bot was given of yours that decides who may read it. */
  prompt: string;
  on: Pick<BotDraftAsk, 'account' | 'folder'>;
  /** Fills the page in; `again` over what an earlier one filled in, with your answers. */
  onDraft: (draft: BotDraft, again: boolean) => void;
  /** Puts the page back as it was before it was filled in. */
  onBack: () => void;
}

export function useBotDraft({ prompt, on, onDraft, onBack }: DraftFrom) {
  const [stage, setStage] = useState<Stage>({ at: 'idle', error: null });
  const asked = useRef(0);
  const now = useLatest({ prompt, onDraft });
  const ask = (words: string, answers: BotDraftAnswer[]) => {
    const mine = ++asked.current;
    const from = prompt;
    const again = answers.length > 0;
    setStage({ at: 'working', since: Date.now(), words });
    // Stopped, asked again, or the box changed under it: what comes is for words that are gone.
    const stands = () => mine === asked.current && now.current.prompt === from;
    const over = () => mine === asked.current && setStage({ at: 'idle', error: null });
    draftBot({ words, answers, ...on }).then(
      (draft) => {
        if (!stands()) return over();
        setStage({ at: 'done', words, wrote: draft.instructions.trim(), questions: draft.questions });
        now.current.onDraft(draft, again);
      },
      (e: unknown) => (stands() ? setStage({ at: 'idle', error: errorText(e) }) : over()),
    );
  };
  // Changed by you since, it's yours: there's nothing of it to answer for, or to go back from.
  const done = stage.at === 'done' && stage.wrote === prompt.trim() ? stage : null;
  return {
    since: stage.at === 'working' ? stage.since : null,
    error: stage.at === 'idle' ? stage.error : null,
    /** What's in the box is what it wrote. */
    done: !!done,
    questions: done?.questions ?? [],
    run: () => ask(prompt.trim(), []),
    answer: (answers: BotDraftAnswer[]) => done && ask(done.words, answers),
    skip: () => done && setStage({ ...done, questions: [] }),
    stop: () => {
      asked.current++;
      setStage({ at: 'idle', error: null });
    },
    back: () => {
      setStage({ at: 'idle', error: null });
      onBack();
    },
  };
}
