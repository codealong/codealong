// A new bot worked out from what you wrote in New bot's box (BotNew.tsx *Fill in the rest*; the
// engine's bots/draft.rs): asked for by a press, since an account writes it on your usage. What comes
// back fills the page in, and may ask a question or two, which you can leave: it's written as if
// you'd picked the likeliest answers, and with yours it's worked out again from your words, which
// are kept to go back to, also where that is stopped or can't be done. An answer to words you've
// changed since is dropped.

import { useRef, useState } from 'react';
import { draftBot } from '../api';
import { useLatest } from '../latest';
import { errorText } from '../report';
import type { BotDraft, BotDraftAnswer, BotDraftAsk } from '../types';

type Idle = { at: 'idle'; error: string | null };
/** Filled in: from which words, as which instructions, what it asks, and why your answers couldn't
 *  be gone by. */
type Done = { at: 'done'; words: string; wrote: string; questions: BotDraft['questions']; error: string | null };
/** `box` is what's in it as it's asked, and `from` what it goes back to when nothing comes of it: with
 *  your answers, what they answer. */
type Stage = Idle | Done | { at: 'working'; since: number; box: string; from: Idle | Done };

const IDLE: Idle = { at: 'idle', error: null };

interface DraftFrom {
  /** The box as it is, and what the bot was given of yours that decides who may read it. */
  prompt: string;
  on: Pick<BotDraftAsk, 'account' | 'folder' | 'lent'>;
  /** Fills the page in; `again` over what an earlier one filled in, with your answers. */
  onDraft: (draft: BotDraft, again: boolean) => void;
  /** Puts the page back as it was before it was filled in. */
  onBack: () => void;
}

export function useBotDraft({ prompt, on, onDraft, onBack }: DraftFrom) {
  const [stage, setStage] = useState<Stage>(IDLE);
  const asked = useRef(0);
  const now = useLatest({ prompt, onDraft });
  const ask = (words: string, answers: BotDraftAnswer[], from: Idle | Done) => {
    const mine = ++asked.current;
    const box = prompt;
    setStage({ at: 'working', since: Date.now(), box, from });
    // Stopped, asked again, or the box changed under it: what comes is for words that are gone.
    const stands = () => mine === asked.current && now.current.prompt === box;
    const over = () => mine === asked.current && setStage(from);
    draftBot({ words, answers, ...on }).then(
      (draft) => {
        if (!stands()) return over();
        setStage({ at: 'done', words, wrote: draft.instructions.trim(), questions: draft.questions, error: null });
        now.current.onDraft(draft, from.at === 'done');
      },
      (e: unknown) => (stands() ? setStage({ ...from, error: errorText(e) }) : over()),
    );
  };
  // Changed by you since, it's yours: there's nothing of it to answer for, or to go back from.
  const filled = stage.at === 'working' ? stage.from : stage;
  const done = filled.at === 'done' && filled.wrote === prompt.trim() ? filled : null;
  return {
    // Not over words changed since, whose rest can be worked out at once.
    since: stage.at === 'working' && stage.box === prompt ? stage.since : null,
    error: stage.at === 'idle' ? stage.error : stage.at === 'done' && done ? done.error : null,
    /** What's in the box is what it wrote, which it stays while your answers are gone by. */
    done: !!done,
    questions: done?.questions ?? [],
    run: () => ask(prompt.trim(), [], IDLE),
    answer: (answers: BotDraftAnswer[]) => done && ask(done.words, answers, { ...done, error: null }),
    skip: () => done && setStage({ ...done, questions: [], error: null }),
    stop: () => {
      asked.current++;
      setStage(stage.at === 'working' ? stage.from : stage);
    },
    back: () => {
      asked.current++;
      setStage(IDLE);
      onBack();
    },
  };
}
