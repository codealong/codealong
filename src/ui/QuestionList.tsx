// Questions a session asks you (Claude Code's AskUserQuestion), laid out to read: each with its
// choices, numbered as Claude Code's own prompt numbers them, and, once answered, what you picked.
// The conversation shows a question call this way in place of its input, and the reply area does
// while the questions can only be answered where the session runs. Your answers also show in the
// conversation as a message of yours (`answeredOf`). Answering them is `QuestionSteps`, one at a
// time, with your picks in `useQuestionPicks`: the reply area's box answers a session that waits
// on them (SessionReply.tsx), and Rewind to this question answers them again (EditFrom.tsx).
//
// A question's words are Markdown, as agents write them: in 1,949 questions read on 2026-12-14
// one in twenty had paragraphs or a list, and the ones with a link asked you to go and look at
// it. What a choice says about itself has Markdown's marks inside its line, its links only where
// it isn't a button to pick. A choice's preview (a mockup, a draft) shows under it as written.

import { Fragment, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { onDraftChange, readAnswers, readDraft, writeDraft, writtenAnswers } from '../drafts';
import { useLatest } from '../latest';
import { REPLY_CHORDS } from '../menus';
import { bare, chordPressed, cmd } from '../platform';
import type { Answers, Question, Suggestions } from '../types';
import { inline, linked, Markdown } from './Markdown';
import { Button, Chip, cx, Icon, Rich, Seg } from './primitives';

/** Whether a key press is someone editing words in another input (e.g. a composer box), so
 *  window-level question/approval chords don't fire over it. */
export function editingText(target: EventTarget | null): boolean {
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return target.value.trim() !== '';
  return target instanceof HTMLElement && target.isContentEditable;
}

/** The button that minimizes a docked questions box to one line so you can read the conversation
 *  while you think, and restores it. Shared by `SessionApproval` and `BotAskOver`. */
export function FoldQuestions({ folded, onFold }: { folded: boolean; onFold: (on: boolean) => void }) {
  return <Button variant="ghost" size="sm" icon={folded ? 'chevron-up' : 'chevron-down'} className="ca-approval-fold" aria-expanded={!folded} aria-label={folded ? 'Show the questions' : 'Minimize'} title={folded ? 'Show the questions' : 'Minimize, to read the conversation while you think'} onClick={() => onFold(!folded)} />;
}

/** Persists a question box's local picks, typed own answers, active step, and optional unchecked
 *  archive keys to `drafts.ts`. Called only from user edits in this window — never from inbound
 *  `storage` syncs — so two windows open on the same ask never echo stale drafts over each other. */
export function writeAnswersDraft(draft: string, call: string, picking: Picking, unchecked?: readonly string[]): void {
  const text = writtenAnswers({
    call,
    picks: picking.picks,
    own: picking.own,
    at: picking.at,
    ...(unchecked?.length ? { unchecked: [...unchecked] } : {}),
  });
  if (text !== readDraft(draft)) writeDraft(draft, text);
}

/** Synchronizes a question box's picks, typed own answers, and active step with `drafts.ts` across
 *  switches and windows (shared by `SessionApproval` and `BotAskOver`): clears a leftover draft
 *  from an earlier call, prunes stored picks when a waiting call's choices change, and applies
 *  inbound cross-window updates without writing back. */
export function useQuestionDraftSync(
  draft: string,
  call: string,
  questions: Question[],
  p: QuestionPicks,
  onUnchecked?: (keys: string[]) => void,
): void {
  const { shape, apply } = p;
  const questionsNow = useLatest(questions);
  const applyNow = useLatest(apply);
  const onUncheckedNow = useLatest(onUnchecked);
  // Drop any draft left behind by a previous call on the same session once the new call mounts.
  useEffect(() => {
    const raw = readDraft(draft);
    if (raw && !readAnswers(raw, call)) writeDraft(draft, '');
  }, [draft, call]);
  // When a waiting call's questions change options in place, prune picks no longer offered from
  // the stored draft without clobbering newer typed words or archive exclusions.
  const prevShape = useRef(shape);
  useEffect(() => {
    if (prevShape.current === shape) return;
    prevShape.current = shape;
    const stored = readAnswers(readDraft(draft), call);
    if (!stored) return;
    const pruned = stillOffered(questionsNow.current, stored.picks);
    if (JSON.stringify(pruned) === JSON.stringify(stored.picks)) return;
    writeAnswersDraft(draft, call, { picks: pruned, own: stored.own, at: stored.at }, stored.unchecked);
  }, [draft, call, shape, questionsNow]);
  useEffect(
    () =>
      onDraftChange(draft, (text) => {
        const there = text ? readAnswers(text, call) : { call, picks: {}, own: {}, at: 0 };
        if (!there) return;
        const qs = questionsNow.current;
        const offered = stillOffered(qs, there.picks);
        const at = Math.min(there.at, Math.max(0, qs.length - 1));
        applyNow.current({ picks: offered, own: there.own, at });
        onUncheckedNow.current?.(there.unchecked ?? []);
      }),
    [draft, call, questionsNow, applyNow, onUncheckedNow],
  );
}

/** What an answer picked among a question's choices, and any words of your own: each a choice's
 *  label or words of yours, never taken apart. A harness that joins several into one string has
 *  its reader take them apart by its own rule (claude/conversation.rs `picks_in`, antigravity.rs
 *  `picks_of`), which a window can't know; a Mac whose build is older sends Claude Code's joined
 *  string as it was, its picks showing as your words. */
export function picksOf(q: Question, given: string[] | undefined): { picked: Set<string>; own: string[] } {
  const labels = new Set(q.options.map((o) => o.label));
  const picked = new Set<string>();
  const own: string[] = [];
  for (const a of given ?? []) {
    if (labels.has(a)) picked.add(a);
    else own.push(a);
  }
  return { picked, own };
}

/** Your answers to a call's questions as the conversation shows them, a message of yours: in the
 *  order it asked them, each by its header where it has one, with what you picked or wrote. An
 *  answer to a question the call doesn't list (its call is on a page not read yet) comes last, by
 *  its question's words; a question you left unanswered isn't there. */
export function answeredOf(questions: Question[], answers: Record<string, string[]>): { question: string; header?: string; answer: string }[] {
  const asked = new Set(questions.map((q) => q.question));
  const listed = questions.filter((q) => answers[q.question]?.length).map((q) => ({ question: q.question, header: q.header, answer: answers[q.question].join(', ') }));
  const rest = Object.entries(answers)
    .filter(([q, a]) => !asked.has(q) && a.length)
    .map(([question, a]) => ({ question, answer: a.join(', ') }));
  return [...listed, ...rest];
}

/** Where the box that answers several questions, one at a time, goes on to from the one it
 *  shows (`at`): the next that has no answer yet, after it and then from the first. None once
 *  every other question has one, when what's left is to answer them. */
export function nextQuestion(answered: readonly boolean[], at: number): number | null {
  const n = answered.length;
  for (let k = 1; k < n; k++) {
    const i = (at + k) % n;
    if (!answered[i]) return i;
  }
  return null;
}

/** Why another session picked a question's choice for you (`Suggestions.why`), under it. */
export function QuestionWhy({ why }: { why: string }) {
  return (
    <span className="ca-question-why">
      <Icon name="sparkles" size={12} />
      <span>{why}</span>
    </span>
  );
}

/** `suggested` marks the choices another session picked for them (`Suggestions.picks`), and
 *  `why` says why, while they wait to be answered where the session runs. */
export function QuestionList({ questions, answers, suggested, why }: { questions: Question[]; answers?: Record<string, string[]>; suggested?: Record<string, string[]>; why?: Record<string, string> }) {
  return (
    <div className="ca-questions">
      {questions.map((q) => {
        const given = answers?.[q.question];
        const { picked, own } = picksOf(q, given);
        return (
          <div key={q.question} className="ca-question">
            <div className="ca-approval-label">
              {q.header && <Chip className="ca-question-header">{q.header}</Chip>}
              <Markdown text={q.question} className="ca-question-text" />
            </div>
            {q.options.length > 0 && (
              <ol className={cx('ca-question-list', given && 'is-answered')}>
                {q.options.map((o) => (
                  <li key={o.label} className={picked.has(o.label) ? 'is-picked' : undefined}>
                    <span className="ca-question-opt">
                      <Rich text={o.label} now={0} />
                      {picked.has(o.label) && <Icon name="check" size={12} stroke={2.25} title="Your pick" />}
                      {suggested?.[q.question]?.includes(o.label) && <Icon name="sparkles" size={12} title="Suggested" />}
                    </span>
                    {o.description && <span className="ca-question-desc">{inline(o.description)}</span>}
                    {why?.[q.question] && suggested?.[q.question]?.[0] === o.label && <QuestionWhy why={why[q.question]} />}
                    {/* Answered, only what you picked looks as it previewed. */}
                    {o.preview && (!answers || picked.has(o.label)) && <ChoicePreview text={o.preview} />}
                  </li>
                ))}
              </ol>
            )}
            {own.length > 0 && (
              <div className="ca-question-yours">
                <span>Your answer</span> {own.join(', ')}
              </div>
            )}
            {!given && answers && <div className="ca-question-yours is-none">Not answered</div>}
          </div>
        );
      })}
    </div>
  );
}

/** What a choice would look like (`QuestionChoice.preview`), as written, in the monospace Claude
 *  Code draws it in beside the choice, its web links opening. It goes under its choice, outside
 *  the button that picks it, so its words can be selected and a link followed without picking. */
function ChoicePreview({ text }: { text: string }) {
  return <pre className="ca-question-preview">{linked(text)}</pre>;
}

/** The picks and words of answers given before, for answering the questions again: a choice
 *  given as its own label is a pick, and anything else is your own words, never split. */
export function givenBack(questions: Question[], given: Answers | undefined): { picks: Record<string, string[]>; own: Record<string, string> } {
  const picks: Record<string, string[]> = {};
  const own: Record<string, string> = {};
  for (const q of questions) {
    const a = given?.[q.question];
    if (a === undefined) continue;
    const labels = new Set(q.options.map((o) => o.label));
    const values = Array.isArray(a) ? a : [a];
    picks[q.question] = values.filter((v) => labels.has(v));
    const words = values.filter((v) => !labels.has(v));
    if (words.length) own[q.question] = words.join(', ');
  }
  return { picks, own };
}

/** Picks that are still among their questions' choices, one for a question that takes one. A
 *  call's questions can change as it waits (a background job's take their headers and whether
 *  they take several from its transcript once it has them), and picks made among the earlier
 *  ones would answer with choices that don't show. A question whose picks are all gone has none,
 *  so what was suggested for it shows again. */
export function stillOffered(questions: Question[], picks: Record<string, string[]>): Record<string, string[]> {
  const kept: Record<string, string[]> = {};
  for (const q of questions) {
    const labels = picks[q.question];
    if (!labels) continue;
    const offered = labels.filter((l) => q.options.some((o) => o.label === l));
    if (offered.length || !labels.length) kept[q.question] = q.multiSelect ? offered : offered.slice(0, 1);
  }
  return kept;
}

/** Where answering questions stands: your picks and your own words, by question, and the one
 *  showing. */
export interface Picking {
  picks: Record<string, string[]>;
  own: Record<string, string>;
  at: number;
}

/** Your answers as the conversation has them (`TranscriptItem.answers`), to answer the questions
 *  again from, at the first: what you picked among the choices, the first only for a question
 *  that takes one, and words of your own. */
export function answeredBefore(questions: Question[], answers: Record<string, string[]>): Picking {
  const picks: Record<string, string[]> = {};
  const own: Record<string, string> = {};
  for (const q of questions) {
    const given = answers[q.question];
    if (!given?.length) continue;
    const { picked, own: words } = picksOf(q, given);
    picks[q.question] = q.multiSelect ? [...picked] : [...picked].slice(0, 1);
    if (words.length) own[q.question] = words.join(', ');
  }
  return { picks, own, at: 0 };
}

const offeredNone = (): string[] => [];

/** Your picks among questions' choices, and words of your own, as you answer them one at a time
 *  (`QuestionSteps`), from `first`, and the answers they make: each choice its own label, your
 *  words one more. A question you haven't touched has the choices `offered` picks for it (another
 *  session's suggestions). */
export function useQuestionPicks(
  questions: Question[],
  first: () => Picking,
  offered: (q: Question) => string[] = offeredNone,
  onEdit?: (next: Picking) => void,
) {
  const [start] = useState(first);
  // Your picks, by question; a question you haven't touched has the ones offered for it.
  const [picks, setPicks] = useState(start.picks);
  // The questions as they were when you picked, so picks no longer offered go as they change.
  const shape = JSON.stringify(questions.map((q) => [q.question, !!q.multiSelect, q.options.map((o) => o.label)]));
  const [pickedAmong, setPickedAmong] = useState(shape);
  const shownPicks = pickedAmong !== shape ? stillOffered(questions, picks) : picks;
  if (pickedAmong !== shape) {
    setPickedAmong(shape);
    setPicks(shownPicks);
  }
  const [own, setOwn] = useState(start.own);
  const chosenFor = (q: Question): string[] => shownPicks[q.question] ?? offered(q);
  // The question showing, for the questions it was picked among: another set starts at the first.
  const asked = questions.map((q) => q.question).join('\n');
  const [step, setStep] = useState({ asked, at: start.at });
  const at = step.asked === asked ? Math.min(step.at, Math.max(0, questions.length - 1)) : 0;
  // Latest committed state so consecutive edits or inbound syncs in one tick compose cleanly.
  const current = useRef<Picking>({ picks: shownPicks, own, at });
  current.current = { picks: shownPicks, own, at };
  const onEditNow = useLatest(onEdit);
  const answers: Answers = {};
  for (const q of questions) {
    const words = (own[q.question] ?? '').trim();
    const chosen = chosenFor(q);
    if (q.multiSelect) {
      const all = words ? [...chosen, words] : chosen;
      if (all.length) answers[q.question] = all;
    } else if (words || chosen.length) {
      answers[q.question] = words || chosen[0];
    }
  }
  const answered = questions.map((q) => q.question in answers);
  // A form's questions it can't go without (`FormField.required`) that have no answer yet.
  const missing = questions.filter((q, i) => q.form?.required && !answered[i]);
  const ready = Object.keys(answers).length > 0 && missing.length === 0;
  // Where Next goes, while another question has no answer; with none, what's left is to answer.
  const next = nextQuestion(answered, at);
  const apply = (nextState: Picking) => {
    current.current = nextState;
    setPicks(nextState.picks);
    setOwn(nextState.own);
    setStep({ asked, at: nextState.at });
  };
  const commit = (nextState: Picking) => {
    apply(nextState);
    onEditNow.current?.(nextState);
  };
  const go = (i: number) => commit({ ...current.current, at: i });
  const pick = (q: Question, label: string) => {
    const cur = current.current;
    const chosen = cur.picks[q.question] ?? offered(q);
    const nextChosen = q.multiSelect ? (chosen.includes(label) ? chosen.filter((l) => l !== label) : [...chosen, label]) : [label];
    const nextPicks = { ...cur.picks, [q.question]: nextChosen };
    // One answer to a question that takes one: a choice clears what was typed, and is all the
    // question takes, so the next one without an answer shows.
    const nextOwn = !q.multiSelect ? { ...cur.own, [q.question]: '' } : cur.own;
    const nextAt = !q.multiSelect && next !== null ? next : cur.at;
    commit({ picks: nextPicks, own: nextOwn, at: nextAt });
  };
  const type = (q: Question, text: string) => {
    const cur = current.current;
    const nextOwn = { ...cur.own, [q.question]: text };
    let nextPicks = cur.picks;
    if (!q.multiSelect && text.trim()) nextPicks = { ...cur.picks, [q.question]: [] };
    // Words of yours to go with picks are an answer you've begun: picks suggested later don't
    // join it, and the ones it went with stay.
    else if (q.multiSelect && !(q.question in cur.picks)) nextPicks = { ...cur.picks, [q.question]: offered(q) };
    commit({ picks: nextPicks, own: nextOwn, at: cur.at });
  };
  return { picks: shownPicks, own, at, asked, shape, current, go, apply, offered, chosenFor, answers, ready, answered, missing, next, pick, type };
}

export type QuestionPicks = ReturnType<typeof useQuestionPicks>;

interface QuestionStepsProps {
  questions: Question[];
  picks: QuestionPicks;
  busy: boolean;
  /** Its choices are all it takes (`Pending.exiting`, `Pending.dialog`): no box for your own
   *  answer. A form's field can say so of itself (`FormField.choicesOnly`). */
  choicesOnly?: boolean;
  /** Choices another session picked for them, each marked with a sparkle, with why under the first. */
  suggested?: Suggestions | null;
  /** What ends the top row, beside the strip of questions or the one question's header: the
   *  suggestions' mark and dismiss, and the button that minimizes the box. */
  tools?: ReactNode;
  /** Hides the single-question header chip when an enclosing head (like a bot ask's title) already names it. */
  hideSingleHeader?: boolean;
  /** A choice that isn't a pick, set before the question's choices: one a bot's ask carries that
   *  merges a PR at its own click (BotMergeChoice.tsx). */
  lead?: ReactNode;
  /** ⌘⏎ in the box for your own answer. */
  onAnswer: () => void;
}

/** Questions to answer: pick a choice, several where a question takes more, or type your own
 *  answer. Several show one at a time, as Claude Code's own prompt shows them, with a strip of
 *  their headers to go between them: all at once, a few long ones ran off the bottom of the
 *  panel. Enter in your own answer goes on to the next question; it never answers, so a
 *  half-typed answer isn't sent. */
export function QuestionSteps({ questions, picks: p, busy, choicesOnly = false, suggested, tools, hideSingleHeader = false, lead, onAnswer }: QuestionStepsProps) {
  // The answer box to take the keyboard once Enter there went on to the next question.
  const ownRef = useRef<HTMLInputElement>(null);
  const typing = useRef(false);
  useLayoutEffect(() => {
    if (!typing.current) return;
    typing.current = false;
    ownRef.current?.focus();
  }, [p.at]);
  const q = questions[p.at];
  const onlyChoices = choicesOnly || !!q.form?.choicesOnly;
  // Several are named by their headers in a strip to go between them; one by its header alone.
  const named =
    questions.length > 1 ? (
      <Seg
        className="ca-question-steps"
        label="Questions"
        options={questions.map((q, i) => ({ id: i, label: q.header || `Question ${i + 1}`, title: q.question, icon: p.answered[i] ? 'check' : undefined }))}
        value={p.at}
        onPick={p.go}
      />
    ) : !hideSingleHeader && q.header ? (
      <Chip className="ca-question-header">{q.header}</Chip>
    ) : null;
  return (
    <>
      {(named || tools) && (
        <div className="ca-question-top">
          {named}
          {tools}
        </div>
      )}
      <div key={q.question} className="ca-question">
        {/* The question and its choices scroll as one where the card is short for them; the box
            for your own answer and the buttons stay under them (QuestionList.css). */}
        <div className="ca-question-body">
          <div className="ca-approval-label">
            <Markdown text={q.question} className="ca-question-text" />
          </div>
          {lead}
          {/* Its choices as Claude Code's own prompt lists them, each with what it says about it.
              As buttons, a picked one looked like Answer and the strip's question, and the words
              that say what a choice means were hidden in a tooltip. */}
          <div className="ca-question-choices" role={q.multiSelect ? 'group' : 'radiogroup'} aria-label={q.question}>
            {q.options.map((o) => {
              const on = p.chosenFor(q).includes(o.label);
              // Why it was suggested goes with the first choice suggested: one for each question.
              const why = p.offered(q)[0] === o.label ? suggested?.why?.[q.question] : undefined;
              return (
                <Fragment key={o.label}>
                  <button type="button" className={cx('ca-question-choice', on && 'is-on')} role={q.multiSelect ? 'checkbox' : 'radio'} aria-checked={on} disabled={busy} onClick={() => p.pick(q, o.label)}>
                    <span className={cx('ca-question-mark', q.multiSelect && 'is-multi')} aria-hidden="true">
                      {on && q.multiSelect && <Icon name="check" size={10} stroke={2.5} />}
                    </span>
                    <span className="ca-question-choice-text">
                      <span className="ca-question-choice-label">
                        <span>
                          <Rich text={o.label} now={0} />
                        </span>
                        {o.recommended && <span className="ca-question-rec">Recommended</span>}
                        {/* The suggested one keeps its sparkle once you pick another. */}
                        {p.offered(q).includes(o.label) && (
                          <span className="ca-question-suggested" title={suggested?.byTitle ? `Suggested by ${suggested.byTitle}` : 'Suggested'}>
                            <Icon name="sparkles" size={12} />
                          </span>
                        )}
                      </span>
                      {/* Inside a button a link would pick the choice too: its marks, not its links. */}
                      {o.description && <span className="ca-question-desc">{inline(o.description, false)}</span>}
                      {why && <QuestionWhy why={why} />}
                    </span>
                  </button>
                  {o.preview && <ChoicePreview text={o.preview} />}
                </Fragment>
              );
            })}
          </div>
        </div>
        {/* What an exit or another dialog of its harness's asks takes nothing but its choices, as
            does a form's field that offers only them. A form's field may say what words it takes,
            and hide them as they're typed (a key, a password). */}
        {!onlyChoices && (
          <input
            ref={ownRef}
            className="ca-question-own"
            type={q.form?.secret ? 'password' : 'text'}
            autoComplete={q.form?.secret ? 'off' : undefined}
            placeholder={q.form?.hint ?? (q.options.length ? 'Or type your own answer' : 'Type your answer')}
            value={p.own[q.question] ?? ''}
            disabled={busy}
            onChange={(e) => p.type(q, e.target.value)}
            onKeyDown={(e) => {
              if (e.key !== 'Enter' || e.nativeEvent.isComposing || !(bare(e) || chordPressed(REPLY_CHORDS.send, e))) return;
              if (cmd(e)) {
                // ⌘⏎ from an answer you typed, in every window: on to the next question, or, with
                // none left, it answers and goes on.
                e.preventDefault();
                onAnswer();
              } else if (p.next !== null) {
                // Enter goes on to the next question and its box.
                e.preventDefault();
                typing.current = true;
                p.go(p.next);
              }
            }}
          />
        )}
      </div>
    </>
  );
}
