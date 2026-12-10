// A bot's asks to you (`codealong bot ask`, bots/voice.rs `OpenAsk`):
// - Docked over the composer (`BotAskOver`, in Main Window, Waiting Window, Notch, and Peek):
//   expands one open ask using `QuestionSteps` (with per-ask draft persistence in `drafts.ts`),
//   and stacks any other open asks as one-line queued rows beneath it, oldest first.
// - Inline in the bot's conversation (`BotAskInline`, BotConversation.tsx): open asks render as
//   compact pointers to the tray below (never a duplicate interactive form); answered asks render
//   plain cards pairing each question's header with your picks; dismissed asks render quietly.

import { useEffect, useMemo, useRef, useState } from 'react';
import { botOp } from '../api';
import { aboutLinks, askHeadlineOf, askKeyOf, botAskDraftKey, draftedQuestions, foldBotAsk, selectBotAsk, useBotAskDrafts, useBotAskUi, type BotRow } from '../botConversation';
import { onDraftChange, readAnswers, readDraft, writeDraft, writtenAnswers } from '../drafts';
import { absolute, ago, agoPhrase, count } from '../format';
import { useLatest } from '../latest';
import { REPLY_CHORDS } from '../menus';
import { chordPressed } from '../platform';
import { errorText } from '../report';
import type { Answers, BotAsk as Asked, BotItem, Question, Session } from '../types';
import { dialogUp } from './focusTrap';
import { Markdown } from './Markdown';
import { Button, Chip, cx, Icon } from './primitives';
import { answeredOf, QuestionSteps, stillOffered, useQuestionPicks } from './QuestionList';
import { takesReply } from './replyWays';

/** Visible queued rows before collapsing the rest under "+N more asks". */
const QUEUE_CAP = 3;

/** Whether a key press is someone editing words in another input (e.g. the bot's message box). */
function editingText(target: EventTarget | null): boolean {
  if (target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement) return target.value.trim() !== '';
  return target instanceof HTMLElement && target.isContentEditable;
}

/** Summarizes what a queued ask row asks, or how many questions already have saved local picks. */
function queueWhat(ask: Asked, drafted: number): { label: string; begun: boolean } {
  const n = ask.questions.length;
  if (drafted > 0) return { label: n > 1 ? `${drafted} of ${n} answered` : 'Draft saved', begun: true };
  if (n === 1 && ask.questions[0].multiSelect) return { label: 'Pick any', begun: false };
  return { label: count(n, 'question'), begun: false };
}

/** Converts `useQuestionPicks`'s `Answers` (string | string[]) into the engine's `Record<string, string[]>`. */
function wireAnswers(answers: Answers): Record<string, string[]> {
  const out: Record<string, string[]> = {};
  for (const [q, val] of Object.entries(answers)) {
    const list = (Array.isArray(val) ? val : [val]).map((s) => s.trim()).filter(Boolean);
    if (list.length) out[q] = list;
  }
  return out;
}

/** Optional `about` link chips for an ask: clipped to two chips + "+N" in compact cards until expanded. */
function AskAbout({ about, compact }: { about: readonly string[] | null | undefined; compact: boolean }) {
  const [expanded, setExpanded] = useState(false);
  const links = useMemo(() => aboutLinks(about), [about]);
  if (!links.length) return null;
  const clip = compact && !expanded && links.length > 2;
  const shown = clip ? links.slice(0, 2) : links;
  return (
    <div className={cx('ca-botask-about', compact && !expanded && 'is-compact')}>
      <Markdown text={shown.join(' ')} className="ca-botconv-about" />
      {clip && (
        <button type="button" className="ca-botask-more-about" title="Show all linked items" onClick={() => setExpanded(true)}>
          +{links.length - 2}
        </button>
      )}
    </div>
  );
}

interface ActiveAskBodyProps {
  bot: Pick<BotItem, 'id' | 'name'>;
  ask: Asked;
  askKey: string;
  now: number;
  compact: boolean;
  keys: boolean;
  moreCount: number;
  folded: boolean;
  onFold: (on: boolean) => void;
  onClosed: (key: string) => void;
}

/** Synchronizes a bot ask's picks/own/step draft with `drafts.ts` across switches and windows. */
function useAskDraftSync(draft: string, askKey: string, questions: Question[], p: ReturnType<typeof useQuestionPicks>) {
  const { picks, own, at, asked, setPicks, setOwn, setStep } = p;
  const questionsNow = useLatest(questions);
  const heard = useRef<string | null>(null);
  useEffect(() => {
    const text = writtenAnswers({ call: askKey, picks, own, at });
    if (text === heard.current) return;
    heard.current = null;
    if (text !== readDraft(draft)) writeDraft(draft, text);
  }, [draft, askKey, picks, own, at]);
  useEffect(
    () =>
      onDraftChange(draft, (text) => {
        const there = text ? readAnswers(text, askKey) : { call: askKey, picks: {}, own: {}, at: 0 };
        if (!there) return;
        const offered = stillOffered(questionsNow.current, there.picks);
        heard.current = writtenAnswers({ ...there, picks: offered });
        setPicks(offered);
        setOwn(there.own);
        setStep({ asked, at: there.at });
      }),
    [draft, askKey, asked, questionsNow, setPicks, setOwn, setStep],
  );
}

/** Minimized single-line header for the open-asks tray while you read or chat. */
function FoldedBotAsk({ ask, at, moreCount, onOpen }: { ask: Asked; at: number; moreCount: number; onOpen: () => void }) {
  const title = askHeadlineOf(ask);
  const qs = ask.questions;
  const currentQ = qs[at] ?? qs[0];
  const stepLabel = qs.length > 1 && moreCount === 0 ? (currentQ?.header || `Question ${at + 1}`) : null;
  const rightBadge = moreCount > 0 ? `+${moreCount} more ${moreCount === 1 ? 'ask' : 'asks'}` : qs.length > 1 ? `${at + 1} of ${qs.length}` : null;
  return (
    <div className="ca-approval-head">
      <Icon name="help" size={14} className="ca-botask-folded-mark" />
      <button type="button" className="ca-approval-folded" title={title} onClick={onOpen}>
        <span className="ca-botask-folded-ask">{title}</span>
        {stepLabel && (
          <>
            <span className="ca-botask-folded-sep">·</span>
            <span className="ca-approval-folded-text">{stepLabel}</span>
          </>
        )}
        {rightBadge && <span className="ca-botask-folded-more">{rightBadge}</span>}
      </button>
      <Button variant="ghost" size="sm" icon="chevron-up" className="ca-approval-fold" aria-expanded={false} aria-label="Show the questions" title="Show the questions" onClick={onOpen} />
    </div>
  );
}

function trayNoteText(botName: string, compact: boolean, busy: 'answer' | 'dismiss' | null, failed: string | null): string {
  if (busy === 'answer') return 'Answering…';
  if (busy === 'dismiss') return 'Dismissing…';
  if (failed) return failed;
  return compact ? 'Keeps working until you answer' : `${botName} keeps working until you answer`;
}

/** The active expanded ask (or its single-line folded bar), with per-ask draft sync and `⌘⏎`. */
function ActiveAskBody({ bot, ask, askKey, now, compact, keys, moreCount, folded, onFold, onClosed }: ActiveAskBodyProps) {
  const draft = botAskDraftKey(bot.id, askKey);
  const [kept] = useState(() => readAnswers(readDraft(draft), askKey));
  const questions = ask.questions;
  const p = useQuestionPicks(questions, () => (kept ? { picks: stillOffered(questions, kept.picks), own: kept.own, at: kept.at } : { picks: {}, own: {}, at: 0 }));
  useAskDraftSync(draft, askKey, questions, p);
  const { at, answers, answered, next, go } = p;
  const allAnswered = answered.every(Boolean);
  const [busy, setBusy] = useState<'answer' | 'dismiss' | null>(null);
  const [failed, setFailed] = useState<string | null>(null);

  const runOp = (kind: 'answer' | 'dismiss', op: Parameters<typeof botOp>[0]) => {
    setBusy(kind);
    setFailed(null);
    botOp(op).then(
      () => {
        writeDraft(draft, '');
        setBusy(null);
        onClosed(askKey);
      },
      (e: unknown) => {
        setBusy(null);
        setFailed(errorText(e));
      },
    );
  };

  const submit = () => {
    if (!allAnswered || busy) return;
    const payload = wireAnswers(answers);
    if (Object.keys(payload).length) runOp('answer', { op: 'answer', id: bot.id, ask_id: ask.id || null, at: ask.at, answers: payload });
  };

  const dismiss = () => {
    if (!busy) runOp('dismiss', { op: 'dismiss-ask', id: bot.id, ask_id: ask.id || null, at: ask.at });
  };

  const actRef = useRef(() => {});
  actRef.current = () => {
    if (folded) onFold(false);
    else if (next !== null) go(next);
    else if (allAnswered) submit();
  };
  useEffect(() => {
    if (!keys) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !chordPressed(REPLY_CHORDS.send, e) || dialogUp() || editingText(e.target)) return;
      e.preventDefault();
      actRef.current();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [keys]);

  if (folded) return <FoldedBotAsk ask={ask} at={at} moreCount={moreCount} onOpen={() => onFold(false)} />;

  const headTitle = ask.title?.trim() || `${bot.name} asks you`;
  return (
    <>
      <div className="ca-botask-headrow">
        <Icon name="help" size={14} />
        <span className="ca-botask-title" title={headTitle}>
          {headTitle}
        </span>
        {now > 0 && (
          <span className="ca-botask-age" title={absolute(ask.at)}>
            · {agoPhrase(ask.at, now)}
          </span>
        )}
        <Button variant="ghost" size="sm" icon="chevron-down" className="ca-approval-fold" aria-expanded={true} aria-label="Minimize" title="Minimize, to read the conversation while you think" onClick={() => onFold(true)} />
      </div>
      {ask.text?.trim() && <Markdown text={ask.text} className="ca-thread-agent ca-botask-context" />}
      <AskAbout about={ask.about} compact={compact} />
      <QuestionSteps questions={questions} picks={p} busy={busy !== null} hideSingleHeader={questions.length === 1 && !!ask.title?.trim()} onAnswer={() => actRef.current()} />
      <div className="ca-composer-foot">
        <span className={cx('ca-composer-note', failed && 'is-error')}>{trayNoteText(bot.name, compact, busy, failed)}</span>
        <Button size="sm" disabled={busy !== null} onClick={dismiss} title="Dismiss this ask and tell the bot you're dropping it">
          Dismiss
        </Button>
        {next !== null ? (
          <Button variant="primary" size="sm" kbd={keys ? ['⌘', '⏎'] : undefined} disabled={busy !== null} onClick={() => go(next)}>
            Next
          </Button>
        ) : (
          <Button variant="primary" size="sm" icon="check" kbd={keys ? ['⌘', '⏎'] : undefined} disabled={busy !== null || !allAnswered} title={!allAnswered ? 'Answer every question first' : undefined} onClick={submit}>
            Answer
          </Button>
        )}
      </div>
    </>
  );
}

export interface BotAskOverProps {
  bot: BotItem | undefined;
  /** Fallback bot when `bot` isn't passed separately (e.g. `header.bot` in the main panel). */
  fallbackBot?: BotItem;
  /** The session shown, or omitted/null in `BotPanel` when the bot has no current session. */
  session?: Session | null;
  now?: number;
  compact?: boolean;
  keys?: boolean;
}

/** Docked open-asks tray over a bot's composer while the bot has one or more open asks:
 *  renders in the Main Window (with or without a current session), Waiting Window, Notch, and Peek. */
export function BotAskOver({ bot: directBot, fallbackBot, session, now = 0, compact = false, keys = false }: BotAskOverProps) {
  const bot = directBot ?? fallbackBot;
  const botId = bot?.id ?? '';
  const ui = useBotAskUi(botId);
  const [closedKeys, setClosedKeys] = useState<string[]>([]);
  const [showAllQueue, setShowAllQueue] = useState(false);

  // With a session, show only on the bot's current session (not an archived/earlier session);
  // without a session (`BotPanel`), show any open asks left behind by an earlier session.
  const isCurrent = session ? !!session.bot?.current : true;
  // When the session is also waiting on a blocking harness approval/question (`!takesReply`),
  // `SessionApproval` is the sole owner of global ⌘⏎ so the shortcut can never collide with Allow.
  const trayKeys = keys && (!session || takesReply(session));
  const botAsks = bot?.asks;
  const open = useMemo(() => {
    if (!botAsks?.length || !isCurrent) return [];
    const closed = new Set(closedKeys);
    return botAsks.filter((a) => !closed.has(askKeyOf(a)));
  }, [botAsks, isCurrent, closedKeys]);

  const openKeys = useMemo(() => open.map(askKeyOf), [open]);
  useBotAskDrafts(botId, openKeys);

  // Drop optimistic closed keys once the board catches up and removes them.
  useEffect(() => {
    if (!closedKeys.length) return;
    const live = new Set((bot?.asks ?? []).map(askKeyOf));
    const still = closedKeys.filter((k) => live.has(k));
    if (still.length !== closedKeys.length) setClosedKeys(still);
  }, [bot?.asks, closedKeys]);

  if (!bot || !open.length) return null;

  const active = open.find((a) => askKeyOf(a) === ui.selected) ?? open[0];
  const activeKey = askKeyOf(active);
  const queued = open.filter((a) => askKeyOf(a) !== activeKey);
  const visibleQueued = showAllQueue || queued.length <= QUEUE_CAP + 1 ? queued : queued.slice(0, QUEUE_CAP);
  const hiddenCount = queued.length - visibleQueued.length;

  const onClosed = (key: string) => {
    setClosedKeys((prev) => (prev.includes(key) ? prev : [...prev, key]));
    const nextAsk = open.find((a) => askKeyOf(a) !== key);
    selectBotAsk(bot.id, nextAsk ? askKeyOf(nextAsk) : null);
  };

  return (
    <div className={cx('ca-composer is-approval is-questions ca-botask-tray', ui.folded && 'is-folded', compact && 'is-compact')} role="group" aria-label={`${bot.name} asks you`}>
      <ActiveAskBody
        key={activeKey}
        bot={bot}
        ask={active}
        askKey={activeKey}
        now={now}
        compact={compact}
        keys={trayKeys}
        moreCount={queued.length}
        folded={ui.folded}
        onFold={(on) => foldBotAsk(bot.id, on)}
        onClosed={onClosed}
      />
      {!ui.folded && queued.length > 0 && (
        <div className="ca-botask-queue" role="list" aria-label="More open asks">
          {visibleQueued.map((a) => {
            const key = askKeyOf(a);
            const drafted = draftedQuestions(bot.id, a).size;
            const what = queueWhat(a, drafted);
            return (
              <button key={key} type="button" className="ca-botask-qrow" role="listitem" onClick={() => selectBotAsk(bot.id, key)}>
                <Icon name="help" size={13} />
                <span className="ca-botask-qrow-title">{askHeadlineOf(a)}</span>
                <span className="ca-botask-dot">·</span>
                <span className={cx('ca-botask-qrow-what', what.begun && 'is-begun')}>{what.label}</span>
                {now > 0 && (
                  <span className="ca-botask-qrow-age" title={absolute(a.at)}>
                    {ago(a.at, now)}
                  </span>
                )}
              </button>
            );
          })}
          {hiddenCount > 0 && (
            <button type="button" className="ca-botask-qrow ca-botask-qmore" onClick={() => setShowAllQueue(true)}>
              +{hiddenCount} more {hiddenCount === 1 ? 'ask' : 'asks'}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Inline ask entry inside `BotConversation`: open asks point to the docked tray below; answered
 *  asks show your picks; dismissed/superseded asks render quietly. */
export function BotAskInline({ bot, row, now }: { bot: Pick<BotItem, 'id' | 'name'>; row: Extract<BotRow, { kind: 'ask' }>; now: number }) {
  const { ask, status, answered, answers, answeredAt, dismissReason } = row;
  const key = askKeyOf(ask);
  useBotAskDrafts(bot.id, status === 'open' ? [key] : []);
  const qs = ask.questions;
  const title = askHeadlineOf(ask);
  const age = now > 0 ? agoPhrase(ask.at, now) : '';

  if (status === 'open') {
    const drafted = draftedQuestions(bot.id, ask);
    const hasDetails = qs.length > 1 || !!ask.text?.trim() || (ask.about?.length ?? 0) > 0;
    const focusAsk = () => selectBotAsk(bot.id, key);
    if (!hasDetails) {
      return (
        <div className="ca-botask-conv is-line">
          <Icon name="help" size={13} />
          <span className="ca-botask-conv-said">Asked you</span>
          <span className="ca-botask-conv-name" title={title}>
            {title}
          </span>
          <span className="ca-botask-dot">·</span>
          <span className="ca-botask-conv-count">{qs[0]?.multiSelect ? 'Pick any' : '1 question'}</span>
          <span className="ca-botask-dot">·</span>
          <button type="button" className="ca-botask-conv-open" onClick={focusAsk}>
            {drafted.size > 0 ? 'Open · draft saved · answer below ↓' : 'Open · answer below ↓'}
          </button>
          {age && (
            <span className="ca-botask-conv-age" title={absolute(ask.at)}>
              {age}
            </span>
          )}
        </div>
      );
    }
    return (
      <div className="ca-botask-conv">
        <div className="ca-botask-conv-head">
          <Icon name="help" size={13} />
          <span>
            {bot.name} asks you {count(qs.length, 'question')}
          </span>
          {age && (
            <span className="ca-botask-conv-age" title={absolute(ask.at)}>
              {age}
            </span>
          )}
        </div>
        {ask.title?.trim() && <p className="ca-botask-conv-title">{ask.title.trim()}</p>}
        {ask.text?.trim() && <Markdown text={ask.text} className="ca-botask-conv-text" />}
        {qs.length > 1 && (
          <div className="ca-botask-conv-qs">
            {qs.map((q: Question, i: number) => (
              <Chip key={q.question}>
                {drafted.has(q.question) && <Icon name="check" size={11} stroke={2.5} />}
                <span>{q.header || `Question ${i + 1}`}</span>
              </Chip>
            ))}
          </div>
        )}
        <AskAbout about={ask.about} compact={false} />
        <button type="button" className="ca-botask-conv-open" onClick={focusAsk}>
          {drafted.size > 0 ? `Open · ${drafted.size} of ${qs.length} answered · answer below ↓` : 'Open · answer below ↓'}
        </button>
      </div>
    );
  }

  if (status === 'answered') {
    const pairs = answers && Object.keys(answers).length ? answeredOf(qs, answers) : [];
    const when = now > 0 ? agoPhrase(answeredAt ?? ask.at, now) : '';
    return (
      <div className="ca-botask is-answered ca-botask-answered">
        <div className="ca-botask-head">
          <Icon name="circle-check" size={13} />
          <span>{qs.length > 1 ? `You answered ${count(qs.length, 'question')}` : 'You answered'}</span>
          {when && (
            <span className="ca-botask-conv-age" title={absolute(answeredAt ?? ask.at)}>
              {when}
            </span>
          )}
        </div>
        {ask.title?.trim() && <p className="ca-botask-answered-title">{ask.title.trim()}</p>}
        {pairs.length > 0 ? (
          <div className="ca-thread-answers">
            {pairs.map((item) => (
              <div key={item.question} className="ca-botask-ansrow">
                <Chip>{item.header || item.question}</Chip>
                <span className="ca-botask-ansval">{item.answer}</span>
              </div>
            ))}
          </div>
        ) : (
          <>
            {!ask.title?.trim() && qs[0]?.question && <Markdown text={qs[0].question} className="ca-thread-agent ca-botask-question" />}
            <p className="ca-botask-done">
              You answered: <b>{answered}</b>
            </p>
          </>
        )}
      </div>
    );
  }

  if (status === 'dismissed') {
    return (
      <div className="ca-botask is-answered is-dismissed">
        <div className="ca-botask-head">
          <Icon name="x" size={13} />
          <span>Dismissed · {title}</span>
          {age && (
            <span className="ca-botask-conv-age" title={absolute(ask.at)}>
              {age}
            </span>
          )}
        </div>
        {dismissReason?.trim() && <p className="ca-botask-done">{dismissReason.trim()}</p>}
      </div>
    );
  }

  // Legacy superseded ask
  return (
    <div className="ca-botask is-answered">
      <div className="ca-botask-head">
        <Icon name="help" size={13} />
        <span>{bot.name} asks you</span>
      </div>
      {qs[0]?.question && <Markdown text={qs[0].question} className="ca-thread-agent ca-botask-question" />}
      <p className="ca-botask-done">It asked again since: the newer question takes your answer.</p>
    </div>
  );
}
