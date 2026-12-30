// What a PR asks you (`PrItem.asked`, prAsked.ts), over the box you review it in, wherever a window
// shows the PR with its box (PrBox.tsx). One card at a time:
//
// - a bot's own, where a bot of yours asks you about the PR: the tray its conversation has
//   (BotAsk.tsx), with only its cards about this PR, answered here as there;
// - else a card a teammate's agent sent you about it (`codealong team ask --file`), else the
//   questions its reviewer found, each with answers to pick (`Suggested`): your picks
//   make one reply of yours, shown as it will be posted. Post reply posts it as a comment, Edit
//   puts it in the box to change first, and Dismiss puts the questions away without a word. Once
//   every question has an answer, a verdict given in the box takes the reply with it (`reply`), so
//   one press answers and approves (asked 2026-12-28), and no pick is lost to a click there. A
//   teammate's agent is sent what you picked as well;
// - or a line saying which bot has them to put to you, with the questions a click away.
//
// While a card waits, ⌘⏎ is its key, not Approve's (`first`): a PR approved with what it asked
// still open is a decision nobody made. Approve stays a click away.

import { useEffect, useRef, useState } from 'react';
import { answerPr, settlePrQuestions } from '../api';
import { dueWords } from '../due';
import { readAnswers, readDraft, writeDraft, type AnswersDraft } from '../drafts';
import { count } from '../format';
import { useLatest } from '../latest';
import { REPLY_CHORDS } from '../menus';
import { chordPressed } from '../platform';
import { ASKED, askedDraftKey, askedReply, askingBot } from '../prAsked';
import { openAsks } from '../prStatus';
import { setCardHeight } from '../questionsBox';
import { errorText, type Report } from '../report';
import type { BotItem, PrItem, PrQuestion, Question } from '../types';
import { BotAskOver } from './BotAsk';
import { dialogUp } from './focusTrap';
import { Markdown } from './Markdown';
import { prIsOpen } from './PrsView';
import { Button, cx, Icon } from './primitives';
import { editingText, FoldQuestions, QuestionSteps, stillOffered, useQuestionDraftSync, useQuestionPicks, writeAnswersDraft, type Picking } from './QuestionList';
import { QuestionsCard } from './QuestionsCard';
import type { AsksLeft } from './TeamAsks';

/** Which of its cards a PR's questions are, for how tall you left it (questionsBox.ts). */
const CARD = 'asked';

/** The PRs whose questions you chose to see as they came while a bot has them. */
const seen = new Set<string>();

/** A PR's questions, for its box and the window's keys. */
export interface Asked {
  /** The bot whose cards show, with only those about the PR. */
  bot: BotItem | null;
  /** The questions that show, its reviewer's or a teammate's agent's. */
  questions: PrQuestion[];
  /** The bot that has them to put to you, while they don't. */
  preparing: string | null;
  /** A card waits, and has ⌘⏎. */
  first: boolean;
  /** What your picks say, once every question has one: a verdict's text begins with it. */
  reply: string;
  /** Those picks, by question. */
  answers: Record<string, string>;
  setPicked: (picked: Picked) => void;
  /** The PR no longer waits on you for them, where nothing else has it wait: answered, or not. */
  left?: AsksLeft;
  see: () => void;
  /** Answered or put away here: gone at once, back with why should that fail. */
  settled: (questions: string[]) => void;
  back: (questions: string[]) => void;
}

/** What your picks come to, once every question has one. */
interface Picked {
  reply: string;
  answers: Record<string, string>;
}
const UNPICKED: Picked = { reply: '', answers: {} };

export function usePrAsked(pr: PrItem, bots: readonly BotItem[] | undefined, onLeft?: AsksLeft): Asked {
  const [away, setAway] = useState<string[]>([]);
  const [, setShown] = useState(0);
  const [picked, setPicked] = useState(UNPICKED);
  const asked = prIsOpen(pr) ? pr.asked : undefined;
  const bot = asked ? askingBot(pr, bots) : null;
  // By whose card they are too: one asked anew in the same words is asked.
  const named = (q: string) => `${asked?.from?.id ?? ''}\n${q}`;
  const left = (asked?.questions ?? []).filter((q) => !away.includes(named(q.question.question)));
  const waits = !!asked?.bot?.preparing && !seen.has(pr.key);
  const questions = bot || waits ? [] : left;
  return {
    bot,
    questions,
    preparing: waits && left.length > 0 ? (asked?.bot?.name ?? null) : null,
    first: !!bot || questions.length > 0,
    ...(questions.length > 0 ? picked : UNPICKED),
    setPicked,
    left: asked?.from && openAsks(pr).length === 1 ? onLeft : undefined,
    see: () => {
      seen.add(pr.key);
      setShown((n) => n + 1);
    },
    settled: (gone) => setAway((a) => [...a, ...gone.map(named)]),
    back: (gone) => setAway((a) => a.filter((q) => !gone.map(named).includes(q))),
  };
}

/** Has a verdict on its way answer the questions that show, where it says anything of yours
 *  (`text`): they go at once, are put away once GitHub has it, and are back should it refuse. */
export function answeredBy(pr: PrItem, asked: Asked, text: string): { went: () => void; refused: () => void } | null {
  if (!text || asked.questions.length === 0) return null;
  const words = asked.questions.map((q) => q.question.question);
  const { answers } = asked;
  asked.settled(words);
  return {
    went: () => {
      writeDraft(askedDraftKey(pr.key), '');
      // Not said when it can't: what you said on the PR answers them too, once GitHub is read.
      settlePrQuestions(pr.key, words, answers).catch(() => {});
    },
    refused: () => asked.back(words),
  };
}

interface SuggestedProps {
  pr: PrItem;
  asked: Asked;
  report: Report;
  now: number;
  /** ⌘⏎ from anywhere in the window goes on to the next question, then posts. */
  keys: boolean;
  /** Words of yours are in the box, which Comment posts: the reply steps back beside them. */
  writing: boolean;
  /** Puts the reply in the box, to change before it's posted. */
  onEdit: (text: string) => void;
}

/** What you'd picked for a PR's questions before, by their words, on the first with no answer yet:
 *  a later review can ask others in between. */
function begun(asks: Question[], kept: AnswersDraft | null): Picking {
  const picks = kept ? stillOffered(asks, kept.picks) : {};
  const own = kept?.own ?? {};
  const open = asks.findIndex((q) => !picks[q.question]?.length && !own[q.question]?.trim());
  return { picks, own, at: open >= 0 ? open : (kept?.at ?? 0) };
}

/** ⌘⏎ from anywhere in the window does what the card's main button does, while `on`. */
function useSendKey(on: boolean, act: () => void) {
  const now = useLatest(act);
  useEffect(() => {
    if (!on) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !chordPressed(REPLY_CHORDS.send, e) || dialogUp() || editingText(e.target)) return;
      e.preventDefault();
      now.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [on, now]);
}

/** Who asks, over the questions: with whose answers a reviewer's come, or the day a teammate's agent
 *  needs them by. */
function AskedBy({ pr, title, now, onFold }: { pr: PrItem; title: string; now: number; onFold: (folded: boolean) => void }) {
  const from = pr.asked?.from;
  const agent = from ? null : pr.asked?.agent;
  const due = from?.by ? dueWords(from.by, now) : null;
  return (
    <div className="ca-botask-headrow">
      <Icon name="help" size={14} />
      <span className="ca-botask-title">{title}</span>
      {agent && (
        <span className="ca-botask-age ca-prasked-by" title={`${agent} reviewed the PR for you and suggests these answers. Nobody sees them but you.`}>
          · Answers by {agent}
        </span>
      )}
      {due && (
        <span className={cx('ca-prasked-due', `is-${due.tone}`)} title={`Answers are needed by ${due.long}`}>
          {due.text}
        </span>
      )}
      <FoldQuestions folded={false} onFold={onFold} />
    </div>
  );
}

/** A PR's questions, its reviewer's or a teammate's agent's, with answers to pick from, and the
 *  reply they make. */
function Suggested({ pr, asked, report, now, keys, writing, onEdit }: SuggestedProps) {
  const { questions } = asked;
  const draft = askedDraftKey(pr.key);
  const asks = questions.map((q) => q.question);
  const [kept] = useState(() => readAnswers(readDraft(draft), ASKED));
  const p = useQuestionPicks(
    asks,
    () => begun(asks, kept),
    undefined,
    (next) => writeAnswersDraft(draft, ASKED, next),
  );
  useQuestionDraftSync(draft, ASKED, asks, p);
  const [folded, setFolded] = useState(false);
  const [busy, setBusy] = useState(false);
  const [failed, setFailed] = useState<string | null>(null);
  // The PR goes from a card's window as soon as it's approved: what fails after is the window's to say.
  const up = useRef(true);
  useEffect(() => {
    up.current = true;
    return () => void (up.current = false);
  }, []);

  const ready = p.answered.every(Boolean);
  const reply = askedReply(questions, p.answers);
  const words = asks.map((q) => q.question);
  const said = ready ? reply : '';
  const { setPicked } = asked;
  const answers = JSON.stringify(p.answers);
  useEffect(() => {
    if (said) setPicked({ reply: said, answers: JSON.parse(answers) as Record<string, string> });
    return () => setPicked(UNPICKED);
  }, [said, answers, setPicked]);
  const n = count(questions.length, 'question');

  const settle = (doing: Promise<void>, done?: string) => {
    if (busy) return;
    setBusy(true);
    setFailed(null);
    doing.then(
      () => {
        writeDraft(draft, '');
        setCardHeight(pr.key, CARD, null);
        asked.settled(words);
        if (done) report.info(done);
        if (up.current) asked.left?.(done ? 'commented on' : 'done');
      },
      (e: unknown) => {
        const why = errorText(e);
        if (!up.current) return report.error(why);
        setBusy(false);
        setFailed(why);
      },
    );
  };
  const post = () => {
    if (ready && !busy) settle(answerPr(pr.key, p.answers as Record<string, string>, reply), `Answered ${n} on #${pr.number}.`);
  };
  const act = () => {
    if (folded) setFolded(false);
    else if (p.next !== null) p.go(p.next);
    else post();
  };
  useSendKey(keys, act);

  const from = pr.asked?.from;
  const title = `${from ? from.name : `#${pr.number}`} asks you ${n}`;
  const unchecked = questions[p.at]?.unchecked;
  const kbd = keys ? ['⌘', '⏎'] : undefined;
  return (
    <QuestionsCard owner={pr.key} card={CARD} folded={folded} className="ca-botask-tray ca-prasked" role="group" aria-label={title}>
      {folded ? (
        <div className="ca-approval-head">
          <Icon name="help" size={14} className="ca-botask-folded-mark" />
          <button type="button" className="ca-approval-folded" title="Show the questions" onClick={() => setFolded(false)}>
            <span className="ca-botask-folded-ask">{title}</span>
          </button>
          <FoldQuestions folded onFold={setFolded} />
        </div>
      ) : (
        <>
          <AskedBy pr={pr} title={title} now={now} onFold={setFolded} />
          {from?.text && <Markdown text={from.text} className="ca-botask-context" />}
          <QuestionSteps questions={asks} picks={p} busy={busy} lead={unchecked ? <p className="ca-prasked-unchecked">Not checked: {unchecked}</p> : undefined} onAnswer={act} />
          {ready && reply && (
            <div className="ca-prasked-reply">
              <span className="ca-prasked-reply-head">Your reply on #{pr.number}</span>
              <Markdown text={reply} />
            </div>
          )}
          <div className="ca-composer-foot">
            <span className={failed ? 'ca-composer-note is-error' : 'ca-composer-note'}>{failed ?? (busy ? 'Posting…' : ready ? '' : 'Your picks make one reply')}</span>
            <Button size="sm" disabled={busy} title="Put the questions away. Nobody is told." onClick={() => settle(settlePrQuestions(pr.key, words))}>
              Dismiss
            </Button>
            {ready && (
              <Button
                size="sm"
                disabled={busy}
                title="Put it in the box below, to change before you post it"
                onClick={() => {
                  // In the box it's yours to change, and the picks it was made of are spent.
                  writeDraft(draft, '');
                  p.apply({ picks: {}, own: {}, at: 0 });
                  setFolded(true);
                  onEdit(reply);
                }}
              >
                Edit
              </Button>
            )}
            {p.next !== null ? (
              <Button variant="primary" size="sm" kbd={kbd} disabled={busy} onClick={() => p.next !== null && p.go(p.next)}>
                Next
              </Button>
            ) : (
              <Button variant={writing ? 'secondary' : 'primary'} size="sm" kbd={kbd} disabled={busy || !ready} title={ready ? `Post it on #${pr.number} as your comment${from ? `, and send ${from.name} what you picked` : ''}` : 'Answer every question first'} onClick={post}>
                Post reply
              </Button>
            )}
          </div>
        </>
      )}
    </QuestionsCard>
  );
}

/** What a PR asks you, over its box: a bot's cards about it, a teammate's agent's or its reviewer's
 *  questions, or which bot has them. */
export function PrAsked({ compact, ...rest }: SuggestedProps & { compact: boolean }) {
  const { pr, asked, keys, now } = rest;
  const from = pr.asked?.from;
  if (asked.bot) return <BotAskOver bot={asked.bot} now={now} compact={compact} keys={keys} />;
  if (asked.questions.length > 0) return <Suggested key={`${pr.key} ${from?.id ?? ''}`} {...rest} />;
  if (!asked.preparing) return null;
  return (
    <div className="ca-prasked-preparing" role="note">
      <Icon name="robot" size={13} />
      <span>
        {from ? from.name : `#${pr.number}`} asks you {count(pr.asked?.count ?? 1, 'question')}. {asked.preparing} is getting answers ready.
      </span>
      <button type="button" className="ca-linkbtn" title={from ? 'The questions as they came, with the answers they offer' : 'The answers the agent that reviewed it suggests'} onClick={asked.see}>
        {from ? 'See them now' : 'See the reviewer’s'}
      </button>
    </div>
  );
}
