// A bot's asks to you (`codealong bot ask`, bots/voice.rs `OpenAsk`):
// - Docked over the composer (`BotAskOver`, in Main Window, Waiting Window, Notch, and Peek):
//   expands one open ask using `QuestionSteps` (with per-ask draft persistence in `drafts.ts`),
//   and stacks any other open asks as one-line queued rows beneath it, oldest first. The same
//   tray is the bubble over a bot's face pinned to the desktop (DesktopBot.tsx), answered with a
//   click there, which never takes the keyboard: Write… takes your own words to the peek.
// - Inline in the bot's conversation (`BotAskInline`, BotConversation.tsx): open asks render as
//   compact pointers to the tray below (never a duplicate interactive form); answered, dismissed,
//   and legacy superseded asks render as quiet expandable rows matching `ToolLine` (while your
//   answers themselves render as right-aligned `<YourAnswers>` bubbles via `Said`, identical to
//   agent sessions).

import { useEffect, useMemo, useRef, useState } from 'react';
import { botArchive, botMerge, botOp } from '../api';
import { pickedArchive } from '../botArchive';
import { pickedMerge } from '../botMerge';
import { shortOf } from '../devices';
import { aboutLinks, askHeadlineOf, askKeyOf, botAskDraftKey, draftedQuestions, foldBotAsk, selectBotAsk, useBotAskDrafts, useBotAskUi, type BotRow } from '../botConversation';
import { readAnswers, readDraft, writeDraft } from '../drafts';
import { absolute, ago, agoPhrase, count } from '../format';
import { REPLY_CHORDS } from '../menus';
import { chordPressed } from '../platform';
import { advanceClickHint, clickAdvances, type QueueAdvance } from '../queue';
import { setCardHeight } from '../questionsBox';
import { errorText } from '../report';
import { plainOf } from '../threadFind';
import type { Answers, BotAsk as Asked, BotItem, Question, Session } from '../types';
import { AboutLinks } from './AboutLinks';
import { dialogUp } from './focusTrap';
import { Markdown, MarkdownLine } from './Markdown';
import { BotTeammates } from './BotTeammates';
import { BotWords } from './BotWords';
import { Button, Chip, cx, Icon } from './primitives';
import { BotArchiveChoice, type ArchiveNote } from './BotArchiveChoice';
import { BotMergeChoice, type MergeNote } from './BotMergeChoice';
import { editingText, FoldQuestions, QuestionList, QuestionSteps, stillOffered, useQuestionDraftSync, useQuestionPicks, writeAnswersDraft, type Picking } from './QuestionList';
import { QuestionsCard } from './QuestionsCard';
import { takesReply } from './replyWays';

/** The tray is one card however many asks it goes through (`QuestionsCard`): it stays as tall as you
 *  dragged it until none is left. */
const TRAY = 'asks';

/** Visible queued rows before collapsing the rest under "+N more asks". */
const QUEUE_CAP = 3;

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
  const team = <BotTeammates about={about} />;
  if (!links.length) return team;
  const clip = compact && !expanded && links.length > 2;
  const shown = clip ? links.slice(0, 2) : links;
  return (<>
    <div className={cx('ca-botask-about', compact && !expanded && 'is-compact')}>
      <AboutLinks links={shown} />
      {clip && (
        <button type="button" className="ca-botask-more-about" title="Show all linked items" onClick={() => setExpanded(true)}>
          +{links.length - 2}
        </button>
      )}
    </div>
    {team}
  </>);
}

interface ActiveAskBodyProps {
  bot: Pick<BotItem, 'id' | 'name'>;
  ask: Asked;
  askKey: string;
  now: number;
  compact: boolean;
  keys: boolean;
  advance?: QueueAdvance;
  moreCount: number;
  folded: boolean;
  onFold: (on: boolean) => void;
  onClosed: (key: string, done: string, onDone?: (done: string) => void) => void;
  choicesOnly: boolean;
  onWrite?: () => void;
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
      <button type="button" className="ca-approval-folded" title={plainOf(title)} onClick={onOpen}>
        <span className="ca-botask-folded-ask">
          <MarkdownLine text={title} />
        </span>
        {stepLabel && (
          <>
            <span className="ca-botask-folded-sep">·</span>
            <span className="ca-approval-folded-text">{stepLabel}</span>
          </>
        )}
        {rightBadge && <span className="ca-botask-folded-more">{rightBadge}</span>}
      </button>
      <FoldQuestions folded onFold={(on) => !on && onOpen()} />
    </div>
  );
}

type Busy = 'answer' | 'dismiss' | 'merge' | 'archive' | null;

function trayNoteText(botName: string, compact: boolean, busy: Busy, failed: string | null, unseen: boolean): string {
  if (busy === 'answer') return 'Answering…';
  if (busy === 'dismiss') return 'Dismissing…';
  if (busy === 'merge') return 'Asking GitHub…';
  if (busy === 'archive') return 'Archiving sessions…';
  if (failed) return failed;
  if (unseen) return 'Your own words are in its conversation: answer there';
  return compact ? 'Keeps working until you answer' : `${botName} keeps working until you answer`;
}

interface AskFootProps {
  botName: string;
  compact: boolean;
  busy: Busy;
  failed: string | null;
  unseen: boolean;
  settled: boolean;
  keys: boolean;
  hasCard: boolean;
  next: number | null;
  allAnswered: boolean;
  advance?: QueueAdvance;
  leafAdvance?: QueueAdvance;
  onDismiss: (goNext: boolean) => void;
  onWrite?: () => void;
  onNextStep: (index: number) => void;
  onSubmit: (goNext: boolean) => void;
}

/** Action bar under an open bot ask: status note, Dismiss, optional Write…, and Next / Answer. */
function AskFoot({ botName, compact, busy, failed, unseen, settled, keys, hasCard, next, allAnswered, advance, leafAdvance, onDismiss, onWrite, onNextStep, onSubmit }: AskFootProps) {
  const answerTitle = unseen
    ? 'You wrote words of your own in its conversation: answer there, where they show (Write…)'
    : !allAnswered
      ? 'Answer every question first'
      : advanceClickHint(undefined, leafAdvance, true);
  return (
    <div className="ca-composer-foot">
      <span className={cx('ca-composer-note', failed && 'is-error')}>{trayNoteText(botName, compact, busy, failed, unseen)}</span>
      <Button size="sm" disabled={busy !== null || settled} onClick={(e) => onDismiss(clickAdvances(advance, e, true))} title={advanceClickHint("Dismiss this ask and tell the bot you're dropping it", leafAdvance, true)}>
        Dismiss
      </Button>
      {onWrite && (
        <Button size="sm" disabled={busy !== null} onClick={onWrite} title="Write your own answer in its conversation, where the keyboard goes">
          Write…
        </Button>
      )}
      {next !== null ? (
        <Button variant="primary" size="sm" kbd={keys ? ['⌘', '⏎'] : undefined} disabled={busy !== null} onClick={() => onNextStep(next)}>
          Next
        </Button>
      ) : (
        <Button
          variant={hasCard ? 'secondary' : 'primary'}
          size="sm"
          icon="check"
          kbd={keys ? ['⌘', '⏎'] : undefined}
          disabled={busy !== null || !allAnswered || unseen || settled}
          title={answerTitle}
          onClick={(e) => onSubmit(clickAdvances(advance, e, true))}
        >
          Answer
        </Button>
      )}
    </div>
  );
}

/** Manages the optional one-click card choice (`merge` or `archive`) on a single-question ask:
 *  invokes its dedicated server command, surfaces its result or refusal on the card, and on the
 *  bot's final open ask in a queue settles and advances when clicked to advance. */
function useAskLead(
  botId: string,
  ask: Asked,
  askKey: string,
  draft: string,
  busy: Busy,
  setBusy: (b: Busy) => void,
  setFailed: (f: string | null) => void,
  compact: boolean,
  leafAdvance: QueueAdvance | undefined,
  onClosed: (key: string, done: string, onDone?: (done: string) => void) => void,
  unchecked: readonly string[],
  onToggleUnchecked: (key: string, on: boolean) => void,
) {
  const merge = ask.merge && ask.questions.length === 1 ? ask.merge : null;
  const archive = !merge && ask.archive && ask.questions.length === 1 ? ask.archive : null;
  const [merged, setMerged] = useState<{ note: MergeNote; done: boolean } | null>(null);
  const [archived, setArchived] = useState<{ note: ArchiveNote; done: boolean } | null>(null);
  const settled = !!merged?.done || !!archived?.done;
  const elsewhere = shortOf(botId) !== null;
  const leafAdvanceRef = useRef(leafAdvance);
  leafAdvanceRef.current = leafAdvance;

  const runMerge = (e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => {
    if (!merge || busy || merged?.done) return;
    const onDone = clickAdvances(leafAdvanceRef.current, e, true) ? leafAdvanceRef.current?.onDone : undefined;
    setBusy('merge');
    setFailed(null);
    setMerged(null);
    botMerge(botId, ask.id || askKey, merge.head).then(
      (r) => {
        writeDraft(draft, '');
        setBusy(null);
        if (onDone) onClosed(askKey, r.message, onDone);
        else setMerged({ note: { text: r.message, error: false }, done: true });
      },
      (e: unknown) => {
        setBusy(null);
        setMerged({ note: { text: errorText(e), error: true }, done: false });
      },
    );
  };

  const runArchive = (selectedKeys: string[], e?: Pick<MouseEvent, 'metaKey' | 'ctrlKey'>) => {
    if (!archive || busy || archived?.done || selectedKeys.length === 0) return;
    const onDone = clickAdvances(leafAdvanceRef.current, e, true) ? leafAdvanceRef.current?.onDone : undefined;
    setBusy('archive');
    setFailed(null);
    setArchived(null);
    botArchive(botId, ask.id || askKey, selectedKeys).then(
      (r) => {
        writeDraft(draft, '');
        setBusy(null);
        if (onDone) onClosed(askKey, r.message, onDone);
        else setArchived({ note: { text: r.message, error: false }, done: true });
      },
      (e: unknown) => {
        setBusy(null);
        setArchived({ note: { text: errorText(e), error: true }, done: false });
      },
    );
  };

  const lead = merge ? (
    <BotMergeChoice merge={merge} busy={busy !== null} merging={busy === 'merge'} note={merged?.note ?? null} done={settled} compact={compact} elsewhere={elsewhere} advance={leafAdvance} onMerge={runMerge} />
  ) : archive ? (
    <BotArchiveChoice
      archive={archive}
      busy={busy !== null}
      archiving={busy === 'archive'}
      note={archived?.note ?? null}
      done={settled}
      compact={compact}
      elsewhere={elsewhere}
      advance={leafAdvance}
      unchecked={unchecked}
      onToggle={onToggleUnchecked}
      onArchive={runArchive}
    />
  ) : null;

  return { cardOption: merge?.option ?? archive?.option ?? null, hasCard: !!(merge || archive), settled, lead };
}

/** The active expanded ask (or its single-line folded bar), with per-ask draft sync and `⌘⏎`. */
function ActiveAskBody({ bot, ask, askKey, now, compact, keys, advance, moreCount, folded, onFold, onClosed, choicesOnly, onWrite }: ActiveAskBodyProps) {
  const draft = botAskDraftKey(bot.id, askKey);
  const [kept] = useState(() => readAnswers(readDraft(draft), askKey));
  const [unchecked, setUnchecked] = useState<string[]>(() => kept?.unchecked ?? []);
  const uncheckedNow = useRef(unchecked);
  uncheckedNow.current = unchecked;
  const picksRef = useRef<{ current: Picking } | null>(null);
  const [busy, setBusy] = useState<Busy>(null);
  const [failed, setFailed] = useState<string | null>(null);
  const advanceRef = useRef(advance);
  advanceRef.current = advance;
  const nextStep = (goNext: boolean) => (goNext ? advanceRef.current?.onDone : undefined);
  // Only the bot's final open ask moves the outer queue on; earlier ones surface the next ask.
  const leafAdvance = moreCount === 0 ? advance : undefined;
  const toggleUnchecked = (key: string, on: boolean) => {
    const cur = uncheckedNow.current;
    const next = on ? cur.filter((k) => k !== key) : cur.includes(key) ? cur : [...cur, key];
    uncheckedNow.current = next;
    setUnchecked(next);
    if (picksRef.current) writeAnswersDraft(draft, askKey, picksRef.current.current, next);
  };
  // The choice that merges a PR or archives sessions is its own card with its own button, never a
  // pick that Answer sends: the engine refuses that.
  const { cardOption, hasCard, settled, lead } = useAskLead(bot.id, ask, askKey, draft, busy, setBusy, setFailed, compact, leafAdvance, onClosed, unchecked, toggleUnchecked);
  const questions = useMemo(() => (cardOption ? ask.questions.map((q) => ({ ...q, options: q.options.filter((o) => o.label !== cardOption) })) : ask.questions), [ask.questions, cardOption]);
  const p = useQuestionPicks(
    questions,
    () => (kept ? { picks: stillOffered(questions, kept.picks), own: kept.own, at: kept.at } : { picks: {}, own: {}, at: 0 }),
    undefined,
    (next) => writeAnswersDraft(draft, askKey, next, uncheckedNow.current),
  );
  picksRef.current = p.current;
  useQuestionDraftSync(draft, askKey, questions, p, (next) => {
    uncheckedNow.current = next;
    setUnchecked(next);
  });
  const { at, answers, answered, next, go } = p;
  const allAnswered = answered.every(Boolean);
  // Words of your own typed where the keyboard goes (the peek, Write…) are in the draft every
  // window shares, and a tray that takes only clicks doesn't show them: it neither sends them nor
  // answers around them, and leaves them there.
  const unseen = choicesOnly && questions.some((q) => !!p.own[q.question]?.trim());

  const runOp = (kind: 'answer' | 'dismiss', op: Parameters<typeof botOp>[0], onDone?: (done: string) => void) => {
    setBusy(kind);
    setFailed(null);
    botOp(op).then(
      () => {
        writeDraft(draft, '');
        setBusy(null);
        onClosed(askKey, kind === 'dismiss' ? 'dismissed.' : 'answered.', onDone);
      },
      (e: unknown) => {
        setBusy(null);
        setFailed(errorText(e));
      },
    );
  };

  const submit = (goNext: boolean) => {
    if (!allAnswered || busy || unseen || settled) return;
    const payload = wireAnswers(answers);
    if (Object.keys(payload).length) runOp('answer', { op: 'answer', id: bot.id, ask_id: ask.id || null, at: ask.at, answers: payload }, nextStep(goNext));
  };

  const dismiss = (goNext: boolean) => {
    if (!busy && !settled) runOp('dismiss', { op: 'dismiss-ask', id: bot.id, ask_id: ask.id || null, at: ask.at }, nextStep(goNext));
  };

  const actRef = useRef((_goNext: boolean) => {});
  actRef.current = (goNext) => {
    if (folded) onFold(false);
    else if (next !== null) go(next);
    else if (allAnswered) submit(goNext);
  };
  useEffect(() => {
    if (!keys) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.defaultPrevented || !chordPressed(REPLY_CHORDS.send, e) || dialogUp() || editingText(e.target)) return;
      e.preventDefault();
      actRef.current(true);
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
        <FoldQuestions folded={false} onFold={onFold} />
      </div>
      {ask.text?.trim() && <Markdown text={ask.text} className="ca-botask-context" />}
      <AskAbout about={ask.about} compact={compact} />
      <QuestionSteps
        questions={questions}
        picks={p}
        busy={busy !== null || settled}
        choicesOnly={choicesOnly}
        hideSingleHeader={questions.length === 1 && !!ask.title?.trim()}
        lead={lead}
        onAnswer={() => actRef.current(true)}
      />
      <AskFoot
        botName={bot.name}
        compact={compact}
        busy={busy}
        failed={failed}
        unseen={unseen}
        settled={settled}
        keys={keys}
        hasCard={hasCard}
        next={next}
        allAnswered={allAnswered}
        advance={advance}
        leafAdvance={leafAdvance}
        onDismiss={dismiss}
        onWrite={onWrite}
        onNextStep={go}
        onSubmit={submit}
      />
    </>
  );
}

export interface BotAskOverProps {
  bot: BotItem | undefined;
  /** The session shown, or omitted/null in `BotPanel` when the bot has no current session. */
  session?: Session | null;
  now?: number;
  compact?: boolean;
  keys?: boolean;
  /** Advances the queue once this bot's last open ask is settled (`SessionPanel.tsx`). */
  advance?: QueueAdvance;
  /** Answered with a click alone, in a window that never takes the keyboard (a bot's card on the
   *  desktop): no box for your own words, and `onWrite` takes you where you can write them. */
  choicesOnly?: boolean;
  onWrite?: () => void;
}

/** Docked open-asks tray over a bot's composer while the bot has one or more open asks:
 *  renders in the Main Window (with or without a current session), Waiting Window, Notch, and Peek,
 *  and over a bot's face on the desktop. */
export function BotAskOver({ bot, session, now = 0, compact = false, keys = false, advance, choicesOnly = false, onWrite }: BotAskOverProps) {
  const botId = bot?.id ?? '';
  const ui = useBotAskUi(botId);
  const [closedKeys, setClosedKeys] = useState<string[]>([]);
  const [showAllQueue, setShowAllQueue] = useState(false);

  // With a session, show only on the bot's current session (not an archived/earlier session);
  // without a session (`BotPanel`), show any open asks left behind by an earlier session.
  const isCurrent = session ? !!session.bot?.current : true;
  // When the session is also waiting on a blocking harness approval/question (`!takesReply`),
  // `SessionApproval` owns global ⌘⏎ and neither side advances until the other clears.
  const canOwnSession = !session || takesReply(session);
  const trayKeys = keys && canOwnSession;
  const trayAdvance = canOwnSession ? advance : undefined;
  const botAsks = bot?.asks;
  const open = useMemo(() => {
    if (!botAsks?.length || !isCurrent) return [];
    const closed = new Set(closedKeys);
    return botAsks.filter((a) => !closed.has(askKeyOf(a)));
  }, [botAsks, isCurrent, closedKeys]);
  const openNow = useRef(open);
  openNow.current = open;

  const openKeys = useMemo(() => open.map(askKeyOf), [open]);
  useBotAskDrafts(botId, openKeys);

  // Drop optimistic closed keys once the board catches up and removes them.
  useEffect(() => {
    if (!closedKeys.length) return;
    const live = new Set((bot?.asks ?? []).map(askKeyOf));
    const still = closedKeys.filter((k) => live.has(k));
    if (still.length !== closedKeys.length) setClosedKeys(still);
  }, [bot?.asks, closedKeys]);

  // Its last ask settled, the next one's card comes at its usual height.
  const settled = !!bot && !bot.asks?.length;
  useEffect(() => {
    if (settled) setCardHeight(botId, TRAY, null);
  }, [settled, botId]);

  if (!bot || !open.length) return null;

  const active = open.find((a) => askKeyOf(a) === ui.selected) ?? open[0];
  const activeKey = askKeyOf(active);
  const queued = open.filter((a) => askKeyOf(a) !== activeKey);
  const visibleQueued = showAllQueue || queued.length <= QUEUE_CAP + 1 ? queued : queued.slice(0, QUEUE_CAP);
  const hiddenCount = queued.length - visibleQueued.length;

  const onClosed = (key: string, done: string, onDone?: (done: string) => void) => {
    setClosedKeys((prev) => (prev.includes(key) ? prev : [...prev, key]));
    const nextAsk = openNow.current.find((a) => askKeyOf(a) !== key);
    selectBotAsk(bot.id, nextAsk ? askKeyOf(nextAsk) : null);
    if (!nextAsk) onDone?.(done);
  };

  return (
    // What it names (a bot, a session, a file, a picture) is on its Mac, which may be another of yours.
    <BotWords bot={bot} session={active.session} at={active.at}>
      <QuestionsCard owner={bot.id} card={TRAY} folded={ui.folded} grows={!choicesOnly} className={cx('ca-botask-tray', compact && 'is-compact')} role="group" aria-label={`${bot.name} asks you`}>
        <ActiveAskBody
          key={activeKey}
          bot={bot}
          ask={active}
          askKey={activeKey}
          now={now}
          compact={compact}
          keys={trayKeys}
          advance={trayAdvance}
          moreCount={queued.length}
          folded={ui.folded}
          onFold={(on) => foldBotAsk(bot.id, on)}
          onClosed={onClosed}
          choicesOnly={choicesOnly}
          onWrite={onWrite}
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
                  <span className="ca-botask-qrow-title">
                    <MarkdownLine text={askHeadlineOf(a)} />
                  </span>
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
      </QuestionsCard>
    </BotWords>
  );
}

/** Quiet expandable row for a settled (answered, dismissed, or superseded) bot ask, matching
 *  `ToolLine`'s `Asks you` row in agent sessions: keeps what the bot asked (context, links,
 *  options, and your picks) accessible on demand while your answers live in your right-aligned
 *  `<YourAnswers>` bubble. */
function PastBotAsk({ row, now }: { row: Extract<BotRow, { kind: 'ask' }>; now: number }) {
  const [open, setOpen] = useState(false);
  const { ask, status, answers, dismissReason } = row;
  const qs = ask.questions;
  const title = askHeadlineOf(ask);
  const age = now > 0 ? agoPhrase(ask.at, now) : '';
  const dismissed = status === 'dismissed';
  const superseded = status === 'superseded';
  // Answered by its merge's own click: what came of it is the engine's line kept as your answer
  // (bots/merge.rs `kept`), shown opened.
  const flatAnswers = Object.values(answers ?? {}).flat();
  const merged = status === 'answered' && pickedMerge(ask.merge, flatAnswers);
  const archived = status === 'answered' && pickedArchive(ask.archive, flatAnswers);
  const said = dismissed ? 'Dismissed' : 'Asked you';
  return (
    <div className={cx('ca-thread-tool ca-botask-past', dismissed && 'is-dismissed')}>
      <button type="button" className="ca-thread-toolhead" aria-expanded={open} onClick={() => setOpen(!open)}>
        <Icon name={dismissed ? 'x' : 'help'} size={13} />
        <span className="ca-thread-toollabel" title={`${said} · ${plainOf(title)}`}>
          {said} · <MarkdownLine text={title} />
        </span>
        {superseded && <span className="ca-botask-past-status">Superseded</span>}
        {merged && (
          <span className="ca-botask-past-status is-merged">
            <Icon name="merge" size={12} />
            {ask.merge?.queue ? 'Queued' : 'Merged'}
          </span>
        )}
        {archived && (
          <span className="ca-botask-past-status is-archived">
            <Icon name="archive" size={12} />
            Archived
          </span>
        )}
        {age && (
          <span className="ca-meta" title={absolute(ask.at)}>
            {age}
          </span>
        )}
        <Icon name={open ? 'chevron-down' : 'chevron-right'} size={12} />
      </button>
      {open && (
        <div className="ca-thread-tooldetail">
          {ask.text?.trim() && <Markdown text={ask.text} className="ca-botask-context" />}
          <AskAbout about={ask.about} compact={false} />
          <QuestionList questions={qs} answers={answers} />
          {dismissed && dismissReason?.trim() && <p className="ca-botask-done">{dismissReason.trim()}</p>}
          {(merged || archived) && row.answered?.trim() && <p className="ca-botask-done">{row.answered.trim()}</p>}
          {superseded && <p className="ca-botask-done">It asked again since: the newer question takes your answer.</p>}
        </div>
      )}
    </div>
  );
}

/** Inline ask entry inside `BotConversation`: open asks point to the docked tray below, which isn't
 *  there while the bot's device is `away`; settled asks collapse to a quiet expandable
 *  `ToolLine`-style row. */
export function BotAskInline({ bot, row, now, away = false }: { bot: Pick<BotItem, 'id' | 'name' | 'archivedAt'>; row: Extract<BotRow, { kind: 'ask' }>; now: number; away?: boolean }) {
  const { ask, status } = row;
  const key = askKeyOf(ask);
  useBotAskDrafts(bot.id, status === 'open' ? [key] : []);
  const qs = ask.questions;
  const title = askHeadlineOf(ask);
  const age = now > 0 ? agoPhrase(ask.at, now) : '';

  if (status !== 'open') return <PastBotAsk row={row} now={now} />;
  if (bot.archivedAt != null) return <div className="ca-botask-conv is-line"><Icon name="help" size={13} /><MarkdownLine text={title} /></div>;

  const drafted = draftedQuestions(bot.id, ask);
  const hasDetails = qs.length > 1 || !!ask.text?.trim() || (ask.about?.length ?? 0) > 0;
  const focusAsk = () => selectBotAsk(bot.id, key);
  if (!hasDetails) {
    return (
      <div className="ca-botask-conv is-line">
        <Icon name="help" size={13} />
        <span className="ca-botask-conv-said">Asked you</span>
        <span className="ca-botask-conv-name" title={plainOf(title)}>
          <MarkdownLine text={title} />
        </span>
        <span className="ca-botask-dot">·</span>
        <span className="ca-botask-conv-count">{qs[0]?.multiSelect ? 'Pick any' : '1 question'}</span>
        <span className="ca-botask-dot">·</span>
        {away ? (
          <span className="ca-botask-conv-count">Open</span>
        ) : (
          <button type="button" className="ca-botask-conv-open" onClick={focusAsk}>
            {drafted.size > 0 ? 'Open · draft saved · answer below ↓' : 'Open · answer below ↓'}
          </button>
        )}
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
      {!away && (
        <button type="button" className="ca-botask-conv-open" onClick={focusAsk}>
          {drafted.size > 0 ? `Open · ${drafted.size} of ${qs.length} answered · answer below ↓` : 'Open · answer below ↓'}
        </button>
      )}
    </div>
  );
}
